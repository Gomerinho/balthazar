import { useSyncExternalStore } from 'react'
import { QueryClient, type Query, type QueryKey } from '@tanstack/react-query'
import { api } from './api-client'
import type { PriceRefreshStatus } from '@/types/api'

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

// The first key of the cached view a path feeds.
function viewOf(path: string): string {
  if (path.startsWith('/history/pnl')) return 'pnl'
  if (path.startsWith('/history/net-worth')) return 'net-worth-intraday'
  return path.split('/')[1] ?? path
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
    const mark: unknown = response.headers['x-prices-refreshing']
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
      // oxlint-disable-next-line no-await-in-loop -- one question at a time, each after a longer pause
      await new Promise((resolve) => setTimeout(resolve, delay))
      const seen = marks
      try {
        // oxlint-disable-next-line no-await-in-loop -- one question at a time, each after a longer pause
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

// Two answers this close were read together, as when the home page opens.
const READ_TOGETHER_MS = 10_000

/**
 * The home page and the accounts list state the same total from two answers, each kept for its own
 * time. When one brings other figures, the other is read again if it dates from before, so a price
 * that moved in between does not leave two totals. The one just read is recent: it stops there.
 */
export function keepTotalsTogether(client: QueryClient) {
  const lastSeen = new WeakMap<object, unknown>()
  client.getQueryCache().subscribe((event) => {
    if (event.type !== 'updated' || event.action.type !== 'success') return
    const { query } = event
    const [view, ...rest] = query.queryKey as QueryKey
    if (view !== 'dashboard' && !(view === 'accounts' && rest.length === 0)) return
    // An unchanged answer keeps its reference.
    if (lastSeen.get(query) === query.state.data) return
    lastSeen.set(query, query.state.data)
    const before = query.state.dataUpdatedAt - READ_TOGETHER_MS
    void client.invalidateQueries(
      {
        queryKey: [view === 'dashboard' ? 'accounts' : 'dashboard'],
        exact: view === 'dashboard',
        predicate: ({ state }) => state.data !== undefined && state.dataUpdatedAt < before,
      },
      { cancelRefetch: false },
    )
  })
}
