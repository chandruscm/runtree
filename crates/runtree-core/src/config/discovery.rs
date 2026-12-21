use super::{Source, diagnostics, find_config_file, parse_config_value};
use crate::paths::personal_config_path;
use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigMode {
    #[default]
    Fallback,
    Merge,
    Override,
}

impl ConfigMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fallback => "fallback",
            Self::Merge => "merge",
            Self::Override => "override",
        }
    }
}

/// Candidate paths are available before either file exists or parses.
#[derive(Clone, Debug)]
pub struct ConfigPaths {
    pub repository: PathBuf,
    pub inherited: bool,
    pub personal: PathBuf,
}

#[derive(Clone, Debug)]
pub struct ConfigSelection {
    pub paths: ConfigPaths,
    pub mode: Option<ConfigMode>,
    pub explicit: Option<PathBuf>,
    pub repository_active: bool,
    pub personal_active: bool,
}

impl ConfigSelection {
    pub fn merged(&self) -> bool {
        self.repository_active && self.personal_active
    }

    pub fn primary_path(&self) -> RuntreeResult<&Path> {
        if let Some(path) = &self.explicit {
            return Ok(path);
        }
        if self.repository_active {
            return Ok(&self.paths.repository);
        }
        if self.personal_active {
            return Ok(&self.paths.personal);
        }
        Err(RuntreeError::new(
            "CONFIG_NOT_FOUND",
            format!(
                "No runtree.yaml or runtree.yml found in {} and no personal config at {}",
                self.paths.repository.parent().unwrap().display(),
                self.paths.personal.display()
            ),
            ExitCode::NotFound,
        )
        .with_hint("Run `runtree init` or `runtree prompt setup --copy`."))
    }

    pub fn active_sources(&self) -> Vec<&'static str> {
        if self.explicit.is_some() {
            vec!["explicit"]
        } else if self.merged() {
            vec!["repository", "personal"]
        } else if self.personal_active {
            vec!["personal"]
        } else if self.repository_active {
            vec!["repository"]
        } else {
            vec![]
        }
    }
}

type PersonalDocument = (Value, Source);

impl ConfigPaths {
    /// Keep candidates and selection visible even if validation fails. Use the
    /// same personal document for deciding precedence and validating the result.
    pub fn inspect(worktree: &Path, root: &Path, explicit: Option<&Path>) -> RuntreeResult<Value> {
        let paths = Self::discover(worktree, root)?;
        let result = paths.resolve(explicit);
        let mut report = paths.report(result.as_ref().ok().map(|(s, _)| s));
        report["repoRoot"] = json!(root);
        report["worktreePath"] = json!(worktree);
        report["checkoutPath"] = if paths.inherited {
            json!(worktree.join("runtree.yaml"))
        } else {
            json!(paths.repository)
        };
        report["explicit"] = json!(explicit);
        let error = match result {
            Err(e) => Some(e),
            Ok((selection, personal)) if !selection.active_sources().is_empty() => {
                super::load_selected(worktree, root, selection, personal).err()
            }
            _ => None,
        };
        if let Some(e) = error {
            report["diagnostic"] = json!(e);
        }
        Ok(report)
    }

    pub fn discover(worktree: &Path, root: &Path) -> RuntreeResult<Self> {
        let local = find_config_file(worktree);
        let main = if local.is_none() && worktree != root {
            find_config_file(root)
        } else {
            None
        };
        Ok(Self {
            inherited: main.is_some(),
            repository: local
                .or(main)
                .unwrap_or_else(|| worktree.join("runtree.yaml")),
            personal: personal_config_path(root)?,
        })
    }

    pub fn select(&self, explicit: Option<&Path>) -> RuntreeResult<ConfigSelection> {
        self.resolve(explicit).map(|(selection, _)| selection)
    }

    pub(super) fn resolve(
        &self,
        explicit: Option<&Path>,
    ) -> RuntreeResult<(ConfigSelection, Option<PersonalDocument>)> {
        let mut selected = ConfigSelection {
            paths: self.clone(),
            explicit: explicit.map(Path::to_owned),
            mode: None,
            repository_active: false,
            personal_active: false,
        };
        if let Some(file) = explicit {
            if !file.is_file() {
                return Err(RuntreeError::new(
                    "CONFIG_NOT_FOUND",
                    format!("Config file not found: {}", file.display()),
                    ExitCode::NotFound,
                ));
            }
            // A symlink at the personal path must not interfere with an
            // exclusive selection of its target (e.g. the repository file).
            if file != self.personal
                && (self.personal.is_symlink()
                    || file
                        .canonicalize()
                        .ok()
                        .is_none_or(|p| Some(p) != self.personal.canonicalize().ok()))
            {
                return Ok((selected, None));
            }
        }
        selected.repository_active = explicit.is_none() && self.repository.is_file();
        if !self.personal.is_symlink()
            && !self.personal.try_exists().map_err(|e| {
                RuntreeError::new(
                    "CONFIG_READ_ERROR",
                    format!("{}: {e}", self.personal.display()),
                    ExitCode::GeneralError,
                )
            })?
        {
            return Ok((selected, None));
        }
        crate::paths::check_personal_path(&self.personal)?;
        let (mut raw, source) = parse_config_value(&self.personal)?;
        let mode = raw.as_object_mut().and_then(|o| o.remove("configMode"));
        if explicit.is_none() {
            let mode = mode
                .map(serde_json::from_value::<ConfigMode>)
                .transpose()
                .map_err(|_| {
                    diagnostics::annotate(
                        RuntreeError::new(
                            "CONFIG_INVALID",
                            "Invalid personal configMode",
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", json!("configMode"))
                        .with_hint("Use fallback, merge or override."),
                        std::slice::from_ref(&source),
                    )
                })?
                .unwrap_or_default();
            selected.mode = Some(mode);
            if mode == ConfigMode::Fallback && selected.repository_active {
                return Ok((selected, None));
            }
            if mode == ConfigMode::Override {
                selected.repository_active = false;
            }
        }
        selected.personal_active = true;
        Ok((selected, Some((raw, source))))
    }

    pub fn report(&self, selection: Option<&ConfigSelection>) -> Value {
        json!({
            "repository": {"path": self.repository, "exists": self.repository.is_file(),
                "inherited": self.inherited, "active": selection.is_some_and(|s| s.repository_active)},
            "personal": {"path": self.personal, "exists": self.personal.is_file(),
                "mode": selection.and_then(|s| s.mode), "active": selection.is_some_and(|s| s.personal_active)},
            "explicit": selection.and_then(|s| s.explicit.as_ref()),
            "activeSources": selection.map(ConfigSelection::active_sources).unwrap_or_default()
        })
    }
}
