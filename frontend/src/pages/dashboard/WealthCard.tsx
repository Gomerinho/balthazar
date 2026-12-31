import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { LeftOutNote } from '@/components/shared/LeftOutNote'
import { PeriodChange } from '@/components/shared/PeriodChange'
import { PeriodGain, PeriodGainRow } from '@/components/shared/PeriodGain'
import { EarlierPrices } from '@/components/shared/PriceFreshnessDot'
import { ValueChart } from '@/components/shared/ValueChart'
import { usePeriodGain } from '@/features/dashboard/use-period-gain'
import { useHistory } from '@/features/history/hooks'
import { useMoney } from '@/hooks/use-money'
import { historyMonths, PERIODS, pointsInRange, type Period } from '@/lib/periods'
import type { DashboardData } from '@/types/api'
import {
  accountIdsForMode,
  investmentsForMode,
  MODE_LABEL_KEY,
  valueForMode,
  WEALTH_MODES,
  type WealthMode,
} from './wealth-mode'

const NO_HISTORY: DashboardData['netWorthHistory'] = []

interface WealthCardProps {
  data: DashboardData
  mode: WealthMode
  onModeChange: (mode: WealthMode) => void
  range: Period
  onRangeChange: (range: Period) => void
  /** Today, injected so the period's first day is the same for the figure and its tests. */
  now: Date
}

/**
 * The figure the member came for, how it moved over the chosen period and the curve that shows
 * it, in one card. The movement is the change of the figure itself, named with its period: the
 * old hero set an investment performance under the whole wealth, unlabelled, and read as a rise
 * of everything.
 */
export function WealthCard({
  data,
  mode,
  onModeChange,
  range,
  onRangeChange,
  now,
}: WealthCardProps) {
  const { t } = useTranslation()
  const money = useMoney()

  const ids = useMemo(() => accountIdsForMode(data, mode), [data, mode])
  // The dashboard payload carries twelve months of net worth. Only everything, or another mode,
  // needs `/api/history`; up to a year, net worth switches period without a request.
  const remote = mode !== 'net' || range === 'ALL'
  const { data: remoteHistory } = useHistory(ids, historyMonths(range), false, remote)
  // `useHistory` stays idle on an empty selection (financial mode without any investment): that
  // is an empty curve, not one still loading.
  const history = remote ? (ids.length === 0 ? NO_HISTORY : remoteHistory) : data.netWorthHistory
  const points = useMemo(
    () => (history ? pointsInRange(history, range, now) : null),
    [history, range, now],
  )
  const names = [...data.assets, ...data.liabilities].map((a) => ({
    id: a.accountId,
    name: a.name,
  }))

  const value = valueForMode(data, mode)
  // A change needs two readings: with one, or none, the curve is not drawn and no change is
  // claimed.
  const first = points && points.length >= 2 ? points[0]?.total : null
  const delta = first != null ? value - first : null
  const investments = useMemo(() => investmentsForMode(data, mode), [data, mode])
  const gain = usePeriodGain(investments, range, now)
  // Money placed: what it earned. The whole wealth also moves with each salary and expense: its
  // change has neither colour nor percentage, and the part the investments earned is a line below.
  const gainLeads = mode === 'financial' && gain.status !== 'none'
  const gainRow = !gainLeads && gain.status === 'known'
  const label = t(MODE_LABEL_KEY[mode])
  const totalLiabilities = data.totalLiabilities

  return (
    // The padding of every home card: stacked on a phone, their contents line up.
    <Card padding={5} height="100%">
      {/* Full height, so the card's room left over by a taller column beside it goes to the
          curve rather than under the balance sheet. */}
      <div className="@container flex h-full flex-col gap-5">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-1.5">
            <div className="flex items-center gap-1.5">
              <Text type="label" color="secondary">
                {label}
              </Text>
              <InfoTip label={t('dashboard.modeHelpLabel')} content={t('dashboard.modeHelp')} />
              <EarlierPrices path="/dashboard" />
            </div>
            <Text type="display-1" weight="semibold" hasTabularNumbers>
              {money.amount(value)}
            </Text>
            {gainLeads ? (
              <PeriodGain state={gain} period={range} />
            ) : (
              delta != null && (
                <PeriodChange
                  delta={delta}
                  share={null}
                  period={t(`dashboard.periodChange.${range}`)}
                  neutral
                  wholeUnits
                />
              )
            )}
          </div>
          {/* The period where the Accounts card has it, over what is counted. Each fills its
              own row once the card is too narrow to hold them beside the figure. */}
          <div className="flex w-full flex-col gap-3 @[34rem]:w-[272px]">
            <SegmentedControl
              label={t('dashboard.period')}
              value={range}
              onChange={(v) => onRangeChange(v as Period)}
              size="sm"
              layout="fill"
            >
              {PERIODS.map((p) => (
                <SegmentedControlItem key={p} value={p} label={t(`dashboard.periods.${p}`)} />
              ))}
            </SegmentedControl>
            <SegmentedControl
              label={t('dashboard.amountShown')}
              value={mode}
              onChange={(v) => onModeChange(v as WealthMode)}
              size="sm"
              layout="fill"
            >
              {WEALTH_MODES.map((m) => (
                <SegmentedControlItem key={m} value={m} label={t(`dashboard.modes.${m}`)} />
              ))}
            </SegmentedControl>
          </div>
        </div>

        {/* Grows from a zero basis: its own content never sets the card's height, only the
            row does, and 220 px is the least the curve gets. */}
        <div className="flex min-h-[220px] flex-1 basis-0 flex-col">
          {points == null ? (
            <Skeleton height="100%" />
          ) : points.length < 2 ? (
            <div className="flex flex-1 items-center justify-center">
              <Text color="secondary">{t('dashboard.noHistoryForRange')}</Text>
            </div>
          ) : (
            <ValueChart points={points} label={label} fillHeight />
          )}
        </div>
        {history && points && points.length >= 2 && (
          <LeftOutNote history={history} period={range} now={now} accounts={names} />
        )}

        {/* The balance sheet behind the figure, whatever the mode: shown only when there is
            debt, since without it "you own" repeats the net worth. */}
        {(totalLiabilities > 0 || gainRow) && (
          // A line each, as a table: side by side, three different figures read as one run.
          <FactTable className="border-t border-border pt-2.5">
            {gainRow && <PeriodGainRow state={gain} period={range} />}
            {totalLiabilities > 0 && (
              <>
                <FactRow
                  id="owned"
                  label={t('dashboard.owned')}
                  value={money.amount(data.totalNetWorth + totalLiabilities, undefined, {
                    maximumFractionDigits: 0,
                  })}
                />
                <FactRow
                  id="owed"
                  label={t('dashboard.owed')}
                  value={money.amount(totalLiabilities, undefined, { maximumFractionDigits: 0 })}
                />
                {data.totalMonthlyPayment != null && data.totalMonthlyPayment > 0 && (
                  <FactRow
                    id="repayments"
                    label={t('dashboard.repayments')}
                    value={t('dashboard.perMonth', {
                      amount: money.amount(data.totalMonthlyPayment, undefined, {
                        maximumFractionDigits: 0,
                      }),
                    })}
                  />
                )}
              </>
            )}
          </FactTable>
        )}
      </div>
    </Card>
  )
}
