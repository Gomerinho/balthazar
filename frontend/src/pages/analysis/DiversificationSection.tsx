import { useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import {
  ArrowsClockwiseIcon,
  CaretRightIcon,
  ChartPieSliceIcon,
  ListIcon,
  SquaresFourIcon,
} from '@phosphor-icons/react'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { InfoTip } from '@astryxdesign/core/InfoTip'
// Aliased: Phosphor's ListIcon names the list view.
import { List as RowList, ListItem } from '@astryxdesign/core/List'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Text } from '@astryxdesign/core/Text'
import { CardHeader } from '@/components/shared/CardHeader'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { CountryFlag } from '@/components/shared/CountryFlag'
import { SliceRow } from '@/components/shared/SliceRow'
import { useMoney } from '@/hooks/use-money'
import { OTHERS_SLICE_COLOR, sliceColor } from '@/lib/chart-palette'
import { cn, formatDecimal, formatPercent, translateInsightLabel } from '@/lib/utils'
import { useRefreshSecurityProfiles } from '@/features/analysis/hooks'
import { HoldingClassificationModal } from './HoldingClassificationModal'
import { UnclassifiedBreakdownDialog } from './UnclassifiedBreakdownDialog'
import {
  axisUnclassifiedValue,
  headlineAxis as resolveHeadlineAxis,
  isIncompleteCompositionOnly,
  type DiversificationAxis,
} from './unclassified'
import { SliceContributors } from './SliceContributors'
import {
  BreakdownDonut,
  BreakdownTreemap,
  type BreakdownView,
  type ChartItem,
} from './BreakdownChart'
import type {
  Diversification,
  DiversificationBreakdown,
  DiversificationSecurity,
  DiversificationSlice,
  UnclassifiedLine,
} from '@/types/api'

// Aggregates of whole holdings: cents would only lengthen every amount on the tab.
const WHOLE = { maximumFractionDigits: 0 }

/** Longest list shown before it is cut; the rest are in the unclassified panel. */
const MAX_UNCLASSIFIED_SHOWN = 8

// The donut first: a few shapes say at a glance what leads. The list has every slice.
const VIEWS: { value: BreakdownView; icon: typeof ListIcon; labelKey: string }[] = [
  { value: 'donut', icon: ChartPieSliceIcon, labelKey: 'analysis.diversification.views.donut' },
  { value: 'bar', icon: ListIcon, labelKey: 'analysis.diversification.views.bar' },
  { value: 'treemap', icon: SquaresFourIcon, labelKey: 'analysis.diversification.views.treemap' },
]

const VIEW_STORAGE_KEY = 'picsou.diversification.view'

function storedView(): BreakdownView {
  if (typeof window === 'undefined') return 'donut'
  const saved = window.localStorage.getItem(VIEW_STORAGE_KEY)
  return saved === 'bar' || saved === 'treemap' ? saved : 'donut'
}

/** Below this a slice is thinner than a hairline; it joins the remainder instead. */
const MIN_VISIBLE_PERCENT = 0.5

/** Merges hairline slices into an explicit `other` slice so legend and drill-down stay aligned. */
function mergeOtherSlice(
  base: DiversificationSlice,
  hairlines: DiversificationSlice[],
  mergedPercent: number,
): DiversificationSlice {
  const all = [base, ...hairlines]
  const valueEur = Math.round(all.reduce((acc, s) => acc + s.valueEur, 0) * 100) / 100
  const byTicker = new Map<string, number>()
  let foldedEur = 0
  let foldedCount = 0
  for (const slice of all) {
    let namedInSlice = 0
    for (const c of slice.contributors) {
      if (c.ticker == null) {
        foldedEur += c.valueEur
        foldedCount += Math.max(1, slice.contributorCount - (slice.contributors.length - 1))
      } else {
        namedInSlice += 1
        byTicker.set(c.ticker, (byTicker.get(c.ticker) ?? 0) + c.valueEur)
      }
    }
    if (namedInSlice === 0 && slice.contributors.length === 0 && slice.contributorCount > 0) {
      foldedCount += slice.contributorCount
    }
  }
  const contributors: DiversificationSlice['contributors'] = [...byTicker.entries()]
    .toSorted((a, b) => b[1] - a[1])
    .map(([ticker, val]) => ({
      ticker,
      valueEur: Math.round(val * 100) / 100,
      sharePercent: valueEur > 0 ? Math.round((val / valueEur) * 10000) / 100 : 0,
    }))
  if (foldedEur > 0) {
    contributors.push({
      valueEur: Math.round(foldedEur * 100) / 100,
      sharePercent: valueEur > 0 ? Math.round((foldedEur / valueEur) * 10000) / 100 : 0,
    })
  }
  return {
    label: base.label,
    percent: mergedPercent,
    valueEur,
    contributorCount: byTicker.size + foldedCount,
    contributors,
  }
}

/** The amount a breakdown could not place, as a button that opens the lines behind it. */
function UnclassifiedButton({
  amountEur,
  ariaLabel,
  onClick,
}: {
  amountEur: number
  ariaLabel: string
  onClick: () => void
}) {
  const { t } = useTranslation()
  const money = useMoney()
  return (
    <Button
      variant="secondary"
      size="sm"
      label={ariaLabel}
      endContent={<Icon icon={CaretRightIcon} />}
      onClick={onClick}
    >
      {t('analysis.diversification.unclassifiedAmount', {
        amount: money.amount(amountEur, undefined, WHOLE),
      })}
    </Button>
  )
}

/** A list line and the slot its chevron takes, kept empty on a line that opens nothing. */
function SliceLine({ children, chevron }: { children: ReactNode; chevron?: ReactNode }) {
  return (
    <span className="flex items-center gap-3 py-2">
      <span className="flex min-w-0 flex-1 flex-col gap-1.5">{children}</span>
      <span className="size-4 shrink-0 text-muted-foreground">{chevron}</span>
    </span>
  )
}

function BreakdownAxis({
  breakdown,
  axis,
  title,
  securities,
  view,
  unclassifiedValueEur,
  onOpenUnclassified,
}: {
  breakdown: DiversificationBreakdown
  axis: DiversificationAxis
  title: string
  securities: DiversificationSecurity[]
  view: BreakdownView
  unclassifiedValueEur: number
  onOpenUnclassified: () => void
}) {
  const { t, i18n } = useTranslation()
  const [selected, setSelected] = useState<string | null>(null)
  const headingId = useId()
  const language = i18n.resolvedLanguage ?? i18n.language
  const labelNs =
    axis === 'sectors' ? 'holdings.insight.sectorNames' : 'holdings.insight.countryNames'

  const visible = breakdown.slices.filter((s) => s.percent >= MIN_VISIBLE_PERCENT)
  const hairlines = breakdown.slices.filter((s) => s.percent < MIN_VISIBLE_PERCENT)
  const remainder = hairlines.reduce((acc, s) => acc + s.percent, 0)

  // Ranked by the backend, so the ramp runs from the deepest step on the largest slice down.
  const items: ChartItem[] = visible.map((slice, i) => ({
    key: slice.label,
    label: translateInsightLabel(t, labelNs, slice.label, language),
    percent: slice.percent,
    color: slice.label === 'other' ? OTHERS_SLICE_COLOR : sliceColor(i),
    index: i,
  }))
  let mergedOtherPercent: number | null = null
  if (remainder >= MIN_VISIBLE_PERCENT) {
    const existingOther = items.find((item) => item.key === 'other')
    if (existingOther) {
      mergedOtherPercent = Math.round((existingOther.percent + remainder) * 100) / 100
      existingOther.percent = mergedOtherPercent
    } else {
      items.push({
        key: null,
        label: t('holdings.insight.others'),
        percent: Math.round(remainder * 100) / 100,
        color: OTHERS_SLICE_COLOR,
        index: items.length,
      })
    }
  }

  const rawOpenSlice = selected === null ? null : breakdown.slices.find((s) => s.label === selected)
  const openSlice =
    rawOpenSlice?.label === 'other' && mergedOtherPercent !== null
      ? mergeOtherSlice(rawOpenSlice, hairlines, mergedOtherPercent)
      : rawOpenSlice
  const openItem = items.find((i) => i.key === selected)
  const toggle = (key: string | null) => setSelected(selected === key ? null : key)

  const contributors = (slice: DiversificationSlice, color?: string) => (
    <SliceContributors slice={slice} securities={securities} labelNs={labelNs} color={color} />
  )

  return (
    <section aria-labelledby={headingId} className="flex min-w-0 flex-col gap-3">
      <div className="flex flex-col gap-1.5">
        <div className="flex items-center gap-1.5">
          <Text as="h3" id={headingId} weight="semibold">
            {title}
          </Text>
          <InfoTip
            label={t('analysis.diversification.effectiveHelpLabel', { dimension: title })}
            content={t(
              axis === 'sectors'
                ? 'analysis.diversification.effectiveSectors'
                : 'analysis.diversification.effectiveCountries',
              { value: formatDecimal(breakdown.effectiveCount, 1) },
            )}
          />
        </div>
        {unclassifiedValueEur > 0 && (
          <div>
            <UnclassifiedButton
              amountEur={unclassifiedValueEur}
              ariaLabel={t('analysis.diversification.unclassifiedAxisAria', { dimension: title })}
              onClick={onOpenUnclassified}
            />
          </div>
        )}
      </div>

      {items.length === 0 ? (
        <Text color="secondary">{t('analysis.diversification.noData')}</Text>
      ) : view === 'bar' ? (
        <ul className="flex flex-col">
          {items.map((item) => {
            const isOpen = item.key !== null && selected === item.key
            const row = (
              <SliceRow
                label={item.label}
                percent={item.percent}
                isRemainder={item.key === null || item.key === 'other'}
                mark={axis === 'countries' ? <CountryFlag code={item.key} /> : undefined}
              />
            )
            return (
              <li key={item.key ?? 'remainder'} className="flex flex-col">
                {item.key === null ? (
                  // The folded remainder has nothing behind it to open.
                  <SliceLine>{row}</SliceLine>
                ) : (
                  <button
                    type="button"
                    aria-expanded={isOpen}
                    onClick={() => toggle(item.key)}
                    className={cn(
                      '-mx-2 rounded-md px-2 text-left transition-colors hover:bg-muted/60',
                      isOpen && 'bg-muted/60',
                    )}
                  >
                    <SliceLine
                      chevron={
                        <CaretRightIcon
                          aria-hidden
                          className={cn('size-4 transition-transform', isOpen && 'rotate-90')}
                        />
                      }
                    >
                      {row}
                    </SliceLine>
                  </button>
                )}
                {isOpen && openSlice != null && (
                  <div className="pt-1 pb-2">{contributors(openSlice)}</div>
                )}
              </li>
            )
          })}
        </ul>
      ) : (
        <>
          {view === 'donut' ? (
            <BreakdownDonut items={items} selected={selected} onSelect={setSelected} />
          ) : (
            <>
              <BreakdownTreemap items={items} selected={selected} onSelect={setSelected} />
              <ul className="flex flex-wrap gap-x-1 gap-y-1">
                {items.map((item) => (
                  <li key={item.key ?? 'remainder'}>
                    <button
                      type="button"
                      disabled={item.key === null}
                      onClick={() => toggle(item.key)}
                      aria-pressed={selected === item.key}
                      className={cn(
                        'flex items-center gap-1.5 rounded-md px-1.5 py-0.5 text-xs transition-colors',
                        item.key !== null && 'hover:bg-muted',
                        selected === item.key && 'bg-muted font-medium',
                      )}
                    >
                      <span
                        className="size-2 shrink-0 rounded-[2px]"
                        style={{ backgroundColor: item.color }}
                        aria-hidden="true"
                      />
                      <span className="text-foreground">{item.label}</span>
                      <span className="text-muted-foreground tabular-nums">
                        {formatPercent(item.percent)}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            </>
          )}
          {openSlice != null && contributors(openSlice, openItem?.color ?? OTHERS_SLICE_COLOR)}
        </>
      )}
    </section>
  )
}

/** Looks up the profiles of the held securities now, instead of waiting for the weekly pass. */
function RefreshProfilesButton() {
  const { t } = useTranslation()
  const refresh = useRefreshSecurityProfiles()
  return (
    <Button
      variant="secondary"
      size="sm"
      icon={<Icon icon={ArrowsClockwiseIcon} />}
      label={t('analysis.classification.refresh')}
      isLoading={refresh.isPending}
      onClick={() =>
        refresh.mutate(undefined, {
          onSuccess: (result) =>
            toast.success(
              result.alreadyRunning
                ? t('analysis.classification.refreshAlready')
                : t('analysis.classification.refreshQueued', { count: result.queuedTickers }),
            ),
        })
      }
    />
  )
}

function UnclassifiedList({
  data,
  onEdit,
}: {
  data: Diversification
  onEdit: (line: UnclassifiedLine) => void
}) {
  const { t } = useTranslation()
  const money = useMoney()

  const lines = data.unclassified
  const shown = lines.slice(0, MAX_UNCLASSIFIED_SHOWN)
  const hidden = lines.length - shown.length
  // Already looked up and still unplaced: only a person can fix it, so offering a lookup would
  // promise a fix that cannot come.
  const anyPending = lines.some((line) => !line.profileLooked)

  return (
    <div className="@container flex flex-col gap-3 border-t border-border pt-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Text weight="semibold">{t('analysis.classification.listTitle')}</Text>
        {anyPending && <RefreshProfilesButton />}
      </div>

      {/* The line itself opens the classification, as a to-do row does: a "Classify" button
          beside each amount set two things at the end of every line, and none on the lines it
          cannot help. Those lines keep an empty slot where the chevron goes, so every amount
          stands in one column. */}
      <RowList density="compact" edge="outset" hasDividers>
        {shown.map((line) => {
          const isIncomplete = isIncompleteCompositionOnly(data, line.ticker)
          const canEdit = line.accountId != null && !isIncomplete
          const state = line.profileLooked
            ? t('analysis.classification.missing', {
                fields: [
                  line.sectorMissing && t('analysis.classification.sector'),
                  line.countryMissing && t('analysis.classification.country'),
                ]
                  .filter(Boolean)
                  .join(', '),
              })
            : t('analysis.classification.notLookedUp')
          return (
            <ListItem
              key={line.ticker}
              onClick={canEdit ? () => onEdit(line) : undefined}
              label={
                <span className="flex flex-wrap items-baseline gap-x-2">
                  <Text weight="medium" className="[overflow-wrap:anywhere]">
                    {line.name ?? line.ticker}
                  </Text>
                  {line.name && (
                    <Text type="supporting" color="secondary">
                      {line.ticker}
                    </Text>
                  )}
                </span>
              }
              description={
                // Why a line cannot be placed is the part to read: at body size, not supporting.
                <Text type={isIncomplete ? 'body' : 'supporting'} color="secondary">
                  {isIncomplete ? t('analysis.diversification.incompleteCompositionHint') : state}
                </Text>
              }
              endContent={
                <span className="flex items-center gap-2">
                  <Text weight="medium" hasTabularNumbers>
                    {money.amount(line.valueEur, undefined, WHOLE)}
                  </Text>
                  <span className="flex size-5 items-center justify-center">
                    {canEdit && <Icon icon="chevronRight" color="secondary" />}
                  </span>
                </span>
              }
            />
          )
        })}
      </RowList>

      {hidden > 0 && (
        <Text type="supporting" color="secondary">
          {t('analysis.classification.andMore', { count: hidden })}
        </Text>
      )}
    </div>
  )
}

interface ClassificationTarget {
  accountId?: number
  ticker: string
  name?: string
}

/** The tab's one sentence: the heaviest country and the heaviest sector, stated and not judged. */
function conclusionOf(
  data: Diversification,
  t: ReturnType<typeof useTranslation>['t'],
  language: string | undefined,
): string {
  const heaviest = [
    { slices: data.countries.slices, labelNs: 'holdings.insight.countryNames' },
    { slices: data.sectors.slices, labelNs: 'holdings.insight.sectorNames' },
  ].flatMap(({ slices, labelNs }) => {
    const top = slices.find((s) => s.label !== 'other')
    if (top == null) return []
    return t('analysis.diversification.conclusion.slice', {
      label: translateInsightLabel(t, labelNs, top.label, language),
      percent: formatPercent(top.percent, { fractionDigits: 0 }),
    })
  })
  // Only the undisclosed remainder is known: there is nothing to name.
  if (heaviest.length === 0) return t('analysis.diversification.breakdownTitle')
  return t('analysis.diversification.conclusion.heaviest', {
    count: heaviest.length,
    list: heaviest.join(t('analysis.diversification.conclusion.and')),
  })
}

/**
 * Analysis → Diversification: one sentence on where the stocks and ETFs lean, what the breakdown
 * covers, the lines it could not place (first, since they are what the member can act on), then
 * each axis as a donut, a ranked list or a treemap.
 */
export function DiversificationSection({ data }: { data: Diversification }) {
  const { t, i18n } = useTranslation()
  const [editing, setEditing] = useState<ClassificationTarget | null>(null)
  const [dialogAxis, setDialogAxis] = useState<DiversificationAxis | null>(null)
  const [view, setView] = useState<BreakdownView>(storedView)
  const language = i18n.resolvedLanguage ?? i18n.language

  function chooseView(next: BreakdownView) {
    setView(next)
    window.localStorage.setItem(VIEW_STORAGE_KEY, next)
  }

  const hasHoldings = data.totalValueEur > 0
  const hasBreakdowns =
    data.sectors.slices.some((s) => s.percent >= MIN_VISIBLE_PERCENT) ||
    data.countries.slices.some((s) => s.percent >= MIN_VISIBLE_PERCENT)
  const headlineAxis = resolveHeadlineAxis(data)

  if (!hasHoldings) {
    return (
      <Card padding={5}>
        <Text color="secondary">{t('analysis.diversification.noHoldings')}</Text>
      </Card>
    )
  }

  return (
    <div className="flex flex-col gap-4">
      <Card padding={5}>
        <div className="flex flex-col gap-4">
          <div className="flex flex-col gap-2">
            <Text type="large" weight="semibold">
              {hasBreakdowns
                ? conclusionOf(data, t, language)
                : t('analysis.diversification.pendingProfiles')}
            </Text>
            {/* Said only when something is missing. The unplaced amount opens from each axis
                below, not a third time here. */}
            {hasBreakdowns && data.coveragePercent < 100 && (
              <FactTable>
                <FactRow
                  id="coverage"
                  label={t('analysis.diversification.coverageLabel')}
                  help={{
                    label: t('analysis.diversification.coverageLabel'),
                    content: t('analysis.diversification.coverage', {
                      value: formatPercent(data.coveragePercent),
                    }),
                  }}
                  value={formatPercent(data.coveragePercent)}
                />
              </FactTable>
            )}
          </div>

          {data.unclassified.length > 0 && (
            <UnclassifiedList
              data={data}
              onEdit={(line) =>
                setEditing({
                  accountId: line.accountId,
                  ticker: line.ticker,
                  name: line.name,
                })
              }
            />
          )}
        </div>
      </Card>

      {hasBreakdowns && (
        <Card padding={5}>
          <CardHeader
            title={t('analysis.diversification.breakdownTitle')}
            actions={
              <SegmentedControl
                label={t('analysis.diversification.viewLabel')}
                value={view}
                onChange={(v) => chooseView(v as BreakdownView)}
                size="sm"
              >
                {VIEWS.map(({ value, icon, labelKey }) => (
                  <SegmentedControlItem
                    key={value}
                    value={value}
                    label={t(labelKey)}
                    icon={<Icon icon={icon} />}
                    isLabelHidden
                  />
                ))}
              </SegmentedControl>
            }
          />
          {/* Side by side once the card can give each axis about 380 px. */}
          <div className="@container">
            <div className="grid gap-x-10 gap-y-8 @3xl:grid-cols-2">
              <BreakdownAxis
                // A slice opened in one view may not be drawn in the next.
                key={`sectors-${view}`}
                breakdown={data.sectors}
                axis="sectors"
                title={t('analysis.diversification.sectors')}
                securities={data.securities}
                view={view}
                unclassifiedValueEur={axisUnclassifiedValue(data, 'sectors')}
                onOpenUnclassified={() => setDialogAxis('sectors')}
              />
              <BreakdownAxis
                key={`countries-${view}`}
                breakdown={data.countries}
                axis="countries"
                title={t('analysis.diversification.countries')}
                securities={data.securities}
                view={view}
                unclassifiedValueEur={axisUnclassifiedValue(data, 'countries')}
                onOpenUnclassified={() => setDialogAxis('countries')}
              />
            </div>
          </div>
        </Card>
      )}

      {/* Siblings, not nested: two overlays in one subtree fight over the focus trap. While the
          classification dialog is open, the panel closes, and it comes back when the dialog does. */}
      <UnclassifiedBreakdownDialog
        open={dialogAxis !== null && editing === null}
        axis={dialogAxis ?? headlineAxis}
        data={data}
        onAxisChange={setDialogAxis}
        onClassify={(item) =>
          setEditing({ accountId: item.accountId, ticker: item.ticker, name: item.name })
        }
        onClose={() => setDialogAxis(null)}
      />

      <HoldingClassificationModal
        open={editing !== null}
        accountId={editing?.accountId ?? null}
        ticker={editing?.ticker ?? null}
        name={editing?.name}
        onClose={() => setEditing(null)}
      />
    </div>
  )
}
