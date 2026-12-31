import { type ComponentType, type ReactNode, type SVGProps } from 'react'
import { Link, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Avatar } from '@astryxdesign/core/Avatar'
import {
  DropdownMenu,
  DropdownMenuDivider,
  DropdownMenuItem,
} from '@astryxdesign/core/DropdownMenu'
import { Icon } from '@astryxdesign/core/Icon'
import { MobileNav } from '@astryxdesign/core/MobileNav'
import { SideNav, SideNavItem, SideNavSection } from '@astryxdesign/core/SideNav'
import { CaretUpDownIcon, ShieldIcon, SignOutIcon, UserCircleIcon } from '@phosphor-icons/react'
import type { Icon as PhosphorIcon } from '@phosphor-icons/react'
import { useLogout } from '@/features/auth/hooks'
import { useAuthStore } from '@/stores/auth-store'
import { useAppStore } from '@/stores/app-store'
import { ChristmasTree } from '@/components/christmas/ChristmasTree'
import { SyncIconButton } from '@/components/sync/SyncButton'
import { BalthazarWordmark } from '@/components/shared/BalthazarWordmark'
import { settingsPath } from '@/pages/settings/settings-paths'
import {
  DRAWER_NAV_ITEMS,
  SECONDARY_NAV_ITEMS,
  NAV_ITEMS,
  isNavActive,
  type NavEntry,
} from './sidebar-nav-items'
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

function NavRows({ items, className }: { items: readonly NavEntry[]; className?: string }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  return items.map((item) => (
    <SideNavItem
      key={item.path}
      data-testid={item.testId}
      label={t(item.labelKey)}
      href={item.path}
      icon={<Icon icon={item.icon} />}
      selectedIcon={<Icon icon={filled(item.icon)} />}
      isSelected={isNavActive(item, pathname)}
      className={className}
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
          <CaretUpDownIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        </button>
      )}
    >
      <DropdownMenuItem
        label={t('settings.tabs.profile')}
        className="max-lg:min-h-11"
        icon={<Icon icon={UserCircleIcon} />}
        href="/settings?tab=profile"
      />
      {showAdmin && (
        <DropdownMenuItem
          data-testid="nav-admin"
          label={t('nav.admin')}
          className="max-lg:min-h-11"
          icon={<Icon icon={ShieldIcon} />}
          href={settingsPath('access')}
        />
      )}
      <DropdownMenuDivider />
      <DropdownMenuItem
        label={t('settings.logout')}
        className="max-lg:min-h-11"
        icon={<Icon icon={SignOutIcon} />}
        isDisabled={logoutMutation.isPending}
        onClick={() => logoutMutation.mutate()}
      />
    </DropdownMenu>
  )
}

/** The bottom of the menu: the account row, under the tree at Christmas. */
function MenuFooter({ children }: { children?: ReactNode }) {
  const christmas = useAppStore((s) => s.christmasMode) !== 'off'
  return (
    <div className="flex flex-col gap-2">
      {/* One block, whose last margin is the card's own: as the card collapses, the tree
          comes down onto the account row in one move, without a gap left to jump at the end. */}
      <div className="-mb-2 flex flex-col">{christmas && <ChristmasTree />}</div>
      <div className="flex items-center gap-1">
        <AccountMenu />
        {children}
      </div>
    </div>
  )
}

/**
 * The menu from 1024 px: the app's destinations, then Settings. Smaller screens have
 * `MobileMenu` instead. The sync state is not repeated here: the sync button carries it, and a
 * failure is reported where it can be fixed.
 */
export function AppSidebar() {
  const { t } = useTranslation()
  return (
    <SideNav
      data-testid="app-sidebar"
      header={
        // The menu stands beside the page: 16 px more above the wordmark sets it on the page
        // title's line (the page starts 24 px down, the menu 8), and 2 px less under it brings
        // the first item level with the top of the first card.
        <Link
          to="/"
          aria-label={t('nav.homeLink')}
          className="block w-fit rounded-md px-2 pt-5 pb-2.5"
        >
          <BalthazarWordmark className="h-7" />
        </Link>
      }
      footer={
        <MenuFooter>
          <SyncIconButton />
          <PrivacyToggle />
        </MenuFooter>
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

/**
 * The drawer the tab bar's More button opens, below 1024 px. Its title is text: the top bar's
 * logo stays visible beside the drawer. The eye is in that bar too.
 */
export function MobileMenu() {
  const { t } = useTranslation()
  return (
    <MobileNav data-testid="mobile-nav-drawer" header={t('nav.more')}>
      <div className="flex min-h-full flex-col justify-between gap-4 pb-[env(safe-area-inset-bottom)]">
        <SideNavSection title={t('nav.main')} isHeaderHidden>
          <NavRows items={DRAWER_NAV_ITEMS} className="min-h-11" />
        </SideNavSection>
        <MenuFooter />
      </div>
    </MobileNav>
  )
}
