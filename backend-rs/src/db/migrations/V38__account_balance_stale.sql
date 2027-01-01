-- Remember when the last sync left an account's balance out so the screen can say it is not up to date.
ALTER TABLE account ADD COLUMN balance_stale INTEGER NOT NULL DEFAULT 0 CHECK (balance_stale IN (0, 1));
