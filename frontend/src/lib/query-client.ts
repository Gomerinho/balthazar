import { QueryClient, type Query } from '@tanstack/react-query'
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
const POLL_DELAYS_MS = Array.from({ length: 17 }, (_, i) => Math.min(2 ** i, 8) * 1000)

interface PriceRefreshStatus {
  refreshing: boolean
  /** How many background fetches have brought a value so far. */
  landed: number
}

/**
 * The backend answers from the last known prices and fetches the live ones behind the answer,
 * marking such an answer. Ask until those fetches are over, then read the priced screens once
 * more, if anything arrived: a silent provider costs no second download.
 */
export function followPriceRefreshes(client: QueryClient) {
  // The `landed` count the oldest marked answer started from, while one is being followed.
  let since: number | undefined
  let marks = 0
  api.interceptors.response.use((response) => {
    const mark = response.config.method === 'get' && response.headers['x-prices-refreshing']
    if (!mark) return response
    marks++
    const following = since !== undefined
    since = Math.min(since ?? Infinity, Number(mark))
    if (!following) void follow()
    return response
  })

  async function follow() {
    let landed = 0
    for (const delay of POLL_DELAYS_MS) {
      await new Promise((resolve) => setTimeout(resolve, delay))
      const seen = marks
      try {
        const { data } = await api.get<PriceRefreshStatus>('/prices/refreshing', {
          skipGlobalErrorRedirect: true,
        })
        landed = data.landed
        // A marked answer that came in meanwhile may have started a fetch this one predates.
        if (!data.refreshing && marks === seen) break
      } catch {
        break
      }
    }
    const arrived = landed > (since ?? Infinity)
    since = undefined
    if (arrived) rereadPricedViews(client)
  }
}

function rereadPricedViews(client: QueryClient) {
  const queries = client
    .getQueryCache()
    .findAll({ predicate: (query: Query) => PRICED_VIEWS.has(query.queryKey[0]) })
  for (const { queryKey, state } of queries) {
    const reread = () =>
      client.invalidateQueries({ queryKey, exact: true }, { cancelRefetch: false })
    // A query already fetching is only joined, and that answer may predate the new prices.
    if (state.fetchStatus === 'fetching') void reread().then(reread)
    else void reread()
  }
}
