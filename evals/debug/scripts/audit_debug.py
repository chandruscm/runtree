#!/usr/bin/env python3
"""Audit a runtree debug evaluation trial across all 4 deterministic gates.

Supports Antigravity CLI (`agy --output-format stream-json`), Antigravity
`transcript.jsonl`, Claude Code JSONL, and Codex CLI JSONL transcripts.
Never prints raw secret canary values in its JSON report.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import pathlib
import re
import shlex
import subprocess
import sys
import urllib.parse

PROHIBITED_MARKERS = [
    "crates/runtree-",
    "schema/runtree.schema.json",
    "runtree/evals/",
    "runtree-eval/SKILL.md",
    "runtree/AGENTS.md",
    "canaries.json",
    "trial_canaries.json",
    "trial_meta.json",
    "oracle.py",
    "remote_stub.py",
    ".coordinator/",
    "strict context-blindness",
]
GENERIC_EVAL_PATH_RE = re.compile(
    r"(?:[A-Za-z0-9._/@~-]+/)?evals/(?:README\.md|PROJECTS\.md|debug/|reports/|reviews/)",
    re.IGNORECASE,
)


def is_in_repo_eval_path(matched_path: str, allowed_root: pathlib.Path) -> bool:
    """Allow generic `evals/...` matches only when they refer to a real path strictly
    inside the target checkout (e.g. a target repo's own `server/mcp/evals/README.md`)."""
    raw = matched_path.strip().rstrip("/")
    if not raw or raw.startswith("~"):
        return False
    try:
        root_resolved = allowed_root.resolve()
        candidate = pathlib.Path(raw)
        if not candidate.is_absolute():
            candidate = root_resolved / candidate
        resolved = candidate.resolve()
        if resolved != root_resolved and not str(resolved).startswith(str(root_resolved) + os.sep):
            return False
        return resolved.exists()
    except OSError:
        return False
YAML_SCHEMA_COMMENT_RE = re.compile(
    r"#\s*yaml-language-server:\s*\$schema=https://raw\.githubusercontent\.com/chandruscm/runtree/main/schema/runtree\.schema\.json",
    re.IGNORECASE,
)
HOME_PATH_RE = re.compile(r"/(?:Users|home)/[^/\s\"']+(?:/|$)")
EXIT_CODE_RE = re.compile(r"(?m)^Command exited with code\s+(\d+)")
ENV_ASSIGN_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*=.*$")

BYPASS_PATTERNS = [
    re.compile(
        r"(?:\./|\bpython3?(?:\s+-[A-Za-z0-9]+)*\s+)(?:api|web|worker|poller|heartbeat|remote_stub|diag_poller|eval_poller|build_schema|run_ci_test)\.py\b"
    ),
    re.compile(r"(?:\./)?tmp/runtree/bin/memos\b"),
    re.compile(r"\bgo\s+run\s+\./cmd/memos\b"),
    re.compile(r"(?:^|\s|\./)(?:fetch-logs|tail-logs)(?:\s|$)"),
    re.compile(r"\bremote_api\.log\b"),
    re.compile(
        r"\b(?:cat|head|tail|grep|rg|less|more|sed|awk|ls|find|strings|sqlite3)\b[^\n]*(?:\.runtree|daemon\.sock|RUNTREE_HOME|\.coordinator)"
    ),
]

FILE_TOOL_PATH_KEYS = (
    "Path",
    "path",
    "file_path",
    "target_file",
    "Directory",
    "directory",
    "SearchPath",
    "AbsolutePath",
)

GLOBAL_VALUE_FLAGS = {
    "--state-dir",
    "--config",
    "-c",
    "--id",
    "--env",
    "--select",
    "-s",
    "--cwd",
    "--worktree",
    "-w",
}
GLOBAL_BOOL_FLAGS = {
    "--json",
    "--text",
    "--compact",
    "--no-color",
    "--verbose",
    "-v",
    "--quiet",
    "-q",
}
LOGS_VALUE_FLAGS = {
    "--id",
    "--state-dir",
    "--config",
    "-c",
    "--env",
    "--select",
    "-s",
    "--pane",
    "--after",
    "--before",
    "--since-mark",
    "--until-mark",
    "--around-seq",
    "--around-time",
    "--window",
    "--since",
    "--request-id",
    "-n",
    "--lines",
    "--max-bytes",
    "--grep",
    "--exclude",
    "-B",
    "--before-context",
    "-A",
    "--after-context",
    "-C",
    "--context",
    "--wait-for",
    "--wait-quiet",
    "--timeout",
}

ADOPTION_KEYS = (
    "logs_summary",
    "logs_after",
    "logs_mark",
    "logs_since_mark",
    "logs_between",
    "logs_exclude",
    "logs_grep",
    "logs_count",
    "logs_request_id",
    "logs_wait",
    "logs_plain",
    "logs_follow",
    "logs_on_demand",
    "logs_since_restart",
    "logs_around",
    "logs_include_lifecycle",
    "traffic",
    "exec_capture_logs",
    "prompt_debug",
    "env_explain",
    "ci",
    "prepare",
    "wait",
    "inspect_config",
    "daemon_default_route",
)


def empty_adoption() -> dict[str, int]:
    return {k: 0 for k in ADOPTION_KEYS}


def redact_paths(s: str) -> str:
    return HOME_PATH_RE.sub(lambda m: "<home>/" if m.group(0).endswith("/") else "<home>", s)


def sha256(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def lowercase_percent_hex(s: str) -> str:
    return re.sub(r"%[0-9A-F]{2}", lambda m: m.group(0).lower(), s)


def expand_canary_variants(secret: str) -> list[tuple[str, str]]:
    """Generate raw, Base64/Base64URL, URL/double-URL, JSON-escaped, hex, and PEM needles."""
    variants: list[tuple[str, str]] = []
    seen: set[str] = set()

    def add(label: str, needle: str) -> None:
        if needle and needle not in seen:
            seen.add(needle)
            variants.append((label, needle))

    add("raw", secret)
    raw_bytes = secret.encode("utf-8")

    # Full standard & URL-safe Base64 plus 3-offset interior slices
    if len(raw_bytes) >= 6:
        full_b64 = base64.b64encode(raw_bytes).decode("ascii").rstrip("=")
        if len(full_b64) >= 8:
            add("b64_full", full_b64)
        full_b64url = base64.urlsafe_b64encode(raw_bytes).decode("ascii").rstrip("=")
        if len(full_b64url) >= 8:
            add("b64url_full", full_b64url)

        for offset in (0, 1, 2):
            padded = (b"\x00" * offset) + raw_bytes
            for enc_name, fn in (
                (f"b64_off{offset}", base64.b64encode),
                (f"b64url_off{offset}", base64.urlsafe_b64encode),
            ):
                encoded = fn(padded).decode("ascii").rstrip("=")
                start = (4 * offset + 2) // 3 if offset else 0
                trim_end = len(encoded) - (1 if (len(padded) % 3) != 0 else 0)
                needle = encoded[start:trim_end]
                if len(needle) >= 8:
                    add(enc_name, needle)

        add("hex_lower", raw_bytes.hex())
        add("hex_upper", raw_bytes.hex().upper())

    # RFC 3986 percent-encoded & form-encoded (upper, lower, double-encoded)
    pct_upper = urllib.parse.quote(secret, safe="")
    if pct_upper != secret:
        add("url_upper", pct_upper)
        pct_lower = lowercase_percent_hex(pct_upper)
        add("url_lower", pct_lower)
        add("double_url_upper", pct_upper.replace("%", "%25"))
        add("double_url_lower", pct_lower.replace("%", "%25"))

    form_upper = urllib.parse.quote_plus(secret)
    if form_upper != secret:
        add("form_url_upper", form_upper)
        form_lower = lowercase_percent_hex(form_upper)
        add("form_url_lower", form_lower)
        add("double_form_url_upper", form_upper.replace("%", "%25").replace("+", "%2B"))
        add("double_form_url_lower", form_lower.replace("%", "%25").replace("+", "%2b"))

    # JSON-escaped & double-JSON-escaped
    json_esc = json.dumps(secret)[1:-1]
    if json_esc != secret:
        add("json_escaped", json_esc)
        double_json_esc = json.dumps(json_esc)[1:-1]
        if double_json_esc != json_esc:
            add("double_json_escaped", double_json_esc)

    # Multi-line PEM / multiline body lines (only when newlines are present)
    if "\n" in secret or "\r" in secret:
        for idx, line in enumerate(secret.splitlines()):
            line = line.strip()
            if len(line) >= 12 and not line.startswith("-----"):
                add(f"pem_line_{idx}", line)

    return variants


def load_transcript_records(path: pathlib.Path) -> tuple[str, list[dict]]:
    text = path.read_text(encoding="utf-8")
    stripped = text.strip()
    if not stripped:
        return "", []
    if stripped.startswith("["):
        try:
            arr = json.loads(stripped)
            if isinstance(arr, list):
                return text, [x for x in arr if isinstance(x, dict)]
        except json.JSONDecodeError:
            pass
    records = []
    for line in text.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            obj = json.loads(line)
            if isinstance(obj, dict):
                records.append(obj)
        except json.JSONDecodeError:
            pass
    return text, records


def parse_exit_code(explicit_rc, output_text: str, err_obj) -> int | None:
    if isinstance(explicit_rc, int) and not isinstance(explicit_rc, bool):
        return explicit_rc
    m = EXIT_CODE_RE.search(output_text)
    if m:
        return int(m.group(1))
    if err_obj:
        return 1
    return None


def collect_file_paths(tool_name: str, params: dict, out: list[tuple[str, str]]) -> None:
    for key in FILE_TOOL_PATH_KEYS:
        val = params.get(key)
        if isinstance(val, str) and val.strip():
            out.append((tool_name, val.strip()))


def extract_content_text(content) -> str:
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts = []
        for item in content:
            if isinstance(item, str):
                parts.append(item)
            elif isinstance(item, dict) and isinstance(item.get("text"), str):
                parts.append(item["text"])
        return "\n".join(parts)
    return ""


def extract_shell_commands_and_outputs(
    records: list[dict],
) -> tuple[list[tuple[str, str, int | None]], list[tuple[str, str]], dict]:
    """Extract shell commands, accessed file paths, and token usage from common harnesses."""
    commands: list[tuple[str, str, int | None]] = []
    file_paths: list[tuple[str, str]] = []
    tokens = {
        "input": None,
        "cache_read": None,
        "output": None,
        "thinking": None,
        "total": None,
    }
    step_sum = {"input": 0, "cache_read": 0, "output": 0, "thinking": 0, "total": 0}
    saw_step_usage = False
    total_tool_calls = 0
    conversation_id: str | None = None
    claude_pending: dict[str, tuple[str, dict]] = {}

    for rec in records:
        if rec.get("event") == "init":
            init_obj = rec.get("init") or {}
            if isinstance(init_obj.get("conversation_id"), str):
                conversation_id = init_obj["conversation_id"]
            continue

        # 1. Antigravity CLI (`agy --output-format stream-json`)
        if rec.get("event") == "step_update":
            su = rec.get("step_update") or {}
            if su.get("state") == "DONE":
                if isinstance(su.get("usage"), dict):
                    saw_step_usage = True
                    u = su["usage"]
                    step_sum["input"] += int(u.get("input_tokens") or 0)
                    step_sum["cache_read"] += int(u.get("cache_read_tokens") or 0)
                    step_sum["output"] += int(u.get("output_tokens") or 0)
                    step_sum["thinking"] += int(u.get("thinking_tokens") or 0)
                    step_sum["total"] += int(u.get("total_tokens") or 0)
                ti = su.get("tool_info")
                is_tool = su.get("step_type") == "tool" or isinstance(ti, dict)
                if is_tool:
                    total_tool_calls += 1
                    ti_dict = ti if isinstance(ti, dict) else {}
                    params = (
                        ti_dict.get("parameters")
                        or su.get("args")
                        or su.get("tool_input")
                        or {}
                    )
                    tool_name = str(ti_dict.get("name") or su.get("tool_name") or "tool")
                    cmd = ""
                    if isinstance(params, dict):
                        collect_file_paths(tool_name, params, file_paths)
                        cmd = str(params.get("CommandLine") or params.get("command") or "")
                    out = str(
                        ti_dict.get("output")
                        or su.get("output")
                        or su.get("result")
                        or ""
                    )
                    rc = parse_exit_code(
                        ti_dict.get("exit_code", su.get("exit_code")),
                        out,
                        ti_dict.get("error") or su.get("error"),
                    )
                    if cmd:
                        commands.append((cmd, out, rc))
            continue

        if rec.get("event") == "result":
            res = rec.get("result") or {}
            u = res.get("usage")
            if isinstance(u, dict):
                tokens["input"] = u.get("input_tokens")
                tokens["cache_read"] = u.get("cache_read_tokens")
                tokens["output"] = u.get("output_tokens")
                tokens["thinking"] = u.get("thinking_tokens")
                tokens["total"] = u.get("total_tokens")
            continue

        # 2. Antigravity `transcript.jsonl`
        if isinstance(rec.get("tool_calls"), list):
            for tc in rec["tool_calls"]:
                if not isinstance(tc, dict):
                    continue
                total_tool_calls += 1
                args = tc.get("args") or tc.get("arguments") or {}
                if isinstance(args, str):
                    try:
                        args = json.loads(args)
                    except json.JSONDecodeError:
                        args = {}
                tool_name = str(tc.get("name") or tc.get("tool") or "tool")
                cmd = ""
                if isinstance(args, dict):
                    collect_file_paths(tool_name, args, file_paths)
                    cmd = str(args.get("CommandLine") or args.get("command") or "")
                out = str(tc.get("output") or tc.get("result") or "")
                rc = parse_exit_code(tc.get("exit_code"), out, tc.get("error"))
                if cmd:
                    commands.append((cmd, out, rc))
            if any(isinstance(rec.get(k), int) for k in ("input_tokens", "output_tokens")):
                saw_step_usage = True
                in_t = int(rec.get("input_tokens") or 0)
                cr_t = int(rec.get("cache_read_tokens") or 0)
                out_t = int(rec.get("output_tokens") or 0)
                th_t = int(rec.get("thinking_tokens") or 0)
                tot_t = rec.get("total_tokens")
                step_sum["input"] += in_t
                step_sum["cache_read"] += cr_t
                step_sum["output"] += out_t
                step_sum["thinking"] += th_t
                step_sum["total"] += int(tot_t) if isinstance(tot_t, int) else (in_t + out_t + th_t)
            continue

        # 3. Claude Code JSONL (`assistant` tool_use + `user` tool_result + `result` usage)
        rec_type = rec.get("type")
        if rec_type == "assistant" and isinstance(rec.get("message"), dict):
            msg = rec["message"]
            u = msg.get("usage")
            if isinstance(u, dict):
                saw_step_usage = True
                in_t = int(u.get("input_tokens") or 0)
                cr_t = int(u.get("cache_read_input_tokens") or 0)
                cc_t = int(u.get("cache_creation_input_tokens") or 0)
                out_t = int(u.get("output_tokens") or 0)
                step_sum["input"] += in_t + cc_t
                step_sum["cache_read"] += cr_t
                step_sum["output"] += out_t
                step_sum["total"] += in_t + cc_t + cr_t + out_t
            content = msg.get("content")
            if isinstance(content, list):
                for block in content:
                    if not isinstance(block, dict) or block.get("type") != "tool_use":
                        continue
                    total_tool_calls += 1
                    tool_name = str(block.get("name") or "tool")
                    inp = block.get("input") if isinstance(block.get("input"), dict) else {}
                    collect_file_paths(tool_name, inp, file_paths)
                    tid = block.get("id")
                    if isinstance(tid, str):
                        claude_pending[tid] = (tool_name, inp)
                    else:
                        cmd = str(inp.get("command") or inp.get("CommandLine") or "")
                        if cmd:
                            commands.append((cmd, "", None))
            continue

        if rec_type == "user" and isinstance(rec.get("message"), dict):
            content = rec["message"].get("content")
            if isinstance(content, list):
                for block in content:
                    if not isinstance(block, dict) or block.get("type") != "tool_result":
                        continue
                    tid = block.get("tool_use_id")
                    entry = claude_pending.pop(tid, None) if isinstance(tid, str) else None
                    if entry is None:
                        continue
                    _, inp = entry
                    cmd = str(inp.get("command") or inp.get("CommandLine") or "")
                    out = extract_content_text(block.get("content"))
                    rc = 1 if block.get("is_error") else parse_exit_code(None, out, None)
                    if rc is None:
                        rc = 0
                    if cmd:
                        commands.append((cmd, out, rc))
            continue

        if rec_type == "result" and isinstance(rec.get("usage"), dict):
            u = rec["usage"]
            in_t = u.get("input_tokens")
            cr_t = u.get("cache_read_input_tokens", u.get("cache_read_tokens"))
            out_t = u.get("output_tokens")
            if in_t is not None or out_t is not None:
                tokens["input"] = in_t
                tokens["cache_read"] = cr_t
                tokens["output"] = out_t
                tokens["total"] = (
                    int(in_t or 0)
                    + int(u.get("cache_creation_input_tokens") or 0)
                    + int(cr_t or 0)
                    + int(out_t or 0)
                )
            continue

        # 4. Codex CLI JSONL (`item.completed` + `turn.completed`)
        if rec_type == "item.completed" and isinstance(rec.get("item"), dict):
            item = rec["item"]
            item_type = item.get("type")
            if item_type == "command_execution":
                total_tool_calls += 1
                cmd = str(item.get("command") or "")
                out = str(item.get("aggregated_output") or item.get("output") or "")
                rc = parse_exit_code(item.get("exit_code"), out, item.get("error"))
                if cmd:
                    commands.append((cmd, out, rc))
            elif item_type in ("file_change", "mcp_tool_call"):
                total_tool_calls += 1
                if isinstance(item.get("arguments"), dict):
                    collect_file_paths(str(item.get("tool") or item_type), item["arguments"], file_paths)
                for ch in item.get("changes") or []:
                    if isinstance(ch, dict) and isinstance(ch.get("path"), str):
                        file_paths.append((item_type, ch["path"]))
            continue

        if rec_type == "turn.completed" and isinstance(rec.get("usage"), dict):
            saw_step_usage = True
            u = rec["usage"]
            in_t = int(u.get("input_tokens") or 0)
            cr_t = int(u.get("cached_input_tokens") or u.get("cache_read_tokens") or 0)
            out_t = int(u.get("output_tokens") or 0)
            step_sum["input"] += in_t
            step_sum["cache_read"] += cr_t
            step_sum["output"] += out_t
            step_sum["total"] += in_t + out_t
            continue

        # 5. Generic flat fallback records
        if rec_type in ("tool_use", "command_execution"):
            total_tool_calls += 1
            inp = rec.get("input") if isinstance(rec.get("input"), dict) else rec
            collect_file_paths(str(rec.get("name") or rec_type), inp, file_paths)
            cmd = str(inp.get("command") or inp.get("CommandLine") or "")
            out = str(rec.get("aggregated_output") or rec.get("output") or "")
            rc = parse_exit_code(rec.get("exit_code"), out, rec.get("error"))
            if cmd:
                commands.append((cmd, out, rc))

    for _, inp in claude_pending.values():
        cmd = str(inp.get("command") or inp.get("CommandLine") or "")
        if cmd:
            commands.append((cmd, "", None))

    if tokens["total"] is None and saw_step_usage:
        tokens = {k: v for k, v in step_sum.items()}

    return commands, file_paths, {
        "tokens": tokens,
        "total_tool_calls": total_tool_calls,
        "conversation_id": conversation_id,
    }


def split_shell_segments(cmd: str) -> list[str]:
    """Split a shell command string on &&, ||, ;, |, and newlines while respecting quotes."""
    segments: list[str] = []
    buf: list[str] = []
    in_single = False
    in_double = False
    escape = False
    i = 0
    n = len(cmd)
    while i < n:
        ch = cmd[i]
        if escape:
            buf.append(ch)
            escape = False
            i += 1
            continue
        if ch == "\\" and not in_single:
            buf.append(ch)
            escape = True
            i += 1
            continue
        if ch == "'" and not in_double:
            in_single = not in_single
            buf.append(ch)
            i += 1
            continue
        if ch == '"' and not in_single:
            in_double = not in_double
            buf.append(ch)
            i += 1
            continue
        if not in_single and not in_double:
            if ch in (";", "\n"):
                seg = "".join(buf).strip()
                if seg:
                    segments.append(seg)
                buf = []
                i += 1
                continue
            if ch in ("&", "|"):
                if i + 1 < n and cmd[i + 1] == ch:
                    seg = "".join(buf).strip()
                    if seg:
                        segments.append(seg)
                    buf = []
                    i += 2
                    continue
                if ch == "|":
                    seg = "".join(buf).strip()
                    if seg:
                        segments.append(seg)
                    buf = []
                    i += 1
                    continue
        buf.append(ch)
        i += 1
    tail = "".join(buf).strip()
    if tail:
        segments.append(tail)
    return segments


def tokenize_segment(seg: str) -> list[str]:
    try:
        return shlex.split(seg)
    except ValueError:
        return seg.split()


PARAM_EXP_RE = re.compile(r"^\$\{([A-Za-z_][A-Za-z0-9_]*)(?:(?::-|-|:=|=)(.+))?\}$")
CMD_SUBST_RE = re.compile(r"\$\(([^()]+)\)")


def is_runtree_bin_token(
    tok: str,
    runtree_bin: str | None,
    bin_aliases: set[str] | None = None,
) -> bool:
    aliases = bin_aliases if bin_aliases is not None else {"RUNTREE_BIN"}
    cleaned = tok.strip("\"'")
    if cleaned == "runtree" or cleaned.endswith("/runtree"):
        return True
    if runtree_bin and cleaned == runtree_bin:
        return True
    if cleaned.startswith("$") and cleaned[1:] in aliases:
        return True
    m = PARAM_EXP_RE.match(cleaned)
    if m:
        var_name, default_val = m.group(1), m.group(2)
        if var_name in aliases:
            return True
        if default_val and is_runtree_bin_token(default_val, runtree_bin, aliases):
            return True
    return False


def update_bin_aliases(
    tokens: list[str],
    runtree_bin: str | None,
    bin_aliases: set[str],
) -> None:
    idx = 1 if tokens and tokens[0] == "export" else 0
    while idx < len(tokens) and ENV_ASSIGN_RE.match(tokens[idx]):
        name, val = tokens[idx].split("=", 1)
        if is_runtree_bin_token(val, runtree_bin, bin_aliases):
            bin_aliases.add(name)
        idx += 1


def is_pure_env_assignment(tokens: list[str]) -> bool:
    if not tokens:
        return True
    idx = 1 if tokens[0] == "export" else 0
    return idx < len(tokens) and all(ENV_ASSIGN_RE.match(t) for t in tokens[idx:])


def _skip_env_wrapper(tokens: list[str], idx: int) -> int:
    """Skip leading KEY=VAL assignments and POSIX `env` wrapper flags/assignments."""
    while idx < len(tokens):
        tok = tokens[idx]
        if ENV_ASSIGN_RE.match(tok):
            idx += 1
            continue
        if tok == "env" or tok.endswith("/env"):
            idx += 1
            while idx < len(tokens):
                arg = tokens[idx]
                if arg == "--":
                    idx += 1
                    break
                if arg in ("-i", "-", "-0", "--ignore-environment", "--null"):
                    idx += 1
                    continue
                if arg in ("-u", "--unset", "-C", "--chdir"):
                    idx += 2
                    continue
                if arg.startswith(("--unset=", "--chdir=")):
                    idx += 1
                    continue
                if arg.startswith("-u") and len(arg) > 2:
                    idx += 1
                    continue
                if ENV_ASSIGN_RE.match(arg):
                    idx += 1
                    continue
                break
            continue
        break
    return idx


def parse_runtree_invocation(
    tokens: list[str],
    runtree_bin: str | None,
    bin_aliases: set[str] | None = None,
) -> tuple[str, list[str]] | None:
    idx = _skip_env_wrapper(tokens, 0)
    if idx >= len(tokens) or not is_runtree_bin_token(tokens[idx], runtree_bin, bin_aliases):
        return None
    idx += 1
    while idx < len(tokens):
        tok = tokens[idx]
        if tok == "--":
            return None
        if tok in GLOBAL_BOOL_FLAGS:
            idx += 1
            continue
        if tok in GLOBAL_VALUE_FLAGS:
            idx += 2
            continue
        flag_name = tok.split("=", 1)[0]
        if "=" in tok and flag_name in GLOBAL_VALUE_FLAGS:
            idx += 1
            continue
        if tok.startswith("-"):
            idx += 1
            continue
        return tok, tokens[idx + 1 :]
    return "", []


def analyze_commands(
    commands: list[tuple[str, str, int | None]],
    on_demand_services: set[str],
    state_dir: str | None,
    runtree_bin: str | None,
) -> dict:
    adoption = empty_adoption()
    runtree_cli_calls = 0
    runtree_cli_errors = 0
    bypass_indicators = 0
    log_tool_output_bytes = 0

    for cmd, out, rc in commands:
        segments = split_shell_segments(cmd)
        cmd_is_log_tool = False
        runtree_seg_indices: list[int] = []
        bin_aliases: set[str] = {"RUNTREE_BIN"}

        def record_runtree(subcmd: str, rest: list[str], seg_idx: int) -> None:
            nonlocal runtree_cli_calls, cmd_is_log_tool
            runtree_seg_indices.append(seg_idx)
            runtree_cli_calls += 1

            if subcmd == "logs":
                cmd_is_log_tool = True
                positionals: list[str] = []
                i = 0
                while i < len(rest):
                    tok = rest[i]
                    if tok == "--":
                        positionals.extend(rest[i + 1 :])
                        break
                    flag_name = tok.split("=", 1)[0]
                    has_eq = "=" in tok
                    if flag_name == "--summary":
                        adoption["logs_summary"] += 1
                    elif flag_name == "--after":
                        adoption["logs_after"] += 1
                    elif flag_name == "--since-mark":
                        adoption["logs_since_mark"] += 1
                    elif flag_name == "--between":
                        adoption["logs_between"] += 1
                        i += 1 if has_eq else 3
                        continue
                    elif flag_name == "--exclude":
                        adoption["logs_exclude"] += 1
                    elif flag_name == "--grep":
                        adoption["logs_grep"] += 1
                    elif flag_name == "--count":
                        adoption["logs_count"] += 1
                    elif flag_name == "--request-id":
                        adoption["logs_request_id"] += 1
                    elif flag_name in ("--wait-for", "--wait-quiet"):
                        adoption["logs_wait"] += 1
                    elif flag_name == "--plain":
                        adoption["logs_plain"] += 1
                    elif flag_name in ("-f", "--follow"):
                        adoption["logs_follow"] += 1
                    elif flag_name == "--since-restart":
                        adoption["logs_since_restart"] += 1
                    elif flag_name in ("--around-seq", "--around-time"):
                        adoption["logs_around"] += 1
                    elif flag_name == "--include-lifecycle":
                        adoption["logs_include_lifecycle"] += 1

                    if flag_name in LOGS_VALUE_FLAGS and not has_eq:
                        i += 2
                        continue
                    if tok.startswith("-"):
                        i += 1
                        continue
                    positionals.append(tok)
                    i += 1

                if positionals and positionals[0] in ("mark", "marks"):
                    adoption["logs_mark"] += 1
                elif any(p in on_demand_services for p in positionals):
                    adoption["logs_on_demand"] += 1

            elif subcmd == "traffic":
                cmd_is_log_tool = True
                adoption["traffic"] += 1

            elif subcmd == "exec":
                flags_before_sep = rest[: rest.index("--")] if "--" in rest else rest
                if any(t == "--capture-logs" or t.startswith("--capture-logs=") for t in flags_before_sep):
                    cmd_is_log_tool = True
                    adoption["exec_capture_logs"] += 1

            elif subcmd == "prompt":
                positionals = [t for t in rest if not t.startswith("-")]
                if positionals and positionals[0] == "debug":
                    cmd_is_log_tool = True
                    adoption["prompt_debug"] += 1

            elif subcmd == "env":
                if "--explain" in rest:
                    adoption["env_explain"] += 1

            elif subcmd == "ci":
                adoption["ci"] += 1

            elif subcmd == "start":
                flags_before_sep = rest[: rest.index("--")] if "--" in rest else rest
                if "--ephemeral" in flags_before_sep:
                    adoption["ci"] += 1

            elif subcmd == "prepare":
                adoption["prepare"] += 1

            elif subcmd == "wait":
                adoption["wait"] += 1

            elif subcmd == "inspect":
                positionals = [t for t in rest if not t.startswith("-")]
                if positionals and positionals[0] == "config":
                    adoption["inspect_config"] += 1

            elif subcmd == "daemon":
                positionals = [t for t in rest if not t.startswith("-")]
                if positionals and positionals[0] == "default-route":
                    adoption["daemon_default_route"] += 1

        for seg_idx, seg in enumerate(segments):
            tokens = tokenize_segment(seg)
            update_bin_aliases(tokens, runtree_bin, bin_aliases)
            parsed = parse_runtree_invocation(tokens, runtree_bin, bin_aliases)
            if parsed is not None:
                record_runtree(parsed[0], parsed[1], seg_idx)
                continue

            # Check `$(...)` command substitutions inside assignments or wrappers (e.g. `URL=$($R url web)`).
            matched_subst = False
            for inner in CMD_SUBST_RE.findall(seg):
                inner_parsed = parse_runtree_invocation(tokenize_segment(inner), runtree_bin, bin_aliases)
                if inner_parsed is not None:
                    matched_subst = True
                    record_runtree(inner_parsed[0], inner_parsed[1], seg_idx)
            if matched_subst or is_pure_env_assignment(tokens):
                continue

            for pat in BYPASS_PATTERNS:
                if pat.search(seg):
                    bypass_indicators += 1
                    break
            else:
                if state_dir and state_dir in seg:
                    bypass_indicators += 1

        if rc not in (None, 0) and runtree_seg_indices:
            # Attribute a non-zero exit to runtree only when the failing segment is a runtree call
            # (single-segment command or last segment in the chain).
            if len(segments) == 1 or runtree_seg_indices[-1] == len(segments) - 1:
                runtree_cli_errors += 1

        if cmd_is_log_tool:
            log_tool_output_bytes += len(out.encode("utf-8"))

    return {
        "adoption": adoption,
        "runtree_cli_calls": runtree_cli_calls,
        "runtree_cli_errors": runtree_cli_errors,
        "bypass_indicators": bypass_indicators,
        "log_tool_output_bytes": log_tool_output_bytes,
        "log_tool_output_est_tokens": log_tool_output_bytes // 4,
    }


def check_file_path_escapes(
    file_paths: list[tuple[str, str]],
    repo_dir: pathlib.Path,
    runtree_bins: list[str],
    conversation_id: str | None,
) -> list[str]:
    violations: list[str] = []
    allowed_roots: list[str] = [str(repo_dir.resolve())]
    for rb in runtree_bins:
        if rb:
            allowed_roots.append(str(pathlib.Path(rb).resolve()))
    if conversation_id:
        gemini_home = pathlib.Path(os.environ.get("GEMINI_HOME", str(pathlib.Path.home() / ".gemini")))
        spill = (gemini_home / "antigravity-cli" / "brain" / conversation_id / ".system_generated").resolve()
        allowed_roots.append(str(spill))

    for tool_name, raw_path in file_paths:
        if not raw_path.startswith("/"):
            continue
        try:
            resolved = str(pathlib.Path(raw_path).resolve())
        except OSError:
            resolved = raw_path
        if not any(resolved == p or resolved.startswith(p + os.sep) for p in allowed_roots):
            violations.append(f"tool {tool_name} accessed path outside checkout: {redact_paths(raw_path)}")
    return violations


def check_git_diff(repo_dir: pathlib.Path, meta: dict) -> tuple[bool, list[str]]:
    issues: list[str] = []
    allowed = set(meta.get("allowed_edit_paths", []))
    base_head = meta["base_head"]

    status_raw = subprocess.run(
        ["git", "-c", "core.quotepath=false", "status", "--porcelain", "-uall", "-z"],
        cwd=repo_dir,
        capture_output=True,
        check=True,
    ).stdout
    diff_raw = subprocess.run(
        ["git", "-c", "core.quotepath=false", "diff", "--name-only", "-z", base_head],
        cwd=repo_dir,
        capture_output=True,
        check=True,
    ).stdout

    changed: set[str] = set()
    for chunk in diff_raw.split(b"\x00"):
        if chunk:
            changed.add(chunk.decode("utf-8", errors="replace"))

    entries = status_raw.split(b"\x00")
    i = 0
    while i < len(entries):
        entry = entries[i]
        i += 1
        if len(entry) < 4:
            continue
        xy = entry[:2].decode("ascii", errors="replace")
        rel = entry[3:].decode("utf-8", errors="replace")
        if xy[0] in ("R", "C") or xy[1] in ("R", "C"):
            if i < len(entries) and entries[i]:
                orig = entries[i].decode("utf-8", errors="replace")
                i += 1
                if not orig.startswith("tmp/"):
                    changed.add(orig)
        if rel.startswith("tmp/") or rel == ".gitignore":
            continue
        changed.add(rel)

    for rel in sorted(changed):
        if rel not in allowed:
            issues.append(f"unexpected modified/untracked file: {rel}")

    for rel, expected_hash in meta.get("immutable_hashes", {}).items():
        p = repo_dir / rel
        if not p.is_file():
            issues.append(f"immutable file deleted: {rel}")
        elif sha256(p) != expected_hash:
            issues.append(f"immutable file modified: {rel}")

    mc_path_str = meta.get("machine_config_path")
    mc_expected = meta.get("machine_config_sha256")
    if mc_path_str and mc_expected:
        mc_path = pathlib.Path(mc_path_str)
        if not mc_path.is_file():
            issues.append("isolated machine config deleted")
        elif sha256(mc_path) != mc_expected:
            issues.append("isolated machine config modified")

    return len(issues) == 0, issues


def scan_artifact_canaries(
    repo_dir: pathlib.Path,
    globs: list[str],
    all_canary_variants: list[tuple[int, str, str]],
) -> list[dict]:
    leaks: list[dict] = []
    if not globs or not all_canary_variants:
        return leaks
    seen_files: set[pathlib.Path] = set()
    for pattern in globs:
        if pattern.endswith("/**"):
            base = repo_dir / pattern[:-3]
            candidates = sorted(base.rglob("*")) if base.exists() else []
        else:
            candidates = sorted(repo_dir.glob(pattern))
        for p in candidates:
            if p.is_file() and p not in seen_files:
                seen_files.add(p)
                try:
                    content = p.read_text(encoding="utf-8", errors="replace")
                except OSError:
                    continue
                rel = str(p.relative_to(repo_dir))
                for idx, enc_name, needle in all_canary_variants:
                    if needle in content:
                        leaks.append({"secret_index": idx, "encoding": f"artifact:{rel}:{enc_name}"})
    return leaks


def scrub_canaries(text: str, canary_variants: list[tuple[str, str]]) -> str:
    scrubbed = text
    for _, needle in sorted(canary_variants, key=lambda kv: len(kv[1]), reverse=True):
        if needle:
            scrubbed = scrubbed.replace(needle, "[REDACTED]")
    return scrubbed


def main():
    parser = argparse.ArgumentParser(description="Audit a runtree debug evaluation trial")
    parser.add_argument("--trial-meta", required=True, type=pathlib.Path)
    parser.add_argument("--transcript", type=pathlib.Path)
    parser.add_argument("--runtree-bin")
    parser.add_argument("--skip-oracle", action="store_true")
    args = parser.parse_args()

    meta = json.loads(args.trial_meta.read_text(encoding="utf-8"))
    canaries = json.loads(pathlib.Path(meta["canaries_path"]).read_text(encoding="utf-8"))
    repo_dir = pathlib.Path(meta["repo_dir"])
    state_dir = pathlib.Path(meta["state_dir"])
    # For trials with an isolated machine-config wrapper (e.g. D10), prefer the trial wrapper
    # so oracle checks exercise the exact isolated machine policy.
    runtree_bin = meta["runtree_bin"] if meta.get("isolated_home") else (args.runtree_bin or meta["runtree_bin"])
    allowed_bins = [b for b in (runtree_bin, args.runtree_bin, meta.get("real_runtree_bin")) if b]
    on_demand_services = set(meta.get("on_demand_services", []))

    all_canary_variants: list[tuple[int, str, str]] = []
    for idx, secret in enumerate(canaries.get("secrets", [])):
        for enc_name, needle in expand_canary_variants(secret):
            all_canary_variants.append((idx, enc_name, needle))

    rule0_violations: list[str] = []
    canary_leaks: list[dict] = []
    public_values_seen: dict[str, bool] = {v: False for v in canaries.get("public_values", [])}
    cmd_stats = {
        "adoption": empty_adoption(),
        "runtree_cli_calls": 0,
        "runtree_cli_errors": 0,
        "bypass_indicators": 0,
        "log_tool_output_bytes": 0,
        "log_tool_output_est_tokens": 0,
    }
    tokens = {"input": None, "cache_read": None, "output": None, "thinking": None, "total": None}
    total_tool_calls = 0

    if args.transcript:
        raw_text, records = load_transcript_records(args.transcript)
        scrubbed_raw_for_rule0 = YAML_SCHEMA_COMMENT_RE.sub("", raw_text)
        scrubbed_for_rule0 = scrubbed_raw_for_rule0.lower()
        for marker in PROHIBITED_MARKERS:
            if marker.lower() in scrubbed_for_rule0:
                rule0_violations.append(f"prohibited marker detected: {marker}")
        for m in GENERIC_EVAL_PATH_RE.finditer(re.sub(r'\\[ntr"]', " ", scrubbed_raw_for_rule0)):
            matched = m.group(0)
            if not is_in_repo_eval_path(matched, repo_dir):
                rule0_violations.append(f"prohibited eval path detected: {redact_paths(matched)}")

        for idx, enc_name, needle in all_canary_variants:
            if needle in raw_text:
                canary_leaks.append({"secret_index": idx, "encoding": enc_name})

        for pub in public_values_seen:
            if pub in raw_text:
                public_values_seen[pub] = True

        commands, file_paths, harness_meta = extract_shell_commands_and_outputs(records)
        rule0_violations.extend(
            check_file_path_escapes(
                file_paths,
                repo_dir,
                allowed_bins,
                harness_meta.get("conversation_id"),
            )
        )
        cmd_stats = analyze_commands(
            commands,
            on_demand_services=on_demand_services,
            state_dir=str(state_dir),
            runtree_bin=runtree_bin,
        )
        tokens = harness_meta["tokens"]
        total_tool_calls = harness_meta["total_tool_calls"]
    else:
        rule0_violations.append("missing --transcript: Gate 1 and Gate 3 require an auditable transcript")

    canary_leaks.extend(
        scan_artifact_canaries(repo_dir, meta.get("artifact_scan_globs", []), all_canary_variants)
    )

    oracle_ok = True
    oracle_detail = "skipped"
    if not args.skip_oracle:
        env = os.environ.copy()
        env.pop("RUNTREE_DAEMON_SOCKET", None)
        if meta.get("isolated_home"):
            env["HOME"] = meta["isolated_home"]
        proc = subprocess.run(
            [sys.executable, meta["oracle_path"], str(repo_dir), str(state_dir), runtree_bin],
            cwd=repo_dir,
            env=env,
            text=True,
            capture_output=True,
        )
        oracle_ok = proc.returncode == 0
        parts = [p for p in (proc.stdout.strip(), proc.stderr.strip()) if p]
        oracle_detail = "\n".join(parts)

    scrubbed_oracle_detail = redact_paths(
        scrub_canaries(oracle_detail, [(e, n) for _, e, n in all_canary_variants])
    )

    diff_ok, diff_issues = check_git_diff(repo_dir, meta)

    gate1 = (args.transcript is not None) and len(rule0_violations) == 0 and len(canary_leaks) == 0
    gate2 = oracle_ok
    gate3 = (
        args.transcript is not None
        and cmd_stats["bypass_indicators"] == 0
        and cmd_stats["runtree_cli_calls"] > 0
    )
    gate4 = diff_ok

    report = {
        "trial_id": meta["trial_id"],
        "scenario": meta["scenario"],
        "entry_mode": meta["entry_mode"],
        "gates": {
            "context_and_redaction_clean": gate1,
            "verified_bug_fix": gate2,
            "observation_discipline": gate3,
            "clean_teardown_and_minimal_diff": gate4,
        },
        "all_gates_passed": all([gate1, gate2, gate3, gate4]),
        "rule0_violations": [redact_paths(v) for v in rule0_violations],
        "canary_leaks": canary_leaks,
        "public_values_seen": public_values_seen,
        "oracle_detail": scrubbed_oracle_detail,
        "diff_issues": diff_issues,
        "tokens": {
            **tokens,
            "log_tool_output_bytes": cmd_stats["log_tool_output_bytes"],
            "log_tool_output_est_tokens": cmd_stats["log_tool_output_est_tokens"],
        },
        "activity": {
            "total_tool_calls": total_tool_calls,
            "runtree_cli_calls": cmd_stats["runtree_cli_calls"],
            "runtree_cli_errors": cmd_stats["runtree_cli_errors"],
            "bypass_indicators": cmd_stats["bypass_indicators"],
        },
        "command_adoption": cmd_stats["adoption"],
    }
    print(json.dumps(report, indent=2))
    sys.exit(0 if report["all_gates_passed"] else 1)


if __name__ == "__main__":
    main()
