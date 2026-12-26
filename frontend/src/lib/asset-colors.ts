import type { AssetGroup } from '@/features/accounts/asset-groups'
import type { WealthTier } from '@/types/api'

/**
 * The colour of each asset class, one definition for every breakdown by class: `--asset-*` in
 * `index.css`, with a dark step where the light one would vanish on navy. Families the palette
 * does not name take the nearest one: money lent, to a platform or to a relative, is a bond.
 * Breakdowns of anything else (sectors, countries) use the ramp in `chart-palette.ts`.
 */
export const ASSET_GROUP_COLOR: Record<AssetGroup, string> = {
  REAL_ESTATE: 'var(--asset-real-estate)',
  STOCKS: 'var(--asset-stocks)',
  CHECKING: 'var(--asset-cash)',
  SAVINGS: 'var(--asset-cash)',
  CROWDFUNDING: 'var(--asset-bonds)',
  RECEIVABLES: 'var(--asset-bonds)',
  CRYPTO: 'var(--asset-crypto)',
  METALS: 'var(--asset-metals)',
  DEBTS: 'var(--asset-debts)',
  OTHER: 'var(--color-border-control)',
}

export const WEALTH_TIER_COLOR: Record<WealthTier, string> = {
  SAFETY_NET: 'var(--asset-cash)',
  REAL_ESTATE: 'var(--asset-real-estate)',
  EQUITY: 'var(--asset-stocks)',
  CRYPTO: 'var(--asset-crypto)',
  ALTERNATIVE: 'var(--asset-bonds)',
}
