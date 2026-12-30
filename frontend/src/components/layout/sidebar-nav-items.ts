import { Bank, ChartPieSlice, GearSix, House, Target, Wallet } from '@phosphor-icons/react'
import type { Icon } from '@phosphor-icons/react'

export interface NavEntry {
  path: string
  icon: Icon
  labelKey: string
  /** Pages outside `path` that belong to this destination, so it stays lit on them. */
  nested?: readonly string[]
}

/**
 * The app's destinations, in the order they are opened: the budget comes before goals and
 * analysis. The menu, the phone's tab bar and its drawer all read this list, so a route is never
 * reachable from one and missing from another.
 */
export const NAV_ITEMS = [
  { path: '/', icon: House, labelKey: 'nav.dashboard' },
  // The connections page keeps its /sync address: the providers' OAuth callbacks are registered there.
  { path: '/accounts', icon: Bank, labelKey: 'nav.accounts', nested: ['/sync'] },
  { path: '/budget', icon: Wallet, labelKey: 'nav.budget' },
  { path: '/goals', icon: Target, labelKey: 'nav.goals' },
  { path: '/analysis', icon: ChartPieSlice, labelKey: 'nav.analysis' },
] as const satisfies readonly NavEntry[]

/** Below the destinations. */
export const SECONDARY_NAV_ITEMS = [
  { path: '/settings', icon: GearSix, labelKey: 'nav.settings' },
] as const satisfies readonly NavEntry[]

/** The phone's tab bar: the four daily destinations. The rest is one tap away in its menu. */
export const TAB_BAR_ITEMS = NAV_ITEMS.slice(0, 4)

/**
 * The pages the phone's More menu leads to: the destinations past the tab bar, Settings,
 * and Administration from the account menu. An address none of them holds, such as an
 * error page, lights neither a tab nor More.
 */
export const MORE_MENU_ITEMS: readonly Pick<NavEntry, 'path'>[] = [
  ...NAV_ITEMS.slice(4),
  ...SECONDARY_NAV_ITEMS,
  { path: '/admin' },
]

/** Whether `pathname` is inside `entry`, nested pages included. The home page matches itself only. */
export function isNavActive(entry: Pick<NavEntry, 'path' | 'nested'>, pathname: string): boolean {
  if (entry.path === '/') return pathname === '/'
  return [entry.path, ...(entry.nested ?? [])].some(
    (path) => pathname === path || pathname.startsWith(`${path}/`),
  )
}
