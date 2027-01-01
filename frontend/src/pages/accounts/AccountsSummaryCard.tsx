import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation } from 'react-router'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { ErrorState } from '@/components/shared/ErrorState'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { LeftOutNote } from '@/components/shared/LeftOutNote'
import { PeriodChange } from '@/components/shared/PeriodChange'
import { PeriodGain, PeriodGainRow } from '@/components/shared/PeriodGain'
import { EarlierPrices } from '@/components/shared/PriceFreshnessDot'
import { ValueChart } from '@/components/shared/ValueChart'
import { usePeriodGain } from '@/features/dashboard/use-period-gain'
import { useIsMobile } from '@/hooks/use-mobile'
import { useMoney } from '@/hooks/use-money'
import { signedAmountClass } from '@/lib/money'
import { PERIODS, changeBase, pointsInRange, type Period } from '@/lib/periods'
import { cn, formatSince, FRESHNESS_TEXT_CLASS } from '@/lib/utils'
import { CaretDownIcon, CaretUpIcon, WarningIcon } from '@phosphor-icons/react'

/** One figure under the curve that the headline does not already give: a gain, what is still owed. */
export interface SummaryFact {
  /** Stable across renders and languages. */
  id: string
  label: string
  /** Already formatted. */
  value: string
  /** Its share, in brackets after it and in its colour: "+12.3 %". */
  percent?: string
  /** The amount whose sign colours the figure as a gain or a loss; left out, it stays neutral. */
  sign?: number
  /** A short note under the figure: what share of the total a debt is. */
  detail?: string
  help?: { label: string; content: string }
}

const NO_FACTS: SummaryFact[] = []
const NO_ACCOUNTS: readonly { id: number; name: string }[] = []

interface AccountsSummaryCardProps {
  /** What the figure is: net worth under "All", a total under a type, what is owed under debts. */
  label: string
  value: number
  /** The same amount over time, oldest first, in the sign shown; null until it is read. */
  history: readonly { date: string; total: number; leftOutAccountIds?: number[] }[] | null
  /** The accounts the history adds up, to name those its earlier points leave out. */
  accounts?: readonly { id: number; name: string }[]
  /** Reads the history again; given only when it could not be read. */
  onRetryHistory?: () => void
  /**
   * Whether the figure moves by itself, as a property's estimate does. Any other one moves with the
   * money added, saved or repaid: its change is no gain, so it has neither colour nor percentage.
   */
  changeIsGain?: boolean
  /** The accounts whose gain over the period is shown; those that cannot gain are left out of it. */
  gainAccounts?: readonly { id: number; name: string }[]
  /** Only investments: their gain takes the place of the value's change, under the figure. */
  leadsWithGain?: boolean
  /** The selection's own figures (its gain, a property's debt and equity), in that order. */
  facts?: readonly SummaryFact[]
  /** A caveat on those figures, under them. */
  footnote?: string
  /** Today, injected so the period's first day is the same for the figure and its tests. */
  now: Date
  /** The period picked, for a page that loads more history when it asks for everything. */
  onPeriodChange?: (period: Period) => void
  /**
   * Whether the figure has a curve, with its period and change. A current account's or a card's
   * balance is a saw over the month: its page shows the month's movements instead.
   */
  showsCurve?: boolean
  /** On a phone the period and curve wait behind a button, so the list under the card shows. */
  foldsCurveOnPhone?: boolean
  /** True when the last sync left this account's balance out. */
  balanceStale?: boolean
  /** True when no balance was ever given yet (first sync without a balance). */
  balanceUnknown?: boolean
  /** True when repeated syncs failed to read this investment account's cash pocket. */
  cashStale?: boolean
  /** When the cash pocket was last read from the provider, if known. */
  cashSyncedAt?: string | null
}

/**
 * The selection's figure, how it moved over a period the member picks and its curve, in one card,
 * as on the home page. It replaces a "Total" whose variation named no period and was in fact the
 * unrealised gain, beside a "Gain" chart with one colour per account family and no legend: the
 * curve now draws the figure above it, and the gain is a labelled figure of its own.
 *
 * Under it, the figures only this selection has. A property's debt and equity, or the interest
 * a relative owes, had a card each below, which repeated the total and the list's amounts.
 */
export function AccountsSummaryCard({
  label,
  value,
  history,
  accounts = NO_ACCOUNTS,
  onRetryHistory,
  changeIsGain = false,
  gainAccounts = NO_ACCOUNTS,
  leadsWithGain = false,
  facts = NO_FACTS,
  footnote,
  now,
  showsCurve = true,
  foldsCurveOnPhone = false,
  balanceStale = false,
  balanceUnknown = false,
  cashStale = false,
  cashSyncedAt = null,
  onPeriodChange,
}: AccountsSummaryCardProps) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const money = useMoney()
  const [period, setPeriod] = useState<Period>('1Y')
  const isPhone = useIsMobile()
  const folds = foldsCurveOnPhone && isPhone && showsCurve
  const [unfolded, setUnfolded] = useState(false)
  const curveOpen = showsCurve && (!folds || unfolded)

  const points = useMemo(
    () => (showsCurve && history ? pointsInRange(history, period, now) : null),
    [showsCurve, history, period, now],
  )
  const first = changeBase(points)
  const delta = first != null ? value - first : null
  const deltaShare = first ? (value - first) / Math.abs(first) : null
  const gain = usePeriodGain(gainAccounts, period, now)
  const gainLeads = leadsWithGain && gain.status !== 'none'
  // One gain at a time: the one since the purchases only stands in for a period's that is unknown.
  const ownFacts =
    gain.status === 'known' || gain.status === 'loading'
      ? facts.filter((fact) => fact.id !== 'gain')
      : facts
  const gainRow = !gainLeads && gain.status === 'known'

  return (
    <Card padding={5}>
      <div className="@container flex flex-col gap-5">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className={cn('flex min-w-0 flex-col gap-1.5', folds && 'w-full')}>
            <div className="flex items-center justify-between gap-2">
              <span className="flex min-w-0 flex-wrap items-center gap-x-1.5">
                <Text type="label" color="secondary">
                  {label}
                </Text>
                {/* The accounts pages sit at the path they read. */}
                <EarlierPrices path={pathname} />
              </span>
              {folds && (
                <Button
                  label={t('accounts.chart')}
                  variant="ghost"
                  size="sm"
                  className="shrink-0"
                  endContent={<Icon icon={unfolded ? CaretUpIcon : CaretDownIcon} />}
                  onClick={() => setUnfolded((open) => !open)}
                  aria-expanded={unfolded}
                />
              )}
            </div>
            <Text type="display-1" weight="semibold" hasTabularNumbers>
              {balanceUnknown ? '—' : money.amount(value)}
            </Text>
            {balanceStale && (
              <span
                data-balance-stale="true"
                className={cn('flex items-center gap-1 text-xs', FRESHNESS_TEXT_CLASS.stale)}
              >
                <WarningIcon className="size-3.5 shrink-0" aria-hidden />
                <span>{t('accounts.balanceNotUpToDate')}</span>
                <InfoTip
                  label={t('accounts.balanceNotUpToDate')}
                  content={t('accounts.balanceNotUpToDateHelp')}
                />
              </span>
            )}
            {!balanceStale && cashStale && (
              <span
                data-cash-stale="true"
                className={cn('flex items-center gap-1 text-xs', FRESHNESS_TEXT_CLASS.stale)}
              >
                <WarningIcon className="size-3.5 shrink-0" aria-hidden />
                <span>
                  {cashSyncedAt
                    ? t('accounts.cashOlderThanPositions', {
                        time: formatSince(cashSyncedAt, t, undefined, now.getTime()),
                      })
                    : t('accounts.cashNotUpToDate')}
                </span>
                <InfoTip
                  label={t('accounts.cashNotUpToDate')}
                  content={t('accounts.cashNotUpToDateHelp')}
                />
              </span>
            )}
            {gainLeads ? (
              <PeriodGain state={gain} period={period} />
            ) : (
              delta != null && (
                <PeriodChange
                  delta={delta}
                  share={changeIsGain ? deltaShare : null}
                  period={t(`dashboard.periodChange.${period}`)}
                  neutral={!changeIsGain}
                  wholeUnits
                />
              )
            )}
          </div>
          {/* Fills its own row once the card is too narrow to hold it beside the figure. */}
          {curveOpen && (
            <div className="w-full @[34rem]:w-[272px]">
              <SegmentedControl
                label={t('dashboard.period')}
                value={period}
                onChange={(v) => {
                  setPeriod(v as Period)
                  onPeriodChange?.(v as Period)
                }}
                size="sm"
                layout="fill"
              >
                {PERIODS.map((p) => (
                  <SegmentedControlItem key={p} value={p} label={t(`dashboard.periods.${p}`)} />
                ))}
              </SegmentedControl>
            </div>
          )}
        </div>

        {!curveOpen ? null : onRetryHistory ? (
          <ErrorState messageOnly message={t('common.error')} onRetry={onRetryHistory} />
        ) : points == null ? (
          <Skeleton height={220} />
        ) : points.length < 2 ? (
          <div className="flex h-[220px] items-center justify-center">
            <Text color="secondary">{t('dashboard.noHistoryForRange')}</Text>
          </div>
        ) : (
          <div className="flex flex-col gap-2">
            <ValueChart points={points} label={label} />
            {history && (
              <LeftOutNote history={history} period={period} now={now} accounts={accounts} />
            )}
          </div>
        )}

        {/* The selection's own figures, below the curve and named. */}
        {(ownFacts.length > 0 || gainRow) && (
          <div className="border-t border-border pt-2.5">
            {/* One fact a line, as a table: in columns, a gain beside a debt beside an equity
                read as one run of numbers whose labels the eye had to pair up. A gain's share
                stays in brackets after it, as the change above the curve reads. */}
            <FactTable>
              {gainRow && <PeriodGainRow state={gain} period={period} />}
              {ownFacts.map((fact) => {
                const tone = cn(fact.sign != null && signedAmountClass(fact.sign))
                return (
                  <FactRow
                    key={fact.id}
                    id={fact.id}
                    label={fact.label}
                    help={fact.help}
                    value={
                      <span className="whitespace-nowrap">
                        <span className={tone}>{fact.value}</span>
                        {fact.percent && <span className={tone}>{` (${fact.percent})`}</span>}
                      </span>
                    }
                    detail={fact.detail}
                  />
                )
              })}
            </FactTable>
            {footnote && (
              <p className="mt-3">
                <Text type="supporting" color="secondary">
                  {footnote}
                </Text>
              </p>
            )}
          </div>
        )}
      </div>
    </Card>
  )
}
