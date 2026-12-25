use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use runtree_protocol::{EnvFileEntry, ExitCode, RuntreeError, RuntreeResult};

use super::trace::EnvironmentTrace;
use crate::config::load_dotenv_file;
use crate::worktrees::WorktreeHydrateResult;

pub(super) struct ResolvedEnvFiles {
    pub(super) vars: BTreeMap<String, String>,
    pub(super) missing: Vec<String>,
    pub(super) secret_keys: BTreeSet<String>,
}

/// Checks whether a missing `.env` file has a sibling template (`.example`, `.sample`, `.template`),
/// preferring templates in `base_dir` over `fallback_dir`.
pub fn find_env_file_template(
    base_dir: &Path,
    fallback_dir: &Path,
    rel_env_file: &str,
) -> Option<String> {
    let trimmed = rel_env_file.trim();
    if trimmed.is_empty() {
        return None;
    }
    for dir in [base_dir, fallback_dir] {
        for suffix in [".example", ".sample", ".template"] {
            let candidate = format!("{trimmed}{suffix}");
            if dir.join(&candidate).is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub(super) fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.push(comp.as_os_str());
                } else {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub(super) fn ensure_confined_env_file(
    rel: &str,
    candidate: &Path,
    allowed_roots: &[&Path],
) -> RuntreeResult<()> {
    if Path::new(rel).is_absolute() {
        return Err(RuntreeError::new(
            "PATH_ESCAPE",
            format!("envFile \"{rel}\" must be a relative path inside the repository"),
            ExitCode::InvalidArgs,
        ));
    }
    let norm_candidate = normalize_lexical_path(candidate);
    let lexically_inside = allowed_roots
        .iter()
        .any(|root| norm_candidate.starts_with(normalize_lexical_path(root)));
    if !lexically_inside {
        let mut err = RuntreeError::new(
            "PATH_ESCAPE",
            format!("envFile \"{rel}\" escapes repository root"),
            ExitCode::InvalidArgs,
        );
        if rel.contains("..") {
            err = err.with_hint(
                "`envFiles` paths are resolved relative to `dir` first and then the checkout root; reference repository-root files directly without `..` (e.g. `.env.example`).",
            );
        }
        return Err(err);
    }
    if fs::symlink_metadata(candidate).is_ok() {
        let canon_candidate = fs::canonicalize(candidate).map_err(|e| {
            RuntreeError::new(
                "PATH_ESCAPE",
                format!("envFile \"{rel}\" could not be resolved safely: {e}"),
                ExitCode::InvalidArgs,
            )
        })?;
        let canonically_inside = allowed_roots.iter().any(|root| {
            let canon_root =
                fs::canonicalize(root).unwrap_or_else(|_| normalize_lexical_path(root));
            canon_candidate.starts_with(&canon_root)
        });
        if !canonically_inside {
            return Err(RuntreeError::new(
                "PATH_ESCAPE",
                format!("envFile \"{rel}\" points outside repository root via symlink"),
                ExitCode::InvalidArgs,
            ));
        }
    }
    Ok(())
}

/// Additional evidence available to a start preview. Match the actual search
/// paths, not just `.env` basenames (several services can use the same name).
#[derive(Default)]
pub struct EnvFilePreview<'a> {
    pub preparation_pending: bool,
    pub setup: Option<&'a WorktreeHydrateResult>,
    pub pending: BTreeSet<String>,
    pub unverified: BTreeSet<String>,
    pub missing: BTreeSet<String>,
}

impl EnvFilePreview<'_> {
    fn pending_source(
        &mut self,
        candidate: &Path,
        main: &Path,
        sensitive: &runtree_protocol::SensitiveValues,
    ) -> RuntreeResult<Option<PathBuf>> {
        let Some(plan) = self.setup else {
            return Ok(None);
        };
        let path = normalize_lexical_path(candidate);
        let wt_root = normalize_lexical_path(Path::new(&plan.worktree_path));
        let Ok(rel) = path.strip_prefix(&wt_root) else {
            return Ok(None);
        };
        if !plan
            .would_copy
            .iter()
            .chain(&plan.would_symlink)
            .map(|p| normalize_lexical_path(Path::new(p)))
            .any(|p| rel.starts_with(&p))
        {
            return Ok(None);
        }
        let source = main.join(rel);
        if !source.is_file() {
            return Ok(None);
        }
        // Validate against the same source the real setup would use, without
        // copying files or treating arbitrary hook output as available.
        let label = rel.to_string_lossy().into_owned();
        ensure_confined_env_file(&label, &source, &[main])?;
        self.pending.insert(sensitive.redact(&label));
        Ok(Some(source))
    }

    fn record_missing(
        &mut self,
        candidate: &Path,
        worktree: &Path,
        sensitive: &runtree_protocol::SensitiveValues,
    ) {
        let path = normalize_lexical_path(candidate);
        let wt_root = normalize_lexical_path(worktree);
        let rel = path.strip_prefix(&wt_root).ok();
        let label = sensitive.redact(&rel.unwrap_or(&path).to_string_lossy());
        let uncertain = self.preparation_pending
            || self.setup.is_some_and(|plan| {
                rel.is_some_and(|rel| {
                    plan.would_clone
                        .iter()
                        .map(|p| normalize_lexical_path(Path::new(p)))
                        .any(|p| rel.starts_with(&p))
                })
            });
        if uncertain {
            self.unverified.insert(label);
        } else {
            self.missing.insert(label);
        }
    }
}

pub(super) fn contains_unexpanded_shell_var(value: &str) -> bool {
    let bytes = value.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i + 3 < len {
        if bytes[i] == b'$' && bytes[i + 1] == b'{' {
            let mut preceding_dollars = 0usize;
            let mut back = i;
            while back > 0 && bytes[back - 1] == b'$' {
                preceding_dollars += 1;
                back -= 1;
            }
            if preceding_dollars.is_multiple_of(2) {
                let mut j = i + 2;
                if j < len && (bytes[j].is_ascii_alphabetic() || bytes[j] == b'_') {
                    j += 1;
                    while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                        j += 1;
                    }
                    if j < len && bytes[j] == b'}' {
                        return true;
                    }
                    if j < len
                        && matches!(bytes[j], b':' | b'-' | b'?' | b'+')
                        && value[j..].contains('}')
                    {
                        return true;
                    }
                }
            }
        }
        i += 1;
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_env_files(
    base_dir: &Path,
    fallback_dir: &Path,
    service_dir: &str,
    allowed_roots: &[&Path; 2],
    files: &[EnvFileEntry],
    allow_missing_required: bool,
    missing_required_out: &mut BTreeSet<String>,
    missing_templates_out: &mut BTreeMap<String, String>,
    loaded_files_out: &mut BTreeSet<String>,
    mut unexpanded_vars_out: Option<&mut BTreeMap<String, String>>,
    mut preview: Option<&mut EnvFilePreview<'_>>,
    sensitive: &runtree_protocol::SensitiveValues,
    mut trace: Option<(&mut EnvironmentTrace, &str, &str)>,
) -> RuntreeResult<ResolvedEnvFiles> {
    let [worktree, main] = *allowed_roots;
    let mut out = BTreeMap::new();
    let mut missing = Vec::new();
    let mut secret_keys = BTreeSet::new();
    for (index, entry) in files.iter().enumerate() {
        let rel = entry.path().trim();
        let p1 = base_dir.join(rel);
        let p2 = fallback_dir.join(rel);
        ensure_confined_env_file(rel, &p1, allowed_roots)?;
        ensure_confined_env_file(rel, &p2, allowed_roots)?;
        let mut target = None;
        let mut from_pending = false;
        for path in [&p1, &p2] {
            if path.is_file() {
                target = Some(path.clone());
                break;
            }
            if let Some(preview) = preview.as_deref_mut() {
                target = preview.pending_source(path, main, sensitive)?;
                if target.is_some() {
                    from_pending = true;
                    break;
                }
            }
        }
        if let Some(target) = target {
            let norm = normalize_lexical_path(&target);
            let label = norm
                .strip_prefix(normalize_lexical_path(worktree))
                .or_else(|_| norm.strip_prefix(normalize_lexical_path(main)))
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| rel.to_string());
            let clean_label = sensitive.redact(&label);
            if !from_pending {
                loaded_files_out.insert(clean_label.clone());
            }
            let trace_label = if from_pending {
                format!("{clean_label} (pending setup)")
            } else {
                clean_label.clone()
            };
            if let Some((trace, id, _)) = trace.as_mut() {
                trace.loaded_file(id, &trace_label);
            }
            for (k, v) in load_dotenv_file(&target) {
                if let Some((trace, id, scope)) = trace.as_mut() {
                    trace.file(id, scope, index, &k, &trace_label);
                }
                if let Some(unexpanded) = unexpanded_vars_out.as_deref_mut() {
                    if contains_unexpanded_shell_var(&v) {
                        unexpanded.insert(k.clone(), clean_label.clone());
                    } else {
                        unexpanded.remove(&k);
                    }
                }
                if entry.is_secret() {
                    secret_keys.insert(k.clone());
                } else {
                    secret_keys.remove(&k);
                }
                out.insert(k, v);
            }
        } else {
            let sibling_template = find_env_file_template(base_dir, fallback_dir, rel);
            if let Some(ref tpl) = sibling_template {
                missing_templates_out.insert(sensitive.redact(rel), sensitive.redact(tpl));
            }
            if entry.is_required() {
                if let Some(preview) = preview.as_deref_mut() {
                    preview.record_missing(&p1, worktree, sensitive);
                }
                if allow_missing_required {
                    missing_required_out.insert(sensitive.redact(rel));
                } else {
                    let mut paths = [p1, p2]
                        .map(|p| normalize_lexical_path(&std::path::absolute(&p).unwrap_or(p)))
                        .to_vec();
                    paths.dedup();
                    let norm_dir = service_dir
                        .trim()
                        .trim_start_matches("./")
                        .trim_end_matches('/');
                    let path_note = if !norm_dir.is_empty() && norm_dir != "." {
                        let rel_clean = rel.trim_start_matches("./");
                        if let Some(stripped) = rel_clean
                            .strip_prefix(&format!("{norm_dir}/"))
                            .filter(|s| !s.is_empty())
                        {
                            format!(
                                "`envFiles` paths resolve relative to service dir \"{norm_dir}\" first (then worktree/repo root); did you mean \"{stripped}\"? "
                            )
                        } else if paths.len() > 1 {
                            format!(
                                "`envFiles` resolves relative to service dir \"{norm_dir}\" first, then worktree/repo root. "
                            )
                        } else {
                            String::new()
                        }
                    } else {
                        String::new()
                    };
                    let base_hint = match sibling_template {
                        Some(tpl) => format!(
                            "Found template \"{tpl}\" — run `cp {tpl} {rel}` (or `runtree wt setup --from-example`) and fill local values. Pass `--dry-run --allow-missing-env` to preview structure without local secrets."
                        ),
                        None => format!(
                            "Create \"{rel}\" before running against this environment (or pass `--dry-run --allow-missing-env` to preview structure without local secrets)."
                        ),
                    };
                    let hint = format!("{path_note}{base_hint}");
                    return Err(RuntreeError::new(
                        "REQUIRED_ENV_FILE_MISSING",
                        format!(
                            "Required envFile \"{rel}\" not found at {}",
                            paths[0].display()
                        ),
                        ExitCode::InvalidArgs,
                    )
                    .with_detail("file", serde_json::json!(rel))
                    .with_detail("resolvedPath", serde_json::json!(paths[0]))
                    .with_detail("searchedPaths", serde_json::json!(paths))
                    .with_hint(hint));
                }
            } else {
                missing.push(sensitive.redact(rel));
            }
        }
    }
    Ok(ResolvedEnvFiles {
        vars: out,
        missing,
        secret_keys,
    })
}
