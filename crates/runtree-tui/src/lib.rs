pub mod app;
pub mod composer;
pub mod input;
pub mod palette;
pub mod pane_view;
pub mod ui;

pub use app::{TuiLaunchOptions, run_tui};

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use runtree_protocol::{
        AgentOrigin, DeploymentStatus, PaneInfo, PaneKind, RepoStatusSnapshot, ResolvedLink,
        ServiceOrigin, ServiceRuntimeStatus, ServiceScope, ServiceState, SplitLayout, WorktreeInfo,
        WorktreeStatusGroup,
    };
    use std::collections::{BTreeMap, HashMap};

    fn sample_snapshot() -> RepoStatusSnapshot {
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
        };
        let p_shell = PaneInfo {
            pane_id: "p2".into(),
            name: "shell".into(),
            kind: PaneKind::Shell,
            command: "/bin/zsh".into(),
            size_pct: Some(40),
            ..p_runner.clone()
        };

        let links = vec![
            ResolvedLink {
                id: "app".into(),
                label: "app".into(),
                url: "http://demo.localhost:1356".into(),
                app: None,
                service_id: Some("api".into()),
            },
            ResolvedLink {
                id: "db".into(),
                label: "db".into(),
                url: "postgres://127.0.0.1:5432/demo_main".into(),
                app: Some("TablePlus".into()),
                service_id: None,
            },
        ];

        RepoStatusSnapshot {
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
                    deployment_id: "rt-demo-main-local".into(),
                    running_count: 1,
                    total_count: 1,
                    missing_required_env_files: vec![],
                    missing_required_env_vars: vec![],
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
                    }],
                    links,
                }],
                has_active_deployments: true,
            }],
            active_deployment_count: 1,
            shared_owners: BTreeMap::new(),
            checked_at: "2026-12-15T00:00:00Z".into(),
        }
    }

    fn assert_no_rgb_colors(buf: &ratatui::buffer::Buffer) {
        for cell in &buf.content {
            assert!(
                !matches!(cell.fg, Color::Rgb(_, _, _)),
                "unexpected hardcoded RGB fg color: {:?}",
                cell.fg
            );
            assert!(
                !matches!(cell.bg, Color::Rgb(_, _, _)),
                "unexpected hardcoded RGB bg color: {:?}",
                cell.bg
            );
        }
    }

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
    fn renders_framed_top_tabs_sidebar_borderless_splits_and_solid_footer() {
        let snapshot = sample_snapshot();
        let mut bufs = HashMap::new();
        let mut b1 = pane_view::LocalPaneBuffer::new(60, 20);
        b1.push_bytes(b"API READY ON 4100\r\n");
        bufs.insert("p1".into(), b1);
        let mut b2 = pane_view::LocalPaneBuffer::new(40, 20);
        b2.push_bytes(b"zsh % echo hi\r\nhi\r\n");
        bufs.insert("p2".into(), b2);

        let mut hits = ui::HitRegions::default();
        let backend = TestBackend::new(140, 38);
        let mut terminal = Terminal::new(backend).unwrap();
        let filtered = vec![0usize];
        let tasks = vec![("migrate".to_string(), Some("Run DB migrations".to_string()))];
        let modal = ui::ActiveModal::None;
        let view = ui::UiStateView {
            snapshot: &snapshot,
            filtered_wt_indices: &filtered,
            selected_wt_pos: 0,
            selected_dep_idx: 0,
            selected_svc_idx: 0,
            compare_svc_idx: 0,
            focused_pane_id: Some("p1"),
            focus: ui::FocusArea::Worktrees,
            input_mode: false,
            zoomed: false,
            compare_mode: false,
            rail_hidden: false,
            mouse_enabled: true,
            filter_text: "",
            status_message: "",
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
        assert_eq!(hits.service_tabs.len(), 1);
        assert_eq!(hits.link_rows.len(), 2);

        let buffer = terminal.backend().buffer();
        assert_no_rgb_colors(buffer);

        // Verify bottom footer row uses solid ANSI DarkGray background across full width
        for x in 0..140u16 {
            let cell = &buffer[(x, 37)];
            assert_eq!(cell.bg, Color::DarkGray, "footer cell ({x}, 37) must have DarkGray bg");
        }

        let rendered: String = buffer.content.iter().map(|c| c.symbol()).collect();
        assert!(rendered.contains("runtree / demo"));
        assert!(rendered.contains("1 ● api :4100"));
        assert!(rendered.contains("Worktrees"));
        assert!(rendered.contains("Routes & Links"));
        assert!(rendered.contains("TablePlus"));
        assert!(rendered.contains("API READY ON 4100"));
        assert!(rendered.contains("zsh % echo hi"));
        assert!(rendered.contains("local ▾"));
        assert!(rendered.contains("^p palette"));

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

    #[test]
    fn renders_command_palette_and_compose_overlays_with_pure_ansi() {
        let snapshot = sample_snapshot();
        let filtered = vec![0usize];
        let tasks = vec![("migrate".to_string(), Some("Run DB migrations".to_string()))];
        let bufs = HashMap::new();

        // Empty query returns grouped two-section command list
        let base = palette::build_palette_items(&snapshot, &filtered, 0, 0, 0, &tasks, "");
        assert!(base
            .iter()
            .any(|i| i.section == palette::PaletteSection::ServiceAndStack));
        assert!(base
            .iter()
            .any(|i| i.section == palette::PaletteSection::WorkspaceAndView));

        // Fuzzy search finds dynamic tasks, links, services, and worktrees
        let mig = palette::build_palette_items(&snapshot, &filtered, 0, 0, 0, &tasks, "mig");
        assert!(mig
            .iter()
            .any(|i| i.command == palette::PaletteCommand::RunTask("migrate".into())));
        let tp = palette::build_palette_items(&snapshot, &filtered, 0, 0, 0, &tasks, "tableplus");
        assert!(tp
            .iter()
            .any(|i| matches!(i.command, palette::PaletteCommand::OpenLink(_))));

        // Draw Command Palette overlay and assert pure ANSI + scrim + plain box
        let mut hits = ui::HitRegions::default();
        let backend = TestBackend::new(140, 38);
        let mut terminal = Terminal::new(backend).unwrap();
        let modal = ui::ActiveModal::CommandPalette {
            query: String::new(),
            selected: 0,
        };
        let view = ui::UiStateView {
            snapshot: &snapshot,
            filtered_wt_indices: &filtered,
            selected_wt_pos: 0,
            selected_dep_idx: 0,
            selected_svc_idx: 0,
            compare_svc_idx: 0,
            focused_pane_id: Some("p1"),
            focus: ui::FocusArea::Worktrees,
            input_mode: false,
            zoomed: false,
            compare_mode: false,
            rail_hidden: false,
            mouse_enabled: true,
            filter_text: "",
            status_message: "",
            busy_label: None,
            modal: &modal,
            task_ids: &tasks,
            pane_buffers: &bufs,
        };

        terminal
            .draw(|f| ui::draw_workspace(f, &view, &mut hits))
            .unwrap();

        let buffer = terminal.backend().buffer();
        assert_no_rgb_colors(buffer);

        // Background cell (top-left) should be dimmed by the monochrome DarkGray scrim
        assert_eq!(buffer[(0, 0)].fg, Color::DarkGray);
        assert_eq!(buffer[(0, 0)].bg, Color::Reset);

        let rendered: String = buffer.content.iter().map(|c| c.symbol()).collect();
        assert!(rendered.contains("Type a command, worktree, service, or link..."));
        assert!(rendered.contains("Service & Stack"));
        assert!(rendered.contains("Workspace & View"));
        assert!(rendered.contains("Restart service"));
        assert!(!rendered.contains("Command Palette"));

        // Draw Compose overlay inside the TUI frame and assert pure ANSI + scrim
        let cfg = runtree_core::scaffolder::starter_config("demo");
        let editor = composer::Composer::new(
            &cfg,
            "main",
            runtree_core::composition::catalog(&cfg).default_request(),
        );
        let compose_modal = ui::ActiveModal::Compose(editor);
        let compose_view = ui::UiStateView {
            modal: &compose_modal,
            ..view
        };
        terminal
            .draw(|f| ui::draw_workspace(f, &compose_view, &mut hits))
            .unwrap();

        let compose_buf = terminal.backend().buffer();
        assert_no_rgb_colors(compose_buf);
        assert_eq!(compose_buf[(0, 0)].fg, Color::DarkGray);
        let compose_rendered: String = compose_buf.content.iter().map(|c| c.symbol()).collect();
        assert!(compose_rendered.contains("Compose & Start"));
        assert!(compose_rendered.contains("Preset:"));
    }

    #[test]
    fn renders_active_tasks_in_rail_and_task_picker_and_respects_service_scopes() {
        let mut snapshot = sample_snapshot();
        let dep = &mut snapshot.worktrees[0].deployments[0];
        let mut wt_svc = dep.services[0].clone();
        wt_svc.id = "web".into();
        wt_svc.scope = ServiceScope::Worktree;
        wt_svc.port = Some(4200);
        wt_svc.panes.clear();
        let mut repo_svc = dep.services[0].clone();
        repo_svc.id = "db".into();
        repo_svc.scope = ServiceScope::Repository;
        repo_svc.port = Some(5432);
        repo_svc.panes.clear();
        dep.services.push(wt_svc);
        dep.services.push(repo_svc);
        dep.tasks.insert(
            "codegen".into(),
            runtree_protocol::TaskStatus {
                scope: ServiceScope::Worktree,
                status: "running".into(),
                watching: true,
                scheduled: false,
                owners: 1,
                error_code: None,
            },
        );
        dep.tasks.insert(
            "sync".into(),
            runtree_protocol::TaskStatus {
                scope: ServiceScope::Run,
                status: "failed".into(),
                watching: false,
                scheduled: true,
                owners: 1,
                error_code: Some("TASK_FAILED".into()),
            },
        );

        let bufs = HashMap::new();
        let filtered = vec![0usize];
        let tasks = vec![
            ("codegen".to_string(), Some("Watch codegen".to_string())),
            ("migrate".to_string(), Some("Run DB migrations".to_string())),
        ];
        let modal = ui::ActiveModal::None;
        let view = ui::UiStateView {
            snapshot: &snapshot,
            filtered_wt_indices: &filtered,
            selected_wt_pos: 0,
            selected_dep_idx: 0,
            selected_svc_idx: 0,
            compare_svc_idx: 0,
            focused_pane_id: Some("p1"),
            focus: ui::FocusArea::Worktrees,
            input_mode: false,
            zoomed: false,
            compare_mode: false,
            rail_hidden: false,
            mouse_enabled: true,
            filter_text: "",
            status_message: "",
            busy_label: None,
            modal: &modal,
            task_ids: &tasks,
            pane_buffers: &bufs,
        };

        let mut hits = ui::HitRegions::default();
        let backend = TestBackend::new(140, 38);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| ui::draw_workspace(f, &view, &mut hits))
            .unwrap();
        let buffer = terminal.backend().buffer();
        assert_no_rgb_colors(buffer);

        let rendered: String = buffer.content.iter().map(|c| c.symbol()).collect();
        // Run and Worktree scopes show :port; Repository scope hides :port
        assert!(rendered.contains("1 ● api :4100"));
        assert!(rendered.contains("2 ● web :4200"));
        assert!(rendered.contains("3 ● db "));
        assert!(!rendered.contains("3 ● db :5432"));
        // Conditional Tasks section appears in the left rail with live statuses
        assert!(rendered.contains(" Tasks"));
        assert!(rendered.contains("↻ codegen"));
        assert!(rendered.contains("running"));
        assert!(rendered.contains("↻ sync"));
        assert!(rendered.contains("failed"));

        // Task Picker modal shows live status for watched tasks and `run` for one-shot tasks
        let picker_modal = ui::ActiveModal::TaskPicker { selected: 0 };
        let picker_view = ui::UiStateView {
            modal: &picker_modal,
            ..view
        };
        terminal
            .draw(|f| ui::draw_workspace(f, &picker_view, &mut hits))
            .unwrap();
        let picker_buf = terminal.backend().buffer();
        assert_no_rgb_colors(picker_buf);
        let picker_rendered: String = picker_buf.content.iter().map(|c| c.symbol()).collect();
        assert!(picker_rendered.contains("↻ running"));
        assert!(picker_rendered.contains("run"));
    }
}
