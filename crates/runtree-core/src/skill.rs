use std::fs;
use std::path::{Path, PathBuf};

use runtree_protocol::{
    EnvironmentConfig, ExitCode, RouteMode, RuntreeConfig, RuntreeError, RuntreeResult,
    ServiceRouteConfig, ServiceScope,
};

use crate::resolver::get_default_env_name;
use crate::worktree_state::fnv1a64_hex;

const AGENTS_SECTION_START: &str = "<!-- runtree:start -->";
const AGENTS_SECTION_END: &str = "<!-- runtree:end -->";
const FINGERPRINT_PREFIX: &str = "<!-- runtree:fingerprint=";
const FINGERPRINT_SUFFIX: &str = " -->";

pub fn skill_file_path(repo_root: &Path) -> PathBuf {
    repo_root
        .join(".agents")
        .join("skills")
        .join("runtree")
        .join("SKILL.md")
}

pub fn agents_md_path(repo_root: &Path) -> PathBuf {
    repo_root.join("AGENTS.md")
}

fn effective_service_route_mode(
    config: &RuntreeConfig,
    svc: &EnvironmentConfig,
) -> Option<RouteMode> {
    match svc.route.as_ref()? {
        ServiceRouteConfig::Enabled(false) => None,
        ServiceRouteConfig::Enabled(true) => {
            if config.routing.mode == RouteMode::Direct || config.routing.enabled {
                Some(config.routing.mode)
            } else {
                None
            }
        }
        ServiceRouteConfig::Detailed(obj) => {
            let m = obj.mode.unwrap_or(config.routing.mode);
            if m == RouteMode::Direct || config.routing.enabled {
                Some(m)
            } else {
                None
            }
        }
    }
}

struct SkillFeatures {
    uses_proxy: bool,
    uses_direct: bool,
    direct_hosts: Vec<String>,
    has_shared_or_detect: bool,
    has_env_files: bool,
    has_verify: bool,
    has_tasks: bool,
    has_prereqs: bool,
    has_worktree_hooks: bool,
}

fn analyze_config_features(config: &RuntreeConfig) -> SkillFeatures {
    let mut uses_proxy = false;
    let mut uses_direct = false;
    let mut direct_hosts = std::collections::BTreeSet::new();
    for svc in config.environments() {
        match effective_service_route_mode(config, svc) {
            Some(RouteMode::Proxy) => uses_proxy = true,
            Some(RouteMode::Direct) => {
                uses_direct = true;
                if let Some(ServiceRouteConfig::Detailed(obj)) = svc.route.as_ref() {
                    if let Some(ref h) = obj.host {
                        direct_hosts.insert(h.clone());
                    } else if let Some(ref gh) = config.routing.host {
                        direct_hosts.insert(gh.clone());
                    }
                } else if let Some(ref gh) = config.routing.host {
                    direct_hosts.insert(gh.clone());
                }
            }
            None => {}
        }
    }
    let has_shared_or_detect = config
        .environments()
        .any(|s| s.scope == ServiceScope::Shared || s.detect.is_some());
    let has_env_files = config.environments().any(|s| !s.env_files.is_empty());
    let has_verify =
        !config.verify.is_empty() || config.environments().any(|e| !e.verify.is_empty());
    let has_tasks = !config.tasks.is_empty();
    let has_prereqs = !config.prerequisites.is_empty()
        || config.environments().any(|e| !e.prerequisites.is_empty());
    let has_worktree_hooks = !config.worktree.copy.is_empty()
        || !config.worktree.clone.is_empty()
        || !config.worktree.symlink.is_empty()
        || !config.worktree.post_create.is_empty()
        || !config.worktree.pre_remove.is_empty()
        || !config.worktree.post_remove.is_empty();

    SkillFeatures {
        uses_proxy,
        uses_direct,
        direct_hosts: direct_hosts.into_iter().collect(),
        has_shared_or_detect,
        has_env_files,
        has_verify,
        has_tasks,
        has_prereqs,
        has_worktree_hooks,
    }
}

/// Computes a compact deterministic fingerprint over the operator-visible structure of `config`
/// so `runtree doctor` detects actual config drift in generated agent docs.
pub fn compute_skill_fingerprint(config: &RuntreeConfig) -> String {
    let summary = serde_json::json!({
        "guideRevision": 2,
        "project": config.project,
        "notes": config.notes,
        "routing": {
            "enabled": config.routing.enabled,
            "mode": config.routing.mode,
            "host": config.routing.host,
            "https": config.routing.https,
            "tld": config.routing.tld,
            "port": config.routing.effective_port(),
        },
        "services": config.services.iter().map(|(id, s)| (id, serde_json::json!({
            "environments": s.environments.iter().map(|(name, e)| {
                let mut entry = serde_json::json!({
                    "scope": e.scope, "hasRoute": e.route.is_some(), "hasPorts": e.ports.is_some(),
                    "hasDetect": e.detect.is_some(), "dependsOn": e.depends_on, "confirm": e.confirm,
                    "verify": e.verify.keys().collect::<Vec<_>>(),
                    "prerequisites": e.prerequisites.iter().map(|(id, p)| (id, &p.description, &p.hint)).collect::<Vec<_>>(),
                    "exports": e.exports.keys().collect::<Vec<_>>(), "remote": e.url.is_some(),
                });
                if !e.compatible_with.is_empty() {
                    entry["compatibleWith"] = serde_json::json!(e.compatible_with);
                }
                (name, entry)
            }).collect::<std::collections::BTreeMap<_,_>>(),
        }))).collect::<std::collections::BTreeMap<_, _>>(),
        "tasks": config.tasks.keys().collect::<Vec<_>>(),
        "prerequisites": config.prerequisites.keys().collect::<Vec<_>>(),
        "verify": config.verify.keys().collect::<Vec<_>>(),
        "worktree": {
            "autoHydrate": config.worktree.auto_hydrate,
            "copy": config.worktree.copy,
            "clone": config.worktree.clone,
            "symlink": config.worktree.symlink,
            "postCreate": config.worktree.post_create,
        },
        "presets": config.presets,
        "defaultPreset": config.default_preset,
    });
    fnv1a64_hex(&summary.to_string())
}

/// Common explanation for onboarding and day-to-day operations. Cloning is
/// optional and a clone-only config has no automatic install fallback.
pub(crate) fn clone_guidance(config: &RuntreeConfig) -> Option<String> {
    let hooks = &config.worktree;
    if hooks.clone.is_empty() {
        return None;
    }
    let mut note = format!(
        "`worktree.clone` seeds `{}` from the main checkout into linked worktrees using Copy-on-Write (CoW). Check `cloned`, `cloneSkippedUnsupported` and `missingSources` in `runtree wt setup --json`.",
        hooks.clone.join("`, `")
    );
    if hooks.post_create.is_empty() {
        note.push_str(" No `postCreate` fallback is configured. If cloning is skipped, check whether dependencies need installing locally.");
    } else {
        if hooks.post_create.iter().any(|hook| hook.skip_on_clone() && !hook.outputs().is_empty()) {
            note.push_str(" Cloning all declared `outputs` with matching watched inputs can skip an initial `postCreate` hook (`postCreateSkippedByClone`); otherwise the hook runs. Changed inputs trigger a re-run.");
        }
        if hooks.post_create.iter().any(|hook| !hook.skip_on_clone()) {
            note.push_str(" Hooks with `skipOnClone: false` still run on initial setup after a successful clone.");
        }
    }
    Some(note)
}

pub(crate) fn start_target(config: &RuntreeConfig) -> String {
    config
        .default_preset
        .as_ref()
        .map(|name| format!("-p {name}"))
        .unwrap_or_else(|| "<service>=<environment>".into())
}

pub(crate) fn doctor_command(config: &RuntreeConfig) -> &'static str {
    if config.default_preset.is_some() {
        "runtree doctor --services"
    } else {
        "runtree doctor --services --select <service>=<environment>"
    }
}

pub(crate) fn choices(config: &RuntreeConfig) -> String {
    config.services.iter().flat_map(|(id, svc)| {
        svc.environments.keys().map(move |name| format!("`{id}={name}`"))
    }).collect::<Vec<_>>().join(", ")
}

/// Renders config-driven instructions for this repository
/// `runtree prompt operate` and optional `.agents/skills/runtree/SKILL.md`).
pub fn render_operating_instructions(config: &RuntreeConfig) -> String {
    let start_target = start_target(config);
    let feat = analyze_config_features(config);

    let default_env = get_default_env_name(config);
    let env_list: Vec<String> = config
        .presets
        .iter()
        .map(|(name, cfg)| {
            let badge = if name == &default_env {
                " (default)"
            } else {
                ""
            };
            let confirm = if crate::composition::catalog(config)
                .resolve(name)
                .is_ok_and(|s| !s.protected.is_empty())
            {
                " (requires `--yes`)"
            } else {
                ""
            };
            format!(
                "- `{name}`{badge}{confirm}: `{}`",
                crate::composition::selection_key(cfg).replace(',', " ")
            )
        })
        .collect();

    let routing_summary = if feat.uses_proxy && feat.uses_direct {
        format!(
            "built-in OS PTY split panes, reverse-proxy routing (`*.{}:{}`), and direct HTTP/HTTPS service ports",
            config.routing.tld,
            config.routing.effective_port()
        )
    } else if feat.uses_proxy {
        format!(
            "built-in OS PTY split panes and a built-in HTTP/WS/TLS reverse proxy (`*.{}:{}`)",
            config.routing.tld,
            config.routing.effective_port()
        )
    } else if feat.uses_direct {
        let host_note = if feat.direct_hosts.is_empty() {
            "dynamic per-worktree HTTP/HTTPS ports".to_string()
        } else {
            format!(
                "direct HTTP/HTTPS on `{}` with dynamic per-worktree ports",
                feat.direct_hosts.join("`, `")
            )
        };
        format!("built-in OS PTY split panes and {host_note}")
    } else {
        "built-in OS PTY split panes and per-worktree port/env orchestration".to_string()
    };

    let mut sections: Vec<String> = Vec::new();
    sections.push(format!(
        "# `runtree` Workflow for `{project}`\n\nThis repository uses **`runtree`** — a zero-dependency single-binary orchestrator with {routing_summary}.",
        project = config.project
    ));

    if !config.notes.is_empty() {
        let notes_md: Vec<String> = config.notes.iter().map(|n| format!("- {n}")).collect();
        sections.push(format!("## Project Notes\n\n{}", notes_md.join("\n")));
    }

    if feat.uses_direct {
        let host_label = if feat.direct_hosts.is_empty() {
            "localhost".to_string()
        } else {
            feat.direct_hosts.join("`, `")
        };
        sections.push(format!(
            "## Browser Cookie Scope (Direct Mode)\n\n\
             - On `{host_label}`, ports alone do not isolate cookies. `localStorage` is origin-specific. Session reuse depends on browser policy and application state."
        ));
    } else if feat.uses_proxy && config.routing.share_cookies {
        let shared_domain = format!(
            "{}.{}",
            crate::worktrees::slugify(&config.project),
            config.routing.tld
        );
        sections.push(format!(
            "## Browser Cookie Scope (`routing.shareCookies: true`)\n\n\
             - Eligible upstream `Set-Cookie` headers are scoped to `Domain={shared_domain}` (skipping `__Host-` cookies). Browser policy and application state determine session reuse."
        ));
    }

    let service_list = config
        .services
        .iter()
        .map(|(id, svc)| {
            let names = svc
                .environments
                .iter()
                .map(|(name, env)| {
                    let kind = if env.url.is_some() {
                        "remote"
                    } else if env.command.is_empty() {
                        "configuration"
                    } else if env.scope == ServiceScope::Shared {
                        "shared"
                    } else {
                        "managed"
                    };
                    let protected = if env.confirm { ", protected" } else { "" };
                    format!("`{id}={name}` ({kind}{protected})")
                })
                .collect::<Vec<_>>();
            format!("- {}", names.join(", "))
        })
        .collect::<Vec<_>>();
    let compatibility_lines: Vec<String> = config
        .services
        .iter()
        .flat_map(|(id, svc)| {
            svc.environments.iter().filter_map(move |(name, env)| {
                if env.compatible_with.is_empty() {
                    return None;
                }
                let rules = env
                    .compatible_with
                    .iter()
                    .map(|(target, rule)| {
                        let allowed: std::collections::BTreeSet<String> =
                            rule.to_vec().into_iter().collect();
                        format!(
                            "`{target}={}`",
                            allowed.into_iter().collect::<Vec<_>>().join("|")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                Some(format!("- `{id}={name}` allows {rules} when selected"))
            })
        })
        .collect();
    let compat_block = if compatibility_lines.is_empty() {
        String::new()
    } else {
        format!(
            "\n\n### Compatibility rules\n\n{}",
            compatibility_lines.join("\n")
        )
    };
    let doctor = doctor_command(config);
    sections.push(format!(
        "## Services and environments\n\n{}\n\nUse `runtree start -i` or list every `service=environment` pair explicitly, including required providers. For doctor, repeat `--select` for each pair. References read selected values and `dependsOn` orders startup; neither adds services. Inspect run IDs with `runtree status --active --compact --json`. Never rewrite application `.env` files to switch environments.{compat_block}",
        service_list.join("\n")
    ));
    if !env_list.is_empty() {
        sections.push(format!(
            "## Presets\n\n{}\n\nUse `runtree start -p <preset>` or `runtree start -i -p <preset>` to edit a copy.",
            env_list.join("\n")
        ));
    }
    sections.push("Press `s` in the composer to save a personal preset. Ask the user before adding a shared preset or choosing a default.".into());

    if feat.has_tasks {
        let task_lines: Vec<String> = config
            .tasks
            .iter()
            .map(|(id, t)| {
                let desc = t
                    .description
                    .as_deref()
                    .map(|d| format!(" — {d}"))
                    .unwrap_or_default();
                format!("- `runtree run {id}`{desc}")
            })
            .collect();
        sections.push(format!("## Configured Tasks\n\n{}", task_lines.join("\n")));
    }

    if feat.has_prereqs {
        let scoped = config.services.iter().flat_map(|(id, service)| {
            service.environments.iter().flat_map(move |(name, env)| {
                env.prerequisites
                    .iter()
                    .map(move |(key, p)| (format!("{id}={name}: {key}"), p))
            })
        });
        let prereq_lines: Vec<String> = config
            .prerequisites
            .iter()
            .map(|(id, p)| (id.clone(), p))
            .chain(scoped)
            .map(|(id, p)| {
                let desc = p
                    .description
                    .as_deref()
                    .map(|d| format!(" — {d}"))
                    .unwrap_or_default();
                let hint = p
                    .hint
                    .as_deref()
                    .map(|h| format!(" (fix: `{h}`)"))
                    .unwrap_or_default();
                format!("- `{id}`{desc}{hint}")
            })
            .collect();
        sections.push(format!(
            "## Prerequisites (`{doctor} --json`)\n\n{}",
            prereq_lines.join("\n")
        ));
    }

    // First-Time Machine Onboarding (tailored strictly to this config)
    let mut onboard_steps = Vec::new();
    onboard_steps.push(
        "1. Verify the supplied `runtree` binary is available. Confirm the desired selection with the user."
            .to_string(),
    );
    let mut doctor_checks = vec!["service executables"];
    if feat.has_prereqs {
        doctor_checks.push("configured prerequisites");
    }
    if feat.uses_proxy {
        doctor_checks.push("reverse-proxy port availability");
    }
    if feat.has_env_files {
        doctor_checks.push("missing env files/templates");
    }
    onboard_steps.push(format!(
        "2. Run `{doctor} --json` to verify {}.",
        doctor_checks.join(", ")
    ));
    let mut next_num = 3;
    if feat.has_env_files {
        onboard_steps.push(format!(
            "{next_num}. If required gitignored env files are missing and `.env.example` / `.env.sample` templates exist, initialize them via `runtree wt setup --from-example --json` (never overwrites existing files)."
        ));
        next_num += 1;
    }
    if !config.worktree.post_create.is_empty() {
        onboard_steps.push(format!(
            "{next_num}. Run `runtree wt setup --json` to run checkout bootstrap hooks, then start with `runtree start {start_target} --compact --json` and inspect live URLs via `runtree status -w current --compact --json`."
        ));
        next_num += 1;
    } else {
        onboard_steps.push(format!(
            "{next_num}. Start the stack with `runtree start {start_target} --compact --json` and inspect live URLs via `runtree status -w current --compact --json`."
        ));
        next_num += 1;
    }
    onboard_steps.push(format!(
        "{next_num}. **Do NOT edit committed `runtree.yaml` for personal preferences** — place machine-wide prefs in **`~/.runtree/config.yaml`** or per-repo overrides in **`~/.runtree/projects/<hash>/config.yaml`** (zero `.gitignore` changes required)."
    ));
    sections.push(format!(
        "## First-Time Machine Onboarding (Fresh Clone)\n\nWhen helping a teammate or new machine run `{}` for the first time after `git clone`:\n{}",
        config.project,
        onboard_steps.join("\n")
    ));

    if feat.has_worktree_hooks {
        let mut parts = Vec::new();
        if !config.worktree.copy.is_empty() {
            parts.push(format!("copies `[{}]`", config.worktree.copy.join(", ")));
        }
        if !config.worktree.clone.is_empty() {
            parts.push("attempts CoW cloning".to_string());
        }
        if !config.worktree.symlink.is_empty() {
            parts.push(format!("symlinks `[{}]`", config.worktree.symlink.join(", ")));
        }
        if !config.worktree.post_create.is_empty() {
            parts.push(format!(
                "checks {} `postCreate` hook(s)",
                config.worktree.post_create.len()
            ));
        }
        let mut wt_summary = if parts.is_empty() {
            "Linked worktrees are isolated automatically by `runtree start`.".to_string()
        } else if config.worktree.auto_hydrate {
            format!(
                "On first `runtree start` in a linked worktree (or standalone via `runtree wt setup --json`), `runtree` automatically {} before loading env files.",
                parts.join(" and ")
            )
        } else {
            format!(
                "`worktree.autoHydrate` is disabled; run `runtree wt setup --json` in fresh linked worktrees (this {}).",
                parts.join(" and ")
            )
        };
        if let Some(note) = clone_guidance(config) {
            wt_summary.push_str("\n\n");
            wt_summary.push_str(&note);
        }
        if !config.worktree.post_create.is_empty() {
            wt_summary.push_str(" Subsequent setup runs check declared input hashes stored under `~/.runtree/worktrees/` and re-run affected hooks.");
        }
        sections.push(format!("## Worktree Hydration\n\n{wt_summary}"));
    }

    // Standard Agent Commands (strictly config-relevant)
    let mut cmd_lines = vec![
        "Select a worktree with `-w <worktree>`. Use `--id <id>` to target a run or `--select service=environment` to specify choices.".to_string(),
        String::new(),
        format!("- **Inspect dependencies offline:** `runtree explain {start_target} --json` shows declared providers, reads and startup ordering."),
        "- **Compact live status & URLs:** `runtree status -w current --compact --json` (or `--active --compact --json`). Read `deployments[]`, then `services` by ID."
            .to_string(),
        "- **Print a live service/link URL:** `runtree url <service>` (or `runtree url --json`)"
            .to_string(),
        "- **Inspect a service environment:** `runtree env <service> --json` (redacted; compare `--configured` for values before live port/host injection)"
            .to_string(),
        format!(
            "- **Preview endpoints and missing inputs:** `runtree start {start_target} --dry-run --compact --json`. Omit `--compact` for commands and redacted env. Symbols like `<api-port>` and `<api-metrics-port>` identify unallocated ports; get live URLs after startup."
        ),
        format!(
            "- **Start a complete selection in this worktree:** `runtree start {start_target} --compact --json` (add `--yes` for `confirm: true` environments; omit `--compact` for successful task logs)"
        ),
        "- **Read service logs (ANSI-stripped, secret-redacted):** `runtree logs <service> -n 200 --plain --grep error`"
            .to_string(),
        "- **Restart a service (or full deployment):** `runtree restart [service] --compact --json`".to_string(),
    ];
    if feat.has_verify {
        cmd_lines.push("- **Run post-start smoke verification:** `runtree verify --json`".to_string());
    }
    if feat.has_tasks {
        cmd_lines.push("- **Run one-shot tasks:** `runtree run <task> --json`".to_string());
    }
    cmd_lines.push(
        "- **Run an ad-hoc command in a service's resolved CWD & env:** `runtree exec -s <service> -- <cmd...>` (pass `--json` for captured/redacted stdout+stderr, `--shell 'sh -c'` for pipes/env expansion)"
            .to_string(),
    );
    if feat.has_worktree_hooks || feat.has_env_files {
        cmd_lines.push(
            "- **Prepare a worktree without booting servers:** `runtree wt setup --dry-run --json` explains `postCreatePlan` decisions. Run `runtree wt setup --json` and recheck any deferred or unverified env files.".to_string(),
        );
    }
    cmd_lines.push(if feat.has_shared_or_detect {
        "- **Stop current worktree cleanly:** `runtree stop --json` (external services and shared services with other owners remain alive)"
            .to_string()
    } else {
        "- **Stop current worktree cleanly:** `runtree stop --json`".to_string()
    });
    cmd_lines.push(
        "- **Clean up orphaned state after external worktree deletion:** `runtree wt gc --json`"
            .to_string(),
    );
    cmd_lines.push(format!("- **Diagnostics:** `{doctor} --compact --json` for failures and hints. Omit `--compact` for all checks."));
    sections.push(format!(
        "## Standard Agent Commands (Always Pass `--json`)\n\n{}",
        cmd_lines.join("\n")
    ));

    // Key Rules (strictly config-relevant)
    let mut rules = Vec::new();
    if feat.has_shared_or_detect {
        rules.push(
            "Never manually kill `scope: shared` services or external processes (`origin: \"external\"`)."
                .to_string(),
        );
    }
    rules.push(
        "Respect semantic exit codes: `0` ok (including `--dry-run`), `2` invalid config/missing required env, `3` not found/service not running, `4` needs `--yes`, `5` conflict (`DEPLOYMENT_BUSY` / `PORT_IN_USE`), `6` readiness timeout / verify failure, `7` service crashed early (inspect `details.recentLogs`) or task failed."
            .to_string(),
    );
    rules.push(
        "If a sandboxed terminal returns `SANDBOX_PERMISSION_DENIED` or `SANDBOX_GIT_BLOCKED`, re-run the `runtree` command unsandboxed (or pass `--state-dir /tmp/runtree`)."
            .to_string(),
    );
    rules.push(
        "Never commit personal host paths, `proxy:`, or personal `open:` settings into `runtree.yaml`; place personal overrides in `~/.runtree/config.yaml` (machine-wide) or `~/.runtree/projects/<hash>/config.yaml` (per-repo, no `.gitignore` edits)."
            .to_string(),
    );
    if feat.uses_proxy {
        rules.push(
            "For forwarding loops, check the upstream Host header and consider direct `{{ services.<id>.internalUrl }}` or `route.paths` routing."
                .to_string(),
        );
    }
    let numbered_rules: Vec<String> = rules
        .into_iter()
        .enumerate()
        .map(|(i, r)| format!("{}. {r}", i + 1))
        .collect();
    sections.push(format!("## Key Rules\n\n{}", numbered_rules.join("\n")));

    sections.join("\n\n")
}

/// Generates a project-tailored `.agents/skills/runtree/SKILL.md` for coding agents,
/// wrapped with `<!-- runtree:start --> ... <!-- runtree:end -->` so custom user notes
/// outside the markers are preserved across `runtree init --agents-only --force`.
pub fn render_agent_skill(config: &RuntreeConfig) -> String {
    let body = render_operating_instructions(config);
    let fp = compute_skill_fingerprint(config);
    format!(
        "---\n\
         name: runtree\n\
         description: Operate and onboard the `{project}` local stack across git worktrees and environments using the `runtree` CLI. Use whenever setting up a fresh clone, onboarding a new developer machine, starting, stopping, restarting, inspecting logs, running lifecycle tasks, preparing fresh worktrees, or debugging services in this repository.\n\
         ---\n\n\
         {AGENTS_SECTION_START}\n\
         {FINGERPRINT_PREFIX}{fp}{FINGERPRINT_SUFFIX}\n\
         {body}\n\
         {AGENTS_SECTION_END}\n",
        project = config.project,
    )
}

/// Builds the idempotent marker-delimited `AGENTS.md` summary snippet.
pub fn build_agents_md_snippet(config: &RuntreeConfig) -> String {
    let start_target = start_target(config);
    let doctor = doctor_command(config);
    let available = choices(config);
    let feat = analyze_config_features(config);
    let mut onboard_line = if feat.has_env_files {
        format!(
            "- First-time machine setup (fresh clone): `{doctor} --json`, initialize missing env files via `runtree wt setup --from-example --json`, then `runtree start {start_target} --compact --json` (put personal prefs in `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml`; never edit committed `runtree.yaml`)"
        )
    } else {
        format!(
            "- First-time machine setup (fresh clone): `{doctor} --json`, then `runtree start {start_target} --compact --json` (put personal prefs in `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml`; never edit committed `runtree.yaml`)"
        )
    };
    if !config.worktree.clone.is_empty() {
        let when = if config.worktree.auto_hydrate {
            "automatic on first start"
        } else {
            "run before starting"
        };
        onboard_line.push_str(&format!(
            "\n- Linked worktrees: `runtree wt setup --json` attempts CoW cloning via `worktree.clone` ({when})."
        ));
    }
    format!(
        "{AGENTS_SECTION_START}\n\
         ## Local Dev Services (`runtree`)\n\n\
         This repository uses `runtree` to run independent services per git worktree. Choices: {available}.\n\
         Use `runtree start -i` or list each required pair explicitly (repeat `--select` for doctor). Ask before adding shared presets or a default.\n\
         {onboard_line}\n\
         - Inspect compact status & live URLs: `runtree status -w current --compact --json` or `runtree url <service>`\n\
         - Start current worktree: `runtree start {start_target} --compact --json`\n\
         - Read service logs: `runtree logs <service> -n 120 --plain`\n\
         - Stop current worktree: `runtree stop --id <id> --json`\n\
         - Full operating guide: `.agents/skills/runtree/SKILL.md` (or run `runtree prompt operate`)\n\
         {AGENTS_SECTION_END}"
    )
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiffSummary {
    pub path: String,
    pub status: String, // "created" | "updated" | "unchanged"
    pub added_lines: usize,
    pub removed_lines: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct WrittenAgentDocs {
    pub skill_path: PathBuf,
    pub agents_md_path: PathBuf,
    pub updated_skill: bool,
    pub updated_agents_md: bool,
    pub changes: Vec<FileDiffSummary>,
}

fn compute_file_diff(path: &Path, before: Option<&str>, after: &str) -> FileDiffSummary {
    let path_str = path.to_string_lossy().to_string();
    let Some(old_text) = before else {
        let added = after.lines().count();
        return FileDiffSummary {
            path: path_str,
            status: "created".to_string(),
            added_lines: added,
            removed_lines: 0,
            preview: vec![],
        };
    };

    if old_text == after {
        return FileDiffSummary {
            path: path_str,
            status: "unchanged".to_string(),
            added_lines: 0,
            removed_lines: 0,
            preview: vec![],
        };
    }

    let old_lines: Vec<&str> = old_text.lines().collect();
    let new_lines: Vec<&str> = after.lines().collect();

    // Pure-Rust LCS line diff so updated files show exact added/removed lines with zero external deps.
    let n = old_lines.len();
    let m = new_lines.len();
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if old_lines[i] == new_lines[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    let mut added_lines = 0usize;
    let mut removed_lines = 0usize;
    let mut preview = Vec::new();
    let mut i = 0usize;
    let mut j = 0usize;
    while i < n && j < m {
        if old_lines[i] == new_lines[j] {
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            removed_lines += 1;
            if preview.len() < 24 {
                preview.push(format!("- {}", old_lines[i]));
            }
            i += 1;
        } else {
            added_lines += 1;
            if preview.len() < 24 {
                preview.push(format!("+ {}", new_lines[j]));
            }
            j += 1;
        }
    }
    while i < n {
        removed_lines += 1;
        if preview.len() < 24 {
            preview.push(format!("- {}", old_lines[i]));
        }
        i += 1;
    }
    while j < m {
        added_lines += 1;
        if preview.len() < 24 {
            preview.push(format!("+ {}", new_lines[j]));
        }
        j += 1;
    }

    FileDiffSummary {
        path: path_str,
        status: "updated".to_string(),
        added_lines,
        removed_lines,
        preview,
    }
}

/// Writes `.agents/skills/runtree/SKILL.md` and idempotently inserts or updates
/// the `<!-- runtree:start --> ... <!-- runtree:end -->` snippet in `AGENTS.md`,
/// returning exact per-file diff summaries.
pub fn write_agent_docs(repo_root: &Path, config: &RuntreeConfig) -> RuntreeResult<WrittenAgentDocs> {
    let mut changes = Vec::new();

    let skill_path = skill_file_path(repo_root);
    let skill_before = if skill_path.is_file() {
        fs::read_to_string(&skill_path).ok()
    } else {
        None
    };
    let fresh_skill = render_agent_skill(config);
    let skill_after = match skill_before.as_deref() {
        Some(existing) => {
            if let (Some(ex_start), Some(ex_end), Some(fr_start), Some(fr_end)) = (
                existing.find(AGENTS_SECTION_START),
                existing.find(AGENTS_SECTION_END),
                fresh_skill.find(AGENTS_SECTION_START),
                fresh_skill.find(AGENTS_SECTION_END),
            ) {
                if ex_end > ex_start && fr_end > fr_start {
                    format!(
                        "{}{}{}",
                        &existing[..ex_start],
                        &fresh_skill[fr_start..fr_end + AGENTS_SECTION_END.len()],
                        &existing[ex_end + AGENTS_SECTION_END.len()..]
                    )
                } else {
                    fresh_skill
                }
            } else {
                fresh_skill
            }
        }
        None => fresh_skill,
    };
    let skill_diff = compute_file_diff(&skill_path, skill_before.as_deref(), &skill_after);
    let updated_skill = skill_diff.status != "unchanged";
    if updated_skill {
        if let Some(parent) = skill_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                RuntreeError::new(
                    "IO_ERROR",
                    format!("Failed to create {}: {e}", parent.display()),
                    ExitCode::GeneralError,
                )
            })?;
        }
        fs::write(&skill_path, &skill_after).map_err(|e| {
            RuntreeError::new(
                "IO_ERROR",
                format!("Failed to write {}: {e}", skill_path.display()),
                ExitCode::GeneralError,
            )
        })?;
    }
    changes.push(skill_diff);

    let agents_path = agents_md_path(repo_root);
    let snippet = build_agents_md_snippet(config);
    let agents_before = if agents_path.is_file() {
        fs::read_to_string(&agents_path).ok()
    } else {
        None
    };
    let agents_after = match agents_before.as_deref() {
        Some(existing) => {
            if let (Some(start_idx), Some(end_idx)) = (
                existing.find(AGENTS_SECTION_START),
                existing.find(AGENTS_SECTION_END),
            ) {
                if end_idx > start_idx {
                    format!(
                        "{}{}{}",
                        &existing[..start_idx],
                        snippet,
                        &existing[end_idx + AGENTS_SECTION_END.len()..]
                    )
                } else {
                    let sep = if existing.ends_with('\n') { "\n" } else { "\n\n" };
                    format!("{existing}{sep}{snippet}\n")
                }
            } else {
                let sep = if existing.ends_with('\n') { "\n" } else { "\n\n" };
                format!("{existing}{sep}{snippet}\n")
            }
        }
        None => format!("# Agent Instructions\n\n{snippet}\n"),
    };

    let agents_diff = compute_file_diff(&agents_path, agents_before.as_deref(), &agents_after);
    let updated_agents_md = agents_diff.status != "unchanged";
    if updated_agents_md {
        fs::write(&agents_path, &agents_after).map_err(|e| {
            RuntreeError::new(
                "IO_ERROR",
                format!("Failed to write {}: {e}", agents_path.display()),
                ExitCode::GeneralError,
            )
        })?;
    }
    changes.push(agents_diff);

    Ok(WrittenAgentDocs {
        skill_path,
        agents_md_path: agents_path,
        updated_skill,
        updated_agents_md,
        changes,
    })
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSyncStatus {
    pub exists: bool,
    pub path: String,
    pub in_sync: bool,
    pub missing_envs: Vec<String>,
}

/// Checks whether `.agents/skills/runtree/SKILL.md` (or fallback `skills/runtree/SKILL.md`)
/// exists and mentions all environments from `runtree.yaml`.
pub fn check_skill_sync(repo_root: &Path, config: &RuntreeConfig) -> SkillSyncStatus {
    let primary = skill_file_path(repo_root);
    let fallback = repo_root.join("skills").join("runtree").join("SKILL.md");
    let path = if primary.is_file() {
        primary
    } else if fallback.is_file() {
        fallback
    } else {
        primary
    };

    let path_str = path.to_string_lossy().to_string();
    let Ok(content) = fs::read_to_string(&path) else {
        return SkillSyncStatus {
            exists: false,
            path: path_str,
            in_sync: false,
            missing_envs: config.presets.keys().cloned().collect(),
        };
    };

    let mut missing = Vec::new();
    for env_name in config.presets.keys() {
        if !content.contains(&format!("`{env_name}`")) {
            missing.push(env_name.clone());
        }
    }
    let fingerprint_matches = if let Some(start) = content.find(FINGERPRINT_PREFIX) {
        let rest = &content[start + FINGERPRINT_PREFIX.len()..];
        let existing_fp = rest
            .split_once(FINGERPRINT_SUFFIX)
            .map(|(fp, _)| fp.trim())
            .unwrap_or("");
        existing_fp == compute_skill_fingerprint(config)
    } else {
        true
    };
    let in_sync = missing.is_empty() && content.contains(&config.project) && fingerprint_matches;
    SkillSyncStatus {
        exists: true,
        path: path_str,
        in_sync,
        missing_envs: missing,
    }
}
