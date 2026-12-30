import { type ComponentType, type SVGProps } from 'react'
import { Link, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Avatar } from '@astryxdesign/core/Avatar'
import {
  DropdownMenu,
  DropdownMenuDivider,
  DropdownMenuItem,
} from '@astryxdesign/core/DropdownMenu'
import { Icon } from '@astryxdesign/core/Icon'
import { SideNav, SideNavItem, SideNavSection } from '@astryxdesign/core/SideNav'
import { CaretUpDown, Shield, SignOut, UserCircle } from '@phosphor-icons/react'
import type { Icon as PhosphorIcon } from '@phosphor-icons/react'
import { useLogout } from '@/features/auth/hooks'
import { useAuthStore } from '@/stores/auth-store'
import { useAppStore } from '@/stores/app-store'
import { ChristmasTree } from '@/components/christmas/ChristmasTree'
import { BalthazarWordmark } from '@/components/shared/BalthazarWordmark'
import { settingsPath } from '@/pages/settings/settings-paths'
import { SECONDARY_NAV_ITEMS, NAV_ITEMS, isNavActive, type NavEntry } from './sidebar-nav-items'
import { PrivacyToggle } from './PrivacyToggle'

// Phosphor draws a filled variant of each glyph, which marks the current page. Astryx's Icon
// takes a component, so each filled glyph is wrapped once, here, rather than on every render.
const filledGlyphs = new Map<PhosphorIcon, ComponentType<SVGProps<SVGSVGElement>>>()
function filled(glyph: PhosphorIcon) {
  let wrapped = filledGlyphs.get(glyph)
  if (!wrapped) {
    const Glyph = glyph
    wrapped = (props) => <Glyph weight="fill" {...props} />
    filledGlyphs.set(glyph, wrapped)
  }
  return wrapped
}

function NavRows({ items }: { items: readonly NavEntry[] }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  return items.map((item) => (
    <SideNavItem
      key={item.path}
      label={t(item.labelKey)}
      href={item.path}
      icon={<Icon icon={item.icon} />}
      selectedIcon={<Icon icon={filled(item.icon)} />}
      isSelected={isNavActive(item, pathname)}
    />
  ))
}

/** The account row: who is signed in, and the actions that belong to the session. */
function AccountMenu() {
  const { t } = useTranslation()
  const user = useAuthStore((s) => s.user)
  const profilePhotos = useAppStore((s) => s.profilePhotos)
  const logoutMutation = useLogout()

  const showAdmin = user?.role === 'ADMIN'
  const name = user?.displayName ?? ''
  const photo = profilePhotos[user?.memberId != null ? String(user.memberId) : 'self']

  return (
    <DropdownMenu
      placement="above"
      menuWidth={240}
      renderTrigger={(props) => (
        <button
          type="button"
          {...props}
          aria-label={t('nav.account')}
          className="flex min-h-11 min-w-0 flex-1 items-center gap-2.5 rounded-lg px-2 py-1.5 text-left transition-colors hover:bg-muted"
        >
          <Avatar name={name} src={photo} size={32} shape="rounded" tooltip={false} />
          <span className="flex min-w-0 flex-1 flex-col">
            <span className="truncate text-sm font-semibold">{name}</span>
            <span className="truncate text-xs text-muted-foreground">{t('nav.account')}</span>
          </span>
          <CaretUpDown className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        </button>
      )}
    >
      <DropdownMenuItem
        label={t('settings.tabs.profile')}
        icon={<Icon icon={UserCircle} />}
        href="/settings?tab=profile"
      />
      {showAdmin && (
        <DropdownMenuItem
          label={t('nav.admin')}
          icon={<Icon icon={Shield} />}
          href={settingsPath('access')}
        />
      )}
      <DropdownMenuDivider />
      <DropdownMenuItem
        label={t('settings.logout')}
        icon={<Icon icon={SignOut} />}
        isDisabled={logoutMutation.isPending}
        onClick={() => logoutMutation.mutate()}
      />
    </DropdownMenu>
  )
}

/**
 * The menu: the app's destinations, then Settings. On a phone,
 * AppShell moves this same component into the drawer that the tab bar's More button opens.
 * The sync state is not repeated here: the sync button carries it, and a failure is reported
 * where it can be fixed.
 */
export function AppSidebar() {
  const { t } = useTranslation()
  const christmas = useAppStore((s) => s.christmasMode) !== 'off'
  return (
    <SideNav
      header={
        // From 1024 px the menu stands beside the page: 16 px more above the wordmark sets it on
        // the page title's line (the page starts 24 px down, the menu 8), and 2 px less under
        // it brings the first item level with the top of the first card. The drawer of smaller
        // screens has no page beside it and keeps its own spacing.
        <Link to="/" className="block w-fit rounded-md px-2 pt-1 pb-3 lg:pt-5 lg:pb-2.5">
          <BalthazarWordmark className="h-7" />
        </Link>
      }
      footer={
        <div className="flex flex-col gap-2">
          {/* One block, whose last margin is the card's own: as the card collapses, the tree
              comes down onto the account row in one move, without a gap left to jump at the end. */}
          <div className="-mb-2 flex flex-col">{christmas && <ChristmasTree />}</div>
          <div className="flex items-center gap-1">
            <AccountMenu />
            {/* Below 1024 px the top bar carries the eye, and this footer sits in the drawer. */}
            <span className="max-lg:hidden">
              <PrivacyToggle />
            </span>
          </div>
        </div>
      }
    >
      <SideNavSection title={t('nav.main')} isHeaderHidden>
        <NavRows items={NAV_ITEMS} />
      </SideNavSection>
      <SideNavSection title={t('nav.settings')} isHeaderHidden>
        <NavRows items={SECONDARY_NAV_ITEMS} />
      </SideNavSection>
    </SideNav>
  )
}
