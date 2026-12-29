# Balthazar (named Picsou in the code)

Self-hosted personal finance for one person: Rust backend (`backend-rs/`), React frontend
(`frontend/`), Python sidecars for the banks that need a real browser (`services/`). Web only, SQLite
only, French and English. No automated tests, by choice of the maintainer: do not add any.

## Checks

- `make check` runs everything there is: backend layers, rustfmt, clippy, oxlint with types, oxfmt,
  generated types up to date, the Python sidecars type checked by ty (needs `uv`). `make fix` formats.
  One side only: `make check-backend`, `make check-frontend`, `make check-services`.
- Nothing else catches a mistake: run the app (`make dev`) and use the screen or call the route you
  changed, its failure case included, before you say it works. Say what you did not try.
- A new SQLite migration (`make new-migration NAME=x`) runs on a copy of a database with data in it.
  Never edit one that shipped: installs refuse a changed checksum.
- After changing a Rust struct a route answers or takes, run `make types`: it writes
  `frontend/src/types/api.gen.ts`. Never edit that file.
- Never share a cargo target folder between worktrees: cargo can run another one's binary.

## Judgment the lints cannot make

- Scope every query by the member `Auth` gives. A second member must never read the first one's data.
- Time comes from the injected clock (`clippy.toml` refuses the real one).
- Never hold a SQLite write transaction across a network call: there is one writer.
- Amounts are `Decimal` in Rust and go through `CurrencyDisplay` or `useMoney()` on screen, which
  privacy mode masks. New text goes in `fr.json` and `en.json`.
- Fix the whole bug class, not only the reported line: find the other callers first.
- Never weaken a lint to make a change pass.
- One tool per job, one language per side. Before adding a dependency, a workflow or a config file, look
  for what already does it (`docs/CHOIX-TECHNIQUES.md`).
- Screens are built with Astryx, and Tailwind for layout. No other component library.
- Before adding a backend module, trait or bank connector, read `docs/decisions/2026-12-29-backend-layers.md`.
- UI: `DESIGN.md`. Structure: `docs/ARCHITECTURE.md`. Why something is the way it is: `docs/features/`,
  `docs/decisions/`.

## Shipping

Work on `main`; a branch and a pull request only for a large or risky change. Commits follow `feat(scope):`,
`fix(scope):`. `make deploy` puts the current commit live on this machine: it runs `make check` itself, rebuilds
only what changed, and goes back by itself if the app does not answer. No versions, no changelog, no CI.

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
