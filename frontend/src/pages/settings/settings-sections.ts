import {
  ArrowsClockwiseIcon,
  BankIcon,
  GlobeIcon,
  HardDrivesIcon,
  type Icon as PhosphorIcon,
  PaintBrushIcon,
  PlugsConnectedIcon,
  PulseIcon,
  ShieldCheckIcon,
  SparkleIcon,
  UserCircleIcon,
  WalletIcon,
} from '@phosphor-icons/react'
import { settingsPath, type SettingsSectionId } from './settings-paths'

export interface SettingsSection {
  id: SettingsSectionId
  labelKey: string
  icon: PhosphorIcon
  /** Administration's sections come under their own heading, for administrators only. */
  admin: boolean
}

// The order a member reads them in: how Picsou looks, who they are, how their account is kept
// safe, then their data, and last the instance's own settings.
const SETTINGS_SECTIONS: readonly SettingsSection[] = [
  { id: 'appearance', labelKey: 'settings.tabs.appearance', icon: PaintBrushIcon, admin: false },
  { id: 'profile', labelKey: 'settings.tabs.profile', icon: UserCircleIcon, admin: false },
  { id: 'security', labelKey: 'settings.tabs.security', icon: ShieldCheckIcon, admin: false },
  { id: 'sync', labelKey: 'settings.tabs.sync', icon: ArrowsClockwiseIcon, admin: false },
  { id: 'budget', labelKey: 'settings.tabs.budget', icon: WalletIcon, admin: false },
  { id: 'api', labelKey: 'settings.tabs.api', icon: PlugsConnectedIcon, admin: false },
  { id: 'system', labelKey: 'settings.tabs.system', icon: HardDrivesIcon, admin: false },
  { id: 'access', labelKey: 'admin.tabs.access', icon: GlobeIcon, admin: true },
  { id: 'integrations', labelKey: 'admin.tabs.integrations', icon: BankIcon, admin: true },
  { id: 'ai', labelKey: 'admin.tabs.ai', icon: SparkleIcon, admin: true },
  { id: 'diagnostics', labelKey: 'admin.tabs.system', icon: PulseIcon, admin: true },
]

export interface SectionAccess {
  isAdmin: boolean
}

/** The sections this member may open: Administration is for administrators. */
export function visibleSections(access: SectionAccess): SettingsSection[] {
  return SETTINGS_SECTIONS.filter((section) => !section.admin || access.isAdmin)
}

/**
 * The section an address asks for, if this member may open it; null when it names none, or one this
 * member may not open, which shows the list of sections.
 */
export function requestedSection(
  params: URLSearchParams,
  access: SectionAccess,
): SettingsSectionId | null {
  const raw = params.get('tab')
  return visibleSections(access).find((section) => section.id === raw)?.id ?? null
}

/** Administration's former tabs, by their `?tab=` value, and the section each became. */
const ADMIN_TAB_SECTIONS: Record<string, SettingsSectionId> = {
  members: 'access',
  integrations: 'integrations',
  ai: 'ai',
  system: 'diagnostics',
}

/** Where a link to the former Administration page lands now: `/admin?tab=ai` opens the AI section. */
export function adminRedirectTarget(params: URLSearchParams): string {
  const section = ADMIN_TAB_SECTIONS[params.get('tab') ?? ''] ?? 'access'
  return settingsPath(section)
}
