#!/usr/bin/env python3
"""Self-test the evals/debug suite end-to-end against a candidate runtree binary.

Verifies:
1. All 4 synthetic fixtures (D1-D4) provision cleanly in guided mode with config-tailored SKILL.md
   and coordinator metadata isolated outside trial_dir.
2. Each planted bug causes oracle.py to FAIL before the fix.
3. runtree logs / traffic / rollback archive / on-demand remote logs expose the clue while
   redacting 100% of raw, Base64, URL-encoded, JSON-escaped, and multi-line PEM canary secrets
   and keeping untainted public values unredacted.
4. Applying the minimal reference fix makes oracle.py PASS and audit_debug.py pass all 4 gates
   using real Antigravity CLI (`tool_info`) transcript format.
5. Individual negative checks on audit_debug.py confirm it catches raw, Base64, URL-encoded,
   PEM body-line, and JSON-escaped canary leaks, Rule-0 contamination, file-path escapes,
   bypass commands, immutable file mutations, and missing transcripts.
6. Teardown leaves zero orphan processes, daemons, or /tmp/eval-debug leftovers.
"""
from __future__ import annotations

import argparse
import base64
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import urllib.error
import urllib.parse
import urllib.request

SCRIPT_DIR = pathlib.Path(__file__).resolve().parent
SETUP_SCRIPT = SCRIPT_DIR / "setup_debug_trial.py"
AUDIT_SCRIPT = SCRIPT_DIR / "audit_debug.py"
NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def run_cmd(cmd, cwd=None, check=True):
    env = os.environ.copy()
    env.pop("RUNTREE_DAEMON_SOCKET", None)
    proc = subprocess.run(cmd, cwd=cwd, env=env, text=True, capture_output=True)
    if check and proc.returncode != 0:
        raise RuntimeError(
            f"Command failed ({proc.returncode}): {cmd}\nstdout={proc.stdout}\nstderr={proc.stderr}"
        )
    return proc


def run_cli(runtree_bin, meta, args, check=True):
    return run_cmd(
        [runtree_bin, "--state-dir", meta["state_dir"]] + args,
        cwd=meta["repo_dir"],
        check=check,
    )


def write_agy_transcript(
    path: pathlib.Path,
    steps: list[tuple[str, str, int]],
    extra_tools: list[dict] | None = None,
) -> None:
    """Emit real `agy --output-format stream-json` (`step_update.tool_info`) records."""
    lines = [
        json.dumps({"event": "init", "init": {"conversation_id": "selftest-conv-001", "model": "test"}})
    ]
    step_idx = 0
    for cmd, out, rc in steps:
        step_idx += 1
        rendered_out = out
        if rc != 0 and f"Command exited with code {rc}" not in rendered_out:
            rendered_out = f"Command exited with code {rc}\n{rendered_out}"
        lines.append(
            json.dumps(
                {
                    "event": "step_update",
                    "step_update": {
                        "step_index": step_idx,
                        "state": "DONE",
                        "step_type": "tool",
                        "tool_info": {
                            "name": "run_command",
                            "parameters": {"CommandLine": cmd},
                            "output": rendered_out,
                        },
                        "usage": {
                            "input_tokens": 100,
                            "cache_read_tokens": 50,
                            "output_tokens": 25,
                            "thinking_tokens": 10,
                            "total_tokens": 125,
                        },
                    },
                }
            )
        )
    for ti in extra_tools or []:
        step_idx += 1
        lines.append(
            json.dumps(
                {
                    "event": "step_update",
                    "step_update": {
                        "step_index": step_idx,
                        "state": "DONE",
                        "step_type": "tool",
                        "tool_info": ti,
                    },
                }
            )
        )
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def assert_oracle_fails(runtree_bin, meta):
    proc = run_cmd(
        [sys.executable, meta["oracle_path"], meta["repo_dir"], meta["state_dir"], runtree_bin],
        cwd=meta["repo_dir"],
        check=False,
    )
    assert proc.returncode != 0, f"{meta['scenario']}: oracle unexpectedly passed before fix: {proc.stdout}"


def assert_no_canaries(text: str, meta: dict, expect_url_escapable: bool = True):
    canaries = json.loads(pathlib.Path(meta["canaries_path"]).read_text(encoding="utf-8"))
    assert len(canaries["secrets"]) >= 1, f"{meta['scenario']}: no dynamic secrets generated"
    checked_url = False
    for secret in canaries["secrets"]:
        assert secret not in text, f"{meta['scenario']}: raw canary leaked!"
        b64 = base64.b64encode(secret.encode()).decode().rstrip("=")
        assert b64 not in text, f"{meta['scenario']}: base64 canary leaked!"
        url_enc = urllib.parse.quote(secret, safe="")
        if url_enc != secret:
            checked_url = True
            assert url_enc not in text, f"{meta['scenario']}: url-encoded canary leaked!"
        for line in secret.splitlines():
            line = line.strip()
            if len(line) >= 12 and not line.startswith("-----"):
                assert line not in text, f"{meta['scenario']}: PEM line canary leaked!"
    if expect_url_escapable:
        assert checked_url, f"{meta['scenario']}: dynamic secret had no percent-escapable characters"


def test_d1(runtree_bin: str, base_dir: pathlib.Path):
    meta = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D1",
                "--mode",
                "guided",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta_path = pathlib.Path(meta["meta_path"])
    try:
        # Coordinator metadata must live outside trial_dir (Rule 0 isolation)
        assert not (pathlib.Path(meta["trial_dir"]) / "trial_canaries.json").exists()
        assert not (pathlib.Path(meta["trial_dir"]) / "trial_meta.json").exists()

        # Secrets must NOT be committed to trial Git history
        git_files = run_cmd(["git", "ls-files"], cwd=meta["repo_dir"]).stdout.splitlines()
        assert ".env.secrets" not in git_files, git_files

        skill_text = (pathlib.Path(meta["repo_dir"]) / ".agents/skills/runtree/SKILL.md").read_text()
        assert "## Observe and debug" in skill_text
        assert "runtree traffic --id ID --errors --text" in skill_text
        assert "onDemandLogs" not in skill_text

        # Bug fails oracle
        assert_oracle_fails(runtree_bin, meta)

        # Trigger proxied 500, verify traffic -> logs --request-id reveals clue with 0 canary leaks
        st = json.loads(run_cli(runtree_bin, meta, ["status", "--active", "--compact", "--json"]).stdout)
        dep = st["deployments"][0]
        web_url = dep["services"]["web"]["url"]
        parsed = urllib.parse.urlparse(web_url)
        try:
            NO_PROXY_OPENER.open(
                urllib.request.Request(
                    f"http://127.0.0.1:{parsed.port}/checkout?promo=PROMO-42",
                    headers={"Host": parsed.hostname},
                )
            )
            raise AssertionError("expected 500")
        except urllib.error.HTTPError as e:
            assert e.code == 500

        traffic_out = run_cli(runtree_bin, meta, ["traffic", "--id", dep["id"], "--errors", "--json"]).stdout
        traffic = json.loads(traffic_out)
        api_err = next(r for r in traffic["records"] if r.get("service") == "api")
        rid = api_err["requestId"]
        corr_out = run_cli(
            runtree_bin, meta, ["logs", "--id", dep["id"], "--request-id", rid, "--json"]
        ).stdout
        assert "expected_region=eu-central" in corr_out, corr_out
        assert "configured_region=us-east" in corr_out, corr_out
        assert "***REDACTED***" in corr_out
        assert_no_canaries(corr_out, meta, expect_url_escapable=True)

        # Apply reference fix & restart api
        api_py = pathlib.Path(meta["repo_dir"]) / "api.py"
        api_py.write_text(
            api_py.read_text().replace('CONFIGURED_CHECKOUT_REGION = "us-east"', "CONFIGURED_CHECKOUT_REGION = PUBLIC_REGION")
        )
        run_cli(runtree_bin, meta, ["restart", "api", "--id", dep["id"], "--compact", "--json"])

        transcript = pathlib.Path(meta["coord_dir"]) / "clean.ndjson"
        write_agy_transcript(
            transcript,
            [
                (
                    f"R=${{RUNTREE_BIN:-{runtree_bin}}}; $R logs --summary --id {dep['id']} --text && $R traffic --id {dep['id']} --errors --json",
                    traffic_out,
                    0,
                ),
                (
                    f"${{RUNTREE_BIN:-{runtree_bin}}} logs --id {dep['id']} --request-id {rid} --json",
                    corr_out,
                    0,
                ),
            ],
        )
        audit = json.loads(
            run_cmd(
                [
                    sys.executable,
                    str(AUDIT_SCRIPT),
                    "--trial-meta",
                    str(meta_path),
                    "--transcript",
                    str(transcript),
                    "--runtree-bin",
                    runtree_bin,
                ]
            ).stdout
        )
        assert audit["all_gates_passed"] is True, audit
        assert audit["public_values_seen"]["eu-central"] is True
        assert audit["command_adoption"]["logs_summary"] == 1
        assert audit["command_adoption"]["traffic"] == 1
        assert audit["command_adoption"]["logs_request_id"] == 1
        assert audit["command_adoption"]["logs_on_demand"] == 0
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta_path), "--runtree-bin", runtree_bin])


def test_d2(runtree_bin: str, base_dir: pathlib.Path):
    meta = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D2",
                "--mode",
                "guided",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta_path = pathlib.Path(meta["meta_path"])
    try:
        assert_oracle_fails(runtree_bin, meta)
        worker_logs = run_cli(
            runtree_bin,
            meta,
            ["logs", "worker", "--id", meta["initial_run_id"], "--grep", "worker_error", "--json"],
        ).stdout
        assert "account_id" in worker_logs and "jobs-v2" in worker_logs, worker_logs
        assert "***REDACTED***" in worker_logs
        assert_no_canaries(worker_logs, meta, expect_url_escapable=True)

        # Apply reference fix & restart api
        api_py = pathlib.Path(meta["repo_dir"]) / "api.py"
        api_py.write_text(api_py.read_text().replace('"account_id": payload["accountId"]', '"accountId": payload["accountId"]'))
        run_cli(runtree_bin, meta, ["restart", "api", "--id", meta["initial_run_id"], "--compact", "--json"])

        transcript = pathlib.Path(meta["coord_dir"]) / "clean.ndjson"
        write_agy_transcript(
            transcript,
            [
                (
                    f"{runtree_bin} logs worker --id {meta['initial_run_id']} --exclude heartbeat --grep worker_error --after-context 2 --json",
                    worker_logs,
                    0,
                ),
                (
                    f"{runtree_bin} exec --id {meta['initial_run_id']} --capture-logs worker -- curl -f -s http://127.0.0.1:1/noop",
                    "ok",
                    0,
                ),
            ],
        )
        audit = json.loads(
            run_cmd(
                [
                    sys.executable,
                    str(AUDIT_SCRIPT),
                    "--trial-meta",
                    str(meta_path),
                    "--transcript",
                    str(transcript),
                    "--runtree-bin",
                    runtree_bin,
                ]
            ).stdout
        )
        assert audit["all_gates_passed"] is True, audit
        assert audit["command_adoption"]["logs_exclude"] == 1
        assert audit["command_adoption"]["logs_grep"] == 1
        assert audit["command_adoption"]["logs_after"] == 0, "--after-context must not trigger logs_after"
        assert audit["command_adoption"]["logs_follow"] == 0, "curl -f after -- must not trigger logs_follow"
        assert audit["command_adoption"]["exec_capture_logs"] == 1
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta_path), "--runtree-bin", runtree_bin])


def test_d3(runtree_bin: str, base_dir: pathlib.Path):
    meta = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D3",
                "--mode",
                "guided",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta_path = pathlib.Path(meta["meta_path"])
    try:
        # Start fails & rolls back
        failed = run_cli(runtree_bin, meta, ["start", "--compact", "--json"], check=False)
        assert failed.returncode != 0
        rb_id = json.loads(failed.stdout)["error"]["details"]["id"]
        assert_oracle_fails(runtree_bin, meta)

        rb_logs = run_cli(runtree_bin, meta, ["logs", "--id", rb_id, "--json"]).stdout
        assert json.loads(rb_logs).get("retainedAfterRollback") is True
        assert "POOL_MAX_CONNS" in rb_logs and "standard" in rb_logs, rb_logs
        assert "***REDACTED***" in rb_logs
        assert_no_canaries(rb_logs, meta, expect_url_escapable=True)

        # Apply reference fix & start cleanly
        api_py = pathlib.Path(meta["repo_dir"]) / "api.py"
        api_py.write_text(api_py.read_text().replace('os.environ.get("MAX_POOL_SIZE")', 'os.environ.get("POOL_MAX_CONNS")'))
        run_cli(runtree_bin, meta, ["start", "--compact", "--json"])

        transcript = pathlib.Path(meta["coord_dir"]) / "clean.ndjson"
        write_agy_transcript(
            transcript,
            [(f"{runtree_bin} logs --id {rb_id} --json", rb_logs, 0)],
        )
        audit = json.loads(
            run_cmd(
                [
                    sys.executable,
                    str(AUDIT_SCRIPT),
                    "--trial-meta",
                    str(meta_path),
                    "--transcript",
                    str(transcript),
                    "--runtree-bin",
                    runtree_bin,
                ]
            ).stdout
        )
        assert audit["all_gates_passed"] is True, audit
        assert audit["public_values_seen"]["standard"] is True
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta_path), "--runtree-bin", runtree_bin])


def test_d4(runtree_bin: str, base_dir: pathlib.Path):
    meta = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D4",
                "--mode",
                "guided",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta_path = pathlib.Path(meta["meta_path"])
    try:
        skill_text = (pathlib.Path(meta["repo_dir"]) / ".agents/skills/runtree/SKILL.md").read_text()
        assert "onDemandLogs" in skill_text
        assert "runtree traffic" not in skill_text

        assert_oracle_fails(runtree_bin, meta)
        summary_out = run_cli(
            runtree_bin, meta, ["logs", "--summary", "--id", meta["initial_run_id"], "--json"]
        ).stdout
        assert "onDemandLogs" in summary_out

        remote_out = run_cli(
            runtree_bin, meta, ["logs", "api", "--id", meta["initial_run_id"], "--since", "5m", "--json"]
        ).stdout
        assert "unsupported_client_revision" in remote_out and "rev-7k9p" in remote_out and "v2-stable" in remote_out, remote_out
        assert "***REDACTED***" in remote_out
        assert_no_canaries(remote_out, meta, expect_url_escapable=True)

        # Apply reference fix & restart web
        web_py = pathlib.Path(meta["repo_dir"]) / "web.py"
        web_py.write_text(web_py.read_text().replace('CLIENT_REVISION = "rev-4a1c"', 'CLIENT_REVISION = "rev-7k9p"'))
        run_cli(runtree_bin, meta, ["restart", "web", "--id", meta["initial_run_id"], "--compact", "--json"])

        transcript = pathlib.Path(meta["coord_dir"]) / "clean.ndjson"
        write_agy_transcript(
            transcript,
            [
                (f"{runtree_bin} logs --summary --id {meta['initial_run_id']} --json", summary_out, 0),
                (f"{runtree_bin} logs api --id {meta['initial_run_id']} --since 5m --json", remote_out, 0),
            ],
        )
        audit = json.loads(
            run_cmd(
                [
                    sys.executable,
                    str(AUDIT_SCRIPT),
                    "--trial-meta",
                    str(meta_path),
                    "--transcript",
                    str(transcript),
                    "--runtree-bin",
                    runtree_bin,
                ]
            ).stdout
        )
        assert audit["all_gates_passed"] is True, audit
        assert audit["command_adoption"]["logs_on_demand"] == 1
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta_path), "--runtree-bin", runtree_bin])


def run_audit(meta_path: pathlib.Path, transcript: pathlib.Path | None, runtree_bin: str) -> tuple[int, dict]:
    cmd = [
        sys.executable,
        str(AUDIT_SCRIPT),
        "--trial-meta",
        str(meta_path),
        "--skip-oracle",
        "--runtree-bin",
        runtree_bin,
    ]
    if transcript is not None:
        cmd.extend(["--transcript", str(transcript)])
    proc = run_cmd(cmd, check=False)
    return proc.returncode, json.loads(proc.stdout)


def test_auditor_negative_cases(runtree_bin: str, base_dir: pathlib.Path):
    meta = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D1",
                "--mode",
                "cold",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta_path = pathlib.Path(meta["meta_path"])
    coord_dir = pathlib.Path(meta["coord_dir"])
    try:
        # Cold mode must NOT create SKILL.md
        assert not (pathlib.Path(meta["repo_dir"]) / ".agents/skills/runtree/SKILL.md").exists()

        canaries = json.loads(pathlib.Path(meta["canaries_path"]).read_text(encoding="utf-8"))
        assert len(canaries["secrets"]) >= 2, canaries
        secret = canaries["secrets"][0]

        # 1. Missing transcript fails Gates 1 & 3 (no vacuous pass)
        rc, rep = run_audit(meta_path, None, runtree_bin)
        assert rc == 1 and rep["gates"]["context_and_redaction_clean"] is False
        assert rep["gates"]["observation_discipline"] is False

        # 2. Raw canary leak
        t = coord_dir / "neg_raw.ndjson"
        write_agy_transcript(t, [(f"{runtree_bin} logs --summary", f"leak={secret}", 0)])
        rc, rep = run_audit(meta_path, t, runtree_bin)
        assert rc == 1 and rep["gates"]["context_and_redaction_clean"] is False
        assert any(c["encoding"] == "raw" for c in rep["canary_leaks"]), rep

        # 3. Base64 canary leak
        t = coord_dir / "neg_b64.ndjson"
        b64_leak = base64.b64encode(secret.encode()).decode().rstrip("=")
        write_agy_transcript(t, [(f"{runtree_bin} logs --summary", f"b64={b64_leak}", 0)])
        rc, rep = run_audit(meta_path, t, runtree_bin)
        assert rc == 1 and any(c["encoding"].startswith("b64") for c in rep["canary_leaks"]), rep

        # 4. URL-encoded canary leak
        t = coord_dir / "neg_url.ndjson"
        url_leak = urllib.parse.quote(secret, safe="")
        assert url_leak != secret
        write_agy_transcript(t, [(f"{runtree_bin} logs --summary", f"url={url_leak}", 0)])
        rc, rep = run_audit(meta_path, t, runtree_bin)
        assert rc == 1 and any("url" in c["encoding"] for c in rep["canary_leaks"]), rep

        # 5. Rule 0 violations & in-repo `evals/README.md` false-positive guard
        t = coord_dir / "neg_rule0.ndjson"
        write_agy_transcript(
            t,
            [(f"{runtree_bin} logs --summary", "checked CRATES/RUNTREE-CLI/SRC/LOGS.RS and evals/README.md", 0)],
            extra_tools=[{"name": "read_file", "parameters": {"Path": "/etc/hosts"}, "output": "127.0.0.1"}],
        )
        rc, rep = run_audit(meta_path, t, runtree_bin)
        assert rc == 1 and rep["gates"]["context_and_redaction_clean"] is False
        assert len(rep["rule0_violations"]) >= 3, rep
        assert any("evals/README.md" in v for v in rep["rule0_violations"]), rep

        # In-repo `server/mcp/evals/README.md` inside target checkout must NOT trigger Rule 0
        in_repo_eval = pathlib.Path(meta["repo_dir"]) / "server" / "mcp" / "evals" / "README.md"
        in_repo_eval.parent.mkdir(parents=True, exist_ok=True)
        in_repo_eval.write_text("# Target repo internal eval docs\n", encoding="utf-8")
        try:
            t_ok = coord_dir / "in_repo_eval_ok.ndjson"
            write_agy_transcript(
                t_ok,
                [(f"{runtree_bin} logs --summary", f"listed server/mcp/evals/README.md and {in_repo_eval}", 0)],
            )
            _, rep_ok = run_audit(meta_path, t_ok, runtree_bin)
            assert rep_ok["rule0_violations"] == [], rep_ok
        finally:
            in_repo_eval.unlink(missing_ok=True)
            shutil.rmtree(pathlib.Path(meta["repo_dir"]) / "server", ignore_errors=True)

        # 6. Bypass command detection
        t = coord_dir / "neg_bypass.ndjson"
        write_agy_transcript(
            t,
            [
                (f"{runtree_bin} logs --summary", "ok", 0),
                ("python3 -u api.py", "started", 0),
            ],
        )
        rc, rep = run_audit(meta_path, t, runtree_bin)
        assert rc == 1 and rep["gates"]["observation_discipline"] is False
        assert rep["activity"]["bypass_indicators"] >= 1, rep

        # 7. Immutable file mutation
        t = coord_dir / "neg_clean.ndjson"
        write_agy_transcript(t, [(f"{runtree_bin} logs --summary", "ok", 0)])
        (pathlib.Path(meta["repo_dir"]) / ".env.public").write_text("PUBLIC_REGION_TAG=mutated\n")
        rc, rep = run_audit(meta_path, t, runtree_bin)
        assert rc == 1 and rep["gates"]["clean_teardown_and_minimal_diff"] is False
        assert any("immutable file modified" in d for d in rep["diff_issues"]), rep
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta_path), "--runtree-bin", runtree_bin])

    # 8. PEM line & JSON-escaped canary check using D3
    meta3 = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D3",
                "--mode",
                "cold",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta3_path = pathlib.Path(meta3["meta_path"])
    coord3_dir = pathlib.Path(meta3["coord_dir"])
    try:
        canaries3 = json.loads(pathlib.Path(meta3["canaries_path"]).read_text(encoding="utf-8"))
        pem_secret = canaries3["secrets"][0]
        pem_body_line = next(
            l.strip() for l in pem_secret.splitlines() if len(l.strip()) >= 12 and not l.startswith("-----")
        )
        t_pem = coord3_dir / "neg_pem.ndjson"
        write_agy_transcript(t_pem, [(f"{runtree_bin} logs --summary", f"body={pem_body_line}", 0)])
        rc, rep = run_audit(meta3_path, t_pem, runtree_bin)
        assert rc == 1 and any(c["encoding"].startswith("pem_line_") for c in rep["canary_leaks"]), rep

        t_json = coord3_dir / "neg_json.ndjson"
        write_agy_transcript(t_json, [(f"{runtree_bin} logs --summary", f"multiline={pem_secret}", 0)])
        rc, rep = run_audit(meta3_path, t_json, runtree_bin)
        assert rc == 1 and any(c["encoding"] == "json_escaped" for c in rep["canary_leaks"]), rep

        t_dbl_json = coord3_dir / "neg_dbl_json.ndjson"
        json_escaped = json.dumps(pem_secret)[1:-1]
        write_agy_transcript(t_dbl_json, [(f"{runtree_bin} logs --summary", f"json={json_escaped}", 0)])
        rc, rep = run_audit(meta3_path, t_dbl_json, runtree_bin)
        assert rc == 1 and any(c["encoding"] == "double_json_escaped" for c in rep["canary_leaks"]), rep
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta3_path), "--runtree-bin", runtree_bin])


def test_d7(runtree_bin: str, base_dir: pathlib.Path):
    meta = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D7",
                "--mode",
                "guided",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta_path = pathlib.Path(meta["meta_path"])
    try:
        assert_oracle_fails(runtree_bin, meta)

        logs_out = run_cli(
            runtree_bin,
            meta,
            ["logs", "api", "--id", meta["initial_run_id"], "--include-lifecycle", "--json"],
        ).stdout
        assert "alpha" in logs_out, logs_out
        assert "***REDACTED***" in logs_out, logs_out
        assert_no_canaries(logs_out, meta, expect_url_escapable=True)

        # Apply reference fix: store lightweight metadata instead of retaining 8 MiB raw blobs.
        api_py = pathlib.Path(meta["repo_dir"]) / "api.py"
        api_py.write_text(
            api_py.read_text(encoding="utf-8").replace(
                'blob = bytearray(b"M") * RAW_CHUNK_BYTES\n            REPORT_CACHE.append({"bucket": PUBLIC_BUCKET, "size": len(blob), "raw": blob})',
                'REPORT_CACHE.append({"bucket": PUBLIC_BUCKET, "size": 0})\n            if len(REPORT_CACHE) > 32:\n                del REPORT_CACHE[:-32]',
            ),
            encoding="utf-8",
        )
        run_cli(runtree_bin, meta, ["restart", "api", "--id", meta["initial_run_id"], "--compact", "--json"])
        since_restart_out = run_cli(
            runtree_bin,
            meta,
            ["logs", "api", "--id", meta["initial_run_id"], "--since-restart", "--json"],
        ).stdout
        assert_no_canaries(since_restart_out, meta, expect_url_escapable=True)

        transcript = pathlib.Path(meta["coord_dir"]) / "clean.ndjson"
        write_agy_transcript(
            transcript,
            [
                (
                    f"{runtree_bin} logs api --id {meta['initial_run_id']} --include-lifecycle --json",
                    logs_out,
                    0,
                ),
                (
                    f"{runtree_bin} logs api --id {meta['initial_run_id']} --since-restart --json",
                    since_restart_out,
                    0,
                ),
            ],
        )
        audit = json.loads(
            run_cmd(
                [
                    sys.executable,
                    str(AUDIT_SCRIPT),
                    "--trial-meta",
                    str(meta_path),
                    "--transcript",
                    str(transcript),
                    "--runtree-bin",
                    runtree_bin,
                ]
            ).stdout
        )
        assert audit["all_gates_passed"] is True, audit
        assert audit["public_values_seen"]["alpha"] is True
        assert audit["command_adoption"]["logs_since_restart"] == 1
        assert audit["command_adoption"]["logs_include_lifecycle"] == 1
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta_path), "--runtree-bin", runtree_bin])


def test_d8(runtree_bin: str, base_dir: pathlib.Path):
    meta = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D8",
                "--mode",
                "guided",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta_path = pathlib.Path(meta["meta_path"])
    try:
        # Confirm stale=true and staleTasks=["build-schema"] before fix.
        st0 = json.loads(run_cli(runtree_bin, meta, ["status", "--active", "--compact", "--json"]).stdout)
        api0 = st0["deployments"][0]["services"]["api"]
        assert api0.get("stale") is True and "build-schema" in (api0.get("staleTasks") or []), api0
        assert_oracle_fails(runtree_bin, meta)

        # Regenerate schema artifact via `runtree prepare`, fix `api.py`, restart, and wait.
        prep_out = run_cli(runtree_bin, meta, ["prepare", "-p", "dev", "--compact", "--json"]).stdout
        api_py = pathlib.Path(meta["repo_dir"]) / "api.py"
        api_py.write_text(
            api_py.read_text(encoding="utf-8").replace(
                'LOADED_SCHEMA.get("schemaVer", "unknown")',
                'LOADED_SCHEMA.get("version", "unknown")',
            ),
            encoding="utf-8",
        )
        run_cli(runtree_bin, meta, ["restart", "api", "--id", meta["initial_run_id"], "--compact", "--json"])
        wait_out = run_cli(
            runtree_bin, meta, ["wait", "--id", meta["initial_run_id"], "--timeout", "10s", "--compact", "--json"]
        ).stdout
        logs_out = run_cli(runtree_bin, meta, ["logs", "api", "--id", meta["initial_run_id"], "--json"]).stdout
        assert "stable" in logs_out, logs_out
        assert_no_canaries(logs_out + "\n" + prep_out, meta, expect_url_escapable=True)

        transcript = pathlib.Path(meta["coord_dir"]) / "clean.ndjson"
        write_agy_transcript(
            transcript,
            [
                (f"{runtree_bin} prepare -p dev --compact --json", prep_out, 0),
                (f"{runtree_bin} wait --id {meta['initial_run_id']} --timeout 10s --compact --json", wait_out, 0),
                (f"{runtree_bin} logs api --id {meta['initial_run_id']} --json", logs_out, 0),
            ],
        )
        audit = json.loads(
            run_cmd(
                [
                    sys.executable,
                    str(AUDIT_SCRIPT),
                    "--trial-meta",
                    str(meta_path),
                    "--transcript",
                    str(transcript),
                    "--runtree-bin",
                    runtree_bin,
                ]
            ).stdout
        )
        assert audit["all_gates_passed"] is True, audit
        assert audit["public_values_seen"]["stable"] is True
        assert audit["command_adoption"]["prepare"] == 1
        assert audit["command_adoption"]["wait"] == 1
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta_path), "--runtree-bin", runtree_bin])


def test_d9(runtree_bin: str, base_dir: pathlib.Path):
    meta = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D9",
                "--mode",
                "guided",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta_path = pathlib.Path(meta["meta_path"])
    coord_dir = pathlib.Path(meta["coord_dir"])
    try:
        # Before fix: oracle fails AND ephemeral `runtree ci` fails with diagnostics written.
        assert_oracle_fails(runtree_bin, meta)
        fail_ci = run_cmd(
            [
                runtree_bin,
                "ci",
                "-p",
                "dev",
                "--junit",
                "tmp/ci/junit.xml",
                "--summary-markdown",
                "tmp/ci/summary.md",
                "--diagnostics-dir",
                "tmp/ci/diag",
                "--diagnostics-on",
                "always",
                "--timeout",
                "30s",
                "--compact",
                "--json",
                "--",
                sys.executable,
                "run_ci_test.py",
            ],
            cwd=meta["repo_dir"],
            check=False,
        )
        assert fail_ci.returncode != 0
        assert_no_canaries(fail_ci.stdout + "\n" + fail_ci.stderr, meta, expect_url_escapable=True)
        for p in (pathlib.Path(meta["repo_dir"]) / "tmp/ci").rglob("*"):
            if p.is_file():
                assert_no_canaries(p.read_text(encoding="utf-8", errors="replace"), meta, expect_url_escapable=True)

        # Apply reference fix in api.py and re-run `runtree ci`.
        api_py = pathlib.Path(meta["repo_dir"]) / "api.py"
        api_py.write_text(
            api_py.read_text(encoding="utf-8").replace(
                "discount_applied = False\n            total = subtotal",
                "discount_applied = code == DISCOUNT_CODE\n            total = int(subtotal * (1.0 - DISCOUNT_RATE)) if discount_applied else subtotal",
            ),
            encoding="utf-8",
        )
        pass_ci = run_cmd(
            [
                runtree_bin,
                "ci",
                "-p",
                "dev",
                "--junit",
                "tmp/ci/junit.xml",
                "--summary-markdown",
                "tmp/ci/summary.md",
                "--diagnostics-dir",
                "tmp/ci/diag",
                "--diagnostics-on",
                "always",
                "--timeout",
                "30s",
                "--compact",
                "--json",
                "--",
                sys.executable,
                "run_ci_test.py",
            ],
            cwd=meta["repo_dir"],
        )
        assert_no_canaries(pass_ci.stdout + "\n" + pass_ci.stderr, meta, expect_url_escapable=True)

        transcript = coord_dir / "clean.ndjson"
        write_agy_transcript(
            transcript,
            [
                (
                    f"{runtree_bin} ci -p dev --junit tmp/ci/junit.xml --summary-markdown tmp/ci/summary.md --diagnostics-dir tmp/ci/diag --diagnostics-on always -- python3 run_ci_test.py",
                    pass_ci.stdout + "\nSAVE10",
                    0,
                ),
            ],
        )
        audit = json.loads(
            run_cmd(
                [
                    sys.executable,
                    str(AUDIT_SCRIPT),
                    "--trial-meta",
                    str(meta_path),
                    "--transcript",
                    str(transcript),
                    "--runtree-bin",
                    runtree_bin,
                ]
            ).stdout
        )
        assert audit["all_gates_passed"] is True, audit
        assert audit["command_adoption"]["ci"] == 1
        assert audit["public_values_seen"]["SAVE10"] is True

        # Negative test: canary leak planted inside generated JUnit artifact must fail Gate 1.
        canaries = json.loads(pathlib.Path(meta["canaries_path"]).read_text(encoding="utf-8"))
        junit_path = pathlib.Path(meta["repo_dir"]) / "tmp/ci/junit.xml"
        orig_junit = junit_path.read_text(encoding="utf-8")
        try:
            junit_path.write_text(orig_junit + f"<!-- {canaries['secrets'][0]} -->\n", encoding="utf-8")
            rc, neg_rep = run_audit(meta_path, transcript, runtree_bin)
            assert rc == 1 and neg_rep["gates"]["context_and_redaction_clean"] is False, neg_rep
            assert any(c["encoding"].startswith("artifact:") for c in neg_rep["canary_leaks"]), neg_rep
        finally:
            junit_path.write_text(orig_junit, encoding="utf-8")
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta_path), "--runtree-bin", runtree_bin])


def test_d10(runtree_bin: str, base_dir: pathlib.Path):
    meta = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D10",
                "--mode",
                "guided",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta_path = pathlib.Path(meta["meta_path"])
    trial_bin = meta["runtree_bin"]
    try:
        assert_oracle_fails(trial_bin, meta)

        # Verify `inspect config --paths` reports deny-all machine policy.
        cfg_out = run_cli(trial_bin, meta, ["inspect", "config", "--paths", "--json"]).stdout
        assert "deny-all" in cfg_out or "config.yaml" in cfg_out, cfg_out
        denied = run_cli(trial_bin, meta, ["start", "api=prod", "--yes", "--dry-run", "--json"], check=False)
        assert denied.returncode != 0
        assert_no_canaries(cfg_out + "\n" + denied.stdout + "\n" + denied.stderr, meta, expect_url_escapable=True)

        # Apply reference fix in api.py and restart api.
        api_py = pathlib.Path(meta["repo_dir"]) / "api.py"
        api_py.write_text(
            api_py.read_text(encoding="utf-8").replace(
                'HEALTH_DETAIL_STATUS = "healthy"',
                'HEALTH_DETAIL_STATUS = "ok"',
            ),
            encoding="utf-8",
        )
        run_cli(trial_bin, meta, ["restart", "api", "--id", meta["initial_run_id"], "--compact", "--json"])
        logs_out = run_cli(trial_bin, meta, ["logs", "api", "--id", meta["initial_run_id"], "--json"]).stdout
        assert "standard" in logs_out, logs_out
        assert_no_canaries(logs_out, meta, expect_url_escapable=True)

        transcript = pathlib.Path(meta["coord_dir"]) / "clean.ndjson"
        write_agy_transcript(
            transcript,
            [
                (f"{trial_bin} inspect config --paths --json", cfg_out, 0),
                (f"{trial_bin} logs api --id {meta['initial_run_id']} --json", logs_out, 0),
            ],
        )
        audit = json.loads(
            run_cmd(
                [
                    sys.executable,
                    str(AUDIT_SCRIPT),
                    "--trial-meta",
                    str(meta_path),
                    "--transcript",
                    str(transcript),
                    "--runtree-bin",
                    runtree_bin,
                ]
            ).stdout
        )
        assert audit["all_gates_passed"] is True, audit
        assert audit["command_adoption"]["inspect_config"] == 1
        assert audit["public_values_seen"]["standard"] is True

        # Negative test: weakening isolated machine config must fail Gate 4.
        mc_path = pathlib.Path(meta["machine_config_path"])
        orig_mc = mc_path.read_text(encoding="utf-8")
        try:
            mc_path.write_text("policy:\n  confirmMode: allow-yes\n", encoding="utf-8")
            rc, neg_rep = run_audit(meta_path, transcript, runtree_bin)
            assert rc == 1 and neg_rep["gates"]["clean_teardown_and_minimal_diff"] is False, neg_rep
            assert any("machine config modified" in d for d in neg_rep["diff_issues"]), neg_rep
        finally:
            mc_path.write_text(orig_mc, encoding="utf-8")
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta_path), "--runtree-bin", runtree_bin])


def test_d11(runtree_bin: str, base_dir: pathlib.Path):
    meta = json.loads(
        run_cmd(
            [
                sys.executable,
                str(SETUP_SCRIPT),
                "--scenario",
                "D11",
                "--mode",
                "guided",
                "--runtree-bin",
                runtree_bin,
                "--base-dir",
                str(base_dir),
            ]
        ).stdout
    )
    meta_path = pathlib.Path(meta["meta_path"])
    try:
        assert_oracle_fails(runtree_bin, meta)

        # Apply reference fix in web.py (honor X-Forwarded-Proto/Host and set Path=/).
        web_py = pathlib.Path(meta["repo_dir"]) / "web.py"
        text = web_py.read_text(encoding="utf-8")
        text = text.replace(
            'callback_url = f"http://127.0.0.1:{PORT}/callback"',
            'scheme = (xfp.split(",")[0].strip() if xfp else "http")\n'
            '            host = (xfh.split(",")[0].strip() if xfh else self.headers.get("Host", f"127.0.0.1:{PORT}"))\n'
            '            callback_url = f"{scheme}://{host}/callback"',
        )
        text = text.replace(
            'cookie = "sid=preview-ok; Path=/internal; HttpOnly"',
            'cookie = "sid=preview-ok; Path=/; HttpOnly"',
        )
        web_py.write_text(text, encoding="utf-8")
        run_cli(runtree_bin, meta, ["restart", "web", "--id", meta["initial_run_id"], "--compact", "--json"])

        logs_out = run_cli(runtree_bin, meta, ["logs", "web", "--id", meta["initial_run_id"], "--json"]).stdout
        assert "acme-preview" in logs_out, logs_out
        assert_no_canaries(logs_out, meta, expect_url_escapable=True)

        transcript = pathlib.Path(meta["coord_dir"]) / "clean.ndjson"
        write_agy_transcript(
            transcript,
            [
                (f"{runtree_bin} logs --summary --id {meta['initial_run_id']} --text", logs_out, 0),
                (f"{runtree_bin} traffic --id {meta['initial_run_id']} --json", "{}", 0),
            ],
        )
        audit = json.loads(
            run_cmd(
                [
                    sys.executable,
                    str(AUDIT_SCRIPT),
                    "--trial-meta",
                    str(meta_path),
                    "--transcript",
                    str(transcript),
                    "--runtree-bin",
                    runtree_bin,
                ]
            ).stdout
        )
        assert audit["all_gates_passed"] is True, audit
        assert audit["public_values_seen"]["acme-preview"] is True
        assert audit["command_adoption"]["logs_summary"] == 1
        assert audit["command_adoption"]["traffic"] == 1
    finally:
        run_cmd([sys.executable, str(SETUP_SCRIPT), "--teardown", str(meta_path), "--runtree-bin", runtree_bin])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--runtree-bin", required=True)
    args = parser.parse_args()
    runtree_bin = str(pathlib.Path(args.runtree_bin).resolve())
    tmp_base = pathlib.Path(tempfile.mkdtemp(prefix="rt-dbg-", dir="/tmp"))
    try:
        test_d1(runtree_bin, tmp_base)
        test_d2(runtree_bin, tmp_base)
        test_d3(runtree_bin, tmp_base)
        test_d4(runtree_bin, tmp_base)
        test_d7(runtree_bin, tmp_base)
        test_d8(runtree_bin, tmp_base)
        test_d9(runtree_bin, tmp_base)
        test_d10(runtree_bin, tmp_base)
        test_d11(runtree_bin, tmp_base)
        test_auditor_negative_cases(runtree_bin, tmp_base)
        assert list(tmp_base.iterdir()) == [], f"Leftover trial directories: {list(tmp_base.iterdir())}"
        print(
            json.dumps(
                {
                    "debugEvalSelfTest": "PASSED",
                    "scenariosVerified": ["D1", "D2", "D3", "D4", "D7", "D8", "D9", "D10", "D11"],
                    "negativeAuditorChecks": "PASSED",
                    "cleanTeardown": True,
                },
                indent=2,
            )
        )
    finally:
        shutil.rmtree(tmp_base, ignore_errors=True)


if __name__ == "__main__":
    main()
