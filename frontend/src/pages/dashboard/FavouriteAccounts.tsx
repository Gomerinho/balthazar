import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { ClickableCard } from '@astryxdesign/core/ClickableCard'
import { Text } from '@astryxdesign/core/Text'
import { TrendDownIcon, TrendUpIcon } from '@phosphor-icons/react'
import { useAccounts } from '@/features/accounts/hooks'
import { usePnl } from '@/features/dashboard/hooks'
import { hasStandInCost } from '@/features/accounts/pnl'
import { orderAccountsForList } from '@/features/accounts/display'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ErrorState } from '@/components/shared/ErrorState'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { signedAmountClass } from '@/lib/money'
import type { Period } from '@/lib/periods'
import { cn, formatPercent } from '@/lib/utils'
import type { Account } from '@/types/api'

interface Props {
  /** Accounts the dashboard knows carry holdings: only these get a performance line. */
  holdingAccountIds: ReadonlySet<number>
  /** The period picked on the wealth card: these gains follow it. */
  range: Period
  now: Date
}

/** The viewer's pinned accounts (issue #805), one compact card each. Renders nothing when none is pinned. */
export function FavouriteAccounts({ holdingAccountIds, range, now }: Props) {
  const { t } = useTranslation()
  const { data: accounts, isError, refetch } = useAccounts()

  if (isError && !accounts) {
    return <ErrorState title={t('common.error')} onRetry={() => void refetch()} />
  }

  const pinned = orderAccountsForList(accounts?.filter((a) => a.dashboardPinned && !a.hidden) ?? [])
  if (pinned.length === 0) return null

  return (
    // The columns follow the page's width, like the cards above, not the window's: the menu
    // takes 15rem of it from 1024 px.
    <section
      data-testid="dashboard-favourites"
      aria-label={t('dashboard.favouriteAccounts')}
      className="grid grid-cols-1 gap-4 @2xl:grid-cols-2 @min-[65rem]:grid-cols-3"
    >
      {pinned.map((account) => (
        <FavouriteAccountCard
          key={account.id}
          account={account}
          withPerformance={holdingAccountIds.has(account.id)}
          range={range}
          now={now}
        />
      ))}
    </section>
  )
}

function FavouriteAccountCard({
  account,
  withPerformance,
  range,
  now,
}: {
  account: Account
  withPerformance: boolean
  range: Period
  now: Date
}) {
  const { t } = useTranslation()
  const ids = useMemo(() => (withPerformance ? [account.id] : []), [withPerformance, account.id])
  const { data: pnlData, isLoading: isPnlLoading, isLoadingError } = usePnl(ids, range, now)
  // The gain since the purchases stands in for a period's that the history does not prove.
  const overPeriod = pnlData?.periodGain != null
  const pnl =
    (overPeriod ? pnlData.periodGain : hasStandInCost(account) ? null : pnlData?.pnl) ?? null
  const pnlPct = (overPeriod ? pnlData.periodGainPercent : pnlData?.pnlPercent) ?? null
  const pnlColor = signedAmountClass(pnl)
  const isLoan = account.type === 'LOAN'
  // The dashboard weights every figure by the viewer's share, matching the PnL line below.
  const shareRatio = account.sharePercent != null ? account.sharePercent / 100 : 1
  const weightedBalance = account.currentBalanceEur * shareRatio
  const displayBalance = isLoan ? -weightedBalance : weightedBalance

  return (
    <ClickableCard label={account.name} href={`/accounts/${account.id}`} padding={5} height="100%">
      <div className="flex min-w-0 flex-col gap-1">
        <div className="flex min-w-0 items-center justify-between gap-2">
          <Text color="secondary" maxLines={1}>
            {account.name}
          </Text>
          {account.sharePercent != null && (
            <span className="shrink-0 rounded bg-muted px-1.5 py-0.5 text-xs text-muted-foreground">
              {formatPercent(account.sharePercent, { fractionDigits: 0 })}
            </span>
          )}
        </div>
        {/* Neutral ink for a loan too, as on the rest of the page: the minus sign says it is
            owed, and a mortgage being repaid is not an alarm. */}
        <CurrencyDisplay
          value={displayBalance}
          className="block text-2xl font-semibold text-foreground"
        />
        {withPerformance && (
          <div
            className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-sm"
            data-testid={`favourite-performance-${account.id}`}
          >
            <span className="sr-only">{t('dashboard.portfolioPerformance')}</span>
            {isPnlLoading ? (
              <Skeleton height={16} width={96} />
            ) : pnl != null ? (
              <>
                {pnl >= 0 ? (
                  <TrendUpIcon
                    className={cn('shrink-0', pnlColor || 'text-muted-foreground')}
                    size={16}
                  />
                ) : (
                  <TrendDownIcon className={cn('shrink-0', pnlColor)} size={16} />
                )}
                <span className={cn('font-medium', pnlColor)}>
                  <CurrencyDisplay value={pnl} showSign />
                  {pnlPct !== null && (
                    <span className="ml-1 font-normal text-muted-foreground">
                      ({formatPercent(pnlPct, { signed: true })})
                    </span>
                  )}
                </span>
                <span className="text-muted-foreground">
                  {t(overPeriod ? `dashboard.periodChange.${range}` : 'dashboard.sincePurchase')}
                </span>
              </>
            ) : isLoadingError ? (
              <span className="text-muted-foreground">
                {t('dashboard.gain.unknown', { period: t(`dashboard.periodChange.${range}`) })}
              </span>
            ) : (
              <span className="font-medium text-muted-foreground">{t('goals.noData')}</span>
            )}
          </div>
        )}
      </div>
    </ClickableCard>
  )
}
