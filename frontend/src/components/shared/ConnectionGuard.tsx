import { useCallback, useContext, useEffect, useState, type ReactNode } from 'react'
import { QueryClientContext } from '@tanstack/react-query'
import { authKeys } from '@/features/auth/hooks'
import { SETUP_STATUS_KEY } from '@/features/setup/hooks'
import { getErrorStatus } from '@/lib/errors'
import { useConnectivityStore } from '@/stores/connectivity-store'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Spinner } from '@astryxdesign/core/Spinner'
import { ArrowsClockwiseIcon } from '@phosphor-icons/react'
import { PublicCard, PublicPage } from '@/components/shared/PublicPage'

let healthInFlight: Promise<boolean> | null = null

/** One `/actuator/health` request for every caller waiting on it: StrictMode mounts twice. */
function probeHealth(): Promise<boolean> {
  healthInFlight ??= fetch('/actuator/health', { signal: AbortSignal.timeout(5000) })
    .then(
      (res) => res.ok,
      () => false,
    )
    .finally(() => {
      healthInFlight = null
    })
  return healthInFlight
}

export function ConnectionGuard({ children }: { children: ReactNode }) {
  const { t } = useTranslation()
  const queryClient = useContext(QueryClientContext)
  const { setConnected, setChecking } = useConnectivityStore()
  const [status, setStatus] = useState<'checking' | 'connected' | 'failed'>('checking')

  const checkHealth = useCallback(async () => {
    setChecking(true)
    const healthy = await probeHealth()
    if (healthy && queryClient) {
      if (queryClient.getQueryState(SETUP_STATUS_KEY)?.status === 'error') {
        queryClient.removeQueries({ queryKey: SETUP_STATUS_KEY, exact: true })
      }
      const probeState = queryClient.getQueryState(authKeys.sessionProbe)
      const probeStatus =
        probeState?.status === 'error' ? getErrorStatus(probeState.error) : undefined
      if (probeState?.status === 'error' && probeStatus !== 401 && probeStatus !== 403) {
        queryClient.removeQueries({ queryKey: authKeys.sessionProbe, exact: true })
      }
    }
    setConnected(healthy)
    setStatus(healthy ? 'connected' : 'failed')
    setChecking(false)
  }, [queryClient, setConnected, setChecking])

  useEffect(() => {
    // checkHealth is an async fetch-on-mount: it probes /actuator/health and
    // synchronizes the result into React + the connectivity store. The lint
    // rule can't see past the useCallback wrapper to know the setState calls
    // are gated behind I/O, so it flags the leading setChecking(true). This is
    // the legitimate "synchronize with an external system on mount" case.
    // oxlint-disable-next-line react/set-state-in-effect -- the setState calls wait on the health probe's I/O
    void checkHealth()
  }, [checkHealth])

  if (status === 'connected') {
    return <>{children}</>
  }

  // No link here: this screen can show before the router mounts.
  return (
    <PublicPage>
      {status === 'checking' ? (
        <div role="status" className="flex justify-center pt-4 text-center">
          <Spinner size="lg" label={t('error.connecting')} />
        </div>
      ) : (
        <PublicCard title={t('error.noConnection')} subtitle={t('error.noConnectionDesc')}>
          <Button
            label={t('common.retry')}
            variant="primary"
            icon={<Icon icon={ArrowsClockwiseIcon} />}
            onClick={checkHealth}
            className="w-full"
          />
        </PublicCard>
      )}
    </PublicPage>
  )
}
