# Feature: Member scoping

> Last updated: 2026-12-29 (one user, no household: see [the decision](../decisions/2026-12-29-single-user.md))

## Identity

`app_user` is the login (username, password, role), `family_member` the person its data belongs to;
`app_user.member_id` links them. Every financial row carries a `member_id`.

## Scoping

`Auth` (`backend-rs/src/auth/mod.rs`) gives `member_id`: always the signed-in user's own, for a session,
an access key and an OAuth token alike. No query parameter changes it. Every handler filters by it, and
a foreign account answers `404`, so its existence does not leak.

A database made by an older version may hold several members. Their data stays, each login sees only its
own, and the schedulers go on serving all of them.

## Client state across the login boundary

Query keys do not name the user (`['dashboard', range]`, `['accounts']`), so `resetClientState`
(`frontend/src/lib/reset-client-state.ts`) clears the TanStack Query cache on logout and at the exact
moment a login establishes a session, not on the `mfaRequired` step. Its server side, severing another
user's leftover cookies, is in
[mfa-and-remember-me.md](./mfa-and-remember-me.md#cross-identity-session-bleed-at-login).

## Username change

`PATCH /api/auth/username` re-issues both JWT cookies: without that, the next request would carry a
username that no longer exists.
