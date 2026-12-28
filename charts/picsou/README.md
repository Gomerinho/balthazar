# Picsou Helm chart

Deploys Picsou on Kubernetes: the app (frontend and backend in one image, with its
embedded SQLite database) and the bank and broker sidecars. It is the
Kubernetes counterpart of `docker/docker-compose.yml` and uses the same images.

> Picsou holds balances, transactions and bank session tokens. Keep it on a
> private cluster, behind an internal hostname or a VPN. See the
> [disclaimer](../../README.md#disclaimer).

## Install

The chart is published on GHCR next to the images, in two channels:

| Channel | Published on | Version | Images |
|---|---|---|---|
| Releases | every version tag | the release, e.g. `1.2.0` | that release |
| main | every push to `main` | a pre-release, e.g. `1.1.1-main.20261031194505.g0f499ca` | that commit (`sha-0f499ca`) |

```bash
# Latest release
helm install picsou oci://ghcr.io/cloeille/charts/picsou -n picsou --create-namespace -f values.yaml
# A given release
helm install picsou oci://ghcr.io/cloeille/charts/picsou --version 1.2.0 -n picsou --create-namespace -f values.yaml
# Latest build of main
helm install picsou oci://ghcr.io/cloeille/charts/picsou --devel -n picsou --create-namespace -f values.yaml
```

Pre-releases are ignored unless asked for (`--devel`, or a version constraint
that allows them), so the main channel never replaces a release by accident.
Main versions bump the patch of the highest valid tagged version core, including
prerelease tags (for example, `1.3.0-rc.1` leads to `1.3.1-main.…`). This keeps
new main builds above published release candidates.
With Argo CD, `targetRevision: "1.*"` follows releases and `">=0.0.0-0"` follows
main. A chart published from main pins the images of its own commit rather than
`nightly`, so a given chart version always deploys the same code. The `nightly` images
move only when a maintainer publishes one, so this channel is ahead of them.

A typical `values.yaml`:

```yaml
ingress:
  enabled: true
  className: nginx
  annotations:
    cert-manager.io/cluster-issuer: internal-ca
  hosts:
    - host: picsou.example.com
      paths:
        - path: /
          pathType: Prefix
  tls:
    - secretName: picsou-tls
      hosts:
        - picsou.example.com
```

From a checkout of the repository, the chart describes `main` and runs the
`nightly` images, which can be older than your checkout (set `global.imageTag` to the
`sha-<short>` of a commit to match it):

```bash
helm install picsou ./charts/picsou -n picsou --create-namespace \
  --set ingress.enabled=true \
  --set ingress.hosts[0].host=picsou.example.com \
  --set ingress.hosts[0].paths[0].path=/ \
  --set ingress.hosts[0].paths[0].pathType=Prefix \
  --set ingress.tls[0].secretName=picsou-tls \
  --set ingress.tls[0].hosts[0]=picsou.example.com
```

Then open `https://picsou.example.com` and run the setup wizard. Without an
Ingress, `kubectl port-forward svc/picsou 8080:8080` and http://localhost:8080
work for a trial, but not for bank sync (see below).

Every image tag defaults to the chart's `appVersion`; `global.imageTag`
overrides them all.

## HTTPS

TLS terminates on your Ingress or Gateway; the chart ships no TLS proxy. Any
certificate source works: cert-manager with Let's Encrypt (HTTP-01 or DNS-01),
an internal CA, a wildcard Secret.

- **Bank sync needs HTTPS.** Enable Banking rejects plain-HTTP callback URLs.
  Enable Banking never calls that URL itself (the redirect happens in the user's
  browser), so a certificate from an internal CA your devices trust is enough,
  and the hostname does not need to be reachable from the internet.
- **The controller must send `X-Forwarded-Proto: https`.** ingress-nginx,
  Traefik, HAProxy and the common Gateway implementations do by default.
  Without it the backend treats same-origin HTTPS requests as cross-origin and
  login and the wizard's Origins step fail with 403.
- **Open the wizard on the final `https://` address.** It stores the Enable
  Banking callback URL, the allowed origins and the secure cookie flag derived
  from the address it is opened on, and these database values win over the
  environment afterwards ([README step 3f](../../README.md#3f-adding-https-to-an-install-that-is-already-set-up)
  explains how to fix them).
- **`HSTS_ENABLED`** (`app.env.HSTS_ENABLED: "true"`) only with a certificate
  every browser that opens Picsou trusts.
- **Client addresses: `PICSOU_PROXY_IP`.** The app takes the client address from
  `X-Forwarded-For` only when the request comes from that one exact IPv4 address
  ([trusted proxy ADR](../../docs/decisions/2026-10-31-trusted-proxy-client-address.md)).
  Ingress controllers usually run several pods whose addresses change, so the
  chart leaves it unset: the app then sees the controller pod's address, and
  per-address limits such as the login limit apply per controller pod. Set it
  with `app.env.PICSOU_PROXY_IP` only when the controller reaches Picsou from a
  single stable address. HTTPS detection does not depend on it.

With `ingress.enabled=true`, an empty or null `ingress.hosts` list routes requests
to the app through the Ingress default backend. A nonempty list uses its configured
host and path rules.

For the Gateway API, set `httpRoute.enabled=true` and `httpRoute.parentRefs`
instead of the Ingress.

## Secrets

| Key in the Secret | Variable | When absent |
|---|---|---|
| `sidecar-api-key` | `APP_SIDECAR_API_KEY` (app and every sidecar) | generated by the chart |
| `jwt-secret` | `JWT_SECRET` | generated by the app on first boot, kept on the `/data` volume |
| `crypto-encryption-key` | `CRYPTO_ENCRYPTION_KEY` | generated by the app on first boot, kept on the `/data` volume |
| `sso-client-secret` | `SSO_CLIENT_SECRET` | optional: SSO runs as a public client (PKCE only) |

By default the chart creates the Secret, keeps its values across upgrades
(`lookup`) and does not delete it on uninstall. **With Argo CD or any tool that
renders the chart with `helm template`, set `secrets.existingSecret`**: `lookup`
returns nothing there and the generated values would change on every sync.
Null or empty inline secret values preserve the stored key. When no key is stored,
the chart generates required keys and leaves optional app keys absent.
Quote numeric inline secrets in values files (for example,
`sidecarApiKey: "12345678"`). Floating-point values fail rendering because
Helm can stringify them in scientific notation or round their digits.
Integer `--set` values remain supported; use `--set-string` to preserve leading zeros.

Secret changes require an explicit rollout, whether supplied inline or through
`secrets.existingSecret`, External Secrets or Sealed Secrets. The chart deliberately
publishes no secret-derived pod checksum: even a hash can reveal a weak password
through offline guessing. Rotating app-only keys must not restart browser sidecars
and interrupt login sessions. For JWT changes, restart only
the app after updating the Secret. After rotating the sidecar API key, restart the
app and all enabled sidecars together so they load the same key. For a release
named `picsou` in namespace `picsou`, choose the matching rollout:

```bash
# JWT rotation: app only
kubectl -n picsou rollout restart deployment -l app.kubernetes.io/instance=picsou,app.kubernetes.io/component=app
# Sidecar API key rotation: app and all sidecars
kubectl -n picsou rollout restart deployment -l app.kubernetes.io/instance=picsou
```

Coordinate the rollout with a maintenance window; authentication can fail while
pods use different keys. Never rotate the encryption key without a data migration.

**New installs only:** generate the keys once and keep a secure copy.

```bash
kubectl -n picsou create secret generic picsou-secrets \
  --from-literal=sidecar-api-key="$(openssl rand -base64 32)" \
  --from-literal=jwt-secret="$(openssl rand -base64 48)" \
  --from-literal=crypto-encryption-key="$(openssl rand -base64 32)"
```

**Existing installs moving to `secrets.existingSecret` (including Argo CD):**
do not run the random-key command above. The app gives environment values
priority over `/data/.secrets/crypto_key` and `/data/.secrets/jwt_secret`. Copy the
exact contents of those files into `crypto-encryption-key` and `jwt-secret`, or
leave both keys out of the new Secret and keep the persistent `/data` volume.
Also copy `sidecar-api-key` from the current chart Secret.

With `app.persistence.enabled=false`, provide both `secrets.jwtSecret` and
`secrets.cryptoEncryptionKey`, or an existing Secret containing both keys. The
chart rejects missing inline keys, and the pod requires both keys in an existing
Secret. This prevents pod replacement from losing the encryption key and sessions.
Everything else under `/data`, the database included, remains ephemeral.

`crypto-encryption-key` decrypts the stored API secrets and bank session tokens.
Losing it makes them unreadable: either provide it and keep a copy, or back up
the `<release>-data` volume where the app generated it.

## Environment overrides

`app.env` and `app.extraEnv` replace generated app variables by name, including
`JWT_SECRET`, `CRYPTO_ENCRYPTION_KEY`, `APP_SIDECAR_API_KEY`, sidecar URLs and
`ENABLEBANKING_PRIVATE_KEY_PATH`. `app.extraEnv` takes precedence over `app.env`.
Duplicate names within `app.extraEnv` fail rendering. Keep app and sidecar API keys
in sync when overriding the app key. Kubernetes gives explicit entries precedence
over `envFrom`.

## Single sign-on (OIDC)

Optional and additive to password login. SSO is on only when `SSO_ISSUER_URI` and
`SSO_CLIENT_ID` are both set. Set the plain settings in `app.env`:

```yaml
app:
  env:
    SSO_ISSUER_URI: https://idp.example.com   # must equal the discovery `issuer` exactly
    SSO_CLIENT_ID: picsou
```

| Variable | Default | Description |
|---|---|---|
| `SSO_ISSUER_URI` | empty | Issuer of the IdP, character for character (trailing slash included) |
| `SSO_CLIENT_ID` | empty | Client ID registered at the IdP |
| `SSO_CLIENT_SECRET` | empty | Client secret, from the Secret (below); blank means a public client (PKCE only) |
| `SSO_PROVIDER_NAME` | `SSO` | Button label, "Sign in with <name>" |
| `SSO_SCOPES` | `openid,profile,email` | Requested scopes |
| `SSO_GROUPS_CLAIM` | `groups` | Claim holding the user's groups |
| `SSO_ADMIN_GROUP` | empty | Group granting admin; enables SSO first admin and role sync |
| `SSO_SESSION_REVALIDATE_AFTER` | `24h` | Maximum SSO session age before going through the IdP again |
| `SSO_IDP_LOGOUT` | `false` | Also end the IdP session on logout |

The client secret is never set in `app.env`: use `secrets.ssoClientSecret`, or the
`sso-client-secret` key of `secrets.existingSecret`. The pod reads it as optional,
so omitting the key is fine. Like other secret changes, it needs an app rollout.

Clearing `secrets.ssoClientSecret` does not remove a stored key: like every inline
secret, a blank value keeps the one already in the Secret, so the app keeps sending
it. To turn an existing install into a public client, first clear
`secrets.ssoClientSecret` in your values (a value left there puts the key back on the
next upgrade), then delete the key from the chart's Secret and roll out the app:

```sh
kubectl patch secret <secret-name> --type=json \
  -p '[{"op":"remove","path":"/data/sso-client-secret"}]'
```

Register at the IdP the redirect URI `https://<host>/login/sso/callback` and, only
with `SSO_IDP_LOGOUT=true`, the post-logout URI `https://<host>/login`. See
[`docs/features/sso-login.md`](../../docs/features/sso-login.md) in the repository
for the full behaviour.

## Database and upgrades

The database is the SQLite file `/data/picsou.db` on the `<release>-data` volume.
The Deployment runs one pod with the `Recreate` strategy, and the app migrates the
database when it starts. Back up before every upgrade, with the app stopped (a
plain copy of a live WAL database can be corrupt):

```bash
kubectl -n picsou scale deployment picsou --replicas=0
# snapshot the picsou-data volume, or copy /data from a pod that mounts it
helm upgrade picsou oci://ghcr.io/cloeille/charts/picsou -n picsou -f values.yaml
```

This chart no longer deploys or connects to PostgreSQL, and it does not migrate the
data of a release that used it.

## Sidecars

Every sidecar is deployed by default. Disable the ones you do not use, the
browser-based ones take the most memory:

```yaml
sidecars:
  amex-auth:
    enabled: false
  caisse-epargne-auth:
    enabled: false
```

### Native Rust connectors (`nativeSidecars`)

Five pure-HTTP bank connectors (`bourso-auth`, `cic-auth`, `cmes-auth`,
`degiro-auth`, and `natixis-auth`) are compiled natively into the Rust app
binary and run there by default. Set `nativeSidecars: false` to deploy and use their
Python sidecar pods instead, for example if one of these banks stops syncing; the next
release removes these pods. Sofidy
always runs in-process, with no sidecar pod (an
explicit `app.env.SOFIDY_AUTH_URL=http://…` still routes it to a service you run yourself):

```yaml
nativeSidecars: false
```

With the default, `nativeSidecars: true`:

- The app container receives `APP_NATIVE_SIDECARS="true"`.
- No Deployment, Service, NetworkPolicy, or default `<BANK>_AUTH_URL` variable
  is rendered for those five connectors.
- Explicit `app.env.<BANK>_AUTH_URL` or `app.extraEnv` overrides still take
  precedence if you want to route one of them to an external sidecar.
- Browser-based and remaining Python sidecars (`bnp-auth`, `amex-auth`,
  `revolut-auth`, `tr-auth`, `fortuneo-auth`, etc.) are unaffected.

Sidecar Service names stay single-label (`<release>-bourso-auth`) and the app
reaches them in its own namespace: the backend accepts plain HTTP to a sidecar
on such a name or loopback; other hosts require HTTPS. Fullnames must start with
a lowercase letter so Java parses these hosts; set `fullnameOverride` when a
release name starts with a digit. Disabled sidecars receive
`http://127.0.0.1:<port>` so backend defaults cannot send credentials to a similarly
named Service in the namespace. Explicit `app.env`/`app.extraEnv` URL overrides
still take precedence. Per-sidecar `resources`,
`securityContext` and `podSecurityContext` are merged over `sidecarDefaults`.
To persist another sidecar's data, set its `persistence.enabled: true` and
`persistence.mountPath`. New PVCs default to `accessModes: [ReadWriteOnce]` and
`size: 1Gi`; override these under that sidecar's `persistence` block as needed.

Revolut stores browser profiles on a PVC at `/data/revolut-profiles`. Its pod
sets `sidecars.revolut-auth.podSecurityContext.fsGroup: 1000` so Kubernetes gives
the non-root process write access to a fresh volume through a supplemental group.
This also applies to `persistence.existingClaim`. The storage driver must support
`fsGroup` volume permissions; otherwise provision a group-writable directory
for that group. Override `fsGroup` if your storage requires another group.

Resource names are capped at 40 characters before the sidecar name: a longer
release name is cut to 33 characters plus a hash of the full name, so two long
names never collide.

### Keeping up with the Compose file

`sync-sidecars.sh` compares the `*-auth` services of `docker/docker-compose.yml`
with the `sidecars` map. It reads each sidecar's URL variable and port from
`backend-rs/src/sidecars.tsv` (override with `--sidecars`; requires
[yq](https://github.com/mikefarah/yq) v4):

```bash
charts/picsou/sync-sidecars.sh --check   # report, exit 2 on differences
charts/picsou/sync-sidecars.sh --apply   # add standard sidecars, disable stale or broken entries; warn on differences
```

A sidecar is standard when its Compose service has only an image, a build, a
restart policy and `APP_SIDECAR_API_KEY`: the generic template covers it. One
missing from the chart with volumes, networks, `init` or more variables needs a
chart change by hand.
Every sidecar the chart already lists is checked against its own entry, and
reported as `drift` when the entry misses what Compose has: volumes without
`persistence.enabled`, `init: true` without `shareProcessNamespace: true`,
`shm_size` without `shm.sizeLimit`, or a
variable in neither `env` nor `extraEnv`. Compose networks are not compared:
NetworkPolicies isolate every sidecar the same way. Other unsupported keys still
warn. These checks detect missing chart capabilities, not equivalence of individual
mounts or network rules. Missing custom sidecars still require manual integration.
The URL parser recognizes HTTP and HTTPS app wiring. `--json` always emits a JSON
array, including with `--github`; GitHub annotations are emitted only in text mode.

CI runs it in both directions. On a pull request, the `helm-chart` job reports
differences as warnings and never fails because of them. The repository inventory
test accepts exit codes 0 (in sync) and 2 (drift), while script errors still fail
that check. Supported customization tests use a frozen synthetic inventory so
new Compose sidecars cannot make those assertions block releases. All script tests
live in `charts/picsou/tests` and run in PR validation and before chart publication. Helm validation
is independent of `ci-ok` and image publishing, so a chart failure does not block application releases.
When publishing, stale entries are disabled in the packaged values so removed images
are never deployed. Port or URL-variable mismatches and missing app wiring disable
the affected sidecars in the packaged values, including custom sidecars, and emit warnings.
Capability `drift` (volumes, `init` or extra environment variables) only warns and preserves
existing entries, including their enabled state: an optional Compose setting must not
silently remove a working bank integration. Review these warnings to decide which chart
settings need updating. Script usage, read and write errors still fail.
Before packaging and pushing, the publishing job runs the same strict lint, default and
optional-resource renders, and chart tests as PR validation. A failure stops chart
publication; the commit's images have already been published.
The missing standard sidecars are added to the packaged chart,
so a new sidecar of that kind is available without a chart change; the others
are left out of the published chart until it supports them.

## Network policies

Enabled by default, they mirror the Compose isolation: only the app pod may reach
the sidecars. Sidecars keep unrestricted egress to their providers, except `amex-auth` and `revolut-auth`: a
member drives a browser in those pods, so it only gets DNS and public HTTPS (TCP 443), with
private (`10/8`, `172.16/12`, `192.168/16`), link-local (`169.254/16`, cloud metadata), CGNAT and
loopback ranges blocked, which covers the usual pod and service CIDRs. Tune it with
`networkPolicy.amexEgress` and `networkPolicy.revolutEgress` (`dnsNamespace`,
`extraBlockedCidrs`, `enabled`). To also
restrict who reaches the app, list the ingress controller in
`networkPolicy.appIngressFrom`.

They only take effect with a CNI that enforces NetworkPolicies (Cilium, Calico,
…). Flannel, the Talos default, accepts them and enforces nothing.

## Health test

`helm test` checks `/actuator/health` through the app Service using wget.
Set `tests.image.repository`, `tests.image.tag` and `tests.image.pullPolicy`
to use a registry mirror with a wget-compatible image (default `busybox:1.37`).
The test pod uses `global.imagePullSecrets` and the app's `nodeSelector`,
`tolerations` and `affinity`; its pull policy defaults to `global.imagePullPolicy`.

## Known limitations

- **One app replica.** SQLite and the `ReadWriteOnce` `/data` volume rule out
  more; rendering fails above one replica. Zero scales the app down. The Deployment
  uses the `Recreate` strategy to prevent overlapping versions.
- **Pod Security `baseline` with sidecars.** The app and the `test-health` pod run as
  numeric non-root UIDs with `runAsNonRoot`, `seccompProfile: RuntimeDefault` and
  `capabilities.drop: [ALL]` (meeting `restricted`), so a deployment with
  `nativeSidecars=true` and browser sidecars disabled complies with `restricted`.
  Sidecar images declare non-numeric users, so `baseline` is still required when
  they are enabled.
- **`/data` ownership.** The app pod sets `fsGroup: 1000` with
  `fsGroupChangePolicy: OnRootMismatch`, so Kubernetes hands an existing root-owned
  volume to group 1000 on the first mount. A storage driver that ignores `fsGroup`
  (some NFS and CIFS volumes) needs the export made writable for uid 1000 outside
  the cluster. Kubernetes also adds group read and write to existing files, so the
  0600 secrets of a root-owned volume stay readable by the app through group 1000;
  the owner remains root until you `chown -R 1000:1000 /data` as root (for example in a
  one-off pod), which is optional.
- **No Ollama.** Run it separately if you want local AI categorization and set
  its URL in Admin → Settings.

The app has a startup probe on `/actuator/health/liveness` (every 10 s, 30 failures:
five minutes for the migrations). Liveness uses the same endpoint, which ignores the
database, and HTTP readiness on `/actuator/health` covers it. Custom `app.podLabels`
cannot override the reserved `app.kubernetes.io/name`, `app.kubernetes.io/instance`
and `app.kubernetes.io/component` labels on the app pod.

Resource fullnames of up to 40 characters stay unchanged. Longer names use the
first 33 characters plus a hyphen and six-character hash of the full name to keep
sidecar Service names within 63 characters and distinguish long release names.
Upgrading a release whose old fullname was truncated changes its resource names;
plan the migration of existing claims and Secrets explicitly before upgrading.

A chart installed or packaged from a checkout defaults to the upstream
`ghcr.io/cloeille/picsou-finance` images and `nightly` tag. For local fork installs,
set `global.imageRepository=ghcr.io/<owner>/<repository>` and `global.imageTag`
to a tag published by that fork. CI-published charts already stamp both values.

## Values

See [`values.yaml`](values.yaml), every key is commented. The main ones:

| Key | Default | Description |
|---|---|---|
| `global.imageRepository` | `ghcr.io/cloeille/picsou-finance` | App image; sidecars use `<this>/<sidecar>`. Set by CI to the publishing repository |
| `global.imageTag` | `""` (appVersion) | Tag for every Picsou image |
| `secrets.existingSecret` | `""` | Secret with the keys above; required with GitOps |
| `app.env` | `SPRING_PROFILES_ACTIVE: prod` | Extra environment variables for the app |
| `app.enableBanking.existingSecret` | `""` | Secret holding the Enable Banking private key, mounted `0440` root:`fsGroup`; rendering fails without `app.podSecurityContext.fsGroup` |
| `app.persistence.size` | `1Gi` | `/data` volume (SQLite database, generated secrets, keys) |
| `ingress.*` / `httpRoute.*` | disabled | Exposure, TLS on the controller |
| `nativeSidecars` | `true` | Run the 5 pure-HTTP bank connectors in the app; `false` deploys their Python sidecar pods instead |
| `sidecars.<name>.enabled` | `true` | Deploy this sidecar |
| `networkPolicy.enabled` | `true` | Restrict access to sidecars |
| `networkPolicy.amexEgress.enabled` | `true` | Limit `amex-auth` egress to DNS and public HTTPS |
| `networkPolicy.amexEgress.dnsNamespace` | `kube-system` | Namespace of the cluster DNS |
| `networkPolicy.amexEgress.extraBlockedCidrs` | `[]` | Extra CIDRs `amex-auth` may not reach |
| `networkPolicy.revolutEgress.enabled` | `true` | Limit `revolut-auth` egress to DNS and public HTTPS |
| `networkPolicy.revolutEgress.dnsNamespace` | `kube-system` | Namespace of the cluster DNS |
| `networkPolicy.revolutEgress.extraBlockedCidrs` | `[]` | Extra CIDRs `revolut-auth` may not reach |
