import { toDate, toLocalIsoDate } from '@/lib/utils'

/**
 * The periods the home page and the accounts page offer. 24 hours, 7 days and the year to date
 * left them: on a household's wealth, mostly property and savings, they show noise. They stay on
 * an investment account's own chart.
 */
export type Period = '1M' | '3M' | '1Y' | 'ALL'

export const PERIODS: readonly Period[] = ['1M', '3M', '1Y', 'ALL']

/** First day the period covers, counted back from `now` in local time; `null` for everything. */
function rangeStart(range: Period, now: Date): Date | null {
  const y = now.getFullYear()
  const m = now.getMonth()
  const d = now.getDate()
  if (range === '1M') return new Date(y, m - 1, d)
  if (range === '3M') return new Date(y, m - 3, d)
  if (range === '1Y') return new Date(y - 1, m, d)
  return null
}

/** The same day as `yyyy-MM-dd`, for a server that counts from it; `undefined` for everything. */
export function periodFrom(range: Period, now: Date): string | undefined {
  const start = rangeStart(range, now)
  return start ? toLocalIsoDate(start) : undefined
}

/**
 * Months of history to ask `/api/history` for. Every period up to a year shares the twelve
 * months the dashboard payload already carries, so switching between them filters what is
 * loaded instead of fetching again.
 */
export function historyMonths(range: Period): number {
  return range === 'ALL' ? 1200 : 12
}

interface PeriodPoint {
  t: number
  total: number
  /** Whether the total counts every account. */
  isWhole: boolean
}

/**
 * Points of a history inside the period, as epoch milliseconds for a time axis. A `yyyy-MM-dd`
 * date is read in local time (`toDate`), like `rangeStart`, so the period's first day is kept in
 * every time zone.
 */
export function pointsInRange(
  history: readonly { date: string; total: number; leftOutAccountIds?: number[] }[],
  range: Period,
  now: Date,
): PeriodPoint[] {
  const start = rangeStart(range, now)?.getTime() ?? -Infinity
  return history
    .map((p) => ({
      t: toDate(p.date).getTime(),
      total: p.total,
      isWhole: !p.leftOutAccountIds?.length,
    }))
    .filter((p) => p.t >= start)
}

/**
 * The amount a period's change is measured from, or null when no change can be claimed: it needs two
 * readings, and a first one that counts every account, or an account's first reading reads as a rise.
 */
export function changeBase(points: readonly PeriodPoint[] | null): number | null {
  const first = points && points.length >= 2 ? points[0] : undefined
  return first?.isWhole ? first.total : null
}

/**
 * The accounts a point of the period leaves out of its total, grouped by the date they count from:
 * that of the first point after the last one without them. `history` is whole and oldest first.
 */
export function leftOutInRange(
  history: readonly { date: string; leftOutAccountIds?: number[] }[],
  range: Period,
  now: Date,
): { date: string; ids: number[] }[] {
  const start = rangeStart(range, now)?.getTime() ?? -Infinity
  const shown = history.filter((p) => toDate(p.date).getTime() >= start)
  const ids = new Set(shown.flatMap((p) => p.leftOutAccountIds ?? []))
  const byDate = new Map<string, number[]>()
  for (const id of ids) {
    const last = history.findLastIndex((p) => p.leftOutAccountIds?.includes(id))
    const date = history[last + 1]?.date
    if (date) byDate.set(date, [...(byDate.get(date) ?? []), id])
  }
  const groups = [...byDate].map(([date, leftOut]) => ({ date, ids: leftOut }))
  return groups.toSorted((a, b) => a.date.localeCompare(b.date))
}
