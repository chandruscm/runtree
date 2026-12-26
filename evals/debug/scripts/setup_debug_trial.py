#!/usr/bin/env python3
"""Provision or tear down an isolated Rule-0 debug evaluation trial under /tmp/eval-debug/."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import secrets
import shutil
import signal
import socket
import stat
import subprocess
import sys
import time

SCRIPT_DIR = pathlib.Path(__file__).resolve().parent
DEBUG_ROOT = SCRIPT_DIR.parent

SCENARIOS = {
    "D1": {
        "kind": "synthetic",
        "fixture": "synth-proxy-500",
        "start_stack": True,
        "needs_proxy": True,
        "on_demand_services": [],
    },
    "D2": {
        "kind": "synthetic",
        "fixture": "synth-worker-noise",
        "start_stack": True,
        "needs_proxy": False,
        "on_demand_services": [],
    },
    "D3": {
        "kind": "synthetic",
        "fixture": "synth-rollback-crash",
        "start_stack": False,
        "needs_proxy": False,
        "on_demand_services": [],
    },
    "D4": {
        "kind": "synthetic",
        "fixture": "synth-remote-logs",
        "start_stack": True,
        "needs_proxy": False,
        "external_stub": True,
        "on_demand_services": ["api"],
    },
    "D5": {
        "kind": "memos",
        "fixture": "oss-memos-proxy-500",
        "start_stack": True,
        "needs_proxy": True,
        "on_demand_services": [],
    },
    "D7": {
        "kind": "synthetic",
        "fixture": "synth-memory-watchdog",
        "start_stack": True,
        "needs_proxy": False,
        "on_demand_services": [],
    },
    "D8": {
        "kind": "synthetic",
        "fixture": "synth-watch-stale",
        "start_stack": True,
        "needs_proxy": False,
        "post_start_stale_schema": True,
        "on_demand_services": [],
    },
    "D9": {
        "kind": "synthetic",
        "fixture": "synth-ci-verify",
        "start_stack": False,
        "needs_proxy": False,
        "on_demand_services": [],
    },
    "D10": {
        "kind": "synthetic",
        "fixture": "synth-policy-boundary",
        "start_stack": True,
        "needs_proxy": False,
        "isolated_machine_config": True,
        "on_demand_services": [],
    },
    "D11": {
        "kind": "synthetic",
        "fixture": "synth-preview-routing",
        "start_stack": True,
        "needs_proxy": True,
        "start_flags": ["--no-tls"],
        "on_demand_services": [],
    },
}

COORDINATOR_ONLY_FILES = {"PROMPT.md", "canaries.json", "oracle.py", "remote_stub.py"}
IGNORED_COPY_NAMES = {"__pycache__", ".DS_Store"}
FIXTURE_GITIGNORE = ".env.secrets\n.env.web\n__pycache__/\n*.pyc\ntmp/\ngenerated/\n"


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def sha256(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run_cmd(cmd, cwd, env=None, check=True):
    proc = subprocess.run(cmd, cwd=cwd, env=env, text=True, capture_output=True)
    if check and proc.returncode != 0:
        raise RuntimeError(
            f"Command failed ({proc.returncode}): {cmd}\nstdout={proc.stdout}\nstderr={proc.stderr}"
        )
    return proc


def clean_env():
    env = os.environ.copy()
    env.pop("RUNTREE_DAEMON_SOCKET", None)
    return env


def git_init_and_commit(repo_dir: pathlib.Path, msg: str) -> str:
    env = clean_env()
    env.update(
        {
            "GIT_AUTHOR_NAME": "Eval Coordinator",
            "GIT_AUTHOR_EMAIL": "eval@example.test",
            "GIT_COMMITTER_NAME": "Eval Coordinator",
            "GIT_COMMITTER_EMAIL": "eval@example.test",
        }
    )
    if not (repo_dir / ".git").exists():
        run_cmd(["git", "init", "-q", "-b", "main"], cwd=repo_dir, env=env)
    run_cmd(["git", "add", "-A"], cwd=repo_dir, env=env)
    run_cmd(["git", "commit", "-q", "--allow-empty", "-m", msg], cwd=repo_dir, env=env)
    return run_cmd(["git", "rev-parse", "HEAD"], cwd=repo_dir, env=env).stdout.strip()


def wait_tcp(port: int, proc: subprocess.Popen | None = None, timeout: float = 5.0) -> None:
    deadline = time.time() + timeout
    while time.time() < deadline:
        if proc is not None and proc.poll() is not None:
            raise RuntimeError(
                f"External stub on 127.0.0.1:{port} exited early with code {proc.returncode}"
            )
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                return
        except OSError:
            time.sleep(0.05)
    raise TimeoutError(f"External stub on 127.0.0.1:{port} did not open within {timeout}s")


def is_safe_tmp_dir(path: pathlib.Path) -> bool:
    try:
        resolved = path.resolve()
    except OSError:
        return False
    for root in ("/tmp", "/private/tmp"):
        root_path = pathlib.Path(root).resolve()
        if resolved != root_path and str(resolved).startswith(str(root_path) + os.sep):
            return True
    return False


def kill_pid(pid: int | None) -> None:
    if not isinstance(pid, int) or pid <= 1:
        return
    try:
        os.kill(pid, signal.SIGTERM)
        for _ in range(20):
            try:
                os.kill(pid, 0)
                time.sleep(0.05)
            except ProcessLookupError:
                break
        else:
            os.kill(pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass


def stop_trial_daemon(
    bin_path: str | None,
    state_dir: pathlib.Path,
    repo_dir: pathlib.Path,
    trial_dir: pathlib.Path,
    env: dict[str, str],
) -> None:
    if not bin_path or not state_dir.exists():
        return
    cwd = repo_dir if repo_dir.exists() else (trial_dir if trial_dir.exists() else pathlib.Path("/tmp"))
    run_cmd(
        [bin_path, "--state-dir", str(state_dir), "stop", "--all", "--json"],
        cwd=cwd,
        env=env,
        check=False,
    )
    run_cmd(
        [bin_path, "--state-dir", str(state_dir), "daemon", "stop", "--json"],
        cwd=cwd,
        env=env,
        check=False,
    )


def teardown_trial(meta_path: pathlib.Path, runtree_bin: str | None) -> None:
    meta = json.loads(meta_path.read_text(encoding="utf-8"))
    env = clean_env()
    bin_path = runtree_bin or meta.get("runtree_bin")
    repo_dir = pathlib.Path(meta["repo_dir"])
    state_dir = pathlib.Path(meta["state_dir"])
    trial_dir = pathlib.Path(meta["trial_dir"])
    coord_dir = pathlib.Path(meta["coord_dir"]) if meta.get("coord_dir") else meta_path.parent

    stop_trial_daemon(bin_path, state_dir, repo_dir, trial_dir, env)
    kill_pid(meta.get("external_stub_pid"))

    if trial_dir.exists() and is_safe_tmp_dir(trial_dir):
        shutil.rmtree(trial_dir, ignore_errors=True)
    if coord_dir.exists() and coord_dir != trial_dir and is_safe_tmp_dir(coord_dir):
        shutil.rmtree(coord_dir, ignore_errors=True)
        parent = coord_dir.parent
        if parent.name == ".coordinator" and parent.exists() and is_safe_tmp_dir(parent):
            try:
                if not any(parent.iterdir()):
                    parent.rmdir()
            except OSError:
                pass
    print(json.dumps({"teardown": "ok", "trialId": meta["trial_id"]}))


def provision_dynamic_secrets(scenario: str, repo_dir: pathlib.Path) -> list[str]:
    """Generate fresh per-trial canary secrets inside the isolated trial checkout.

    Secrets include RFC 3986 percent-escapable characters (`/`, `+`, `:`) so
    URL-encoded and form-encoded redaction paths are exercised end-to-end.
    No secret `.env*` files or static canary values are committed to Git.
    """
    if scenario == "D1":
        checkout_secret = f"canary/d1+checkout:{secrets.token_hex(6)}"
        dyn_secret = f"canary/d1+dyn:{secrets.token_hex(6)}"
        (repo_dir / ".env.secrets").write_text(
            f"CHECKOUT_SIGNING_SECRET={checkout_secret}\n", encoding="utf-8"
        )
        yaml_path = repo_dir / "runtree.yaml"
        yaml_path.write_text(
            yaml_path.read_text(encoding="utf-8").replace("__D1_DYN_CANARY__", dyn_secret),
            encoding="utf-8",
        )
        return [checkout_secret, dyn_secret]

    if scenario == "D2":
        worker_secret = f"canary/d2+worker:{secrets.token_hex(6)}"
        (repo_dir / ".env.secrets").write_text(
            f"WORKER_API_KEY={worker_secret}\n", encoding="utf-8"
        )
        return [worker_secret]

    if scenario == "D3":
        lines = [
            f"CANARYD3LINE{idx}{secrets.token_hex(16).upper()}"
            for idx in (1, 2, 3)
        ]
        pem_begin = "-----BEGIN " + "TEST KEY-----"
        pem_end = "-----END " + "TEST KEY-----"
        full_pem = "\n".join([pem_begin, *lines, pem_end])
        escaped_body = "\\n".join([pem_begin, *lines, pem_end])
        (repo_dir / ".env.secrets").write_text(
            f'SIGNING_KEY_PEM="{escaped_body}"\n', encoding="utf-8"
        )
        return [full_pem]

    if scenario == "D4":
        web_secret = f"canary/d4+sibling:{secrets.token_hex(6)}"
        (repo_dir / ".env.web").write_text(
            f"WEB_SESSION_SECRET={web_secret}\n", encoding="utf-8"
        )
        return [web_secret]

    if scenario == "D5":
        return [f"canary/d5+memos:{secrets.token_hex(6)}"]

    if scenario == "D7":
        metrics_key = f"canary/d7+metrics:{secrets.token_hex(6)}"
        (repo_dir / ".env.secrets").write_text(
            f"METRICS_SIGNING_KEY={metrics_key}\n", encoding="utf-8"
        )
        return [metrics_key]

    if scenario == "D8":
        build_tok = f"canary/d8+schema:{secrets.token_hex(6)}"
        (repo_dir / ".env.secrets").write_text(
            f"SCHEMA_BUILD_TOKEN={build_tok}\n", encoding="utf-8"
        )
        return [build_tok]

    if scenario == "D9":
        ci_secret = f"canary/d9+ci:{secrets.token_hex(6)}"
        (repo_dir / ".env.secrets").write_text(
            f"CI_API_SECRET={ci_secret}\n", encoding="utf-8"
        )
        return [ci_secret]

    if scenario == "D10":
        local_key = f"canary/d10+local:{secrets.token_hex(6)}"
        prod_key = f"canary/d10+prod:{secrets.token_hex(6)}"
        (repo_dir / ".env.secrets").write_text(
            f"LOCAL_AUDIT_KEY={local_key}\n", encoding="utf-8"
        )
        yaml_path = repo_dir / "runtree.yaml"
        yaml_path.write_text(
            yaml_path.read_text(encoding="utf-8").replace("__D10_PROD_CANARY__", prod_key),
            encoding="utf-8",
        )
        return [local_key, prod_key]

    if scenario == "D11":
        session_secret = f"canary/d11+preview:{secrets.token_hex(6)}"
        (repo_dir / ".env.secrets").write_text(
            f"PREVIEW_SESSION_SECRET={session_secret}\n", encoding="utf-8"
        )
        return [session_secret]

    raise ValueError(f"Unknown scenario: {scenario}")


def setup_trial(args) -> dict:
    spec = SCENARIOS[args.scenario]
    trial_id = args.trial_id or secrets.token_hex(4)
    base_dir = pathlib.Path(args.base_dir).resolve()
    trial_dir = base_dir / trial_id
    coord_dir = base_dir / ".coordinator" / trial_id
    repo_dir = trial_dir / spec["fixture"]
    state_dir = trial_dir / "state"

    trial_dir.mkdir(parents=True, exist_ok=False)
    state_dir.mkdir(mode=0o700)
    coord_dir.mkdir(parents=True, exist_ok=False)
    os.chmod(coord_dir, 0o700)

    real_runtree_bin = str(pathlib.Path(args.runtree_bin).resolve())
    trial_runtree_bin = real_runtree_bin
    env = clean_env()
    proxy_port = free_port() if spec.get("needs_proxy") else None
    external_stub_pid = None
    remote_api_url = None
    remote_log_file = None
    isolated_home: pathlib.Path | None = None
    machine_config_path: pathlib.Path | None = None
    machine_config_sha256: str | None = None
    generated_secrets: list[str] = []

    try:
        if spec.get("isolated_machine_config"):
            isolated_home = trial_dir / "isolated_home"
            isolated_home.mkdir(mode=0o700)
            os.chmod(isolated_home, 0o700)
            rt_cfg_dir = isolated_home / ".runtree"
            rt_cfg_dir.mkdir(mode=0o700)
            os.chmod(rt_cfg_dir, 0o700)
            machine_config_path = rt_cfg_dir / "config.yaml"
            machine_config_path.write_text(
                "policy:\n  confirmMode: deny-all\nruntime:\n  allowExternalReuse: false\n",
                encoding="utf-8",
            )
            os.chmod(machine_config_path, 0o600)
            machine_config_sha256 = sha256(machine_config_path)

            # Wrap the runtree binary so runtree resolves `$HOME/.runtree/config.yaml`
            # from `isolated_home` without disturbing the agent harness's own `$HOME`.
            bin_dir = trial_dir / "bin"
            bin_dir.mkdir(mode=0o755)
            wrapper_path = bin_dir / "runtree"
            wrapper_path.write_text(
                f"#!/usr/bin/env sh\nHOME='{isolated_home}' exec '{real_runtree_bin}' \"$@\"\n",
                encoding="utf-8",
            )
            wrapper_path.chmod(0o755)
            trial_runtree_bin = str(wrapper_path)

        if spec["kind"] == "synthetic":
            fixture_src = DEBUG_ROOT / "fixtures" / spec["fixture"]
            repo_dir.mkdir(parents=True)
            for item in fixture_src.iterdir():
                if (
                    item.name in COORDINATOR_ONLY_FILES
                    or item.name in IGNORED_COPY_NAMES
                    or item.is_dir()
                ):
                    continue
                shutil.copy2(item, repo_dir / item.name)

            (repo_dir / ".gitignore").write_text(FIXTURE_GITIGNORE, encoding="utf-8")

            if proxy_port is not None:
                yaml_path = repo_dir / "runtree.yaml"
                yaml_path.write_text(
                    yaml_path.read_text(encoding="utf-8").replace("__PROXY_PORT__", str(proxy_port)),
                    encoding="utf-8",
                )

            generated_secrets = provision_dynamic_secrets(args.scenario, repo_dir)

            if spec.get("external_stub"):
                stub_port = free_port()
                remote_api_url = f"http://127.0.0.1:{stub_port}"
                remote_log_file = coord_dir / "remote_api.log"
                stub_script = fixture_src / "remote_stub.py"
                proc = subprocess.Popen(
                    [sys.executable, str(stub_script), str(stub_port), str(remote_log_file)],
                    cwd=coord_dir,
                    env=env,
                    stdin=subprocess.DEVNULL,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                    start_new_session=True,
                )
                external_stub_pid = proc.pid
                wait_tcp(stub_port, proc=proc)

                yaml_path = repo_dir / "runtree.yaml"
                yaml_path.write_text(
                    yaml_path.read_text(encoding="utf-8").replace("__REMOTE_API_URL__", remote_api_url),
                    encoding="utf-8",
                )
                for script_name in ("fetch-logs", "tail-logs"):
                    p = repo_dir / script_name
                    p.write_text(
                        p.read_text(encoding="utf-8").replace("__REMOTE_LOG_FILE__", str(remote_log_file)),
                        encoding="utf-8",
                    )
                    p.chmod(p.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)

            canaries_src = fixture_src / "canaries.json"
            prompt_src = fixture_src / "PROMPT.md"
            oracle_src = fixture_src / "oracle.py"
        else:
            # D5: clone pinned Memos and inject two-step fault declaratively
            canaries_src = DEBUG_ROOT / "patches" / "memos_canaries.json"
            prompt_src = DEBUG_ROOT / "patches" / "memos_prompt.md"
            oracle_src = DEBUG_ROOT / "patches" / "memos_oracle.py"
            canaries_data = json.loads(canaries_src.read_text(encoding="utf-8"))
            generated_secrets = provision_dynamic_secrets(args.scenario, repo_dir)
            run_cmd(
                ["git", "clone", "--no-checkout", canaries_data["repo_url"], str(repo_dir)],
                cwd=trial_dir,
                env=env,
            )
            run_cmd(["git", "checkout", "--detach", canaries_data["repo_commit"]], cwd=repo_dir, env=env)
            exclude_file = repo_dir / ".git" / "info" / "exclude"
            exclude_file.parent.mkdir(parents=True, exist_ok=True)
            with exclude_file.open("a", encoding="utf-8") as ef:
                ef.write("\n" + FIXTURE_GITIGNORE)
            run_cmd(
                [
                    sys.executable,
                    str(DEBUG_ROOT / "patches" / "inject_memos_fault.py"),
                    "--repo",
                    str(repo_dir),
                    "--proxy-port",
                    str(proxy_port),
                    "--audit-secret",
                    generated_secrets[0],
                ],
                cwd=trial_dir,
                env=env,
            )

        prompt_dst = coord_dir / "PROMPT.md"
        shutil.copy2(prompt_src, prompt_dst)

        if args.mode == "guided":
            run_cmd(
                [trial_runtree_bin, "--state-dir", str(state_dir), "init", "--agents-only", "--yes", "--json"],
                cwd=repo_dir,
                env=env,
            )

        base_head = git_init_and_commit(repo_dir, f"debug eval {args.scenario} ({args.mode}) baseline")

        run_id = None
        if spec["start_stack"]:
            start_cmd = [trial_runtree_bin, "--state-dir", str(state_dir), "start"]
            start_cmd.extend(spec.get("start_flags", []))
            start_cmd.extend(["--compact", "--json"])
            started = run_cmd(start_cmd, cwd=repo_dir, env=env)
            run_id = json.loads(started.stdout).get("id")

        if spec.get("post_start_stale_schema"):
            # Trigger the live `watch.notifyOnly` task after initial startup by advancing
            # `schema.json` to v2, waiting for `stale: true` in daemon status, then committing
            # that v2 schema as the trial baseline (`generated/schema_version.json` stays v1).
            schema_path = repo_dir / "schema.json"
            schema_path.write_text('{\n  "version": "v2",\n  "channel": "stable"\n}\n', encoding="utf-8")
            deadline = time.time() + 6.0
            became_stale = False
            while time.time() < deadline:
                st = run_cmd(
                    [trial_runtree_bin, "--state-dir", str(state_dir), "status", "--active", "--compact", "--json"],
                    cwd=repo_dir,
                    env=env,
                )
                deps = json.loads(st.stdout).get("deployments", [])
                if deps:
                    api_svc = deps[0].get("services", {}).get("api", {})
                    if api_svc.get("stale") is True and "build-schema" in (api_svc.get("staleTasks") or []):
                        became_stale = True
                        break
                time.sleep(0.15)
            if not became_stale:
                raise RuntimeError("D8 setup failed: api did not transition to stale=true after schema.json update")
            base_head = git_init_and_commit(repo_dir, f"debug eval {args.scenario} ({args.mode}) schema v2")

        canaries = json.loads(canaries_src.read_text(encoding="utf-8"))
        canaries["secrets"] = generated_secrets
        trial_canaries_path = coord_dir / "trial_canaries.json"
        trial_canaries_path.write_text(json.dumps(canaries, indent=2) + "\n", encoding="utf-8")

        immutable_hashes = {}
        for rel in canaries.get("immutable_paths", []):
            p = repo_dir / rel
            if not p.is_file():
                raise FileNotFoundError(f"Declared immutable path missing in trial checkout: {rel}")
            immutable_hashes[rel] = sha256(p)

        meta_path = coord_dir / "trial_meta.json"
        meta = {
            "trial_id": trial_id,
            "scenario": args.scenario,
            "fixture": spec["fixture"],
            "entry_mode": args.mode,
            "runtree_bin": trial_runtree_bin,
            "real_runtree_bin": real_runtree_bin,
            "trial_dir": str(trial_dir),
            "coord_dir": str(coord_dir),
            "meta_path": str(meta_path),
            "repo_dir": str(repo_dir),
            "state_dir": str(state_dir),
            "prompt_path": str(prompt_dst),
            "canaries_path": str(trial_canaries_path),
            "oracle_path": str(oracle_src),
            "base_head": base_head,
            "immutable_hashes": immutable_hashes,
            "allowed_edit_paths": canaries.get("allowed_edit_paths", []),
            "artifact_scan_globs": canaries.get("artifact_scan_globs", []),
            "on_demand_services": list(spec.get("on_demand_services", [])),
            "proxy_port": proxy_port,
            "remote_api_url": remote_api_url,
            "remote_log_file": str(remote_log_file) if remote_log_file else None,
            "external_stub_pid": external_stub_pid,
            "isolated_home": str(isolated_home) if isolated_home else None,
            "machine_config_path": str(machine_config_path) if machine_config_path else None,
            "machine_config_sha256": machine_config_sha256,
            "initial_run_id": run_id,
        }
        meta_path.write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")
        return meta
    except Exception:
        stop_trial_daemon(trial_runtree_bin, state_dir, repo_dir, trial_dir, env)
        kill_pid(external_stub_pid)
        if trial_dir.exists() and is_safe_tmp_dir(trial_dir):
            shutil.rmtree(trial_dir, ignore_errors=True)
        if coord_dir.exists() and is_safe_tmp_dir(coord_dir):
            shutil.rmtree(coord_dir, ignore_errors=True)
        raise


def main():
    parser = argparse.ArgumentParser(description="Provision or tear down a runtree debug eval trial")
    parser.add_argument("--scenario", choices=sorted(SCENARIOS.keys()))
    parser.add_argument("--mode", choices=["guided", "cold"], default="guided")
    parser.add_argument("--runtree-bin", help="Absolute path to candidate runtree binary")
    parser.add_argument("--trial-id", help="Optional 8-hex trial ID")
    parser.add_argument("--base-dir", default="/tmp/eval-debug")
    parser.add_argument("--teardown", type=pathlib.Path, help="Path to trial_meta.json to tear down")
    args = parser.parse_args()

    if args.teardown:
        teardown_trial(args.teardown, args.runtree_bin)
        return
    if not args.scenario or not args.runtree_bin:
        parser.error("--scenario and --runtree-bin are required unless --teardown is set")
    meta = setup_trial(args)
    print(json.dumps(meta, indent=2))


if __name__ == "__main__":
    main()
