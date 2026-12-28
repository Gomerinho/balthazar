# Picsou

Self-hosted personal-finance web app: Rust backend (`backend-rs/`), React frontend (`frontend/`),
Python bank sidecars (`services/`), Helm chart (`charts/picsou`). Its own project since 2026-12:
nothing is merged from the original one. Web only, SQLite only, and no automated tests, by choice of
the maintainer: do not add any back without being asked.

## Checks

- `make lint-backend` for a Rust change, `make lint-frontend` for a frontend one, both with
  `make check`. New worktree: `make warm` first.
- Nothing else catches a mistake: run the app (`make dev`) and use the screen or call the route you
  changed, its failure case included, before you say it works. Say what you did not try.
- A new SQLite migration (`make new-migration NAME=x`) runs on a copy of a database with data in it.
  Never edit one that shipped: installs refuse a changed checksum.
- Never share a cargo target folder between worktrees: cargo can run another one's binary.

## Judgment the lints cannot make

- Scope every query by the member `Auth` gives. A second member must never read the first one's data.
- Time comes from the injected clock (`clippy.toml` refuses the real one).
- Never hold a SQLite write transaction across a network call: there is one writer.
- Amounts are `Decimal` in Rust and go through `CurrencyDisplay` or `useMoney()` on screen, which
  privacy mode masks. New text goes in all four locales.
- Fix the whole bug class, not only the reported line: find the other callers first.
- Never weaken a lint to make a change pass.
- UI: `DESIGN.md`. Why something is the way it is: `docs/features/`, `docs/decisions/`.

## Personal data

- Never commit real account data, sessions, tokens, screenshots or logs.
- No real personal or financial data anywhere: commits and their messages, pull request titles,
  descriptions and review comments, issues, docs. That covers amounts, dates tied to a person,
  names, addresses, IBANs, account numbers, tokens and infrastructure (IPs, hostnames, machine
  paths). Use obviously fake or round placeholders, and grep your diff for numbers and dates taken
  from real accounts before pushing. If any was pushed or posted, stop and tell the maintainer, who
  runs the cleanup; a fix-up commit is not enough. A leaked token or credential is revoked or
  rotated first, since no cleanup invalidates it. If the data reached a commit, the history is
  rewritten and GitHub Support purges the cached commits. Pull request and issue titles,
  descriptions and comments (bots included) that contain or once contained the data are edited or
  deleted, and their edit history is deleted.

A user-visible change gets a `changelog.d/` fragment.
