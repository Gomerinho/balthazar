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
  own crates' outputs. `make check` and `make dev` save it.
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
upstream, so splitting the crate was open again (decided below: no). Three cheaper steps came first:

- **One binary, no library.** The compiler wrote out the metadata of a library nobody linked to. It also took
  every `pub` item for an API, so it could not report dead code; it now does.
- **axum without its default `tower-log`**, which turned on `tracing/log` and doubled the code of each log call.
- **No `--all-targets`**: there is no test target to check.

## Update of 2026-12-29

The first `cargo build` of a new worktree still compiled the whole crate. The shared cache was saved only by
`make check`, whose clippy run never fills the build's incremental cache, and each save replaced the cache with
one worktree's folder: the newest build in it dated from the previous version.

- **`make dev` saves too**, in the background, once the build succeeds. It then starts the binary itself:
  `cargo run` would wait for the lock the save holds.
- **A clone takes the newest incremental folder of each crate**, from the worktree or from the shared cache, so
  a clippy run no longer drops a build, nor the reverse.
- **Stale incremental folders are left out**: the last two of each crate are kept for builds, two for clippy,
  none older than 30 days. The compiled dependencies (`build/`) are not pruned; they grow when one changes.

| from the shared cache alone | before | after |
|---|---|---|
| first `cargo build` of a new worktree | 142 s | 15 s |
| the same, with one source file changed | not measured | 29 s |
| first clippy of a new worktree | 10 s | 10 s |
| incremental folders in the cache | 31 GB | 4.2 GB, same after each save |

## Second update of 2026-12-29: the crate is not split

**Decision: no split.** Look at it again when, on the development PC, the median `cargo build` after a change
passes 30 s or the median clippy passes 20 s, with the `codegen-units` setting below already in place.

Measured on 8 cores and 12 GB, warm cache, one build at a time. Each run adds one to three statements to a
function body, then times the command. Median, then the lowest and highest run, in seconds.

| after a change in | `cargo build` | clippy | `cargo build`, 4096 units (trial) |
|---|---|---|---|
| `ledger` | 23.9 (12.9 to 29.4), 5 runs | 8.8 (8.5 to 9.5), 5 runs | 15.1 (14.6 to 16.2) |
| `connectors` | 23.7 (19.1 to 25.9) | 10.0 (9.7 to 10.3) | 16.5 (16.4 to 17.0) |
| `native_sidecars` | 20.4 (18.0 to 27.0), 4 runs | 8.8 (8.4 to 10.1), 4 runs | 10.2 (10.1 to 15.9) |
| `mcp` | 19.1 (12.5 to 19.2) | 8.5 (8.4 to 8.6) | 10.1 (9.9 to 10.3) |

Three runs unless stated. `ledger` alone was measured for the other two:

| | seconds |
|---|---|
| `cargo build --release` after a change | 50.8 (48.6 to 70.2) |
| the same from an empty folder, dependencies included, one run | 313 |
| `make check` after a change | 16.0 (15.7 to 16.1) |
| `make check` with nothing changed | 7.9 (7.7 to 16.0) |

### Where the time goes

`--timings` shows a single unit, `picsou`. `-Ztime-passes` on a 24 s build after a change in `ledger`:

| | seconds |
|---|---|
| macros, names, types, borrows, incremental cache: paid whatever the change | about 8 |
| code generation | 15.5 |
| linking | 0.5 |

- **Linking is not the problem.** The same link three times, debug: mold 0.5 s, the `rust-lld` that ships with
  rustc 0.5 s, GNU ld 5.7 s. The PC already uses mold, from the user's own cargo settings, so nothing is set here.
- **Code generation redoes far too much.** rustc merges the crate's 2,100 or so units to fit in 256, by size. One
  `if` added to one function reshuffled the merge: 189 of 256 object files were rewritten. With
  `codegen-units = 4096` nothing is merged, and 3 were. One of the three is a 22 MB unit where rustc puts the
  destructors of the whole crate; it alone takes about 3 s.
- **Memory** peaks at 3.3 GB after a change in dev, 4.7 GB for the cold release build.

### What a split would bring (estimated, not tried)

Changing a function body in a low crate changes that crate's hash, so cargo runs rustc again on every crate above.
A build that generates no code (a comment added at the end of a file) takes 9.5 to 11 s: that is the price of
going through the 167,000 lines again, and clippy pays the same. Taking it as proportional to the lines:

| crates taken out | change in `mcp` | change in a crate taken out |
|---|---|---|
| base and `native_sidecars` (22 % of the lines) | clippy 8.5 → about 7 s | no real gain, the rest is checked again |
| also `ledger`, `http`, identity, `market` (about 40 %) | clippy 8.5 → about 5 s | the same |

Most of the build time a split would save comes from the merge above, which one line removes. What is left is a
few seconds, on the high layers only, for moving `AppState`, the macros that write `crate::db::` paths and the
dead code check.

### Next step

In `backend-rs/Cargo.toml`, not done here:

```toml
[profile.dev.package.picsou]
codegen-units = 4096
```

It costs one full build of the crate (125 s) when it arrives. The binary keeps its size (118 MB). It brings nothing to the
release build (52.4 s, 50.5 to 102.9), so it stays out of that profile.

Not measured: the image build of `make deploy`, which has its own cache and linker; a changed type or
signature, which reaches more code than a function body; two worktrees building at once; a real split.
