## Summary

<!-- What changed and why. Link the issue, e.g. Closes #123. -->

## Scenario reproduced

- **Route / screen**: <!-- e.g. `/accounts`, `GET /api/accounts/{id}` -->
- **`dev-data` scenario**: <!-- `make dev-data SCENARIO=basic` or `make dev-data SCENARIO=edge` -->
- **Command / user journey**: <!-- Exact command or click-by-click journey on `make dev`. -->

## Before / After proof

Concrete proof from the running app is required — generic claims ("tested, looks good") without executed proof are rejected. Never include real personal or financial data.

- [ ] **UI changes**: desktop (`1440px`) and mobile (`390px`) screenshots before and after — include light/dark and `hideAmounts` (discreet mode) when relevant, and a short video if motion or scroll changed. Name `before`, `after`, `mobile` and `desktop` in the alt texts and upload with `gh pr create --attach`; `make verify-pr` rejects a table in their place. Nothing changes on screen: `N/A (no visual change: <why>)`.
- [ ] **API / backend changes**: exact HTTP request and response (status and body) before and after, with invented data only.
- [ ] **Checks**: `make check` passes cleanly.

<!-- Attach before/after screenshots, video, or exact HTTP responses here. -->

## Failure cases verified

- [ ] **Cross-member `404`**: another member's resource answers `404` (e.g. `alice` requesting a `bob` resource), or N/A.
- [ ] **Missing / stale provider data**: shown as an error or gap on screen, never a plausible number, or N/A.
- [ ] **Network / API errors**: failure path verified and surfaced cleanly, or N/A.

<!-- Note each failure case triggered and the observed result. -->

## Bug class check

- [ ] Checked other callers of the same bug class ("Fix the whole bug class" in `AGENTS.md`), or N/A.

<!-- List other callers inspected or updated. -->

## What was not tested

Only external blockers unavailable locally belong here (live bank login/2FA, upstream provider outage, GitHub web UI, prod `make deploy`). Listing any locally runnable CLI flag, env var, `dev-data` scenario, route, or failure branch is a merge blocker (`make verify-pr`).

<!-- List external blockers only, or write "None (all local paths verified)." -->
