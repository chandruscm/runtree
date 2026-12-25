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

#[derive(Default)]
pub struct Workers(BTreeMap<String, Worker>);

struct Worker {
    spec: Arc<TaskSubscription>,
    owners: BTreeMap<String, Vec<String>>,
    state: Arc<Mutex<TaskStatus>>,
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

impl Workers {
    /// Compare effective inputs, ignoring presentation and ownership metadata.
    /// Only stable field names may leave the daemon, never environment values.
    pub fn check(
        &self,
        run_id: &str,
        spec: &TaskSubscription,
        reconcile: bool,
    ) -> RuntreeResult<bool> {
        let Some(worker) = self.0.get(&spec.task.lock_key) else {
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
        for w in self.0.values().filter(|w| w.owners.contains_key(&run.id)) {
            let mut state = w.state.lock().unwrap().clone();
            state.owners = w.owners.len();
            run.tasks.insert(w.spec.task.id.clone(), state);
        }
        run
    }

    pub fn forget(&mut self, id: &str) {
        self.0.retain(|_, w| {
            w.owners.remove(id);
            !w.owners.is_empty()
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
            self.0.retain(|_, w| {
                if let Some(ids) = w.owners.get_mut(&run.id) {
                    ids.retain(|id| run.origins.contains_key(id));
                    if ids.is_empty() {
                        w.owners.remove(&run.id);
                    }
                }
                !w.owners.is_empty()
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
            let spec = Arc::new(spec);
            let handle = tokio::spawn(drive(spec.clone(), events, watcher, state.clone()));
            self.0.insert(
                key,
                Worker {
                    spec,
                    owners: BTreeMap::new(),
                    state,
                    handle,
                },
            );
        }
        self.0.retain(|key, w| {
            if let Some(consumers) = claims.remove(key) {
                w.owners.insert(run.id.clone(), consumers);
            } else {
                w.owners.remove(&run.id);
            }
            !w.owners.is_empty()
        });
        Ok(())
    }
}

#[derive(Default)]
struct Events {
    // Notify retains one permit, so a busy task has at most one pending evaluation.
    changed: Notify,
    rearm: std::sync::atomic::AtomicBool,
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
    let events = events.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let mut rearm = true;
        if let Ok(event) = event
            && !event.need_rescan()
        {
            if matches!(event.kind, EventKind::Access(_)) {
                return;
            }
            rearm = event
                .paths
                .iter()
                .any(|p| paths.iter().any(|root| root.starts_with(p)));
            if !rearm
                && !event
                    .paths
                    .iter()
                    .any(|p| paths.iter().any(|root| p.starts_with(root)))
            {
                return;
            }
        }
        if rearm {
            events
                .rearm
                .store(true, std::sync::atomic::Ordering::Release);
        }
        events.changed.notify_one();
    })
    .map_err(|_| fail())?;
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
    Ok(Some(watcher))
}

async fn drive(
    spec: Arc<TaskSubscription>,
    events: Arc<Events>,
    mut watcher: Option<RecommendedWatcher>,
    state: Arc<Mutex<TaskStatus>>,
) {
    let mut interval = spec.interval_ms.map(|ms| {
        let duration = Duration::from_millis(ms);
        let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + duration, duration);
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
                        let mut s = state.lock().unwrap();
                        s.status = "failed".into();
                        s.error_code = Some(e.code.clone());
                        s.failure_phase = Some("watch".into());
                        s.failure = Some(Box::new(e));
                    }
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
            let mut s = state.lock().unwrap();
            s.status = status.into();
            s.error_code = None;
            s.failure_phase = None;
            s.failure = None;
        })
        .await;
        let mut s = state.lock().unwrap();
        s.watching = watcher.is_some();
        match result {
            Ok(result) => s.status = result.status.into(),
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
        workers.0.insert(
            base.task.lock_key.clone(),
            Worker {
                spec: Arc::new(base),
                owners: BTreeMap::from([("run-a".into(), vec!["app".into()])]),
                state,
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
}
