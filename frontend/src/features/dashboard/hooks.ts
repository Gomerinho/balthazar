import { useQuery } from '@tanstack/react-query'
import { dashboardApi } from './api'
import { QUERY_STALE_TIMES } from '@/lib/constants'
import { periodFrom, type Period } from '@/lib/periods'

export function useDashboard(range?: string) {
  return useQuery({
    queryKey: range ? ['dashboard', range] : ['dashboard'],
    queryFn: () => dashboardApi.get(range),
    staleTime: QUERY_STALE_TIMES.dashboard,
    // An installed web app stays mounted in the background, so coming back to it must
    // refetch balances that went stale. staleTime keeps this to data older than five
    // minutes; the global default stays off so unrelated queries and form drafts are
    // not refetched.
    refetchOnWindowFocus: true,
  })
}

/**
 * What the accounts earned over the period, money paid in or taken out left aside. Nothing is kept
 * on screen while another period loads: the figure would stand under the wrong period's name.
 */
export function usePnl(accountIds: number[], range: Period, now: Date) {
  const from = periodFrom(range, now)
  return useQuery({
    queryKey: ['pnl', accountIds, from ?? null],
    queryFn: () => dashboardApi.getPnl(accountIds, from),
    enabled: accountIds.length > 0,
    staleTime: QUERY_STALE_TIMES.dashboard,
    refetchOnWindowFocus: true,
  })
}
