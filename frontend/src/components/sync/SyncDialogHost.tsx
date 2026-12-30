import { Suspense } from 'react'
import { lazyWithRetry } from '@/lib/chunk-reload'
import { useSyncDialogStore } from '@/stores/sync-dialog-store'

const SyncAllModal = lazyWithRetry(() =>
  import('./SyncAllModal').then((m) => ({ default: m.SyncAllModal })),
)

/** Mounted only while the dialog is open or finishing a sync, so a closed one polls no bank. */
export function SyncDialogHost() {
  const { isOpen, account, isSyncing, close, setSyncing } = useSyncDialogStore()
  if (!isOpen && !isSyncing) return null
  return (
    <Suspense fallback={null}>
      <SyncAllModal
        open={isOpen}
        account={account}
        onOpenChange={(open) => !open && close()}
        onActiveSyncChange={setSyncing}
      />
    </Suspense>
  )
}
