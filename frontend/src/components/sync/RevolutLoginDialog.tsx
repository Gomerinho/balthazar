import { useTranslation } from 'react-i18next'
import { RemoteLoginDialog } from '@/components/sync/RemoteLoginDialog'

interface RevolutLoginDialogProps {
  processId: string
  onCancel: () => void
}

/** Revolut's sign-in page: a phone number, a passcode, then an approval in the Revolut app. */
export function RevolutLoginDialog({ processId, onCancel }: RevolutLoginDialogProps) {
  const { t } = useTranslation()
  return (
    <RemoteLoginDialog
      processId={processId}
      wsPath="/api/revolut/webview/view"
      title={t('sync.revolut.webview.remoteWaiting')}
      digits={{
        hint: t('sync.revolut.webview.phoneHint'),
        placeholder: t('sync.revolut.webview.phonePlaceholder'),
      }}
      onCancel={onCancel}
    />
  )
}
