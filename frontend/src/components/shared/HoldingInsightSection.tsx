import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { TFunction } from 'i18next'
import { Button } from '@astryxdesign/core/Button'
import { Text } from '@astryxdesign/core/Text'
import { CountryFlag } from '@/components/shared/CountryFlag'
import { SliceRow } from '@/components/shared/SliceRow'
import { useSecurityInsight } from '@/features/accounts/hooks'
import type { PriceLine } from '@/features/accounts/api'
import type { WeightedSlice } from '@/types/api'
import { formatDate, formatPercent, translateInsightLabel } from '@/lib/utils'

/** Rows shown before « show all ». */
const FIRST_ROWS = 5

/** Above this share a fund has one sector, and a sentence says so better than a list. */
const SINGLE_SECTOR_PERCENT = 95

/** Below this the remainder is rounding, not holdings left out. */
const MIN_REMAINDER_PERCENT = 0.5

interface HoldingInsightSectionProps {
  ticker: string | null
  name: string | null
  open: boolean
  /** The line shown: the instrument its price follows stands in when its own insight is empty. */
  line?: PriceLine | null
}

/**
 * What a fund holds: its companies, countries and sectors, as ranked lists. Shown for a fund only; a
 * share's kind ("Stock", "ETF") is one of the position's facts, read from the same query.
 */
export function HoldingInsightSection({
  ticker,
  name,
  open,
  line = null,
}: HoldingInsightSectionProps) {
  const { t, i18n } = useTranslation()
  // oxlint-disable-next-line app/query-error -- most lines have no composition at all, and the section is a bonus: a failed read hides it too
  const { data, isLoading } = useSecurityInsight(ticker, name, open, line)
  const language = i18n.resolvedLanguage ?? i18n.language

  // Nothing while it loads: most lines are shares, which have no composition, and a placeholder
  // would only make the panel jump when it goes away. Demo mode and unknown tickers return an
  // empty object, which shows nothing either.
  if (!ticker || isLoading || !data?.assetType) return null
  const composition = data.composition
  if (!composition && data.assetType !== 'ETF') return null

  return (
    <section
      className="flex flex-col gap-4 border-t border-border pt-5"
      aria-labelledby={`insight-${ticker}`}
    >
      <Text id={`insight-${ticker}`} weight="semibold">
        {t('holdings.insight.title')}
      </Text>
      {/* Borrowed from the instrument whose price the line follows: said before anything of it. */}
      {data.followed && (
        <Text type="supporting" color="secondary">
          {t('holdings.insight.followed', { target: data.followed })}
        </Text>
      )}
      {composition ? (
        <div className="flex flex-col gap-4">
          <CompositionList
            key={`${ticker}-companies`}
            axis="companies"
            slices={composition.companies}
            t={t}
            language={language}
          />
          <CompositionList
            key={`${ticker}-countries`}
            axis="countries"
            slices={composition.countries}
            t={t}
            language={language}
          />
          <CompositionList
            key={`${ticker}-sectors`}
            axis="sectors"
            slices={composition.sectors}
            t={t}
            language={language}
          />
          {/* Where the breakdown comes from and how old it is, one a line: joined by « · », the
              two read as one run. */}
          {(composition.source || composition.asOf) && (
            <div className="flex flex-col">
              {composition.source && (
                <Text type="supporting" color="secondary">
                  {t('holdings.insight.source', { source: composition.source })}
                </Text>
              )}
              {composition.asOf && (
                <Text type="supporting" color="secondary">
                  {t('holdings.insight.asOf', { date: formatDate(composition.asOf) })}
                </Text>
              )}
            </div>
          )}
        </div>
      ) : (
        <Text type="supporting" color="secondary">
          {t('holdings.insight.unavailable')}
        </Text>
      )}
    </section>
  )
}

const LABEL_NAMESPACES = {
  companies: undefined,
  countries: 'holdings.insight.countryNames',
  sectors: 'holdings.insight.sectorNames',
} as const

interface CompositionListProps {
  axis: keyof typeof LABEL_NAMESPACES
  slices: WeightedSlice[]
  t: TFunction
  language?: string
}

/** One breakdown, largest first, with what the source does not name last. */
function CompositionList({ axis, slices, t, language }: CompositionListProps) {
  const [showsAll, setShowsAll] = useState(false)
  const titleId = useId()
  if (slices.length === 0) return null

  const labelNs = LABEL_NAMESPACES[axis]
  const named = (labelNs ? slices.filter((s) => s.label !== 'other') : slices).toSorted(
    (a, b) => b.percent - a.percent,
  )
  const sum = named.reduce((acc, s) => acc + s.percent, 0)
  const remainder = Math.max(0, Math.round((100 - sum) * 10) / 10)

  const rows = named.map((slice) => ({
    key: slice.label,
    label: labelNs ? translateInsightLabel(t, labelNs, slice.label, language) : slice.label,
    percent: slice.percent,
    isRemainder: false,
  }))
  const largest = rows[0]
  const isSingleSector =
    axis === 'sectors' && largest !== undefined && largest.percent > SINGLE_SECTOR_PERCENT

  if (remainder > MIN_REMAINDER_PERCENT) {
    rows.push({
      key: 'other',
      label:
        axis === 'companies'
          ? t('holdings.insight.outsideTop', { named: named.length })
          : t('holdings.insight.others'),
      percent: remainder,
      isRemainder: true,
    })
  }
  const visible = showsAll ? rows : rows.slice(0, FIRST_ROWS)
  // On three companies or fewer it would only add up the whole list.
  const topThree =
    axis === 'companies' && named.length > 3
      ? named.slice(0, 3).reduce((acc, s) => acc + s.percent, 0)
      : null

  return (
    <div className="flex flex-col gap-1">
      <div id={titleId} className="flex flex-wrap items-baseline justify-between gap-x-3">
        <Text weight="medium">{t(`holdings.insight.${axis}`)}</Text>
        {topThree !== null && (
          <Text type="supporting" color="secondary" hasTabularNumbers>
            {t('holdings.insight.topThree', { percent: formatPercent(topThree) })}
          </Text>
        )}
      </div>
      {isSingleSector ? (
        <Text>
          {t('holdings.insight.singleSector', {
            sector: largest.label,
            percent: formatPercent(largest.percent),
          })}
        </Text>
      ) : (
        <ul aria-labelledby={titleId} className="flex flex-col">
          {visible.map((row, i) => (
            // oxlint-disable-next-line react/no-array-index-key -- two companies may share a name, and a row holds no state
            <li key={`${row.label}-${i}`} className="flex flex-col gap-1.5 py-2">
              <SliceRow
                label={row.label}
                percent={row.percent}
                isRemainder={row.isRemainder}
                mark={axis === 'countries' ? <CountryFlag code={row.key} /> : undefined}
              />
            </li>
          ))}
        </ul>
      )}
      {!isSingleSector && rows.length > FIRST_ROWS && (
        <div>
          <Button
            variant="secondary"
            size="sm"
            label={
              showsAll
                ? t('holdings.insight.showLess')
                : t('holdings.insight.showAll', { total: rows.length })
            }
            aria-expanded={showsAll}
            aria-describedby={titleId}
            onClick={() => setShowsAll(!showsAll)}
          />
        </div>
      )}
    </div>
  )
}
