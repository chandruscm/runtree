//! One in-memory worker per scoped task. Only active run records own workers.
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use runtree_protocol::{
    ExitCode, ResolvedDeployment, ResolvedTask, RunRecord, RuntreeConfig, RuntreeError,
    RuntreeResult, TaskStatus, TaskSubscription, parse_duration_ms,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

fn subscription(config: &RuntreeConfig, mut task: ResolvedTask) -> RuntreeResult<TaskSubscription> {
    let cfg = &config.tasks[&task.id];
    // A daemon may have started from a different terminal.
    if let Ok(path) = std::env::var("PATH") {
        task.env.entry("PATH".into()).or_insert(path);
    }
    let sensitive = task.sensitive.clone();
    let watch = cfg.watch.as_ref().map(|w| w.options());
    Ok(TaskSubscription {
        task,
        sensitive,
        consumers: Vec::new(),
        paths: watch.as_ref().map(|w| w.paths.to_vec()).unwrap_or_default(),
        ignore: watch.as_ref().map(|w| w.ignore.clone()).unwrap_or_default(),
        use_gitignore: watch.as_ref().is_none_or(|w| w.use_gitignore),
        debounce_ms: watch
            .as_ref()
            .and_then(|w| w.debounce.as_deref())
            .map(parse_duration_ms)
            .transpose()?
            .unwrap_or(250),
        notify_only: watch.is_some_and(|w| w.notify_only),
        interval_ms: cfg.interval.as_deref().map(parse_duration_ms).transpose()?,
    })
}

pub async fn preflight(
    client: &mut crate::client::DaemonClient,
    run_id: &str,
    config: &RuntreeConfig,
    task: &ResolvedTask,
    reconcile: bool,
) -> RuntreeResult<()> {
    client
        .call(runtree_protocol::RpcMethod::CheckTask {
            run_id: run_id.to_owned(),
            reconcile,
            subscription: Box::new(subscription(config, task.clone())?),
        })
        .await?;
    Ok(())
}

pub fn subscriptions(
    config: &RuntreeConfig,
    dep: &ResolvedDeployment,
    run: &RunRecord,
) -> RuntreeResult<Vec<TaskSubscription>> {
    let mut tasks = BTreeMap::<String, TaskSubscription>::new();
    for service in run.origins.keys() {
        let env = &config.services[service].environments[&run.selections[service]];
        for id in env
            .prepare
            .iter()
            .chain(&env.before_start)
            .chain(&env.after_ready)
        {
            let cfg = &config.tasks[id];
            if cfg.watch.is_none() && cfg.interval.is_none() {
                continue;
            }
            if let Some(task) = tasks.get_mut(id) {
                task.consumers.push(service.clone());
                continue;
            }
            let task = if env.prepare.contains(id) {
                runtree_core::resolver::resolve_preparation(
                    config,
                    &dep.repo_root,
                    &dep.worktree,
                    &dep.env_name,
                    id,
                )?
            } else {
                runtree_core::resolver::resolve_task(config, dep, id)?
            };
            let mut spec = subscription(config, task)?;
            spec.consumers.push(service.clone());
            tasks.insert(id.clone(), spec);
        }
    }
    Ok(tasks.into_values().collect())
}

pub struct Workers {
    map: BTreeMap<String, Worker>,
    settled_tx: tokio::sync::watch::Sender<u64>,
}

impl Default for Workers {
    fn default() -> Self {
        let (settled_tx, _) = tokio::sync::watch::channel(0u64);
        Self {
            map: BTreeMap::new(),
            settled_tx,
        }
    }
}

struct Worker {
    spec: Arc<TaskSubscription>,
    owners: BTreeMap<String, Vec<String>>,
    state: Arc<Mutex<TaskStatus>>,
    events: Arc<Events>,
    busy: Arc<std::sync::atomic::AtomicBool>,
    stale_seq: Arc<std::sync::atomic::AtomicU64>,
    cleared_stale: BTreeMap<(String, String), u64>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

pub struct PreparedSubscription {
    spec: TaskSubscription,
    events: Arc<Events>,
    watcher: Option<RecommendedWatcher>,
}

pub async fn prepare_subscriptions(
    specs: Vec<TaskSubscription>,
    need_watcher: Vec<bool>,
) -> RuntreeResult<Vec<PreparedSubscription>> {
    tokio::task::spawn_blocking(move || {
        let mut prepared = Vec::with_capacity(specs.len());
        for (mut spec, needs) in specs.into_iter().zip(need_watcher) {
            // Rehydrate ResolvedTask.sensitive (skipped by serde on ResolvedTask) for daemon scrubbing.
            spec.task.sensitive = spec.sensitive.clone();
            let events = Arc::new(Events::default());
            let watcher = if needs {
                subscribe(&spec, &events)?
            } else {
                None
            };
            prepared.push(PreparedSubscription {
                spec,
                events,
                watcher,
            });
        }
        Ok(prepared)
    })
    .await
    .map_err(|e| {
        RuntreeError::new(
            "TASK_WATCH_FAILED",
            format!("Failed preparing task file watcher: {e}"),
            ExitCode::GeneralError,
        )
    })?
}

fn refresh_pending_status(w: &mut Worker) {
    if !w.spec.notify_only {
        return;
    }
    let seq = w.stale_seq.load(std::sync::atomic::Ordering::Acquire);
    let any_still_stale = w.owners.iter().any(|(rid, svcs)| {
        svcs.iter().any(|svc| {
            w.cleared_stale
                .get(&(rid.clone(), svc.clone()))
                .copied()
                .unwrap_or(0)
                < seq
        })
    });
    if !any_still_stale {
        let mut st = w.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.status == "pending" {
            st.status = if w.spec.paths.is_empty() {
                "scheduled"
            } else {
                "watching"
            }
            .into();
        }
    }
}

impl Workers {
    pub fn subscribe_settled(&self) -> tokio::sync::watch::Receiver<u64> {
        self.settled_tx.subscribe()
    }

    pub fn in_flight_tasks_for_run(&self, run_id: &str) -> Vec<String> {
        let mut out = Vec::new();
        for w in self.map.values() {
            if w.owners.contains_key(run_id)
                && (w.busy.load(std::sync::atomic::Ordering::SeqCst)
                    || w.events
                        .settled_seq
                        .load(std::sync::atomic::Ordering::SeqCst)
                        < w.events.event_seq.load(std::sync::atomic::Ordering::SeqCst))
            {
                out.push(w.spec.task.id.clone());
            }
        }
        out.sort();
        out.dedup();
        out
    }

    pub fn failed_tasks_for_run(&self, run_id: &str) -> Vec<(String, TaskStatus)> {
        let mut out = Vec::new();
        for w in self.map.values() {
            if w.owners.contains_key(run_id) {
                let st = w.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if st.status == "failed" {
                    out.push((w.spec.task.id.clone(), st));
                }
            }
        }
        out
    }

    pub fn stale_services_for_run(&self, run_id: &str) -> BTreeMap<String, Vec<String>> {
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for w in self.map.values() {
            let Some(consumers) = w.owners.get(run_id) else {
                continue;
            };
            if !w.spec.notify_only {
                continue;
            }
            let is_pending = w.state.lock().unwrap_or_else(|e| e.into_inner()).status == "pending";
            if !is_pending {
                continue;
            }
            let seq = w.stale_seq.load(std::sync::atomic::Ordering::Acquire);
            for svc in consumers {
                let cleared = w
                    .cleared_stale
                    .get(&(run_id.to_string(), svc.clone()))
                    .copied()
                    .unwrap_or(0);
                if cleared < seq {
                    let entry = out.entry(svc.clone()).or_default();
                    if !entry.contains(&w.spec.task.id) {
                        entry.push(w.spec.task.id.clone());
                    }
                }
            }
        }
        for tasks in out.values_mut() {
            tasks.sort();
        }
        out
    }

    /// Marks `notifyOnly` staleness cleared for `(run_id, service_id)` after that service restarts.
    pub fn clear_stale_for_service(&mut self, run_id: &str, service_id: &str) {
        let mut changed = false;
        for w in self.map.values_mut() {
            let owns_svc = w
                .owners
                .get(run_id)
                .is_some_and(|consumers| consumers.iter().any(|c| c == service_id));
            if !owns_svc || !w.spec.notify_only {
                continue;
            }
            let seq = w.stale_seq.load(std::sync::atomic::Ordering::Acquire);
            w.cleared_stale
                .insert((run_id.to_string(), service_id.to_string()), seq);
            changed = true;
            refresh_pending_status(w);
        }
        if changed {
            let next = self.settled_tx.borrow().wrapping_add(1);
            let _ = self.settled_tx.send(next);
        }
    }

    /// Clears `notifyOnly` staleness for every run referencing `service_id` on the matching deployment key.
    pub fn clear_stale_for_matching_runs(
        &mut self,
        runs: &[RunRecord],
        service_id: &str,
        pane_dep_key: &runtree_protocol::DeploymentKey,
    ) {
        for run in runs {
            if run
                .try_service_key(service_id)
                .is_some_and(|k| k == *pane_dep_key)
            {
                self.clear_stale_for_service(&run.id, service_id);
            }
        }
    }

    /// Compare effective inputs, ignoring presentation and ownership metadata.
    /// Only stable field names may leave the daemon, never environment values.
    pub fn check(
        &self,
        run_id: &str,
        spec: &TaskSubscription,
        reconcile: bool,
    ) -> RuntreeResult<bool> {
        validate_subscription_interval(spec)?;
        let Some(worker) = self.map.get(&spec.task.lock_key) else {
            return Ok(true);
        };
        let old = &worker.spec;
        let (a, b) = (&old.task, &spec.task);
        let mut changed = Vec::new();
        let mut compare = |field, differs| {
            if differs {
                changed.push(field);
            }
        };
        compare("dir", a.cwd != b.cwd);
        compare("command", a.command != b.command);
        compare("file", a.file != b.file);
        compare("shell", a.shell != b.shell);
        compare("envFrom", a.env_from != b.env_from);
        compare("dependsOn", a.depends_on != b.depends_on);
        compare("timeout", a.timeout_ms != b.timeout_ms);
        compare("confirm", a.confirm != b.confirm);
        let env_changed = a
            .env
            .iter()
            .filter(|(k, _)| k.as_str() != "PATH")
            .ne(b.env.iter().filter(|(k, _)| k.as_str() != "PATH"));
        compare("env", env_changed);
        let a_path = a
            .env
            .get("PATH")
            .map(|p| crate::pty_manager::normalize_path_for_fingerprint(p));
        let b_path = b
            .env
            .get("PATH")
            .map(|p| crate::pty_manager::normalize_path_for_fingerprint(p));
        compare("env.PATH", a_path != b_path);
        match (&a.check, &b.check) {
            (Some(x), Some(y)) => {
                compare("check.command", x.command != y.command);
                compare("check.skipOn", x.skip_on != y.skip_on);
                compare("check.runOn", x.run_on != y.run_on);
                compare("check.shell", x.shell != y.shell);
                compare("check.timeout", x.timeout != y.timeout);
            }
            (None, None) => {}
            _ => compare("check", true),
        }
        compare("watch.paths", old.paths != spec.paths);
        compare("watch.ignore", old.ignore != spec.ignore);
        compare(
            "watch.useGitignore",
            old.use_gitignore != spec.use_gitignore,
        );
        compare("watch.debounce", old.debounce_ms != spec.debounce_ms);
        compare("watch.notifyOnly", old.notify_only != spec.notify_only);
        compare("interval", old.interval_ms != spec.interval_ms);
        if changed.is_empty() {
            return Ok(false);
        }
        let exclusive = worker.owners.len() == 1 && worker.owners.contains_key(run_id);
        if reconcile && exclusive {
            return Ok(true);
        }
        let owners: Vec<_> = worker.owners.keys().cloned().collect();
        let hint = if exclusive {
            "Repeat `runtree start` with the same selection to replace its subscription. `wt setup` alone cannot change an active subscription."
        } else {
            "Inspect `runtree status --active --compact --json`. Restore compatible settings and PATH or stop conflicting owners by ID."
        };
        Err(RuntreeError::new(
            "TASK_CONFIG_CHANGED",
            format!(
                "Task `{}` conflicts with active run(s) {}: {}",
                spec.task.id,
                owners.join(", "),
                changed.join(", ")
            ),
            ExitCode::Conflict,
        )
        .with_detail("runId", run_id.into())
        .with_detail("scope", serde_json::json!(spec.task.scope))
        .with_detail("task", spec.task.id.clone().into())
        .with_detail("owners", serde_json::json!(owners))
        .with_detail("changedFields", serde_json::json!(changed))
        .with_hint(hint))
    }

    pub fn snapshot(&self, mut run: RunRecord) -> RunRecord {
        run.tasks.clear();
        for w in self.map.values().filter(|w| w.owners.contains_key(&run.id)) {
            let mut state = w.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
            state.owners = w.owners.len();
            run.tasks.insert(w.spec.task.id.clone(), state);
        }
        run.stale_services = self.stale_services_for_run(&run.id);
        run
    }

    pub fn forget(&mut self, id: &str) {
        self.map.retain(|_, w| {
            w.owners.remove(id);
            w.cleared_stale.retain(|(rid, _), _| rid != id);
            if !w.owners.is_empty() {
                refresh_pending_status(w);
                true
            } else {
                false
            }
        });
    }

    pub fn plan_updates(
        &self,
        run_id: &str,
        specs: &[TaskSubscription],
    ) -> RuntreeResult<Vec<bool>> {
        let mut need_watcher = Vec::with_capacity(specs.len());
        for spec in specs {
            need_watcher.push(self.check(run_id, spec, true)?);
        }
        Ok(need_watcher)
    }

    pub fn apply_prepared(
        &mut self,
        run: &RunRecord,
        specs: Option<Vec<PreparedSubscription>>,
    ) -> RuntreeResult<()> {
        let Some(specs) = specs else {
            // Partial stop: use recorded consumers, even if the config disappeared.
            self.map.retain(|_, w| {
                if let Some(ids) = w.owners.get_mut(&run.id) {
                    ids.retain(|id| run.origins.contains_key(id));
                    if ids.is_empty() {
                        w.owners.remove(&run.id);
                    }
                }
                w.cleared_stale
                    .retain(|(rid, svc), _| rid != &run.id || run.origins.contains_key(svc));
                if !w.owners.is_empty() {
                    refresh_pending_status(w);
                    true
                } else {
                    false
                }
            });
            return Ok(());
        };
        // Validate every claim before touching prior claims; watchers were opened off-lock.
        let mut pending = Vec::new();
        let mut claims = BTreeMap::new();
        for mut item in specs {
            let key = item.spec.task.lock_key.clone();
            claims.insert(key.clone(), std::mem::take(&mut item.spec.consumers));
            if self.check(&run.id, &item.spec, true)? {
                let watcher = match item.watcher {
                    Some(w) => Some(w),
                    None if !item.spec.paths.is_empty() => subscribe(&item.spec, &item.events)?,
                    None => None,
                };
                pending.push((key, item.spec, item.events, watcher));
            }
        }
        for (key, spec, events, watcher) in pending {
            let state = Arc::new(Mutex::new(TaskStatus {
                status: if spec.paths.is_empty() {
                    "scheduled"
                } else {
                    "watching"
                }
                .into(),
                scope: spec.task.scope,
                watching: !spec.paths.is_empty(),
                scheduled: spec.interval_ms.is_some(),
                owners: 0,
                error_code: None,
                failure_phase: None,
                failure: None,
            }));
            let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let stale_seq = Arc::new(std::sync::atomic::AtomicU64::new(0));
            let spec = Arc::new(spec);
            let handle = tokio::spawn(drive(
                spec.clone(),
                events.clone(),
                watcher,
                state.clone(),
                busy.clone(),
                stale_seq.clone(),
                self.settled_tx.clone(),
            ));
            self.map.insert(
                key,
                Worker {
                    spec,
                    owners: BTreeMap::new(),
                    state,
                    events,
                    busy,
                    stale_seq,
                    cleared_stale: BTreeMap::new(),
                    handle,
                },
            );
        }
        self.map.retain(|key, w| {
            if let Some(consumers) = claims.remove(key) {
                let prev = w.owners.insert(run.id.clone(), consumers.clone());
                if w.spec.notify_only {
                    let seq = w.stale_seq.load(std::sync::atomic::Ordering::Acquire);
                    if seq > 0 {
                        // A freshly attached run/consumer observed current inputs on start and
                        // should not inherit prior staleness from another owner's earlier watch event.
                        for svc in &consumers {
                            let already_owned =
                                prev.as_ref().is_some_and(|p| p.iter().any(|s| s == svc));
                            if !already_owned {
                                w.cleared_stale
                                    .entry((run.id.clone(), svc.clone()))
                                    .or_insert(seq);
                            }
                        }
                    }
                }
                w.cleared_stale
                    .retain(|(rid, svc), _| rid != &run.id || consumers.iter().any(|c| c == svc));
            } else {
                w.owners.remove(&run.id);
                w.cleared_stale.retain(|(rid, _), _| rid != &run.id);
            }
            if !w.owners.is_empty() {
                refresh_pending_status(w);
                true
            } else {
                false
            }
        });
        Ok(())
    }
}

#[derive(Default)]
struct Events {
    // Notify retains one permit, so a busy task has at most one pending evaluation.
    changed: Notify,
    rearm: std::sync::atomic::AtomicBool,
    event_seq: std::sync::atomic::AtomicU64,
    settled_seq: std::sync::atomic::AtomicU64,
}

/// Only VCS and runtree internal metadata directories are ignored unconditionally.
/// Repository build/dependency directories are excluded via `.gitignore` (`useGitignore: true`)
/// and explicit `watch.ignore` patterns.
const DEFAULT_IGNORED_DIRS: &[&str] = &[".git", ".runtree"];

const MAX_WATCH_DIRS: usize = 4_096;

#[derive(Debug, Clone)]
struct IgnoreRule {
    base_dir: PathBuf,
    pattern: String,
    negated: bool,
    dir_only: bool,
    anchored: bool,
}

#[derive(Debug, Clone)]
struct WatchIgnoreMatcher {
    cwd: PathBuf,
    explicit_dir_names: std::collections::BTreeSet<String>,
    gitignore_rules: Vec<IgnoreRule>,
    explicit_rules: Vec<IgnoreRule>,
    loaded_gitignore_dirs: std::collections::BTreeSet<PathBuf>,
}

fn parse_ignore_pattern(base_dir: &Path, raw_line: &str) -> Option<IgnoreRule> {
    let trimmed = raw_line.trim_end_matches('\r');
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let mut pat = trimmed.trim();
    if pat.is_empty() || pat.starts_with('#') {
        return None;
    }
    let negated = if let Some(rest) = pat.strip_prefix('!') {
        pat = rest;
        true
    } else {
        false
    };
    // Unescape gitignore leading `\#` or `\!` literal prefixes.
    if let Some(rest) = pat.strip_prefix("\\#") {
        pat = rest;
        return build_ignore_rule(base_dir, &format!("#{pat}"), negated);
    }
    if let Some(rest) = pat.strip_prefix("\\!") {
        pat = rest;
        return build_ignore_rule(base_dir, &format!("!{pat}"), negated);
    }
    build_ignore_rule(base_dir, pat, negated)
}

fn build_ignore_rule(base_dir: &Path, raw_pat: &str, negated: bool) -> Option<IgnoreRule> {
    let mut pat = raw_pat;
    let dir_only = if let Some(rest) = pat.strip_suffix('/') {
        pat = rest;
        true
    } else {
        false
    };
    let mut anchored = false;
    if let Some(rest) = pat.strip_prefix('/') {
        pat = rest;
        anchored = true;
    } else if let Some(rest) = pat.strip_prefix("./") {
        pat = rest;
        anchored = true;
    }
    while let Some(rest) = pat.strip_prefix("./") {
        pat = rest;
    }
    if pat.is_empty() {
        return None;
    }
    let has_slash = pat.contains('/');
    Some(IgnoreRule {
        base_dir: base_dir.to_path_buf(),
        pattern: pat.to_string(),
        negated,
        dir_only,
        anchored: anchored || has_slash,
    })
}

const MAX_GLOB_PATTERN_CHARS: usize = 512;
const MAX_GLOB_TEXT_CHARS: usize = 4096;
const MAX_GITIGNORE_BYTES: u64 = 1024 * 1024;
const MAX_GITIGNORE_RULES: usize = 10_000;

/// Iterative O(|P| * |T|) glob matcher supporting `*` (non-`/`), `**` (including `**/`), and `?`
/// (non-`/`), using O(|T|) scratch memory and bounded lengths to prevent CPU/RAM DoS.
fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    if p.len() > MAX_GLOB_PATTERN_CHARS || t.len() > MAX_GLOB_TEXT_CHARS {
        return false;
    }
    let tlen = t.len();
    let mut cur = vec![false; tlen + 1];
    let mut next = vec![false; tlen + 1];
    cur[0] = true;

    let mut pi = 0usize;
    while pi < p.len() {
        next.fill(false);
        if pi + 1 < p.len() && p[pi] == '*' && p[pi + 1] == '*' {
            let mut after_stars = pi + 2;
            while after_stars < p.len() && p[after_stars] == '*' {
                after_stars += 1;
            }
            if after_stars < p.len() && p[after_stars] == '/' {
                // `**/` matches zero or more path segments ending at `/`.
                let mut seen = false;
                for k in 0..=tlen {
                    if cur[k] {
                        seen = true;
                        next[k] = true;
                    }
                    if seen && k > 0 && t[k - 1] == '/' {
                        next[k] = true;
                    }
                }
                pi = after_stars + 1;
            } else {
                // `**` matches any sequence of characters (including `/`).
                let mut seen = false;
                for k in 0..=tlen {
                    if cur[k] {
                        seen = true;
                    }
                    if seen {
                        next[k] = true;
                    }
                }
                pi = after_stars;
            }
        } else if p[pi] == '*' {
            // `*` matches zero or more non-`/` characters.
            let mut active = false;
            for k in 0..=tlen {
                if k > 0 && t[k - 1] == '/' {
                    active = false;
                }
                if cur[k] {
                    active = true;
                }
                if active {
                    next[k] = true;
                }
            }
            pi += 1;
        } else {
            let pc = p[pi];
            for k in 0..tlen {
                if cur[k] && ((pc == '?' && t[k] != '/') || pc == t[k]) {
                    next[k + 1] = true;
                }
            }
            pi += 1;
        }
        std::mem::swap(&mut cur, &mut next);
        if !cur.iter().any(|&b| b) {
            return false;
        }
    }
    cur[tlen]
}

impl IgnoreRule {
    fn matches(&self, path: &Path, is_dir: bool) -> bool {
        let Ok(rel) = path.strip_prefix(&self.base_dir) else {
            return false;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str.is_empty() {
            return false;
        }
        if self.anchored {
            if self.negated {
                return (!self.dir_only || is_dir) && glob_match(&self.pattern, &rel_str);
            }
            if (!self.dir_only || is_dir) && glob_match(&self.pattern, &rel_str) {
                return true;
            }
            // Non-negated anchored patterns (e.g. `build/`, `/build`, `src/generated`) also ignore
            // descendants inside matching ancestor directories.
            for anc in rel.ancestors().skip(1) {
                let s = anc.to_string_lossy().replace('\\', "/");
                if !s.is_empty() && glob_match(&self.pattern, &s) {
                    return true;
                }
            }
            return false;
        }

        // Unanchored pattern (e.g. `*.log`, `tmp/`).
        let comps: Vec<String> = rel
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        if comps.is_empty() {
            return false;
        }
        if self.negated {
            // Negation applies only to the path itself, never transitively to descendants via ancestors.
            return (!self.dir_only || is_dir)
                && comps
                    .last()
                    .is_some_and(|seg| glob_match(&self.pattern, seg));
        }
        let check_len = if self.dir_only && !is_dir {
            comps.len().saturating_sub(1)
        } else {
            comps.len()
        };
        comps[..check_len]
            .iter()
            .any(|seg| glob_match(&self.pattern, seg))
    }
}

impl WatchIgnoreMatcher {
    fn build(cwd: &Path, watch_paths: &[String], ignore: &[String], use_gitignore: bool) -> Self {
        let mut explicit_dir_names = std::collections::BTreeSet::new();
        for raw in watch_paths {
            for comp in Path::new(raw).components() {
                if let std::path::Component::Normal(os) = comp {
                    explicit_dir_names.insert(os.to_string_lossy().into_owned());
                }
            }
        }
        let mut explicit_rules = Vec::new();
        for pat in ignore {
            if let Some(rule) = parse_ignore_pattern(cwd, pat) {
                explicit_rules.push(rule);
            }
        }
        let mut matcher = Self {
            cwd: cwd.to_path_buf(),
            explicit_dir_names,
            gitignore_rules: Vec::new(),
            explicit_rules,
            loaded_gitignore_dirs: std::collections::BTreeSet::new(),
        };
        if use_gitignore {
            // Walk upward to git root (if any) so root `.gitignore` applies before deeper ones.
            let mut dirs = Vec::new();
            let mut cur = Some(cwd);
            while let Some(d) = cur {
                dirs.push(d.to_path_buf());
                if d.join(".git").exists() {
                    break;
                }
                cur = d.parent();
            }
            dirs.reverse();
            for d in dirs {
                matcher.load_dir_gitignore(&d);
            }
        }
        matcher
    }

    fn load_dir_gitignore(&mut self, dir: &Path) {
        use std::io::Read;

        if !self.loaded_gitignore_dirs.insert(dir.to_path_buf()) {
            return;
        }
        if self.gitignore_rules.len() >= MAX_GITIGNORE_RULES {
            return;
        }
        let gi = dir.join(".gitignore");
        let Ok(file) = std::fs::File::open(&gi) else {
            return;
        };
        let mut buf = Vec::new();
        if file
            .take(MAX_GITIGNORE_BYTES)
            .read_to_end(&mut buf)
            .is_err()
        {
            return;
        }
        let content = String::from_utf8_lossy(&buf);
        for line in content.lines() {
            if self.gitignore_rules.len() >= MAX_GITIGNORE_RULES {
                break;
            }
            if let Some(rule) = parse_ignore_pattern(dir, line) {
                self.gitignore_rules.push(rule);
            }
        }
    }

    fn load_intermediate_gitignores(&mut self, target_dir: &Path) {
        if let Ok(rel) = target_dir.strip_prefix(&self.cwd) {
            let mut cur = self.cwd.clone();
            for comp in rel.components() {
                if let std::path::Component::Normal(os) = comp {
                    cur.push(os);
                    self.load_dir_gitignore(&cur);
                }
            }
        } else {
            self.load_dir_gitignore(target_dir);
        }
    }

    fn is_ignored(&self, path: &Path, is_dir: bool) -> bool {
        // Default ignored internal dirs checked strictly relative to `cwd` (never ancestors above `cwd`).
        let rel_for_defaults = path.strip_prefix(&self.cwd).unwrap_or(Path::new(""));
        let comps: Vec<String> = rel_for_defaults
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        let dir_check_len = if is_dir {
            comps.len()
        } else {
            comps.len().saturating_sub(1)
        };
        let mut ignored = comps[..dir_check_len].iter().any(|seg| {
            DEFAULT_IGNORED_DIRS.contains(&seg.as_str()) && !self.explicit_dir_names.contains(seg)
        });
        for rule in &self.gitignore_rules {
            if rule.matches(path, is_dir) {
                ignored = !rule.negated;
            }
        }
        for rule in &self.explicit_rules {
            if rule.matches(path, is_dir) {
                ignored = !rule.negated;
            }
        }
        ignored
    }
}

fn collect_unignored_dirs(
    root: &Path,
    matcher: &mut WatchIgnoreMatcher,
    use_gitignore: bool,
    out: &mut std::collections::BTreeSet<PathBuf>,
) {
    if use_gitignore {
        matcher.load_intermediate_gitignores(root);
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if out.len() >= MAX_WATCH_DIRS {
            break;
        }
        if !out.insert(dir.clone()) {
            continue;
        }
        if use_gitignore {
            matcher.load_dir_gitignore(&dir);
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            // Skip symlinks to prevent directory traversal cycles.
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            let p = entry.path();
            if matcher.is_ignored(&p, true) {
                continue;
            }
            stack.push(p);
        }
    }
}

fn subscribe(
    spec: &TaskSubscription,
    events: &Arc<Events>,
) -> RuntreeResult<Option<RecommendedWatcher>> {
    if spec.paths.is_empty() {
        return Ok(None);
    }
    let fail = || {
        RuntreeError::new(
            "TASK_WATCH_FAILED",
            format!("Cannot watch paths for `{}`", spec.task.id),
            ExitCode::GeneralError,
        )
        .with_detail("task", spec.task.id.clone().into())
        .with_hint("Check the task directory, watch paths and filesystem watch limits.")
    };
    let cwd = Path::new(&spec.task.cwd)
        .canonicalize()
        .map_err(|_| fail())?;
    let paths: Vec<_> = spec.paths.iter().map(|p| cwd.join(p)).collect();
    let mut matcher =
        WatchIgnoreMatcher::build(&cwd, &spec.paths, &spec.ignore, spec.use_gitignore);
    let mut roots = BTreeMap::<PathBuf, bool>::new();
    for path in &paths {
        // Watch parents too: editors replace files with rename, and a removed
        // directory needs a new subscription when it comes back.
        let parent = path
            .ancestors()
            .skip(1)
            .find(|p| p.is_dir())
            .unwrap_or(&cwd);
        roots.entry(parent.to_owned()).or_insert(false);
        if path.is_dir() {
            roots.insert(path.clone(), true);
        }
    }

    // Walk unignored subdirectories on all platforms so nested `.gitignore` files are loaded
    // consistently (and on Linux, to register each unignored directory non-recursively).
    let mut watched_dirs = std::collections::BTreeSet::new();
    for (path, recursive) in &roots {
        if *recursive {
            collect_unignored_dirs(path, &mut matcher, spec.use_gitignore, &mut watched_dirs);
        } else {
            if spec.use_gitignore {
                matcher.load_intermediate_gitignores(path);
            }
            watched_dirs.insert(path.clone());
        }
    }

    let events = events.clone();
    let matcher = Arc::new(matcher);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let mut rearm = true;
        if let Ok(event) = event
            && !event.need_rescan()
        {
            if matches!(event.kind, EventKind::Access(_)) {
                return;
            }
            let is_removed_folder = matches!(
                event.kind,
                EventKind::Remove(notify::event::RemoveKind::Folder)
            );
            let relevant_paths: Vec<&PathBuf> = event
                .paths
                .iter()
                .filter(|p| {
                    let is_ancestor_of_root = paths.iter().any(|root| root.starts_with(p));
                    if is_ancestor_of_root {
                        return true;
                    }
                    let inside_root = paths.iter().any(|root| p.starts_with(root));
                    if !inside_root {
                        return false;
                    }
                    !matcher.is_ignored(p, p.is_dir() || is_removed_folder)
                })
                .collect();
            if relevant_paths.is_empty() {
                return;
            }
            let new_dir_appeared = matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Modify(notify::event::ModifyKind::Name(_))
            ) && relevant_paths.iter().any(|p| p.is_dir());
            rearm = new_dir_appeared
                || relevant_paths
                    .iter()
                    .any(|p| paths.iter().any(|root| root.starts_with(p)));
        }
        if rearm {
            events
                .rearm
                .store(true, std::sync::atomic::Ordering::Release);
        }
        events
            .event_seq
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        events.changed.notify_one();
    })
    .map_err(|_| fail())?;

    #[cfg(target_os = "linux")]
    {
        for dir in watched_dirs {
            if let Err(err) = watcher.watch(&dir, RecursiveMode::NonRecursive) {
                let is_missing_subdir = !roots.contains_key(&dir)
                    && (matches!(err.kind, notify::ErrorKind::PathNotFound)
                        || matches!(
                            &err.kind,
                            notify::ErrorKind::Io(ioe)
                                if ioe.kind() == std::io::ErrorKind::NotFound
                        ));
                if !is_missing_subdir {
                    return Err(fail());
                }
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = watched_dirs;
        for (path, recursive) in roots {
            watcher
                .watch(
                    &path,
                    if recursive {
                        RecursiveMode::Recursive
                    } else {
                        RecursiveMode::NonRecursive
                    },
                )
                .map_err(|_| fail())?;
        }
    }
    Ok(Some(watcher))
}

const MAX_TRIGGER_INTERVAL_MS: u64 = 365 * 24 * 60 * 60 * 1_000;

fn validate_subscription_interval(spec: &TaskSubscription) -> RuntreeResult<()> {
    if spec.interval_ms == Some(0) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!(
                "Task \"{}\" interval must be greater than 0ms",
                spec.task.id
            ),
            ExitCode::InvalidArgs,
        )
        .with_hint("Use a positive interval duration such as `5s` or `1m`."));
    }
    Ok(())
}

async fn drive(
    spec: Arc<TaskSubscription>,
    events: Arc<Events>,
    mut watcher: Option<RecommendedWatcher>,
    state: Arc<Mutex<TaskStatus>>,
    busy: Arc<std::sync::atomic::AtomicBool>,
    stale_seq: Arc<std::sync::atomic::AtomicU64>,
    settled_tx: tokio::sync::watch::Sender<u64>,
) {
    let mut interval = spec.interval_ms.map(|ms| {
        let clamped = ms.clamp(1, MAX_TRIGGER_INTERVAL_MS);
        let duration = Duration::from_millis(clamped);
        let start = tokio::time::Instant::now()
            .checked_add(duration)
            .unwrap_or_else(tokio::time::Instant::now);
        let mut timer = tokio::time::interval_at(start, duration);
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        timer
    });
    let debounce = Duration::from_millis(spec.debounce_ms);
    loop {
        let change = async {
            events.changed.notified().await;
            while tokio::time::timeout(debounce, events.changed.notified())
                .await
                .is_ok()
            {}
        };
        let tick = async {
            if let Some(timer) = &mut interval {
                timer.tick().await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        let notify_only = tokio::select! {
            _ = change => spec.notify_only,
            _ = tick => false,
        };
        let target_seq = events.event_seq.load(std::sync::atomic::Ordering::SeqCst);
        busy.store(true, std::sync::atomic::Ordering::SeqCst);
        if events
            .rearm
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            let spec_c = Arc::clone(&spec);
            let events_c = Arc::clone(&events);
            let rearm_res = tokio::task::spawn_blocking(move || subscribe(&spec_c, &events_c))
                .await
                .unwrap_or_else(|e| {
                    Err(RuntreeError::new(
                        "TASK_WATCH_FAILED",
                        format!("Failed re-arming task file watcher: {e}"),
                        ExitCode::GeneralError,
                    ))
                });
            match rearm_res {
                Ok(new) => watcher = new,
                Err(e) => {
                    {
                        let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                        s.status = "failed".into();
                        s.error_code = Some(e.code.clone());
                        s.failure_phase = Some("watch".into());
                        s.failure = Some(Box::new(e));
                    }
                    events
                        .settled_seq
                        .store(target_seq, std::sync::atomic::Ordering::SeqCst);
                    busy.store(false, std::sync::atomic::Ordering::SeqCst);
                    let next = settled_tx.borrow().wrapping_add(1);
                    let _ = settled_tx.send(next);
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    events
                        .rearm
                        .store(true, std::sync::atomic::Ordering::Release);
                    events.changed.notify_one();
                    continue;
                }
            }
        }
        let result = crate::orchestrator::evaluate_task(&spec.task, notify_only, |status| {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            s.status = status.into();
            s.error_code = None;
            s.failure_phase = None;
            s.failure = None;
        })
        .await;
        {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            s.watching = watcher.is_some();
            match result {
                Ok(result) => {
                    s.status = result.status.into();
                    if notify_only && s.status == "pending" {
                        stale_seq.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                    }
                }
                Err(error) => {
                    s.status = "failed".into();
                    s.error_code = Some(error.code.clone());
                    s.failure_phase = error
                        .details
                        .as_ref()
                        .and_then(|d| d.get("phase")?.as_str())
                        .map(str::to_owned);
                    s.failure = Some(Box::new(error));
                }
            }
        }
        events
            .settled_seq
            .store(target_seq, std::sync::atomic::Ordering::SeqCst);
        busy.store(false, std::sync::atomic::Ordering::SeqCst);
        let next = settled_tx.borrow().wrapping_add(1);
        let _ = settled_tx.send(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtree_protocol::ServiceScope;

    fn sample_spec(path: &str, extra_env: Option<(&str, &str)>) -> TaskSubscription {
        let mut env = BTreeMap::from([("PATH".to_string(), path.to_string())]);
        if let Some((k, v)) = extra_env {
            env.insert(k.to_string(), v.to_string());
        }
        TaskSubscription {
            task: ResolvedTask {
                id: "sync".into(),
                description: None,
                command: "true".into(),
                file: None,
                shell: None,
                dir: ".".into(),
                cwd: ".".into(),
                env,
                tainted_env_keys: Default::default(),
                env_from: None,
                depends_on: vec![],
                timeout_ms: 1_000,
                confirm: false,
                scope: ServiceScope::Worktree,
                lock_key: "task:Worktree:sync:/repo".into(),
                check: None,
                sensitive: Default::default(),
            },
            sensitive: Default::default(),
            consumers: vec!["app".into()],
            paths: vec![],
            ignore: vec![],
            use_gitignore: true,
            debounce_ms: 250,
            notify_only: false,
            interval_ms: None,
        }
    }

    #[tokio::test]
    async fn check_reports_env_and_path_independently() {
        let base = sample_spec("/usr/bin", Some(("MODE", "one")));
        let mut workers = Workers::default();
        let state = Arc::new(Mutex::new(TaskStatus {
            status: "watching".into(),
            scope: ServiceScope::Worktree,
            watching: false,
            scheduled: false,
            owners: 1,
            error_code: None,
            failure_phase: None,
            failure: None,
        }));
        workers.map.insert(
            base.task.lock_key.clone(),
            Worker {
                spec: Arc::new(base),
                owners: BTreeMap::from([("run-a".into(), vec!["app".into()])]),
                state,
                events: Arc::new(Events::default()),
                busy: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                stale_seq: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                cleared_stale: BTreeMap::new(),
                handle: tokio::spawn(async {}),
            },
        );

        let path_only = sample_spec("/custom/bin", Some(("MODE", "one")));
        let err = workers.check("run-b", &path_only, true).unwrap_err();
        assert_eq!(
            err.details.unwrap()["changedFields"],
            serde_json::json!(["env.PATH"])
        );

        let env_only = sample_spec("/usr/bin", Some(("MODE", "two")));
        let err = workers.check("run-b", &env_only, true).unwrap_err();
        assert_eq!(
            err.details.unwrap()["changedFields"],
            serde_json::json!(["env"])
        );
    }

    #[test]
    fn watch_ignore_matcher_handles_defaults_gitignore_globs_and_negation() {
        let tmp = tempfile::TempDir::new().unwrap();
        // Place the checkout under a directory named `build` to verify ancestor names above `cwd`
        // never drop watches.
        let root = tmp.path().join("build").join("repo");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("pkg")).unwrap();
        std::fs::write(
            root.join(".gitignore"),
            "# comment\n\\#literal.txt\n*.log\n!important.log\ngenerated/\nsrc/codegen\n/root-only.txt\nout/\n!out/\n",
        )
        .unwrap();
        std::fs::write(root.join("pkg/.gitignore"), "*.gen\n").unwrap();

        let mut matcher = WatchIgnoreMatcher::build(
            &root,
            &[".".into()],
            &["**/*.tmp".into(), "scratch/".into()],
            true,
        );
        let mut dirs = std::collections::BTreeSet::new();
        collect_unignored_dirs(&root, &mut matcher, true, &mut dirs);

        // Technology-agnostic defaults (VCS & runtree internals only), strictly relative to cwd
        assert!(matcher.is_ignored(&root.join(".git/HEAD"), false));
        assert!(matcher.is_ignored(&root.join(".runtree/tmp"), false));
        assert!(!matcher.is_ignored(&root.join("src/main.rs"), false));
        assert!(!matcher.is_ignored(&root.join("pkg/app.rs"), false));
        // Escaped literal `#` and nested `.gitignore`
        assert!(matcher.is_ignored(&root.join("#literal.txt"), false));
        assert!(matcher.is_ignored(&root.join("pkg/schema.gen"), false));
        // .gitignore + negation + multi-segment dir without trailing slash
        assert!(matcher.is_ignored(&root.join("app.log"), false));
        assert!(!matcher.is_ignored(&root.join("important.log"), false));
        assert!(matcher.is_ignored(&root.join("generated/out.rs"), false));
        assert!(matcher.is_ignored(&root.join("src/codegen/types.rs"), false));
        assert!(matcher.is_ignored(&root.join("root-only.txt"), false));
        assert!(!matcher.is_ignored(&root.join("sub/root-only.txt"), false));
        // Negated `!out/` must not un-ignore descendants inside `out/`
        assert!(!matcher.is_ignored(&root.join("out"), true));
        assert!(matcher.is_ignored(&root.join("out/debug.log"), false));
        // Explicit ignore
        assert!(matcher.is_ignored(&root.join("src/a/foo.tmp"), false));
        assert!(matcher.is_ignored(&root.join("scratch/data.bin"), false));
    }

    #[tokio::test]
    async fn stale_services_surface_pending_notify_only_tasks_and_clear_on_restart() {
        let mut spec = sample_spec("/usr/bin", None);
        spec.paths = vec!["src".into()];
        spec.notify_only = true;
        let mut workers = Workers::default();
        let state = Arc::new(Mutex::new(TaskStatus {
            status: "pending".into(),
            scope: ServiceScope::Worktree,
            watching: true,
            scheduled: false,
            owners: 1,
            error_code: None,
            failure_phase: None,
            failure: None,
        }));
        workers.map.insert(
            spec.task.lock_key.clone(),
            Worker {
                spec: Arc::new(spec),
                owners: BTreeMap::from([("run-a".into(), vec!["api".into(), "web".into()])]),
                state: state.clone(),
                events: Arc::new(Events::default()),
                busy: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                stale_seq: Arc::new(std::sync::atomic::AtomicU64::new(1)),
                cleared_stale: BTreeMap::new(),
                handle: tokio::spawn(async {}),
            },
        );

        let stale = workers.stale_services_for_run("run-a");
        assert_eq!(stale.get("api"), Some(&vec!["sync".to_string()]));
        assert_eq!(stale.get("web"), Some(&vec!["sync".to_string()]));

        // Restarting `api` clears staleness for `api` while keeping `web` stale.
        workers.clear_stale_for_service("run-a", "api");
        let stale2 = workers.stale_services_for_run("run-a");
        assert!(!stale2.contains_key("api"));
        assert_eq!(stale2.get("web"), Some(&vec!["sync".to_string()]));
        assert_eq!(state.lock().unwrap().status, "pending");

        // Restarting `web` clears the remaining stale consumer and resets worker status to watching.
        workers.clear_stale_for_service("run-a", "web");
        assert!(workers.stale_services_for_run("run-a").is_empty());
        assert_eq!(state.lock().unwrap().status, "watching");
    }

    #[tokio::test]
    async fn watched_task_subscription_preserves_sensitive_redaction_across_rpc_roundtrip() {
        let mut spec = sample_spec(
            "/usr/bin",
            Some(("PLAIN_ALIAS", "renamed-secret-canary-99")),
        );
        spec.task.command = "echo $PLAIN_ALIAS >&2; exit 1".into();
        spec.sensitive.record_secret("renamed-secret-canary-99");
        // Simulate IPC round-trip (ResolvedTask.sensitive is #[serde(skip)]).
        let wire = serde_json::to_string(&spec).unwrap();
        let mut restored: TaskSubscription = serde_json::from_str(&wire).unwrap();
        restored.task.sensitive = restored.sensitive.clone();

        let err = crate::orchestrator::evaluate_task(&restored.task, false, |_| {})
            .await
            .unwrap_err();
        let serialized = serde_json::to_string(&err).unwrap();
        assert!(
            !serialized.contains("renamed-secret-canary-99"),
            "leaked renamed secret in watched task failure: {serialized}"
        );
        assert!(serialized.contains("***REDACTED***"), "{serialized}");
    }

    #[test]
    fn zero_interval_subscription_is_rejected() {
        let mut spec = sample_spec("/usr/bin", None);
        spec.interval_ms = Some(0);
        let workers = Workers::default();
        let err = workers.check("run-a", &spec, false).unwrap_err();
        assert_eq!(err.code, "CONFIG_INVALID");
    }

    #[test]
    fn glob_match_handles_standard_and_pathological_patterns_linearly() {
        assert!(glob_match("src/**/mod.rs", "src/a/b/c/mod.rs"));
        assert!(glob_match("*.log", "error.log"));
        assert!(!glob_match("*.log", "error.txt"));
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "a/c"));

        // Pathological backtracking input that would explode an exponential recursive matcher.
        let pattern = "**/**/**/**/**/**/**/**/**/**/**/**/**/**/**/**a";
        let text = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        assert!(!glob_match(pattern, text));
    }
}
