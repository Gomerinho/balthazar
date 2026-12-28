import { Text } from '@astryxdesign/core/Text'
import { cn, formatPercent } from '@/lib/utils'

interface SliceRowProps {
  label: string
  percent: number
  /** Grey instead of the accent: the row holds whatever has no name of its own. */
  isRemainder?: boolean
}

/**
 * One row of a breakdown drawn as a list: the slice's name and share over a bar in the accent, on
 * a scale of 0 to 100% that every row shares. Drawn with spans so the whole row can be a button.
 * Its track and fill are Astryx's ProgressBar colours, so the Balance tab's bars and these read
 * as one.
 */
export function SliceRow({ label, percent, isRemainder = false }: SliceRowProps) {
  const width = Number.isFinite(percent) ? Math.min(100, Math.max(0, percent)) : 0
  return (
    <>
      <span className="flex items-baseline justify-between gap-3">
        <Text className="min-w-0 [overflow-wrap:anywhere]">{label}</Text>
        <Text color="secondary" hasTabularNumbers className="shrink-0">{formatPercent(percent)}</Text>
      </span>
      <span aria-hidden className="block h-2 overflow-hidden rounded-full bg-[var(--color-border-emphasized)]">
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
    </>
  )
}
