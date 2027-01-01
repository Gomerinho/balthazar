-- Track when an account's cash pocket was last read and how many consecutive syncs failed to read
-- its cash, so one transient failure stays quiet while repeated failures clearly surface stale cash.
ALTER TABLE account ADD COLUMN cash_synced_at TEXT;
ALTER TABLE account ADD COLUMN cash_sync_failures INTEGER NOT NULL DEFAULT 0 CHECK (cash_sync_failures >= 0);

-- Backfill cash_synced_at for existing accounts that already carry a synced cash_balance.
UPDATE account
SET cash_synced_at = last_synced_at
WHERE cash_balance IS NOT NULL AND last_synced_at IS NOT NULL;
