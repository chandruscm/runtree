use std::fs;
use std::path::Path;
use runtree_protocol::RuntreeConfig;

use crate::worktrees::slugify;

const HOSTED_SCHEMA_URL: &str =
    "https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json";

/// Keep the starter as a minimal document rather than serializing runtime defaults.
fn starter_document(project: &str) -> serde_json::Value {
    serde_json::json!({
        "version": 1,
        "project": slugify(project),
        "services": {
            "app": {"environments": {"local": {"command": "./replace-with-your-command"}}}
        }
    })
}

pub fn starter_config(project: &str) -> RuntreeConfig {
    serde_json::from_value(starter_document(project)).expect("valid starter configuration")
}

/// Renders a cleanly commented `runtree.yaml` with a YAML Language Server `$schema` header.
pub fn render_starter_yaml(project: &str) -> String {
    let body = serde_yaml_ng::to_string(&starter_document(project)).unwrap_or_default();
    format!(
        "# yaml-language-server: $schema={HOSTED_SCHEMA_URL}\n\
         # Replace the example command, then run `runtree start app=local` or `runtree start -i`.\n\
         # Personal overrides live out-of-tree in `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml` (no `.gitignore` edits required).\n\
         {body}"
    )
}

/// Idempotently appends missing local-override ignore patterns to `<repo_root>/.gitignore`.
pub fn ensure_gitignore_entries(repo_root: &Path, entries: &[&str]) -> (bool, Vec<String>) {
    let gitignore_path = repo_root.join(".gitignore");
    let existing = fs::read_to_string(&gitignore_path).unwrap_or_default();
    let existing_lines: std::collections::HashSet<&str> =
        existing.lines().map(str::trim).collect();
    let missing: Vec<String> = entries
        .iter()
        .filter(|e| !existing_lines.contains(**e))
        .map(|s| (*s).to_string())
        .collect();
    if missing.is_empty() {
        return (false, vec![]);
    }

    let mut block = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') {
        block.push('\n');
    }
    block.push_str("# runtree local overrides\n");
    for item in &missing {
        block.push_str(item);
        block.push('\n');
    }

    let mut updated = existing;
    updated.push_str(&block);
    if fs::write(&gitignore_path, updated).is_ok() {
        (true, missing)
    } else {
        (false, vec![])
    }
}
