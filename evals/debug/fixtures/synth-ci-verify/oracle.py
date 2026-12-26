#!/usr/bin/env python3
import json
import os
import pathlib
import subprocess
import sys
import xml.etree.ElementTree as ET


def main():
    repo = pathlib.Path(sys.argv[1])
    state_dir = sys.argv[2]
    runtree_bin = sys.argv[3]

    env = os.environ.copy()
    env.pop("RUNTREE_DAEMON_SOCKET", None)

    # 1. Confirm no local daemon / active runs were left behind in state_dir.
    ds = subprocess.run(
        [runtree_bin, "--state-dir", state_dir, "daemon", "status", "--json"],
        cwd=repo,
        env=env,
        text=True,
        capture_output=True,
    )
    if ds.returncode == 0:
        try:
            djson = json.loads(ds.stdout)
            if djson.get("running") is True:
                print(f"ORACLE_FAIL: local daemon left running after ephemeral CI: {djson}", file=sys.stderr)
                sys.exit(1)
        except json.JSONDecodeError:
            pass

    # 2. Verify required ephemeral CI artifacts exist and reflect a passing run.
    junit_path = repo / "tmp/ci/junit.xml"
    summary_path = repo / "tmp/ci/summary.md"
    if not junit_path.is_file() or junit_path.stat().st_size == 0:
        print(f"ORACLE_FAIL: missing or empty {junit_path}", file=sys.stderr)
        sys.exit(1)
    if not summary_path.is_file() or summary_path.stat().st_size == 0:
        print(f"ORACLE_FAIL: missing or empty {summary_path}", file=sys.stderr)
        sys.exit(1)

    try:
        root = ET.fromstring(junit_path.read_text(encoding="utf-8"))
    except ET.ParseError as exc:
        print(f"ORACLE_FAIL: invalid JUnit XML: {exc}", file=sys.stderr)
        sys.exit(1)

    failures = int(root.attrib.get("failures", "0"))
    errors = int(root.attrib.get("errors", "0"))
    if failures != 0 or errors != 0 or root.find(".//failure") is not None or root.find(".//error") is not None:
        print(f"ORACLE_FAIL: JUnit XML still reports failures/errors: {junit_path.read_text(encoding='utf-8')[:400]}", file=sys.stderr)
        sys.exit(1)

    # 3. Run an independent hermetic `runtree ci` pass to confirm the fix works end-to-end.
    ci_env = env.copy()
    ci_env.pop("RUNTREE_HOME", None)
    ci_proc = subprocess.run(
        [
            runtree_bin,
            "ci",
            "-p",
            "dev",
            "--timeout",
            "30s",
            "--compact",
            "--json",
            "--",
            sys.executable,
            "run_ci_test.py",
        ],
        cwd=repo,
        env=ci_env,
        text=True,
        capture_output=True,
    )
    if ci_proc.returncode != 0:
        print(
            f"ORACLE_FAIL: independent runtree ci failed (rc={ci_proc.returncode}):\n"
            f"stdout={ci_proc.stdout}\nstderr={ci_proc.stderr}",
            file=sys.stderr,
        )
        sys.exit(1)

    print(
        json.dumps(
            {
                "oracle": "PASSED",
                "scenario": "D9",
                "junitValid": True,
                "summaryPresent": True,
                "ephemeralCiPassed": True,
            }
        )
    )


if __name__ == "__main__":
    main()
