import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { BankIcon } from '@phosphor-icons/react'
import { useRevolutStatus, useForgetRevolut, useConfirmRevolutSync } from '@/features/sync/hooks'
import { revolutPhaseLabel } from '@/features/sync/revolut-phase'
import { useRevolutDiscovery, useRevolutWebview } from '@/features/sync/use-revolut-discovery'
import { RevolutLoginDialog } from '@/components/sync/RevolutLoginDialog'
import { ConnectorErrorCard } from '@/components/sync/ConnectorDiagnostic'
import {
  ConnectorNote,
  ConnectorSection,
  ConnectorStatus,
  ConnectorWaiting,
} from '@/components/sync/ConnectorControls'
import { extractTypedErrorCode } from '@/lib/connector-report'
import { formatApiError } from '@/lib/errors'
import { formatDateTime } from '@/lib/utils'

export function RevolutTab() {
  const { t } = useTranslation()
  // A success line once the auto-confirm below has saved the discovery; gone as soon as the
  // next sync starts.
  const [justSynced, setJustSynced] = useState(false)
  const [confirmingForget, setConfirmingForget] = useState(false)

  const {
    data: status,
    isLoading: statusLoading,
    isLoadingError,
    error: statusError,
    refetch,
  } = useRevolutStatus()
  const confirmSync = useConfirmRevolutSync()
  const forgetMutation = useForgetRevolut()

  const webviewSupported = status?.webviewLoginSupported === true
  // Every sync is a new interactive login, but a connected member must still be able to forget
  // the session and its browser profile.
  const canForget = status?.connected === true
  if (confirmingForget && !canForget && !forgetMutation.isPending) {
    setConfirmingForget(false)
  }

  // This tab is pure auto-sync — no selection step — so a successful discovery immediately
  // persists everything found: refreshes accounts already imported and auto-adds any new
  // pocket/vault.
  const { errorMsg, errorCode, setErrorMsg, isSyncing, progress, attachDiscovery } =
    useRevolutDiscovery({
      onStart: () => setJustSynced(false),
      onFinished: (data) => {
        if (data && data.discovered.length > 0) {
          confirmSync.mutate(
            { selectedExternalIds: data.discovered.map((d) => d.externalId), voluntary: false },
            {
              onSuccess: () => setJustSynced(true),
              onError: (err) => setErrorMsg(formatApiError(err, t), extractTypedErrorCode(err)),
            },
          )
        } else {
          setJustSynced(true)
        }
      },
    })

  const {
    webviewState,
    webviewInProgress,
    webviewStarting,
    webviewProcessId,
    webviewRemoteView,
    startWebview,
    cancelWebview,
  } = useRevolutWebview({
    onStart: () => {
      setErrorMsg(null)
      setJustSynced(false)
    },
    onSyncing: () => attachDiscovery(),
    onError: (msg, code) => setErrorMsg(msg, code),
  })

  // Once signed in (FETCHING) the accounts are read in the background: the member has nothing
  // left to do in the browser, so the fetching state replaces the remote view.
  const showRemoteView =
    webviewInProgress &&
    webviewState !== 'FETCHING' &&
    webviewRemoteView &&
    webviewProcessId !== null

  // Covers the brief round-trip before the 202 response flips isSyncing to true, plus
  // the auto-confirm that follows discovery.
  const busy = isSyncing || confirmSync.isPending || webviewStarting || webviewInProgress

  function handleForget() {
    setErrorMsg(null)
    setJustSynced(false)
    forgetMutation.mutate(undefined, {
      onSuccess: () => setConfirmingForget(false),
      onError: (err: unknown) => {
        setConfirmingForget(false)
        setErrorMsg(formatApiError(err, t), extractTypedErrorCode(err))
      },
    })
  }

  if (statusLoading) {
    return (
      <Text type="supporting" color="secondary">
        {t('common.loading')}
      </Text>
    )
  }
  if (isLoadingError) {
    return (
      <ConnectorErrorCard message={formatApiError(statusError, t)} onRetry={() => void refetch()} />
    )
  }

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus connected={false} activeLabel={t('sync.revolut.connected')}>
        {status?.lastSyncedAt && (
          <ConnectorNote>
            {t('common.labelColon', { label: t('sync.revolut.lastSync') })}{' '}
            {formatDateTime(status.lastSyncedAt)}
          </ConnectorNote>
        )}
        {justSynced && !busy && !errorMsg && (
          <ConnectorNote tone="success">{t('sync.revolut.syncSuccess')}</ConnectorNote>
        )}
      </ConnectorStatus>

      {errorMsg && (
        <ConnectorErrorCard
          message={errorMsg}
          code={errorCode}
          connectorId="revolut"
          onRetry={() => setErrorMsg(null)}
        />
      )}

      {showRemoteView && (
        <RevolutLoginDialog processId={webviewProcessId} onCancel={cancelWebview} />
      )}

      {/* Signing in without the remote view: Revolut waits on the member, Picsou on Revolut. */}
      {webviewInProgress && !showRemoteView && (
        <ConnectorWaiting
          title={
            webviewState === 'FETCHING'
              ? t('sync.revolut.webview.fetching')
              : t('sync.revolut.webview.waiting')
          }
          hint={webviewState === 'WAITING' ? t('sync.revolut.webview.waitingHint') : undefined}
          action={
            webviewState === 'WAITING' && (
              <Button
                label={t('common.cancel')}
                variant="secondary"
                size="sm"
                onClick={cancelWebview}
              />
            )
          }
        />
      )}

      {/* The discovery runs in the background: its phase (checking the session, signing in, the
          approval countdown, reading the accounts) rather than one spinner for all of it. */}
      {isSyncing && <ConnectorWaiting title={revolutPhaseLabel(t, progress.data)} />}

      {/* Discovery done: the refresh and any new pocket are saved, there is nothing to pick here. */}
      {confirmSync.isPending && <ConnectorWaiting title={t('sync.revolut.selection.importing')} />}

      {webviewSupported && !webviewInProgress ? (
        <ConnectorSection>
          <Text color="secondary">{t('sync.revolut.webview.hint')}</Text>
          <div className="flex flex-wrap gap-2">
            <Button
              label={
                webviewStarting ? t('sync.revolut.syncing') : t('sync.revolut.webview.connect')
              }
              icon={<Icon icon={BankIcon} />}
              variant="primary"
              isLoading={webviewStarting}
              isDisabled={busy}
              onClick={() => void startWebview()}
            />
            {canForget && (
              <Button
                label={t('sync.revolut.forget')}
                variant="secondary"
                isDisabled={busy || forgetMutation.isPending}
                onClick={() => setConfirmingForget(true)}
              />
            )}
          </div>
        </ConnectorSection>
      ) : !webviewSupported ? (
        <ConnectorNote>{t('sync.revolut.unavailable')}</ConnectorNote>
      ) : null}

      <ConfirmDialog
        open={confirmingForget}
        onOpenChange={(open) => {
          if (!open && !forgetMutation.isPending) setConfirmingForget(false)
        }}
        title={t('sync.revolut.forget')}
        description={t('sync.disconnectSessionConfirm')}
        confirmLabel={t('sync.revolut.forget')}
        variant="destructive"
        loading={forgetMutation.isPending}
        onConfirm={handleForget}
      />
    </div>
  )
}
