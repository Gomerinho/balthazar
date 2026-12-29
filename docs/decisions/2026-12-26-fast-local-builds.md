# ADR: Fast local builds and tests

> Date: 2026-12-26
> Status: ✅ Active

## Context

On an 8-core, 12 GB machine with several worktrees, a new worktree took 8 min 45 to build the
integration tests and the SQLite run took 8 min. The time went to rustc on the one `picsou` crate,
to debug information, and in the tests to bcrypt, PBKDF2, real pauses and replayed migrations.

## Decision

- **No debug information** in dev builds, and **one target folder per checkout**
  (`backend-rs/.cargo/config.toml`).
- **`scripts/target-cache`** clones the last build copy-on-write into a new worktree, without our
  own crates' outputs. `make check` saves it.
- **`scripts/rustc-fast`**, a rustc wrapper, keeps the incremental cache valid under another path
  (constant working directory, relative output folder) and allows two rustc of this crate at once
  on the machine, for memory.
- **`FAST_TESTS`** (feature `testing` and debug assertions, so never a release build): bcrypt at
  its minimum cost, 1 000 PBKDF2 rounds, IBKR pauses a hundred times shorter.
- **SQLite tests start from a migrated template**, as the PostgreSQL ones do.

| | before | after |
|---|---|---|
| first test build of a new worktree | 8 min 45 | 42 s |
| SQLite integration tests (2667) | 479 s | 92 s |

## Alternatives considered

- **A target folder shared by the worktrees**: cargo compares file dates on relative paths, and
  ran one checkout's binary for another in a two-project reproduction.
- **`-Zthreads=8`** (parallel rustc): a full build of the crate in 75 s instead of 160 s, but some
  full builds stalled, and it gains nothing on an incremental one.
- **Splitting the crate**: conflicts with every upstream merge.

## Trade-offs accepted

- The wrapper sets `RUSTC_BOOTSTRAP=1` for our crates, for one unstable flag. The release image
  does not use it (`.dockerignore`).
- The clone needs btrfs, XFS or APFS; elsewhere the first build stays cold.

## Update of 2026-12-28

The tests are gone, and with them `FAST_TESTS` and the SQLite template. The fork no longer merges from
upstream, so splitting the crate is open again (`docs/CHOIX-TECHNIQUES.md`). Three cheaper steps came first:

- **One binary, no library.** The compiler wrote out the metadata of a library nobody linked to. It also took
  every `pub` item for an API, so it could not report dead code; it now does.
- **axum without its default `tower-log`**, which turned on `tracing/log` and doubled the code of each log call.
- **No `--all-targets`**: there is no test target to check.
