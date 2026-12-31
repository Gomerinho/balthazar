#!/usr/bin/env bash
# Checks the Python sidecars: ruff, check-code, and ty against the pins their images install. ruff also reads
# check-repo, and shellcheck every shell script, since the tools are here.
#
#   check.sh        report
#   check.sh fix    apply the safe fixes of ruff, and format
set -euo pipefail
cd "$(dirname "$0")"

TY=1.5.0
RUFF=0.17.8
SHELLCHECK=0.11.0.1
PYTHON=3.12 # the images'

command -v uv >/dev/null || {
  echo "✗ uv is missing: make check needs it for the sidecars (https://docs.astral.sh/uv/)" >&2
  exit 1
}

# env NAME REQUIREMENTS...: create it once, then install what changed.
env_() {
  local dir=".venv/$1" file args=()
  shift
  for file in "$@"; do args+=(-r "$file"); done
  [ -x "$dir/bin/python" ] || uv venv -q --python "$PYTHON" "$dir"
  uv pip install -q --python "$dir" "ty==$TY" "ruff==$RUFF" "shellcheck-py==$SHELLCHECK" "${args[@]}"
}

# Revolut (`python` target) shares the Chromium environment: it holds all it imports.
env_ chromium base/requirements.txt base/requirements-chromium.txt ./*-auth/requirements.txt
bin="$PWD/.venv/chromium/bin"
python=(. check-code ../check-repo ../scripts/verify-scenario ../scripts/verify-gate)

if [ "${1:-}" = fix ]; then
  "$bin/ruff" check --quiet --config ruff.toml --fix "${python[@]}" || true # what is left, check reports
  "$bin/ruff" format --quiet --config ruff.toml "${python[@]}"
  exit
fi

failed=0
"$bin/ruff" check --quiet --config ruff.toml --output-format concise "${python[@]}" || failed=1
"$bin/ruff" format --quiet --config ruff.toml --check "${python[@]}" ||
  { echo "✗ the Python code is not formatted: make fix" >&2; failed=1; }
"$bin/python" check-code || failed=1

# By their first line: most have no extension.
mapfile -t scripts < <(cd .. && git grep -lIE --untracked '^#!.*\b(ba)?sh$')
(cd .. && "$bin/shellcheck" -S style "${scripts[@]}") || failed=1

for dir in base replay *-auth; do
  (cd "$dir" && "$bin/ty" check --no-progress --error-on-warning --output-format concise \
    --python "../.venv/chromium" --python-version "$PYTHON" --extra-search-path .. --extra-search-path ../base .) ||
    { echo "✗ services/$dir" >&2; failed=1; }
done
exit "$failed"
