import type { CSSProperties, ReactNode } from 'react'
import { Text } from '@astryxdesign/core/Text'
import { cn, formatPercent } from '@/lib/utils'

interface SliceRowProps {
  label: string
  percent: number
  /** Grey instead of the accent: the row holds whatever has no name of its own. */
  isRemainder?: boolean
  /** A small mark before the name, such as a country's flag. */
  mark?: ReactNode
  /** The same slice's weight in a reference index, drawn as a tick across the bar. */
  referencePercent?: number
}

/** The tick that marks the reference on a bar, also shown alone as its legend. */
export function ReferenceTick({ className, style }: { className?: string; style?: CSSProperties }) {
  return (
    <span
      aria-hidden
      className={cn('block w-[3px] rounded-full bg-foreground ring-2 ring-card', className)}
      style={style}
    />
  )
}

/**
 * One row of a breakdown drawn as a list: the slice's name and share over a bar in the accent, on
 * a scale of 0 to 100% that every row shares. Drawn with spans so the whole row can be a button.
 * Its track and fill are Astryx's ProgressBar colours, so the Balance tab's bars and these read
 * as one.
 */
export function SliceRow({
  label,
  percent,
  isRemainder = false,
  mark,
  referencePercent,
}: SliceRowProps) {
  const width = Number.isFinite(percent) ? Math.min(100, Math.max(0, percent)) : 0
  return (
    <>
      <span className="flex items-baseline justify-between gap-3">
        <span className="flex min-w-0 items-baseline gap-2">
          {mark && <span className="shrink-0 self-center">{mark}</span>}
          <Text className="min-w-0 [overflow-wrap:anywhere]">{label}</Text>
        </span>
        <Text color="secondary" hasTabularNumbers className="shrink-0">
          {formatPercent(percent)}
        </Text>
      </span>
      <span className="relative block">
        <span
          aria-hidden
          className="block h-2 overflow-hidden rounded-full bg-[var(--color-border-emphasized)]"
        >
          {width > 0 && (
            <span
              data-slot="slice-fill"
              className={cn(
                'block h-full min-w-1 rounded-full',
                isRemainder ? 'bg-muted-foreground' : 'bg-[var(--color-accent)]',
              )}
              style={{ width: `${width}%` }}
            />
          )}
        </span>
        {referencePercent != null && (
          <ReferenceTick
            className="absolute -inset-y-1 -translate-x-1/2"
            style={{ left: `${Math.min(100, Math.max(0, referencePercent))}%` }}
          />
        )}
      </span>
    </>
  )
}
