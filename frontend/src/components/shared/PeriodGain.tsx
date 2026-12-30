import { useTranslation } from 'react-i18next'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { FactRow } from '@/components/shared/FactTable'
import { PeriodChange } from '@/components/shared/PeriodChange'
import type { PeriodGainState } from '@/features/dashboard/use-period-gain'
import { useMoney } from '@/hooks/use-money'
import { signedAmountClass } from '@/lib/money'
import type { Period } from '@/lib/periods'
import { cn, formatPercent } from '@/lib/utils'

/**
 * Under an investment's value: what it earned over the period, instead of how the value moved.
 * That move counts the money paid in, and a deposit read as a performance.
 */
export function PeriodGain({ state, period }: { state: PeriodGainState; period: Period }) {
  const { t } = useTranslation()
  if (state.status === 'none') return null
  if (state.status === 'loading') return <Skeleton width={220} height={24} />
  const words = t(`dashboard.periodChange.${period}`)
  if (state.status === 'unknown') {
    return (
      <div className="flex items-center gap-1.5">
        <Text color="secondary">{t('dashboard.gain.unknown', { period: words })}</Text>
        {!state.failed && (
          <InfoTip
            label={t('dashboard.gain.unknownHelpLabel')}
            content={t('dashboard.gain.unknownHelp')}
          />
        )}
      </div>
    )
  }
  const { gain, percent, without } = state
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-1.5">
        <PeriodChange
          delta={gain}
          share={percent != null ? percent / 100 : null}
          period={t(gain < 0 ? 'dashboard.gain.lost' : 'dashboard.gain.earned', { period: words })}
          wholeUnits={Math.abs(gain) >= 100}
        />
        <InfoTip label={t('dashboard.gain.helpLabel')} content={t('dashboard.gain.help')} />
      </div>
      {without && (
        <Text type="supporting" color="secondary">
          {without}
        </Text>
      )}
    </div>
  )
}

/**
 * Under a whole wealth: the part of its change the investments earned, on a line of its own. The
 * rest is money added or taken out. Nothing while it is unknown.
 */
export function PeriodGainRow({ state, period }: { state: PeriodGainState; period: Period }) {
  const { t } = useTranslation()
  const money = useMoney()
  if (state.status !== 'known') return null
  const { gain, percent, without } = state
  const words = t(`dashboard.periodChange.${period}`)
  return (
    <FactRow
      id="periodGain"
      label={t(gain < 0 ? 'dashboard.gain.labelLoss' : 'dashboard.gain.label')}
      help={{ label: t('dashboard.gain.helpLabel'), content: t('dashboard.gain.help') }}
      value={
        <span className={cn('whitespace-nowrap', signedAmountClass(gain))}>
          {gain > 0 && '+'}
          {money.amount(gain, undefined, { maximumFractionDigits: 0 })}
          {percent != null && ` (${formatPercent(percent, { signed: true })})`}
        </span>
      }
      detail={without ? `${words}, ${without.charAt(0).toLowerCase()}${without.slice(1)}` : words}
    />
  )
}
