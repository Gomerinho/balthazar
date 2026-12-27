-- Until now a deposit of SOL into staking was stored as SOL sent, and its way back as SOL received.
-- A Solana row without a type is read again at the next sync and corrected
-- (sync/wallets/solana_history.rs). SQLite counterpart:
-- backend-rs/src/db/sqlite/migrations/V32__solana_rows_read_again.sql.
UPDATE "transaction" SET type = NULL
WHERE type IN ('ONCHAIN_IN', 'ONCHAIN_OUT') AND external_id LIKE 'sol!_%' ESCAPE '!';
