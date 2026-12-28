import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Key, ShieldCheck, ShieldSlash } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { useMfaStatus } from '@/features/mfa/hooks'
import { ActionRow } from './ActionRow'
import { ChangePasswordDialog } from './ChangePasswordDialog'
import { MfaDisableDialog } from './MfaDisableDialog'
import { MfaEnrollDialog } from './MfaEnrollDialog'
import { RecoveryCodesDialog } from './RecoveryCodesDialog'
import { SessionsList } from './SessionsList'

/**
 * Security: the password, the two-factor authentication, and the devices that stay signed in, one
 * card each.
 */
export function SecuritySection() {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col gap-6">
      <PasswordCard />
      <TwoFactorCard />
      <Card padding={5}>
        <CardHeader title={t('settings.sessions')} help={t('settings.sessionsDescription')} />
        <SessionsList />
      </Card>
    </div>
  )
}

function PasswordCard() {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)

  return (
    <Card padding={5}>
      <CardHeader title={t('auth.password')} />
      <div className="@container">
        <ActionRow label={t('settings.password.change')} description={t('settings.password.hint')}>
          <Button
            label={t('settings.password.submit')}
            variant="secondary"
            size="sm"
            onClick={() => setOpen(true)}
            className="picsou-touch-hit"
          />
        </ActionRow>
      </div>
      <ChangePasswordDialog open={open} onOpenChange={setOpen} />
    </Card>
  )
}

/**
 * Two-factor authentication: whether it is on, the recovery codes left, and the one action that
 * matters now, turning it on being the screen's primary action while it is off.
 */
function TwoFactorCard() {
  const { t } = useTranslation()
  const { data: status, isLoading } = useMfaStatus()
  const [enrollOpen, setEnrollOpen] = useState(false)
  const [disableOpen, setDisableOpen] = useState(false)
  const [regenerateOpen, setRegenerateOpen] = useState(false)
  const enabled = status?.enabled === true

  return (
    <Card padding={5}>
      <CardHeader title={t('settings.mfaStatus')} help={t('settings.mfaHint')} />
      {isLoading ? (
        <Skeleton height={44} />
      ) : (
        <div className="@container">
          <ActionRow
            icon={enabled ? ShieldCheck : ShieldSlash}
            label={
              <Badge
                variant={enabled ? 'success' : 'neutral'}
                label={enabled ? t('settings.mfaEnabled') : t('settings.mfaDisabled')}
              />
            }
            description={
              enabled
                ? t('settings.mfaRecoveryCodesRemaining', {
                    count: status?.remainingRecoveryCodes ?? 0,
                  })
                : undefined
            }
          >
            {enabled ? (
              <>
                <Button
                  label={t('settings.mfaRegenerate')}
                  icon={<Icon icon={Key} />}
                  variant="secondary"
                  size="sm"
                  onClick={() => setRegenerateOpen(true)}
                  className="picsou-touch-hit"
                />
                <Button
                  label={t('settings.mfaDisable')}
                  variant="secondary"
                  size="sm"
                  onClick={() => setDisableOpen(true)}
                  className="picsou-touch-hit"
                />
              </>
            ) : (
              <Button
                label={t('settings.mfaEnable')}
                variant="primary"
                size="sm"
                onClick={() => setEnrollOpen(true)}
                className="picsou-touch-hit"
              />
            )}
          </ActionRow>
        </div>
      )}

      <MfaEnrollDialog open={enrollOpen} onOpenChange={setEnrollOpen} />
      <MfaDisableDialog open={disableOpen} onOpenChange={setDisableOpen} />
      <RecoveryCodesDialog open={regenerateOpen} onOpenChange={setRegenerateOpen} />
    </Card>
  )
}
