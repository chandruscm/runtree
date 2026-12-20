//! Locate keys on the error path only. serde_yaml_ng exposes source marks on
//! deserialization errors, but not on successfully parsed values.
use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_yaml_ng::Value;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PathSegment {
    Key(String),
    Index(usize),
}

pub(super) struct Source {
    pub file: PathBuf,
    pub text: String,
    pub global: bool,
}

impl Source {
    pub fn location(&self, path: &[PathSegment]) -> Option<Option<(usize, usize)>> {
        if self.global
            && path.first().is_some_and(|p| match p {
                PathSegment::Key(key) => {
                    key != "runtime"
                        && !super::ALLOWED_USER_CONFIG_KEYS.contains(&key.as_str())
                        && super::diagnostics::project_section(key)
                }
                PathSegment::Index(_) => false,
            })
        {
            return None;
        }
        let doc = serde_yaml_ng::from_str(&self.text).ok()?;
        let mut steps = Vec::new();
        trace(&doc, path, &mut steps)?;
        if steps.is_empty() {
            return Some(None);
        }
        let mark = Locate(&steps)
            .deserialize(serde_yaml_ng::Deserializer::from_str(&self.text))
            .err()
            .filter(|err| err.to_string().contains("runtree key position"))
            .and_then(|err| err.location());
        Some(mark.map(|m| (m.line(), m.column())))
    }
}

fn find_mapping_key<'a>(
    map: &'a serde_yaml_ng::Mapping,
    name: &str,
) -> Option<(usize, &'a Value)> {
    map.iter()
        .enumerate()
        .find(|(_, (k, _))| k.as_str() == Some(name))
        .map(|(i, (_, v))| (i, v))
}

fn owns_leading_key(node: &Value, path: &[PathSegment]) -> bool {
    let Some(map) = node.as_mapping() else {
        return false;
    };
    let Some(PathSegment::Key(first)) = path.first() else {
        return false;
    };
    if find_mapping_key(map, first).is_some() {
        return true;
    }
    let mut joined = first.clone();
    for seg in &path[1..] {
        let PathSegment::Key(next) = seg else {
            break;
        };
        joined.push('.');
        joined.push_str(next);
        if find_mapping_key(map, &joined).is_some() {
            return true;
        }
    }
    if let Some((_, merge)) = find_mapping_key(map, "<<") {
        if let Some(sources) = merge.as_sequence() {
            return sources.iter().any(|src| owns_leading_key(src, path));
        }
        return owns_leading_key(merge, path);
    }
    false
}

// Follow explicit keys before merged defaults. The first map in a merge
// sequence wins, and an explicit child replaces the whole inherited child.
fn trace(node: &Value, path: &[PathSegment], steps: &mut Vec<usize>) -> Option<()> {
    let Some((seg, rest)) = path.split_first() else {
        return Some(());
    };
    if let Some(items) = node.as_sequence() {
        let index = match seg {
            PathSegment::Index(i) => *i,
            PathSegment::Key(k) => k.parse().ok()?,
        };
        steps.push(index);
        return trace(items.get(index)?, rest, steps);
    }
    let map = node.as_mapping()?;
    let PathSegment::Key(key) = seg else {
        return None;
    };
    if let Some((i, child)) = find_mapping_key(map, key) {
        steps.push(i);
        return trace(child, rest, steps);
    }
    // Support dotted identifiers split during error-field annotation (e.g. `services.api.v2`).
    let mut joined = key.clone();
    for (offset, next_seg) in rest.iter().enumerate() {
        let PathSegment::Key(next) = next_seg else {
            break;
        };
        joined.push('.');
        joined.push_str(next);
        if let Some((i, child)) = find_mapping_key(map, &joined) {
            let len = steps.len();
            steps.push(i);
            if trace(child, &rest[offset + 1..], steps).is_some() {
                return Some(());
            }
            steps.truncate(len);
        }
    }
    let (i, merge) = find_mapping_key(map, "<<")?;
    steps.push(i);
    if let Some(sources) = merge.as_sequence() {
        for (index, source) in sources.iter().enumerate() {
            if owns_leading_key(source, path) {
                steps.push(index);
                return trace(source, path, steps);
            }
        }
        return None;
    }
    trace(merge, path, steps)
}

struct Locate<'a>(&'a [usize]);

impl Locate<'_> {
    fn mark<E: serde::de::Error>() -> Result<(), E> {
        Err(E::custom("runtree key position"))
    }
}

impl<'de> DeserializeSeed<'de> for Locate<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
        // Stop at the target key or node. Only the parser's mark leaves this module.
        de.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Locate<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a YAML node")
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<(), E> {
        Self::mark()
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
        Self::mark()
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
        Self::mark()
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<(), E> {
        Self::mark()
    }
    fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<(), E> {
        Self::mark()
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        Self::mark()
    }
    fn visit_none<E: serde::de::Error>(self) -> Result<(), E> {
        Self::mark()
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let Some((&index, rest)) = self.0.split_first() else {
            return Self::mark();
        };
        for _ in 0..index {
            map.next_entry::<IgnoredAny, IgnoredAny>()?;
        }
        if rest.is_empty() {
            map.next_key_seed(Locate(rest))?;
            Ok(())
        } else {
            map.next_key::<IgnoredAny>()?;
            map.next_value_seed(Locate(rest))
        }
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<(), S::Error> {
        let Some((&index, rest)) = self.0.split_first() else {
            return Self::mark();
        };
        for _ in 0..index {
            seq.next_element::<IgnoredAny>()?;
        }
        seq.next_element_seed(Locate(rest))?;
        Ok(())
    }
}
