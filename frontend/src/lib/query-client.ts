import { QueryClient } from '@tanstack/react-query'
import { api } from './api-client'

export function createQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 60 * 1000,
        retry: 1,
        refetchOnWindowFocus: false,
      },
    },
  })
}

const PRICED_VIEWS = new Set<unknown>([
  'accounts',
  'dashboard',
  'history',
  'pnl',
  'net-worth-intraday',
  'analysis',
  'goals',
  'budget',
  'real-estate',
  'peer-loans',
  'savings',
])
// 1, 2, 4 then every 8 seconds: about two minutes, past the slowest batch a silent provider holds.
const REREAD_DELAYS_MS = Array.from({ length: 17 }, (_, i) => Math.min(2 ** i, 8) * 1000)

/**
 * The backend answers from the last known prices and fetches the live ones behind the answer,
 * marking such an answer. Read the priced screens again until an answer comes unmarked.
 */
export function followPriceRefreshes(client: QueryClient) {
  let attempt = 0
  let timer: ReturnType<typeof setTimeout> | undefined
  api.interceptors.response.use((response) => {
    if (response.config.method !== 'get') return response
    if (!response.headers['x-prices-refreshing']) {
      if (timer === undefined) attempt = 0
    } else if (timer === undefined && attempt < REREAD_DELAYS_MS.length) {
      timer = setTimeout(() => {
        timer = undefined
        void client.invalidateQueries(
          { predicate: (query) => PRICED_VIEWS.has(query.queryKey[0]) },
          { cancelRefetch: false },
        )
      }, REREAD_DELAYS_MS[attempt++])
    }
    return response
  })
}
