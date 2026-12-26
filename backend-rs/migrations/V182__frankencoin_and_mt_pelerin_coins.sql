-- Coins the EVM wallets read (sync/wallets/evm.rs); mirrored in db/sqlite/seed.rs.
INSERT INTO crypto_asset (ticker, coingecko_id, name, source) VALUES
    ('ZCHF', 'frankencoin', 'Frankencoin', 'CURATED'),
    ('MPS', 'mt-pelerin-shares', 'Mt Pelerin Shares', 'CURATED')
ON CONFLICT (ticker) DO UPDATE
    SET coingecko_id = EXCLUDED.coingecko_id, name = EXCLUDED.name, source = EXCLUDED.source;
