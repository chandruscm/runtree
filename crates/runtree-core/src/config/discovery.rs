use super::{LoadedConfig, Source, diagnostics, find_config_file, parse_config_value};
use crate::paths::personal_config_path;
use runtree_protocol::{ConfigMode, ExitCode, RuntreeError, RuntreeResult};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Serialize)]
pub struct RepositorySource {
    pub path: PathBuf,
    pub exists: bool,
    pub active: bool,
    pub inherited: bool,
}

#[derive(Serialize)]
pub struct PersonalSource {
    pub path: PathBuf,
    pub exists: bool,
    pub active: bool,
    pub mode: Option<ConfigMode>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSources {
    pub repository: RepositorySource,
    pub personal: PersonalSource,
    pub explicit: Option<PathBuf>,
    pub active_sources: Vec<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigReport {
    #[serde(flatten)]
    pub sources: ConfigSources,
    pub repo_root: PathBuf,
    pub worktree_path: PathBuf,
    pub checkout_path: PathBuf,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub user_config_warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<RuntreeError>,
}

pub struct ConfigInspection {
    pub report: ConfigReport,
    pub primary_path: Option<PathBuf>,
    pub loaded: RuntreeResult<LoadedConfig>,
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
                self.paths
                    .repository
                    .parent()
                    .unwrap_or(&self.paths.repository)
                    .display(),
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
    pub fn inspect(
        worktree: &Path,
        root: &Path,
        explicit: Option<&Path>,
    ) -> RuntreeResult<ConfigInspection> {
        let paths = Self::discover(worktree, root)?;
        let result = paths.resolve(explicit);
        let mut sources = paths.report(result.as_ref().ok().map(|(s, _)| s));
        sources.explicit = explicit.map(Path::to_owned);
        let primary_path = match &result {
            Ok((selection, _)) => selection.primary_path().ok().map(Path::to_owned),
            // Only explicit paths and the personal mode are read during selection.
            Err(_) => Some(explicit.unwrap_or(&paths.personal).to_owned()),
        };
        let loaded = result.and_then(|(selection, personal)| {
            super::load_selected(worktree, root, selection, personal)
        });
        let user_config_warnings = match &loaded {
            Ok(config) => config.user_config_warnings.clone(),
            Err(_) if explicit.is_none() => paths
                .migration_warning(worktree, root)
                .into_iter()
                .collect(),
            Err(_) => vec![],
        };
        let report = ConfigReport {
            sources,
            user_config_warnings,
            repo_root: root.to_owned(),
            worktree_path: worktree.to_owned(),
            checkout_path: if paths.inherited {
                worktree.join("runtree.yaml")
            } else {
                paths.repository
            },
            // A new checkout with no candidates is normal for path discovery.
            diagnostic: loaded
                .as_ref()
                .err()
                .filter(|_| primary_path.is_some())
                .cloned(),
        };
        Ok(ConfigInspection {
            report,
            primary_path,
            loaded,
        })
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

    /// Old files are never parsed, including when a legacy file is malformed.
    pub(super) fn migration_warning(&self, worktree: &Path, root: &Path) -> Option<String> {
        let home = self.personal.ancestors().nth(3)?;
        let canonical = root.canonicalize().unwrap_or_else(|_| root.to_owned());
        let hash = crate::worktree_state::fnv1a64_hex(&canonical.to_string_lossy());
        let old_project = home.join("projects").join(hash);
        let mut ignored = Vec::new();
        for (dir, stem) in [
            (home, "config"),
            (old_project.as_path(), "config"),
            (worktree, "runtree.local"),
            (root, "runtree.local"),
        ] {
            if let Some(path) = ["yaml", "yml", "jsonc", "json"]
                .map(|ext| dir.join(format!("{stem}.{ext}")))
                .into_iter()
                .find(|p| p.is_file())
                && !ignored.contains(&path)
            {
                ignored.push(path);
            }
        }
        if ignored.is_empty() {
            return None;
        }
        let files = ignored
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!(
            "Ignored legacy configuration: {files}. Move applicable settings, including runtime.allowExternalReuse: false, to {}. Use configMode: merge for an overlay.",
            self.personal.display()
        ))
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
        if explicit.is_none() {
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

    pub fn report(&self, selection: Option<&ConfigSelection>) -> ConfigSources {
        ConfigSources {
            repository: RepositorySource {
                path: self.repository.clone(),
                exists: self.repository.is_file(),
                inherited: self.inherited,
                active: selection.is_some_and(|s| s.repository_active),
            },
            personal: PersonalSource {
                path: self.personal.clone(),
                exists: self.personal.is_file(),
                mode: selection.and_then(|s| s.mode),
                active: selection.is_some_and(|s| s.personal_active),
            },
            explicit: selection.and_then(|s| s.explicit.clone()),
            active_sources: selection
                .map(ConfigSelection::active_sources)
                .unwrap_or_default(),
        }
    }
}
