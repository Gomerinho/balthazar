import { useEffect, useRef, useState } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Field } from '@astryxdesign/core/Field'
import { Icon } from '@astryxdesign/core/Icon'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Text } from '@astryxdesign/core/Text'
import { ConnectorErrorCard } from './ConnectorDiagnostic'
import type { ReactNode } from 'react'
import type { UseMutationResult, UseQueryResult } from '@tanstack/react-query'
import { ArrowsClockwise, DeviceMobile, type Icon as LucideIcon } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import {
  ConnectorField,
  ConnectorNote,
  ConnectorSessionActions,
  ConnectorStatus,
  ConnectorSubmit,
  ConnectorWaiting,
} from './ConnectorControls'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { useProviderSession } from '@/features/sync/hooks'
import { panelFields, sidecarProviders } from '@/features/sync/providers'
import type { Credentials, PanelProviderId, SecondFactor } from '@/features/sync/providers'
import { extractTypedErrorCode, SIDECAR_PROVIDER_TO_CONNECTOR_ID } from '@/lib/connector-report'
import { useSidecarErrors, isLostRequest } from '@/features/sync/sidecar-errors'
import type { SidecarAuthInitResponse, SidecarSessionStatus } from '@/types/api'

/**
 * `AWAITING_APP` has no form: the provider pushes a notification to its mobile
 * app and the completion request simply stays open until the user approves it.
 * Only reachable when the panel declares {@link SidecarSessionPanelProps.appPush}.
 */
type AuthState = 'IDLE' | 'AWAITING_OTP' | 'AWAITING_APP' | 'ERROR'

/**
 * A single extra choice appended to the login form and merged into the
 * credentials the panel submits, keyed by `id` (for example CIC or Crédit Mutuel).
 */
interface SidecarExtraField {
  id: string
  label: string
  options: { value: string; label: string }[]
  defaultValue: string
}

/**
 * A single optional or required text/numeric input appended to the login form
 * and merged into the initiate payload under `id` when non-empty (e.g.
 * Natixis Interépargne's optional company number for multi-company e-mails).
 */
interface SidecarExtraInput {
  id: string
  label: string
  hint?: string
  maxLength?: number
  digitsOnly?: boolean
  required?: boolean
}

/**
 * How long the panel keeps polling the session once a mobile confirmation's
 * completion request is lost: the backend's own confirmation window (120 s)
 * plus the time to import.
 */
const LOST_CONFIRMATION_WAIT_MS = 150_000
const LOST_CONFIRMATION_POLL_MS = 3_000
export interface SidecarSessionPanelProps {
  /** Entry of `sidecarProviders` whose session this panel drives. */
  provider: PanelProviderId
  /** i18n namespace holding the panel's copy, e.g. `sync.amundi`. */
  translationPrefix: string
  /** Prefix for the form control ids, e.g. `amundi` -> `amundi-login`. */
  fieldIdPrefix: string
  /** Icon shown next to the login field — the provider's own metaphor. */
  loginIcon: LucideIcon
  /** Whether the provider can answer the second factor with a mobile app push. */
  appPush?: boolean
  /**
   * The sidecar keeps the attempt after a wrong SMS code (Crédit Mutuel Épargne Salariale), so
   * the panel stays on the code form for another try instead of starting over.
   */
  otpRetryable?: boolean
  /** An extra login-form choice merged into the initiate payload. */
  extraField?: SidecarExtraField
  /** An extra login-form input merged into the initiate payload when non-empty (e.g. Natixis company number). */
  extraInput?: SidecarExtraInput
  /**
   * Offers the opt-in "remember my credentials" checkbox (CORUM), sent as `remember` with the
   * login, and says in the status card when the status reports `credentialsRemembered`.
   * Unticked by default: nothing is stored unless the user asks.
   */
  rememberCredentials?: boolean
  /**
   * A provider whose table entry has a `reconnect` logs in again from the
   * credentials stored at the last login. It is offered while the status reports
   * `canReconnect`; the second factor then runs as after a typed login, with the
   * user there to approve it. This starts that reconnect as soon as the status
   * allows it, once.
   */
  autoReconnect?: boolean
  /** Called once the auto-reconnect has been considered, whether it started or not. */
  onAutoReconnectStarted?: () => void
  onConnected?: () => void
  /**
   * Replaces the generic "sync succeeded" line once a sync has completed. The SCPI
   * panels use it to report what each fund became, so a sync that applied nothing
   * never reads as a plain success.
   */
  successSummary?: ReactNode
}

/**
 * Login + second factor + sync/disconnect for a browser-sidecar provider
 * (Amundi, Bourse Direct): the backend only queues the import, so the panel
 * polls the session status and surfaces a background failure the same way it
 * surfaces a failed request.
 */
export function SidecarSessionPanel({
  provider,
  translationPrefix,
  fieldIdPrefix,
  loginIcon: LoginIcon,
  appPush = false,
  otpRetryable = false,
  extraField,
  extraInput,
  rememberCredentials = false,
  autoReconnect = false,
  onAutoReconnectStarted,
  onConnected,
  successSummary,
}: SidecarSessionPanelProps) {
  const { t } = useTranslation()
  const [authState, setAuthState] = useState<AuthState>('IDLE')
  const [login, setLogin] = useState('')
  const [password, setPassword] = useState('')
  const [code, setCode] = useState('')
  const [extraValue, setExtraValue] = useState(extraField?.defaultValue ?? '')
  const [extraInputValue, setExtraInputValue] = useState('')
  const [remember, setRemember] = useState(false)
  const [processId, setProcessId] = useState<string | null>(null)
  const [lostConfirmationAt, setLostConfirmationAt] = useState<number | null>(null)
  const [confirmingDisconnect, setConfirmingDisconnect] = useState(false)
  const notifyConnectedOnSuccess = useRef(false)
  const autoReconnectHandled = useRef(false)

  const fields = panelFields[provider]
  const loginDigits = 'loginDigits' in fields ? fields.loginDigits : undefined
  const [minCode, maxCode] = 'otp' in fields ? fields.otp : [4, 10]
  const session = useProviderSession(provider)
  const status = session.status as UseQueryResult<SidecarSessionStatus>
  const initiate = session.initiate as UseMutationResult<
    SidecarAuthInitResponse,
    Error,
    Credentials
  >
  const { reconnect, clear: logout } = session
  const complete = session.complete as UseMutationResult<SidecarSessionStatus, Error, SecondFactor>
  const sync = session.sync as UseMutationResult<SidecarSessionStatus, Error, void>
  const { mutate: completeMutate } = complete

  const key = (suffix: string) => `${translationPrefix}.${suffix}`

  const {
    error,
    setError,
    formatSyncError,
    formatError,
    statusError,
    visibleError,
    visibleErrorCode,
    canReportError,
  } = useSidecarErrors(translationPrefix, status)

  const resetAuth = () => {
    setAuthState('IDLE')
    setProcessId(null)
    setCode('')
    setLostConfirmationAt(null)
  }

  const submitSecondFactor = (id: string, otp?: string) => {
    setError(null)
    completeMutate(
      { processId: id, code: otp },
      {
        onSuccess: (result) => {
          notifyConnectedOnSuccess.current = true
          resetAuth()
          setLogin('')
          setPassword('')
          setExtraInputValue('')
          if (result.syncStatus === 'SUCCESS') {
            notifyConnectedOnSuccess.current = false
            onConnected?.()
          } else {
            void status.refetch()
          }
        },
        onError: (value) => {
          if (appPush && otp === undefined && isLostRequest(value)) {
            // Keep the waiting card: the session status tells whether it went through.
            setLostConfirmationAt(Date.now())
            return
          }
          setError(formatError(value), extractTypedErrorCode(value))
          setCode('')
          if (otpRetryable && extractTypedErrorCode(value) === 'INVALID_OTP') {
            setAuthState('AWAITING_OTP')
            return
          }
          setAuthState('ERROR')
          setProcessId(null)
        },
      },
    )
  }

  /** What follows a login request, typed or from stored credentials: a second factor, or a session. */
  const handleInitResult = (result: SidecarAuthInitResponse) => {
    setPassword('')
    if (result.mfaRequired) {
      if (!result.processId) {
        setError(t(key('errors.formatChanged')), 'UPSTREAM_FORMAT_CHANGED')
        setAuthState('ERROR')
        return
      }
      setProcessId(result.processId)
      if (appPush && result.mfaType === 'APP_PUSH') {
        // Nothing to type: hold the completion request open
        // while the user approves the push on their phone.
        setAuthState('AWAITING_APP')
        submitSecondFactor(result.processId)
        return
      }
      setAuthState('AWAITING_OTP')
      return
    }
    notifyConnectedOnSuccess.current = true
    setLogin('')
    setExtraInputValue('')
    setAuthState('IDLE')
    void status.refetch()
  }

  const handleInitError = (value: unknown) => {
    setPassword('')
    setError(formatError(value), extractTypedErrorCode(value))
    setAuthState('ERROR')
  }

  const startReconnect = () => {
    reconnect.mutate(undefined, { onSuccess: handleInitResult, onError: handleInitError })
  }

  const connected = status.data?.isActive === true
  if (confirmingDisconnect && !connected && !logout.isPending) {
    setConfirmingDisconnect(false)
  }
  const canReconnect =
    'reconnect' in sidecarProviders[provider] && status.data?.canReconnect === true
  const syncStatus = status.data?.syncStatus ?? 'IDLE'
  const isSyncing = syncStatus === 'QUEUED' || syncStatus === 'RUNNING'
  const requestingSync = sync.isPending || isSyncing
  const { refetch: refetchStatus } = status

  useEffect(() => {
    if (lostConfirmationAt === null) return
    const timer = setInterval(() => {
      if (Date.now() - lostConfirmationAt >= LOST_CONFIRMATION_WAIT_MS) {
        setLostConfirmationAt(null)
        setError(t(`${translationPrefix}.errors.appValidationTimeout`), 'APP_VALIDATION_TIMEOUT')
        setAuthState('ERROR')
        setProcessId(null)
        return
      }
      void refetchStatus().then(({ data }) => {
        if (!data?.isActive) return
        setLostConfirmationAt(null)
        setAuthState('IDLE')
        setProcessId(null)
        setLogin('')
        setPassword('')
        setExtraInputValue('')
        if (data.syncStatus === 'SUCCESS') onConnected?.()
        else notifyConnectedOnSuccess.current = true
      })
    }, LOST_CONFIRMATION_POLL_MS)
    return () => clearInterval(timer)
  }, [lostConfirmationAt, onConnected, refetchStatus, setError, t, translationPrefix])

  useEffect(() => {
    if (!autoReconnect || autoReconnectHandled.current || status.isLoading) return
    autoReconnectHandled.current = true
    onAutoReconnectStarted?.()
    if (!connected && canReconnect && authState === 'IDLE') startReconnect()
    // oxlint-disable-next-line react/exhaustive-deps -- startReconnect is a fresh closure every render; the ref makes this run once
  }, [autoReconnect, status.isLoading, connected, canReconnect, authState, onAutoReconnectStarted])

  useEffect(() => {
    if (syncStatus !== 'SUCCESS' || !notifyConnectedOnSuccess.current) return
    notifyConnectedOnSuccess.current = false
    onConnected?.()
  }, [onConnected, syncStatus])

  if (status.isLoading)
    return (
      <Text type="supporting" color="secondary">
        {t('common.loading')}
      </Text>
    )

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus
        connected={connected}
        activeLabel={t(key('sessionActive'))}
        scope={t(key('scope'))}
      >
        {connected && rememberCredentials && status.data?.credentialsRemembered === true && (
          <ConnectorNote>{t(key('credentialsRemembered'))}</ConnectorNote>
        )}
        {isSyncing && (
          <ConnectorNote>
            {syncStatus === 'QUEUED' ? t(key('queued')) : t(key('syncing'))}
          </ConnectorNote>
        )}
        {syncStatus === 'SUCCESS' &&
          status.data?.lastSyncCompletedAt &&
          (successSummary ?? <ConnectorNote tone="success">{t(key('syncSuccess'))}</ConnectorNote>)}
      </ConnectorStatus>

      {visibleError && (
        <ConnectorErrorCard
          message={visibleError}
          code={visibleErrorCode}
          connectorId={canReportError ? SIDECAR_PROVIDER_TO_CONNECTOR_ID[provider] : undefined}
          onRetry={
            error || statusError
              ? () => {
                  setError(null)
                  resetAuth()
                  if (statusError) void status.refetch()
                }
              : undefined
          }
        />
      )}

      {connected && (
        <ConnectorSessionActions
          translationPrefix={translationPrefix}
          syncing={requestingSync}
          disconnecting={logout.isPending}
          onSync={() => {
            setError(null)
            sync.mutate(undefined, {
              onError: (value) => setError(formatSyncError(value), extractTypedErrorCode(value)),
            })
          }}
          onDisconnect={() => setConfirmingDisconnect(true)}
        />
      )}

      <ConfirmDialog
        open={confirmingDisconnect}
        onOpenChange={(open) => {
          if (!open && !logout.isPending) setConfirmingDisconnect(false)
        }}
        title={t(key('clearSession'))}
        description={t('sync.disconnectSessionConfirm')}
        confirmLabel={t(key('clearSession'))}
        variant="destructive"
        loading={logout.isPending}
        onConfirm={() => {
          setError(null)
          logout.mutate(undefined, {
            onSuccess: () => {
              setConfirmingDisconnect(false)
              notifyConnectedOnSuccess.current = false
              resetAuth()
            },
            onError: (value) => {
              setConfirmingDisconnect(false)
              setError(formatError(value), extractTypedErrorCode(value))
            },
          })
        }}
      />

      {!connected && authState === 'IDLE' && canReconnect && (
        <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
          <Text type="supporting" color="secondary">
            {t(key('reconnectHint'))}
          </Text>
          <div className="flex shrink-0">
            {/* Secondary: the sign-in form below keeps the screen's one primary action. */}
            <Button
              type="button"
              label={reconnect.isPending ? t(key('connecting')) : t(key('reconnect'))}
              icon={<Icon icon={ArrowsClockwise} />}
              variant="secondary"
              isLoading={reconnect.isPending}
              onClick={() => {
                setError(null)
                startReconnect()
              }}
            />
          </div>
        </div>
      )}

      {!connected && authState === 'IDLE' && (
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault()
            setError(null)
            initiate.mutate(
              {
                login,
                password,
                ...(extraField ? { [extraField.id]: extraValue } : {}),
                ...(extraInput && extraInputValue.trim()
                  ? { [extraInput.id]: extraInputValue.trim() }
                  : {}),
                ...(rememberCredentials ? { remember } : {}),
              },
              { onSuccess: handleInitResult, onError: handleInitError },
            )
          }}
        >
          {extraField && (
            // A brand to pick: two or three named banks side by side.
            <Field
              label={extraField.label}
              inputID={`${fieldIdPrefix}-${extraField.id}`}
              labelID={`${fieldIdPrefix}-${extraField.id}-label`}
              isGroupLabel
            >
              <SegmentedControl
                id={`${fieldIdPrefix}-${extraField.id}`}
                label={extraField.label}
                value={extraValue}
                onChange={setExtraValue}
                layout="fill"
              >
                {extraField.options.map((option) => (
                  <SegmentedControlItem
                    key={option.value}
                    value={option.value}
                    label={option.label}
                  />
                ))}
              </SegmentedControl>
            </Field>
          )}
          <ConnectorField
            id={`${fieldIdPrefix}-login`}
            kind="login"
            icon={LoginIcon}
            label={t(key('login'))}
            format={loginDigits ? 'digits' : undefined}
            minLength={loginDigits}
            maxLength={loginDigits}
            value={login}
            onChange={setLogin}
          />
          <ConnectorField
            id={`${fieldIdPrefix}-password`}
            kind="password"
            label={t(key('password'))}
            value={password}
            onChange={setPassword}
          />
          {extraInput && (
            <ConnectorField
              id={`${fieldIdPrefix}-${extraInput.id}`}
              kind="text"
              label={extraInput.label}
              format={extraInput.digitsOnly ? 'digits' : undefined}
              maxLength={extraInput.maxLength}
              value={extraInputValue}
              onChange={setExtraInputValue}
              required={extraInput.required === true}
              hint={extraInput.hint}
            />
          )}
          {rememberCredentials && (
            <CheckboxInput
              id={`${fieldIdPrefix}-remember`}
              label={t(key('remember'))}
              value={remember}
              onChange={setRemember}
              isDisabled={initiate.isPending}
            />
          )}
          <ConnectorSubmit
            busy={initiate.isPending}
            label={t(key('connect'))}
            busyLabel={t(key('connecting'))}
          />
        </form>
      )}

      {!connected && authState === 'AWAITING_APP' && (
        <ConnectorWaiting
          icon={DeviceMobile}
          title={t(key('appValidationPrompt'))}
          hint={t(key('appValidationHint'))}
        />
      )}

      {!connected && authState === 'AWAITING_OTP' && (
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault()
            if (!processId) return
            submitSecondFactor(processId, code)
          }}
        >
          <Text type="supporting" color="secondary">
            {t(key('otpPrompt'))}
          </Text>
          <ConnectorField
            id={`${fieldIdPrefix}-otp`}
            kind="otp"
            label={t(key('otpCode'))}
            minLength={minCode}
            maxLength={maxCode}
            value={code}
            onChange={setCode}
          />
          <ConnectorSubmit
            busy={complete.isPending}
            label={t(key('validate'))}
            busyLabel={t(key('validating'))}
          />
        </form>
      )}
    </div>
  )
}
