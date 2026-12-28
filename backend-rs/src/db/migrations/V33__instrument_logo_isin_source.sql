-- A mark is now asked for by ISIN first (market/instrument_logos.rs): isin_answered_at says when
-- that source last answered for the ticker, with a mark or with "none".
--
-- The marks stored until now came from Yahoo's quote page, some of them another company's. Setting
-- attempted_at back makes every ticker with an ISIN due at once; its mark stays until a better one
-- replaces it. PostgreSQL: backend-rs/migrations/V187__instrument_logo_isin_source.sql.
ALTER TABLE instrument_logo ADD COLUMN isin_answered_at TEXT;
UPDATE instrument_logo SET attempted_at = '1970-01-01T00:00:00.000000Z';
