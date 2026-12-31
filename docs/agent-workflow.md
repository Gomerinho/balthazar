# Agent workflow

When one agent investigates, implements, and verifies a change, it tends to drift in scope (opportunistic refactors)
and grade its own homework. Split non-trivial work across three narrow-scope roles with separate briefs.

## The three roles

### 1. Repro / Triage

Reproduce the problem on the running app before any code changes.

- Boot the app with invented data (`make dev-data` once, then `make dev`).
- Freeze the exact scenario: account (`alice` by default), route or screen, inputs, viewport, and theme/privacy state.
- Capture **before** proof: screenshots or short video for UI issues, or the exact HTTP request and response for API
  issues. Use `make verify` / `scripts/verify-scenario` when a scenario script fits.
- Identify the probable root cause and target files/layers so the next brief stays bounded.
- **Do not edit product code.**

### 2. Narrow-Scope Implementation

Implement the fix strictly within the brief handed over by triage.

- Edit only the listed target files/layers.
- Respect the explicit **What NOT to do** boundary: no surrounding refactors, no unrelated cleanups, no weakening
  checks, and no new dependencies when something in the repo already does the job.
- Run `make check` (plus `make types` when a Rust route struct changes, and `make fix` for formatting).
- Do not self-certify the final user-facing behavior as the sole verifier.

### 3. Independent Verification

Verify the fix from a fresh context against the frozen scenario, then probe the failure cases.

- Re-run the frozen scenario **after** the fix (via `make verify` / `scripts/verify-scenario` or direct UI/HTTP
  reproduction) and capture **after** proof matching the **before** format.
- When a change touches production-only paths (CSP on the built SPA bundle, `SPA_LOCATION` fallback/cache headers,
  `APP_SIDECAR_API_KEY`, or trusted reverse-proxy headers `PICSOU_PROXY_IP` / `X-Forwarded-*`), run
  `make dev-prod-like` and attach `make verify URL=http://127.0.0.1:<port>`. `PICSOU_PROFILE` defaults to `dev` so
  plain-HTTP `make verify`, `PICSOU_DEV_NOW`, and `PICSOU_REPLAY_DIR` work out of the box while still enforcing
  production CSP, SPA routing, HSTS on forwarded HTTPS, and sidecar auth; pass `PICSOU_PROFILE=prod` (or
  `SECURE_COOKIES=true`) to also test `Secure` cookies and login rate limiting.
- Exercise the failure cases that no static check sees:
  - **Cross-member isolation (`404`):** request the affected resource as another member (`bob`) and confirm it answers
    `404`, not `403` or another member's data.
  - **Missing or stale provider data:** confirm missing prices, balances, or connector fields render as an explicit
    error or gap, never a plausible invented number.
  - **Mobile layout (`390px`):** check at `390px` width for horizontal overflow, clipped controls, or wrapped figures.
  - **Display modes:** check both light and dark themes and `hideAmounts` (privacy mode).
- **Fix the whole bug class:** search the codebase for other callers or routes with the same pattern and flag any
  remaining instances.
- **No local excuses:** only external blockers unavailable locally (live bank login/2FA, upstream outage, GitHub web
  UI, prod `make deploy`) may appear under *What was not tested*. Any locally runnable flag, env var, `dev-data`
  scenario, or failure branch left untested is an automatic `request-changes` (run `make verify-pr PR=<n>`).

## Brief templates

Every handoff uses the same three headings: **What to do**, **What NOT to do**, and **How to verify**.

### Repro / Triage brief

```markdown
### What to do
- Reproduce #<issue> on `make dev-data` + `make dev` using `alice` (and `bob` if multi-member).
- Freeze the exact steps, inputs, viewport, and API calls.
- Capture before proof (screenshot/video or exact HTTP request + response).
- List the exact files and layers involved in the root cause.

### What NOT to do
- Do NOT edit application, migration, or config files.
- Do NOT include real personal or financial data in proof or notes.

### How to verify
- Confirm the failure reproduces reliably on a fresh reload and the before proof shows the broken state clearly.
```

### Implementation brief

```markdown
### What to do
- Fix #<issue> in `<exact target files / layers>`.
- <Concrete expected behavior and edge-case rules.>

### What NOT to do
- Do NOT refactor surrounding code or touch files outside `<target scope>`.
- Do NOT weaken `make check`, clippy, or `check-repo` rules.
- Do NOT add new dependencies or config files.

### How to verify
- Run `make check` (and `make types` if a Rust route struct changed) and confirm it passes cleanly.
- Hand off the diff and commit SHA to independent verification.
```

### Independent Verification brief

```markdown
### What to do
- Re-run the frozen scenario from triage after `<commit SHA>` using `make verify` / `scripts/verify-scenario` or the
  running app, and capture matching after proof.
- Test failure cases: cross-member `404` as `bob`, missing/stale provider data gaps, `390px` mobile width overflow,
  light/dark themes, and `hideAmounts`.
- Search for other callers with the same bug class and report any remaining instances.

### What NOT to do
- Do NOT modify product code while verifying (file findings back to implementation instead).
- Do NOT write a generic "verified, passes" summary without concrete artifacts or outputs.

### How to verify
- Provide before/after proof, exact commands/requests run, bug-class audit result, and what was not tested.
```

## Proof in pull requests

Fill out the repository PR template with concrete evidence from Agents 1 and 3:

- **Before / after proof:** screenshots, short video, exact HTTP status/body, or `make verify` /
  `scripts/verify-scenario` output. A generic "verified, passes" is not enough. A change to the screens needs its
  before/after screenshots in the PR itself, desktop and mobile (`gh pr create --attach`).
- **Failure cases checked:** note what was exercised (`bob` `404`, missing provider data, `390px` mobile, light/dark,
  `hideAmounts`) and explicitly state anything not tried.
- **No real data:** use only invented dev data (`alice`, `bob`). Never paste real amounts, names, account numbers,
  IBANs, tokens, or private hosts into a brief, commit, issue, or PR.

## Enforcing proof before push

Run `make hooks` once per clone to point Git at `.githooks/pre-push`. On every `git push`:

- Documentation-only changes (`*.md`, `.github/PULL_REQUEST_TEMPLATE.md`) pass immediately.
- Runtime changes require a fresh, passing desktop + mobile `make verify` report matching the exact runtime files
  being pushed (`scripts/verify-gate check` / `make verify-check`).
- Changes to the verification harness itself also require a passing `make verify-self` run (exercising `--help`,
  `verify-gate` block and `PICSOU_SKIP_VERIFY_GATE=1` bypass, the PR proof validator, and both `basic` and `edge`
  scenarios in isolated temp DBs with `--url` attach, `VIDEO=1` summary output, and non-zero failure exits).
- Before merging any PR, run `make verify-pr PR=<n>` (or `make verify-pr FILE=<path>` before opening) to reject
  missing proof sections, unchecked boxes, or locally runnable items deferred to *What was not tested*.
- Emergency bypass (logged, never silent): `PICSOU_SKIP_VERIFY_GATE=1 git push`.
