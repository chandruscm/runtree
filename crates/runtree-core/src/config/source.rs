//! Locate keys on the error path only. serde_yaml_ng exposes source marks on
//! deserialization errors, but not on successfully parsed values.
use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_yaml_ng::Value;
use std::path::PathBuf;

pub(super) struct Source {
    pub file: PathBuf,
    pub text: String,
    pub global: bool,
}

impl Source {
    pub fn location(&self, path: &[String]) -> Option<Option<(usize, usize)>> {
        if self.global
            && path.first().is_some_and(|p| {
                p != "runtime"
                    && !super::ALLOWED_USER_CONFIG_KEYS.contains(&p.as_str())
                    && super::diagnostics::project_section(p)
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

// Follow explicit keys before merged defaults. The first map in a merge
// sequence wins, and an explicit child replaces the whole inherited child.
fn trace(node: &Value, path: &[String], steps: &mut Vec<usize>) -> Option<()> {
    let Some((key, rest)) = path.split_first() else {
        return Some(());
    };
    if let Some(items) = node.as_sequence() {
        let index = key.parse().ok()?;
        steps.push(index);
        return trace(items.get(index)?, rest, steps);
    }
    let map = node.as_mapping()?;
    let entry = |name: &str| {
        map.iter()
            .enumerate()
            .find(|(_, (k, _))| k.as_str() == Some(name))
    };
    if let Some((i, (_, child))) = entry(key) {
        steps.push(i);
        return trace(child, rest, steps);
    }
    let (i, (_, merge)) = entry("<<")?;
    steps.push(i);
    if let Some(sources) = merge.as_sequence() {
        for (index, source) in sources.iter().enumerate() {
            let len = steps.len();
            steps.push(index);
            if trace(source, &path[..1], steps).is_some() {
                steps.truncate(len + 1);
                return trace(source, path, steps);
            }
            steps.truncate(len);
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
