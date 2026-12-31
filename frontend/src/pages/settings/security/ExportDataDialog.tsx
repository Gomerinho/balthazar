import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Switch } from '@astryxdesign/core/Switch'
import { Text } from '@astryxdesign/core/Text'
import { DownloadSimpleIcon } from '@phosphor-icons/react'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useExportData } from '@/features/export/hooks'
import { useMfaStatus } from '@/features/mfa/hooks'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { SecurityDialog } from './SecurityDialog'
import { CodeField, PasswordField } from '@/components/shared/AuthFields'

/**
 * GDPR self-service data export. Asks the user for re-auth (TOTP if 2FA is
 * on, current password otherwise) and an opt-in toggle for the historical
 * balance snapshots (off by default — they can dwarf the rest of the
 * archive).
 * On success the browser starts downloading a ZIP and the dialog closes.
 * Each opening starts from empty fields (SecurityDialog).
 */
export function ExportDataDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange}>
      <ExportDataForm close={() => onOpenChange(false)} />
    </SecurityDialog>
  )
}

function ExportDataForm({ close }: { close: () => void }) {
  const { t } = useTranslation()
  const { data: mfaStatus } = useMfaStatus()
  const exportMutation = useExportData()

  const [password, setPassword] = useState('')
  const [totpCode, setTotpCode] = useState('')
  const [includeBalanceSnapshots, setIncludeBalanceSnapshots] = useState(false)
  const snapshotsHintId = useId()
  const [error, setError] = useState<string | null>(null)
  const usesCode = mfaStatus?.enabled === true
  const ready = usesCode ? totpCode.length === 6 : password.length > 0
  // The button is never greyed out: a press says under each field what is missing.
  const [attempted, setAttempted] = useState(false)

  const frame = {
    title: t('settings.exportTitle'),
    subtitle: t('settings.exportDesc'),
    onClose: close,
  }

  const handleSubmit = async (e: React.SubmitEvent) => {
    e.preventDefault()
    if (exportMutation.isPending) return
    if (!ready) {
      setAttempted(true)
      return
    }
    setError(null)
    try {
      await exportMutation.mutateAsync(
        {
          reAuth: usesCode ? { totpCode } : { password },
          includeBalanceSnapshots,
        },
        { onSuccess: close },
      )
    } catch (err: unknown) {
      const status = getErrorStatus(err)
      if (status === 401) setError(t('settings.exportInvalidCredentials'))
      else if (status === 429) setError(t('settings.exportRateLimited'))
      else setError(formatApiError(err, t))
    }
  }

  return (
    // `contents`: the form draws no box, so the layout keeps its header and footer in place.
    <form className="contents" noValidate onSubmit={handleSubmit}>
      <DialogLayout
        {...frame}
        error={error}
        footer={
          <DialogActions>
            <Button
              label={t('common.cancel')}
              variant="secondary"
              onClick={close}
              className="picsou-touch-hit"
            />
            <Button
              type="submit"
              label={t('settings.exportDownload')}
              icon={<Icon icon={DownloadSimpleIcon} />}
              variant="primary"
              isLoading={exportMutation.isPending}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        {usesCode ? (
          <CodeField
            value={totpCode}
            onChange={setTotpCode}
            autoFocus
            error={attempted && totpCode.length !== 6 ? t('auth.mfaCodeMissing') : undefined}
          />
        ) : (
          <PasswordField
            label={t('settings.currentPassword')}
            value={password}
            onChange={setPassword}
            autoFocus
            error={attempted && !password ? t('auth.passwordMissing') : undefined}
          />
        )}
        {/* The switch on the right, level with its label as in Appearance: Astryx's own
            description would centre it on the label and hint together. */}
        <div className="flex items-start justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-1">
            <Text weight="medium">{t('settings.exportIncludeSnapshots')}</Text>
            <Text id={snapshotsHintId} type="supporting" color="secondary">
              {t('settings.exportIncludeSnapshotsHint')}
            </Text>
          </div>
          <Switch
            label={t('settings.exportIncludeSnapshots')}
            isLabelHidden
            aria-describedby={snapshotsHintId}
            value={includeBalanceSnapshots}
            onChange={setIncludeBalanceSnapshots}
          />
        </div>
      </DialogLayout>
    </form>
  )
}
