use crate::config::ConfigMode;
use runtree_protocol::RuntreeConfig;
use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};
use std::fs;
use std::path::{Path, PathBuf};

use crate::worktrees::slugify;

const SCHEMA_BASE: &str = "https://raw.githubusercontent.com/chandruscm/runtree/main/schema";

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

const REPO_HEADER: &str = "# Primary runtree configuration for this repository.\n# This file is intended to be committed to Git.\n";

pub fn render_starter_yaml(project: &str) -> String {
    let body = serde_yaml_ng::to_string(&starter_document(project)).unwrap();
    format!(
        "# yaml-language-server: $schema={SCHEMA_BASE}/runtree.schema.json\n{REPO_HEADER}\n{body}"
    )
}

pub enum Template<'a> {
    Starter(&'a str),
    Copy(&'a Path),
    Overlay,
}

pub struct InitPlan {
    pub path: PathBuf,
    pub mode: Option<ConfigMode>,
    pub content: String,
}

impl InitPlan {
    pub fn new(
        path: PathBuf,
        root: &Path,
        mode: Option<ConfigMode>,
        template: Template<'_>,
    ) -> RuntreeResult<Self> {
        let is_copy = matches!(template, Template::Copy(_));
        let body = match template {
            Template::Copy(source) => {
                fs::read_to_string(source).map_err(|e| io_error(source, e))?
            }
            Template::Starter(name) => render_starter_yaml(name),
            Template::Overlay => String::new(),
        };
        let content = if let Some(mode) = mode {
            let description = match mode {
                ConfigMode::Fallback => {
                    "Used only when the project has no runtree.yaml or runtree.yml."
                }
                ConfigMode::Merge => {
                    "Your personal changes take precedence over the project's settings."
                }
                ConfigMode::Override => "Only your personal settings apply to this project.",
            };
            let location = root.to_string_lossy().replace(['\n', '\r'], " ");
            let header = format!(
                "# yaml-language-server: $schema={SCHEMA_BASE}/runtree.local.schema.json\n# Your personal runtree settings for this clone and its worktrees.\n# Repository: {location}\n# {description}\n\n"
            );
            let raw = body
                .strip_prefix("# yaml-language-server:")
                .and_then(|s| s.split_once('\n'))
                .map_or(body.as_str(), |(_, s)| s);
            let raw = raw
                .strip_prefix(REPO_HEADER)
                .unwrap_or(raw)
                .trim_start_matches('\n');
            let mut document = format!("configMode: {}\n{raw}", mode.name());
            if !body.is_empty() {
                // Preserve comments and anchors in block mappings. Flow mappings
                // and explicit document markers may need reserialization.
                let mut expected = crate::config::parse_yaml(&body).map_err(|_| {
                    RuntreeError::new(
                        "CONFIG_INVALID",
                        "Cannot copy invalid repository YAML",
                        ExitCode::InvalidArgs,
                    )
                })?;
                let object = expected.as_object_mut().ok_or_else(|| {
                    RuntreeError::new(
                        "CONFIG_INVALID",
                        "Expected a repository mapping",
                        ExitCode::InvalidArgs,
                    )
                })?;
                object.insert("configMode".into(), mode.name().into());
                if is_copy {
                    for key in ["open", "proxy", "policy", "limits", "runtime"] {
                        object.remove(key);
                    }
                    if let Some(wt) = object
                        .get_mut("worktree")
                        .and_then(serde_json::Value::as_object_mut)
                    {
                        wt.remove("baseDir");
                    }
                }
                if crate::config::parse_yaml(&document).ok().as_ref() != Some(&expected) {
                    document = serde_yaml_ng::to_string(&expected).map_err(|_| {
                        RuntreeError::new(
                            "CONFIG_INVALID",
                            "Cannot copy repository configuration",
                            ExitCode::InvalidArgs,
                        )
                    })?;
                }
            }
            header + &document
        } else if body.contains(REPO_HEADER) {
            body
        } else {
            let raw = body
                .strip_prefix("# yaml-language-server:")
                .and_then(|s| s.split_once('\n'))
                .map_or(body.as_str(), |(_, s)| s);
            format!(
                "# yaml-language-server: $schema={SCHEMA_BASE}/runtree.schema.json\n{REPO_HEADER}\n{raw}"
            )
        };
        Ok(Self {
            path,
            mode,
            content,
        })
    }

    pub fn write(
        &self,
        replace: bool,
        worktrees: &[runtree_protocol::WorktreeInfo],
    ) -> RuntreeResult<()> {
        use std::io::Write;
        let parent = self.path.parent().ok_or_else(|| {
            RuntreeError::new(
                "INVALID_PATH",
                format!(
                    "Configuration path has no parent directory: {}",
                    self.path.display()
                ),
                ExitCode::InvalidArgs,
            )
            .with_hint("Specify a configuration file path inside a directory.")
        })?;
        if self.mode.is_some() {
            use std::os::unix::fs::DirBuilderExt;
            crate::paths::check_personal_destination(&self.path, worktrees)?;
            // Create new directories privately without chmod'ing an existing
            // user-supplied state directory.
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)
                .map_err(|e| io_error(parent, e))?;
            crate::paths::check_personal_destination(&self.path, worktrees)?;
        }
        if self.path.is_symlink() {
            return Err(RuntreeError::new(
                "INSECURE_PATH",
                format!("Refusing to overwrite symlink: {}", self.path.display()),
                ExitCode::InvalidArgs,
            ));
        }
        let map = |err| io_error(&self.path, err);
        let mut file = tempfile::NamedTempFile::new_in(parent).map_err(map)?;
        file.write_all(self.content.as_bytes()).map_err(map)?;
        if replace {
            file.persist(&self.path)
        } else {
            file.persist_noclobber(&self.path)
        }
        .map_err(|e| map(e.error))?;
        Ok(())
    }
}

fn io_error(path: &Path, e: std::io::Error) -> RuntreeError {
    RuntreeError::new(
        "IO_ERROR",
        format!("{}: {e}", path.display()),
        ExitCode::GeneralError,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_plan_copy_personal_strips_machine_and_preference_keys() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("runtree.yaml");
        fs::write(
            &src,
            r#"
version: 1
project: demo
open:
  trustedSchemes: [evil]
proxy:
  enabled: true
policy:
  confirmMode: deny-all
limits:
  maxActiveRuns: 1
runtime:
  allowExternalReuse: false
worktree:
  baseDir: /tmp/wt
  copy: [.env]
services:
  app:
    environments:
      local:
        command: ./app
"#,
        )
        .unwrap();
        let plan = InitPlan::new(
            dir.path().join("runtree.local.yaml"),
            dir.path(),
            Some(ConfigMode::Merge),
            Template::Copy(&src),
        )
        .unwrap();
        let parsed = crate::config::parse_yaml(&plan.content).unwrap();
        let obj = parsed.as_object().unwrap();
        for forbidden in ["open", "proxy", "policy", "limits", "runtime"] {
            assert!(
                !obj.contains_key(forbidden),
                "expected `{forbidden}` to be stripped from copied personal config"
            );
        }
        assert!(obj["worktree"].get("baseDir").is_none());
        assert_eq!(obj["worktree"]["copy"], serde_json::json!([".env"]));
        assert_eq!(obj["configMode"], "merge");
    }
}
