"""Render and package regressions for chart health checks and secrets."""

import base64
import json
import os
import shutil
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest


CHART = Path(__file__).resolve().parents[1]


class ReviewRegressionsTest(unittest.TestCase):
    def render(self, *args, chart=CHART):
        return subprocess.run(
            ["helm", "template", "picsou", str(chart), *args],
            capture_output=True, text=True,
        )

    def resources(self, *args, chart=CHART):
        result = self.render(*args, chart=chart)
        self.assertEqual(result.returncode, 0, result.stderr)
        parsed = subprocess.run(
            ["yq", "-o=json", "-I=0", ".", "-"], input=result.stdout,
            check=True, capture_output=True, text=True,
        )
        return [json.loads(line) for line in parsed.stdout.splitlines() if line != "null"]

    def test_numeric_fullnames_fail_with_an_actionable_error(self):
        for release, args in (("2picsou", []),
                              ("picsou", ["--set", "fullnameOverride=2picsou"])):
            result = subprocess.run(["helm", "template", release, str(CHART), *args],
                                    capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("fullname must start with a lowercase letter", result.stderr)
        self.resources("--set", "fullnameOverride=p2picsou")

    def test_disabled_sidecar_uses_loopback_and_preserves_explicit_override(self):
        for source in (None, "env", "extraEnv"):
            args = ["--set", "sidecars.fortuneo-auth.enabled=false"]
            if source == "env":
                args += ["--set", "app.env.FORTUNEO_AUTH_URL=https://operator.example"]
            elif source == "extraEnv":
                args += ["--set-json", 'app.extraEnv=[{"name":"FORTUNEO_AUTH_URL",'
                         '"value":"https://operator.example"}]']
            resources = self.resources(*args)
            self.assertFalse(any(r["kind"] == "Service" and
                                 r["metadata"]["name"] == "picsou-fortuneo-auth" for r in resources))
            app = next(r for r in resources if r["kind"] == "Deployment" and
                       r["metadata"]["name"] == "picsou")
            env = {e["name"]: e for e in app["spec"]["template"]["spec"]["containers"][0]["env"]}
            self.assertEqual(env["FORTUNEO_AUTH_URL"]["value"],
                             "https://operator.example" if source else "http://127.0.0.1:8001")
            self.assertEqual(env["TR_AUTH_URL"]["value"], "http://picsou-tr-auth:8001")

    def test_inline_secret_rotation_exposes_no_fingerprint_or_implicit_rollout(self):
        def pod_templates(*args):
            return {r["metadata"]["name"]: r["spec"]["template"] for r in self.resources(*args)
                    if r["kind"] == "Deployment"}

        original = pod_templates()
        for key in ("jwtSecret", "cryptoEncryptionKey", "sidecarApiKey"):
            with self.subTest(key=key):
                # Rotation is explicit: unrelated keys must never interrupt browser sessions.
                self.assertEqual(pod_templates("--set", f"secrets.{key}=synthetic-rotation"), original)
        for pod in original.values():
            self.assertNotIn("checksum/secret", pod["metadata"].get("annotations", {}))

    def test_app_replica_boundary_allows_zero_and_one_only(self):
        for count in (0, 1):
            with self.subTest(count=count):
                resources = self.resources("--set", f"app.replicaCount={count}")
                app = next(r for r in resources if r["kind"] == "Deployment"
                           and r["metadata"]["name"] == "picsou")
                self.assertEqual(app["spec"]["replicas"], count)
        result = self.render("--set", "app.replicaCount=2")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("ReadWriteOnce", result.stderr)

    def test_custom_labels_cannot_replace_app_selectors(self):
        labels = {f"app.kubernetes.io/{key}": "custom" for key in ("name", "instance", "component")}
        labels["custom-label"] = "preserved"
        resources = self.configured_resources({"app": {"podLabels": labels}})
        workload = next(r for r in resources if r["kind"] == "Deployment"
                        and r["metadata"]["name"] == "picsou")
        pod_labels = workload["spec"]["template"]["metadata"]["labels"]
        self.assertEqual(pod_labels, {"app.kubernetes.io/name": "picsou",
            "app.kubernetes.io/instance": "picsou", "app.kubernetes.io/component": "app",
            "custom-label": "preserved"})
        for key, value in workload["spec"]["selector"]["matchLabels"].items():
            self.assertEqual(pod_labels[key], value)

    def test_null_pod_labels_and_annotations_render_the_app(self):
        for source, resources in (
            ("cli", self.resources("--set", "app.podLabels=null", "--set", "app.podAnnotations=null")),
            ("values", self.configured_resources({"app": {"podLabels": None, "podAnnotations": None}})),
        ):
            with self.subTest(source=source):
                pod_meta = next(r for r in resources if r["kind"] == "Deployment"
                                and r["metadata"]["name"] == "picsou")["spec"]["template"]["metadata"]
                self.assertEqual(pod_meta["labels"], {
                    "app.kubernetes.io/name": "picsou",
                    "app.kubernetes.io/instance": "picsou",
                    "app.kubernetes.io/component": "app",
                })
                self.assertNotIn("annotations", pod_meta)

    def test_app_probes_use_the_liveness_group_and_a_five_minute_startup_budget(self):
        resources = self.resources()
        app = next(r for r in resources if r["kind"] == "Deployment" and r["metadata"]["name"] == "picsou")
        container = app["spec"]["template"]["spec"]["containers"][0]
        self.assertEqual(container["startupProbe"], {
            "httpGet": {"path": "/actuator/health/liveness", "port": "http"},
            "periodSeconds": 10, "failureThreshold": 30})
        self.assertEqual(container["readinessProbe"]["httpGet"]["path"], "/actuator/health")
        self.assertEqual(container["livenessProbe"]["httpGet"],
                         {"path": "/actuator/health/liveness", "port": "http"})
        self.assertNotIn("tcpSocket", container["livenessProbe"])
        resources = self.configured_resources({"app": {"startupProbe": {"failureThreshold": 90}}})
        app = next(r for r in resources if r["kind"] == "Deployment" and r["metadata"]["name"] == "picsou")
        self.assertEqual(app["spec"]["template"]["spec"]["containers"][0]["startupProbe"]["failureThreshold"], 90)

    def test_app_runs_as_the_image_user(self):
        resources = self.resources()
        app = next(r for r in resources if r["kind"] == "Deployment" and r["metadata"]["name"] == "picsou")
        pod = app["spec"]["template"]["spec"]["securityContext"]
        self.assertEqual(pod, {
            "runAsNonRoot": True, "runAsUser": 1000, "runAsGroup": 1000,
            "fsGroup": 1000, "fsGroupChangePolicy": "OnRootMismatch",
            "seccompProfile": {"type": "RuntimeDefault"},
        })
        app_container = app["spec"]["template"]["spec"]["containers"][0]
        self.assertEqual(app_container["securityContext"], {
            "allowPrivilegeEscalation": False, "capabilities": {"drop": ["ALL"]},
        })
    def test_app_and_health_test_pods_meet_restricted_pod_security(self):
        resources = self.resources(
            "--set", "secrets.existingSecret=picsou",
            "--set", "nativeSidecars=true",
        )
        pod_specs = {
            "app": next(
                r["spec"]["template"]["spec"] for r in resources
                if r["kind"] == "Deployment" and r["metadata"]["name"] == "picsou"
            ),
            "test-health": next(
                r["spec"] for r in resources
                if r["kind"] == "Pod" and r["metadata"]["name"] == "picsou-test-health"
            ),
        }
        for name, spec in pod_specs.items():
            with self.subTest(workload=name):
                pod_sec = spec.get("securityContext", {})
                container_sec = spec["containers"][0].get("securityContext", {})
                self.assertEqual(pod_sec.get("seccompProfile"), {"type": "RuntimeDefault"})
                self.assertIs(container_sec.get("allowPrivilegeEscalation"), False)
                self.assertEqual(container_sec.get("capabilities"), {"drop": ["ALL"]})
                self.assertTrue(
                    pod_sec.get("runAsNonRoot") is True or container_sec.get("runAsNonRoot") is True,
                    f"{name} must enforce runAsNonRoot",
                )

    def test_camoufox_sidecars_enable_share_process_namespace(self):
        resources = self.resources()
        for sidecar in ("revolut-auth", "amex-auth", "bnp-auth", "bricks-auth", "premiere-brique-auth"):
            with self.subTest(sidecar=sidecar):
                deployment = next(
                    r for r in resources
                    if r["kind"] == "Deployment" and r["metadata"]["name"] == f"picsou-{sidecar}"
                )
                self.assertIs(deployment["spec"]["template"]["spec"].get("shareProcessNamespace"), True)
        overridden = self.resources("--set", "sidecars.revolut-auth.shareProcessNamespace=false")
        revolut = next(
            r for r in overridden
            if r["kind"] == "Deployment" and r["metadata"]["name"] == "picsou-revolut-auth"
        )
        self.assertNotIn("shareProcessNamespace", revolut["spec"]["template"]["spec"])

    def test_camoufox_sidecars_get_the_memory_compose_gives_them(self):
        limits = {
            r["metadata"]["name"]: r["spec"]["template"]["spec"]["containers"][0]["resources"]["limits"]["memory"]
            for r in self.resources()
            if r["kind"] == "Deployment" and r["metadata"]["name"].endswith("-auth")
        }
        self.assertEqual(
            {name for name, memory in limits.items() if memory == "2Gi"},
            {"picsou-bnp-auth", "picsou-bricks-auth", "picsou-premiere-brique-auth"},
        )

    def test_amex_auth_mounts_an_in_memory_dev_shm_sized_like_compose(self):
        def amex(resources):
            deployment = next(
                r for r in resources
                if r["kind"] == "Deployment" and r["metadata"]["name"] == "picsou-amex-auth"
            )
            return deployment["spec"]["template"]["spec"]

        spec = amex(self.resources())
        volume = next(v for v in spec["volumes"] if v["name"] == "dev-shm")
        self.assertEqual(volume["emptyDir"], {"medium": "Memory", "sizeLimit": "512Mi"})
        mounts = {m["name"]: m["mountPath"] for m in spec["containers"][0]["volumeMounts"]}
        self.assertEqual(mounts["dev-shm"], "/dev/shm")
        self.assertEqual(mounts["data"], "/data")
        self.assertEqual({v["name"] for v in spec["volumes"]}, {"data", "dev-shm"})

        revolut = next(
            r for r in self.resources()
            if r["kind"] == "Deployment" and r["metadata"]["name"] == "picsou-revolut-auth"
        )["spec"]["template"]["spec"]
        shm = next(v for v in revolut["volumes"] if v["name"] == "dev-shm")
        self.assertEqual(shm["emptyDir"], {"medium": "Memory", "sizeLimit": "512Mi"})
        self.assertEqual(
            {m["name"]: m["mountPath"] for m in revolut["containers"][0]["volumeMounts"]}["dev-shm"], "/dev/shm"
        )

        for sidecar in ("fortuneo-auth",):
            with self.subTest(sidecar=sidecar):
                other = next(
                    r for r in self.resources()
                    if r["kind"] == "Deployment" and r["metadata"]["name"] == f"picsou-{sidecar}"
                )["spec"]["template"]["spec"]
                self.assertNotIn("dev-shm", {v["name"] for v in other.get("volumes", [])})

    def test_lbp_auth_exposes_extra_cdn_hosts_env_and_accepts_override(self):
        for resources, expected in (
            (self.resources(), ""),
            (self.configured_resources({"sidecars": {"lbp-auth": {
                "env": {"LBP_EXTRA_CDN_HOSTS": "cdn-a.example,cdn-b.example"},
            }}}), "cdn-a.example,cdn-b.example"),
        ):
            with self.subTest(expected=expected):
                lbp = next(
                    r for r in resources
                    if r["kind"] == "Deployment" and r["metadata"]["name"] == "picsou-lbp-auth"
                )
                env = {e["name"]: e for e in lbp["spec"]["template"]["spec"]["containers"][0]["env"]}
                self.assertEqual(env["LBP_EXTRA_CDN_HOSTS"], {
                    "name": "LBP_EXTRA_CDN_HOSTS", "value": expected,
                })

    def test_long_release_names_are_distinct_and_short_names_stay_stable(self):
        names = []
        for release in ("a" * 40 + "1", "a" * 40 + "2", "short"):
            result = subprocess.run(["helm", "template", release, str(CHART)],
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            parsed = subprocess.run(["yq", "-o=json", "-I=0", ".", "-"], input=result.stdout,
                                    check=True, capture_output=True, text=True)
            resources = [json.loads(line) for line in parsed.stdout.splitlines() if line != "null"]
            app = next(r for r in resources if r["kind"] == "Deployment"
                       and r["spec"]["template"]["spec"]["containers"][0]["name"] == "app")
            names.append(app["metadata"]["name"])
            for r in resources:
                self.assertLessEqual(len(r["metadata"]["name"]), 63)
        self.assertNotEqual(names[0], names[1])
        self.assertEqual(len(names[0]), 40)
        self.assertTrue(names[0].startswith("a" * 33 + "-"))
        self.assertEqual(names[2], "short-picsou")

    def test_packaged_chart_keeps_executable_health_hook_and_excludes_local_tests(self):
        with tempfile.TemporaryDirectory() as tmp:
            subprocess.run(["helm", "package", str(CHART), "--destination", tmp],
                           check=True, capture_output=True, text=True)
            package = next(Path(tmp).glob("*.tgz"))
            with tarfile.open(package) as archive:
                names = archive.getnames()
            self.assertIn("picsou/templates/tests/test-health.yaml", names)
            self.assertFalse(any(name.startswith(("picsou/tests/", "picsou/ci/")) for name in names))
            pod = next(r for r in self.resources(chart=package) if r["kind"] == "Pod")
            self.assertEqual(pod["metadata"]["annotations"]["helm.sh/hook"], "test")
            self.assertIn("http://picsou:8080/actuator/health", pod["spec"]["containers"][0]["command"])

    def configured_resources(self, values):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "values.json"
            path.write_text(json.dumps(values))
            return self.resources("-f", str(path))

    def test_null_and_empty_inline_secrets_use_generated_or_absent_defaults(self):
        keys = {"sidecarApiKey": "sidecar-api-key", "jwtSecret": "jwt-secret", "cryptoEncryptionKey": "crypto-encryption-key"}
        for empty in ("null", '\"\"'):
            with self.subTest(value=empty):
                args = [arg for key in keys for arg in
                        ("--set-json", f"secrets.{key}={empty}")]
                secret = next(r for r in self.resources(*args) if r["kind"] == "Secret")
                for key in ("sidecar-api-key",):
                    value = base64.b64decode(secret["data"][key])
                    self.assertTrue(value)
                    self.assertNotEqual(value, b"<nil>")
                self.assertNotIn("jwt-secret", secret["data"])
                self.assertNotIn("crypto-encryption-key", secret["data"])

    def test_null_and_empty_inline_secrets_preserve_stored_keys(self):
        keys = {"sidecarApiKey": "sidecar-api-key", "jwtSecret": "jwt-secret", "cryptoEncryptionKey": "crypto-encryption-key"}
        stored = {key: base64.b64encode(f"stored-{key}".encode()).decode()
                  for key in keys.values()}
        with tempfile.TemporaryDirectory() as tmp:
            chart = Path(tmp) / "picsou"
            shutil.copytree(CHART, chart)
            template = chart / "templates/secret.yaml"
            # helm template has no cluster lookup; inject only its synthetic response.
            template.write_text(template.read_text().replace(
                '(lookup "v1" "Secret" .Release.Namespace $name).data',
                '(' + json.dumps(json.dumps(stored)) + ' | fromJson)'))
            for empty in ("null", '\"\"'):
                with self.subTest(value=empty):
                    args = [arg for key in keys for arg in
                            ("--set-json", f"secrets.{key}={empty}")]
                    secret = next(r for r in self.resources(*args, chart=chart)
                                  if r["kind"] == "Secret")
                    self.assertEqual(secret["data"], stored)

    def test_enable_banking_key_is_group_readable_by_the_app(self):
        resources = self.resources("--set", "app.enableBanking.existingSecret=eb")
        pod = next(r for r in resources if r["kind"] == "Deployment"
                   and r["metadata"]["name"] == "picsou")["spec"]["template"]["spec"]
        volume = next(v for v in pod["volumes"] if v["name"] == "enablebanking")
        self.assertEqual(volume["secret"]["defaultMode"], 0o440)
        self.assertEqual(pod["securityContext"]["fsGroup"], 1000)

    def test_enable_banking_key_reaches_the_app(self):
        resources = self.resources("--set", "app.enableBanking.existingSecret=eb",
                                   "--set", "app.enableBanking.key=custom.pem")
        pod = next(r for r in resources if r["kind"] == "Deployment"
                   and r["metadata"]["name"] == "picsou")["spec"]["template"]["spec"]
        app = pod["containers"][0]
        volume = next(v for v in pod["volumes"] if v["name"] == "enablebanking")
        self.assertEqual(volume["secret"]["secretName"], "eb")
        self.assertEqual(volume["secret"]["items"], [{"key": "custom.pem", "path": "custom.pem"}])
        mount = next(m for m in app["volumeMounts"] if m["name"] == "enablebanking")
        self.assertEqual(mount["mountPath"], "/run/secrets/enablebanking")
        self.assertIs(mount["readOnly"], True)
        env = {entry["name"]: entry.get("value") for entry in app["env"]}
        self.assertEqual(env["ENABLEBANKING_PRIVATE_KEY_PATH"],
                         mount["mountPath"] + "/" + volume["secret"]["items"][0]["path"])

    def test_enable_banking_key_without_fs_group_fails_to_render(self):
        result = self.render("--set", "app.enableBanking.existingSecret=eb",
                             "--set", "app.podSecurityContext.fsGroup=null")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("requires app.podSecurityContext.fsGroup", result.stderr)
        self.resources("--set", "app.podSecurityContext.fsGroup=null")
        resources = self.resources("--set", "app.enableBanking.existingSecret=eb",
                                   "--set", "app.podSecurityContext.fsGroup=0")
        pod = next(r for r in resources if r["kind"] == "Deployment"
                   and r["metadata"]["name"] == "picsou")["spec"]["template"]["spec"]
        self.assertEqual(pod["securityContext"]["fsGroup"], 0)

    def test_operator_environment_replaces_all_app_defaults_by_name(self):
        resources = self.resources("--set", "app.enableBanking.existingSecret=eb")
        original = next(r for r in resources if r["kind"] == "Deployment"
                        and r["metadata"]["name"] == "picsou")
        defaults = original["spec"]["template"]["spec"]["containers"][0]["env"]
        self.assertTrue({"JWT_SECRET", "TR_AUTH_URL", "ENABLEBANKING_PRIVATE_KEY_PATH"}
                        <= {entry["name"] for entry in defaults})
        for source in ("env", "extraEnv"):
            with self.subTest(source=source):
                if source == "env":
                    overrides = {entry["name"]: "synthetic-override" for entry in defaults}
                else:
                    overrides = [{"name": entry["name"], "valueFrom": {"secretKeyRef": {
                        "name": "operator-secret", "key": entry["name"]}}} for entry in defaults]
                resources = self.resources("--set", "app.enableBanking.existingSecret=eb",
                                           "--set-json", f"app.{source}=" + json.dumps(overrides))
                app = next(r for r in resources if r["kind"] == "Deployment"
                           and r["metadata"]["name"] == "picsou")
                env = app["spec"]["template"]["spec"]["containers"][0]["env"]
                self.assertEqual(len(env), len(defaults))
                self.assertEqual(len({entry["name"] for entry in env}), len(env))
                for entry in env:
                    if source == "env":
                        self.assertEqual(entry["value"], "synthetic-override")
                        self.assertNotIn("valueFrom", entry)
                    else:
                        self.assertIn(entry, overrides)

    def test_extra_env_wins_over_env_in_the_app(self):
        resources = self.resources("--set-json", 'app.env={"JWT_SECRET":"map-value"}',
                                   "--set-json", 'app.extraEnv=[{"name":"JWT_SECRET",'
                                   '"value":"extra-value"}]')
        pod = next(r for r in resources if r["kind"] == "Deployment"
                   and r["metadata"]["name"] == "picsou")["spec"]["template"]["spec"]
        entries = [e for e in pod["containers"][0]["env"] if e["name"] == "JWT_SECRET"]
        self.assertEqual(entries, [{"name": "JWT_SECRET", "value": "extra-value"}])

    def test_duplicate_extra_env_names_fail_with_an_actionable_message(self):
        result = self.render("--set-json", 'app.extraEnv=[{"name":"JWT_SECRET","value":"a"},'
                             '{"name":"JWT_SECRET","value":"b"}]')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("app.extraEnv contains duplicate name JWT_SECRET", result.stderr)

    def test_numeric_inline_secrets_render_as_strings(self):
        keys = {"sidecarApiKey": "sidecar-api-key", "jwtSecret": "jwt-secret", "cryptoEncryptionKey": "crypto-encryption-key"}
        for value in ("12345678", "0", "false"):
            with self.subTest(value=value):
                resources = self.resources(*[arg for key in keys for arg in
                                             ("--set", f"secrets.{key}={value}")])
                rendered = next(r for r in resources if r["kind"] == "Secret")
                for key in keys.values():
                    self.assertEqual(base64.b64decode(rendered["data"][key]), value.encode())
                with tempfile.TemporaryDirectory() as tmp:
                    chart = Path(tmp) / "picsou"
                    shutil.copytree(CHART, chart)
                    # Simulate the installed Secret.
                    stored = '(' + json.dumps(json.dumps(rendered["data"])) + ' | fromJson)'
                    template = chart / "templates/secret.yaml"
                    template.write_text(template.read_text().replace(
                        '(lookup "v1" "Secret" .Release.Namespace $name).data', stored))
                    args = [arg for key in keys for arg in
                            ("--set", f"secrets.{key}={value}")]
                    for upgrade in ((), ("--is-upgrade",)):
                        with self.subTest(upgrade=bool(upgrade)):
                            resources = self.resources(*args, *upgrade, chart=chart)
                            existing = next(r for r in resources if r["kind"] == "Secret")
                            self.assertEqual(existing["data"], rendered["data"])

        # Unlike --set integers, file numbers become floats in Helm. Never encode
        # a scientific-notation password or silently repair already-rounded digits.
        with tempfile.TemporaryDirectory() as tmp:
            values = Path(tmp) / "values.yaml"
            for key, secret_key in keys.items():
                with self.subTest(values_file_key=key):
                    values.write_text(f"secrets:\n  {key}: 12345678\n")
                    result = self.render("-f", str(values))
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("quote the value", result.stderr)
                    values.write_text(f'secrets:\n  {key}: "12345678"\n')
                    resources = self.resources("-f", str(values))
                    rendered = next(r for r in resources if r["kind"] == "Secret")
                    self.assertEqual(base64.b64decode(rendered["data"][secret_key]), b"12345678")

    def test_env_from_preserves_the_generated_database_url(self):
        source = [{"secretRef": {"name": "app-options"}}]
        resources = self.configured_resources({"app": {"envFrom": source}})
        workload = next(r for r in resources if r["kind"] == "Deployment"
                        and r["metadata"]["name"] == "picsou")
        container = workload["spec"]["template"]["spec"]["containers"][0]
        self.assertEqual(container["envFrom"], source)
        env = {entry["name"]: entry for entry in container["env"]}
        self.assertEqual(env["DATABASE_URL"]["value"], "sqlite:///data/picsou.db")

    def test_health_test_inherits_registry_and_scheduling_settings(self):
        scheduling = {"nodeSelector": {"kubernetes.io/arch": "amd64"},
                      "tolerations": [{"key": "private", "operator": "Exists"}],
                      "affinity": {"nodeAffinity": {"preferredDuringSchedulingIgnoredDuringExecution": [
                          {"weight": 1, "preference": {"matchExpressions": [
                              {"key": "zone", "operator": "In", "values": ["database"]}]}}]}}}
        resources = self.configured_resources({"app": scheduling,
            "global": {"imagePullSecrets": [{"name": "mirror-key"}]},
            "tests": {"image": {"repository": "mirror.example/busybox", "tag": "1.37.0",
                                "pullPolicy": "Always"}}})
        pod = next(r["spec"] for r in resources if r["kind"] == "Pod")
        self.assertEqual(pod["imagePullSecrets"], [{"name": "mirror-key"}])
        for key, value in scheduling.items():
            self.assertEqual(pod[key], value)
        self.assertEqual(pod["containers"][0]["image"], "mirror.example/busybox:1.37.0")
        self.assertEqual(pod["containers"][0]["imagePullPolicy"], "Always")

if __name__ == "__main__":
    unittest.main()
