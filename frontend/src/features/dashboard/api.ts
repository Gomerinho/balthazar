import type * as Gen from '@/types/api.gen'
import { api } from '@/lib/api-client'
import type { DashboardData } from '@/types/api'

export interface IntradayPoint {
  timestamp: string
  total: number
  invested?: number
  /** Absent on backend intraday points; synthetic series (holding modal) may set it. */
  pnl?: number
}

export type PnlData = Gen.PnlResponse

export const dashboardApi = {
  get: (range?: string) =>
    api.get<DashboardData>('/dashboard', { params: range ? { range } : {} }).then((r) => r.data),

  getIntraday: (accountIds: number[]) =>
    api
      .get<IntradayPoint[]>('/history/net-worth/intraday', {
        params: { accountIds: accountIds.join(',') },
      })
      .then((r) => r.data),

  getPnl: (accountIds: number[], from?: string) =>
    api
      .get<PnlData>('/history/pnl', {
        params: { accountIds: accountIds.join(','), ...(from ? { from } : {}) },
      })
      .then((r) => r.data),
}
