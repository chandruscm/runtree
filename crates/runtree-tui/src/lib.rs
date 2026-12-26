#![forbid(unsafe_code)]
#![warn(clippy::print_stdout, clippy::print_stderr)]

pub mod app;
pub mod composer;
pub mod input;
pub mod menu;
pub mod pane_view;
pub mod ui;

pub use app::{TuiLaunchOptions, run_tui};

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use runtree_protocol::{
        AgentOrigin, DeploymentStatus, PaneInfo, PaneKind, RepoStatusSnapshot, ServiceOrigin,
        ServiceRuntimeStatus, ServiceScope, ServiceState, SplitLayout, WorktreeInfo,
        WorktreeStatusGroup,
    };
    use std::collections::{BTreeMap, HashMap};

    #[test]
    fn encodes_terminal_keys_and_ctrl_backslash_exit() {
        assert_eq!(
            input::encode_key_event(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(vec![0x03])
        );
        assert_eq!(
            input::encode_key_event(&KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
            Some(b"\x1b[A".to_vec())
        );
        assert!(input::is_exit_input_mode(&KeyEvent::new(
            KeyCode::Char('\\'),
            KeyModifiers::CONTROL
        )));
    }

    #[test]
    fn renders_fullscreen_workspace_with_split_panes_and_hit_regions() {
        let wt = WorktreeInfo {
            path: "/tmp/demo".into(),
            head: "abc123".into(),
            branch: Some("main".into()),
            slug: "main".into(),
            is_main: true,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Main,
        };
        let p_runner = PaneInfo {
            pane_id: "p1".into(),
            deployment_id: "rt-demo-main-local".into(),
            repo_root: "/tmp/demo".into(),
            worktree_slug: "main".into(),
            worktree_path: "/tmp/demo".into(),
            env_name: "local".into(),
            service_id: "api".into(),
            scope: ServiceScope::Run,
            name: "runner".into(),
            kind: PaneKind::Runner,
            transport: runtree_protocol::PaneTransport::Pty,
            cwd: "/tmp/demo".into(),
            command: "uvicorn main:app".into(),
            pid: Some(1234),
            running: true,
            exit_code: None,
            cols: 60,
            rows: 20,
            size_pct: Some(60),
            route_port: Some(4100),
            allocated_ports: BTreeMap::new(),
            health: None,
            consecutive_failures: 0,
            last_healthy_at: None,
            last_health_error: None,
            restart_count: 0,
            telemetry: None,
        };
        let p_shell = PaneInfo {
            pane_id: "p2".into(),
            name: "shell".into(),
            kind: PaneKind::Shell,
            command: "/bin/zsh".into(),
            size_pct: Some(40),
            ..p_runner.clone()
        };

        let snapshot = RepoStatusSnapshot {
            project: "demo".into(),
            repo_root: "/tmp/demo".into(),
            config_path: "/tmp/demo/runtree.yaml".into(),
            default_preset: Some("local".into()),
            available_presets: vec!["local".into(), "staging".into()],
            daemon_running: true,
            daemon_pid: Some(999),
            proxy_listening: true,
            proxy_url: Some("http://127.0.0.1:1356".into()),
            worktrees: vec![WorktreeStatusGroup {
                config_sources: vec!["repository".into()],
                worktree: wt,
                config_path: Some("/tmp/demo/runtree.yaml".into()),
                config_error: None,
                project: Some("demo".into()),
                default_preset: Some("local".into()),
                available_presets: vec!["local".into(), "staging".into()],
                deployments: vec![DeploymentStatus {
                    tasks: Default::default(),
                    selections: Default::default(),
                    preset: None,
                    worktree_slug: "main".into(),
                    worktree_path: "/tmp/demo".into(),
                    branch: Some("main".into()),
                    origin: AgentOrigin::Main,
                    is_main: true,
                    env_name: "local".into(),
                    active: true,
                    starting: false,
                    deployment_id: "rt-demo-main-local".into(),
                    running_count: 1,
                    total_count: 1,
                    missing_required_env_files: vec![],
                    missing_required_env_vars: vec![],
                    last_verify: None,
                    cursor: None,
                    services: vec![ServiceRuntimeStatus {
                        environment: "local".into(),
                        ownership: "managed".into(),
                        id: "api".into(),
                        scope: ServiceScope::Run,
                        layout: SplitLayout::Horizontal,
                        state: ServiceState::Running,
                        origin: ServiceOrigin::Runtree,
                        pid: Some(1234),
                        port: Some(4100),
                        allocated_ports: BTreeMap::new(),
                        origin_url: Some("http://api.demo.localhost:1356".into()),
                        url: Some("http://api.demo.localhost:1356".into()),
                        hostname: Some("api.demo.localhost".into()),
                        deployment_id: "rt-demo-main-local".into(),
                        panes: vec![p_runner, p_shell],
                        external_command: None,
                        shared_owners: None,
                        links: vec![],
                        health: None,
                        consecutive_failures: 0,
                        last_healthy_at: None,
                        last_health_error: None,
                        restart_count: 0,
                        startup_readiness: None,
                        transport: Some(runtree_protocol::PaneTransport::Pty),
                        telemetry: None,
                        stale: false,
                        stale_tasks: vec![],
                    }],
                    links: vec![],
                }],
                has_active_deployments: true,
            }],
            active_deployment_count: 1,
            shared_owners: BTreeMap::new(),
            checked_at: "2026-12-11T00:00:00Z".into(),
        };

        let mut bufs = HashMap::new();
        let mut b1 = pane_view::LocalPaneBuffer::new(60, 20);
        b1.push_bytes(b"API READY ON 4100\r\n");
        bufs.insert("p1".into(), b1);
        let mut b2 = pane_view::LocalPaneBuffer::new(40, 20);
        b2.push_bytes(b"zsh % echo hi\r\nhi\r\n");
        bufs.insert("p2".into(), b2);

        let mut hits = ui::HitRegions::default();
        let backend = TestBackend::new(120, 34);
        let mut terminal = Terminal::new(backend).unwrap();
        let filtered = vec![0usize];
        let tasks = vec![];
        let modal = ui::ActiveModal::None;
        let view = ui::UiStateView {
            snapshot: &snapshot,
            filtered_wt_indices: &filtered,
            selected_wt_pos: 0,
            selected_dep_idx: 0,
            selected_svc_idx: 0,
            compare_svc_idx: 0,
            focused_pane_id: Some("p1"),
            focus: ui::FocusArea::Pane,
            input_mode: true,
            zoomed: false,
            compare_mode: false,
            mouse_enabled: true,
            filter_text: "",
            status_message: "Ready",
            busy_label: None,
            modal: &modal,
            task_ids: &tasks,
            pane_buffers: &bufs,
        };

        terminal
            .draw(|f| ui::draw_workspace(f, &view, &mut hits))
            .unwrap();
        assert!(!hits.toolbar_buttons.is_empty());
        assert_eq!(hits.panes.len(), 2);
        assert_eq!(hits.worktree_rows.len(), 1);
        assert_eq!(hits.service_rows.len(), 1);

        // Verify live PTY text actually rendered into the TestBackend buffer!
        let rendered: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(rendered.contains("API READY ON 4100"));
        assert!(rendered.contains("zsh % echo hi"));
        assert!(rendered.contains("[s] Start"));
        assert!(rendered.contains("MODE: INPUT"));

        // Verify local scrollback clamping & tiny terminal safety
        let mut sb = pane_view::LocalPaneBuffer::new(40, 6);
        for i in 0..40 {
            sb.push_bytes(format!("line-{i}\r\n").as_bytes());
        }
        sb.scroll_up(15);
        assert!(sb.scroll_offset > 0);
        sb.reset_scroll();
        assert_eq!(sb.scroll_offset, 0);

        let tiny_backend = TestBackend::new(18, 6);
        let mut tiny_term = Terminal::new(tiny_backend).unwrap();
        tiny_term
            .draw(|f| ui::draw_workspace(f, &view, &mut hits))
            .unwrap();

        let mut workspace = snapshot.clone();
        let mut unconfigured = workspace.worktrees[0].clone();
        unconfigured.worktree.slug = "caller".into();
        unconfigured.worktree.path = "caller".into();
        unconfigured.config_path = None;
        unconfigured.deployments.clear();
        unconfigured.has_active_deployments = false;
        let mut idle = unconfigured.clone();
        idle.worktree.path = "idle".into();
        idle.config_path = Some("/tmp/idle/runtree.yaml".into());
        workspace.worktrees.insert(0, idle);
        workspace.worktrees.insert(0, unconfigured);
        assert_eq!(app::initial_worktree(&workspace, "caller", None), 2);
        assert_eq!(app::initial_worktree(&workspace, "caller", Some("idle")), 1);
        assert_eq!(app::initial_worktree(&workspace, "idle", None), 1);
        workspace.worktrees.pop();
        assert_eq!(app::initial_worktree(&workspace, "caller", None), 1);
    }
}
