# The backend is one crate with checked layers

> 2026-12-29

## Context

Most top-level modules of `backend-rs/src` depended on each other in loops and nothing refused a new one.
Traits stood where a direct call would do, with defaults that answered nothing and copies of the other
side's types. A bank connector was named by hand in about a dozen files.

## Decision

- **Layers.** A module names modules of its own layer and of the layers below, with no cycle inside a
  layer. The table in [ARCHITECTURE.md](../ARCHITECTURE.md#layers) is what the check reads, so there is no
  second copy.
- **Check.** `make check-layers`, part of `make check`, reads the paths written in the sources. It tolerates
  no violation. The one exception is `AppState`, outside the layers that page lists as doing without it.
- **Traits.** The rule is the one of
  [Ports only for swappable providers](./2026-11-02-ports-only-for-swappable-providers.md), as amended:
  two real implementations, or a direct call that would break the layers. `budget::ai_job::AiCategorizer`
  is of the second kind too: `ai` names `budget`.
- **Connectors.** Who a bank is (`BankSpec`, in `ledger/sidecar.rs`) and what it does
  (`connectors/registry.rs`, a struct of functions) are declared once each, and the lists of banks read
  those two. [How to add one](../features/bank-sync.md#adding-a-bank-connector). What a connector may store
  is in [its own decision](./2026-12-29-sidecar-session-rules-in-rust.md).

## Trade-offs

- A script, not a compiler boundary. It does not see a path a macro builds when it expands, nor what is
  reached through a value (`state.field.method()`), so a module that takes `AppState` can use anything in
  it unseen. Splitting into crates would close that; `AppState` would first have to leave every layer that
  still names it.
- A connector is declared in two files: `ledger` and `accounts` are below `connectors` and cannot read its
  registry.
