import type { CategoryKind, RecurringCadence } from '@/types/api'

/**
 * Static lookup tables for the Budget module — kept in a component-free file so
 * Vite Fast Refresh (react-refresh/only-export-components) stays happy. The
 * components that consume them live in `budget-utils.tsx`.
 */

/** Fallback swatch colour when a category has no colour set. */
export const FALLBACK_COLOR = '#6366f1'

/** i18n key for each category kind. */
export const KIND_META: Record<CategoryKind, { labelKey: string }> = {
  INCOME: { labelKey: 'budget.kind.income' },
  EXPENSE: { labelKey: 'budget.kind.expense' },
  TRANSFER: { labelKey: 'budget.kind.transfer' },
}

export const CADENCE_LABEL_KEY: Record<RecurringCadence, string> = {
  WEEKLY: 'budget.cadence.weekly',
  BIWEEKLY: 'budget.cadence.biweekly',
  MONTHLY: 'budget.cadence.monthly',
  QUARTERLY: 'budget.cadence.quarterly',
  YEARLY: 'budget.cadence.yearly',
}
