//! One in-memory worker per scoped task. Only active run records own workers.
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use runtree_protocol::{
    ExitCode, ResolvedDeployment, RunRecord, RuntreeConfig, RuntreeError, RuntreeResult,
    TaskStatus, TaskSubscription, parse_duration_ms,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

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
            let mut task = if env.prepare.contains(id) {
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
            // A daemon may have started from a different terminal.
            if let Ok(path) = std::env::var("PATH") {
                task.env.entry("PATH".into()).or_insert(path);
            }
            let watch = cfg.watch.as_ref().map(|w| w.options());
            tasks.insert(
                id.clone(),
                TaskSubscription {
                    task,
                    consumers: vec![service.clone()],
                    paths: watch.as_ref().map(|w| w.paths.to_vec()).unwrap_or_default(),
                    debounce_ms: watch
                        .as_ref()
                        .and_then(|w| w.debounce.as_deref())
                        .map(parse_duration_ms)
                        .transpose()?
                        .unwrap_or(250),
                    notify_only: watch.is_some_and(|w| w.notify_only),
                    interval_ms: cfg.interval.as_deref().map(parse_duration_ms).transpose()?,
                },
            );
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

impl Workers {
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

    pub fn update(
        &mut self,
        run: &RunRecord,
        specs: Option<Vec<TaskSubscription>>,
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
        // Validate every claim and open all native watches before touching prior claims.
        let mut pending = Vec::new();
        let mut claims = BTreeMap::new();
        for mut spec in specs {
            let key = spec.task.lock_key.clone();
            claims.insert(key.clone(), std::mem::take(&mut spec.consumers));
            if let Some(worker) = self.0.get(&key) {
                if serde_json::to_value(&spec).unwrap()
                    != serde_json::to_value(&*worker.spec).unwrap()
                {
                    return Err(RuntreeError::new("TASK_CONFIG_CHANGED",
                        format!("Task `{}` already has different active settings",spec.task.id),ExitCode::Conflict)
                        .with_detail("task",spec.task.id.into())
                        .with_hint("Use the original inputs and PATH, stop the owners, or isolate the task with scope: run."));
                }
            } else {
                let events = Arc::new(Events::default());
                let watcher = subscribe(&spec, &events)?;
                pending.push((key, spec, events, watcher));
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
            match subscribe(&spec, &events) {
                Ok(new) => watcher = new,
                Err(e) => {
                    {
                        let mut s = state.lock().unwrap();
                        s.status = "failed".into();
                        s.error_code = Some(e.code);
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
        })
        .await;
        let mut s = state.lock().unwrap();
        s.watching = watcher.is_some();
        match result {
            Ok(result) => s.status = result.status.into(),
            Err(error) => {
                s.status = "failed".into();
                s.error_code = Some(error.code);
            }
        }
    }
}
