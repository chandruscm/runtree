//! A declaration has a stable address even when its application key changes.
//! Use JSON pointer escaping for literal names and reserved ~kN segments for
//! computed names. Never put a template or its expansion in a diagnostic path.
use super::{ValueStep, ordered};
use runtree_protocol::{RuntreeResult, Selections, has_interpolation};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

type Edges = BTreeMap<String, BTreeSet<String>>;

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct ValueGraph {
    pub nodes: BTreeMap<String, ValueStep>,
    pub edges: Edges,
    pub references: Vec<(String, String)>,
    pub published: PublishedFields,
}

// Steps include authored strings, possibly containing private defaults.
impl std::fmt::Debug for ValueGraph {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ValueGraph")
            .field("steps", &self.nodes.len())
            .finish_non_exhaustive()
    }
}

impl ValueGraph {
    pub fn order(
        &self,
        selections: &Selections,
        buffer: &ExportBuffers,
    ) -> RuntreeResult<(Vec<String>, Edges)> {
        let mut edges = self.edges.clone();
        for (path, reference) in &self.references {
            self.published
                .inputs(reference, buffer, edges.get_mut(path).unwrap());
        }
        Ok((ordered(&edges, selections, "export", |e| e)?, edges))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PublishedFields(BTreeMap<String, Vec<Shape>>);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Shape {
    Leaf(String),
    Array(Vec<Shape>),
    Object(Vec<(Name, Shape)>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Name {
    Literal(String),
    Computed {
        path: String,
        prefix: String,
        suffix: String,
    },
}

impl Name {
    fn get<'a>(&'a self, buffer: &'a ExportBuffers) -> Option<&'a str> {
        match self {
            Self::Literal(name) => Some(name),
            Self::Computed { path, .. } => buffer.0.get(path)?.as_str(),
        }
    }
}

impl Shape {
    fn collisions(&self, buffer: &ExportBuffers, path: &str, tail: &str, changes: &mut Vec<Value>) {
        match self {
            Self::Object(entries) => {
                let mut seen = BTreeMap::new();
                for (i, (key, child)) in entries.iter().enumerate() {
                    let Some(name) = key.get(buffer) else {
                        continue;
                    };
                    let Some(rest) = suffix(tail, name) else {
                        continue;
                    };
                    if let Some(prior) = seen.insert(name, i) {
                        changes.push(overwrite(path, prior, i));
                    }
                    child.collisions(buffer, &format!("{path}[{i}]"), rest, changes);
                }
            }
            Self::Array(items) => {
                for (i, child) in items.iter().enumerate() {
                    if let Some(rest) = suffix(tail, &i.to_string()) {
                        child.collisions(buffer, &format!("{path}[{i}]"), rest, changes);
                    }
                }
            }
            Self::Leaf(_) => {}
        }
    }

    fn build(value: &Value, path: String, visit: &mut impl FnMut(String, Value, bool)) -> Self {
        match value {
            Value::Object(map) if !map.is_empty() => {
                let mut entries = vec![];
                for (i, (name, child)) in map.iter().enumerate() {
                    let (key, address) = if has_interpolation(name) {
                        let address = format!("{path}/~k{i}");
                        let source = format!("{address}/~name");
                        visit(source.clone(), Value::String(name.clone()), true);
                        // Literal text outside the expression can rule out a
                        // collision without evaluating a runtime-only input.
                        let prefix = name.split(['{', '$']).next().unwrap().to_owned();
                        let suffix = name.rsplit_once('}').map_or("", |(_, s)| s).to_owned();
                        (
                            Name::Computed {
                                path: source,
                                prefix,
                                suffix,
                            },
                            address,
                        )
                    } else {
                        let escaped = name.replace('~', "~0").replace('/', "~1");
                        (Name::Literal(name.clone()), format!("{path}/{escaped}"))
                    };
                    entries.push((key, Self::build(child, address, visit)));
                }
                Self::Object(entries)
            }
            Value::Array(items) if !items.is_empty() => Self::Array(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| Self::build(v, format!("{path}/{i}"), visit))
                    .collect(),
            ),
            _ => {
                visit(path.clone(), value.clone(), false);
                Self::Leaf(path)
            }
        }
    }

    // Unknown names block a property read until the next planning pass.
    // Whole-object readers always depend on all declarations.
    fn inputs(&self, tail: &str, buffer: &ExportBuffers, out: &mut BTreeSet<String>) {
        let (head, rest) = tail.split_once('.').unwrap_or((tail, ""));
        match self {
            Self::Leaf(path) => {
                out.insert(path.clone());
            }
            Self::Array(items) => {
                if tail.is_empty() {
                    for child in items {
                        child.inputs("", buffer, out);
                    }
                } else if let Ok(i) = head.parse::<usize>()
                    && let Some(child) = items.get(i)
                {
                    child.inputs(rest, buffer, out);
                }
            }
            Self::Object(entries) => {
                if tail.is_empty() {
                    for (key, child) in entries {
                        if let Name::Computed { path, .. } = key {
                            out.insert(path.clone());
                        }
                        child.inputs("", buffer, out);
                    }
                    return;
                }
                // As in lookup_export_path, an exact dotted member takes
                // precedence over descending into an object. Search backwards
                // so a shadowed declaration cannot create a spurious cycle.
                for (wanted, remaining) in [(tail, ""), (head, rest)] {
                    for (key, child) in entries.iter().rev() {
                        let name = key.get(buffer);
                        if name.is_some_and(|s| s != wanted) {
                            continue;
                        }
                        if let Name::Computed {
                            path,
                            prefix,
                            suffix,
                        } = key
                        {
                            if name.is_none()
                                && (!wanted.starts_with(prefix) || !wanted.ends_with(suffix))
                            {
                                continue;
                            }
                            out.insert(path.clone());
                        }
                        if name.is_some() {
                            child.inputs(remaining, buffer, out);
                        }
                        return;
                    }
                }
            }
        }
    }

    // Reconstruct from the authored tree, never from a previous merged result.
    // In particular a returned object is opaque, even if it looks templated.
    fn render(&self, buffer: &ExportBuffers) -> Value {
        match self {
            Self::Leaf(path) => buffer.0.get(path).cloned().unwrap_or_default(),
            Self::Array(items) => items.iter().map(|child| child.render(buffer)).collect(),
            Self::Object(entries) => entries
                .iter()
                .filter_map(|(key, child)| {
                    Some((key.get(buffer)?.to_owned(), child.render(buffer)))
                })
                .collect(),
        }
    }
}

fn suffix<'a>(tail: &'a str, name: &str) -> Option<&'a str> {
    if tail.is_empty() || tail == name {
        Some("")
    } else {
        tail.strip_prefix(name)?.strip_prefix('.')
    }
}

impl PublishedFields {
    fn lookup<'a>(&'a self, reference: &'a str) -> Option<(&'a [Shape], &'a str)> {
        std::iter::once(reference.len())
            .chain(reference.rmatch_indices('.').map(|(i, _)| i))
            .find_map(|end| {
                self.0.get(&reference[..end]).map(|shapes| {
                    (
                        shapes.as_slice(),
                        reference.get(end + 1..).unwrap_or_default(),
                    )
                })
            })
    }

    pub fn changes(&self, reference: &str, buffer: &ExportBuffers) -> Vec<Value> {
        let mut changes = vec![];
        if let Some((shapes, tail)) = self.lookup(reference) {
            shapes[0].collisions(buffer, "exports", tail, &mut changes);
            if let Some(patch) = shapes.get(1) {
                patch.collisions(buffer, "exportsPatch", tail, &mut changes);
                patch_changes(
                    Some(&shapes[0].render(buffer)),
                    &patch.render(buffer),
                    &[],
                    &mut changes,
                );
                changes.retain(|change| {
                    change["path"].as_array().is_none_or(|parts| {
                        parts
                            .iter()
                            .try_fold(tail, |rest, key| suffix(rest, key.as_str()?))
                            .is_some()
                    })
                });
            }
        }
        changes
    }

    pub fn add(
        &mut self,
        id: &str,
        key: &str,
        value: &Value,
        path: String,
        mut visit: impl FnMut(String, Value, bool),
    ) {
        self.0
            .entry(format!("services.{id}.exports.{key}"))
            .or_default()
            .push(Shape::build(value, path, &mut visit));
    }

    pub fn inputs(&self, reference: &str, buffer: &ExportBuffers, out: &mut BTreeSet<String>) {
        // Match the longest declared export, including dotted export names.
        if let Some((shapes, tail)) = self.lookup(reference) {
            for shape in shapes {
                shape.inputs(tail, buffer, out);
            }
        }
    }
}

// Use declaration indices so key templates (including shell defaults) stay private.
pub(crate) fn overwrite(object: &str, prior: usize, index: usize) -> Value {
    serde_json::json!({"operation":"overwrite","object":object,"declaration":index,"overwrites":prior})
}

pub(crate) fn patch_changes(
    base: Option<&Value>,
    patch: &Value,
    path: &[String],
    changes: &mut Vec<Value>,
) {
    if let Value::Object(map) = patch {
        if !base.is_some_and(Value::is_object) {
            changes.push(serde_json::json!({"operation":if base.is_some() {"replace"} else {"add"}, "path":path}));
        }
        for (k, v) in map {
            let mut child = path.to_vec();
            child.push(k.clone());
            patch_changes(base.and_then(|b| b.get(k)), v, &child, changes);
        }
    } else {
        let operation = if patch.is_null() && !path.is_empty() {
            if base.is_some() { "remove" } else { "absent" }
        } else if base.is_some() {
            "replace"
        } else {
            "add"
        };
        changes.push(serde_json::json!({"operation":operation,"path":path}));
    }
}

/// Tracks secret taint through structured JSON / export trees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum ExportTaint {
    #[default]
    Clean,
    Tainted,
    Object(BTreeMap<String, ExportTaint>),
}

impl ExportTaint {
    pub fn is_tainted(&self) -> bool {
        match self {
            Self::Clean => false,
            Self::Tainted => true,
            Self::Object(map) => map.values().any(Self::is_tainted),
        }
    }

    pub fn lookup(&self, dotted_path: &str) -> bool {
        if dotted_path.is_empty() {
            return self.is_tainted();
        }
        match self {
            Self::Clean => false,
            Self::Tainted => true,
            Self::Object(map) => {
                if let Some(exact) = map.get(dotted_path) {
                    return exact.is_tainted();
                }
                if let Some((head, rest)) = dotted_path.split_once('.') {
                    return map.get(head).is_some_and(|child| child.lookup(rest));
                }
                false
            }
        }
    }

    pub fn child(&self, key: &str) -> Self {
        match self {
            Self::Clean => Self::Clean,
            Self::Tainted => Self::Tainted,
            Self::Object(map) => map.get(key).cloned().unwrap_or(Self::Clean),
        }
    }

    pub fn merge_patch(&mut self, patch_val: &Value, patch_taint: ExportTaint) {
        if let Value::Object(patch_map) = patch_val {
            match self {
                Self::Clean => {
                    *self = Self::Object(BTreeMap::new());
                }
                Self::Tainted => {
                    // Preserve whole-object taint for untouched keys unless overwritten.
                    if matches!(patch_taint, Self::Clean) {
                        // Keep whole-object tainted unless all keys replaced; track map conservatively.
                    }
                    return;
                }
                Self::Object(_) => {}
            }
            if let Self::Object(target_map) = self {
                for (k, pv) in patch_map {
                    if pv.is_null() {
                        target_map.remove(k);
                    } else {
                        let pt = patch_taint.child(k);
                        if let Some(existing) = target_map.get_mut(k) {
                            existing.merge_patch(pv, pt);
                            if !existing.is_tainted() {
                                target_map.remove(k);
                            }
                        } else if pt.is_tainted() {
                            target_map.insert(k.clone(), pt);
                        }
                    }
                }
            }
        } else {
            *self = patch_taint;
        }
    }

    pub fn record_tainted_values(
        &self,
        val: &Value,
        sensitive: &mut runtree_protocol::SensitiveValues,
    ) {
        match self {
            Self::Clean => {}
            Self::Tainted => sensitive.record_secret_json(val),
            Self::Object(map) => {
                if let Value::Object(vmap) = val {
                    for (k, child_taint) in map {
                        if let Some(child_val) = vmap.get(k) {
                            child_taint.record_tainted_values(child_val, sensitive);
                        }
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct ExportBuffers(BTreeMap<String, Value>, BTreeMap<String, ExportTaint>);

impl Shape {
    fn render_taint(&self, buffer: &ExportBuffers) -> ExportTaint {
        match self {
            Self::Leaf(path) => buffer.1.get(path).cloned().unwrap_or(ExportTaint::Clean),
            Self::Array(items) => {
                if items.iter().any(|child| child.render_taint(buffer).is_tainted()) {
                    ExportTaint::Tainted
                } else {
                    ExportTaint::Clean
                }
            }
            Self::Object(entries) => {
                let mut map = BTreeMap::new();
                for (key, child) in entries {
                    let Some(name) = key.get(buffer) else {
                        continue;
                    };
                    let key_tainted = match key {
                        Name::Literal(_) => false,
                        Name::Computed { path, .. } => {
                            buffer.1.get(path).is_some_and(ExportTaint::is_tainted)
                        }
                    };
                    let child_taint = if key_tainted {
                        ExportTaint::Tainted
                    } else {
                        child.render_taint(buffer)
                    };
                    if child_taint.is_tainted() {
                        map.insert(name.to_owned(), child_taint);
                    } else {
                        map.remove(name);
                    }
                }
                if map.is_empty() {
                    ExportTaint::Clean
                } else {
                    ExportTaint::Object(map)
                }
            }
        }
    }
}

impl ExportBuffers {
    pub fn publish(
        &mut self,
        fields: &PublishedFields,
        step: &ValueStep,
        path: &str,
        exports: &mut BTreeMap<String, Value>,
        value: Value,
    ) {
        self.publish_with_taint(
            fields,
            step,
            path,
            exports,
            value,
            ExportTaint::Clean,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn publish_with_taint(
        &mut self,
        fields: &PublishedFields,
        step: &ValueStep,
        path: &str,
        exports: &mut BTreeMap<String, Value>,
        value: Value,
        taint: ExportTaint,
        mut export_taints: Option<&mut BTreeMap<String, ExportTaint>>,
    ) {
        let ValueStep::Export { id, key, .. } = step else {
            unreachable!()
        };
        self.0.insert(path.into(), value);
        if taint.is_tainted() {
            self.1.insert(path.into(), taint);
        } else {
            self.1.remove(path);
        }
        let shapes = &fields.0[&format!("services.{id}.exports.{key}")];
        let mut result = shapes[0].render(self);
        let mut result_taint = shapes[0].render_taint(self);
        if let Some(patch) = shapes.get(1) {
            let patch_val = patch.render(self);
            let patch_taint = patch.render_taint(self);
            result_taint.merge_patch(&patch_val, patch_taint);
            crate::resolver::json_merge_patch(&mut result, patch_val);
        }
        exports.insert(key.clone(), result);
        if let Some(taints) = export_taints.as_deref_mut() {
            if result_taint.is_tainted() {
                taints.insert(key.clone(), result_taint);
            } else {
                taints.remove(key);
            }
        }
    }
}
