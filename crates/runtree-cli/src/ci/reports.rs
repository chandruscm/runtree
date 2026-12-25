//! Redacted JUnit XML, Markdown summary, JSON envelope, and concise stderr reporting.

use std::fmt::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult, SensitiveValues};

use crate::output::{self, print_json_status};

use super::CiReport;

pub(super) async fn write_report_file(path: &Path, content: &str) -> RuntreeResult<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await.map_err(|e| {
            RuntreeError::new(
                "REPORT_WRITE_FAILED",
                format!("Failed creating parent directory {}: {e}", parent.display()),
                ExitCode::GeneralError,
            )
        })?;
    }
    tokio::fs::write(path, content).await.map_err(|e| {
        RuntreeError::new(
            "REPORT_WRITE_FAILED",
            format!("Failed writing report {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
    })
}

/// Escapes a string for XML 1.0 element bodies, scrubbing secrets first
/// and stripping characters disallowed by the XML 1.0 specification.
fn xml_escape_redacted(raw: &str, sensitive: &SensitiveValues) -> String {
    let scrubbed = sensitive.redact(raw);
    let mut out = String::with_capacity(scrubbed.len() + 16);
    for ch in scrubbed.chars() {
        let code = ch as u32;
        let valid_xml_1_0 = matches!(
            code,
            0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
        );
        if !valid_xml_1_0 {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// Escapes a string for single-line XML 1.0 attributes (`message="..."`),
/// flattening `\r`/`\n` into single spaces after scrubbing secrets.
fn xml_escape_attr_redacted(raw: &str, sensitive: &SensitiveValues) -> String {
    let flattened = raw.replace("\r\n", " ").replace(['\r', '\n'], " ");
    xml_escape_redacted(&flattened, sensitive)
}

fn format_seconds(ms: u64) -> String {
    format!("{:.3}", (ms as f64) / 1000.0)
}

/// Renders a valid XML 1.0 JUnit report containing startup, verify, and optional exec testcases,
/// with all messages and bodies scrubbed through `sensitive`.
pub(super) fn render_junit_xml(report: &CiReport, sensitive: &SensitiveValues) -> String {
    let mut tests = report.services.len() + report.verify_checks.len();
    let mut failures = report
        .services
        .iter()
        .filter(|s| !s.ok && !s.aborted && s.action != "aborted")
        .count()
        + report.verify_checks.iter().filter(|c| !c.ok).count();

    if let Some(ref exec) = report.exec
        && exec.ran
    {
        tests += 1;
        if !exec.ok {
            failures += 1;
        }
    }

    let synthetic_failure_msg = if report.exit_code != 0 && failures == 0 {
        tests += 1;
        failures += 1;
        Some(if let Some(sig) = report.interrupted_by_signal {
            format!("CI run interrupted by signal {sig}")
        } else if report.timed_out {
            "CI run timed out".to_string()
        } else if let Some(ref err) = report.startup_error {
            err.clone()
        } else {
            format!("CI run failed with exit code {}", report.exit_code)
        })
    } else {
        None
    };

    let suite_name = xml_escape_attr_redacted(&format!("runtree.{}", report.project), sensitive);
    let total_time = format_seconds(report.duration_ms);
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        xml,
        "<testsuites tests=\"{tests}\" failures=\"{failures}\" errors=\"0\" time=\"{total_time}\">"
    );
    let _ = writeln!(
        xml,
        "  <testsuite name=\"{suite_name}\" tests=\"{tests}\" failures=\"{failures}\" errors=\"0\" time=\"{total_time}\">"
    );

    for svc in &report.services {
        let name = xml_escape_attr_redacted(&svc.service, sensitive);
        let time = format_seconds(svc.duration_ms);
        if svc.aborted || svc.action == "aborted" {
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.startup\" name=\"{name}\" time=\"{time}\">"
            );
            xml.push_str("      <skipped message=\"Aborted after earlier startup failure\"/>\n");
            xml.push_str("    </testcase>\n");
        } else if svc.ok {
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.startup\" name=\"{name}\" time=\"{time}\"/>"
            );
        } else {
            let msg = svc.error.as_deref().unwrap_or("service startup failed");
            let escaped_attr = xml_escape_attr_redacted(msg, sensitive);
            let escaped_body = xml_escape_redacted(msg, sensitive);
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.startup\" name=\"{name}\" time=\"{time}\">"
            );
            let _ = writeln!(
                xml,
                "      <failure message=\"{escaped_attr}\">{escaped_body}</failure>"
            );
            xml.push_str("    </testcase>\n");
        }
    }

    for chk in &report.verify_checks {
        let name = xml_escape_attr_redacted(&chk.id, sensitive);
        let time = format_seconds(chk.duration_ms);
        if chk.ok {
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.verify\" name=\"{name}\" time=\"{time}\"/>"
            );
        } else {
            let msg = chk.error.as_deref().unwrap_or("verify check failed");
            let escaped_attr = xml_escape_attr_redacted(msg, sensitive);
            let escaped_body = xml_escape_redacted(msg, sensitive);
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.verify\" name=\"{name}\" time=\"{time}\">"
            );
            let _ = writeln!(
                xml,
                "      <failure message=\"{escaped_attr}\">{escaped_body}</failure>"
            );
            xml.push_str("    </testcase>\n");
        }
    }

    if let Some(ref exec) = report.exec
        && exec.ran
    {
        let raw_name = exec
            .command
            .first()
            .cloned()
            .unwrap_or_else(|| "exec".to_string());
        let name = xml_escape_attr_redacted(&raw_name, sensitive);
        let time = format_seconds(exec.duration_ms);
        if exec.ok {
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.exec\" name=\"{name}\" time=\"{time}\"/>"
            );
        } else {
            let msg = exec.error.as_deref().unwrap_or("command failed");
            let escaped_msg = xml_escape_attr_redacted(msg, sensitive);
            let mut body_parts = vec![msg.to_string()];
            if let Some(ref stderr) = exec.stderr
                && !stderr.is_empty()
            {
                body_parts.push(stderr.clone());
            }
            if let Some(ref stdout) = exec.stdout
                && !stdout.is_empty()
            {
                body_parts.push(stdout.clone());
            }
            let escaped_body = xml_escape_redacted(&body_parts.join("\n"), sensitive);
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.exec\" name=\"{name}\" time=\"{time}\">"
            );
            let _ = writeln!(
                xml,
                "      <failure message=\"{escaped_msg}\">{escaped_body}</failure>"
            );
            xml.push_str("    </testcase>\n");
        }
    }

    if let Some(ref msg) = synthetic_failure_msg {
        let escaped_attr = xml_escape_attr_redacted(msg, sensitive);
        let escaped_body = xml_escape_redacted(msg, sensitive);
        let _ = writeln!(
            xml,
            "    <testcase classname=\"runtree.lifecycle\" name=\"run\" time=\"{total_time}\">"
        );
        let _ = writeln!(
            xml,
            "      <failure message=\"{escaped_attr}\">{escaped_body}</failure>"
        );
        xml.push_str("    </testcase>\n");
    }

    xml.push_str("  </testsuite>\n");
    xml.push_str("</testsuites>\n");
    xml
}

fn md_cell(raw: &str, sensitive: &SensitiveValues) -> String {
    sensitive
        .redact(raw)
        .replace('|', "\\|")
        .replace('`', "\\`")
        .replace(['\r', '\n'], " ")
}

fn md_code(raw: &str, sensitive: &SensitiveValues) -> String {
    let scrubbed = sensitive
        .redact(raw)
        .replace('|', "\\|")
        .replace(['\r', '\n'], " ");
    let mut max_run = 0usize;
    let mut current = 0usize;
    for ch in scrubbed.chars() {
        if ch == '`' {
            current += 1;
            max_run = max_run.max(current);
        } else {
            current = 0;
        }
    }
    if max_run == 0 {
        format!("`{scrubbed}`")
    } else {
        let fence = "`".repeat(max_run + 1);
        format!("{fence} {scrubbed} {fence}")
    }
}

/// Renders a concise Markdown CI summary, with all fields scrubbed through `sensitive`.
pub(super) fn render_summary_markdown(report: &CiReport, sensitive: &SensitiveValues) -> String {
    let mut md = String::new();
    let status = if report.exit_code == 0 {
        "PASS"
    } else {
        "FAIL"
    };
    let project = md_cell(&report.project, sensitive);
    let worktree = md_cell(&report.worktree, sensitive);
    let selection = md_code(&report.selection, sensitive);

    let _ = writeln!(md, "## runtree CI Summary — {project} ({worktree})\n");
    let preset_note = report
        .preset
        .as_deref()
        .map(|p| format!(" · **Preset:** {}", md_code(p, sensitive)))
        .unwrap_or_default();
    let _ = writeln!(
        md,
        "**Status:** {status} (exit `{}`) · **Selection:** {selection}{preset_note} · **Duration:** {}ms\n",
        report.exit_code, report.duration_ms
    );

    if let Some(ref err) = report.startup_error {
        let _ = writeln!(md, "> Startup error: {}\n", md_cell(err, sensitive));
    }

    if !report.services.is_empty() {
        md.push_str("### Services\n\n");
        md.push_str("| Service | Status | Port | URL | Duration |\n");
        md.push_str("| --- | --- | --- | --- | --- |\n");
        for svc in &report.services {
            let state = if svc.aborted || svc.action == "aborted" {
                "aborted".to_string()
            } else if svc.ok {
                format!("pass ({})", svc.action)
            } else {
                format!("fail ({})", svc.action)
            };
            let port = svc
                .port
                .map(|p| p.to_string())
                .unwrap_or_else(|| "—".to_string());
            let url = svc
                .url
                .as_deref()
                .map(|u| md_cell(u, sensitive))
                .unwrap_or_else(|| "—".to_string());
            let _ = writeln!(
                md,
                "| {} | {} | {} | {} | {}ms |",
                md_code(&svc.service, sensitive),
                md_cell(&state, sensitive),
                port,
                url,
                svc.duration_ms
            );
        }
        md.push('\n');
    }

    if !report.verify_checks.is_empty() {
        md.push_str("### Verify Checks\n\n");
        md.push_str("| Check | Status | HTTP | Duration | Detail |\n");
        md.push_str("| --- | --- | --- | --- | --- |\n");
        for chk in &report.verify_checks {
            let st = if chk.ok { "pass" } else { "fail" };
            let http = chk
                .http_status
                .map(|c| c.to_string())
                .unwrap_or_else(|| "—".to_string());
            let detail = chk
                .error
                .as_deref()
                .map(|e| md_cell(e, sensitive))
                .unwrap_or_else(|| "—".to_string());
            let _ = writeln!(
                md,
                "| {} | {st} | {http} | {}ms | {detail} |",
                md_code(&chk.id, sensitive),
                chk.duration_ms
            );
        }
        md.push('\n');
    }

    if let Some(ref exec) = report.exec
        && exec.ran
    {
        let cmd_str = md_code(&exec.command.join(" "), sensitive);
        let code_str = exec
            .exit_code
            .map(|c| c.to_string())
            .unwrap_or_else(|| "—".to_string());
        let st = if exec.ok { "pass" } else { "fail" };
        md.push_str("### Command\n\n");
        let _ = writeln!(
            md,
            "- **Command:** {cmd_str}\n- **Result:** {st} (exit `{code_str}`, {}ms)\n",
            exec.duration_ms
        );
    }

    if !report.failing_requests.is_empty() {
        md.push_str("### Failing Proxy Requests\n\n");
        md.push_str("| X-Request-Id | Service | Request | Status | TTFB |\n");
        md.push_str("| --- | --- | --- | --- | --- |\n");
        for req in &report.failing_requests {
            let svc = req.service.as_deref().unwrap_or("—");
            let req_str = format!("{} {}", req.method, req.path);
            let _ = writeln!(
                md,
                "| {} | {} | {} | {} | {}ms |",
                md_code(&req.request_id, sensitive),
                md_code(svc, sensitive),
                md_code(&req_str, sensitive),
                req.status,
                req.ttfb_ms
            );
        }
        md.push('\n');
    }

    md
}

pub(super) fn emit_json_report(report: &CiReport, sensitive: &SensitiveValues, compact: bool) {
    let mut payload = serde_json::to_value(report).unwrap_or_else(|_| json!({}));
    if let Value::Object(ref mut map) = payload
        && compact
    {
        map.insert("compact".to_string(), Value::Bool(true));
    }
    sensitive.redact_json_value(&mut payload);
    print_json_status(report.exit_code == 0, payload, &[]);
}

pub(super) fn emit_text_summary(report: &CiReport, sensitive: &SensitiveValues) {
    let status = if report.exit_code == 0 {
        "PASS"
    } else {
        "FAIL"
    };
    output::err_outln!(
        "runtree ci {status} (exit {}) · {} ({}) · {}ms",
        report.exit_code,
        sensitive.redact(&report.project),
        sensitive.redact(&report.selection),
        report.duration_ms
    );
    if let Some(sig) = report.interrupted_by_signal {
        output::err_outln!("  interrupted by signal {sig}");
    } else if report.timed_out {
        output::err_outln!("  timed out under global CI timeout");
    }
    if let Some(ref err) = report.startup_error {
        output::err_outln!("  startup error: {}", sensitive.redact(err));
    }
    for chk in report.verify_checks.iter().filter(|c| !c.ok) {
        output::err_outln!(
            "  verify failed: {} — {}",
            chk.id,
            sensitive.redact(chk.error.as_deref().unwrap_or("failed"))
        );
    }
    if let Some(ref exec) = report.exec
        && exec.ran
        && !exec.ok
        && let Some(ref err) = exec.error
    {
        output::err_outln!("  command failed: {}", sensitive.redact(err));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ci::{ExecOutcome, FailingRequestSummary, ServiceStartupOutcome};
    use runtree_daemon::probes::VerifyCheckResult;

    fn sample_sensitive() -> SensitiveValues {
        let mut s = SensitiveValues::default();
        s.record_secret("top-secret-token-999");
        s.record_secret("db-pass-xyz");
        s
    }

    fn sample_report() -> CiReport {
        CiReport {
            run_id: "rt-demo-main-abc".into(),
            project: "demo".into(),
            worktree: "main".into(),
            selection: "api=local,db=local".into(),
            preset: Some("ci".into()),
            exit_code: 1,
            duration_ms: 1_520,
            interrupted_by_signal: None,
            timed_out: false,
            startup_ok: true,
            startup_duration_ms: 420,
            startup_error: None,
            services: vec![
                ServiceStartupOutcome {
                    service: "db".into(),
                    ok: true,
                    aborted: false,
                    action: "started".into(),
                    port: Some(5432),
                    url: Some("postgres://u:db-pass-xyz@127.0.0.1:5432/app".into()),
                    pid: Some(1001),
                    duration_ms: 210,
                    error: None,
                },
                ServiceStartupOutcome {
                    service: "api".into(),
                    ok: false,
                    aborted: false,
                    action: "failed".into(),
                    port: Some(4000),
                    url: Some("http://api.demo.localhost:1356".into()),
                    pid: None,
                    duration_ms: 210,
                    error: Some(
                        "bad <xml> & \"quotes\" 'apos' \x00\x07\x1b with top-secret-token-999"
                            .into(),
                    ),
                },
            ],
            verify_ok: false,
            verify_skipped: false,
            verify_duration_ms: 85,
            verify_checks: vec![
                VerifyCheckResult {
                    id: "api.health".into(),
                    description: None,
                    ok: true,
                    duration_ms: 20,
                    http_status: Some(200),
                    request_id: None,
                    timing: None,
                    error: None,
                    failure: None,
                },
                VerifyCheckResult {
                    id: "api.auth".into(),
                    description: None,
                    ok: false,
                    duration_ms: 65,
                    http_status: Some(500),
                    request_id: Some("req-fail-42".into()),
                    timing: None,
                    error: Some("Bearer top-secret-token-999 rejected <500>".into()),
                    failure: None,
                },
            ],
            exec: Some(ExecOutcome {
                ran: true,
                ok: false,
                service: Some("api".into()),
                command: vec!["run-tests".into(), "--token=top-secret-token-999".into()],
                exit_code: Some(1),
                duration_ms: 1_015,
                stdout: Some("test output".into()),
                stderr: Some("failed with db-pass-xyz & <boom>".into()),
                error: Some("command exited with code 1".into()),
                timed_out: false,
                signal: None,
            }),
            failing_requests: vec![FailingRequestSummary {
                request_id: "req-fail-42".into(),
                method: "GET".into(),
                host: "api.demo.localhost".into(),
                path: "/auth?tok=top-secret-token-999".into(),
                status: 500,
                service: Some("api".into()),
                ttfb_ms: 48,
            }],
            junit_path: None,
            summary_markdown_path: None,
            diagnostics_dir: None,
        }
    }

    #[test]
    fn junit_xml_escapes_special_chars_strips_control_chars_and_redacts_secrets() {
        let sensitive = sample_sensitive();
        let report = sample_report();
        let xml = render_junit_xml(&report, &sensitive);

        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"));
        assert!(xml.contains("name=\"runtree.demo\" tests=\"5\" failures=\"3\" errors=\"0\""));
        assert!(xml.contains("classname=\"runtree.startup\" name=\"db\""));
        assert!(xml.contains("classname=\"runtree.startup\" name=\"api\""));
        assert!(xml.contains("classname=\"runtree.verify\" name=\"api.health\""));
        assert!(xml.contains("classname=\"runtree.verify\" name=\"api.auth\""));
        assert!(xml.contains("classname=\"runtree.exec\" name=\"run-tests\""));
        // XML escaping works for all five predefined entities.
        assert!(xml.contains("&lt;xml&gt; &amp; &quot;quotes&quot; &apos;apos&apos;"));
        assert!(xml.contains("&lt;500&gt;"));
        assert!(xml.contains("&lt;boom&gt;"));
        // Invalid XML 1.0 control characters are stripped.
        assert!(!xml.contains('\x00'));
        assert!(!xml.contains('\x07'));
        assert!(!xml.contains('\x1b'));
        // Secrets are completely scrubbed everywhere.
        assert!(!xml.contains("top-secret-token-999"));
        assert!(!xml.contains("db-pass-xyz"));
        assert!(xml.contains(runtree_protocol::REDACTED));
    }

    #[test]
    fn summary_markdown_renders_tables_failing_request_ids_and_redacts_secrets() {
        let sensitive = sample_sensitive();
        let report = sample_report();
        let md = render_summary_markdown(&report, &sensitive);

        assert!(md.contains("## runtree CI Summary — demo (main)"));
        assert!(md.contains("**Status:** FAIL (exit `1`)"));
        assert!(md.contains("### Services"));
        assert!(md.contains("| `db` | pass (started) | 5432 |"));
        assert!(md.contains("### Verify Checks"));
        assert!(md.contains("| `api.auth` | fail | 500 |"));
        assert!(md.contains("### Command"));
        assert!(md.contains("### Failing Proxy Requests"));
        assert!(md.contains("`req-fail-42`"));
        assert!(!md.contains("top-secret-token-999"));
        assert!(!md.contains("db-pass-xyz"));
        assert!(md.contains(runtree_protocol::REDACTED));
    }

    #[test]
    fn junit_and_markdown_handle_aborted_services_synthetic_failures_multiline_and_backticks() {
        let sensitive = sample_sensitive();
        let report = CiReport {
            run_id: "rt-demo-main-1".into(),
            project: "demo`proj".into(),
            worktree: "main".into(),
            selection: "api=local,db=local".into(),
            preset: None,
            exit_code: 6,
            duration_ms: 500,
            interrupted_by_signal: None,
            timed_out: true,
            startup_ok: true,
            startup_duration_ms: 100,
            startup_error: None,
            services: vec![
                ServiceStartupOutcome {
                    service: "db".into(),
                    ok: true,
                    aborted: false,
                    action: "started".into(),
                    port: Some(5432),
                    url: None,
                    pid: Some(10),
                    duration_ms: 50,
                    error: None,
                },
                ServiceStartupOutcome {
                    service: "api".into(),
                    ok: false,
                    aborted: true,
                    action: "aborted".into(),
                    port: None,
                    url: None,
                    pid: None,
                    duration_ms: 0,
                    error: None,
                },
            ],
            verify_ok: false,
            verify_skipped: false,
            verify_duration_ms: 400,
            verify_checks: vec![],
            exec: None,
            failing_requests: vec![],
            junit_path: None,
            summary_markdown_path: None,
            diagnostics_dir: None,
        };

        // Non-zero exit with zero explicit failures must emit a synthetic failing testcase.
        let xml = render_junit_xml(&report, &sensitive);
        assert!(
            xml.contains("tests=\"3\" failures=\"1\" errors=\"0\""),
            "{xml}"
        );
        assert!(
            xml.contains("<skipped message=\"Aborted after earlier startup failure\"/>"),
            "{xml}"
        );
        assert!(
            xml.contains("classname=\"runtree.lifecycle\" name=\"run\""),
            "{xml}"
        );

        let md = render_summary_markdown(&report, &sensitive);
        assert!(md.contains("| `api` | aborted |"), "{md}");
        assert!(!md.contains("pass (aborted)"), "{md}");
        assert!(md.contains("demo\\`proj"), "{md}");

        // Multiline error messages must flatten newlines in XML message="..." attribute.
        let mut multi = sample_report();
        multi.services[1].error = Some("line one\nline two\r\nline three".into());
        let xml_multi = render_junit_xml(&multi, &sensitive);
        assert!(
            xml_multi.contains("message=\"line one line two line three\""),
            "{xml_multi}"
        );
        assert!(
            xml_multi.contains(">line one\nline two\r\nline three</failure>"),
            "{xml_multi}"
        );

        // Backticks inside Markdown code spans use multi-backtick fencing.
        let fenced = md_code("run `cmd` --flag", &sensitive);
        assert_eq!(fenced, "`` run `cmd` --flag ``");
    }
}
