# Balthazar (named Picsou in the code)

Self-hosted personal finance for one person: Rust (`backend-rs/`), React (`frontend/`), Python sidecars for the
banks that need a browser (`services/`). Web only, SQLite only, French and English.

`make check` runs every check, and each message says what to do instead. `make fix` formats, `make types` rewrites
the TypeScript types after a change to a Rust struct a route uses, `make new-migration NAME=x` starts a migration.

## What no check sees

- There are no automated tests, by choice. Run the app (`make dev-data` once, then `make dev`), use the screen or
  call the route you changed, its failure cases included, before you say it works. Say what you did not try.
- A row of another member answers 404. `sql_any_member!` is for a row the caller already checked.
- Never hold a SQLite transaction across a network call, even an indirect one such as a price: there is one writer.
- Something the bank or a provider did not give is an error or a gap on screen, never a plausible number.
- Fix the whole bug class: find the other callers first. Never weaken a check to make a change pass.
- Before adding a dependency, a tool or a config file, look for what already does it.
- Screens: one gold main action, green only for a gain, each figure on its own line with its label, the explanation
  behind an `InfoTip`. Nothing wider than a phone.

## Shipping

Commits follow `feat(scope):`, `fix(scope):`, on `main`; a branch only for a large or risky change. `make deploy`
puts the commit live on this machine: only when asked.

For non-trivial changes, split repro, narrow-scope implementation, and independent verification across separate
briefs: [docs/agent-workflow.md](docs/agent-workflow.md).

Before pushing runtime changes, run `make verify` (and `make verify-self` when touching the verification harness);
`make verify-check`, `make verify-pr`, and `.githooks/pre-push` (enabled with `make hooks`) reject stale/missing
desktop+mobile proof and locally runnable excuses. Only external blockers unavailable locally (live bank 2FA,
upstream outage, GitHub web UI, prod `make deploy`) may be listed as "not tried".

Never put real personal or financial data in a commit, an issue or a comment (amounts, names, account numbers,
tokens, hosts). If some was pushed, stop and tell the maintainer: a fix-up commit does not remove it.
