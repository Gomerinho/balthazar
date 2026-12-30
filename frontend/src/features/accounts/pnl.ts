import type { AccountPoint } from '@/features/history/api'
import type { Account } from '@/types/api'

/**
 * Per-account cost basis and gain/loss at one point in history.
 *
 * <p>For everything the backend prices from holdings, the snapshot already carries both
 * figures and they agree by construction — an asset it could not price is dropped from the
 * value *and* from the basis (see {@code AccountService.valuation}). Those pass straight
 * through.
 *
 * <p>A property is the exception. It holds nothing, so `AccountService.valuation` falls back
 * to `invested = currentBalance` and its PnL is structurally 0 — yet its real basis (purchase
 * price plus every acquisition fee) is right there on the account as
 * `realEstate.costBasis`, and is what the property position under Real estate and the property
 * valuation chart already measure against. These helpers substitute it so the accounts page reports the same
 * gain those two do.
 */

/**
 * The property's basis as the viewer owns it, or null when it has none we can measure a gain
 * against. The snapshot total is already weighted by the viewer's share, so the basis is too.
 */
function propertyCostBasis(account: Account): number | null {
  if (account.type !== 'REAL_ESTATE') return null
  const basis = account.realEstate?.costBasis
  // `== null` on purpose: the backend omits a null field, so it arrives as undefined.
  if (basis == null || basis <= 0) return null
  return (basis * (account.sharePercent ?? 100)) / 100
}

/**
 * Cost basis to weigh {@code point} against — the denominator of a gain percentage.
 *
 * <p>A property described but never given a purchase price reports its own balance, which
 * makes its PnL 0 rather than its whole value. Leaving it out of the denominator while its
 * balance stayed in the numerator is exactly the partial-basis mismatch that once showed -85%
 * on an account that had not moved.
 */
export function accountInvestedAt(account: Account, point: AccountPoint): number | null {
  const basis = propertyCostBasis(account)
  if (account.type === 'REAL_ESTATE') return basis ?? point.total
  return point.invested ?? null
}

/** Gain/loss of {@code account} at {@code point}, measured against {@link accountInvestedAt}. */
export function accountPnlAt(account: Account, point: AccountPoint): number | null {
  if (account.type !== 'REAL_ESTATE') return point.pnl ?? null
  const basis = propertyCostBasis(account)
  return basis == null ? 0 : point.total - basis
}

/**
 * The first purchase behind a gain summed over {@code lines}, or null when one of the lines has no
 * known date: the others' would then pass for the start of the whole.
 */
export function firstPurchase(
  lines: readonly { pnlEur?: number | null; heldSince?: string | null }[],
): string | null {
  let first: string | null = null
  for (const { pnlEur, heldSince } of lines) {
    if (pnlEur == null) continue
    if (!heldSince) return null
    if (first == null || heldSince < first) first = heldSince
  }
  return first
}

/** Whether {@code account} has a gain/loss worth showing — i.e. a basis distinct from its value. */
export function hasMeasurableGain(account: Account): boolean {
  return propertyCostBasis(account) != null
}

/**
 * Whether what the account cost may be a stand-in: a synced wallet or exchange gives no purchase
 * price, and a coin whose receipts are not all known starts at its price on the day the account was
 * added. A gain since the purchases worked out from it would be made up.
 */
export function hasStandInCost(account: Pick<Account, 'type' | 'isManual'>): boolean {
  return account.type === 'CRYPTO' && !account.isManual
}
