import { ASSET_GROUP_OF } from './asset-groups'
import type { PortfolioLine } from './hooks'

const isCrypto = (line: PortfolioLine) => ASSET_GROUP_OF[line.accountType] === 'CRYPTO'

/** Largest first; a line without a value goes last, as in the tables. */
export function byValue(a: PortfolioLine, b: PortfolioLine): number {
  if (a.valueEur == null || b.valueEur == null) {
    return Number(a.valueEur == null) - Number(b.valueEur == null)
  }
  return b.valueEur - a.valueEur
}

/** How many accounts the lines are in: one account can list a security under two tickers. */
export function accountCount(parts: readonly PortfolioLine[]): number {
  return new Set(parts.map((part) => part.accountId)).size
}

/** The sum, or null as soon as one part is unknown: a partial total would read as the whole. */
function sumKnown(values: readonly (number | null | undefined)[]): number | null {
  let sum = 0
  for (const value of values) {
    if (value == null) return null
    sum += value
  }
  return sum
}

/** The oldest date, or null as soon as one is unknown: the missing one could be older. */
function oldest(dates: readonly (string | null | undefined)[]): string | null {
  let first: string | null = null
  for (const date of dates) {
    if (date == null) return null
    if (first == null || date < first) first = date
  }
  return first
}

/** `parts` comes largest first: the first names the position and lends its price history. */
function merge(key: string, main: PortfolioLine, parts: readonly PortfolioLine[]): PortfolioLine {
  const logo = main.logoUrl ? main : (parts.find((part) => part.logoUrl) ?? main)
  const quantity = parts.reduce((sum, part) => sum + part.quantity, 0)
  const costBasisEur = sumKnown(parts.map((part) => part.costBasisEur))
  const pnlEur = costBasisEur == null ? null : sumKnown(parts.map((part) => part.pnlEur))
  const invested = parts.reduce((sum, part) => sum + Math.abs(part.costBasisEur ?? NaN), 0)
  // A long and a short of one asset have no common price per share.
  const sameWay = parts.every((part) => part.quantity > 0)
  const staleSince = parts.flatMap((part) =>
    part.priceStale && part.priceAsOf ? [part.priceAsOf] : [],
  )
  return {
    ...main,
    id: `merged-${key}`,
    isin: main.isin ?? parts.find((part) => part.isin)?.isin ?? null,
    logoUrl: logo.logoUrl,
    logoUrlDark: logo.logoUrlDark,
    quantity,
    valueEur: sumKnown(parts.map((part) => part.valueEur)),
    costBasisEur,
    averageBuyIn: costBasisEur != null && sameWay ? costBasisEur / quantity : null,
    pnlEur,
    // On all the money put in, never the mean of the parts' percentages. A short's cost is negative.
    pnlPercent: pnlEur != null && invested > 0 ? (pnlEur / invested) * 100 : null,
    heldSince: oldest(parts.map((part) => part.heldSince)),
    priceUpdatedAt: oldest(parts.map((part) => part.priceUpdatedAt)),
    priceStale: parts.some((part) => part.priceStale),
    // The oldest date known: one undated old price must not hide the warning of the others.
    priceAsOf: oldest(staleSince) ?? main.priceAsOf,
    parts,
  }
}

/**
 * One line per asset: what several accounts hold of the same one becomes a single line, its
 * accounts in `parts`. An asset is its ISIN, or its ticker where no account gives the ISIN. A coin
 * never joins a share trading under the same symbol, and a euro fund belongs to its contract.
 */
export function mergePositions(lines: readonly PortfolioLine[]): PortfolioLine[] {
  // An account that gives only the ticker joins one that gives the ISIN beside the same ticker,
  // unless that ticker stands for two securities (null).
  const isinOf = new Map<string, string | null>()
  for (const line of lines) {
    if (isCrypto(line) || !line.ticker || !line.isin) continue
    const known = isinOf.get(line.ticker)
    isinOf.set(line.ticker, known === undefined || known === line.isin ? line.isin : null)
  }
  const groups = new Map<string, PortfolioLine[]>()
  for (const line of lines) {
    let key = line.id
    if (!line.isCash && line.ticker) {
      key = isCrypto(line)
        ? `coin-${line.ticker}`
        : `security-${line.isin ?? isinOf.get(line.ticker) ?? line.ticker}`
    }
    const group = groups.get(key)
    if (group) group.push(line)
    else groups.set(key, [line])
  }
  return [...groups].flatMap(([key, group]) => {
    const parts = group.toSorted(byValue)
    const [main] = parts
    if (!main) return []
    return parts.length === 1 ? main : merge(key, main, parts)
  })
}
