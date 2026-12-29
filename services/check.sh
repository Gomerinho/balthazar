#!/usr/bin/env bash
# Type checks the Python sidecars with ty, against the pins their images install.
# One run per folder (each has its own main.py), two environments: the Camoufox
# target pins an older Playwright than the Chromium one.
set -euo pipefail
cd "$(dirname "$0")"

TY=1.5.0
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
  uv pip install -q --python "$dir" "ty==$TY" "${args[@]}"
}

# Amex and Revolut (`python` target) share the Chromium environment: it holds all they import.
env_ chromium base/requirements.txt base/requirements-chromium.txt ./*-auth/requirements.txt
env_ camoufox base/requirements.txt base/targets/camoufox/requirements.txt

failed=0
for dir in base *-auth; do
  env=chromium
  if [ "$dir" = base ] || grep -q '^ARG SIDECAR_BASE=picsou-sidecar-camoufox$' "$dir/Dockerfile"; then
    env=camoufox
  fi
  (cd "$dir" && "../.venv/$env/bin/ty" check --no-progress --error-on-warning --output-format concise \
    --python "../.venv/$env" --python-version "$PYTHON" --extra-search-path ../base .) ||
    { echo "✗ services/$dir" >&2; failed=1; }
done
exit "$failed"
