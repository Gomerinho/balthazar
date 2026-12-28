import { useState } from 'react'
import type { FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Text } from '@astryxdesign/core/Text'
import { ConnectorField, ConnectorSubmit } from '@/components/sync/ConnectorControls'
import {
  useDisableAmexAutoReconnect,
  useEnableAmexAutoReconnect,
  useProviderStatus,
} from '@/features/sync/hooks'
import { extractErrorMessage } from '@/lib/errors'

/**
 * Opt-in "automatic reconnection" of the AMEX session. Shown on an install that reports
 * `autoReconnect` (one with the remote browser), to a connected member or to one whose
 * session lapsed but still holds a stored login (a relogin that needs a code or failed
 * temporarily keeps it), so the member can always opt out. The stored password is write-only:
 * the API never returns it, so the form always starts empty. Hiding the card unmounts the form,
 * so a password typed before the session lapsed is not kept for when it comes back.
 */
export function AmexAutoReconnect() {
  const status = useProviderStatus('amex')
  const stored = status.data?.autoReconnect
  if (stored === undefined || (!stored && status.data?.isActive !== true)) return null
  return <AutoReconnectCard stored={stored} />
}

function AutoReconnectCard({ stored }: { stored: boolean }) {
  const { t } = useTranslation()
  const enable = useEnableAmexAutoReconnect()
  const disable = useDisableAmexAutoReconnect()
  const [editing, setEditing] = useState(false)
  const [login, setLogin] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState<string | null>(null)

  const busy = enable.isPending || disable.isPending
  const failure = (value: unknown) =>
    setError(extractErrorMessage(value, t('sync.amex.autoReconnect.error')))

  const closeForm = () => {
    setError(null)
    setEditing(false)
    setLogin('')
    setPassword('')
  }

  const onToggle = (checked: boolean) => {
    setError(null)
    if (checked) {
      setEditing(true)
      return
    }
    if (editing) {
      closeForm()
      return
    }
    disable.mutate(undefined, { onError: failure })
  }

  const onSubmit = (event: FormEvent) => {
    event.preventDefault()
    setError(null)
    if (!login.trim() || !password.trim()) return
    enable.mutate({ login: login.trim(), password }, { onSuccess: closeForm, onError: failure })
  }

  return (
    <Card padding={4}>
      <div className="flex flex-col gap-4">
        <CheckboxInput
          label={t('sync.amex.autoReconnect.label')}
          value={stored || editing}
          onChange={onToggle}
          isDisabled={busy}
        />
        {editing && (
          <form onSubmit={onSubmit} className="flex flex-col gap-4">
            <ConnectorField
              id="amex-auto-reconnect-login"
              label={t('sync.amex.autoReconnect.login')}
              kind="text"
              value={login}
              onChange={(value) => {
                setError(null)
                setLogin(value)
              }}
              maxLength={100}
              disabled={busy}
            />
            <ConnectorField
              id="amex-auto-reconnect-password"
              label={t('sync.amex.autoReconnect.password')}
              kind="password"
              value={password}
              onChange={(value) => {
                setError(null)
                setPassword(value)
              }}
              maxLength={200}
              disabled={busy}
            />
            <Text type="supporting" color="secondary">
              {t('sync.amex.autoReconnect.notice')}
            </Text>
            <div className="flex flex-wrap gap-2">
              <ConnectorSubmit
                busy={enable.isPending}
                label={t('sync.amex.autoReconnect.save')}
                busyLabel={t('sync.amex.autoReconnect.saving')}
              />
              <Button
                type="button"
                label={t('common.cancel')}
                variant="secondary"
                onClick={closeForm}
                isDisabled={busy}
              />
            </div>
          </form>
        )}
        {error && <Banner status="error" title={error} role="alert" />}
      </div>
    </Card>
  )
}
