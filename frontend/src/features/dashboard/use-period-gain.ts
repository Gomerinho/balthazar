import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { getLocale } from '@/lib/utils'
import type { Period } from '@/lib/periods'
import { usePnl } from './hooks'

export type PeriodGainState =
  /** `without` names the accounts left out of the gain, when there are some. */
  | { status: 'known'; gain: number; percent: number | null; without: string | null }
  /** Some accounts invest, and the history of none is complete enough; or the request failed. */
  | { status: 'unknown'; failed: boolean }
  | { status: 'loading' }
  /** Nothing here can gain or lose: only cash, savings, property or debts. */
  | { status: 'none' }

/** What the accounts earned over the period, money paid in or taken out left aside. */
export function usePeriodGain(
  accounts: readonly { id: number; name: string }[],
  period: Period,
  now: Date,
): PeriodGainState {
  const { t } = useTranslation()
  const ids = useMemo(() => accounts.map((a) => a.id), [accounts])
  const { data, isError } = usePnl(ids, period, now)
  return useMemo(() => {
    if (ids.length === 0) return { status: 'none' }
    if (!data) return isError ? { status: 'unknown', failed: true } : { status: 'loading' }
    const left = new Set(data.unmeasuredAccountIds ?? [])
    if (data.periodGain == null)
      return left.size > 0 ? { status: 'unknown', failed: false } : { status: 'none' }
    const names = accounts.filter((a) => left.has(a.id)).map((a) => a.name)
    return {
      status: 'known',
      gain: data.periodGain,
      percent: data.periodGainPercent ?? null,
      without:
        names.length > 0
          ? t('dashboard.gain.without', {
              names: new Intl.ListFormat(getLocale(), { type: 'conjunction' }).format(names),
            })
          : null,
    }
  }, [ids, data, isError, accounts, t])
}
