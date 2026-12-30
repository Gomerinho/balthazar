import { useCallback, useRef, useState } from 'react'
import { OTHERS_SLICE_COLOR, sliceColor, sliceInk } from '@/lib/chart-palette'
import { Text } from '@astryxdesign/core/Text'
import { useTranslation } from 'react-i18next'
import { Pie, PieChart, Sector, type PieSectorShapeProps } from 'recharts'
import { ChartContainer, type ChartConfig } from '@/components/shared/chart'
import { omit } from '@/lib/omit'
import { squarify } from '@/lib/treemap'
import { cn, formatPercent } from '@/lib/utils'

/** The three ways a breakdown can be drawn. */
export type BreakdownView = 'bar' | 'donut' | 'treemap'

export interface ChartItem {
  /** The backend's stable label; null on the folded remainder, which nothing sits behind. */
  key: string | null
  label: string
  percent: number
  color: string
  /** The slice's weight in the reference index, when published. */
  referencePercent?: number
  /** Rank in the breakdown, largest first: picks the label ink a tile needs on its colour. */
  index: number
}

const CHART_CONFIG = { value: { label: 'Part' } } satisfies ChartConfig

/** More shapes than this stop being told apart; the list view has every slice. */
const DONUT_NAMED_SLICES = 5

/** The largest slices, and one remainder for all the others. */
function donutItems(items: ChartItem[], othersLabel: string): ChartItem[] {
  const named = items.filter((i) => i.key !== null && i.key !== 'other')
  const shown = named.slice(0, DONUT_NAMED_SLICES)
  const rest = items.filter((i) => !shown.includes(i))
  // Every other step of the ramp: neighbours stand further apart than in a chart of ten.
  const donut = shown.map((item, i) => ({ ...item, color: sliceColor(i * 2) }))
  const [only, ...others] = rest
  if (!only) return donut
  return [
    ...donut,
    {
      // One slice alone keeps its key, so it still opens; several folded together have none.
      ...(others.length === 0 ? only : { key: null, label: othersLabel }),
      percent: rest.reduce((acc, i) => acc + i.percent, 0),
      color: OTHERS_SLICE_COLOR,
      index: donut.length,
    },
  ]
}

/** A donut with the leading slice, or the one selected, written in its hole, and its legend. */
export function BreakdownDonut({
  items,
  selected,
  onSelect,
}: {
  items: ChartItem[]
  selected: string | null
  onSelect: (key: string | null) => void
}) {
  const { t } = useTranslation()
  const data = donutItems(items, t('holdings.insight.others'))
  const center = data.find((i) => i.key !== null && i.key === selected) ?? data[0]
  const toggle = (key: string | null) => onSelect(selected === key ? null : key)

  return (
    <div className="@container">
      <div className="flex flex-col items-center gap-5 @sm:flex-row">
        <div className="relative size-48 shrink-0">
          <ChartContainer config={CHART_CONFIG} className="aspect-auto size-full">
            <PieChart>
              <Pie
                data={data}
                dataKey="percent"
                nameKey="label"
                innerRadius="68%"
                outerRadius="100%"
                startAngle={90}
                endAngle={-270}
                paddingAngle={2}
                strokeWidth={0}
                isAnimationActive={false}
                onClick={(_, i) => {
                  const key = data[i]?.key ?? null
                  if (key !== null) toggle(key)
                }}
                shape={(sector: PieSectorShapeProps) => {
                  const item = sector.payload as ChartItem
                  return (
                    <Sector
                      // Recharts leaves its own `key` among them, which React refuses in a spread.
                      {...omit(sector, ['key'])}
                      fill={item.color}
                      opacity={selected === null || selected === item.key ? 1 : 0.35}
                      className={item.key === null ? undefined : 'cursor-pointer'}
                    />
                  )
                }}
              />
            </PieChart>
          </ChartContainer>
          {/* The legend says the same to a screen reader. */}
          <div
            aria-hidden
            className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center px-9 text-center"
          >
            <span className="text-2xl font-semibold tabular-nums">
              {center && formatPercent(center.percent, { fractionDigits: 0 })}
            </span>
            <span className="text-xs text-balance text-muted-foreground">{center?.label}</span>
          </div>
        </div>
        <ul className="flex w-full min-w-0 flex-1 flex-col">
          {data.map((item) => (
            <li key={item.label}>
              <button
                type="button"
                disabled={item.key === null}
                onClick={() => toggle(item.key)}
                aria-pressed={selected === item.key}
                className={cn(
                  'flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left transition-colors',
                  item.key !== null && 'hover:bg-muted',
                  item.key !== null && selected === item.key && 'bg-muted',
                )}
              >
                <span
                  className="size-2.5 shrink-0 rounded-[3px]"
                  style={{ backgroundColor: item.color }}
                  aria-hidden="true"
                />
                <Text className="min-w-0 flex-1">{item.label}</Text>
                <Text color="secondary" hasTabularNumbers>
                  {formatPercent(item.percent, { fractionDigits: 0 })}
                </Text>
              </button>
            </li>
          ))}
        </ul>
      </div>
    </div>
  )
}

/** The treemap's height; its width is the card's, measured. */
const TREEMAP_HEIGHT = 220
/**
 * Upper bound of one glyph's advance in a tile's 12px label, its line height, and the tile's
 * padding around it: a name is printed whole, on two lines at most, or not at all, never cut to
 * « Consommati… ». The legend under the tiles names every one.
 */
const LABEL_CHAR_PX = 6.8
const LABEL_LINE_PX = 16
const LABEL_PADDING_PX = 16
const LABEL_MAX_LINES = 2

/** The lines a tile's name takes at `width`, its words never split; null when one cannot fit. */
function labelLines(label: string, width: number): number | null {
  const room = width - LABEL_PADDING_PX
  let lines = 1
  let used = 0
  for (const word of label.split(/\s+/)) {
    const wordPx = word.length * LABEL_CHAR_PX
    if (wordPx > room) return null
    const next = used === 0 ? wordPx : used + LABEL_CHAR_PX + wordPx
    if (next <= room) used = next
    else {
      lines += 1
      used = wordPx
    }
  }
  return lines
}

/**
 * The width of the element the returned ref is attached to, kept current as it resizes; zero
 * until measured (and in jsdom, which has no layout).
 */
function useBoxWidth(): [(node: HTMLElement | null) => void, number] {
  const [width, setWidth] = useState(0)
  const observer = useRef<ResizeObserver | null>(null)
  const ref = useCallback((node: HTMLElement | null) => {
    observer.current?.disconnect()
    observer.current = null
    if (!node) return
    setWidth(node.getBoundingClientRect().width)
    if (typeof ResizeObserver === 'undefined') return
    observer.current = new ResizeObserver(([entry]) => {
      if (entry) setWidth(entry.contentRect.width)
    })
    observer.current.observe(node)
  }, [])
  return [ref, width]
}

export function BreakdownTreemap({
  items,
  selected,
  onSelect,
}: {
  items: ChartItem[]
  selected: string | null
  onSelect: (key: string | null) => void
}) {
  const [ref, width] = useBoxWidth()
  // Laid out for the box's real shape: squares in a square are slivers in a box 2.5 times wider.
  // Unmeasured, a square stands in.
  const aspect = width > 0 ? width / TREEMAP_HEIGHT : 1
  const rects = squarify(items, (i) => i.percent, aspect)

  return (
    <div
      ref={ref}
      className="relative w-full overflow-hidden rounded-xl"
      style={{ height: TREEMAP_HEIGHT }}
    >
      {rects.map(({ x, y, w, h, item }) => {
        const px = { w: (w / 100) * width, h: (h / 100) * TREEMAP_HEIGHT }
        const lines = labelLines(item.label, px.w)
        const nameFits =
          lines != null &&
          lines <= LABEL_MAX_LINES &&
          px.h >= LABEL_PADDING_PX + lines * LABEL_LINE_PX
        const shareFits = nameFits && px.h >= LABEL_PADDING_PX + (lines + 1) * LABEL_LINE_PX
        return (
          <button
            type="button"
            key={item.label}
            disabled={item.key === null}
            onClick={() => onSelect(selected === item.key ? null : item.key)}
            aria-pressed={selected === item.key}
            // Named for a screen reader whatever the tile has room to print.
            aria-label={`${item.label} ${formatPercent(item.percent)}`}
            className={cn(
              'absolute overflow-hidden text-left transition-opacity',
              item.key !== null && 'cursor-pointer',
            )}
            style={{
              left: `${x}%`,
              top: `${y}%`,
              width: `${w}%`,
              height: `${h}%`,
              backgroundColor: item.color,
              opacity: selected === null || selected === item.key ? 1 : 0.35,
              // The card's colour between tiles, so each reads apart in both themes.
              boxShadow: 'inset 0 0 0 1px var(--card)',
            }}
          >
            {nameFits && (
              // The ink follows the tile's step of the ramp: white on the deep greens, Forest on the
              // pale ones and on the grey remainder, each at 4.5:1 or more.
              <span
                aria-hidden="true"
                className="pointer-events-none absolute inset-x-2 top-1.5 text-xs/4 font-medium"
                style={{
                  color:
                    item.key === null || item.key === 'other'
                      ? 'var(--color-foreground)'
                      : sliceInk(item.index),
                }}
              >
                {item.label}
                {shareFits && (
                  <span className="block text-xs font-normal tabular-nums opacity-85">
                    {formatPercent(item.percent)}
                  </span>
                )}
              </span>
            )}
          </button>
        )
      })}
    </div>
  )
}
