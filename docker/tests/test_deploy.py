import json
import os
import subprocess
from pathlib import Path

import pytest


REPO = Path(__file__).resolve().parents[2]
SCRIPT = REPO / "docker" / "deploy.sh"


@pytest.fixture
def fake_tools(tmp_path):
    bindir = tmp_path / "bin"
    bindir.mkdir()
    log = tmp_path / "commands.log"
    docker = bindir / "docker"
    docker.write_text(r'''#!/usr/bin/env bash
{ printf 'docker'; printf ' <%s>' "$@"; printf '\n'; } >> "$MOCK_LOG"
args="$*"
if [[ "$args" == *" ps -aq app"* ]]; then [[ -n "${MOCK_NO_APP:-}" ]] || echo old-app-container; exit 0; fi
if [[ "$args" == *" ps -aq proxy"* ]]; then printf '%s\n' "${MOCK_PROXY_CONTAINER:-}"; exit 0; fi
if [[ "$args" == *" ps -q --status running proxy"* ]]; then
  [[ "${MOCK_PROXY_RUNNING:-true}" == true ]] && printf '%s\n' "${MOCK_PROXY_CONTAINER:-}"
  exit 0
fi
if [[ "$args" == *" ps -q --status running --status restarting app"* ]]; then [[ -n "${MOCK_NO_APP:-}" ]] || echo old-app-container; exit 0; fi
if [[ "$args" == *" ps -q app"* ]]; then [[ -n "${MOCK_CUTOVER_NO_APP:-}" ]] || echo new-app-container; exit 0; fi
if [[ "$1" == inspect ]]; then
  [[ "$args" == *"State.Running"* ]] && { printf '%s %s\n' "${MOCK_APP_RUNNING:-true}" "${MOCK_APP_IMAGE:-sha256:$(printf '%064d' 1)}"; exit 0; }
  [[ "${!#}" == old-app-container ]] && { printf 'sha256:%064d\n' 7; exit 0; }
  exit 1
fi
if [[ "$args" == *"exec -T proxy wget -qO- http://127.0.0.1:2019/config/"* ]]; then
  [[ "${MOCK_FAIL:-}" == proxy_config ]] && exit 19
  if [[ -v MOCK_PROXY_CONFIG ]]; then
    printf '%s\n' "$MOCK_PROXY_CONFIG"
  else
    printf '%s\n' '{"apps":{"http":{"servers":{"srv0":{"routes":[{"handle":[{"handler":"reverse_proxy","upstreams":[{"dial":"app-tls:8080"}]}]}]}}}}}'
  fi
  exit 0
fi
if [[ "$args" == *"du -ck"* ]]; then echo "${MOCK_DB_SIZE_KIB:-1024}"; exit 0; fi
if [[ "$args" == *"tar -cf -"* ]]; then
  [[ "${MOCK_FAIL:-}" == backup ]] && exit 19
  tar -cf - -C "$(dirname "$MOCK_LOG")" commands.log
  exit 0
fi
if [[ "$args" == *"/tmp/rehearsal"* ]]; then
  printf 'migration-target <copy> <rehearsal>\n' >> "$MOCK_LOG"
  [[ "${MOCK_INTERRUPT:-}" == rehearsal ]] && { kill -TERM "$PPID"; exit 0; }
  [[ "${MOCK_FAIL:-}" == candidate ]] && exit 19
  exit 0
fi
if [[ "$args" == "image inspect sha256:"* && "$args" != *"--format"* && -n "${MOCK_ID_UNRUNNABLE:-}" ]]; then exit 1; fi
if [[ "$args" == *"pg_isready"* ]]; then
  file="$MOCK_LOG.ready"; n=0; [[ -f "$file" ]] && read -r n < "$file"
  n=$((n + 1)); printf '%s\n' "$n" > "$file"
  (( n >= ${MOCK_READY_AFTER:-1} )) || exit 1
fi
if [[ "$args" == *"image inspect"* ]]; then printf 'sha256:%064d\n' 1; fi
if [[ "$args" == *"--entrypoint picsou"* ]]; then
  op=${!#}
  printf 'migration-target <live> <%s>\n' "$op" >> "$MOCK_LOG"
  [[ "${MOCK_FAIL:-}" == live && $op == migrate ]] && exit 19
  [[ "${MOCK_FAIL:-}" == verify && $op == verify ]] && exit 19
fi
if [[ "$args" == *" --no-deps data-permissions" && "${MOCK_FAIL:-}" == data_permissions ]]; then exit 19; fi
if [[ "$args" == *" up "* && "$args" == *" app"* ]]; then
  [[ "$args" == *"--pull never"* && "$args" == *"--no-build"* ]] || exit 21
  override=; prev=
  for arg in "$@"; do [[ $prev == -f ]] && override=$arg; prev=$arg; done
  [[ -f "$override" ]] && cp "$override" "$MOCK_LOG.cutover-override"
fi
if [[ "$args" == *" up "* && "$args" == *" proxy"* ]]; then
  [[ "${MOCK_FAIL:-}" == proxy ]] && exit 19
  [[ "$args" == *"--wait"* && "${MOCK_FAIL:-}" == proxy_wait ]] && exit 19
fi
exit 0
''')
    docker.chmod(0o755)
    curl = bindir / "curl"
    curl.write_text(r'''#!/usr/bin/env bash
{ printf 'curl'; printf ' <%s>' "$@"; printf '\\n'; } >> "$MOCK_LOG"
printf '%s\n' "${MOCK_HTTP_STATUS:-401}"
''')
    curl.chmod(0o755)
    sleep = bindir / "sleep"
    sleep.write_text("#!/usr/bin/env bash\nexit 0\n")
    sleep.chmod(0o755)
    return bindir, log


def run_deploy(fake_tools, tmp_path, *extra, fail=None, status="401", image="ghcr.io/picsou:stable",
               leading=(), **extra_env):
    bindir, log = fake_tools
    backup = tmp_path / "backups"
    backup.mkdir(mode=0o700, exist_ok=True)
    backup.chmod(0o700)
    env = os.environ.copy()
    env.update(PATH=f"{bindir}:{env['PATH']}", MOCK_LOG=str(log), MOCK_HTTP_STATUS=status)
    if fail:
        env["MOCK_FAIL"] = fail
    env.update(extra_env)
    result = subprocess.run(
        ["bash", str(SCRIPT), *leading, image, "https://picsou.example", str(backup), *extra],
        text=True,
        capture_output=True,
        env=env,
        timeout=15,
    )
    lines = log.read_text().splitlines() if log.exists() else []
    return result, lines, backup


def test_candidate_and_live_migrations_precede_pinned_app_cutover(fake_tools, tmp_path):
    result, commands, _ = run_deploy(fake_tools, tmp_path, "--profile", "tls")
    assert result.returncode == 0, f"{result.stderr}\\n{commands}"
    cli_indices = [i for i, line in enumerate(commands) if "<--entrypoint> <picsou>" in line]
    targets = [line for line in commands if line.startswith("migration-target")]
    recreate = next(i for i, line in enumerate(commands) if "<up>" in line and "<app>" in line)
    assert targets == ["migration-target <copy> <rehearsal>", "migration-target <live> <migrate>",
                       "migration-target <live> <verify>"]
    assert cli_indices[-1] < recreate
    stop = next(i for i, line in enumerate(commands) if "<stop> <app>" in line)
    dump = next(i for i, line in enumerate(commands) if "tar -cf -" in line)
    assert stop < dump < cli_indices[0]
    assert any("<image> <inspect>" in line for line in commands)
    assert "--profile" in "\\n".join(commands)
    assert any("/api/auth/me" in line for line in commands)


@pytest.mark.parametrize("flags", [("--profile", "tls"), ()], ids=["cli-profile", "env-profile"])
def test_running_tls_proxy_is_recreated_after_app_cutover_before_probe(fake_tools, tmp_path, flags):
    result, commands, _ = run_deploy(
        fake_tools, tmp_path, *flags, MOCK_PROXY_CONTAINER="old-proxy-container",
        COMPOSE_PROFILES="" if flags else "tls",
    )
    assert result.returncode == 0, result.stderr
    app_check = next(i for i, line in enumerate(commands) if "State.Running" in line)
    proxy_recreate = next(i for i, line in enumerate(commands) if "<up>" in line and "<proxy>" in line)
    probe = next(i for i, line in enumerate(commands) if line.startswith("curl"))
    config_query = next(i for i, line in enumerate(commands) if "2019/config/" in line)
    assert app_check < proxy_recreate < config_query < probe
    assert "Deployment verified" in result.stdout
    assert "<--force-recreate>" in commands[proxy_recreate]
    assert "<--no-deps>" in commands[proxy_recreate]
    assert "<--wait> <--wait-timeout> <60>" in commands[proxy_recreate]
    assert "<app>" not in commands[proxy_recreate]


@pytest.mark.parametrize(
    "flags, compose_profiles",
    [
        ((), ""),
        (("--profile", "tls"), ""),
        ((), "tls"),
    ],
    ids=["no-profile", "cli-profile", "env-profile"],
)
def test_stopped_tls_proxy_is_not_started(fake_tools, tmp_path, flags, compose_profiles):
    result, commands, _ = run_deploy(
        fake_tools, tmp_path, *flags, MOCK_PROXY_CONTAINER="stopped-proxy-container",
        MOCK_PROXY_RUNNING="false", COMPOSE_PROFILES=compose_profiles,
    )
    assert result.returncode == 0, result.stderr
    assert any("<up>" in line and "<app>" in line for line in commands)
    assert any(line.startswith("curl") for line in commands)
    assert not any("<up>" in line and "<proxy>" in line for line in commands)
    assert not any("2019/config/" in line for line in commands)


def test_absent_tls_proxy_is_not_started(fake_tools, tmp_path):
    result, commands, _ = run_deploy(fake_tools, tmp_path)
    assert result.returncode == 0, result.stderr
    assert not any("<up>" in line and "<proxy>" in line for line in commands)
    assert not any("2019/config/" in line for line in commands)


@pytest.mark.parametrize("dial_groups, ok", [
    ([["app-tls:8080"]], True),
    ([["APP-TLS:8080"]], True),
    ([["app-tls:8080", "other-service:9090"]], True),
    ([["app:8080"]], False),
    ([["app-tls:8080", "app:8080"]], False),
    ([["app-tls:8080", "APP:8080"]], False),
    ([["app-tls:8080"], ["app:8080"]], False),
    ([["app-tls:8080", "app:9090"]], False),
    ([["app-tls:9090"]], False),
    ([["app-tls:8080", "APP-TLS:9090"]], False),
    ([["other-service:9090"]], False),
    ([[]], False),
])
def test_tls_proxy_active_upstreams_must_use_trusted_app_target(fake_tools, tmp_path, dial_groups, ok):
    config = {"apps": {"http": {"servers": {"site": {"routes": [{"handle": [{
        "handler": "subroute", "routes": [{"handle": [{
            "handler": "reverse_proxy", "upstreams": [{"dial": dial} for dial in dials],
        }]} for dials in dial_groups],
    }]}]}}}}}
    result, commands, _ = run_deploy(
        fake_tools, tmp_path, MOCK_PROXY_CONTAINER="old-proxy-container",
        MOCK_PROXY_CONFIG=json.dumps(config, indent=2),
    )
    assert result.returncode == (0 if ok else 1), result.stderr
    if ok:
        assert "Deployment verified" in result.stdout
    else:
        assert "Deployment cut over, but TLS proxy active config is invalid" in result.stderr
        assert "Caddyfile's reverse_proxy target to app-tls:8080" in result.stderr
        assert "Deployment verified" not in result.stdout
        assert not any(line.startswith("curl") for line in commands)


@pytest.mark.parametrize("config", ["not-json", "null", "{}"])
def test_tls_proxy_invalid_active_config_does_not_report_success(fake_tools, tmp_path, config):
    result, commands, _ = run_deploy(
        fake_tools, tmp_path, MOCK_PROXY_CONTAINER="old-proxy-container", MOCK_PROXY_CONFIG=config,
    )
    assert result.returncode == 1
    assert "TLS proxy active config is invalid" in result.stderr
    assert "Deployment verified" not in result.stdout
    assert not any(line.startswith("curl") for line in commands)


def test_tls_proxy_admin_api_failure_does_not_report_success(fake_tools, tmp_path):
    result, commands, _ = run_deploy(
        fake_tools, tmp_path, fail="proxy_config", MOCK_PROXY_CONTAINER="old-proxy-container",
    )
    assert result.returncode == 1
    assert "TLS proxy active config could not be read from the admin API" in result.stderr
    assert "Deployment verified" not in result.stdout
    assert not any(line.startswith("curl") for line in commands)


@pytest.mark.parametrize("failure", ["proxy", "proxy_wait"])
def test_tls_proxy_recreation_failure_does_not_report_success(fake_tools, tmp_path, failure):
    result, commands, backup = run_deploy(
        fake_tools, tmp_path, fail=failure, MOCK_PROXY_CONTAINER="old-proxy-container",
    )
    assert result.returncode != 0
    assert "TLS proxy recreation or health check failed" in result.stderr
    assert "Deployment verified" not in result.stdout
    assert not any(line.startswith("curl") for line in commands)
    assert list(backup.glob("picsou-*.tar"))
    assert not list(backup.glob(".deploy-*"))


@pytest.mark.parametrize("failure", ["backup", "candidate", "verify", "live"])
def test_preflight_or_migration_failure_never_recreates_app(fake_tools, tmp_path, failure):
    result, commands, backup = run_deploy(
        fake_tools, tmp_path, fail=failure, MOCK_PROXY_CONTAINER="old-proxy-container",
    )
    assert result.returncode != 0
    assert not any("<up>" in line and "<app>" in line for line in commands)
    assert not any("<up>" in line and "<proxy>" in line for line in commands)
    if failure in {"candidate", "verify", "live"}:
        assert list(backup.glob("picsou-*.tar"))
    restarted = any("<start> <app>" in line for line in commands)
    assert restarted == (failure in {"backup", "candidate"})


def test_probe_requires_exact_401_and_bounds_request(fake_tools, tmp_path):
    result, commands, _ = run_deploy(fake_tools, tmp_path, status="200")
    assert result.returncode != 0
    probe = next(line for line in commands if "api/auth/me" in line)
    assert "--max-time" in probe


def test_cli_is_pinned_and_does_not_use_bootstrap_entrypoint(fake_tools, tmp_path):
    result, commands, _ = run_deploy(fake_tools, tmp_path)
    assert result.returncode == 0, f"{result.stderr}\\n{commands}"
    calls = [line for line in commands if "<--entrypoint> <picsou>" in line]
    assert len(calls) == 2
    assert all("--no-deps" in line for line in calls)
    recreate = next(line for line in commands if "<up>" in line and "<app>" in line)
    assert "--no-deps" in recreate
    assert "--pull" in recreate and "<never>" in recreate and "--no-build" in recreate


def test_data_permissions_runs_with_the_candidate_image_before_the_app_is_recreated(fake_tools, tmp_path):
    result, commands, _ = run_deploy(fake_tools, tmp_path)
    assert result.returncode == 0, result.stderr
    handover = next(i for i, line in enumerate(commands) if line.endswith("<--no-deps> <data-permissions>"))
    cutover = next(i for i, line in enumerate(commands) if "<up>" in line and "<app>" in line)
    live_verify = max(i for i, line in enumerate(commands) if "<--entrypoint> <picsou>" in line)
    assert handover < live_verify < cutover
    line = commands[handover]
    assert "<run>" in line and "<--rm>" in line and "<--no-deps>" in line
    assert "<--pull> <never>" in line
    assert "override.yml" in line
    override = Path(str(tmp_path / "commands.log") + ".cutover-override").read_text()
    assert override.index("data-permissions:") < override.index("  app:")
    assert override.count(f"image: \"sha256:{'0' * 63}1\"") == 2


def test_failed_data_permissions_never_recreates_app(fake_tools, tmp_path):
    result, commands, _ = run_deploy(fake_tools, tmp_path, MOCK_FAIL="data_permissions")
    assert result.returncode != 0
    assert not _app_started(commands)


def test_local_sha256_image_is_inspected_without_pull(fake_tools, tmp_path):
    image = "sha256:" + "1" * 64
    result, commands, _ = run_deploy(fake_tools, tmp_path, image=image)
    assert result.returncode == 0, result.stderr
    assert any("<image> <inspect>" in line for line in commands)
    assert not any("<pull>" in line for line in commands)


def test_malformed_sha256_image_is_rejected_before_compose(fake_tools, tmp_path):
    bindir, log = fake_tools
    result = subprocess.run(
        ["bash", str(SCRIPT), "sha256:bad", "https://picsou.example", str(tmp_path / "backups")],
        capture_output=True,
        text=True,
        env={**os.environ, "PATH": f"{bindir}:{os.environ['PATH']}", "MOCK_LOG": str(log)},
    )
    assert result.returncode == 2
    assert not log.exists()


def test_extra_flags_precede_last_candidate_overlay(fake_tools, tmp_path):
    result, commands, _ = run_deploy(fake_tools, tmp_path, "--profile", "tls", "--ansi", "never", "-f", "/operator.yml")
    assert result.returncode == 0, result.stderr
    call = next(line for line in commands if "<--entrypoint> <picsou>" in line)
    assert call.index("<--profile>") < call.rindex("<-f>")
    assert ".deploy-" in call.rsplit("<-f>", 1)[-1]
    assert call.index("docker-compose.yml>") < call.index("</operator.yml>") < call.rindex("<-f>")


def test_interrupted_rehearsal_cleans_up_and_restarts_the_app(fake_tools, tmp_path):
    result, commands, backup = run_deploy(fake_tools, tmp_path, MOCK_INTERRUPT="rehearsal")
    assert result.returncode == 143
    assert any("<start> <app>" in line for line in commands)
    assert not list(backup.glob(".deploy-*"))


def test_backup_is_retained_and_temp_artifacts_are_removed(fake_tools, tmp_path):
    result, commands, backup = run_deploy(fake_tools, tmp_path)
    assert result.returncode == 0, f"{result.stderr}\\n{commands}"
    assert list(backup.glob("picsou-*.tar"))
    assert not list(backup.glob(".deploy-*"))
    assert backup.stat().st_mode & 0o777 == 0o700
    assert (backup / ".deploy.lock").stat().st_mode & 0o777 == 0o600
    assert list(backup.glob("picsou-*.tar"))[0].stat().st_mode & 0o777 == 0o600


@pytest.mark.parametrize("url", [
    "file:///etc/passwd", "https://user:secret-marker@picsou.example",
    "https://user@picsou.example", "https://picsou.example?token=secret-marker",
    "https://picsou.example#secret-marker", "https://picsou.example:invalid",
])
def test_invalid_probe_base_url_fails_before_any_compose_command(fake_tools, tmp_path, url):
    bindir, log = fake_tools
    backup = tmp_path / "backups"
    result = subprocess.run(
        ["bash", str(SCRIPT), "image", url, str(backup)],
        capture_output=True,
        text=True,
        env={**os.environ, "PATH": f"{bindir}:{os.environ['PATH']}", "MOCK_LOG": str(log)},
    )
    assert result.returncode != 0
    assert not log.exists()
    assert "secret-marker" not in result.stdout + result.stderr


def test_probe_disables_curlrc_credentials_and_redacts_failure_url(fake_tools, tmp_path):
    result, commands, _ = run_deploy(fake_tools, tmp_path, status="200")
    assert result.returncode != 0
    probe = next(line for line in commands if line.startswith("curl"))
    assert probe.startswith("curl <--disable>")
    assert "https://picsou.example" not in result.stdout + result.stderr


def _app_started(commands):
    return any("<up>" in line and "<app>" in line for line in commands)


@pytest.mark.parametrize("missing", ["MOCK_NO_APP"])
def test_missing_production_containers_refuse_before_backup(fake_tools, tmp_path, missing):
    result, commands, backup = run_deploy(fake_tools, tmp_path, **{missing: "1"})
    assert result.returncode != 0
    assert "COMPOSE_PROJECT_NAME" in result.stderr
    assert not any("<up>" in line for line in commands)
    assert not any("tar -cf -" in line for line in commands)
    assert not list(backup.glob("picsou-*.tar"))


def test_fresh_flag_allows_first_installation(fake_tools, tmp_path):
    result, commands, backup = run_deploy(fake_tools, tmp_path, leading=("--fresh",),
                                          MOCK_NO_APP="1", MOCK_DB_SIZE_KIB="0")
    assert result.returncode == 0, f"{result.stderr}\n{commands}"
    assert _app_started(commands)
    assert not list(backup.glob("*.previous-image"))


def test_previous_app_image_is_recorded_before_any_migration(fake_tools, tmp_path):
    result, commands, backup = run_deploy(fake_tools, tmp_path)
    assert result.returncode == 0, result.stderr
    previous = list(backup.glob("picsou-*.previous-image"))
    assert len(previous) == 1
    assert previous[0].read_text().strip() == "sha256:" + "0" * 63 + "7"
    assert previous[0].stat().st_mode & 0o777 == 0o600
    assert previous[0].name.removesuffix(".previous-image") == list(backup.glob("picsou-*.tar"))[0].stem
    assert "Previous app image: sha256:" in result.stdout
    recorded = next(i for i, line in enumerate(commands) if "<old-app-container>" in line)
    first_cli = next(i for i, line in enumerate(commands) if "<--entrypoint> <picsou>" in line)
    assert recorded < first_cli


@pytest.mark.parametrize("knob", [
    {"MOCK_CUTOVER_NO_APP": "1"},
    {"MOCK_APP_IMAGE": "sha256:" + "9" * 64},
    {"MOCK_APP_RUNNING": "false"},
])
def test_cutover_must_run_candidate_before_probe_counts(fake_tools, tmp_path, knob):
    result, commands, _ = run_deploy(fake_tools, tmp_path, MOCK_PROXY_CONTAINER="old-proxy-container", **knob)
    assert result.returncode != 0
    assert "Deployment verified" not in result.stdout
    assert not any(line.startswith("curl") for line in commands)
    assert not any("<up>" in line and "<proxy>" in line for line in commands)


def test_unrunnable_candidate_id_fails_before_backup(fake_tools, tmp_path):
    result, commands, _ = run_deploy(fake_tools, tmp_path, MOCK_ID_UNRUNNABLE="1")
    assert result.returncode != 0
    assert "local image ID" in result.stderr
    assert not any("tar -cf -" in line for line in commands)
    assert not _app_started(commands)


@pytest.mark.parametrize("free_kib, ok", [
    # 1 GiB database: 1 GiB + 256 MiB = 1310720 KiB required.
    ("1310719", False),
    ("1310720", True),
])
def test_disk_preflight_requires_a_safety_margin(fake_tools, tmp_path, free_kib, ok):
    # Pin the host side, so the result does not depend on the runner's real free space.
    bindir, _ = fake_tools
    df = bindir / "df"
    df.write_text("#!/usr/bin/env bash\necho 'Filesystem 1024-blocks Used Available Capacity Mounted'\n"
                  f"echo 'mock 99999999 0 {free_kib} 0% /mock'\n")
    df.chmod(0o755)
    result, commands, _ = run_deploy(fake_tools, tmp_path, MOCK_DB_SIZE_KIB="1048576")
    if ok:
        assert result.returncode == 0, result.stderr
        assert any("tar -cf -" in line for line in commands)
    else:
        assert result.returncode != 0
        assert "Not enough free disk space" in result.stderr
        assert "1280 MiB required" in result.stderr
        assert not any("tar -cf -" in line for line in commands)


def test_existing_shared_backup_directory_is_refused_and_left_unchanged(fake_tools, tmp_path):
    bindir, log = fake_tools
    shared = tmp_path / "shared"
    shared.mkdir()
    shared.chmod(0o755)
    result = subprocess.run(
        ["bash", str(SCRIPT), "image", "https://picsou.example", str(shared)],
        capture_output=True, text=True,
        env={**os.environ, "PATH": f"{bindir}:{os.environ['PATH']}", "MOCK_LOG": str(log)},
    )
    assert result.returncode != 0
    assert "private subdirectory" in result.stderr
    assert shared.stat().st_mode & 0o777 == 0o755
    assert not log.exists()
    assert not (shared / ".deploy.lock").exists()


def test_missing_backup_directory_is_created_private(fake_tools, tmp_path):
    bindir, log = fake_tools
    target = tmp_path / "parent" / "picsou"
    env = {**os.environ, "PATH": f"{bindir}:{os.environ['PATH']}", "MOCK_LOG": str(log)}
    result = subprocess.run(["bash", str(SCRIPT), "image", "https://picsou.example", str(target)],
                            capture_output=True, text=True, env=env, timeout=15)
    assert result.returncode == 0, result.stderr
    assert target.stat().st_mode & 0o777 == 0o700
