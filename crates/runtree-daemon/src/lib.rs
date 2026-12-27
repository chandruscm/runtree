#![warn(clippy::print_stdout, clippy::print_stderr)]

pub mod client;
pub mod diagnostics;
pub mod live;
pub mod observation;
pub mod orchestrator;
pub mod port_allocator;
pub mod probes;
pub mod proxy;
pub mod pty_manager;
pub mod server;
pub mod stop;
pub mod subreaper;
pub mod telemetry;
pub mod tls;
mod triggers;

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as B64;
    use http::StatusCode;
    use runtree_protocol::{
        EnsureProxyRequest, PaneKind, RestartPolicy, RouteInfo, ServiceScope, SplitLaunchSpec,
        StartServiceRequest, StopSignal,
    };
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::broadcast;

    #[tokio::test]
    async fn cancelling_a_probe_releases_the_entire_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("child");
        let mut cmd = tokio::process::Command::new("/bin/sh");
        cmd.current_dir(dir.path())
            .args(["-c", "sleep 30 & echo $! > child; wait"]);
        let probe = tokio::spawn(probes::run_command_with_timeout(
            cmd,
            Duration::from_secs(60),
        ));
        let child = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(pid) = std::fs::read_to_string(&marker)
                    .ok()
                    .and_then(|s| s.trim().parse::<i32>().ok())
                {
                    break nix::unistd::Pid::from_raw(pid);
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("probe should start its child");
        assert!(nix::sys::signal::kill(child, None).is_ok());
        probe.abort();
        assert!(matches!(probe.await, Err(e) if e.is_cancelled()));
        tokio::time::timeout(Duration::from_secs(5), async {
            while nix::sys::signal::kill(child, None).is_ok() {
                // In minimal containers PID 1 may leave an exited orphan unreaped.
                #[cfg(target_os = "linux")]
                if std::fs::read_to_string(format!("/proc/{child}/stat"))
                    .is_ok_and(|s| s.contains(") Z "))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("cancelled probe left a running subprocess");
    }

    async fn spawn_echo_http_server(body: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let req_str = String::from_utf8_lossy(&buf[..n]);
                    if req_str.to_ascii_lowercase().contains("upgrade: websocket") {
                        let resp = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes()).await;
                        let mut frame = [0u8; 256];
                        if let Ok(rn) = stream.read(&mut frame).await
                            && rn > 0
                        {
                            let _ = stream.write_all(&frame[..rn]).await;
                        }
                    } else {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                    }
                });
            }
        });
        port
    }

    /// Allocates a collision-free loopback port outside the macOS/Linux OS ephemeral ranges
    /// (`32768..=65535`) so parallel tests in this binary never race over dropped port-0 sockets.
    pub(crate) fn ephemeral_port() -> u16 {
        use std::sync::atomic::{AtomicU16, Ordering};
        static NEXT_OFFSET: AtomicU16 = AtomicU16::new(0);
        const BASE: u16 = 20_000;
        const SPAN: u16 = 11_000;

        let pid_seed = (std::process::id() as u16).wrapping_mul(137);
        for _ in 0..SPAN {
            let offset = NEXT_OFFSET.fetch_add(1, Ordering::Relaxed);
            let candidate = BASE + (pid_seed.wrapping_add(offset) % SPAN);
            if std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, candidate)).is_ok()
                && std::net::TcpListener::bind((std::net::Ipv6Addr::LOCALHOST, candidate)).is_ok()
            {
                return candidate;
            }
        }
        panic!("exhausted test loopback port range");
    }

    #[tokio::test]
    async fn builtin_proxy_routes_http_websockets_and_detects_loops() {
        let upstream_a = spawn_echo_http_server("hello-main").await;
        let upstream_b = spawn_echo_http_server("hello-feat").await;

        let proxy = proxy::ProxyManager::new();
        let (_, _, proxy_port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: None,
                tld: None,
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();

        proxy.register_route(RouteInfo {
            hostname: "app.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: format!("http://app.localhost:{proxy_port}"),
            target_port: upstream_a,
            repo_root: "/tmp/r".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            pane_id: None,
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        });
        proxy.register_route(RouteInfo {
            hostname: "feat.app.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: format!("http://feat.app.localhost:{proxy_port}"),
            target_port: upstream_b,
            repo_root: "/tmp/r".into(),
            worktree_slug: "feat".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            pane_id: None,
            pid: None,
            https: false,
            is_default_fallback: false,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        // Route A
        let r1 = client
            .get(format!("http://127.0.0.1:{proxy_port}/"))
            .header("host", format!("app.localhost:{proxy_port}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r1.status(), StatusCode::OK);
        assert_eq!(r1.text().await.unwrap(), "hello-main");

        // Route B
        let r2 = client
            .get(format!("http://127.0.0.1:{proxy_port}/"))
            .header("host", format!("feat.app.localhost:{proxy_port}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r2.status(), StatusCode::OK);
        assert_eq!(r2.text().await.unwrap(), "hello-feat");

        // Loop detection (508)
        let r_loop = client
            .get(format!("http://127.0.0.1:{proxy_port}/"))
            .header("host", "app.localhost")
            .header("x-runtree-hops", "5")
            .send()
            .await
            .unwrap();
        assert_eq!(r_loop.status(), StatusCode::LOOP_DETECTED);
        let loop_text = r_loop.text().await.unwrap();
        assert!(loop_text.contains("destination Host header"));

        // Unknown host (404 listing active routes)
        let r_404 = client
            .get(format!("http://127.0.0.1:{proxy_port}/"))
            .header("host", "unknown.localhost")
            .send()
            .await
            .unwrap();
        assert_eq!(r_404.status(), StatusCode::NOT_FOUND);

        // WebSocket transparent 101 upgrade + bidirectional echo
        let mut ws_stream = TcpStream::connect(format!("127.0.0.1:{proxy_port}"))
            .await
            .unwrap();
        let upgrade_req = format!(
            "GET /ws HTTP/1.1\r\nHost: app.localhost:{proxy_port}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        );
        ws_stream.write_all(upgrade_req.as_bytes()).await.unwrap();
        let mut resp_buf = [0u8; 512];
        let n = ws_stream.read(&mut resp_buf).await.unwrap();
        let resp_head = String::from_utf8_lossy(&resp_buf[..n]);
        assert!(
            resp_head.contains("101 Switching Protocols"),
            "got: {resp_head}"
        );

        ws_stream.write_all(b"PING_WS_123").await.unwrap();
        let mut echo_buf = [0u8; 64];
        let en = ws_stream.read(&mut echo_buf).await.unwrap();
        assert_eq!(&echo_buf[..en], b"PING_WS_123");

        proxy.shutdown().await;
    }

    #[tokio::test]
    async fn pty_manager_spawns_runner_and_interactive_shell_splits() {
        let proxy = Arc::new(proxy::ProxyManager::new());
        let (tx, _rx) = broadcast::channel(256);
        let mgr = pty_manager::PtyManager::new(Arc::clone(&proxy), tx);

        let started = mgr
            .start_service(StartServiceRequest {
                sensitive: Default::default(),
                deployment_id: "rt-test-main-local".into(),
                repo_root: "/tmp".into(),
                worktree_slug: "main".into(),
                worktree_path: "/tmp".into(),
                env_name: "local".into(),
                service_id: "demo".into(),
                scope: ServiceScope::Run,
                cwd: "/tmp".into(),
                command: "echo RUNNER_BOOT_OK && sleep 10".into(),
                env: BTreeMap::from([("DEMO_TOKEN".into(), "42".into())]),
                caller_path: None,
                caller_env: BTreeMap::new(),
                splits: vec![
                    SplitLaunchSpec {
                        name: "runner".into(),
                        kind: PaneKind::Runner,
                        cwd: "/tmp".into(),
                        command: Some("echo RUNNER_BOOT_OK && sleep 10".into()),
                        size_pct: Some(60),
                    },
                    SplitLaunchSpec {
                        name: "shell".into(),
                        kind: PaneKind::Shell,
                        cwd: "/tmp".into(),
                        command: Some("/bin/sh".into()),
                        size_pct: Some(40),
                    },
                ],
                route: None,
                allocated_ports: BTreeMap::new(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 2_000,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .unwrap();

        assert_eq!(started.panes.len(), 2);
        let shell_pane = started
            .panes
            .iter()
            .find(|p| p.kind == PaneKind::Shell)
            .unwrap();

        // Send interactive command into the debug shell PTY and verify pre-injected env var prints!
        tokio::time::sleep(Duration::from_millis(150)).await;
        mgr.send_input(
            &shell_pane.pane_id,
            &B64.encode(b"echo SHELL_ENV=$DEMO_TOKEN\n"),
        )
        .unwrap();
        tokio::time::sleep(Duration::from_millis(250)).await;

        let runner_logs = mgr.read_logs(&started.runner_pane_id, 50, true).unwrap();
        assert!(
            runner_logs.contains("RUNNER_BOOT_OK"),
            "runner logs: {runner_logs}"
        );

        let shell_logs = mgr.read_logs(&shell_pane.pane_id, 50, true).unwrap();
        assert!(
            shell_logs.contains("SHELL_ENV=42"),
            "shell logs: {shell_logs}"
        );
        assert!(mgr.recent_logs(&shell_pane.pane_id, 10).is_err());
        let excerpt = mgr.recent_logs(&started.runner_pane_id, 10).unwrap();
        assert_eq!(excerpt.recent_logs, ["RUNNER_BOOT_OK"]);

        mgr.stop_all_panes().await;
        assert_eq!(mgr.pane_count(), 0);
    }

    #[tokio::test]
    async fn pty_manager_auto_restarts_on_failure_and_stops_cleanly() {
        let tmp = tempfile::TempDir::new().unwrap();
        let marker = tmp.path().join("boot_count");
        // Survives >2s initial boot stabilization window before crashing so auto-restart triggers
        let script = format!(
            "if [ ! -f '{m}' ]; then echo 1 > '{m}'; sleep 2.2; echo RUNTIME_CRASH; exit 1; else echo RECOVERED_OK; sleep 10; fi",
            m = marker.display()
        );

        let proxy = Arc::new(proxy::ProxyManager::new());
        let (tx, _rx) = broadcast::channel(256);
        let mgr = pty_manager::PtyManager::new(Arc::clone(&proxy), tx);

        let started = mgr
            .start_service(StartServiceRequest {
                sensitive: Default::default(),
                deployment_id: "rt-restart-main-local".into(),
                repo_root: tmp.path().to_string_lossy().to_string(),
                worktree_slug: "main".into(),
                worktree_path: tmp.path().to_string_lossy().to_string(),
                env_name: "local".into(),
                service_id: "flaky".into(),
                scope: ServiceScope::Run,
                cwd: tmp.path().to_string_lossy().to_string(),
                command: script.clone(),
                env: BTreeMap::new(),
                caller_path: None,
                caller_env: BTreeMap::new(),
                splits: vec![SplitLaunchSpec {
                    name: "runner".into(),
                    kind: PaneKind::Runner,
                    cwd: tmp.path().to_string_lossy().to_string(),
                    command: Some(script),
                    size_pct: Some(100),
                }],
                route: None,
                allocated_ports: BTreeMap::new(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 2_000,
                restart: RestartPolicy::OnFailure,
                max_restarts: 3,
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .unwrap();

        // Wait up to 5s for 2.2s boot -> crash -> 500ms backoff -> second boot -> RECOVERED_OK
        let mut recovered = false;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let logs = mgr.read_logs(&started.runner_pane_id, 50, true).unwrap();
            if logs.contains("RUNTIME_CRASH") && logs.contains("RECOVERED_OK") {
                recovered = true;
                break;
            }
        }
        let final_logs = mgr.read_logs(&started.runner_pane_id, 50, true).unwrap();
        assert!(
            recovered,
            "expected auto-restart recovery in logs: {final_logs}"
        );
        assert!(final_logs.contains("restarting in 500ms"));

        // Intentional stop must terminate cleanly without respawning
        mgr.stop_all_panes().await;
        assert_eq!(mgr.pane_count(), 0);
    }

    #[tokio::test]
    async fn pty_manager_fails_fast_on_initial_boot_crash_under_restart_on_failure() {
        let tmp = tempfile::TempDir::new().unwrap();
        let proxy = Arc::new(proxy::ProxyManager::new());
        let (tx, _rx) = broadcast::channel(256);
        let mgr = pty_manager::PtyManager::new(Arc::clone(&proxy), tx);

        let t0 = std::time::Instant::now();
        let started = mgr
            .start_service(StartServiceRequest {
                sensitive: Default::default(),
                deployment_id: "rt-failfast-main-local".into(),
                repo_root: tmp.path().to_string_lossy().to_string(),
                worktree_slug: "main".into(),
                worktree_path: tmp.path().to_string_lossy().to_string(),
                env_name: "local".into(),
                service_id: "broken-shim".into(),
                scope: ServiceScope::Run,
                cwd: tmp.path().to_string_lossy().to_string(),
                command: "echo 'Error: Cannot find module corepack (MODULE_NOT_FOUND)' && exit 1"
                    .into(),
                env: BTreeMap::new(),
                caller_path: None,
                caller_env: BTreeMap::new(),
                splits: vec![SplitLaunchSpec {
                    name: "runner".into(),
                    kind: PaneKind::Runner,
                    cwd: tmp.path().to_string_lossy().to_string(),
                    command: Some(
                        "echo 'Error: Cannot find module corepack (MODULE_NOT_FOUND)' && exit 1"
                            .into(),
                    ),
                    size_pct: Some(100),
                }],
                route: None,
                allocated_ports: BTreeMap::new(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 2_000,
                restart: RestartPolicy::OnFailure,
                max_restarts: 5,
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .unwrap();

        let mut exited = false;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if let Some(p) = mgr
                .list_panes()
                .into_iter()
                .find(|p| p.pane_id == started.runner_pane_id)
                && !p.running
            {
                exited = true;
                break;
            }
        }
        assert!(exited, "expected fail-fast exit within 1s");
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "fail-fast took too long: {:?}",
            t0.elapsed()
        );
        let logs = mgr.read_logs(&started.runner_pane_id, 50, true).unwrap();
        assert!(
            logs.contains("process exited within 2s of initial launch (code 1); skipping auto-restart to fail fast"),
            "expected fail-fast notice in logs: {logs}"
        );
        assert!(
            !logs.contains("restarting in"),
            "must not burn backoff retries on boot crash: {logs}"
        );

        mgr.stop_all_panes().await;
    }

    #[tokio::test]
    async fn pty_manager_forwards_caller_path_and_env_with_config_precedence() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::TempDir::new().unwrap();
        let custom_bin_dir = tmp.path().join("custom-bin");
        std::fs::create_dir_all(&custom_bin_dir).unwrap();
        let custom_bin = custom_bin_dir.join("runtree-custom-tool");
        std::fs::write(
            &custom_bin,
            "#!/bin/sh\necho TOOL_OK CALLER=$CALLER_FLAG OVER=$OVERRIDDEN\n",
        )
        .unwrap();
        std::fs::set_permissions(&custom_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let proxy = Arc::new(proxy::ProxyManager::new());
        let (tx, _rx) = broadcast::channel(256);
        let mgr = pty_manager::PtyManager::new(Arc::clone(&proxy), tx);

        let caller_path = format!(
            "{}:{}",
            custom_bin_dir.display(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into())
        );

        let started = mgr
            .start_service(StartServiceRequest {
                sensitive: Default::default(),
                deployment_id: "rt-path-main-local".into(),
                repo_root: tmp.path().to_string_lossy().to_string(),
                worktree_slug: "main".into(),
                worktree_path: tmp.path().to_string_lossy().to_string(),
                env_name: "local".into(),
                service_id: "pathtest".into(),
                scope: ServiceScope::Run,
                cwd: tmp.path().to_string_lossy().to_string(),
                command: "runtree-custom-tool".into(),
                env: BTreeMap::from([("OVERRIDDEN".into(), "from_config".into())]),
                caller_path: Some(caller_path),
                caller_env: BTreeMap::from([
                    ("CALLER_FLAG".into(), "from_caller".into()),
                    ("OVERRIDDEN".into(), "from_caller".into()),
                ]),
                splits: vec![SplitLaunchSpec {
                    name: "runner".into(),
                    kind: PaneKind::Runner,
                    cwd: tmp.path().to_string_lossy().to_string(),
                    command: Some("runtree-custom-tool".into()),
                    size_pct: Some(100),
                }],
                route: None,
                allocated_ports: BTreeMap::new(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 2_000,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .unwrap();

        let mut logs = String::new();
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            logs = mgr.read_logs(&started.runner_pane_id, 50, true).unwrap();
            if logs.contains("TOOL_OK") {
                break;
            }
        }
        assert!(
            logs.contains("TOOL_OK CALLER=from_caller OVER=from_config"),
            "expected custom PATH executable + caller env + config precedence, got: {logs}"
        );

        mgr.stop_all_panes().await;
    }

    #[tokio::test]
    async fn builtin_proxy_serves_https_with_dynamic_sni_certs() {
        let tmp = tempfile::TempDir::new().unwrap();
        let tls_dir = tmp.path().join("tls");
        let upstream = spawn_echo_http_server("hello-tls-sni").await;
        let proxy = proxy::ProxyManager::with_tls_dir(tls_dir.clone());
        let (_, _, tls_port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: true,
                port: 0,
                bind: None,
                tld: None,
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();

        proxy.register_route(RouteInfo {
            hostname: "feat-tls.api.myapp.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: format!("https://feat-tls.api.myapp.localhost:{tls_port}"),
            target_port: upstream,
            repo_root: "/tmp/r".into(),
            worktree_slug: "feat-tls".into(),
            env_name: "local".into(),
            service_id: "api".into(),
            pane_id: None,
            pid: None,
            https: true,
            is_default_fallback: false,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        });

        let ca_pem = std::fs::read(tls_dir.join("ca.pem")).unwrap();
        let ca_cert = reqwest::Certificate::from_pem(&ca_pem).unwrap();
        let client = reqwest::Client::builder()
            .no_proxy()
            .add_root_certificate(ca_cert)
            .resolve(
                "feat-tls.api.myapp.localhost",
                std::net::SocketAddr::from(([127, 0, 0, 1], tls_port)),
            )
            .build()
            .unwrap();

        let resp = client
            .get(format!("https://feat-tls.api.myapp.localhost:{tls_port}/"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.text().await.unwrap(), "hello-tls-sni");

        proxy.shutdown().await;
    }

    #[tokio::test]
    async fn builtin_proxy_longest_prefix_path_and_ws_routing() {
        let frontend_port = spawn_echo_http_server("frontend-root").await;
        let api_v1_port = spawn_echo_http_server("backend-api-v1").await;
        let api_v2_port = spawn_echo_http_server("backend-api-v2").await;
        let ws_port = spawn_echo_http_server("ws-server").await;

        let proxy = proxy::ProxyManager::new();
        let (_, _, proxy_port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: None,
                tld: None,
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();

        let mk_route = |prefix: Option<&str>, svc: &str, target: u16| RouteInfo {
            hostname: "samehost.localhost".into(),
            public_hostname: None,
            path_prefix: prefix.map(str::to_string),
            url: match prefix {
                Some(p) => format!("http://samehost.localhost:{proxy_port}{p}"),
                None => format!("http://samehost.localhost:{proxy_port}"),
            },
            target_port: target,
            repo_root: "/tmp/r".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: svc.into(),
            pane_id: Some(format!("pane-{svc}")),
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        };

        proxy.register_route(mk_route(None, "frontend", frontend_port));
        proxy.register_route(mk_route(Some("/api"), "api-v1", api_v1_port));
        proxy.register_route(mk_route(Some("/api/v2"), "api-v2", api_v2_port));
        proxy.register_route(mk_route(Some("/ws"), "ws", ws_port));

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let get = |path: &str| {
            client
                .get(format!("http://127.0.0.1:{proxy_port}{path}"))
                .header("host", format!("samehost.localhost:{proxy_port}"))
                .send()
        };

        assert_eq!(
            get("/").await.unwrap().text().await.unwrap(),
            "frontend-root"
        );
        assert_eq!(
            get("/dashboard").await.unwrap().text().await.unwrap(),
            "frontend-root"
        );
        // Segment boundary: `/api-other` MUST NOT match `/api`!
        assert_eq!(
            get("/api-other").await.unwrap().text().await.unwrap(),
            "frontend-root"
        );
        // Exact prefix + sub-path match `/api`
        assert_eq!(
            get("/api").await.unwrap().text().await.unwrap(),
            "backend-api-v1"
        );
        assert_eq!(
            get("/api/health").await.unwrap().text().await.unwrap(),
            "backend-api-v1"
        );
        // Longest prefix wins for `/api/v2/*`
        assert_eq!(
            get("/api/v2/items").await.unwrap().text().await.unwrap(),
            "backend-api-v2"
        );

        // Transparent WebSocket upgrade on `/ws/collab` routes to `ws` service
        let mut ws_stream = TcpStream::connect(format!("127.0.0.1:{proxy_port}"))
            .await
            .unwrap();
        let upgrade_req = format!(
            "GET /ws/collab?room=1 HTTP/1.1\r\nHost: samehost.localhost:{proxy_port}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        );
        ws_stream.write_all(upgrade_req.as_bytes()).await.unwrap();
        let mut resp_buf = [0u8; 512];
        let n = ws_stream.read(&mut resp_buf).await.unwrap();
        let resp_head = String::from_utf8_lossy(&resp_buf[..n]);
        assert!(
            resp_head.contains("101 Switching Protocols"),
            "got: {resp_head}"
        );
        ws_stream.write_all(b"COLLAB_MSG").await.unwrap();
        let mut echo_buf = [0u8; 64];
        let en = ws_stream.read(&mut echo_buf).await.unwrap();
        assert_eq!(&echo_buf[..en], b"COLLAB_MSG");

        // Removing backend pane tears down its path route while keeping frontend alive
        proxy.remove_route_by_pane("pane-api-v1");
        assert_eq!(
            get("/api/health").await.unwrap().text().await.unwrap(),
            "frontend-root"
        );

        proxy.shutdown().await;
    }

    async fn spawn_header_echo_server(tag: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let req_str = String::from_utf8_lossy(&buf[..n]);
                    if req_str.to_ascii_lowercase().contains("upgrade: websocket") {
                        let resp = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes()).await;
                        let mut frame = [0u8; 256];
                        if let Ok(rn) = stream.read(&mut frame).await
                            && rn > 0
                        {
                            let _ = stream.write_all(&frame[..rn]).await;
                        }
                    } else {
                        let mut host_hdr = "";
                        let mut xfh = "";
                        let mut xfp = "";
                        for line in req_str.lines() {
                            let lower = line.to_ascii_lowercase();
                            if lower.starts_with("host:") {
                                host_hdr =
                                    line.split_once(':').map(|(_, v)| v.trim()).unwrap_or("");
                            } else if lower.starts_with("x-forwarded-host:") {
                                xfh = line.split_once(':').map(|(_, v)| v.trim()).unwrap_or("");
                            } else if lower.starts_with("x-forwarded-proto:") {
                                xfp = line.split_once(':').map(|(_, v)| v.trim()).unwrap_or("");
                            }
                        }
                        let body = format!("tag={tag}|host={host_hdr}|xfh={xfh}|xfp={xfp}");
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                    }
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn builtin_proxy_external_cloud_host_fallback_and_host_rewrite() {
        let fe_port = spawn_header_echo_server("frontend").await;
        let api_port = spawn_header_echo_server("backend").await;

        let proxy = proxy::ProxyManager::new();
        let (_, _, proxy_port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: Some("0.0.0.0".into()),
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();

        proxy.register_route(RouteInfo {
            hostname: "cloudapp.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: format!("https://{proxy_port}-sbx1.e2b.app"),
            target_port: fe_port,
            repo_root: "/tmp/r".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "frontend".into(),
            pane_id: None,
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        });
        proxy.register_route(RouteInfo {
            hostname: "cloudapp.localhost".into(),
            public_hostname: None,
            path_prefix: Some("/api".into()),
            url: format!("https://{proxy_port}-sbx1.e2b.app/api"),
            target_port: api_port,
            repo_root: "/tmp/r".into(),
            // A linked worktree started this second path on the shared host.
            worktree_slug: "linked".into(),
            env_name: "local".into(),
            service_id: "backend".into(),
            pane_id: None,
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        // External E2B preview domain -> hits frontend, rewrites Host to localhost:<fe_port>, preserves X-Forwarded-Proto: https!
        let r_fe = client
            .get(format!("http://127.0.0.1:{proxy_port}/"))
            .header("host", format!("{proxy_port}-sbx1.e2b.app"))
            .header("x-forwarded-proto", "https")
            .send()
            .await
            .unwrap();
        assert_eq!(r_fe.status(), StatusCode::OK);
        let fe_body = r_fe.text().await.unwrap();
        assert_eq!(
            fe_body,
            format!(
                "tag=frontend|host=localhost:{fe_port}|xfh={proxy_port}-sbx1.e2b.app|xfp=https"
            )
        );

        // Same external cloud domain on `/api/health` -> hits backend directly!
        let r_api = client
            .get(format!("http://127.0.0.1:{proxy_port}/api/health"))
            .header("host", format!("{proxy_port}-sbx1.e2b.app"))
            .header("x-forwarded-proto", "https")
            .send()
            .await
            .unwrap();
        assert_eq!(r_api.status(), StatusCode::OK);
        let api_body = r_api.text().await.unwrap();
        assert_eq!(
            api_body,
            format!(
                "tag=backend|host=localhost:{api_port}|xfh={proxy_port}-sbx1.e2b.app|xfp=https"
            )
        );

        // Unknown `*.localhost` worktree hostname MUST still return 404 Not Found!
        let r_404 = client
            .get(format!("http://127.0.0.1:{proxy_port}/"))
            .header("host", "stopped-branch.localhost")
            .send()
            .await
            .unwrap();
        assert_eq!(r_404.status(), StatusCode::NOT_FOUND);

        // Transparent WebSocket upgrade over external Codespaces preview domain!
        let mut ws_stream = TcpStream::connect(format!("127.0.0.1:{proxy_port}"))
            .await
            .unwrap();
        let upgrade_req = format!(
            "GET /api/ws HTTP/1.1\r\nHost: my-cs-{proxy_port}.app.github.dev\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        );
        ws_stream.write_all(upgrade_req.as_bytes()).await.unwrap();
        let mut resp_buf = [0u8; 512];
        let n = ws_stream.read(&mut resp_buf).await.unwrap();
        let resp_head = String::from_utf8_lossy(&resp_buf[..n]);
        assert!(
            resp_head.contains("101 Switching Protocols"),
            "got: {resp_head}"
        );
        ws_stream.write_all(b"CLOUD_WS_OK").await.unwrap();
        let mut echo_buf = [0u8; 64];
        let en = ws_stream.read(&mut echo_buf).await.unwrap();
        assert_eq!(&echo_buf[..en], b"CLOUD_WS_OK");

        let mut other = proxy
            .list_routes()
            .into_iter()
            .find(|r| r.path_prefix.is_none())
            .unwrap();
        other.repo_root = "/tmp/other".into();
        other.hostname = "other.localhost".into();
        proxy.register_route(other);
        for path in ["/", "/api/health"] {
            let url = format!("http://127.0.0.1:{proxy_port}{path}");
            for host in ["localhost", "external.example.test"] {
                let resp = client.get(&url).header("host", host).send().await.unwrap();
                assert_eq!(resp.status(), StatusCode::MISDIRECTED_REQUEST);
            }
            let exact = client
                .get(&url)
                .header("host", "cloudapp.localhost")
                .send()
                .await
                .unwrap();
            assert_eq!(exact.status(), StatusCode::OK);
        }
        proxy.shutdown().await;
    }

    #[tokio::test]
    async fn probes_evaluate_json_dot_paths_body_assertions_and_verify_checks() {
        let json_val = serde_json::json!({
            "status": "ok",
            "info": { "database": { "status": "up" } },
            "checks": [{ "ok": true }]
        });
        assert_eq!(
            probes::lookup_json_path(&json_val, "info.database.status"),
            Some(&serde_json::json!("up"))
        );
        assert_eq!(
            probes::lookup_json_path(&json_val, "checks.0.ok"),
            Some(&serde_json::json!(true))
        );
        assert_eq!(
            probes::lookup_json_path(&json_val, "info.redis.status"),
            None
        );

        let port = spawn_echo_http_server(
            r#"{"status":"ok","info":{"database":{"status":"down"}},"msg":"Something went wrong"}"#,
        )
        .await;

        let dep = runtree_protocol::ResolvedDeployment {
            sensitive: Default::default(),
            project: "verifytest".into(),
            repo_root: "/tmp".into(),
            worktree: runtree_protocol::WorktreeInfo {
                path: "/tmp".into(),
                head: "abc".into(),
                branch: Some("main".into()),
                slug: "main".into(),
                is_main: true,
                is_detached: false,
                is_locked: false,
                is_prunable: false,
                origin: runtree_protocol::AgentOrigin::Main,
            },
            env_name: "local".into(),
            preset: None,
            confirm: false,
            deployment_id: "rt-verifytest-main-local".into(),
            shared_deployment_id: "rt-verifytest-shared-local".into(),
            services: vec![],
            verify: vec![
                runtree_protocol::ResolvedVerifyCheck {
                    id: "json-ok".into(),
                    config_path: "verify.json-ok".into(),
                    related_services: Default::default(),
                    description: None,
                    http: Some(format!("http://127.0.0.1:{port}/health")),
                    method: "GET".into(),
                    headers: BTreeMap::new(),
                    response_headers: BTreeMap::new(),
                    body: None,
                    body_is_json: false,
                    status: 200,
                    body_contains: vec!["\"status\":\"ok\"".into()],
                    body_not_contains: vec![],
                    json: BTreeMap::from([("status".into(), serde_json::json!("ok"))]),
                    command: None,
                    shell: None,
                    cwd: "/tmp".into(),
                    env: BTreeMap::new(),
                    timeout_ms: 5_000,
                },
                runtree_protocol::ResolvedVerifyCheck {
                    id: "db-up".into(),
                    config_path: "verify.db-up".into(),
                    related_services: Default::default(),
                    description: None,
                    http: Some(format!("http://127.0.0.1:{port}/health")),
                    method: "GET".into(),
                    headers: BTreeMap::new(),
                    response_headers: BTreeMap::new(),
                    body: None,
                    body_is_json: false,
                    status: 200,
                    body_contains: vec![],
                    body_not_contains: vec![],
                    json: BTreeMap::from([(
                        "info.database.status".into(),
                        serde_json::json!("up"),
                    )]),
                    command: None,
                    shell: None,
                    cwd: "/tmp".into(),
                    env: BTreeMap::new(),
                    timeout_ms: 5_000,
                },
                runtree_protocol::ResolvedVerifyCheck {
                    id: "no-error-page".into(),
                    config_path: "verify.no-error-page".into(),
                    related_services: Default::default(),
                    description: None,
                    http: Some(format!("http://127.0.0.1:{port}/")),
                    method: "GET".into(),
                    headers: BTreeMap::new(),
                    response_headers: BTreeMap::new(),
                    body: None,
                    body_is_json: false,
                    status: 200,
                    body_contains: vec![],
                    body_not_contains: vec!["Something went wrong".into()],
                    json: BTreeMap::new(),
                    command: None,
                    shell: None,
                    cwd: "/tmp".into(),
                    env: BTreeMap::new(),
                    timeout_ms: 5_000,
                },
            ],
            links: vec![],
            link_warnings: vec![],
            env_warnings: vec![],
            detect_warnings: vec![],
            config_warnings: vec![],
            runtree_env: BTreeMap::new(),
            env: BTreeMap::new(),
            missing_env_files: vec![],
            missing_env_templates: BTreeMap::new(),
            missing_required_env_files: vec![],
            missing_required_env_vars: vec![],
            missing_env_commands: vec![],
            loaded_env_files: vec![],
            assumed_json_patch_targets: vec![],
            applied_json_patches: 0,
            proxy_url: None,
            proxy_ca_cert: None,
            routing_enabled: false,
            routing_https: false,
            routing_port: 1356,
            routing_bind: "127.0.0.1".into(),
            routing_tld: "localhost".into(),
            routing_public_url: None,
            routing_public_domain: None,
            routing_cert: None,
            routing_key: None,
            routing_ca_bundle: None,
            run_dir: None,
            worktree_data_dir: None,
        };

        let results = probes::run_verify_checks(&dep).await;
        assert_eq!(results.len(), 3);
        assert!(results[0].ok, "json-ok should pass: {:?}", results[0]);
        assert!(!results[1].ok);
        assert_eq!(
            results[1].failure.as_ref().unwrap().field,
            "verify.db-up.json.info.database.status"
        );
        assert!(
            results[1]
                .error
                .as_deref()
                .unwrap_or("")
                .contains("info.database.status"),
            "db-up error should cite failing JSON field: {:?}",
            results[1]
        );
        assert!(!results[2].ok);
        assert!(
            results[2]
                .error
                .as_deref()
                .unwrap_or("")
                .contains("forbidden substring"),
            "no-error-page error should cite forbidden substring: {:?}",
            results[2]
        );
    }

    #[tokio::test]
    async fn build_interpreter_command_runs_inline_python_and_bash_without_shell_quoting() {
        let py_script = r#"
import os
msg = f"PY_INLINE_OK val={os.environ.get('TEST_VAL')} quotes='single' \"double\""
print(msg)
"#;
        for name in ["node", "unfamiliar"] {
            let cmd = probes::build_interpreter_command(
                Some(&format!("{name} 'one argument'")),
                "source",
            )
            .unwrap();
            assert_eq!(
                cmd.as_std().get_args().collect::<Vec<_>>(),
                ["one argument", "source"]
            );
        }
        let out = probes::build_interpreter_command(Some("python3 -c"), py_script)
            .unwrap()
            .env("TEST_VAL", "42")
            .output()
            .await
            .unwrap();
        assert!(
            out.status.success(),
            "stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("PY_INLINE_OK val=42 quotes='single' \"double\""),
            "got: {stdout}"
        );
    }

    #[tokio::test]
    async fn tcp_send_expect_and_banner_ready_probes_work() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        // 1. Mock Redis-style request/response server (`PING\r\n` -> `+PONG\r\n`)
        let resp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let resp_addr = resp_listener.local_addr().unwrap().to_string();
        let resp_task = tokio::spawn(async move {
            for _ in 0..2 {
                if let Ok((mut sock, _)) = resp_listener.accept().await {
                    let mut buf = [0u8; 64];
                    if let Ok(n) = sock.read(&mut buf).await {
                        let req = String::from_utf8_lossy(&buf[..n]);
                        if req.contains("PING") {
                            let _ = sock.write_all(b"+PONG\r\n").await;
                        } else {
                            let _ = sock.write_all(b"-ERR unknown command\r\n").await;
                        }
                    }
                }
            }
        });

        probes::check_tcp_ready_probe(&resp_addr, Some("PING\r\n"), Some("+PONG"))
            .await
            .expect("PING/+PONG probe should pass");

        let bad = probes::check_tcp_ready_probe(&resp_addr, Some("NOPE\r\n"), Some("+PONG"))
            .await
            .unwrap_err();
        assert!(
            bad.contains("+PONG") && bad.contains("-ERR"),
            "expected descriptive mismatch error, got: {bad}"
        );
        resp_task.abort();

        // 2. Mock banner-only server (SMTP/NATS style — no `tcpSend`)
        let banner_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let banner_addr = banner_listener.local_addr().unwrap().to_string();
        let banner_task = tokio::spawn(async move {
            if let Ok((mut sock, _)) = banner_listener.accept().await {
                let _ = sock.write_all(b"220 mock-mailpit ESMTP\r\n").await;
            }
        });

        probes::check_tcp_ready_probe(&banner_addr, None, Some("220 "))
            .await
            .expect("banner-only probe should pass");
        banner_task.abort();
    }

    #[test]
    fn extract_localhost_ports_from_logs_parses_vite_and_http_urls() {
        let sample = "\
  VITE v5.4.0  ready in 312 ms\n\
  ➜  Local:   http://localhost:5173/\n\
  ➜  Network: http://127.0.0.1:5173/\n\
  API bound on http://0.0.0.0:3000/api and https://[::1]:8443/\n";
        let ports = probes::extract_localhost_ports_from_logs(sample);
        assert_eq!(ports, vec![5173, 3000, 8443]);
    }

    #[tokio::test]
    async fn op_lock_manager_asymmetric_hybrid_and_disconnect_cleanup() {
        let locks = Arc::new(server::OpLockManager::new());

        // 1. Conn 1 holds a `start` lock
        locks
            .acquire(1, "rt-demo-main-local", "start", 0)
            .await
            .unwrap();

        // 2. Conn 2 calling `stop` (`wait_ms: 0`) fails fast with DEPLOYMENT_BUSY (exit 5)
        let stop_err = locks
            .acquire(2, "rt-demo-main-local", "stop", 0)
            .await
            .unwrap_err();
        assert_eq!(stop_err.code, "DEPLOYMENT_BUSY");
        assert_eq!(
            stop_err.exit_code,
            runtree_protocol::ExitCode::Conflict.as_i32()
        );
        assert_eq!(
            stop_err.details.as_ref().and_then(|d| d.get("holdingOp")),
            Some(&serde_json::json!("start"))
        );
        assert!(
            !stop_err.hint.as_deref().unwrap_or("").contains("--force"),
            "op-lock busy hint must not suggest --force: {:?}",
            stop_err.hint
        );

        // 3. Conn 3 calling `start` (`wait_ms: 5000`) waits cleanly until Conn 1 disconnects (`release_all_for_conn`)
        let locks_wait = Arc::clone(&locks);
        let waiter = tokio::spawn(async move {
            let t0 = std::time::Instant::now();
            locks_wait
                .acquire(3, "rt-demo-main-local", "start", 5_000)
                .await
                .unwrap();
            t0.elapsed()
        });

        tokio::time::sleep(Duration::from_millis(80)).await;
        locks.release_all_for_conn(1);

        let waited = waiter.await.unwrap();
        assert!(
            waited >= Duration::from_millis(50) && waited < Duration::from_secs(2),
            "waiter should resume immediately on release, elapsed={waited:?}"
        );

        locks.release(3, "rt-demo-main-local");
    }

    #[tokio::test]
    async fn stop_service_with_idle_interactive_shell_completes_under_one_second() {
        let proxy = Arc::new(proxy::ProxyManager::new());
        let (tx, _rx) = broadcast::channel(256);
        let mgr = pty_manager::PtyManager::new(Arc::clone(&proxy), tx);

        // Use the host's real interactive shell (e.g. /bin/zsh or /bin/bash) which ignores SIGTERM!
        let shell_bin = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let mut request = StartServiceRequest {
            sensitive: Default::default(),
            deployment_id: "rt-faststop-main-local".into(),
            repo_root: "/tmp".into(),
            worktree_slug: "main".into(),
            worktree_path: "/tmp".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            scope: ServiceScope::Run,
            cwd: "/tmp".into(),
            command: "sleep 30".into(),
            env: BTreeMap::new(),
            caller_path: None,
            caller_env: BTreeMap::new(),
            splits: vec![
                SplitLaunchSpec {
                    name: "runner".into(),
                    kind: PaneKind::Runner,
                    cwd: "/tmp".into(),
                    command: Some("sleep 30".into()),
                    size_pct: Some(60),
                },
                SplitLaunchSpec {
                    name: "shell".into(),
                    kind: PaneKind::Shell,
                    cwd: "/tmp".into(),
                    command: Some(shell_bin),
                    size_pct: Some(40),
                },
            ],
            route: None,
            allocated_ports: BTreeMap::new(),
            stop_signal: StopSignal::SIGTERM,
            stop_timeout_ms: 4_000,
            restart: RestartPolicy::Never,
            max_restarts: 0,
            health: None,
            stdio: runtree_protocol::StdioMode::Auto,
            limits: None,
            before_stop: vec![],
            after_stop: vec![],
            cols: 80,
            rows: 24,
        };
        mgr.start_service(request.clone()).await.unwrap();
        request.repo_root = "/tmp/other-checkout".into();
        let other = mgr.start_service(request).await.unwrap();
        assert_eq!(mgr.pane_count(), 4);
        tokio::time::sleep(Duration::from_millis(200)).await;
        let t0 = std::time::Instant::now();
        mgr.stop_service(&runtree_protocol::StopServiceRequest {
            deployment: runtree_protocol::DeploymentKey::new(
                "/tmp",
                "local",
                "/tmp",
                ServiceScope::Run,
            ),
            service_id: "web".into(),
            force: false,
            skip_hooks: false,
            timeout_override_ms: None,
        })
        .await
        .unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(mgr.pane_count(), 2);
        assert!(
            mgr.list_panes()
                .iter()
                .any(|p| p.pane_id == other.runner_pane_id && p.running)
        );
        mgr.stop_all_panes().await;
        assert!(
            elapsed < Duration::from_millis(1_500),
            "expected fast SIGHUP + concurrent pane stop (<1.5s), took {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn verify_post_json_body_and_rich_json_matcher_operators() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let raw = String::from_utf8_lossy(&buf[..n]);
                    let has_json_ct = raw
                        .to_ascii_lowercase()
                        .contains("content-type: application/json");
                    let body_part = raw.split("\r\n\r\n").nth(1).unwrap_or("");
                    let resp_body = if raw.starts_with("POST /api/workspace")
                        && has_json_ct
                        && body_part.contains("\"probe\":\"v8\"")
                    {
                        r#"{"data":{"id":"ws-9f81a","name":"Docmost Dev","tags":["dev","local"],"empty":""}}"#
                    } else {
                        r#"{"error":"bad request"}"#
                    };
                    let status = if resp_body.contains("ws-9f81a") {
                        "200 OK"
                    } else {
                        "400 Bad Request"
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let mk_check = |id: &str, json_map: BTreeMap<String, serde_json::Value>| {
            runtree_protocol::ResolvedVerifyCheck {
                id: id.into(),
                config_path: format!("verify.{id}"),
                related_services: Default::default(),
                description: None,
                http: Some(format!("http://127.0.0.1:{port}/api/workspace")),
                method: "POST".into(),
                headers: BTreeMap::new(),
                response_headers: BTreeMap::new(),
                body: Some(r#"{"probe":"v8"}"#.into()),
                body_is_json: true,
                status: 200,
                body_contains: vec![],
                body_not_contains: vec![],
                json: json_map,
                command: None,
                shell: None,
                cwd: "/tmp".into(),
                env: BTreeMap::new(),
                timeout_ms: 5_000,
            }
        };

        let dep = runtree_protocol::ResolvedDeployment {
            sensitive: Default::default(),
            project: "v8verify".into(),
            repo_root: "/tmp".into(),
            worktree: runtree_protocol::WorktreeInfo {
                path: "/tmp".into(),
                head: "abc".into(),
                branch: Some("main".into()),
                slug: "main".into(),
                is_main: true,
                is_detached: false,
                is_locked: false,
                is_prunable: false,
                origin: runtree_protocol::AgentOrigin::Main,
            },
            env_name: "local".into(),
            preset: None,
            confirm: false,
            deployment_id: "rt-v8verify-main-local".into(),
            shared_deployment_id: "rt-v8verify-shared-local".into(),
            services: vec![],
            verify: vec![
                mk_check(
                    "matchers-pass",
                    BTreeMap::from([
                        (
                            "data.id".into(),
                            serde_json::json!({ "$exists": true, "$nonEmpty": true }),
                        ),
                        (
                            "data.missing".into(),
                            serde_json::json!({ "$exists": false }),
                        ),
                        (
                            "data.name".into(),
                            serde_json::json!({ "$contains": "Docmost", "$ne": "Broken" }),
                        ),
                        (
                            "data.tags".into(),
                            serde_json::json!({ "$contains": "local" }),
                        ),
                    ]),
                ),
                mk_check(
                    "empty-fails",
                    BTreeMap::from([(
                        "data.empty".into(),
                        serde_json::json!({ "$nonEmpty": true }),
                    )]),
                ),
                mk_check(
                    "ne-fails",
                    BTreeMap::from([(
                        "data.name".into(),
                        serde_json::json!({ "$ne": "Docmost Dev" }),
                    )]),
                ),
            ],
            links: vec![],
            link_warnings: vec![],
            env_warnings: vec![],
            detect_warnings: vec![],
            config_warnings: vec![],
            runtree_env: BTreeMap::new(),
            env: BTreeMap::new(),
            missing_env_files: vec![],
            missing_env_templates: BTreeMap::new(),
            missing_required_env_files: vec![],
            missing_required_env_vars: vec![],
            missing_env_commands: vec![],
            loaded_env_files: vec![],
            assumed_json_patch_targets: vec![],
            applied_json_patches: 0,
            proxy_url: None,
            proxy_ca_cert: None,
            routing_enabled: false,
            routing_https: false,
            routing_port: 1356,
            routing_bind: "127.0.0.1".into(),
            routing_tld: "localhost".into(),
            routing_public_url: None,
            routing_public_domain: None,
            routing_cert: None,
            routing_key: None,
            routing_ca_bundle: None,
            run_dir: None,
            worktree_data_dir: None,
        };

        let results = probes::run_verify_checks(&dep).await;
        assert!(results[0].ok, "matchers-pass should pass: {:?}", results[0]);
        assert!(!results[1].ok);
        assert!(
            results[1]
                .error
                .as_deref()
                .unwrap_or("")
                .contains("$nonEmpty"),
            "empty-fails error: {:?}",
            results[1]
        );
        assert!(!results[2].ok);
        assert!(
            results[2].error.as_deref().unwrap_or("").contains("$ne"),
            "ne-fails error: {:?}",
            results[2]
        );
    }

    #[tokio::test]
    async fn pty_stop_kills_grandchild_process_tree_and_lazy_read_logs_renders_cleanly() {
        let tmp = tempfile::TempDir::new().unwrap();
        let pid_file = tmp.path().join("grandchild.pid");
        let proxy = Arc::new(proxy::ProxyManager::new());
        let (tx, _rx) = broadcast::channel(256);
        let mgr = pty_manager::PtyManager::new(Arc::clone(&proxy), tx);

        // Spawn a subshell that starts a detached/background grandchild `sleep 60`,
        // records its PID, and emits ANSI + `\r` spinner output to test lazy VT100 `read_logs`.
        let cmd = format!(
            "sh -c 'printf \"\\033[32mboot...\\r\\033[32mREADY_CLEAN\\033[0m\\n\"; (sleep 60) & echo $! > \"{}\"; wait'",
            pid_file.display()
        );
        let started = mgr
            .start_service(StartServiceRequest {
                sensitive: Default::default(),
                deployment_id: "rt-tree-main-local".into(),
                repo_root: tmp.path().to_string_lossy().into(),
                worktree_slug: "main".into(),
                worktree_path: tmp.path().to_string_lossy().into(),
                env_name: "local".into(),
                service_id: "nested".into(),
                scope: ServiceScope::Run,
                cwd: tmp.path().to_string_lossy().into(),
                command: cmd.clone(),
                env: BTreeMap::new(),
                caller_path: None,
                caller_env: BTreeMap::new(),
                splits: vec![SplitLaunchSpec {
                    name: "run".into(),
                    kind: PaneKind::Runner,
                    cwd: tmp.path().to_string_lossy().into(),
                    command: Some(cmd),
                    size_pct: Some(100),
                }],
                route: None,
                allocated_ports: BTreeMap::new(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1500,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 100,
                rows: 30,
            })
            .await
            .unwrap();

        let mut gc_pid: Option<u32> = None;
        for _ in 0..40 {
            if let Ok(txt) = std::fs::read_to_string(&pid_file)
                && let Ok(p) = txt.trim().parse::<u32>()
            {
                gc_pid = Some(p);
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let gc_pid = gc_pid.expect("expected grandchild PID file to be written");
        assert!(
            nix::sys::signal::kill(nix::unistd::Pid::from_raw(gc_pid as i32), None).is_ok(),
            "grandchild {gc_pid} should be alive before stop"
        );

        // Verify lazy VT100 `read_logs` works with both `strip_ansi: true` and `false`
        tokio::time::sleep(Duration::from_millis(80)).await;
        let plain_logs = mgr.read_logs(&started.runner_pane_id, 20, true).unwrap();
        assert!(
            plain_logs.contains("READY_CLEAN"),
            "plain_logs={plain_logs:?}"
        );
        assert!(
            !plain_logs.contains("\x1b["),
            "plain logs must strip ANSI: {plain_logs:?}"
        );
        let raw_logs = mgr.read_logs(&started.runner_pane_id, 20, false).unwrap();
        assert!(
            raw_logs.contains("\x1b[32m"),
            "raw logs must preserve ANSI: {raw_logs:?}"
        );

        // Stop pane -> BOTH runner and grandchild process must be terminated!
        mgr.stop_and_remove_pane(&started.runner_pane_id, false)
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            nix::sys::signal::kill(nix::unistd::Pid::from_raw(gc_pid as i32), None).is_err(),
            "grandchild PID {gc_pid} leaked after stop_and_remove_pane!"
        );
    }

    #[tokio::test]
    async fn timed_out_task_kills_entire_process_group_without_leaking_children() {
        let tmp = tempfile::TempDir::new().unwrap();
        let pid_file = tmp.path().join("task_gc.pid");
        let task = runtree_protocol::ResolvedTask {
            scope: Default::default(),
            lock_key: "test-hang".into(),
            check: None,
            sensitive: Default::default(),
            id: "hang".into(),
            dir: ".".into(),
            description: None,
            cwd: tmp.path().to_string_lossy().into(),
            shell: None,
            file: None,
            env_from: None,
            command: format!(
                "(sleep 60) & echo $! > \"{}\"; sleep 60",
                pid_file.display()
            ),
            env: BTreeMap::new(),
            tainted_env_keys: Default::default(),
            timeout_ms: 400,
            depends_on: vec![],
            confirm: false,
        };

        let started = std::time::Instant::now();
        let res = orchestrator::execute_task(&task).await;
        assert!(res.is_err(), "expected TASK_TIMEOUT");
        assert_eq!(res.unwrap_err().code, "TASK_TIMEOUT");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "timeout took too long: {:?}",
            started.elapsed()
        );

        if let Ok(txt) = std::fs::read_to_string(&pid_file)
            && let Ok(gc_pid) = txt.trim().parse::<u32>()
        {
            tokio::time::sleep(Duration::from_millis(80)).await;
            assert!(
                nix::sys::signal::kill(nix::unistd::Pid::from_raw(gc_pid as i32), None).is_err(),
                "timed-out task leaked grandchild PID {gc_pid}!"
            );
        }
    }

    #[test]
    fn tls_sni_resolver_cache_is_bounded_at_256_entries() {
        let mut params = rcgen::CertificateParams::default();
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let key_pair = rcgen::KeyPair::generate().unwrap();
        let cert = params.self_signed(&key_pair).unwrap();
        let cert_der = cert.der().clone();
        let ca = tls::LocalCa {
            cert,
            key_pair,
            cert_path: std::path::PathBuf::from("/tmp/test-ca.pem"),
            cert_der,
        };
        let resolver = tls::DynamicSniResolver::new(ca);

        for i in 0..270 {
            let host = format!("svc-{i}.localhost");
            assert!(resolver.resolve_for_host(&host).is_some());
        }
        assert_eq!(
            resolver.cached_len(),
            256,
            "DynamicSniResolver cache must stay capped at 256 entries"
        );

        // Overlong / malformed SNI falls back safely without panicking or exceeding cap
        let huge = "a".repeat(500);
        assert!(resolver.resolve_for_host(&huge).is_some());
        assert_eq!(resolver.cached_len(), 256);
    }

    #[tokio::test]
    async fn proxy_shutdown_cancels_active_websocket_tunnel() {
        let upstream_port = spawn_echo_http_server("ws-cancel").await;
        let proxy = proxy::ProxyManager::new();
        let (_, _, proxy_port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: None,
                tld: None,
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();
        proxy.register_route(RouteInfo {
            hostname: "wsclose.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: format!("http://wsclose.localhost:{proxy_port}"),
            target_port: upstream_port,
            repo_root: "/tmp".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "app".into(),
            pane_id: Some("pane-ws-1".into()),
            pid: Some(1234),
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        });

        let mut ws_stream = TcpStream::connect(format!("127.0.0.1:{proxy_port}"))
            .await
            .unwrap();
        let upgrade_req = format!(
            "GET /ws HTTP/1.1\r\nHost: wsclose.localhost:{proxy_port}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        );
        ws_stream.write_all(upgrade_req.as_bytes()).await.unwrap();
        let mut resp_buf = [0u8; 512];
        let n = ws_stream.read(&mut resp_buf).await.unwrap();
        assert!(String::from_utf8_lossy(&resp_buf[..n]).contains("101 Switching Protocols"));

        ws_stream.write_all(b"ALIVE").await.unwrap();
        let mut echo = [0u8; 16];
        let en = ws_stream.read(&mut echo).await.unwrap();
        assert_eq!(&echo[..en], b"ALIVE");

        // Shut down proxy -> active WebSocket tunnel must close cleanly rather than hang forever!
        proxy.shutdown().await;
        let mut eof_buf = [0u8; 16];
        let closed =
            tokio::time::timeout(Duration::from_secs(2), ws_stream.read(&mut eof_buf)).await;
        assert!(
            matches!(closed, Ok(Ok(0)) | Ok(Err(_))),
            "expected WebSocket tunnel to close on proxy shutdown, got: {closed:?}"
        );
    }

    #[tokio::test]
    async fn auto_restart_terminates_previous_process_group_before_respawn() {
        let tmp = tempfile::TempDir::new().unwrap();
        let first_gc_pid_file = tmp.path().join("first_gc.pid");
        let second_marker = tmp.path().join("second_run.ok");
        let proxy = Arc::new(proxy::ProxyManager::new());
        let (tx, _rx) = broadcast::channel(256);
        let mgr = pty_manager::PtyManager::new(Arc::clone(&proxy), tx);

        // First boot stays alive > 2s (past STABLE_BOOT_WINDOW), spawns a background grandchild
        // `sleep 60` in the same process group, then crashes with exit 1.
        // On auto-restart, `runtree` must kill that lingering grandchild before launching run #2.
        let script = format!(
            "if [ ! -f \"{p}\" ]; then (sleep 60) & echo $! > \"{p}\"; sleep 2.2; exit 1; else touch \"{m}\"; sleep 30; fi",
            p = first_gc_pid_file.display(),
            m = second_marker.display()
        );
        let cmd = format!("sh -c '{script}'");
        let started = mgr
            .start_service(StartServiceRequest {
                sensitive: Default::default(),
                deployment_id: "rt-restart-main-local".into(),
                repo_root: tmp.path().to_string_lossy().into(),
                worktree_slug: "main".into(),
                worktree_path: tmp.path().to_string_lossy().into(),
                env_name: "local".into(),
                service_id: "flaky".into(),
                scope: ServiceScope::Run,
                cwd: tmp.path().to_string_lossy().into(),
                command: cmd.clone(),
                env: BTreeMap::new(),
                caller_path: None,
                caller_env: BTreeMap::new(),
                splits: vec![SplitLaunchSpec {
                    name: "run".into(),
                    kind: PaneKind::Runner,
                    cwd: tmp.path().to_string_lossy().into(),
                    command: Some(cmd),
                    size_pct: Some(100),
                }],
                route: None,
                allocated_ports: BTreeMap::new(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1500,
                restart: RestartPolicy::OnFailure,
                max_restarts: 3,
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 100,
                rows: 30,
            })
            .await
            .unwrap();

        // Wait for run #2 marker (implies run #1 crashed after 2.2s + 500ms backoff + restart)
        let mut restarted = false;
        for _ in 0..80 {
            if second_marker.is_file() {
                restarted = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(restarted, "expected service to auto-restart into run #2");

        let old_gc_pid: u32 = std::fs::read_to_string(&first_gc_pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(
            nix::sys::signal::kill(nix::unistd::Pid::from_raw(old_gc_pid as i32), None).is_err(),
            "old grandchild PID {old_gc_pid} from run #1 must be dead after auto-restart!"
        );

        mgr.stop_and_remove_pane(&started.runner_pane_id, false)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn reconcile_deleted_worktrees_stops_orphaned_panes_and_drops_routes() {
        let tmp = tempfile::TempDir::new().unwrap();
        let main_dir = tmp.path().join("main");
        let vanished_wt = tmp.path().join("wt-vanished");
        std::fs::create_dir_all(&main_dir).unwrap();
        std::fs::create_dir_all(&vanished_wt).unwrap();

        let proxy = Arc::new(proxy::ProxyManager::new());
        let (_, _, proxy_port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: None,
                tld: None,
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();

        let (tx, _rx) = broadcast::channel(64);
        let mgr = pty_manager::PtyManager::new(Arc::clone(&proxy), tx);

        let started = mgr
            .start_service(StartServiceRequest {
                sensitive: Default::default(),
                deployment_id: "rt-reconcile-wt-vanished-local".into(),
                repo_root: main_dir.to_string_lossy().into(),
                worktree_slug: "wt-vanished".into(),
                worktree_path: vanished_wt.to_string_lossy().into(),
                env_name: "local".into(),
                service_id: "web".into(),
                scope: ServiceScope::Run,
                cwd: vanished_wt.to_string_lossy().into(),
                command: "sleep 30".into(),
                env: BTreeMap::new(),
                caller_path: None,
                caller_env: BTreeMap::new(),
                splits: vec![SplitLaunchSpec {
                    name: "runner".into(),
                    kind: PaneKind::Runner,
                    cwd: vanished_wt.to_string_lossy().into(),
                    command: Some("sleep 30".into()),
                    size_pct: Some(100),
                }],
                route: Some(runtree_protocol::RouteRegistrationSpec {
                    mode: runtree_protocol::RouteMode::Proxy,
                    hostname: "wt-vanished.reconcile.localhost".into(),
                    public_hostname: None,
                    paths: vec![],
                    url: format!("http://wt-vanished.reconcile.localhost:{proxy_port}"),
                    https: false,
                    proxy_port,
                    proxy_bind: None,
                    proxy_tld: None,
                    bind_host: None,
                    is_default_fallback: false,
                    port_var: None,
                    host_var: None,
                    app_port: None,
                    allocated_port: None,
                    cert_path: None,
                    key_path: None,
                    cookie_domain: None,
                    public_cookie_domain: None,
                }),
                allocated_ports: BTreeMap::new(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1_500,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .unwrap();

        assert_eq!(mgr.pane_count(), 1);
        assert_eq!(proxy.list_routes().len(), 1);
        assert!(started.route.is_some());

        // While the directory exists, reconciler must not touch it
        let locks = server::OpLockManager::new();
        assert_eq!(server::reconcile_deleted_worktrees(&mgr, &locks).await, 0);
        assert_eq!(mgr.pane_count(), 1);

        // Simulate external harness deleting the worktree folder directly
        std::fs::remove_dir_all(&vanished_wt).unwrap();
        let key = started.panes[0].deployment_key().lock_key();
        locks.acquire(1, &key, "start", 0).await.unwrap();
        assert_eq!(server::reconcile_deleted_worktrees(&mgr, &locks).await, 0);
        locks.release(1, &key);
        let cleaned = server::reconcile_deleted_worktrees(&mgr, &locks).await;
        assert_eq!(
            cleaned, 1,
            "reconciler should stop the vanished worktree pane"
        );
        assert_eq!(mgr.pane_count(), 0);
        assert!(
            proxy.list_routes().is_empty(),
            "orphan route must be removed on reconciliation"
        );

        proxy.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_supports_ipv6_loopback_client_and_ipv6_only_upstream() {
        // Bind an IPv6-only upstream HTTP server on `[::1]:0`; skip cleanly if host disables IPv6.
        let Ok(v6_upstream) = tokio::net::TcpListener::bind("[::1]:0").await else {
            return;
        };
        let upstream_port = v6_upstream.local_addr().unwrap().port();
        let upstream_task = tokio::spawn(async move {
            for _ in 0..4 {
                if let Ok((mut stream, _)) = v6_upstream.accept().await {
                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut buf).await;
                        let resp = b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nv6-pong";
                        let _ = tokio::io::AsyncWriteExt::write_all(&mut stream, resp).await;
                    });
                }
            }
        });

        let proxy = proxy::ProxyManager::new();
        let proxy_port = proxy.allocate_port().unwrap();
        proxy
            .ensure_listening(&runtree_protocol::EnsureProxyRequest {
                port: proxy_port,
                https: false,
                bind: Some("127.0.0.1".into()),
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();
        proxy.register_route(runtree_protocol::RouteInfo {
            hostname: "v6app.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: format!("http://v6app.localhost:{proxy_port}"),
            target_port: upstream_port,
            repo_root: "/tmp/v6".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            pane_id: None,
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        // 1. Client connects over IPv4 `127.0.0.1` -> proxy falls back to `[::1]` upstream!
        let r_v4 = client
            .get(format!("http://127.0.0.1:{proxy_port}/hello"))
            .header("Host", format!("v6app.localhost:{proxy_port}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_v4.status(), 200);
        assert_eq!(r_v4.text().await.unwrap(), "v6-pong");

        // 2. Client connects over IPv6 `[::1]` -> dual-stack proxy accepts directly!
        let r_v6 = client
            .get(format!("http://[::1]:{proxy_port}/hello"))
            .header("Host", format!("v6app.localhost:{proxy_port}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_v6.status(), 200);
        assert_eq!(r_v6.text().await.unwrap(), "v6-pong");

        proxy.shutdown().await;
        upstream_task.abort();
    }

    #[tokio::test]
    async fn loopback_proxy_rejects_dns_rebinding_hosts_while_allowing_localhost_ip_and_public_url()
    {
        let fe_port = spawn_header_echo_server("loopback-fe").await;

        let proxy = proxy::ProxyManager::new();
        let (_, _, proxy_port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: Some("127.0.0.1".into()),
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();

        proxy.register_route(RouteInfo {
            hostname: "safeapp.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: "https://my-tunnel.trycloudflare.com".into(),
            target_port: fe_port,
            repo_root: "/tmp/safe".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            pane_id: None,
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();

        // 1. Exact `.localhost` hostname works
        let r_exact = client
            .get(format!("http://127.0.0.1:{proxy_port}/"))
            .header("host", format!("safeapp.localhost:{proxy_port}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_exact.status(), StatusCode::OK);

        // 2. Bare `localhost` and literal `127.0.0.1` fallback work
        let r_local = client
            .get(format!("http://127.0.0.1:{proxy_port}/"))
            .header("host", format!("localhost:{proxy_port}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_local.status(), StatusCode::OK);

        // 3. Explicitly registered `publicUrl` tunnel hostname works
        let r_tunnel = client
            .get(format!("http://127.0.0.1:{proxy_port}/"))
            .header("host", "my-tunnel.trycloudflare.com")
            .send()
            .await
            .unwrap();
        assert_eq!(r_tunnel.status(), StatusCode::OK);

        // 4. Arbitrary external Host header (DNS-rebinding attack) MUST be rejected with 403 Forbidden!
        let r_rebind = client
            .get(format!("http://127.0.0.1:{proxy_port}/"))
            .header("host", format!("evil-attacker.com:{proxy_port}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_rebind.status(), StatusCode::FORBIDDEN);

        proxy.shutdown().await;
    }

    #[tokio::test]
    async fn direct_mode_skips_proxy_sets_route_port_detects_fixed_port_collision_and_custom_log_ports()
     {
        let proxy = Arc::new(proxy::ProxyManager::new());
        let (tx, _rx) = broadcast::channel(64);
        let pty = pty_manager::PtyManager::new(Arc::clone(&proxy), tx);
        let dir = tempfile::TempDir::new().unwrap();
        let cwd = dir.path().to_string_lossy().to_string();

        // 1. Launch two worktrees in `RouteMode::Direct`: proxy must stay OFF, ports must be distinct,
        //    and runner `PaneInfo.route_port` must record each live allocated port.
        let mut live_ports = Vec::new();
        for slug in ["wt-a", "wt-b"] {
            let res = pty
                .start_service(StartServiceRequest {
                    sensitive: Default::default(),
                    deployment_id: format!("rt-direct-{slug}-local"),
                    repo_root: cwd.clone(),
                    worktree_slug: slug.into(),
                    worktree_path: format!("{cwd}/{slug}"),
                    env_name: "local".into(),
                    service_id: "webapp".into(),
                    scope: ServiceScope::Run,
                    cwd: cwd.clone(),
                    command: "sleep 30".into(),
                    env: BTreeMap::new(),
                    caller_path: None,
                    caller_env: BTreeMap::new(),
                    splits: vec![SplitLaunchSpec {
                        name: "runner".into(),
                        kind: PaneKind::Runner,
                        cwd: cwd.clone(),
                        command: Some("sleep 30".into()),
                        size_pct: Some(100),
                    }],
                    route: Some(runtree_protocol::RouteRegistrationSpec {
                        mode: runtree_protocol::RouteMode::Direct,
                        hostname: "local.condens.io".into(),
                        public_hostname: None,
                        paths: vec![],
                        url: "https://local.condens.io:<allocated-port>/app".into(),
                        https: true,
                        proxy_port: 0,
                        proxy_bind: None,
                        proxy_tld: None,
                        bind_host: None,
                        is_default_fallback: false,
                        port_var: Some("PORT".into()),
                        host_var: None,
                        app_port: None,
                        allocated_port: None,
                        cert_path: None,
                        key_path: None,
                        cookie_domain: None,
                        public_cookie_domain: None,
                    }),
                    allocated_ports: BTreeMap::new(),
                    stop_signal: StopSignal::SIGTERM,
                    stop_timeout_ms: 1_500,
                    restart: RestartPolicy::Never,
                    max_restarts: 0,
                    health: None,
                    stdio: runtree_protocol::StdioMode::Auto,
                    limits: None,
                    before_stop: vec![],
                    after_stop: vec![],
                    cols: 80,
                    rows: 24,
                })
                .await
                .unwrap();

            let port = res.allocated_port.expect("direct mode must allocate port");
            live_ports.push(port);
            let runner = res
                .panes
                .iter()
                .find(|p| p.kind == PaneKind::Runner)
                .unwrap();
            assert_eq!(runner.route_port, Some(port));
        }

        assert_ne!(
            live_ports[0], live_ports[1],
            "worktrees must receive distinct ports"
        );
        let listening = proxy.settings().await.is_some();
        assert!(
            !listening,
            "direct-only launch must not start reverse proxy listener"
        );
        assert!(
            proxy.list_routes().is_empty(),
            "direct mode must not register proxy routes"
        );
        assert!(proxy.reserved_ports().contains(&live_ports[0]));
        assert!(proxy.reserved_ports().contains(&live_ports[1]));

        // 2. Fixed `app_port` collision with an already-bound socket fails fast with PORT_IN_USE (exit 5)
        let blocker = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let fixed_port = blocker.local_addr().unwrap().port();
        let clash = pty
            .start_service(StartServiceRequest {
                sensitive: Default::default(),
                deployment_id: "rt-direct-wt-c-local".into(),
                repo_root: cwd.clone(),
                worktree_slug: "wt-c".into(),
                worktree_path: cwd.clone(),
                env_name: "local".into(),
                service_id: "webapp".into(),
                scope: ServiceScope::Run,
                cwd: cwd.clone(),
                command: "sleep 30".into(),
                env: BTreeMap::new(),
                caller_path: None,
                caller_env: BTreeMap::new(),
                splits: vec![SplitLaunchSpec {
                    name: "runner".into(),
                    kind: PaneKind::Runner,
                    cwd: cwd.clone(),
                    command: Some("sleep 30".into()),
                    size_pct: Some(100),
                }],
                route: Some(runtree_protocol::RouteRegistrationSpec {
                    mode: runtree_protocol::RouteMode::Direct,
                    hostname: "local.condens.io".into(),
                    public_hostname: None,
                    paths: vec![],
                    url: format!("https://local.condens.io:{fixed_port}/app"),
                    https: true,
                    proxy_port: 0,
                    proxy_bind: None,
                    proxy_tld: None,
                    bind_host: None,
                    is_default_fallback: false,
                    port_var: Some("PORT".into()),
                    host_var: None,
                    app_port: Some(fixed_port),
                    allocated_port: Some(fixed_port),
                    cert_path: None,
                    key_path: None,
                    cookie_domain: None,
                    public_cookie_domain: None,
                }),
                allocated_ports: BTreeMap::new(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1_500,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .unwrap_err();
        assert_eq!(clash.code, "PORT_IN_USE");
        assert_eq!(
            clash.exit_code,
            runtree_protocol::ExitCode::Conflict.as_i32()
        );
        drop(blocker);

        // 3. Log-extracted bound port parser recognizes custom dev hostnames
        let custom_ports = probes::extract_bound_ports_from_logs(
            "  ➜  Local:   https://local.condens.io:8080/app\n  ➜  API: http://127.0.0.1:3100\n",
            Some("local.condens.io"),
        );
        assert!(custom_ports.contains(&8080), "ports={custom_ports:?}");
        assert!(custom_ports.contains(&3100), "ports={custom_ports:?}");

        // Clean up panes and verify direct_ports are released
        for slug in ["wt-a", "wt-b"] {
            let _ = pty
                .stop_service(&runtree_protocol::StopServiceRequest {
                    deployment: runtree_protocol::DeploymentKey::new(
                        &cwd,
                        "local",
                        &format!("{cwd}/{slug}"),
                        ServiceScope::Run,
                    ),
                    service_id: "webapp".into(),
                    force: true,
                    skip_hooks: false,
                    timeout_override_ms: None,
                })
                .await;
        }
        assert!(!proxy.reserved_ports().contains(&live_ports[0]));
        assert!(!proxy.reserved_ports().contains(&live_ports[1]));
    }

    #[tokio::test]
    async fn continuous_health_monitor_tracks_degraded_unhealthy_and_restarts() {
        use crate::proxy::ProxyManager;
        use crate::pty_manager::PtyManager;
        use runtree_protocol::{
            HealthAction, ResolvedHealthCheck, RpcPushEvent, ServiceHealthState,
        };

        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().to_string_lossy().to_string();
        let marker_warn = tmp.path().join("warn_ok");
        std::fs::write(&marker_warn, "ok").unwrap();

        let (tx, _rx) = broadcast::channel::<RpcPushEvent>(128);
        let proxy = Arc::new(ProxyManager::new());
        let pty = PtyManager::new(proxy, tx);

        // 1. `action: warn` -> Healthy -> Degraded -> Unhealthy -> recovers back to Healthy without restarting
        let warn_health = ResolvedHealthCheck {
            tcp: None,
            tcp_send: None,
            tcp_expect: None,
            http: None,
            headers: BTreeMap::new(),
            response_headers: BTreeMap::new(),
            body_contains: vec![],
            body_not_contains: vec![],
            json: BTreeMap::new(),
            command: Some(format!("test -f '{}'", marker_warn.display())),
            shell: None,
            cwd: Some(cwd.clone()),
            command_env: None,
            status: 200,
            interval_ms: 120,
            timeout_ms: 1_000,
            failures: 2,
            action: HealthAction::Warn,
            startup_grace_ms: 0,
            loopback_rewrites: vec![],
        };
        let started_warn = pty
            .start_service(StartServiceRequest {
                sensitive: Default::default(),
                deployment_id: "rt-health-main-local".into(),
                repo_root: cwd.clone(),
                worktree_slug: "main".into(),
                worktree_path: cwd.clone(),
                env_name: "local".into(),
                service_id: "warn-svc".into(),
                scope: ServiceScope::Run,
                cwd: cwd.clone(),
                command: "sleep 30".into(),
                env: BTreeMap::new(),
                caller_path: std::env::var("PATH").ok(),
                caller_env: BTreeMap::new(),
                splits: vec![SplitLaunchSpec {
                    name: "runner".into(),
                    kind: PaneKind::Runner,
                    cwd: cwd.clone(),
                    command: None,
                    size_pct: Some(100),
                }],
                route: None,
                allocated_ports: BTreeMap::new(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1_000,
                restart: RestartPolicy::Never,
                max_restarts: 3,
                health: Some(warn_health),
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .unwrap();
        let warn_pid = started_warn.panes[0].pid;

        // Wait for initial Healthy
        let mut became_healthy = false;
        for _ in 0..30 {
            if let Some(p) = pty
                .list_panes()
                .into_iter()
                .find(|p| p.pane_id == started_warn.runner_pane_id)
                && p.health == Some(ServiceHealthState::Healthy)
                && p.last_healthy_at.is_some()
            {
                became_healthy = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        assert!(became_healthy, "expected warn-svc to become Healthy");

        // Break health probe -> must reach Unhealthy (with >=2 failures, same PID)
        std::fs::remove_file(&marker_warn).unwrap();
        let mut saw_unhealthy = false;
        for _ in 0..40 {
            if let Some(p) = pty
                .list_panes()
                .into_iter()
                .find(|p| p.pane_id == started_warn.runner_pane_id)
                && p.health == Some(ServiceHealthState::Unhealthy)
            {
                assert!(p.consecutive_failures >= 2);
                assert!(p.last_health_error.is_some());
                assert_eq!(p.pid, warn_pid, "action: warn must NOT restart process");
                saw_unhealthy = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        assert!(
            saw_unhealthy,
            "expected warn-svc to transition to Unhealthy"
        );

        // Restore marker -> must recover back to Healthy
        std::fs::write(&marker_warn, "ok").unwrap();
        let mut recovered = false;
        for _ in 0..30 {
            if let Some(p) = pty
                .list_panes()
                .into_iter()
                .find(|p| p.pane_id == started_warn.runner_pane_id)
                && p.health == Some(ServiceHealthState::Healthy)
                && p.consecutive_failures == 0
            {
                recovered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        assert!(recovered, "expected warn-svc to recover back to Healthy");

        pty.stop_service(&runtree_protocol::StopServiceRequest {
            deployment: runtree_protocol::DeploymentKey::new(
                &cwd,
                "local",
                &cwd,
                ServiceScope::Run,
            ),
            service_id: "warn-svc".into(),
            force: true,
            skip_hooks: false,
            timeout_override_ms: None,
        })
        .await
        .unwrap();

        // 2. `action: restart` -> deletes marker -> daemon restarts runner -> slow reboot honors
        //    startup_grace_ms (never killed mid-boot) -> marker recreated & Healthy with restart_count == 1
        let marker_restart = tmp.path().join("restart_ok");
        let boot_once_flag = tmp.path().join("booted_once");
        let restart_health = ResolvedHealthCheck {
            tcp: None,
            tcp_send: None,
            tcp_expect: None,
            http: None,
            headers: BTreeMap::new(),
            response_headers: BTreeMap::new(),
            body_contains: vec![],
            body_not_contains: vec![],
            json: BTreeMap::new(),
            command: Some(format!("test -f '{}'", marker_restart.display())),
            shell: None,
            cwd: Some(cwd.clone()),
            command_env: None,
            status: 200,
            interval_ms: 120,
            timeout_ms: 1_000,
            failures: 2,
            action: HealthAction::Restart,
            startup_grace_ms: 4_000,
            loopback_rewrites: vec![],
        };
        let started_restart = pty
            .start_service(StartServiceRequest {
                sensitive: Default::default(),
                deployment_id: "rt-health-main-local".into(),
                repo_root: cwd.clone(),
                worktree_slug: "main".into(),
                worktree_path: cwd.clone(),
                env_name: "local".into(),
                service_id: "restart-svc".into(),
                scope: ServiceScope::Run,
                cwd: cwd.clone(),
                // First boot is instant; second boot sleeps 0.6s (> failures * interval_ms = 240ms)
                // to verify post-restart startup_grace protects slow reboots without re-killing.
                command: format!(
                    "if [ -f '{}' ]; then sleep 0.6; else touch '{}'; fi; touch '{}' && exec sleep 30",
                    boot_once_flag.display(),
                    boot_once_flag.display(),
                    marker_restart.display()
                ),
                env: BTreeMap::new(),
                caller_path: std::env::var("PATH").ok(),
                caller_env: BTreeMap::new(),
                splits: vec![SplitLaunchSpec {
                    name: "runner".into(),
                    kind: PaneKind::Runner,
                    cwd: cwd.clone(),
                    command: None,
                    size_pct: Some(100),
                }],
                route: None,
                allocated_ports: BTreeMap::new(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1_000,
                restart: RestartPolicy::Never,
                max_restarts: 2,
                health: Some(restart_health),
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .unwrap();
        let initial_pid = started_restart.panes[0].pid;

        let mut init_healthy = false;
        for _ in 0..30 {
            if let Some(p) = pty
                .list_panes()
                .into_iter()
                .find(|p| p.pane_id == started_restart.runner_pane_id)
                && p.health == Some(ServiceHealthState::Healthy)
            {
                init_healthy = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        assert!(init_healthy, "expected restart-svc to start Healthy");

        // Break marker -> health monitor must restart process (even though restart: never!)
        // and grant startup_grace to the 0.6s reboot so it recovers in exactly 1 restart.
        std::fs::remove_file(&marker_restart).unwrap();
        let mut restarted_and_recovered = false;
        for _ in 0..60 {
            if let Some(p) = pty
                .list_panes()
                .into_iter()
                .find(|p| p.pane_id == started_restart.runner_pane_id)
                && p.restart_count == 1
                && p.pid != initial_pid
                && p.health == Some(ServiceHealthState::Healthy)
                && marker_restart.exists()
            {
                restarted_and_recovered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            restarted_and_recovered,
            "expected action: restart to recycle pane once with post-restart startup_grace and recover Healthy; panes={:?}",
            pty.list_panes()
        );

        pty.stop_service(&runtree_protocol::StopServiceRequest {
            deployment: runtree_protocol::DeploymentKey::new(
                &cwd,
                "local",
                &cwd,
                ServiceScope::Run,
            ),
            service_id: "restart-svc".into(),
            force: true,
            skip_hooks: false,
            timeout_override_ms: None,
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn env_command_ram_cache_and_direct_eval_never_leak_stdout_or_write_disk() {
        use crate::server::EnvCommandCache;
        use runtree_protocol::EnvCommandFormat;

        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().to_string_lossy().to_string();

        // 1. Direct evaluation parses JSON and dotenv cleanly
        let json_vars = probes::eval_env_command_direct(
            r#"printf '{"DB_PASS":"s3cr3t","REGION":"eu"}'"#,
            None,
            &cwd,
            EnvCommandFormat::Auto,
            5_000,
            std::env::var("PATH").ok().as_deref(),
            &BTreeMap::new(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(json_vars.get("DB_PASS").unwrap(), "s3cr3t");
        assert_eq!(json_vars.get("REGION").unwrap(), "eu");

        // 2. Failing command scrubs stderr and NEVER echoes partial stdout secrets!
        let err = probes::eval_env_command_direct(
            r#"echo "TOP_SECRET_STDOUT=leaked_value_999"; echo "auth expired" >&2; exit 1"#,
            None,
            &cwd,
            EnvCommandFormat::Dotenv,
            5_000,
            std::env::var("PATH").ok().as_deref(),
            &BTreeMap::new(),
            Some("run my-cli login"),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "ENV_COMMAND_FAILED");
        assert!(
            !err.message.contains("leaked_value_999"),
            "stdout must never leak on error: {}",
            err.message
        );
        assert!(err.message.contains("auth expired"));
        assert_eq!(err.hint.as_deref(), Some("run my-cli login"));

        // 3. RAM-only cache: hit, TTL expiry, 0ms non-caching, clear, and zero files created in cwd
        let cache = EnvCommandCache::new();
        cache.insert(
            "k1".into(),
            json_vars.clone(),
            "2026-12-14T20:00:00Z".into(),
            60_000,
        );
        let (hit, ts) = cache.get("k1").expect("expected RAM cache hit");
        assert_eq!(hit.get("DB_PASS").unwrap(), "s3cr3t");
        assert_eq!(ts, "2026-12-14T20:00:00Z");

        cache.insert("k-nocache".into(), json_vars.clone(), "now".into(), 0);
        assert!(cache.get("k-nocache").is_none(), "ttl=0 must not cache");

        cache.insert("k-short".into(), json_vars.clone(), "now".into(), 60);
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(
            cache.get("k-short").is_none(),
            "expired entry must be evicted"
        );

        cache.clear();
        assert!(cache.get("k1").is_none());
        assert_eq!(
            std::fs::read_dir(tmp.path()).unwrap().count(),
            0,
            "must write zero files to disk"
        );
    }

    #[tokio::test]
    async fn proxy_share_cookies_rewrites_set_cookie_headers_and_skips_host_prefix() {
        use crate::proxy::{ProxyManager, rewrite_set_cookie_domain};
        use http_body_util::Full;
        use hyper::body::Bytes;
        use hyper::server::conn::http1;
        use hyper::service::service_fn;
        use hyper_util::rt::TokioIo;
        use runtree_protocol::{EnsureProxyRequest, RouteInfo};

        // 1. Unit cases for `rewrite_set_cookie_domain`
        assert_eq!(
            rewrite_set_cookie_domain("sid=abc123; Path=/; HttpOnly", "myapp.localhost"),
            "sid=abc123; Path=/; HttpOnly; Domain=myapp.localhost"
        );
        assert_eq!(
            rewrite_set_cookie_domain(
                "sid=abc123; Domain=feat-a.myapp.localhost; Path=/",
                "myapp.localhost"
            ),
            "sid=abc123; Domain=myapp.localhost; Path=/"
        );
        assert_eq!(
            rewrite_set_cookie_domain(
                "sid=abc123; Domain=.api.feat-a.myapp.localhost; Path=/",
                "myapp.localhost"
            ),
            "sid=abc123; Domain=myapp.localhost; Path=/"
        );
        assert_eq!(
            rewrite_set_cookie_domain("__Host-csrf=xyz; Path=/; Secure", "myapp.localhost"),
            "__Host-csrf=xyz; Path=/; Secure"
        );
        assert_eq!(
            rewrite_set_cookie_domain("ext=1; Domain=auth.example.com; Path=/", "myapp.localhost"),
            "ext=1; Domain=auth.example.com; Path=/"
        );

        // 2. Live HTTP proxy round-trip rewriting multiple Set-Cookie headers
        let upstream_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        let upstream_task = tokio::spawn(async move {
            if let Ok((stream, _)) = upstream_listener.accept().await {
                let io = TokioIo::new(stream);
                let _ = http1::Builder::new()
                    .serve_connection(
                        io,
                        service_fn(|_req| async move {
                            let resp = hyper::Response::builder()
                                .status(200)
                                .header("set-cookie", "session=tok1; Path=/; HttpOnly")
                                .header(
                                    "set-cookie",
                                    "prefs=dark; Domain=feat-a.myapp.localhost; Path=/",
                                )
                                .header("set-cookie", "__Host-csrf=sec; Path=/; Secure")
                                .header("set-cookie", "ext=1; Domain=other.example.com; Path=/")
                                .body(Full::new(Bytes::from_static(b"logged-in")))
                                .unwrap();
                            Ok::<_, std::convert::Infallible>(resp)
                        }),
                    )
                    .await;
            }
        });

        let proxy = ProxyManager::new();
        let proxy_port = proxy.allocate_port().unwrap();
        proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: proxy_port,
                bind: Some("127.0.0.1".into()),
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();
        proxy.register_route(RouteInfo {
            hostname: "feat-a.myapp.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: format!("http://feat-a.myapp.localhost:{proxy_port}"),
            target_port: upstream_port,
            repo_root: "/tmp/myapp".into(),
            worktree_slug: "feat-a".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            pane_id: Some("p-cookie".into()),
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: Some("myapp.localhost".into()),
            public_cookie_domain: None,
            deployment_id: None,
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let resp = client
            .get(format!("http://127.0.0.1:{proxy_port}/login"))
            .header("host", format!("feat-a.myapp.localhost:{proxy_port}"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        let cookies: Vec<String> = resp
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|v| v.to_str().unwrap().to_string())
            .collect();
        assert_eq!(
            cookies,
            vec![
                "session=tok1; Path=/; HttpOnly; Domain=myapp.localhost",
                "prefs=dark; Domain=myapp.localhost; Path=/",
                "__Host-csrf=sec; Path=/; Secure",
                "ext=1; Domain=other.example.com; Path=/",
            ]
        );

        proxy.shutdown().await;
        upstream_task.abort();
    }

    #[tokio::test]
    async fn execute_adhoc_passthrough_and_captured_handle_exit_codes_redaction_and_timeouts() {
        use runtree_protocol::ResolvedExec;

        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().to_string_lossy().to_string();

        // 1. Passthrough preserves exact non-zero exit code (42)
        let exec_42 = ResolvedExec {
            sensitive: Default::default(),
            service_id: Some("api".into()),
            cwd: cwd.clone(),
            command: vec![
                "python3".into(),
                "-c".into(),
                "import sys; sys.exit(42)".into(),
            ],
            shell: None,
            env: BTreeMap::new(),
            tainted_env_keys: Default::default(),
            env_exclude: vec![],
            confirm: false,
        };
        let code = orchestrator::execute_adhoc_passthrough(&exec_42, None)
            .await
            .unwrap();
        assert_eq!(code, 42);

        // 2. Captured mode runs via `--shell`, separates stdout/stderr, and redacts known secrets
        let mut cap_sensitive = runtree_protocol::SensitiveValues::default();
        cap_sensitive.record_secret("super-secret-pass-99");
        let exec_cap = ResolvedExec {
            sensitive: cap_sensitive,
            service_id: Some("api".into()),
            cwd: cwd.clone(),
            command: vec![
                "echo \"DATABASE_URL=postgres://admin:super-secret-pass-99@127.0.0.1:5432/app\"; echo \"warn: ok\" >&2".into(),
            ],
            shell: Some("sh -c".into()),
            env: BTreeMap::from([("CUSTOM_GREETING".into(), "hello".into())]),
            tainted_env_keys: Default::default(),
            env_exclude: vec![],
            confirm: false,
        };
        let res = orchestrator::execute_adhoc_captured(&exec_cap, 5_000)
            .await
            .unwrap();
        assert_eq!(res.exit_code, 0);
        assert!(
            !res.stdout.contains("super-secret-pass-99"),
            "captured stdout must scrub credentials: {}",
            res.stdout
        );
        assert!(res.stderr.contains("warn: ok"));

        // 3. Captured non-zero exit returns EXEC_FAILED (exit 7) with processExitCode + stderr
        let exec_fail = ResolvedExec {
            sensitive: Default::default(),
            service_id: Some("api".into()),
            cwd: cwd.clone(),
            command: vec!["echo boom >&2; exit 3".into()],
            shell: Some("sh -c".into()),
            env: BTreeMap::new(),
            tainted_env_keys: Default::default(),
            env_exclude: vec![],
            confirm: false,
        };
        let fail_err = orchestrator::execute_adhoc_captured(&exec_fail, 5_000)
            .await
            .unwrap_err();
        assert_eq!(fail_err.code, "EXEC_FAILED");
        assert_eq!(
            fail_err.exit_code,
            runtree_protocol::ExitCode::ServiceExited.as_i32()
        );
        let details = fail_err.details.unwrap();
        assert_eq!(details["processExitCode"], 3);
        assert!(details["stderr"].as_str().unwrap().contains("boom"));

        // 4. Timeout reaps child process group cleanly (both passthrough and captured)
        let exec_slow = ResolvedExec {
            sensitive: Default::default(),
            service_id: None,
            cwd,
            command: vec!["sleep".into(), "20".into()],
            shell: None,
            env: BTreeMap::new(),
            tainted_env_keys: Default::default(),
            env_exclude: vec![],
            confirm: false,
        };
        let to_err = orchestrator::execute_adhoc_passthrough(&exec_slow, Some(150))
            .await
            .unwrap_err();
        assert_eq!(to_err.code, "EXEC_TIMEOUT");
        assert_eq!(
            to_err.exit_code,
            runtree_protocol::ExitCode::ReadyTimeout.as_i32()
        );
    }

    #[tokio::test]
    async fn daemon_connect_probe_distinguishes_absent_stale_overlong_and_live_refused() {
        use crate::client::{DaemonClient, DaemonConnectProbe};
        use crate::server::DaemonMetaFile;

        let tmp = tempfile::tempdir().unwrap();

        // 1. Genuine absent socket -> NotRunning
        let absent_sock = tmp.path().join("absent.sock");
        let absent_meta = tmp.path().join("absent.json");
        assert!(matches!(
            DaemonClient::try_connect_probe_at(&absent_sock, &absent_meta).await,
            DaemonConnectProbe::NotRunning
        ));

        // 2. Overlong Unix socket path -> Unreachable (never silently NotRunning!)
        let overlong_sock = tmp.path().join("a".repeat(130)).join("daemon.sock");
        assert!(matches!(
            DaemonClient::try_connect_probe_at(&overlong_sock, &absent_meta).await,
            DaemonConnectProbe::Unreachable(msg) if msg.contains("OS limit") || msg.contains("exceeds")
        ));

        // 3. Stale socket with dead PID in daemon.json -> NotRunning
        let stale_sock = tmp.path().join("stale.sock");
        let stale_meta = tmp.path().join("stale.json");
        {
            let _listener = std::os::unix::net::UnixListener::bind(&stale_sock).unwrap();
        }
        let dead_meta = DaemonMetaFile {
            pid: 999_999,
            version: "0.1.0".into(),
            socket_path: stale_sock.to_string_lossy().into(),
            started_at: "2026-12-23T00:00:00Z".into(),
        };
        std::fs::write(&stale_meta, serde_json::to_string(&dead_meta).unwrap()).unwrap();
        assert!(matches!(
            DaemonClient::try_connect_probe_at(&stale_sock, &stale_meta).await,
            DaemonConnectProbe::NotRunning
        ));

        // 4. ConnectionRefused with LIVE PID in daemon.json -> Unreachable
        let live_meta = DaemonMetaFile {
            pid: std::process::id(),
            version: "0.1.0".into(),
            socket_path: stale_sock.to_string_lossy().into(),
            started_at: "2026-12-23T00:00:00Z".into(),
        };
        std::fs::write(&stale_meta, serde_json::to_string(&live_meta).unwrap()).unwrap();
        assert!(matches!(
            DaemonClient::try_connect_probe_at(&stale_sock, &stale_meta).await,
            DaemonConnectProbe::Unreachable(msg) if msg.contains("refused connection")
        ));
    }

    #[test]
    fn validate_verify_targets_enforces_ownership_shared_owners_placeholders_and_external_urls() {
        use runtree_core::resolver::{ResolveOptions, resolve_deployment};
        use runtree_core::state::shared_service_key;
        use runtree_protocol::{AgentOrigin, PaneInfo, RuntreeConfig, ServiceOrigin, WorktreeInfo};

        let tmp = tempfile::tempdir().unwrap();
        let main_path = tmp.path().join("main");
        let feat_path = tmp.path().join("feat");
        std::fs::create_dir_all(&main_path).unwrap();
        std::fs::create_dir_all(&feat_path).unwrap();

        let cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "vtest",
            "services": {
                "api": {
                    "environments": {
                        "local": {
                            "command": "echo api",
                            "route": { "mode": "direct", "appPort": 18080 },
                            "verify": {
                                "health": { "http": "http://127.0.0.1:{{ port }}/health" }
                            }
                        }
                    }
                },
                "dynapi": {
                    "environments": {
                        "local": {
                            "command": "echo dyn",
                            "route": { "mode": "direct" },
                            "verify": {
                                "health": { "http": "http://127.0.0.1:{{ port }}/health" }
                            }
                        }
                    }
                },
                "db": {
                    "environments": {
                        "local": {
                            "scope": "repository",
                            "command": "echo db",
                            "ports": { "pg": 15432 },
                            "verify": {
                                "ping": { "command": "echo ok" }
                            }
                        }
                    }
                },
                "ext": {
                    "environments": {
                        "remote": {
                            "url": "http://127.0.0.1:19999",
                            "verify": {
                                "up": { "http": "{{ url }}/health" }
                            }
                        }
                    }
                }
            }
        }))
        .unwrap();
        cfg.validate().unwrap();

        let repo_root = main_path.to_string_lossy().to_string();
        let feat_wt = WorktreeInfo {
            path: feat_path.to_string_lossy().to_string(),
            head: "abc".into(),
            branch: Some("feat".into()),
            slug: "feat".into(),
            is_main: false,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Git,
        };

        // 1. Fixed-port managed service owned only by `main` -> rejected for `feat` with SERVICE_NOT_RUNNING
        let feat_api = resolve_deployment(
            &cfg,
            &feat_wt,
            "api=local",
            &repo_root,
            &ResolveOptions::default(),
        )
        .unwrap();
        let main_pane = PaneInfo {
            pane_id: "p-main".into(),
            deployment_id: "rt-vtest-main".into(),
            repo_root: repo_root.clone(),
            worktree_slug: "main".into(),
            worktree_path: repo_root.clone(),
            env_name: "api=local".into(),
            service_id: "api".into(),
            scope: ServiceScope::Run,
            name: "api".into(),
            kind: PaneKind::Runner,
            transport: runtree_protocol::PaneTransport::Pty,
            cwd: repo_root.clone(),
            command: "echo api".into(),
            pid: Some(1234),
            running: true,
            exit_code: None,
            cols: 80,
            rows: 24,
            size_pct: None,
            route_port: Some(18080),
            allocated_ports: BTreeMap::new(),
            health: None,
            consecutive_failures: 0,
            last_healthy_at: None,
            last_health_error: None,
            restart_count: 0,
            telemetry: None,
        };
        let err = live::validate_verify_targets_with_shared(
            &feat_api,
            None,
            &[main_pane],
            &BTreeMap::new(),
        )
        .unwrap_err();
        assert_eq!(err.code, "SERVICE_NOT_RUNNING");
        assert_eq!(err.exit_code, runtree_protocol::ExitCode::NotFound.as_i32());
        assert!(!err.hint.as_deref().unwrap_or("").contains("--id "));

        // 2. Shared repository-scoped service: fails if owned solely by `main`, passes once `feat` owns it
        let feat_db = resolve_deployment(
            &cfg,
            &feat_wt,
            "db=local",
            &repo_root,
            &ResolveOptions::default(),
        )
        .unwrap();
        let db_pane = PaneInfo {
            pane_id: "p-db".into(),
            deployment_id: "rt-vtest-shared-local".into(),
            repo_root: repo_root.clone(),
            worktree_slug: "main".into(),
            worktree_path: repo_root.clone(),
            env_name: "local".into(),
            service_id: "db".into(),
            scope: ServiceScope::Repository,
            name: "db".into(),
            kind: PaneKind::Runner,
            transport: runtree_protocol::PaneTransport::Pty,
            cwd: repo_root.clone(),
            command: "echo db".into(),
            pid: Some(2345),
            running: true,
            exit_code: None,
            cols: 80,
            rows: 24,
            size_pct: None,
            route_port: None,
            allocated_ports: BTreeMap::from([("pg".into(), 15432)]),
            health: None,
            consecutive_failures: 0,
            last_healthy_at: None,
            last_health_error: None,
            restart_count: 0,
            telemetry: None,
        };
        let mut feat_db_run = feat_db.run_record();
        feat_db_run
            .origins
            .insert("db".into(), ServiceOrigin::Runtree);
        let owner_key = shared_service_key(&repo_root, "local", "db");
        let only_main = BTreeMap::from([(owner_key.clone(), vec!["rt-vtest-main".into()])]);
        let err = live::validate_verify_targets_with_shared(
            &feat_db,
            Some(&feat_db_run),
            std::slice::from_ref(&db_pane),
            &only_main,
        )
        .unwrap_err();
        assert_eq!(err.code, "SERVICE_NOT_RUNNING");

        let with_feat = BTreeMap::from([(
            owner_key,
            vec!["rt-vtest-main".into(), feat_db.deployment_id.clone()],
        )]);
        assert!(
            live::validate_verify_targets_with_shared(
                &feat_db,
                Some(&feat_db_run),
                &[db_pane],
                &with_feat,
            )
            .is_ok()
        );

        // 3. Unresolved `<dynapi-port>` placeholder rejected upfront even if check had no related services
        let mut feat_dyn = resolve_deployment(
            &cfg,
            &feat_wt,
            "dynapi=local",
            &repo_root,
            &ResolveOptions::default(),
        )
        .unwrap();
        feat_dyn.verify[0].related_services.clear();
        let err = live::validate_verify_targets_with_shared(&feat_dyn, None, &[], &BTreeMap::new())
            .unwrap_err();
        assert_eq!(err.code, "SERVICE_NOT_RUNNING");

        // 4. Declared external `url:` check is preserved even with no recorded run
        let feat_ext = resolve_deployment(
            &cfg,
            &feat_wt,
            "ext=remote",
            &repo_root,
            &ResolveOptions::default(),
        )
        .unwrap();
        assert!(
            live::validate_verify_targets_with_shared(&feat_ext, None, &[], &BTreeMap::new())
                .is_ok()
        );

        // 5. Exited owned runner pane (both fixed-port and dynamic-port) is reported as
        // `runnerState: "exited"` with logs + restart/start guidance instead of placeholder/live retry.
        let mut feat_api_run = feat_api.run_record();
        feat_api_run
            .origins
            .insert("api".into(), ServiceOrigin::Runtree);
        let exited_fixed_pane = PaneInfo {
            pane_id: "p-feat-api-exited".into(),
            deployment_id: feat_api.deployment_id.clone(),
            repo_root: repo_root.clone(),
            worktree_slug: "feat".into(),
            worktree_path: feat_wt.path.clone(),
            env_name: feat_api.env_name.clone(),
            service_id: "api".into(),
            scope: ServiceScope::Run,
            name: "api".into(),
            kind: PaneKind::Runner,
            transport: runtree_protocol::PaneTransport::Pipe,
            cwd: feat_wt.path.clone(),
            command: "echo api".into(),
            pid: None,
            running: false,
            exit_code: Some(1),
            cols: 80,
            rows: 24,
            size_pct: None,
            route_port: Some(18080),
            allocated_ports: BTreeMap::new(),
            health: None,
            consecutive_failures: 0,
            last_healthy_at: None,
            last_health_error: None,
            restart_count: 0,
            telemetry: None,
        };
        let exited_err = live::validate_verify_targets_with_shared(
            &feat_api,
            Some(&feat_api_run),
            &[exited_fixed_pane],
            &BTreeMap::new(),
        )
        .unwrap_err();
        assert_eq!(exited_err.code, "SERVICE_NOT_RUNNING");
        let details = exited_err.details.as_ref().unwrap();
        assert_eq!(details["runnerState"], "exited");
        assert_eq!(details["exitedServices"][0]["service"], "api");
        assert_eq!(details["exitedServices"][0]["exitCode"], 1);
        let hint = exited_err.hint.as_deref().unwrap_or("");
        assert!(hint.contains("runtree logs api --id "), "{hint}");
        assert!(hint.contains("runtree restart api --id "), "{hint}");
        assert!(hint.contains("runtree start "), "{hint}");
        assert!(!hint.contains("runtree verify "), "{hint}");
    }

    #[tokio::test]
    async fn task_timeout_hint_mentions_default_2m_and_10m_example() {
        let tmp = tempfile::tempdir().unwrap();
        let task = runtree_protocol::ResolvedTask {
            scope: ServiceScope::Run,
            lock_key: format!("task:test:timeout:{}", tmp.path().display()),
            check: None,
            sensitive: Default::default(),
            id: "build".into(),
            dir: ".".into(),
            cwd: tmp.path().to_string_lossy().to_string(),
            command: "sleep 10".into(),
            shell: None,
            file: None,
            description: None,
            env_from: None,
            depends_on: vec![],
            env: BTreeMap::new(),
            tainted_env_keys: Default::default(),
            timeout_ms: 150,
            confirm: false,
        };
        let err = orchestrator::execute_task(&task).await.unwrap_err();
        assert_eq!(err.code, "TASK_TIMEOUT");
        assert_eq!(
            err.exit_code,
            runtree_protocol::ExitCode::ReadyTimeout.as_i32()
        );
        let hint = err.hint.expect("TASK_TIMEOUT should include a hint");
        assert!(hint.contains("2m"), "hint missing 2m default: {hint}");
        assert!(
            hint.contains("timeout: 10m"),
            "hint missing timeout: 10m example: {hint}"
        );
    }

    #[test]
    fn tls_hardening_isolates_custom_ca_bundle_checks_key_mode_and_restricts_sni_signing() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let tls_dir = tmp.path().join("tls");
        let ca = tls::ensure_local_ca_in(&tls_dir).unwrap();
        let shared_bundle = tls::ensure_merged_ca_bundle_in(&tls_dir, None).unwrap();
        assert_eq!(shared_bundle, tls_dir.join("ca-bundle.pem"));
        let shared_before = std::fs::read_to_string(&shared_bundle).unwrap();

        // Merging a repository-supplied custom cert writes to a distinct content-addressed bundle
        // and MUST NOT overwrite the shared `ca-bundle.pem`.
        let custom_cert_path = tmp.path().join("custom.pem");
        std::fs::write(
            &custom_cert_path,
            "-----BEGIN CERTIFICATE-----\nCUSTOM_REPO_CERT_DATA\n-----END CERTIFICATE-----\n",
        )
        .unwrap();
        let custom_bundle =
            tls::ensure_merged_ca_bundle_in(&tls_dir, Some(&custom_cert_path)).unwrap();
        assert_ne!(custom_bundle, shared_bundle);
        assert!(
            custom_bundle
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("ca-bundle-custom-")
        );
        let shared_after = std::fs::read_to_string(&shared_bundle).unwrap();
        assert_eq!(shared_before, shared_after);
        assert!(!shared_after.contains("CUSTOM_REPO_CERT_DATA"));

        // Even if SSL_CERT_FILE points at the custom bundle inside `tls_dir`, regenerating the
        // shared bundle MUST ignore it and never copy the custom repo cert into `ca-bundle.pem`.
        let custom_bundle_str = custom_bundle.to_string_lossy().to_string();
        let rebuilt_shared =
            tls::ensure_merged_ca_bundle_in_with_env(&tls_dir, None, Some(&custom_bundle_str))
                .unwrap();
        let rebuilt_text = std::fs::read_to_string(&rebuilt_shared).unwrap();
        assert!(
            !rebuilt_text.contains("CUSTOM_REPO_CERT_DATA"),
            "shared CA bundle must not re-embed custom bundle via SSL_CERT_FILE"
        );

        // DynamicSniResolver signs localhost, *.localhost, *.{tld}, and allowlisted routes,
        // but refuses to mint certificates for arbitrary external domains.
        let allowlist: tls::SniHostAllowlistFn =
            std::sync::Arc::new(|h: &str| h == "preview.internal.example");
        let resolver =
            tls::DynamicSniResolver::with_allowlist(ca, "dev".into(), Some(allowlist)).unwrap();
        assert!(resolver.resolve_for_host("localhost").is_some());
        assert!(resolver.resolve_for_host("api.localhost").is_some());
        assert!(resolver.resolve_for_host("app.dev").is_some());
        assert!(
            resolver
                .resolve_for_host("preview.internal.example")
                .is_some()
        );
        assert!(
            resolver.resolve_for_host("accounts.google.com").is_none(),
            "DynamicSniResolver must refuse arbitrary external SNI hostnames"
        );

        // Overly permissive `ca-key.pem` (mode 0644) must be rejected when reloading CA.
        let key_path = tls_dir.join("ca-key.pem");
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let err = tls::ensure_local_ca_in(&tls_dir).err().unwrap();
        assert_eq!(err.code, "INSECURE_PATH");
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    #[tokio::test]
    async fn https_probe_rejects_untrusted_cert_when_using_remote_verified_tls_config() {
        use tokio::io::AsyncWriteExt;

        // Spin up a self-signed TLS listener on loopback, then connect using the remote (non-loopback)
        // verified ClientConfig (`probe_tls_config_for_peer(93.184.216.34)`) to prove untrusted certs fail!
        let tmp = tempfile::tempdir().unwrap();
        let server_cfg =
            tls::build_tls_server_config_in(None, None, Some(tmp.path()), "localhost", None)
                .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(server_cfg);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            if let Ok((stream, _)) = listener.accept().await
                && let Ok(mut tls_stream) = acceptor.accept(stream).await
            {
                let _ = tls_stream.shutdown().await;
            }
        });

        let remote_cfg = probes::probe_tls_config_for_peer("93.184.216.34".parse().unwrap()).await;
        let connector = tokio_rustls::TlsConnector::from(remote_cfg);
        let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let server_name = rustls::pki_types::ServerName::try_from("localhost".to_string()).unwrap();
        let res = connector.connect(server_name, stream).await;
        assert!(
            res.is_err(),
            "remote verified probe TLS config must reject untrusted self-signed certificate"
        );
        server.abort();
    }
}
