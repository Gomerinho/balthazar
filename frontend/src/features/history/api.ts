import type * as Gen from '@/types/api.gen'
import { api } from '@/lib/api-client'

export type AccountPoint = Gen.WealthHistoryAccountPoint

export type NetWorthPoint = Gen.WealthHistoryNetWorthPoint

export const historyApi = {
  getHistory: (accountIds: number[], months = 12, split = false) =>
    api
      .get<NetWorthPoint[]>('/history', {
        params: { accountIds: accountIds.join(','), months, split },
      })
      .then((r) => r.data),
}
