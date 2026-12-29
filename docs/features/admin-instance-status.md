# Feature: Admin instance-status alert

> Last updated: 2026-12-29

## Context

An install can drift from what the code expects without anyone noticing until a sync
fails. The typical case came with the shared sidecar base images
([ADR 2026-10-21](../decisions/2026-10-21-shared-sidecar-base-image.md)): every sidecar is
built `FROM sidecar-python`, `sidecar-chromium` or `sidecar-camoufox`. When that base is missing (custom Compose
file without the three build-only services, Compose older than v2.33, base not pulled), the
sidecar build fails, Compose aborts, and the old sidecar keeps running or none runs at all.
An admin now gets a pop-up.

## How it works

`GET /api/admin/instance-status` (ADMIN only, through the `/api/admin/**` matcher) returns:

```json
{
  "issues": [
    { "code": "SIDECAR_UNREACHABLE", "sidecar": "corum-auth", "expectedBase": "sidecar-chromium" },
    { "code": "SIDECAR_OUTDATED", "sidecar": "bourso-auth", "expectedBase": "sidecar-python" }
  ]
}
```

**Sidecar check.** The registry covers all seventeen authentication sidecars, including
`cic-auth` (CIC online banking), separately from `cmes-auth` (employee savings),
plus `banque-populaire-auth`, `lbp-auth` (La Banque Postale), `natixis-auth` (Natixis Interépargne)
and `bnp-auth` (BNP Paribas and Hello bank!).
Only sidecars the household uses are probed: one with at least one row in its session table,
including an expired session. Each in-use sidecar gets `GET /health` (2 s per probe, in
parallel, 3 s overall). CIC uses `app.sidecars.cic-auth.url` (`CIC_AUTH_URL`) and expects `sidecar-python`.
The session counts run one after another in the background under the same 3 s deadline (one
DB connection at a time): a sidecar whose count is not known by the deadline reports nothing,
since it is unknown whether the household uses it. Only one count run is in flight at a time
per backend: an interrupted database query keeps its connection after the response, so repeated
requests must not each start a new run. While a previous run is still waiting on the database,
the check starts no counts and reports no sidecar issue.

- No answer, or a non-2xx answer: `SIDECAR_UNREACHABLE`.
- A 2xx answer whose `base` field is missing or not the expected base: `SIDECAR_OUTDATED`. The
  base images set `PICSOU_SIDECAR_BASE` (`services/base/Dockerfile`) and every base-built
  sidecar echoes it in `/health`. An image from before the base images answers
  `{"status":"ok"}` only, so it is caught.
- amex-auth and revolut-auth report `sidecar-python`: both run a plain Firefox over VNC, with no
  Camoufox. An image from before that switch reports `sidecar-camoufox` and is caught.

**Pop-up.** `InstanceStatusDialog` (mounted in `AppLayout`) opens for an admin when there is an issue. It lists
each one, then the commands that fix it: restart the connector's unit, and `make deploy`. Closing it stores a
fingerprint (sorted `code:sidecar`) in the persisted app store; it shows again only when that fingerprint
changes. A clean status clears the stored fingerprint, so a problem that is fixed and later comes back alerts
again. The request opts out of the global error redirect: a 5xx on this optional check never sends the app to
`/error/500`.

### Key files

- `backend-rs/src/admin/status.rs` — sidecar registry,
  probes, classification
- `backend-rs/src/admin/settings.rs` — `GET /instance-status`
- `services/base/Dockerfile` — `PICSOU_SIDECAR_BASE`; each base-built sidecar's `main.py`
  echoes it in `/health`
- `frontend/src/components/shared/InstanceStatusDialog.tsx`, `instance-status.ts`
  (fingerprint)
- `frontend/src/features/admin/{api,hooks}.ts`, `frontend/src/stores/app-store.ts`

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Probe only sidecars with a session row | An install that never uses a bank may run without its sidecar; warning it forever is noise. | Probe all seventeen (false alarms on lean installs). |
| Base reported by `/health` from an image `ENV` | The only signal that tells "new image" from "old container still running", without Docker socket access. | Reading the Docker API from the app (needs the socket, a privilege escalation). |
| Dismiss by fingerprint, client-side | No migration; a new problem still surfaces. | Server-side "seen" flag (a table or setting for a UI preference). |

## Gotchas / Pitfalls

- A sidecar that has never been used (no session row) is never probed, even if it is down.
  The setup wizard's BoursoBank health check covers first-time setup.
- Adding a base-built sidecar: add it to the registry in `InstanceStatusService` with its
  base and session repository, and echo `PICSOU_SIDECAR_BASE` in its `/health`.
