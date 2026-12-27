use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

use runtree_core::config::load_config;
use runtree_core::resolver::{EnvFilePreview, ResolveOptions};

use runtree_core::worktrees::{HydrateOptions, hydrate_worktree};
use runtree_protocol::{ExitCode, ResolvedDeployment, RuntreeError, RuntreeResult};

use crate::output::{self, outln, print_json_ok, should_emit_json};

use crate::cli_args::{Commands, InspectAction};
use crate::worktree::{task_phases, task_preview};
use crate::{RunContext, eval_env_commands_cli, init, target};

pub(crate) async fn handle_explain_cmd(
    run: RunContext<'_>,
    cmd: Commands,
) -> RuntreeResult<ExitCode> {
    let RunContext {
        ctx,
        wt,
        wt_path,
        repo_root,
        g_env,
        g_json,
        g_quiet,
        g_cfg,
        select,
        ..
    } = run;

    match cmd {
        Commands::Explain {
            services,
            compact,
            verbose,
            no_tls,
        } => {
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            let catalog = runtree_core::composition::catalog(&loaded.config);
            let request = target::composition_request_with_hint(
                &catalog,
                g_env,
                services,
                select,
                Some(runtree_core::composition::PresetHint::Flag {
                    command: "runtree explain",
                    suffix: "",
                }),
            )?;
            let plan = catalog.compose(&request)?;
            let id = runtree_core::composition::run_id(&ctx.repo_root, &wt.path, &plan.key());
            let runtime_tls_override =
                runtree_core::runtime::detect_runtime_environment(&loaded.config.routing)
                    .tls_override;
            let effective_https = if no_tls {
                false
            } else {
                runtime_tls_override.unwrap_or(loaded.config.routing.https)
            };
            let tls_disabled_override = no_tls || (loaded.config.routing.https && !effective_https);
            if should_emit_json(g_json) {
                if compact {
                    let mut services_map = serde_json::Map::new();
                    for svc_id in &plan.startup_order {
                        let s = &plan.services[svc_id];
                        let env = plan.environment(&loaded.config.services, svc_id);
                        let mut entry = serde_json::Map::new();
                        entry.insert("environment".into(), json!(plan.selections[svc_id]));
                        entry.insert("ownership".into(), json!(s.ownership));
                        entry.insert("scope".into(), json!(s.scope));
                        if let Some(url) = plan.resolved_endpoint(svc_id).or(env.url.as_deref()) {
                            entry.insert("url".into(), json!(url));
                        }
                        if s.reuse_external_declared {
                            entry.insert("reuseExternalDeclared".into(), json!(true));
                        }
                        if !s.waits_for.is_empty() {
                            entry.insert("waitsFor".into(), json!(s.waits_for));
                        }
                        if !s.requires.is_empty() {
                            entry.insert("requires".into(), json!(s.requires));
                        }
                        if !s.reads_from.is_empty() {
                            entry.insert("readsFrom".into(), json!(s.reads_from));
                        }
                        if !s.optional_reads.is_empty() {
                            entry.insert("optionalReads".into(), json!(s.optional_reads));
                        }
                        if !s.export_inputs.is_empty() {
                            entry.insert("exportInputs".into(), json!(s.export_inputs));
                        }
                        let reads_contexts: BTreeSet<&str> = s
                            .context_reads
                            .keys()
                            .filter_map(|r| r.split('.').nth(1))
                            .collect();
                        if !reads_contexts.is_empty() {
                            entry.insert("readsContexts".into(), json!(reads_contexts));
                        }
                        if !s.task_requires.is_empty() {
                            entry.insert("taskRequires".into(), json!(s.task_requires));
                        }
                        let binds: BTreeMap<&str, &str> = env
                            .bind
                            .iter()
                            .filter_map(|(k, v)| Some((k.as_str(), v.as_deref()?)))
                            .collect();
                        if !binds.is_empty() {
                            entry.insert("binds".into(), json!(binds));
                        }
                        for (phase, tasks) in task_phases(env) {
                            if !tasks.is_empty() {
                                entry.insert(phase.into(), json!(tasks));
                            }
                        }
                        if catalog.protected(env) {
                            entry.insert("protected".into(), json!(true));
                        }
                        services_map.insert(svc_id.clone(), serde_json::Value::Object(entry));
                    }
                    let mut payload = json!({
                        "compact": true,
                        "id": id,
                        "worktree": wt.slug,
                        "selections": plan.selections,
                        "services": services_map,
                        "startupOrder": plan.startup_order,
                        "launchWaves": plan.launch_waves(),
                        "confirmRequired": !plan.protected.is_empty(),
                    });
                    if tls_disabled_override {
                        payload["routingHttps"] = json!(false);
                    }
                    if let Some(preset) = &plan.preset {
                        payload["preset"] = json!(preset);
                    }
                    if !plan.contexts.is_empty() {
                        payload["contexts"] = json!(plan.contexts);
                    }
                    if plan.services.values().any(|s| !s.export_inputs.is_empty()) {
                        payload["valueOrder"] = json!(plan.value_order);
                    }
                    let prep = plan.preparation(&loaded.config);
                    if !prep.is_empty() {
                        payload["prepare"] = json!(prep);
                    }
                    let prereq_count = runtree_core::composition::applicable_prerequisite_count(
                        &loaded.config,
                        &plan,
                    );
                    if prereq_count > 0 {
                        payload["prerequisitesCount"] = json!(prereq_count);
                    }
                    let verify_count =
                        runtree_core::composition::applicable_verify_count(&loaded.config, &plan);
                    if verify_count > 0 {
                        payload["verifyCount"] = json!(verify_count);
                    }
                    if !plan.protected.is_empty() {
                        payload["protected"] = json!(plan.protected);
                    }
                    if !loaded.user_config_warnings.is_empty() {
                        payload["userConfigWarnings"] = json!(loaded.user_config_warnings);
                    }
                    print_json_ok(payload, &[]);
                } else {
                    let prereq_count = runtree_core::composition::applicable_prerequisite_count(
                        &loaded.config,
                        &plan,
                    );
                    let verify_count =
                        runtree_core::composition::applicable_verify_count(&loaded.config, &plan);
                    let mut payload = json!({
                        "id": id, "worktree": wt.slug, "preset": plan.preset,
                        "selections": plan.selections, "services": plan.services,
                        "startupOrder": plan.startup_order, "launchWaves": plan.launch_waves(),
                        "valueOrder": plan.value_order,
                        "prepare": task_preview(&loaded.config,&plan.preparation(&loaded.config)),
                        "prerequisitesCount": prereq_count,
                        "verifyCount": verify_count,
                        "confirmRequired": !plan.protected.is_empty(), "protected": plan.protected,
                        "userConfigWarnings": loaded.user_config_warnings,
                    });
                    if tls_disabled_override {
                        payload["routingHttps"] = json!(false);
                    }
                    if !plan.contexts.is_empty() {
                        payload["contexts"] = json!(plan.contexts);
                    }
                    for (id, name) in &plan.selections {
                        let env = plan.environment(&loaded.config.services, id);
                        payload["services"][id]["environment"] = json!(name);
                        for (phase, tasks) in task_phases(env) {
                            if !tasks.is_empty() {
                                let ids = tasks.iter().map(String::as_str).collect::<Vec<_>>();
                                payload["services"][id][phase] =
                                    json!(task_preview(&loaded.config, &ids));
                            }
                        }
                    }
                    print_json_ok(payload, &[]);
                }
            } else if !g_quiet {
                output::print_explanation(
                    &wt.slug,
                    &id,
                    &loaded.config,
                    &plan,
                    verbose,
                    effective_https,
                );
                if tls_disabled_override {
                    let reason = if no_tls {
                        "--no-tls"
                    } else {
                        "RUNTREE_TLS=off"
                    };
                    outln!("Routing TLS: disabled ({reason})");
                }
                for id in &plan.startup_order {
                    let env = plan.environment(&loaded.config.services, id);
                    for (phase, tasks) in task_phases(env) {
                        for task in tasks {
                            let t = &loaded.config.tasks[task];
                            let watch = if t.watch.is_some() { ", watch" } else { "" };
                            let interval = t
                                .interval
                                .as_ref()
                                .map(|value| format!(", every {value}"))
                                .unwrap_or_default();
                            let scope = format!("{:?}", t.scope).to_lowercase();
                            outln!("{id} {phase}: {task} ({scope}{watch}{interval})");
                        }
                    }
                }
                let prereq_count =
                    runtree_core::composition::applicable_prerequisite_count(&loaded.config, &plan);
                if prereq_count > 0 {
                    let select_flags = plan
                        .selections
                        .iter()
                        .map(|(k, v)| format!("--select {k}={v}"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    outln!(
                        "Checks (prerequisites): {prereq_count} configured — run `runtree doctor --services {select_flags}`"
                    );
                }
                let verify_count =
                    runtree_core::composition::applicable_verify_count(&loaded.config, &plan);
                if verify_count > 0 {
                    outln!(
                        "Checks (verify): {verify_count} configured — runs after startup readiness (or via `runtree verify --id {id}`)"
                    );
                }
                for warning in loaded.user_config_warnings {
                    output::err_outln!("Warning: {warning}");
                }
            }
            Ok(ExitCode::Ok)
        }

        _ => unreachable!(),
    }
}

pub(crate) async fn handle_inspect_cmd(
    run: RunContext<'_>,
    cmd: Commands,
) -> RuntreeResult<ExitCode> {
    let RunContext {
        ctx,
        wt,
        wt_path,
        repo_root,
        g_json,
        g_quiet,
        g_cfg,
        ..
    } = run;

    match cmd {
        Commands::Inspect { action, compact } => {
            if let Some(InspectAction::Config {
                paths: true,
                compact: sub_compact,
                ..
            }) = &action
            {
                return init::inspect_paths(
                    wt_path,
                    repo_root,
                    g_cfg,
                    g_json,
                    g_quiet,
                    compact || *sub_compact,
                );
            }
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            match action {
                Some(InspectAction::Config {
                    paths: _,
                    service,
                    env,
                    compact: sub_compact,
                }) => {
                    let compact = compact || sub_compact;
                    let effective =
                        loaded.effective_config_view(service.as_deref(), env.as_deref())?;
                    let layers = loaded.layer_paths();
                    if should_emit_json(g_json) {
                        let scope = match (service.as_deref(), env.as_deref()) {
                            (Some(_), Some(_)) => "environment",
                            (Some(_), None) => "service",
                            _ => "config",
                        };
                        let mut payload = json!({
                            "mode": "config",
                            "scope": scope,
                            "layers": layers,
                            "sources": loaded.selection.paths.report(Some(&loaded.selection)),
                            "config": effective,
                        });
                        if compact {
                            payload["compact"] = json!(true);
                        }
                        if !loaded.user_config_warnings.is_empty() {
                            payload["userConfigWarnings"] = json!(loaded.user_config_warnings);
                        }
                        if let Some(svc) = &service {
                            payload["service"] = json!(svc);
                        }
                        if let Some(env_name) = &env {
                            payload["environment"] = json!(env_name);
                        }
                        print_json_ok(payload, &[]);
                    } else if !g_quiet {
                        for warning in &loaded.user_config_warnings {
                            output::err_outln!("Warning: {warning}");
                        }
                        output::writeln_stdout(&format!(
                            "# Effective configuration (layers: {})",
                            layers.join(" -> ")
                        ));
                        let yaml =
                            loaded.effective_config_yaml(service.as_deref(), env.as_deref())?;
                        output::write_stdout(&yaml);
                    }
                }
                Some(InspectAction::Diff {
                    left,
                    right,
                    preset_left,
                    preset_right,
                    service,
                    all,
                    configured,
                    allow_missing_env,
                    compact: sub_compact,
                }) => {
                    let compact = compact || sub_compact;
                    let catalog = runtree_core::composition::catalog(&loaded.config);
                    let build_req = |pairs: Vec<String>,
                                     preset: Option<String>,
                                     side: &str,
                                     preset_flag: &str|
                     -> RuntreeResult<runtree_core::composition::Request> {
                        if let Some(name) = preset {
                            Ok(runtree_core::composition::Request::Preset(name))
                        } else if !pairs.is_empty() {
                            catalog.explicit_request(
                                pairs.iter().map(String::as_str),
                                Some(runtree_core::composition::PresetHint::DiffSide {
                                    flag: preset_flag,
                                }),
                            )
                        } else {
                            Err(RuntreeError::new(
                                "INVALID_SELECTION",
                                format!("Missing {side} selection for `runtree inspect diff`"),
                                ExitCode::InvalidArgs,
                            )
                            .with_hint(
                                "Specify both sides with space-separated pairs: `runtree inspect diff api=local --vs api=local db=local --text` (or `--preset-left` / `--preset-right`).",
                            ))
                        }
                    };
                    let left_req = build_req(left, preset_left, "left", "--preset-left")?;
                    let right_req = build_req(right, preset_right, "right", "--preset-right")?;
                    let left_plan = catalog.compose(&left_req)?;
                    let right_plan = catalog.compose(&right_req)?;

                    let wt_setup_preview = if loaded.config.worktree.auto_hydrate {
                        Some(hydrate_worktree(
                            ctx,
                            &loaded.config,
                            Some(&loaded.config_path),
                            wt,
                            &HydrateOptions {
                                force: false,
                                only: None,
                                dry_run: true,
                                progress: Default::default(),
                                allow_main: false,
                                from_example: false,
                            },
                        )?)
                        .filter(|r| r.status != "skipped-main")
                    } else {
                        None
                    };

                    let resolve_side =
                        |plan: &runtree_core::composition::Composition,
                         env_cmd_values: BTreeMap<String, BTreeMap<String, String>>,
                         missing_env_cmds: Vec<String>|
                         -> RuntreeResult<(
                            ResolvedDeployment,
                            runtree_core::resolver::EnvironmentTrace,
                        )> {
                            let key = plan.key();
                            let mut preview = EnvFilePreview {
                                setup: wt_setup_preview.as_ref(),
                                ..Default::default()
                            };
                            let inputs = ResolveOptions {
                                allow_missing_required_env: allow_missing_env,
                                env_command_values: env_cmd_values,
                                missing_env_commands: missing_env_cmds,
                                ..Default::default()
                            };
                            let mut trace = runtree_core::resolver::EnvironmentTrace::default();
                            let resolved = runtree_core::resolver::resolve_inputs(
                                &loaded.config,
                                wt,
                                &key,
                                &ctx.repo_root,
                                &inputs,
                                Some(&mut preview),
                                Some(&mut trace),
                            )?;
                            if !configured {
                                for s in &resolved.services {
                                    for (k, ov) in &s.launch_overrides {
                                        let prop = match ov.source.as_str() {
                                            "route.bindHost" => "bindHost",
                                            "route.hostVar" => "hostname",
                                            _ => "port",
                                        };
                                        trace.planned_route_override(&s.id, k, prop);
                                    }
                                }
                            }
                            Ok((resolved, trace))
                        };

                    let (l_cmd_vals, l_cmd_missing) = eval_env_commands_cli(
                        &loaded.config,
                        &ctx.repo_root,
                        wt,
                        &left_plan.key(),
                        false,
                        allow_missing_env,
                    )
                    .await?;
                    let (r_cmd_vals, r_cmd_missing) = eval_env_commands_cli(
                        &loaded.config,
                        &ctx.repo_root,
                        wt,
                        &right_plan.key(),
                        false,
                        allow_missing_env,
                    )
                    .await?;
                    let (l_resolved, l_trace) =
                        resolve_side(&left_plan, l_cmd_vals, l_cmd_missing)?;
                    let (r_resolved, r_trace) =
                        resolve_side(&right_plan, r_cmd_vals, r_cmd_missing)?;

                    let include_unchanged_vals = all || (should_emit_json(g_json) && !compact);
                    let diff = runtree_core::diff::compare_resolutions(
                        &runtree_core::diff::DiffSide {
                            plan: &left_plan,
                            resolved: &l_resolved,
                            trace: &l_trace,
                        },
                        &runtree_core::diff::DiffSide {
                            plan: &right_plan,
                            resolved: &r_resolved,
                            trace: &r_trace,
                        },
                        &loaded.config,
                        service.as_deref(),
                        configured,
                        include_unchanged_vals,
                    )?;
                    if should_emit_json(g_json) {
                        let mut payload = json!(diff);
                        payload["mode"] = json!("diff");
                        if compact {
                            payload["compact"] = json!(true);
                        }
                        print_json_ok(payload, &[]);
                    } else if !g_quiet {
                        output::print_selection_diff(&diff, all);
                    }
                }
                None | Some(InspectAction::Design { .. }) => {
                    let compact =
                        compact || matches!(action, Some(InspectAction::Design { compact: true }));
                    let report = runtree_core::inspect::inspect_design(&loaded.config);
                    if should_emit_json(g_json) {
                        if compact {
                            let mut coverage = json!({
                                "serviceCount": report.coverage.service_count,
                                "environmentCount": report.coverage.environment_count,
                                "presetCount": report.coverage.preset_count,
                                "exhaustive": report.coverage.exhaustive,
                                "bounded": report.coverage.bounded,
                                "validCompositions": report.coverage.valid_compositions,
                                "protectedCompositions": report.coverage.protected_compositions,
                                "representativeCommands": report
                                    .coverage
                                    .representative_compositions
                                    .iter()
                                    .map(|r| r.command.as_str())
                                    .collect::<Vec<_>>(),
                            });
                            if report.coverage.process_free_compositions > 0 {
                                coverage["processRunningCompositions"] =
                                    json!(report.coverage.process_running_compositions);
                                coverage["processFreeCompositions"] =
                                    json!(report.coverage.process_free_compositions);
                            }
                            if let Some(space) = report.coverage.search_space {
                                coverage["searchSpace"] = json!(space);
                            }
                            if !report.coverage.unreachable_environments.is_empty() {
                                coverage["unreachableEnvironments"] =
                                    json!(report.coverage.unreachable_environments);
                            }
                            let mut payload = json!({
                                "compact": true,
                                "mode": "design",
                                "project": report.project,
                                "coverage": coverage,
                            });
                            if !report.observations.is_empty() {
                                payload["observations"] = json!(report.observations);
                            }
                            if !report.contexts.is_empty() {
                                let ctx_summary: BTreeMap<_, _> = report
                                    .contexts
                                    .iter()
                                    .map(|(id, c)| {
                                        let recs: BTreeMap<_, _> = c
                                            .records
                                            .iter()
                                            .map(|(r, d)| {
                                                (
                                                    r.as_str(),
                                                    json!({
                                                        "confirm": d.confirm,
                                                        "boundBy": d.bound_by,
                                                        "mixedProtection": d.mixed_protection,
                                                    }),
                                                )
                                            })
                                            .collect();
                                        let mut ctx_obj = json!({
                                            "records": recs,
                                            "readers": c.readers,
                                        });
                                        if !c.unbound_siblings.is_empty() {
                                            ctx_obj["unboundSiblings"] = json!(c.unbound_siblings);
                                        }
                                        if !c.consumers_only.is_empty() {
                                            ctx_obj["consumersOnly"] = json!(c.consumers_only);
                                        }
                                        (id.as_str(), ctx_obj)
                                    })
                                    .collect();
                                payload["contexts"] = json!(ctx_summary);
                            }
                            if !report.deferred_issues.is_empty() {
                                payload["deferredIssues"] = json!(report.deferred_issues);
                            }
                            print_json_ok(payload, &[]);
                        } else {
                            let mut payload = json!(report);
                            payload["mode"] = json!("design");
                            print_json_ok(payload, &[]);
                        }
                    } else if !g_quiet {
                        output::print_design_inspection(&report);
                    }
                }
            }
            Ok(ExitCode::Ok)
        }

        _ => unreachable!(),
    }
}
