import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { IconButton } from '@astryxdesign/core/IconButton'
import { ArrowsClockwiseIcon } from '@phosphor-icons/react'
import { useSyncDialogStore } from '@/stores/sync-dialog-store'
import type { Account } from '@/types/api'

function SyncGlyph() {
  const isSyncing = useSyncDialogStore((s) => s.isSyncing)
  return (
    <span className={isSyncing ? 'flex motion-safe:animate-spin' : 'flex'}>
      <Icon icon={ArrowsClockwiseIcon} />
    </span>
  )
}

/** The app frame's sync button, on every page. It turns while a sync runs, and opens its progress. */
export function SyncIconButton() {
  const { t } = useTranslation()
  const isSyncing = useSyncDialogStore((s) => s.isSyncing)
  const open = useSyncDialogStore((s) => s.open)
  const label = t(isSyncing ? 'sync.all.running' : 'sync.all.title')
  return (
    <IconButton
      data-testid="header-sync-button"
      label={label}
      tooltip={label}
      icon={<SyncGlyph />}
      variant="ghost"
      onClick={() => open()}
      className="picsou-touch-hit shrink-0"
    />
  )
}

/**
 * A page header's sync button. Without an account it shows from 1024 px only: below that, the top
 * bar has the same button on every page. With one, it syncs that account's connection at once.
 */
export function SyncButton({ account, testId }: { account?: Account; testId?: string }) {
  const { t } = useTranslation()
  const open = useSyncDialogStore((s) => s.open)
  return (
    <span className={account ? 'flex' : 'hidden rounded-lg bg-background lg:flex'}>
      <Button
        data-testid={testId}
        label={t('dashboard.syncAccounts')}
        icon={<SyncGlyph />}
        variant="secondary"
        onClick={() => open(account)}
      />
    </span>
  )
}
