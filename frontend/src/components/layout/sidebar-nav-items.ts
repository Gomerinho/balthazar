import {
  BankIcon,
  ChartPieSliceIcon,
  GearSixIcon,
  HouseIcon,
  TargetIcon,
  WalletIcon,
} from '@phosphor-icons/react'
import type { Icon } from '@phosphor-icons/react'

export interface NavEntry {
  path: string
  icon: Icon
  labelKey: string
  testId: string
  /** Pages outside `path` that belong to this destination, so it stays lit on them. */
  nested?: readonly string[]
}

/**
 * The app's destinations, in the order they are opened: the budget comes before goals and
 * analysis. The menu, the phone's tab bar and its drawer all read this list, so a route is never
 * reachable from one and missing from another.
 */
export const NAV_ITEMS = [
  { path: '/', icon: HouseIcon, labelKey: 'nav.dashboard', testId: 'nav-dashboard' },
  // The connections page keeps its /sync address: the providers' OAuth callbacks are registered there.
  {
    path: '/accounts',
    icon: BankIcon,
    labelKey: 'nav.accounts',
    testId: 'nav-accounts',
    nested: ['/sync'],
  },
  { path: '/budget', icon: WalletIcon, labelKey: 'nav.budget', testId: 'nav-budget' },
  { path: '/goals', icon: TargetIcon, labelKey: 'nav.goals', testId: 'nav-goals' },
  { path: '/analysis', icon: ChartPieSliceIcon, labelKey: 'nav.analysis', testId: 'nav-analysis' },
] as const satisfies readonly NavEntry[]

/** Below the destinations. */
export const SECONDARY_NAV_ITEMS = [
  { path: '/settings', icon: GearSixIcon, labelKey: 'nav.settings', testId: 'nav-settings' },
] as const satisfies readonly NavEntry[]

/** The phone's tab bar: the four daily destinations. The rest is one tap away in its menu. */
export const TAB_BAR_ITEMS = NAV_ITEMS.slice(0, 4)

/** The rows of the phone's More drawer: what the tab bar does not already hold. */
export const DRAWER_NAV_ITEMS: readonly NavEntry[] = [
  ...NAV_ITEMS.slice(TAB_BAR_ITEMS.length),
  ...SECONDARY_NAV_ITEMS,
]

/**
 * The pages the phone's More menu leads to: its rows, and Administration from the account
 * menu. An address none of them holds, such as an error page, lights neither a tab nor More.
 */
export const MORE_MENU_ITEMS: readonly Pick<NavEntry, 'path'>[] = [
  ...DRAWER_NAV_ITEMS,
  { path: '/admin' },
]

/** Whether `pathname` is inside `entry`, nested pages included. The home page matches itself only. */
export function isNavActive(entry: Pick<NavEntry, 'path' | 'nested'>, pathname: string): boolean {
  if (entry.path === '/') return pathname === '/'
  return [entry.path, ...(entry.nested ?? [])].some(
    (path) => pathname === path || pathname.startsWith(`${path}/`),
  )
}
