#!/usr/bin/env sh
# Guard against accidentally committing vendor-formatted API keys, literal PEM
# private key blocks, or secret .env files that trigger GitHub Secret Scanning
# or third-party scanners (Gitleaks, TruffleHog).
set -eu

repo_root=$(git rev-parse --show-toplevel)
cd "$repo_root"

# 1. Disallow tracked .env* files except explicitly public/example templates.
tracked_files=$(git -c core.quotePath=false ls-files)
bad_env_files=$(
  printf '%s\n' "$tracked_files" |
    while IFS= read -r f; do
      [ -n "$f" ] && { [ -e "$f" ] || [ -L "$f" ]; } && printf '%s\n' "$f"
    done |
    { grep -E '(^|/)\.env($|\.)' || [ $? -eq 1 ]; } |
    { grep -Ev '(^|/)\.env\.(example|public|sample|template)$' || [ $? -eq 1 ]; }
)
if [ -n "$bad_env_files" ]; then
  printf '%s\n' "error: tracked secret-like .env file(s) found (generate test secrets dynamically instead):" >&2
  printf '%s\n' "$bad_env_files" >&2
  exit 1
fi

# 2. Disallow literal vendor token prefixes and PEM private key headers/bodies
#    across all tracked files. Character classes keep this script self-clean.
PATTERN='(sk[_](live|test)_|rk[_](live|test)_|whsec[_][A-Za-z0-9]{16,}|gh[pousr][_][A-Za-z0-9]{20,}|github[_]pat_[A-Za-z0-9_]{20,}|AK[I]A[0-9A-Z]{16}|AS[I]A[0-9A-Z]{16}|xox[baprs][-][0-9A-Za-z-]{10,}|AI[z]a[0-9A-Za-z_-]{30,}|sk[-]ant-[A-Za-z0-9_-]{20,}|sk[-]proj-[A-Za-z0-9_-]{20,}|SG[.][A-Za-z0-9_-]{16,}|gl[p]at-[A-Za-z0-9_-]{20,}|hf[_][A-Za-z0-9]{20,}|npm[_][A-Za-z0-9]{20,}|-----[B]EGIN [A-Z0-9 ]*PRIVATE KEY-----|MII[EBJ][A-Za-z0-9+/=]{20,})'

set +e
hits=$(git grep -n -E "$PATTERN" -- .)
rc=$?
set -e
if [ "$rc" -eq 0 ]; then
  printf '%s\n' "error: secret-scanner trigger pattern(s) found in tracked files:" >&2
  printf '%s\n' "$hits" >&2
  printf '%s\n' "hint: use clearly synthetic non-vendor prefixes (e.g. tok_test_...) or assemble PEM headers dynamically at runtime." >&2
  exit 1
elif [ "$rc" -ne 1 ]; then
  printf '%s\n' "error: git grep failed with exit code $rc" >&2
  exit "$rc"
fi

printf '%s\n' "secret hygiene check passed (0 matches)"
