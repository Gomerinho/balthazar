# Contributing to Picsou

Thanks for your interest in improving Picsou! This guide covers the practical
side of getting a change merged.

## Prerequisites

GNU Make, Docker, Rust stable with `rustfmt` and `clippy`, [Bun](https://bun.sh), and Python 3
(for `make new-migration`, `make changelog` and the release flow).

## Commands

Every command runs from the repository root. The project has no automated tests: `make check`
(format, lints, types) is what CI runs, and a change is tried in the running app.

`make help` prints every target with its options (the `Makefile` is the source of truth). Notes
the help does not carry:

- `make new-connector NAME=example-savings` creates an isolated draft with
  [shared connector components](docs/features/bank-sync.md#starting-an-employee-savings-connector).
  It does not register a bank or enable background imports.
- `make dev` keeps its SQLite database and generated secrets in `backend-rs/.local/`. Exported
  values win.
- After a `bun.lock` change run `make deps`: the other targets only install when
  `frontend/node_modules` is missing.
- `make changelog`, `make prepare-release` and `make release` are for maintainers (see [Releases](#releases)).

To run a bank connector's sidecar against `make dev`, see `backend-rs/src/sidecars.tsv` for its port and
start it from `services/<name>/` with `APP_SIDECAR_API_KEY=<same key as the backend> uvicorn main:app --port <port>`
(PYTHONPATH must include `services/base`; Revolut and AMEX also need the Xvfb display their
`entrypoint.sh` starts; the main image has no entrypoint script).

### HTTPS in development

Some bank integrations require HTTPS, so Vite serves `https://localhost:5173` (`frontend/vite.config.ts`).
For a certificate the browser trusts, install `mkcert` and run from `frontend/`:

```bash
mkdir -p .local/certs
mkcert -cert-file .local/certs/picsou-local-cert.pem -key-file .local/certs/picsou-local-key.pem localhost 127.0.0.1 ::1
```

Without these files, `@vitejs/plugin-basic-ssl` serves a self-signed certificate:
accept the browser warning once.

## Conventions

- **Branches**: `feature/xxx`, `fix/xxx`, `refactor/xxx`, cut from `main`
  (see [Releases](#releases)).
- **Commits**: [Conventional Commits](https://www.conventionalcommits.org/) —
  `feat(scope):`, `fix(scope):`, `refactor(scope):`, `docs:`, `chore:`.
- **Code style**: read [`docs/conventions/`](docs/conventions/) and
  [`backend-rs/README.md`](backend-rs/README.md) before coding.
- **Database**: schema changes go through migrations
  (`backend-rs/src/db/sqlite/migrations/`); add a new versioned file (numbering: see
  [Before you open a pull request](#before-you-open-a-pull-request)).
- **i18n**: user-visible strings go through `useTranslation()`; add every new
  key to all four locale files (`fr`, `en`, `de`, `es`).
- **UI, design & copy**: read [`DESIGN.md`](DESIGN.md) before touching any screen.

## Documentation

Documentation lives in `docs/` and is written in **English**:

- Behavior change → update the matching note in
  [`docs/features/`](docs/features/) (template:
  [`docs/templates/FEATURE.md`](docs/templates/FEATURE.md)).
- Architectural choice → add an ADR in
  [`docs/decisions/`](docs/decisions/) (template:
  [`docs/templates/DECISION.md`](docs/templates/DECISION.md)).
- Commit docs updates together with the related code.

## Releases

`main` is the development branch. Every pull request branches from `main` and targets `main`.

- **Branch and sync from `main`**: `git fetch origin`, then `git switch -c fix/xxx origin/main`
  (from a fork, use the remote pointing to this repository, usually `upstream`). To sync,
  `git fetch origin` and merge `origin/main` into your branch (a merge, not a rebase). Compare
  your diff against `origin/main`.
- **Keep `main` releasable.** Only complete slices merge, with no feature-flag framework. A change
  that needs several pull requests keeps its later parts in draft until they are ready to ship.
- **One release every week or two**, unless a security or data-loss fix cannot wait.
- **Version numbers.** Every release bumps the patch number (`1.3.2`, `1.3.3`, …). A minor bump
  happens only for a very large update, decided by the maintainer.
- **Migrations** take the next free `V<n>` on up-to-date `main` (`make new-migration NAME=x`
  computes it). If another pull request merges first, renumber
  your unmerged file.
- **Changelog**: [`changelog.d/`](changelog.d/README.md) fragments, not lines in `CHANGELOG.md`.
- **Dependencies.** Dependabot's minor and patch groups for `bun`, `cargo` and Docker merge by themselves
  once their CI run is green. A maintainer handles the rest: major and security updates, workflow
  actions, and `pip`, which holds the browsers that sign in to the banks.
- **Release flow (maintainers).** A release is a tag on `main`:
  1. Merge what is ready on `main`.
  2. Run [Prepare release](https://github.com/Cloeille/picsou-finance/actions/workflows/prepare-release.yml)
     (or `make prepare-release` locally; the version defaults to the next patch). It moves the
     `changelog.d/` fragments into a `## [x.y.z]` section, writes the version everywhere, refreshes
     `docs/INDEX.md`, archives the current What's New entry and pushes `chore/release-x.y.z`. Its
     summary links the next two actions: write the What's New texts in the four locales (replace every `TODO` left in
     `frontend/src/lib/whats-new-latest.ts`), then open the pull request. Merge it.
  3. Pull `main` and run `make release VERSION=x.y.z` (`HEAD` must be on `origin/main`). Pushing
     the tag runs CI to publish the Docker images and the Helm chart.
  4. Publish the GitHub Release for that tag using the `CHANGELOG.md` section as the release
     notes.
- **Channels.** A release is the stable channel (`latest` and `stable`), about one every week or two. Between
  releases, publish a nightly when `main` has something worth trying: Actions > **Publish nightly** >
  **Run workflow** points `nightly` at the newest green commit of `main`. Stable installs are never offered it
  ([why](docs/decisions/2026-12-23-stable-and-nightly-channels.md)).
- **Maintenance branches (`release/x.y`).** Cut from a release tag only for a security or
  data-loss fix to an already published version. A maintenance branch never contains a migration
  (a fix that needs one ships forward from `main`), and its GitHub Release is not marked latest. `make release` only tags `main`: tag the
  maintenance branch with `git tag x.y.z` and `git push origin refs/tags/x.y.z`, then publish its
  GitHub Release with "Set as the latest release" unchecked.

## Before you open a pull request

1. **One concern**, about 600 changed lines at most. Say why if it cannot be split.
2. **`make check` is green**, and you tried the change in the running app, its failure case included.
   Write in the description what you tried and what you did not.
3. **Migrations** take the next free `V<n>` (`make new-migration NAME=x`). Never edit, rename or delete
   one that shipped.
4. **Changelog**: a user-visible change needs a [`changelog.d/`](changelog.d/README.md) fragment.
5. **Bank connectors**: never commit or paste a real account number, IBAN, balance, name, session,
   cookie, token, screenshot, HAR or log. Fill in the "Live check" of the pull request template with
   "yes", "no" or "not tried". A change to a sign-in must not retry a refused password or code by
   itself, since that can lock the customer out.
6. **AI-assisted changes** follow [`AI_POLICY.md`](AI_POLICY.md).

## Security issues

**Do not open a public issue.** Follow [SECURITY.md](SECURITY.md) and report
privately via a GitHub Security Advisory.
