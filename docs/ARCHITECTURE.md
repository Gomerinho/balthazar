# Architecture

```
browser ── backend-rs (one process, :8080) ── picsou.db (SQLite)
              │  serves the built frontend, /api, /mcp, /oauth2
              ├── bank and market APIs, called directly
              └── services/*-auth, one container per bank that needs a browser to sign in
```

## Backend (`backend-rs/src`)

One crate, one folder per domain. Each folder registers its routes in its `mod.rs`.

| Folder | What |
|---|---|
| `accounts`, `ledger` | accounts, holdings, transactions, daily balances, dashboard, analysis |
| `budget`, `ai` | budgets, categories, rules, recurring payments, categorisation by a model |
| `wealth` | goals, savings, loans between people, property, SCPI, dividends |
| `market` | prices, exchange rates, metals, instrument data |
| `sync` | Enable Banking, exchanges, wallets, IBKR, SimpleFIN, Wise, Yomoni, Louve, Finary |
| `connectors` | the routes of the scraped banks and the client that calls `services/` |
| `native_sidecars` | the scraped banks written in Rust: BoursoBank, CIC, CMES, DEGIRO, Linxea, Natixis, Sofidy |
| `transfer` | file imports, exports, the encrypted archive |
| `identity`, `auth`, `setup_auth` | sign-in, sessions, 2FA, access keys, OAuth2 server for MCP, setup wizard |
| `mcp` | the MCP server on `/mcp` |
| `family`, `admin`, `jobs` | members and sharing, instance settings, schedulers |
| `db`, `http`, `crypto` | SQLite and migrations, headers and rate limits, encryption at rest |

`routes.rs` lists every route and builds the router, with its guards in `routes/`, `wiring.rs` plugs in the few
adapters a module needs where it cannot call the other side directly ([why](decisions/2026-11-02-ports-only-for-swappable-providers.md)), `config.rs` reads the
environment, `sidecars.tsv` names each sidecar and its address, `docs/API.md` describes the endpoints.
A `native://` address in `sidecars.tsv` means the bank runs in the process. Comments that name a class
such as `SyncService` come from the Java version this replaced.

A bank connector is declared twice and no more: who it is (`SidecarBank` in `ledger/sidecar.rs`: codes, names,
accounts) and what it does (`connectors/registry.rs`: routes, sync, removal, recovery, cleanups). Lists of
banks read these; a new one that names banks by hand should read them too.
[Adding a bank](features/bank-sync.md#adding-a-bank-connector) says what else it needs.

The database names no bank. What a connector may store in `sidecar_session` is its `Sessions::Shared` columns in
the registry and its error codes in `SidecarBank`, checked on every write, all of which are in
`connectors/sidecar/session.rs`. A new bank needs no migration for it
([decision](decisions/2026-12-29-sidecar-session-rules-in-rust.md)).

### Layers

A module is a file or folder at the top of `backend-rs/src`. It names modules of its own layer and of the
layers below, never of a layer above, and inside a layer there is no cycle. Lowest first:

| Layer | Modules |
|---|---|
| base | `clock`, `logging`, `single_flight`, `env`, `config`, `crypto`, `error`, `db` |
| http | `http` |
| identity | `auth`, `identity`, `setup_auth` |
| ledger | `ledger`, `native_sidecars` |
| domains | `market`, `accounts`, `budget`, `wealth`, `ai` |
| sources | `connectors`, `sync`, `transfer` |
| features | `family`, `admin`, `jobs`, `mcp` |
| assembly | `actuator`, `routes`, `wiring`, `app`, `main` |

One exception: a module may name `AppState` and `Inner` of `app`, a higher layer, because they are the
assembled application, which every handler receives. The layers of the next sentence may not, and their
functions are passed what they use. `make check-layers` reads that sentence.

Layers without `AppState`: `base`, `ledger`.

`make check-layers`, part of `make check`, reads this table: a new module goes in it, and a violation
fails. The check reads the paths written in the sources, macro calls and attributes included. It does not
see a path a macro builds when it expands, nor what is reached through a value (`state.field.method()`)
without naming its module ([why](decisions/2026-12-29-backend-layers.md)).

## Frontend (`frontend/src`)

`features/<domain>/` holds the API calls and TanStack Query hooks, `pages/` the screens, `components/` what
they share, `stores/` the little state that is not server data (Zustand), `types/api.gen.ts` the shape
of each request and response, written by `make types` from the Rust structs, and `types/api.ts` the names the
screens use for them. Conventions:
[conventions/frontend.md](conventions/frontend.md).

## Sidecars (`services`)

FastAPI apps that share `services/base`: a plain Python image (Amex, Crédit Agricole, Revolut), one with
Chromium, one with Camoufox. They hold a session, read and never pay. The app talks to them with
`APP_SIDECAR_API_KEY`.

## Rules that hold everywhere

- Every financial row belongs to a member, and every query filters on the member `Auth` gives.
- Migrations own the schema ([conventions/database.md](conventions/database.md)).
- Fetch first, then write: one SQLite writer, never held during a network call.
- Bank sessions, API keys and secrets are encrypted with AES-256-GCM. Losing `CRYPTO_ENCRYPTION_KEY`
  means connecting every bank again.
- A trait separates two real implementations, or stands where a direct call would break the layers
  ([decision](decisions/2026-11-02-ports-only-for-swappable-providers.md)).
