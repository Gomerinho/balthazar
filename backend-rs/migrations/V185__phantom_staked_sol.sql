-- A coin the Solana wallets read (sync/wallets/solana.rs); mirrored in db/sqlite/seed.rs.
INSERT INTO crypto_asset (ticker, coingecko_id, name, source) VALUES
    ('PSOL', 'phantom-staked-sol', 'Phantom Staked SOL', 'CURATED')
ON CONFLICT (ticker) DO UPDATE
    SET coingecko_id = EXCLUDED.coingecko_id, name = EXCLUDED.name, source = EXCLUDED.source;
