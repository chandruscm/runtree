use serde_json::json;

use runtree_daemon::client::DaemonClient;
use runtree_daemon::tls::{get_tls_status, trust_local_ca};
use runtree_protocol::{ExitCode, RuntreeResult};

use crate::cli_args::{DaemonCommands, TlsCommands};
use crate::output::{outln, print_json_ok, should_emit_json};

pub(crate) async fn handle_daemon_cmd(
    action: DaemonCommands,
    json_flag: bool,
    quiet: bool,
) -> RuntreeResult<ExitCode> {
    match action {
        DaemonCommands::Status => {
            let info = match DaemonClient::try_connect().await? {
                Some(mut c) => Some(c.ping().await?),
                None => None,
            };
            if should_emit_json(json_flag) {
                print_json_ok(
                    json!({
                        "running": info.is_some(),
                        "daemon": info,
                    }),
                    &[],
                );
            } else if let Some(d) = info {
                outln!(
                    "runtree daemon running (PID {}, v{}, {} pane(s), {} route(s))",
                    d.pid,
                    d.version,
                    d.pane_count,
                    d.route_count
                );
                outln!("  socket: {}", d.socket_path);
                if d.proxy_listening {
                    let scheme = if d.proxy_https { "https" } else { "http" };
                    let bind = d.proxy_bind.as_deref().unwrap_or("127.0.0.1");
                    outln!(
                        "  proxy:  {scheme}://{bind}:{}",
                        d.proxy_port.unwrap_or(1356)
                    );
                } else {
                    outln!("  proxy:  idle");
                }
            } else if !quiet {
                outln!("runtree daemon is not running.");
            }
            Ok(ExitCode::Ok)
        }
        DaemonCommands::Stop => {
            if let Some(mut c) = DaemonClient::try_connect().await? {
                let _ = c.shutdown().await;
                if should_emit_json(json_flag) {
                    print_json_ok(json!({ "stopped": true }), &[]);
                } else if !quiet {
                    outln!("Stopped runtree background daemon.");
                }
            } else if should_emit_json(json_flag) {
                print_json_ok(json!({ "stopped": false, "wasRunning": false }), &[]);
            } else if !quiet {
                outln!("runtree daemon was not running.");
            }
            Ok(ExitCode::Ok)
        }
        DaemonCommands::Routes => {
            let routes = match DaemonClient::try_connect().await? {
                Some(mut c) => c.list_routes().await?,
                None => vec![],
            };
            if should_emit_json(json_flag) {
                print_json_ok(json!({ "routes": routes }), &[]);
            } else if routes.is_empty() {
                if !quiet {
                    outln!("No active reverse-proxy routes.");
                }
            } else {
                for r in &routes {
                    outln!(
                        "  {:<42} -> 127.0.0.1:{:<5}  ({}/{} · {})",
                        r.url,
                        r.target_port,
                        r.worktree_slug,
                        r.service_id,
                        r.env_name
                    );
                }
            }
            Ok(ExitCode::Ok)
        }
        DaemonCommands::Tls { action } => match action {
            TlsCommands::Trust => {
                let path = trust_local_ca()?;
                let is_wsl = std::env::var("WSL_DISTRO_NAME").is_ok()
                    || std::env::var("WSL_INTEROP").is_ok();
                if should_emit_json(json_flag) {
                    print_json_ok(
                        json!({
                            "trusted": true,
                            "caCertPath": path.to_string_lossy(),
                            "wsl": is_wsl,
                        }),
                        &[],
                    );
                } else if !quiet {
                    outln!("✓ Trusted runtree local Root CA: {}", path.display());
                    #[cfg(not(target_os = "macos"))]
                    {
                        if is_wsl {
                            outln!(
                                "  Note (WSL2): Windows browsers use the Windows trust store — import {} into Windows Trusted Root Certification Authorities if using HTTPS from Windows.",
                                path.display()
                            );
                        } else {
                            outln!(
                                "  Note: Firefox uses its own NSS trust store unless `security.enterprise_roots.enabled` is true."
                            );
                        }
                    }
                }
                Ok(ExitCode::Ok)
            }
            TlsCommands::Status => {
                let status = get_tls_status()?;
                if should_emit_json(json_flag) {
                    print_json_ok(serde_json::to_value(&status).unwrap(), &[]);
                } else {
                    outln!(
                        "Local CA: {} (exists={}, trusted={})",
                        status.ca_cert_path,
                        status.ca_exists,
                        status.trusted
                    );
                }
                Ok(ExitCode::Ok)
            }
        },
    }
}
