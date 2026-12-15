use runtree_protocol::RepoStatusSnapshot;

use crate::ui::ToolbarAction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteSection {
    ServiceAndStack,
    WorkspaceAndView,
    Worktrees,
    Services,
    Links,
    Tasks,
}

impl PaletteSection {
    pub fn title(self) -> &'static str {
        match self {
            PaletteSection::ServiceAndStack => "Service & Stack",
            PaletteSection::WorkspaceAndView => "Workspace & View",
            PaletteSection::Worktrees => "Worktrees",
            PaletteSection::Services => "Services",
            PaletteSection::Links => "Routes & Links",
            PaletteSection::Tasks => "Tasks",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteCommand {
    Action(ToolbarAction),
    SelectWorktree(usize),
    SelectService(usize),
    OpenLink(usize),
    RunTask(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteItem {
    pub section: PaletteSection,
    pub label: String,
    pub detail: String,
    pub shortcut: String,
    pub command: PaletteCommand,
}

/// Scores how well `query` matches `haystack` (case-insensitive).
/// Returns `Some(score)` where higher scores represent tighter matches.
pub fn fuzzy_score(query: &str, haystack: &str) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let h = haystack.to_ascii_lowercase();

    if h == q {
        return Some(1000);
    }
    if h.starts_with(&q) {
        return Some(800 - (h.len() as i32 - q.len() as i32).min(200));
    }
    if let Some(pos) = h.find(&q) {
        let word_bonus = if pos == 0
            || h.as_bytes()
                .get(pos - 1)
                .map(|b| !b.is_ascii_alphanumeric())
                .unwrap_or(false)
        {
            120
        } else {
            0
        };
        return Some(500 + word_bonus - (pos as i32).min(200));
    }

    // Subsequence match
    let mut score = 150i32;
    let mut h_chars = h.char_indices().peekable();
    let mut prev_match_idx: Option<usize> = None;
    for qc in q.chars() {
        let mut found = None;
        for (idx, hc) in h_chars.by_ref() {
            if hc == qc {
                found = Some(idx);
                break;
            }
        }
        let idx = found?;
        if let Some(prev) = prev_match_idx {
            if idx == prev + 1 {
                score += 18;
            } else {
                score -= ((idx - prev) as i32).min(15);
            }
        } else if idx == 0 {
            score += 25;
        }
        prev_match_idx = Some(idx);
    }

    Some(score.max(1))
}

fn short_cwd_label(cwd: &str, wt_path: &str) -> String {
    if let Some(rel) = cwd.strip_prefix(wt_path) {
        let trimmed = rel.trim_start_matches('/');
        if trimmed.is_empty() {
            ".".to_string()
        } else {
            trimmed.to_string()
        }
    } else {
        std::path::Path::new(cwd)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(".")
            .to_string()
    }
}

/// Builds the grouped Command Palette list for the current workspace context and search query.
///
/// - When `query` is empty: returns the curated two-section action palette (`Service & Stack` and
///   `Workspace & View`) matching the primary workspace commands.
/// - When `query` is non-empty: fuzzy-matches across commands, worktrees, services, links, and tasks.
pub fn build_palette_items(
    snapshot: &RepoStatusSnapshot,
    filtered_wt_indices: &[usize],
    selected_wt_pos: usize,
    selected_dep_idx: usize,
    selected_svc_idx: usize,
    task_ids: &[(String, Option<String>)],
    query: &str,
) -> Vec<PaletteItem> {
    let cur_wg = filtered_wt_indices
        .get(selected_wt_pos)
        .and_then(|&idx| snapshot.worktrees.get(idx));
    let cur_dep = cur_wg.and_then(|w| w.deployments.get(selected_dep_idx));
    let cur_svc = cur_dep.and_then(|d| d.services.get(selected_svc_idx));

    let wt_slug = cur_wg
        .map(|w| w.worktree.slug.as_str())
        .unwrap_or("worktree");
    let env_name = cur_dep
        .map(|d| d.env_name.as_str())
        .unwrap_or(snapshot.default_env.as_str());
    let svc_id = cur_svc.map(|s| s.id.as_str()).unwrap_or("service");
    let is_running = cur_dep.map(|d| d.running_count > 0).unwrap_or(false);

    let task_preview = if task_ids.is_empty() {
        "no tasks in runtree.yaml".to_string()
    } else {
        let names: Vec<&str> = task_ids.iter().take(4).map(|(id, _)| id.as_str()).collect();
        let mut s = names.join(", ");
        if task_ids.len() > 4 {
            s.push_str(", ...");
        }
        s
    };

    let link_preview = match cur_dep {
        Some(dep) if !dep.links.is_empty() => {
            let names: Vec<&str> = dep.links.iter().take(4).map(|l| l.id.as_str()).collect();
            let mut s = names.join(", ");
            if dep.links.len() > 4 {
                s.push_str(", ...");
            }
            s
        }
        _ => "open browser or native app link".to_string(),
    };

    let env_preview = if snapshot.available_envs.is_empty() {
        env_name.to_string()
    } else {
        snapshot
            .available_envs
            .iter()
            .map(|e| {
                if e == env_name {
                    format!("{e} (active)")
                } else {
                    e.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };

    let shell_dir = cur_svc
        .and_then(|s| s.panes.first())
        .and_then(|p| cur_wg.map(|w| short_cwd_label(&p.cwd, &w.worktree.path)))
        .unwrap_or_else(|| ".".to_string());

    let mut base_commands: Vec<PaletteItem> = Vec::with_capacity(14);
    if !is_running {
        base_commands.push(PaletteItem {
            section: PaletteSection::ServiceAndStack,
            label: "Start deployment".into(),
            detail: format!("{wt_slug} ({env_name})"),
            shortcut: "s".into(),
            command: PaletteCommand::Action(ToolbarAction::Start),
        });
    }
    base_commands.push(PaletteItem {
        section: PaletteSection::ServiceAndStack,
        label: "Restart service".into(),
        detail: format!("{svc_id} · {wt_slug} ({env_name})"),
        shortcut: "r".into(),
        command: PaletteCommand::Action(ToolbarAction::Restart),
    });
    if is_running {
        base_commands.push(PaletteItem {
            section: PaletteSection::ServiceAndStack,
            label: "Stop service".into(),
            detail: format!("{svc_id} · {wt_slug} ({env_name})"),
            shortcut: "x".into(),
            command: PaletteCommand::Action(ToolbarAction::Stop),
        });
    }
    base_commands.push(PaletteItem {
        section: PaletteSection::ServiceAndStack,
        label: "Run task...".into(),
        detail: task_preview,
        shortcut: "t".into(),
        command: PaletteCommand::Action(ToolbarAction::Task),
    });
    base_commands.push(PaletteItem {
        section: PaletteSection::ServiceAndStack,
        label: "Open link...".into(),
        detail: link_preview,
        shortcut: "o".into(),
        command: PaletteCommand::Action(ToolbarAction::Open),
    });
    base_commands.push(PaletteItem {
        section: PaletteSection::ServiceAndStack,
        label: "Switch environment...".into(),
        detail: env_preview,
        shortcut: "e".into(),
        command: PaletteCommand::Action(ToolbarAction::SwitchEnv),
    });
    base_commands.push(PaletteItem {
        section: PaletteSection::ServiceAndStack,
        label: "Add debug shell split".into(),
        detail: format!("{shell_dir} · pre-loaded env"),
        shortcut: "+".into(),
        command: PaletteCommand::Action(ToolbarAction::AddSplit),
    });

    base_commands.push(PaletteItem {
        section: PaletteSection::WorkspaceAndView,
        label: "New git worktree...".into(),
        detail: "create branch + run hooks".into(),
        shortcut: "n".into(),
        command: PaletteCommand::Action(ToolbarAction::NewWorktree),
    });
    base_commands.push(PaletteItem {
        section: PaletteSection::WorkspaceAndView,
        label: "Toggle zoom pane".into(),
        detail: "expand focused PTY full width".into(),
        shortcut: "z".into(),
        command: PaletteCommand::Action(ToolbarAction::Zoom),
    });
    base_commands.push(PaletteItem {
        section: PaletteSection::WorkspaceAndView,
        label: "Compare two services".into(),
        detail: "side-by-side runner panes".into(),
        shortcut: "v".into(),
        command: PaletteCommand::Action(ToolbarAction::Compare),
    });
    base_commands.push(PaletteItem {
        section: PaletteSection::WorkspaceAndView,
        label: "Toggle sidebar rail".into(),
        detail: "hide / show Worktrees & Links".into(),
        shortcut: "b".into(),
        command: PaletteCommand::Action(ToolbarAction::ToggleRail),
    });
    base_commands.push(PaletteItem {
        section: PaletteSection::WorkspaceAndView,
        label: "Toggle mouse capture".into(),
        detail: "OFF for native terminal copy".into(),
        shortcut: "m".into(),
        command: PaletteCommand::Action(ToolbarAction::ToggleMouse),
    });
    base_commands.push(PaletteItem {
        section: PaletteSection::WorkspaceAndView,
        label: "Stop all deployments".into(),
        detail: "keep background daemon alive".into(),
        shortcut: "X".into(),
        command: PaletteCommand::Action(ToolbarAction::StopAll),
    });

    let trimmed = query.trim();
    if trimmed.is_empty() {
        return base_commands;
    }

    // When filtering, also include Start (if not already present), Stop (if not already present),
    // and dynamic targets: worktrees, services, links, and tasks!
    if is_running {
        base_commands.push(PaletteItem {
            section: PaletteSection::ServiceAndStack,
            label: "Start deployment".into(),
            detail: format!("{wt_slug} ({env_name})"),
            shortcut: "s".into(),
            command: PaletteCommand::Action(ToolbarAction::Start),
        });
    } else {
        base_commands.push(PaletteItem {
            section: PaletteSection::ServiceAndStack,
            label: "Stop deployment".into(),
            detail: format!("{wt_slug} ({env_name})"),
            shortcut: "x".into(),
            command: PaletteCommand::Action(ToolbarAction::Stop),
        });
    }

    let mut all_candidates = base_commands;

    for (idx, wg) in snapshot.worktrees.iter().enumerate() {
        let dep_hint = wg
            .deployments
            .first()
            .map(|d| {
                if d.running_count > 0 {
                    format!("{} · {}/{} running", d.env_name, d.running_count, d.total_count)
                } else {
                    format!("{} · idle", d.env_name)
                }
            })
            .unwrap_or_else(|| "idle".into());
        all_candidates.push(PaletteItem {
            section: PaletteSection::Worktrees,
            label: format!("Worktree: {}", wg.worktree.slug),
            detail: dep_hint,
            shortcut: "wt".into(),
            command: PaletteCommand::SelectWorktree(idx),
        });
    }

    if let Some(dep) = cur_dep {
        for (idx, svc) in dep.services.iter().enumerate() {
            let port_hint = svc
                .port
                .map(|p| format!(":{p}"))
                .unwrap_or_else(|| format!("{:?}", svc.state).to_ascii_lowercase());
            let detail = svc
                .url
                .clone()
                .unwrap_or_else(|| format!("{} · {}", dep.worktree_slug, port_hint));
            all_candidates.push(PaletteItem {
                section: PaletteSection::Services,
                label: format!("Service: {}", svc.id),
                detail,
                shortcut: if idx < 9 {
                    format!("{}", idx + 1)
                } else {
                    "svc".into()
                },
                command: PaletteCommand::SelectService(idx),
            });
        }

        for (idx, link) in dep.links.iter().enumerate() {
            let detail = match &link.app {
                Some(app) => format!("{app} · {}", link.url),
                None => link.url.clone(),
            };
            all_candidates.push(PaletteItem {
                section: PaletteSection::Links,
                label: format!("Open {}", link.id),
                detail,
                shortcut: "↗".into(),
                command: PaletteCommand::OpenLink(idx),
            });
        }
    }

    for (task_id, desc) in task_ids {
        all_candidates.push(PaletteItem {
            section: PaletteSection::Tasks,
            label: format!("Run task: {task_id}"),
            detail: desc
                .clone()
                .unwrap_or_else(|| format!("{wt_slug} ({env_name})")),
            shortcut: "t".into(),
            command: PaletteCommand::RunTask(task_id.clone()),
        });
    }

    let mut scored: Vec<(i32, usize, PaletteItem)> = all_candidates
        .into_iter()
        .enumerate()
        .filter_map(|(ord, item)| {
            let label_score = fuzzy_score(trimmed, &item.label).map(|s| s + 100);
            let detail_score = fuzzy_score(trimmed, &item.detail);
            let combined_score =
                fuzzy_score(trimmed, &format!("{} {}", item.label, item.detail));
            let best = [label_score, detail_score, combined_score]
                .into_iter()
                .flatten()
                .max()?;
            Some((best, ord, item))
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, item)| item).collect()
}
