# SQLite migrations

`../schema.sql` is version 1. It and every file here are frozen once released: a database keeps the
checksum of what it applied, and the app refuses to start when one differs.

`make new-migration NAME=<slug>` creates `V<n>__<slug>.sql` with the next number. Nothing else to
register: the build finds the file, refuses a number used twice, and checks every `sql!` query against
the new schema.

- A script runs in one transaction, foreign keys on.
- A script that contains `DROP TABLE` rebuilds a table (new table, copy, drop, rename: what SQLite asks
  for beyond `ADD COLUMN`). It runs with foreign keys off, then `PRAGMA foreign_key_check` must find
  nothing, or it is rolled back.
- Amounts are `TEXT`, never `REAL`, compared and summed with the `dec_*` functions. A new decimal column
  also gets its number of decimals in `decimal_column_scale` (`../decimal.rs`).
