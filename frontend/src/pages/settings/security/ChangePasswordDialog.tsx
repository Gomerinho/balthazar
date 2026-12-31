import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { FieldToggle, PasswordField } from '@/components/shared/AuthFields'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useChangePassword } from '@/features/mfa/hooks'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { SecurityDialog } from './SecurityDialog'

/** The bounds `POST /auth/change-password` checks. */
const MIN_LENGTH = 8
const MAX_LENGTH = 128

/** Changes the password. The server signs every other device out; this browser stays signed in. */
export function ChangePasswordDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange}>
      <ChangePasswordForm close={() => onOpenChange(false)} />
    </SecurityDialog>
  )
}

function ChangePasswordForm({ close }: { close: () => void }) {
  const { t } = useTranslation()
  const change = useChangePassword()
  const [currentPassword, setCurrentPassword] = useState('')
  const [newPassword, setNewPassword] = useState('')
  const [confirmation, setConfirmation] = useState('')
  const [revealed, setRevealed] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // The button is never greyed out: a press says under each field what is missing.
  const [attempted, setAttempted] = useState(false)
  const tooShort = newPassword.length < MIN_LENGTH
  const mismatch = newPassword !== confirmation

  const handleSubmit = async (e: React.SubmitEvent) => {
    e.preventDefault()
    if (change.isPending) return
    if (!currentPassword || tooShort || mismatch) {
      setAttempted(true)
      return
    }
    setError(null)
    try {
      await change.mutateAsync({ currentPassword, newPassword }, { onSuccess: close })
      toast.success(t('settings.password.changed'))
    } catch (err: unknown) {
      if (getErrorStatus(err) === 401) setError(t('settings.password.wrongCurrent'))
      else setError(formatApiError(err, t))
    }
  }

  return (
    <form className="contents" noValidate onSubmit={handleSubmit}>
      <DialogLayout
        title={t('settings.password.change')}
        subtitle={t('settings.password.description')}
        onClose={close}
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
              label={t('settings.password.submit')}
              variant="primary"
              isLoading={change.isPending}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        <PasswordField
          label={t('settings.currentPassword')}
          value={currentPassword}
          onChange={setCurrentPassword}
          autoFocus
          revealed={revealed}
          error={attempted && !currentPassword ? t('auth.passwordMissing') : undefined}
        />
        <PasswordField
          label={t('settings.password.new')}
          description={t('activation.passwordHint')}
          value={newPassword}
          onChange={setNewPassword}
          autoComplete="new-password"
          maxLength={MAX_LENGTH}
          revealed={revealed}
          error={attempted && tooShort ? t('activation.errors.passwordTooShort') : undefined}
        />
        <div className="flex flex-col gap-2">
          <PasswordField
            label={t('settings.password.confirm')}
            value={confirmation}
            onChange={setConfirmation}
            autoComplete="new-password"
            maxLength={MAX_LENGTH}
            revealed={revealed}
            error={
              attempted && !tooShort && mismatch
                ? t('activation.errors.passwordMismatch')
                : undefined
            }
          />
          <FieldToggle
            label={revealed ? t('activation.hidePasswords') : t('activation.showPasswords')}
            onClick={() => setRevealed((v) => !v)}
          />
        </div>
      </DialogLayout>
    </form>
  )
}
