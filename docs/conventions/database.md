# Convention: Database

## Schema ownership

**Migrations own the schema.** The backend never creates or alters a table outside a migration.
It applies the pending migrations at startup (`backend-rs/src/db/migrate.rs`): the frozen
`schema.sql` baseline, then `backend-rs/src/db/migrations/`
([how to add one](../../backend-rs/src/db/migrations/README.md)).

`picsou verify` compares a database with an empty one that just ran every migration.

## Migrations

- `make new-migration NAME=<snake_case>` creates `V{n}__description.sql` with the next number; the build finds
  the file by itself.
- Store `NUMERIC` columns as `TEXT` (never `REAL`, `FLOAT` or `DOUBLE`), and give a
  new one its number of decimals in `decimal_column_scale` (`backend-rs/src/db/decimal.rs`).
- Try it on a copy of a database with data in it: `picsou migrate` then `picsou verify`.
- **Never edit, rename or renumber a migration a deployed database may have applied**, not even a
  comment: rows are matched by version and checksum, and the app refuses to start.

## Rows and queries

A table row is a plain struct deriving `DbFromRow` next to the queries that use it (for example
`Account` in `backend-rs/src/ledger/model.rs`). Queries go through `crate::db::query`, `query_as`
and `query_scalar`, in SQLite's own SQL with `?n` placeholders. A list is bound once, as JSON:
`id IN (SELECT value FROM json_each(?1))`. `now()`, `least`, `greatest`, the `dec_*` functions and a
`lower`/`upper` that know accents are registered in `backend-rs/src/db/functions.rs`.

Write the statement as `db::query(db::sql!("SELECT ..."))`. The macro prepares it against the schema and
every migration while the crate compiles, so an unknown table or column stops `cargo check` at that line.
A statement assembled at run time (`format!`) is not checked: keep it for the parts that really vary, and
call the route to try it.

`crate::db` is a thin layer over `rusqlite`, which is synchronous: it runs each statement off the async
threads and picks the connection. `query.rs` builds and runs a statement, `value.rs` says how each Rust type is
stored, `engine.rs` holds the connections and the transactions, `error.rs` the one error. A function with
one statement takes `impl DbExec<'_>`; one with several takes `&mut DbHandle<'_>`, which a transaction gives
with `tx.as_handle()` and the database with `db.pool_handle()`. `execute` returns the number of rows changed.

### Key patterns

| Pattern | Convention |
|---------|-----------|
| Monetary values | `TEXT` in SQL, `rust_decimal::Decimal` in Rust. Never `f32` or `f64` |
| Timestamps | `TEXT` (RFC 3339, UTC) in SQL, `chrono::DateTime<Utc>` in Rust, taken from `state.clock` (`clippy.toml` refuses `Utc::now`) |
| Dates | `TEXT` (ISO 8601) in SQL, `chrono::NaiveDate` in Rust |
| Enums | A `crate::db::string_enum!` type in Rust. In SQL, `TEXT` with `CHECK (... IN (...))` |
| Nullable columns | `Option<T>` |
| `created_at`, `updated_at` | set by the query, from the `now` the caller passes |
| Foreign keys | Always `ON DELETE CASCADE` where appropriate |
| Unique constraints | Named: `CONSTRAINT uk_{table}_{columns}` |
| Indexes | Named: `idx_{table}_{columns}`; partial indexes with `WHERE` clause for nullable columns |

## Connection

Settings are read in `backend-rs/src/config.rs` (`DATABASE_URL=sqlite:///path/picsou.db`). The
engine (`backend-rs/src/db/engine.rs`) needs WAL and runs one writer at a time.

`picsou migrate` and `picsou verify` read the server's configuration. `verify` opens the file
read-write, so to check a read-only backup, verify a copy of it.

### One writer on SQLite

`db.begin()` takes the only writer connection until the transaction commits or rolls back.
Reads outside a transaction use the WAL reader pool and are not affected.
There are no row locks: to check then write, read the row again inside the transaction.

- **Fetch first, then write.** Do the outbound calls (a bank or broker API, an ISIN lookup,
  prices, FX rates) before `db.begin()`. Inside a transaction they keep every other write of the
  instance waiting, and a write that waits 30 s fails with `503 DB_BUSY`.
  - A sync fetches everything it writes first, then opens its transaction: see
    `sync/enable_banking/service.rs` (`ask_first`) and `sync/ibkr/service.rs`.
  - **Prices are asked ahead too.** Valuing an account inside a transaction (the day's snapshot,
    the response) reads quotes and rates through `PriceRead`. Collect what the write is about to
    price in a `PriceNeeds` and call `state.ledger.prices.prefetch(&needs, today)` before
    `db.begin()`: the live price service remembers each answer, a miss included, so the same
    lookups inside the transaction are answered from memory. A sync announces what its payload
    brings (the currencies it converts, the tickers its accounts will hold) and the account as
    stored (`valuation::needs_of_external`: a currency or a ticker the member edited, holdings
    the sync leaves alone). A connector built on `SyncTemplate` returns its payload's from
    `SyncStrategy::price_needs`, and the template adds the stored currency and ticker of the
    member's synced accounts (`valuation::account_needs_of_member`); a handler on an existing account reads them with
    `valuation::needs_of`.
  - **A long read uses `db.begin_read()`**, not `db.begin()`: a read-only transaction that sees
    the database as it was at its first read. It is a WAL snapshot on a reader of its
    own, with slots apart from the read pool. The
    data export streams from one, at the pace of its download, without ever holding the writer.
  - What is left to the convention: a write that prices a ticker or a currency it did not
    announce, or whose provider was so slow that a remembered miss (60 seconds) ran out before
    the transaction opened, asks again inside it. The write is slower; its figures are the same.

## JSON serialization

Response types carry `#[serde_with::skip_serializing_none]` (a `null` field is omitted) and
`#[serde(rename_all = "camelCase")]`. Dates and timestamps are ISO-8601 strings.
