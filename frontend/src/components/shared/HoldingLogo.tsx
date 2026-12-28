import type { ReactNode } from 'react'
import { LogoImage } from '@/components/shared/LogoImage'
import { useDarkTheme } from '@/hooks/use-dark-theme'
import { bundledHoldingLogoUrl } from '@/lib/provider-logos'
import { cn, deriveMonogram } from '@/lib/utils'

/**
 * A holding's mark, sized to sit in a table's first column beside its ticker.
 *
 * A broken or absent image leaves the fallback in place (`LogoImage`). A crypto mark is a CoinGecko
 * URL; a share or fund mark is Picsou's own `/api/instrument-logos` endpoint, see
 * `docs/features/holding-logos.md`.
 *
 * What is deliberate:
 *
 * - The image is sized to the same box as the fallback rather than overflowing it. Coin logos are
 *   circular PNGs with transparent margins, so `object-contain` inside a fixed square keeps the
 *   mark from being cropped at the edges on a table row that is taller than the mark.
 * - The fallback is the **name's** initials, not the ticker. Every caller already renders the ticker
 *   as text in the same row or header, so a ticker fallback would print it twice. Initials read as
 *   a mark where an empty disc read as a missing image. A holding without a name (an exchange coin line), or whose name is only
 *   its ticker (a nameless dividend), keeps the empty disc, since its only initials would be the
 *   ticker's. Either way the column width stays stable.
 * - `logoUrlDark` is used under the dark palette when the source drew a separate mark for it. A
 *   black logo (Apple's) on the light variant would otherwise vanish against a dark table.
 * - A holding the backend has no mark for may still get a bundled one from its ticker prefix
 *   (`bundledHoldingLogoUrl`): a CORUM Life fund line shows CORUM's mark instead of initials.
 * - A caller may pass its own `fallback`: the accounts page's positions card draws the kind of
 *   asset, as its account rows do, where two-letter initials told Amazon from Apple ("AI") badly.
 */
export function HoldingLogo({
  logoUrl,
  logoUrlDark,
  ticker,
  name,
  className,
  fallback,
}: {
  logoUrl: string | null | undefined
  logoUrlDark?: string | null
  /** The image's accessible name, so the asset is read whether or not the mark loads. */
  ticker: string
  /** The holding's name, whose initials stand in for a missing mark. Blank, or equal to the ticker, the disc stays empty. */
  name?: string | null
  className?: string
  /** What stands in for a missing mark, in place of the name's initials. */
  fallback?: ReactNode
}) {
  const dark = useDarkTheme()
  const url = (dark && logoUrlDark) || logoUrl || bundledHoldingLogoUrl(ticker, name)
  // The dividend API substitutes the ticker for a missing name.
  const label = name?.trim()
  const monogram =
    label && label.toLowerCase() !== ticker.toLowerCase() ? deriveMonogram(label) : ''

  return (
    <LogoImage
      src={url}
      alt={ticker}
      className={cn(
        'bg-muted text-[0.6rem] font-semibold text-muted-foreground after:absolute after:inset-0 after:rounded-full after:border after:border-border',
        className,
      )}
      fallback={fallback ?? monogram}
    />
  )
}
