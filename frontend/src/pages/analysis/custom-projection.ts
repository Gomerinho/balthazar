import type { ProjectionPoint } from '@/types/api'

const MAX_CUSTOM_RATE_PERCENT = 100

/**
 * Parses a user-entered annual return percentage (accepting both "," and "." decimals).
 * Returns null for empty, non-numeric, negative, or out-of-range inputs (> 100 %).
 */
export function parseCustomRate(raw: string): number | null {
  const trimmed = raw.trim().replace(',', '.')
  if (trimmed === '') return null
  if (!/^\d+(?:\.\d*)?$/.test(trimmed)) return null
  const value = Number(trimmed)
  if (!Number.isFinite(value) || value < 0 || value > MAX_CUSTOM_RATE_PERCENT) return null
  return value
}

/**
 * Projects the investable portfolio at a single user-chosen annual return rate,
 * using the same geometric monthly compounding as backend `ProjectionService`:
 * `monthlyRate = (1 + r)^(1/12) - 1`, applied before each month's contribution.
 *
 * Uses the yearly `contributedEur` schedule returned by the backend so recurring
 * plan start/end dates and joint-account share weights are preserved accurately.
 */
export function projectCustomRate(
  referencePoints: readonly ProjectionPoint[],
  annualPercent: number,
): ProjectionPoint[] {
  const [start, ...years] = referencePoints
  if (!start) return []

  const monthlyRate = annualPercent === 0 ? 0 : Math.pow(1 + annualPercent / 100, 1 / 12) - 1
  const out: ProjectionPoint[] = [
    {
      date: start.date,
      valueEur: start.contributedEur,
      contributedEur: start.contributedEur,
    },
  ]

  let balance = start.contributedEur
  let contributed = start.contributedEur
  for (const { date, contributedEur } of years) {
    const monthlyContribution = Math.max(0, contributedEur - contributed) / 12
    contributed = contributedEur

    for (let m = 0; m < 12; m++) {
      balance = balance * (1 + monthlyRate) + monthlyContribution
    }

    out.push({
      date,
      valueEur: Math.round(balance * 100) / 100,
      contributedEur,
    })
  }

  return out
}
