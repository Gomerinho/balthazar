#!/usr/bin/env bash
# Single-quoted command strings are expanded by the shell inside the container, on purpose.
# shellcheck disable=SC2016
set -Eeuo pipefail
umask 077

usage() {
    printf 'Usage: %s [--fresh] IMAGE API_BASE_URL BACKUP_DIRECTORY [extra Compose flags ...]\n' "$0" >&2
    exit 2
}

fresh=0
if [[ "${1:-}" == --fresh ]]; then
    fresh=1
    shift
fi
[[ $# -ge 3 ]] || usage
image=$1
if [[ "$image" == sha256:* && ! "$image" =~ ^sha256:[0-9a-fA-F]{64}$ ]]; then
    usage
fi
api_base=${2%/}
backup_dir=$3
shift 3
compose_flags=("$@")

[[ -n "$image" && "$image" != -* && "$image" != *[[:space:]]* ]] || usage
[[ "$api_base" =~ ^https?://[^[:space:]]+$ ]] || { echo 'Invalid API base URL.' >&2; exit 2; }
if ! API_BASE_URL_VALUE="$api_base" python3 -c 'import os, sys
from urllib.parse import urlsplit
try:
    parts = urlsplit(os.environ["API_BASE_URL_VALUE"])
    valid = (parts.scheme in ("http", "https") and bool(parts.hostname)
             and parts.username is None and parts.password is None
             and not parts.query and not parts.fragment and "%" not in parts.hostname)
    parts.port  # Reject malformed or out-of-range ports.
except ValueError:
    valid = False
sys.exit(0 if valid else 1)'; then
    echo 'API base URL must have no credentials, query, or fragment.' >&2
    exit 2
fi
[[ -n "$backup_dir" ]] || usage

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
compose_file="$script_dir/docker-compose.yml"
# Never change the mode of an existing directory: it may be shared (/var/backups, $HOME).
if [[ -e "$backup_dir" || -L "$backup_dir" ]]; then
    [[ -d "$backup_dir" ]] || { echo 'Backup path exists and is not a directory.' >&2; exit 2; }
    backup_mode=$(stat -L -c '%a' -- "$backup_dir")
    if (( 8#$backup_mode & 8#077 )); then
        printf 'Backup directory is accessible by group or others (mode %s). Pass a private subdirectory such as /var/backups/picsou; a missing one is created with mode 0700.\n' \
            "$backup_mode" >&2
        exit 2
    fi
else
    mkdir -p -- "$(dirname -- "$backup_dir")"
    mkdir -m 0700 -- "$backup_dir"
fi
backup_dir=$(cd -- "$backup_dir" && pwd)
exec 9>"$backup_dir/.deploy.lock"
flock -n 9 || { echo 'Another deployment is already running for this backup directory.' >&2; exit 1; }

work_dir=$(mktemp -d "$backup_dir/.deploy-XXXXXXXX")
backup_file=
backup_complete=0
restart_app=0
compose_base=(docker compose --project-directory "$script_dir" -f "$compose_file" "${compose_flags[@]}")
docker_compose() {
    "${compose_base[@]}" "$@"
}
# Invoked through the EXIT trap: SC2329 (shellcheck >= 0.10) / SC2317 (older runners).
# shellcheck disable=SC2317,SC2329
cleanup() {
    local status=$?
    trap - EXIT INT TERM
    # Nothing has touched the live database yet: put the previous app back in service.
    if (( restart_app )); then
        docker_compose start app >/dev/null 2>&1 || echo 'Warning: the previous app did not restart.' >&2
    fi
    if [[ -n "$backup_file" ]] && (( ! backup_complete )); then
        rm -f -- "$backup_file"
    fi
    rm -rf -- "$work_dir"
    exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

single_container() {
    [[ -n "$1" && "$1" != *[[:space:]]* ]]
}

# Bind the run to the stack being upgraded. A forgotten -p or COMPOSE_PROJECT_NAME would
# otherwise create, back up and migrate an empty database in another Compose project.
existing_app=$(docker_compose ps -aq app)
running_app=$(docker_compose ps -q --status running --status restarting app)
running_proxy=$(docker_compose ps -q --status running proxy)
if (( ! fresh )) && ! single_container "$existing_app"; then
    echo 'No existing app container in the addressed Compose project.' >&2
    echo 'Pass the production project name (-p or COMPOSE_PROJECT_NAME) and the same Compose flags,' >&2
    echo 'or put --fresh first for a first installation.' >&2
    exit 1
fi

# Resolve mutable references once, then pin every later Compose invocation.
if [[ ! "$image" =~ ^sha256:[0-9a-fA-F]{64}$ ]]; then
    docker pull "$image" >/dev/null
fi
candidate_image=$(docker image inspect --format '{{.Id}}' "$image")
[[ "$candidate_image" =~ ^sha256:[0-9a-fA-F]{64}$ ]] || {
    echo 'Could not resolve the candidate to an immutable image ID.' >&2
    exit 1
}
# The containerd image store can report an index digest that Compose cannot run.
if ! docker image inspect "$candidate_image" >/dev/null 2>&1; then
    echo 'The resolved candidate ID is not a runnable local image. Pass the local image ID (sha256:...).' >&2
    exit 1
fi

printf 'services:\n  data-permissions:\n    image: "%s"\n  app:\n    image: "%s"\n' \
    "$candidate_image" "$candidate_image" > "$work_dir/override.yml"
compose_pinned=(docker compose --project-directory "$script_dir" -f "$compose_file" "${compose_flags[@]}" -f "$work_dir/override.yml")
docker_pinned() {
    "${compose_pinned[@]}" "$@"
}
# A root shell of the candidate image on the /data volume.
data_shell() {
    docker_pinned run --pull never --rm --no-deps -T --entrypoint sh data-permissions -ceu "$1"
}

# A live WAL database cannot be copied safely: stop the app before reading its files.
# A crash-looping one is `restarting`, not `running`, and can write again at any moment.
if [[ -n "$existing_app" ]]; then
    [[ -z "$running_app" ]] || restart_app=1
    docker_compose stop app
fi

database_kib=$(data_shell 'if [ -f /data/picsou.db ]; then du -ck /data/picsou.db* | tail -n 1 | cut -f 1; else echo 0; fi')
[[ "$database_kib" =~ ^[0-9]+$ ]] || { echo 'Could not measure the database size.' >&2; exit 1; }
if (( ! fresh && database_kib == 0 )); then
    echo 'No /data/picsou.db in the addressed project volume: nothing to upgrade.' >&2
    exit 1
fi
host_free_kib=$(df -Pk -- "$backup_dir" | tail -n 1 | tr -s ' ' | cut -d ' ' -f 4)
required_kib=$(( database_kib + 262144 ))
if (( host_free_kib < required_kib )); then
    printf 'Not enough free disk space for the backup: %d MiB required, %d MiB free.\n' \
        $(( required_kib / 1024 )) $(( host_free_kib / 1024 )) >&2
    exit 1
fi

stamp=$(date -u +%Y%m%dT%H%M%SZ)
if (( database_kib > 0 )); then
    backup_file="$backup_dir/picsou-${stamp}-$$.tar"
    data_shell 'cd /data && exec tar -cf - picsou.db*' > "$backup_file"
    chmod 0600 "$backup_file"
    tar -tf "$backup_file" >/dev/null
    backup_complete=1
    printf 'Backup retained: %s\n' "$backup_file"
fi

# Record the rollback input before anything changes.
if single_container "$existing_app"; then
    previous_image=$(docker inspect --format '{{.Image}}' "$existing_app")
    previous_file="$backup_dir/picsou-${stamp}-$$.previous-image"
    printf '%s\n' "$previous_image" > "$previous_file"
    chmod 0600 "$previous_file"
    printf 'Previous app image: %s\n' "$previous_image"
fi

# Rehearse against a disposable copy, inside a container that is removed afterwards.
if (( database_kib > 0 )); then
    data_shell 'mkdir /tmp/rehearsal && cp /data/picsou.db* /tmp/rehearsal/
export DATABASE_URL=sqlite:///tmp/rehearsal/picsou.db
picsou migrate && picsou verify'
fi

# Change the live database only after the rehearsal succeeds. The app runs as uid 1000 and
# `run --no-deps` skips the data-permissions service, so hand /data over to it first.
restart_app=0
docker_pinned run --pull never --rm --no-deps data-permissions
for operation in migrate verify; do
    docker_pinned run --pull never --rm --no-deps --entrypoint picsou app "$operation"
done

docker_pinned up -d --no-deps --pull never --no-build app

# The probe URL may reach another stack: first prove this project now runs the candidate.
app_container=$(docker_pinned ps -q app)
single_container "$app_container" || { echo 'Cutover did not leave exactly one running app container.' >&2; exit 1; }
app_state=$(docker inspect --format '{{.State.Running}} {{.Image}}' "$app_container")
if [[ "$app_state" != "true $candidate_image" ]]; then
    echo 'The app container is not running the candidate image after cutover.' >&2
    exit 1
fi

# A restart reloads the Caddyfile but leaves old Compose network attachments intact.
if [[ -n "$running_proxy" ]]; then
    if ! docker_compose up -d --no-deps --force-recreate --wait --wait-timeout 60 proxy; then
        echo 'Deployment cut over, but TLS proxy recreation or health check failed (60-second wait limit).' >&2
        exit 1
    fi
    # Health only proves the admin API responds, not that app traffic uses the trusted bridge.
    if ! docker_compose exec -T proxy wget -qO- http://127.0.0.1:2019/config/ > "$work_dir/proxy-config.json"; then
        echo 'Deployment cut over, but TLS proxy active config could not be read from the admin API.' >&2
        exit 1
    fi
    if ! python3 -I - "$work_dir/proxy-config.json" <<'PYCONFIG'
import json
import sys


def upstream_dials(node):
    if isinstance(node, dict):
        if node.get("handler") == "reverse_proxy":
            for upstream in node.get("upstreams", []):
                yield upstream.get("dial", "")
        for value in node.values():
            yield from upstream_dials(value)
    elif isinstance(node, list):
        for value in node:
            yield from upstream_dials(value)


try:
    with open(sys.argv[1]) as config:
        dials = []
        for dial in upstream_dials(json.load(config)):
            host, separator, port = dial.partition(":")
            dials.append(f"{host.lower()}{separator}{port}")
    # Other sites may proxy unrelated hosts; only Picsou service names constrain this gate.
    valid = "app-tls:8080" in dials and all(
        dial == "app-tls:8080" or dial.split(":", 1)[0] not in {"app", "app-tls"}
        for dial in dials
    )
except (OSError, ValueError, TypeError, AttributeError):
    valid = False
sys.exit(0 if valid else 1)
PYCONFIG
    then
        echo "Deployment cut over, but TLS proxy active config is invalid; set the Caddyfile's reverse_proxy target to app-tls:8080 (remove other app targets)." >&2
        exit 1
    fi
fi

probe_url="$api_base/api/auth/me"
for _ in {1..20}; do
    status=$(curl --disable --silent --show-error --output /dev/null --write-out '%{http_code}' --max-time 3 "$probe_url" 2>/dev/null || true)
    [[ "$status" == 401 ]] && { echo 'Deployment verified: API returned 401.'; exit 0; }
    sleep 2
done
echo 'Deployment cut over, but the unauthenticated API probe did not return 401.' >&2
exit 1
