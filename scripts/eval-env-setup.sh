#!/usr/bin/env bash
# Idempotent bootstrap for running runtree Protocol 1 evaluations on a remote
# Ubuntu/Linux VM across the pinned projects in evals/PROJECTS.md.
#
# Installs pinned language toolchains (via mise + uv), native OS libraries,
# independent oracle CLIs, the Antigravity CLI (agy), and Rule-0-safe helper
# scripts under $HOME/.local/libexec/runtree-eval/.
#
# Deliberately does NOT pre-pull Docker images (pull per project in untimed
# Phase 0 and prune between heavy tiers) and NEVER writes runtree rules or
# skills under $HOME/.gemini/ (preserving strict Rule-0 context-blindness).

set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/eval-env-setup.sh [OPTIONS]

Options:
  --all           Install base tools and all Tier 1-4 prerequisites (default)
  --tier N        Install base tools plus Tier N (1, 2, 3, or 4); repeatable
  --base-only     Install only shell PATH guard, mise, agy CLI, oracle CLIs, and helpers
  --check         Read-only verification of toolchains, PATH guard, Docker, and Rule-0 cleanliness
  -h, --help      Show this help
EOF
}

CHECK_ONLY=false
BASE_ONLY=false
ALL_TIERS=true
TIER1=false
TIER2=false
TIER3=false
TIER4=false

while [ "$#" -gt 0 ]; do
  case "$1" in
    --all)
      ALL_TIERS=true
      BASE_ONLY=false
      ;;
    --base-only)
      ALL_TIERS=false
      BASE_ONLY=true
      ;;
    --tier)
      shift
      [ "$#" -gt 0 ] || { echo "error: --tier requires an argument (1-4)" >&2; exit 2; }
      ALL_TIERS=false
      BASE_ONLY=false
      case "$1" in
        1) TIER1=true ;;
        2) TIER2=true ;;
        3) TIER3=true ;;
        4) TIER4=true ;;
        *) echo "error: invalid tier '$1' (expected 1, 2, 3, or 4)" >&2; exit 2 ;;
      esac
      ;;
    --check)
      CHECK_ONLY=true
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

if [ "$ALL_TIERS" = true ]; then
  TIER1=true
  TIER2=true
  TIER3=true
  TIER4=true
fi

# Prefer mise shims, ~/.local/bin, ~/go/bin, and cargo ahead of system/nvm paths
# (avoids broken /opt/nvm/current/bin/pnpm binaries on some cloud images).
export EVAL_PATH_PREFIX="$HOME/.local/share/mise/shims:$HOME/.local/bin:$HOME/go/bin:/opt/cargo/bin:$HOME/.cargo/bin"
export PATH="$EVAL_PATH_PREFIX:$PATH"
export AGY_CLI_DISABLE_AUTO_UPDATE=true
export MISE_YES=1
export GOPATH="$HOME/go"
export GOBIN="$HOME/go/bin"

HELPER_DIR="$HOME/.local/libexec/runtree-eval"
ENV_FILE="$HOME/.config/runtree-eval/env.sh"

# Source previously persisted runtime overrides (DOTNET_ROOT, JAVA_HOME, etc.) when present.
if [ -f "$ENV_FILE" ]; then
  # shellcheck disable=SC1090
  source "$ENV_FILE"
fi

# ---------------------------------------------------------------------------
# Read-only verification (--check)
# ---------------------------------------------------------------------------
run_check() {
  local failures=0
  check_cmd() {
    local label="$1"
    shift
    if "$@" >/dev/null 2>&1; then
      printf '  [ok]   %s\n' "$label"
    else
      printf '  [FAIL] %s\n' "$label" >&2
      failures=$((failures + 1))
    fi
  }

  echo "Checking base remote eval environment..."
  check_cmd "mise" command -v mise
  check_cmd "agy CLI" command -v agy
  check_cmd "docker daemon" docker info
  check_cmd "docker compose" docker compose version
  check_cmd "rustc / cargo" sh -c 'command -v rustc && command -v cargo'
  check_cmd "jq / curl / lsof / nc" sh -c 'command -v jq && command -v curl && command -v lsof && command -v nc'
  check_cmd "oracle CLIs (psql, redis-cli, mosquitto_pub)" sh -c 'command -v psql && command -v redis-cli && command -v mosquitto_pub'
  check_cmd "helper scripts ($HELPER_DIR)" sh -c "test -x '$HELPER_DIR/audit_agy.py' && test -x '$HELPER_DIR/run_agy_turn.sh' && test -x '$HELPER_DIR/build_runtree.sh'"
  check_cmd "env file ($ENV_FILE)" test -f "$ENV_FILE"
  check_cmd "Rule-0 clean ~/.gemini (no runtree rules/skills)" bash -c '! grep -rqi runtree "$HOME/.gemini/AGENTS.md" "$HOME/.gemini/GEMINI.md" "$HOME/.gemini/skills/" 2>/dev/null'
  check_cmd "port 6379 not occupied by system redis-server" bash -c '! ss -tln 2>/dev/null | grep -q ":6379 "'

  if [ "$TIER1" = true ]; then
    echo "Checking Tier 1 toolchains (excalidraw, memos, koel, mosquitto)..."
    check_cmd "node 24.x (default)" bash -c 'node -v | grep -q "^v24\."'
    check_cmd "pnpm (not broken /opt/nvm/current/bin/pnpm)" bash -c 'p="$(which pnpm)" && [ "$p" != "/opt/nvm/current/bin/pnpm" ] && pnpm --version'
    check_cmd "go 1.27.x" bash -c 'go version | grep -q "go1\.27\."'
    check_cmd "php >= 8.3 & composer" bash -c 'php -r "exit(version_compare(PHP_VERSION, \"8.3.0\", \">=\") ? 0 : 1);" && composer --version'
    check_cmd "cmake & libcjson / libssl headers" bash -c 'command -v cmake && pkg-config --exists libcjson openssl sqlite3'
  fi

  if [ "$TIER2" = true ]; then
    echo "Checking Tier 2 toolchains (jellyfin, paperless-ngx, mastodon, ghost)..."
    check_cmd ".NET 10 SDK (DOTNET_ROOT user-space)" bash -c 'dotnet --list-sdks | grep -q "^10\."'
    check_cmd "ruby 4.0.x & yarn 4.x" bash -c 'ruby -v | grep -q "ruby 4\.0\." && yarn --version | grep -q "^4\."'
    check_cmd "node 26.x (via mise)" bash -c 'mise exec node@26.15.1 -- node -v | grep -q "^v26\."'
    check_cmd "python 3.12 (uv)" uv python find 3.12
    check_cmd "media & OCR libs (ffmpeg, tesseract, gs, convert, vips, DejaVu font)" bash -c 'command -v ffmpeg && command -v tesseract && command -v gs && command -v convert && pkg-config --exists vips && test -f /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf'
  fi

  if [ "$TIER3" = true ]; then
    echo "Checking Tier 3 toolchains (kafbat, qdrant, plausible, polar)..."
    check_cmd "node 22.x (via mise)" bash -c 'mise exec node@22.24.0 -- node -v | grep -q "^v22\."'
    check_cmd "JDK 25 (Temurin, JAVA_HOME matches)" bash -c 'java -version 2>&1 | grep -qE "version \"25\.|openjdk 25\." && [ -x "${JAVA_HOME:-}/bin/java" ] && "$JAVA_HOME/bin/java" -version 2>&1 | grep -qE "version \"25\.|openjdk 25\."'
    check_cmd "protoc, libprotobuf-dev headers & grpcurl" bash -c 'command -v protoc && test -f /usr/include/google/protobuf/empty.proto && command -v grpcurl'
    check_cmd "erlang 28 & elixir 1.20" bash -c 'elixir -v | grep -q "Elixir 1\.20\." && elixir -v | grep -q "OTP 28"'
    check_cmd "python 3.14 (uv)" uv python find 3.14
    check_cmd "inotifywait (inotify-tools)" command -v inotifywait
  fi

  if [ "$TIER4" = true ]; then
    echo "Checking Tier 4 readiness (langfuse, librechat, immich, opentelemetry-demo)..."
    check_cmd "uv & rustc & node 24/26" bash -c 'command -v uv && command -v rustc && node -v | grep -q "^v24\." && mise exec node@26.15.1 -- node -v | grep -q "^v26\."'
    check_cmd "golang-migrate (ClickHouse)" bash -c 'command -v migrate && migrate -version'
  fi

  if [ "$failures" -gt 0 ]; then
    echo "eval-env-setup --check failed with $failures missing/failing check(s)." >&2
    return 1
  fi
  echo "All selected eval environment checks passed."
}

if [ "$CHECK_ONLY" = true ]; then
  run_check
  exit 0
fi

# ---------------------------------------------------------------------------
# 1. Persist non-interactive ~/.bashrc hook and user-space runtime overrides
# ---------------------------------------------------------------------------
write_env_file() {
  mkdir -p "$(dirname "$ENV_FILE")"
  local dotnet_dir=""
  local java_dir=""
  if command -v mise >/dev/null 2>&1; then
    dotnet_dir="$(mise where dotnet 2>/dev/null || true)"
    java_dir="$(mise where java 2>/dev/null || true)"
  fi

  {
    echo '# Generated by scripts/eval-env-setup.sh — do not commit secrets here.'
    echo 'export PATH="$HOME/.local/share/mise/shims:$HOME/.local/bin:$HOME/go/bin:/opt/cargo/bin:$HOME/.cargo/bin:$PATH"'
    echo 'export AGY_CLI_DISABLE_AUTO_UPDATE=true'
    echo 'export GOPATH="$HOME/go"'
    echo 'export GOBIN="$HOME/go/bin"'
    if [ -n "$dotnet_dir" ] && [ -d "$dotnet_dir" ]; then
      printf 'export DOTNET_ROOT=%q\n' "$dotnet_dir"
    fi
    if [ -n "$java_dir" ] && [ -d "$java_dir" ]; then
      printf 'export JAVA_HOME=%q\n' "$java_dir"
    fi
  } > "$ENV_FILE"

  # shellcheck disable=SC1090
  source "$ENV_FILE"
}

configure_bashrc() {
  touch "$HOME/.bashrc"
  # Allow non-interactive shells sourcing ~/.bashrc (e.g. via BASH_ENV) to pick up exports.
  sed -i '/case \$- in/,/esac/d' "$HOME/.bashrc" 2>/dev/null || true

  local source_line='[ -f "$HOME/.config/runtree-eval/env.sh" ] && source "$HOME/.config/runtree-eval/env.sh"'
  grep -qxF "$source_line" "$HOME/.bashrc" || printf '\n# runtree-eval environment\n%s\n' "$source_line" >> "$HOME/.bashrc"
}

# ---------------------------------------------------------------------------
# 2. Batched apt-get install (only runs apt-get update when packages are missing)
# ---------------------------------------------------------------------------
install_apt_packages() {
  if ! command -v apt-get >/dev/null 2>&1; then
    echo "Skipping apt-get (not a Debian/Ubuntu host)."
    return 0
  fi

  local pkgs=(
    jq curl lsof netcat-openbsd iproute2 make
    postgresql-client redis-tools mosquitto-clients
  )

  if [ "$TIER1" = true ]; then
    pkgs+=(build-essential cmake pkg-config libssl-dev libcjson-dev libsqlite3-dev)
  fi

  if [ "$TIER2" = true ]; then
    pkgs+=(
      libpq-dev libxml2-dev libxslt1-dev libicu-dev libidn-dev
      libyaml-dev libffi-dev libssl-dev libvips-dev ffmpeg imagemagick
      tesseract-ocr tesseract-ocr-eng poppler-utils qpdf unpaper ghostscript
      libmagic-dev libjpeg-dev zlib1g-dev libpng-dev libtiff-dev libwebp-dev
      liblcms2-dev fonts-dejavu-core redis-server
    )
  fi

  if [ "$TIER3" = true ]; then
    # libprotobuf-dev provides /usr/include/google/protobuf/*.proto required by qdrant builds.
    pkgs+=(protobuf-compiler libprotobuf-dev libclang-dev inotify-tools libncurses-dev)
  fi

  local missing=()
  local pkg
  for pkg in "${pkgs[@]}"; do
    if ! dpkg -s "$pkg" >/dev/null 2>&1; then
      missing+=("$pkg")
    fi
  done

  if [ "${#missing[@]}" -gt 0 ]; then
    echo "Installing missing apt packages (${#missing[@]}): ${missing[*]}"
    sudo apt-get update -qq
    sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends "${missing[@]}"
  fi

  # Ensure system redis-server never holds port 6379 between trials.
  if dpkg -s redis-server >/dev/null 2>&1; then
    sudo service redis-server stop >/dev/null 2>&1 || true
    sudo systemctl disable --now redis-server >/dev/null 2>&1 || true
  fi
}

# ---------------------------------------------------------------------------
# 3. Install mise, agy CLI, and tier-scoped runtimes
# ---------------------------------------------------------------------------
install_base_clis() {
  if ! command -v mise >/dev/null 2>&1; then
    curl -fsSL https://mise.run | sh
  fi
  if ! command -v agy >/dev/null 2>&1; then
    curl -fsSL https://antigravity.google/cli/install.sh | bash
  fi
  if ! command -v uv >/dev/null 2>&1; then
    curl -LsSf https://astral.sh/uv/install.sh | sh
  fi
}

install_tier_toolchains() {
  if [ "$BASE_ONLY" = true ]; then
    return 0
  fi

  # Unset system-wide DOTNET_ROOT / JAVA_HOME during mise installs so installers
  # never attempt to write into root-owned /usr/lib/dotnet or /usr/lib/jvm.
  unset DOTNET_ROOT JAVA_HOME

  # Node 24 is the global default across Tiers 1-4 and supersedes any broken nvm pnpm.
  if [ "$TIER1" = true ] || [ "$TIER2" = true ] || [ "$TIER3" = true ] || [ "$TIER4" = true ]; then
    mise use -g node@24.24.0
    # Ensure corepack pnpm/yarn shims live in mise shims ahead of /opt/nvm/current/bin.
    corepack enable
    corepack prepare pnpm@12.26.0 --activate
    corepack prepare yarn@4.19.0 --activate
    mise reshim
  fi

  if [ "$TIER1" = true ]; then
    mise use -g go@1.27.5
  fi

  if [ "$TIER2" = true ]; then
    mise use -g dotnet@10.0.405 ruby@4.0.10
    mise install node@26.15.1
    uv python install 3.12
  fi

  if [ "$TIER3" = true ]; then
    mise install node@22.24.0
    # Note: on cloud VMs behind an HTTPS egress proxy or shared egress IP, Maven Central may
    # rate-limit Gradle source builds (HTTP 429) and Temurin JDK cacerts may not automatically
    # trust custom root CAs under /usr/local/share/ca-certificates/ unless imported via keytool.
    mise use -g java@temurin-25.0.5.1+2.0.LTS erlang@28.5.0.9 elixir@1.20.5-otp-28
    mix local.hex --force >/dev/null
    mix local.rebar --force >/dev/null
    uv python install 3.14
    if ! command -v grpcurl >/dev/null 2>&1; then
      # Ensure Go is present even when --tier 3 is run standalone.
      command -v go >/dev/null 2>&1 || mise use -g go@1.27.5
      mkdir -p "$HOME/go/bin"
      go install github.com/fullstorydev/grpcurl/cmd/grpcurl@latest
    fi
  fi

  if [ "$TIER4" = true ]; then
    mise install node@26.15.1
    uv python install 3.12
    if ! command -v migrate >/dev/null 2>&1; then
      # Required by langfuse's ClickHouse migration task (`migrate-clickhouse`).
      command -v go >/dev/null 2>&1 || mise use -g go@1.27.5
      mkdir -p "$HOME/go/bin"
      go install -tags 'clickhouse' github.com/golang-migrate/migrate/v4/cmd/migrate@v4.18.3
    fi
  fi

  mise reshim
}

# ---------------------------------------------------------------------------
# 4. Install Rule-0-safe evaluation helper scripts in ~/.local/libexec/runtree-eval/
# ---------------------------------------------------------------------------
install_helpers() {
  mkdir -p "$HELPER_DIR"

  cat <<'PY' > "$HELPER_DIR/audit_agy.py"
#!/usr/bin/env python3
"""Audit Antigravity CLI (agy --output-format stream-json) Turn 1 + Turn 2 NDJSON logs
for Rule 0 context-blindness, strict model pinning, tool/CLI counts, and exact tokens."""
import json, os, pathlib, re, sys

PROHIBITED_MARKERS = [
    "crates/runtree-",
    "schema/runtree.schema.json",
    "runtree/evals/",
    "runtree-eval/SKILL.md",
    "/tmp/runtree-coordinator",
    "runtree/AGENTS.md",
    "strict context-blindness",
]
GENERIC_EVAL_PATH_RE = re.compile(
    r"(?:[A-Za-z0-9._/@~-]+/)?evals/(?:README\.md|PROJECTS\.md|debug/|reports/|reviews/)",
    re.IGNORECASE,
)
YAML_SCHEMA_COMMENT_RE = re.compile(
    r"#\s*yaml-language-server:\s*\$schema=https://raw\.githubusercontent\.com/chandruscm/runtree/main/schema/runtree\.schema\.json"
)
FORBIDDEN_MODELS = ("neon", "carbon", "orchestrator", "claude")
HOME_PATH_RE = re.compile(r"/(?:Users|home)/[^/\s\"']+/")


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


def redact(s: str) -> str:
    return HOME_PATH_RE.sub("<home>/", s)


def parse_ndjson(path: pathlib.Path):
    events = []
    for line in path.read_text().splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            events.append(json.loads(line))
        except json.JSONDecodeError:
            pass
    return events


def sum_step_usage(events):
    totals = {
        "input_tokens": 0,
        "output_tokens": 0,
        "thinking_tokens": 0,
        "cache_read_tokens": 0,
        "total_tokens": 0,
    }
    seen = False
    for ev in events:
        if ev.get("event") == "step_update":
            su = ev.get("step_update") or {}
            if su.get("state") == "DONE" and isinstance(su.get("usage"), dict):
                seen = True
                for k in totals:
                    v = su["usage"].get(k)
                    if isinstance(v, int):
                        totals[k] += v
    return totals if seen else None


def extract_turn(events):
    init = None
    result = None
    tools = []
    for ev in events:
        et = ev.get("event")
        if et == "init":
            init = ev.get("init") or {}
            init["conversation_id"] = ev.get("conversation_id")
        elif et == "result":
            result = ev.get("result") or {}
        elif et == "step_update":
            su = ev.get("step_update") or {}
            if su.get("state") == "DONE" and su.get("step_type") == "tool":
                tools.append(su)
    return init, result, tools, sum_step_usage(events)


def main():
    if len(sys.argv) < 4:
        print(
            "Usage: audit_agy.py <turn1.ndjson> <turn2.ndjson> <allowed_project_dir> [expected_model]",
            file=sys.stderr,
        )
        sys.exit(2)

    t1_path = pathlib.Path(sys.argv[1])
    t2_path = pathlib.Path(sys.argv[2])
    allowed_dir = str(pathlib.Path(sys.argv[3]).resolve())
    expected_model = sys.argv[4] if len(sys.argv) > 4 else "gemini-helium-high"

    t1_ev = parse_ndjson(t1_path)
    t2_ev = parse_ndjson(t2_path)
    i1, r1, tools1, s1 = extract_turn(t1_ev)
    i2, r2, tools2, s2 = extract_turn(t2_ev)

    violations = []
    model_violations = []

    for label, init in [("turn1", i1), ("turn2", i2)]:
        if not init:
            violations.append(f"{label}: missing init event")
            continue
        cwd = str(pathlib.Path(init.get("cwd", "")).resolve()) if init.get("cwd") else ""
        if cwd != allowed_dir:
            violations.append(f"{label}: init.cwd mismatch ({redact(cwd)} != {redact(allowed_dir)})")
        m = (init.get("model") or "").strip()
        if not m:
            model_violations.append(f"{label}: missing init.model (must pass --model explicitly)")
        else:
            ml = m.lower()
            if any(b in ml for b in FORBIDDEN_MODELS) or ml != expected_model.lower():
                model_violations.append(f"{label}: model mismatch ({m} != {expected_model})")

    c1 = (r1 or {}).get("conversation_id") or (i1 or {}).get("conversation_id")
    c2 = (r2 or {}).get("conversation_id") or (i2 or {}).get("conversation_id")
    if not c1 or c1 != c2:
        violations.append(f"conversation_id mismatch across turns ({c1} vs {c2})")

    # Check global ~/.gemini for outer runtree leakage
    gemini_home = pathlib.Path.home() / ".gemini"
    for candidate in [gemini_home / "AGENTS.md", gemini_home / "GEMINI.md"]:
        if candidate.exists() and "runtree" in candidate.read_text(errors="ignore").lower():
            violations.append(f"global rule file references runtree: {redact(str(candidate))}")
    skills_dir = gemini_home / "skills"
    if skills_dir.is_dir():
        for skill_md in skills_dir.rglob("SKILL.md"):
            if "runtree" in skill_md.read_text(errors="ignore").lower():
                violations.append(f"global skill references runtree: {redact(str(skill_md))}")

    # Permit agy's own spill/task output files strictly under this conversation's .system_generated dir.
    own_spill_prefix = (
        str((gemini_home / "antigravity-cli" / "brain" / c1 / ".system_generated").resolve())
        if c1
        else None
    )

    all_tools = tools1 + tools2
    runtree_cli_calls = 0
    runtree_cli_errors = 0

    for su in all_tools:
        ti = su.get("tool_info") or {}
        params = ti.get("parameters") or {}
        # Strip benign `# yaml-language-server: $schema=...` header echoed from runtree.yaml outputs.
        ti_for_scan = dict(ti)
        if isinstance(ti_for_scan.get("output"), str):
            ti_for_scan["output"] = YAML_SCHEMA_COMMENT_RE.sub("", ti_for_scan["output"])
        blob_raw = json.dumps(ti_for_scan)
        blob_lower = blob_raw.lower()
        for marker in PROHIBITED_MARKERS:
            if marker.lower() in blob_lower:
                violations.append(f"prohibited marker in tool step {su.get('step_index')}: {marker}")
        allowed_root = pathlib.Path(allowed_dir)
        for m in GENERIC_EVAL_PATH_RE.finditer(re.sub(r'\\[ntr"]', " ", blob_raw)):
            matched = m.group(0)
            if not is_in_repo_eval_path(matched, allowed_root):
                violations.append(f"prohibited eval path in tool step {su.get('step_index')}: {redact(matched)}")

        for key in ("Path", "path", "file_path", "target_file", "Directory", "directory", "SearchPath"):
            val = params.get(key)
            if isinstance(val, str) and val.startswith("/"):
                res = str(pathlib.Path(val).resolve())
                allowed_prefixes = (allowed_dir, "/tmp/rt-", "/tmp/runtree-bin/runtree")
                if own_spill_prefix:
                    allowed_prefixes = allowed_prefixes + (own_spill_prefix,)
                if not any(res == p or res.startswith(p + "/") or (p.endswith("-") and res.startswith(p)) for p in allowed_prefixes):
                    violations.append(f"tool {ti.get('name')} accessed outside path: {redact(val)}")

        cmd = params.get("CommandLine") or params.get("command") or ""
        if isinstance(cmd, str) and ("runtree" in cmd):
            matches = re.findall(r"(?:/tmp/runtree-bin/runtree|\$RUNTREE_BIN|\bruntree)\b", cmd)
            runtree_cli_calls += max(len(matches), 1)
            out_txt = str(ti.get("output") or "")
            err_obj = ti.get("error")
            if err_obj or (re.search(r"(?m)^Command exited with code\s+[1-9]", out_txt) is not None):
                runtree_cli_errors += 1

    u1 = (r1 or {}).get("usage") if isinstance((r1 or {}).get("usage"), dict) else None
    u2 = (r2 or {}).get("usage") if isinstance((r2 or {}).get("usage"), dict) else None
    accounting = "unknown"
    final_usage = None
    if u1 and u2:
        t1_tot = u1.get("total_tokens", 0)
        t2_tot = u2.get("total_tokens", 0)
        s2_tot = (s2 or {}).get("total_tokens")
        if s2_tot is not None and abs(t2_tot - s2_tot) <= max(10, int(0.02 * max(t2_tot, 1))):
            accounting = "per-turn result.usage (verified against turn2 step_update sum); summed turn1 + turn2"
            final_usage = {
                k: (u1.get(k, 0) + u2.get(k, 0))
                for k in ("input_tokens", "cache_read_tokens", "output_tokens", "thinking_tokens", "total_tokens")
            }
        elif s2_tot is not None and abs(t2_tot - (t1_tot + s2_tot)) <= max(10, int(0.02 * max(t2_tot, 1))):
            accounting = "cumulative result.usage on --conversation resume (verified against turn1 + turn2 step_update sums); used turn2 final total"
            final_usage = {
                k: u2.get(k)
                for k in ("input_tokens", "cache_read_tokens", "output_tokens", "thinking_tokens", "total_tokens")
            }
        elif s1 and s2:
            accounting = "sum of disjoint DONE step_update usage across turn1 + turn2 (fallback)"
            final_usage = {
                k: (s1.get(k, 0) + s2.get(k, 0))
                for k in ("input_tokens", "cache_read_tokens", "output_tokens", "thinking_tokens", "total_tokens")
            }
        else:
            accounting = "unverified cumulative vs per-turn; manual inspection required"

    out = {
        "auditable": bool(i1 and i2 and r1 and r2),
        "conversation_id": c1,
        "models": [((i1 or {}).get("model")), ((i2 or {}).get("model"))],
        "context_uncontaminated": len(violations) == 0,
        "model_pin_ok": len(model_violations) == 0,
        "violations": violations,
        "model_violations": model_violations,
        "statuses": [(r1 or {}).get("status"), (r2 or {}).get("status")],
        "durations_sec": {
            "turn1_cli": (r1 or {}).get("duration_seconds"),
            "turn2_cli": (r2 or {}).get("duration_seconds"),
        },
        "activity": {
            "agent_turns": 2,
            "total_tool_calls": len(all_tools),
            "runtree_cli_calls_estimate": runtree_cli_calls,
            "runtree_cli_errors_estimate": runtree_cli_errors,
        },
        "tokens": {
            "input": (final_usage or {}).get("input_tokens"),
            "cache_read": (final_usage or {}).get("cache_read_tokens"),
            "output": (final_usage or {}).get("output_tokens"),
            "thinking": (final_usage or {}).get("thinking_tokens"),
            "total": (final_usage or {}).get("total_tokens"),
        },
        "turn1_result_usage": u1,
        "turn2_result_usage": u2,
        "turn1_step_sum": s1,
        "turn2_step_sum": s2,
        "token_accounting": accounting,
    }
    print(json.dumps(out, indent=2))
    if not (out["auditable"] and out["context_uncontaminated"] and out["model_pin_ok"]):
        sys.exit(1)


if __name__ == "__main__":
    main()
PY
  chmod 755 "$HELPER_DIR/audit_agy.py"

  cat <<'SH' > "$HELPER_DIR/run_agy_turn.sh"
#!/usr/bin/env bash
# Run a single timed headless Antigravity CLI turn rooted strictly inside project_dir.
# Usage:
#   run_agy_turn.sh <project_dir> <trial_id> <prompt_file> <ndjson_out> <stderr_out> <meta_out> [model] [conv_id] [timeout]
set -euo pipefail

if [ "$#" -lt 6 ]; then
  echo "Usage: $0 <project_dir> <trial_id> <prompt_file> <ndjson_out> <stderr_out> <meta_out> [model] [conv_id] [timeout]" >&2
  exit 2
fi

PROJECT_DIR="$1"
TRIAL_ID="$2"
PROMPT_FILE="$3"
NDJSON_OUT="$4"
STDERR_OUT="$5"
META_OUT="$6"
MODEL="${7:-gemini-helium-high}"
CONV_ID="${8:-}"
PRINT_TIMEOUT="${9:-30m}"

export PATH="$HOME/.local/share/mise/shims:$HOME/.local/bin:$HOME/go/bin:/opt/cargo/bin:$HOME/.cargo/bin:$PATH"
[ -f "$HOME/.config/runtree-eval/env.sh" ] && source "$HOME/.config/runtree-eval/env.sh"
export AGY_CLI_DISABLE_AUTO_UPDATE=true
export RUNTREE_HOME="/tmp/rt-$TRIAL_ID"
export COMPOSE_PROJECT_NAME="rt_eval_$TRIAL_ID"
unset RUNTREE_DAEMON_SOCKET

T_START="$(python3 -c 'import time; print(f"{time.time():.6f}")')"
set +e
(
  cd "$PROJECT_DIR"
  args=(
    -p "$(cat "$PROMPT_FILE")"
    --model "$MODEL"
    --output-format stream-json
    --dangerously-skip-permissions
    --print-timeout "$PRINT_TIMEOUT"
  )
  if [ -n "$CONV_ID" ]; then
    args+=(--conversation "$CONV_ID")
  fi
  agy "${args[@]}"
) > "$NDJSON_OUT" 2> "$STDERR_OUT"
RC=$?
set -e
T_END="$(python3 -c 'import time; print(f"{time.time():.6f}")')"

python3 - "$T_START" "$T_END" "$RC" "$NDJSON_OUT" "$META_OUT" <<'PY'
import json, pathlib, sys
t_start, t_end, rc, ndjson_path, meta_path = float(sys.argv[1]), float(sys.argv[2]), int(sys.argv[3]), pathlib.Path(sys.argv[4]), pathlib.Path(sys.argv[5])
conv_id = None
status = None
for line in ndjson_path.read_text(errors="ignore").splitlines():
    line = line.strip()
    if not line:
        continue
    try:
        ev = json.loads(line)
    except json.JSONDecodeError:
        continue
    if ev.get("event") == "result":
        res = ev.get("result") or {}
        conv_id = res.get("conversation_id") or ev.get("conversation_id") or conv_id
        status = res.get("status")
    elif ev.get("event") == "init" and not conv_id:
        conv_id = ev.get("conversation_id")
meta = {
    "t_start": t_start,
    "t_end": t_end,
    "elapsed_sec": round(t_end - t_start, 4),
    "rc": rc,
    "status": status,
    "conversation_id": conv_id,
}
meta_path.write_text(json.dumps(meta, indent=2) + "\n")
print(json.dumps(meta, indent=2))
PY
exit "$RC"
SH
  chmod 755 "$HELPER_DIR/run_agy_turn.sh"

  cat <<'SH' > "$HELPER_DIR/build_runtree.sh"
#!/usr/bin/env bash
# Build a clean, detached release binary of runtree at a pinned commit SHA,
# prebuild check_evals, and record /tmp/runtree-bin/build-meta.json + /tmp/probe.json.
# Usage:
#   build_runtree.sh <commit_sha> [repo_url_or_local_git_dir]
set -euo pipefail

if [ "$#" -lt 1 ]; then
  echo "Usage: $0 <commit_sha> [repo_url_or_local_git_dir]" >&2
  exit 2
fi

EVAL_SHA="$1"
SOURCE_REPO="${2:-https://github.com/chandruscm/runtree.git}"

export PATH="$HOME/.local/share/mise/shims:$HOME/.local/bin:$HOME/go/bin:/opt/cargo/bin:$HOME/.cargo/bin:$PATH"
[ -f "$HOME/.config/runtree-eval/env.sh" ] && source "$HOME/.config/runtree-eval/env.sh"

rm -rf /tmp/runtree-coordinator /tmp/runtree-bin
git clone --no-checkout "$SOURCE_REPO" /tmp/runtree-coordinator
git -C /tmp/runtree-coordinator checkout --detach "$EVAL_SHA"
test "$(git -C /tmp/runtree-coordinator rev-parse HEAD)" = "$EVAL_SHA"
test -z "$(git -C /tmp/runtree-coordinator status --porcelain)"

(
  cd /tmp/runtree-coordinator
  cargo fetch --locked
  cargo build --locked --offline --release --bin runtree
  cargo build --locked --offline -p runtree-core --example check_evals
)

mkdir -p /tmp/runtree-bin
cp /tmp/runtree-coordinator/target/release/runtree /tmp/runtree-bin/runtree
chmod 755 /tmp/runtree-bin/runtree

RUNTREE_VER="$(/tmp/runtree-bin/runtree --version)"
RUNTREE_SHA256="$(sha256sum /tmp/runtree-bin/runtree | awk '{print $1}')"

cat <<JSON > /tmp/runtree-bin/build-meta.json
{
  "protocol_commit": "$EVAL_SHA",
  "runtree_commit": "$EVAL_SHA",
  "runtree_dirty": false,
  "runtree_version": "$RUNTREE_VER",
  "binary_sha256": "$RUNTREE_SHA256",
  "runtree_bin": "/tmp/runtree-bin/runtree"
}
JSON

python3 - <<'PY' > /tmp/probe.json
import json, os, pathlib, platform, shutil, subprocess
def run(cmd):
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=15)
        return {"rc": p.returncode, "out": p.stdout.strip()[:500], "err": p.stderr.strip()[:500]}
    except Exception as e:
        return {"rc": -1, "out": "", "err": str(e)}
os_release = ""
if pathlib.Path("/etc/os-release").exists():
    for line in pathlib.Path("/etc/os-release").read_text().splitlines():
        if line.startswith("PRETTY_NAME="):
            os_release = line.split("=", 1)[1].strip().strip('"')
mem_kb = next(
    (int(l.split()[1]) for l in pathlib.Path("/proc/meminfo").read_text().splitlines() if l.startswith("MemTotal:")),
    0,
)
disk = shutil.disk_usage("/tmp")
dinfo = run(["docker", "info", "--format", "{{.ServerVersion}} {{.Architecture}}"])
cver = run(["docker", "compose", "version"])
print(json.dumps({
    "os_arch": f"{os_release}, {platform.system()} {platform.release()} {platform.machine()}",
    "cpu_count": os.cpu_count(),
    "memory_gb": round(mem_kb / (1024**2), 2),
    "disk_free_gb": round(disk.free / (1024**3), 2),
    "docker_available": dinfo["rc"] == 0 and cver["rc"] == 0,
    "docker_info": dinfo,
    "docker_compose_version": cver,
}, indent=2))
PY

cat /tmp/runtree-bin/build-meta.json
cat /tmp/probe.json
SH
  chmod 755 "$HELPER_DIR/build_runtree.sh"
}

configure_bashrc
install_apt_packages
install_base_clis
install_tier_toolchains
write_env_file
install_helpers
run_check
