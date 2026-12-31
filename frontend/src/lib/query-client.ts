import { useSyncExternalStore } from 'react'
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

// The cached views whose key does not start like the path they read.
const BUDGET_PATHS = /^\/(transactions|cashflow|budgets|spending|allocation|recurring)\b/
function viewOf(path: string): string {
  if (BUDGET_PATHS.test(path)) return 'budget'
  if (path.startsWith('/history/pnl')) return 'pnl'
  if (path.startsWith('/history/net-worth')) return 'net-worth-intraday'
  if (path.endsWith('/savings-interest')) return 'savings'
  return path.split('/')[1]
}

// The paths whose latest answer holds an earlier price.
const earlier = new Set<string>()
const listeners = new Set<() => void>()

function noteAnswer(path: string, holdsEarlier: boolean) {
  if (earlier.has(path) === holdsEarlier) return
  if (holdsEarlier) earlier.add(path)
  else earlier.delete(path)
  for (const notify of listeners) notify()
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** Whether what `path` last answered was built with a price from before. */
export function useEarlierPrices(path: string): boolean {
  return useSyncExternalStore(subscribe, () => earlier.has(path))
}

// 1, 2, 4 then every 8 seconds: about two minutes, past the slowest batch a silent provider holds.
const POLL_DELAYS_MS = Array.from({ length: 17 }, (_, i) => Math.min(2 ** i, 8) * 1000)

interface PriceRefreshStatus {
  refreshing: boolean
  /** How many background fetches have brought a value so far. */
  landed: number
}

/**
 * The backend answers from the last known prices and fetches the live ones behind the answer,
 * marking such an answer. Ask until those fetches are over, then read the marked views once
 * more, if anything arrived: a silent provider costs no second download.
 */
export function followPriceRefreshes(client: QueryClient) {
  // The `landed` count the oldest marked answer started from, while one is being followed.
  let since: number | undefined
  let marks = 0
  const marked = new Set<string>()
  api.interceptors.response.use((response) => {
    const { method, url = '' } = response.config
    if (method !== 'get') return response
    noteAnswer(url, 'x-prices-earlier' in response.headers)
    const mark = response.headers['x-prices-refreshing']
    if (!mark) return response
    marked.add(viewOf(url))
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
    const views = new Set(marked)
    const arrived = landed > (since ?? Infinity)
    marked.clear()
    since = undefined
    if (arrived) reread(client, views)
  }
}

function reread(client: QueryClient, views: Set<string>) {
  const queries = client
    .getQueryCache()
    .findAll({ predicate: (query: Query) => views.has(String(query.queryKey[0])) })
  for (const { queryKey, state } of queries) {
    const read = () => client.invalidateQueries({ queryKey, exact: true }, { cancelRefetch: false })
    // A query already fetching is only joined, and that answer may predate the new prices.
    if (state.fetchStatus === 'fetching') void read().then(read)
    else void read()
  }
}
