# What a bank may store in `sidecar_session` is checked in Rust

> 2026-12-29

`sidecar_session` has no CHECK naming a bank (migration V35). The connector registry says which columns a
connector fills (`Sessions::Shared`), `SidecarBank` which error codes it has, and every write in
`connectors/sidecar/session.rs` is held to both. What names no bank stays in the table: the status values,
`FAILED` with its error, uniqueness, the foreign key.

**Why.** SQLite cannot alter a CHECK: V17, V19, V21 and V23 each rebuilt the table to add or change a bank.

**Given up.** The database no longer refuses a row written around the app. An imported archive whose database
was edited by hand used to fail its integrity check on these rules; it is now accepted.

**Going back.** A version older than V35 refuses to start on a migrated database: restore the backup taken
before the update, or the one `make deploy` puts back by itself when the new version does not answer.
