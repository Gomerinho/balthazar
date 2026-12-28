//! Cargo sees an edited migration, not a new file in the folder: `migrations!()` and `sql!` need both.
fn main() {
    println!("cargo::rerun-if-changed=src/db/sqlite/migrations");
}
