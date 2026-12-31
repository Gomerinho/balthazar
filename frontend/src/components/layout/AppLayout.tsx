import { useLayoutEffect, useState } from 'react'
import { Link, Outlet, useLocation } from 'react-router'
import { AppShell } from '@astryxdesign/core/AppShell'
import { useMediaQuery } from '@astryxdesign/core/hooks'
import { LinkProvider } from '@astryxdesign/core/Link'
import { TopNav } from '@astryxdesign/core/TopNav'
import { useTranslation } from 'react-i18next'
import { BalthazarWordmark } from '@/components/shared/BalthazarWordmark'
import { AppSidebar, MobileMenu } from './AppSidebar'
import { MobileBottomNav } from './MobileBottomNav'
import { useHideAmountsShortcut } from '@/hooks/use-hide-amounts-shortcut'
import { PrivacyToggle } from './PrivacyToggle'
import { RouterLink } from './RouterLink'
import { SyncIconButton } from '@/components/sync/SyncButton'
import { SyncDialogHost } from '@/components/sync/SyncDialogHost'
import { DegradedModeBanner } from '@/components/shared/DegradedModeBanner'
import { InstanceStatusDialog } from '@/components/shared/InstanceStatusDialog'

/**
 * The app frame: Astryx's AppShell with the menu at the side from 1024 px. Below that, a top bar
 * keeps the logo, the sync button and the privacy eye in reach, and the tab bar's More button opens a drawer with
 * the rest of the menu. A tablet gets the phone's frame: a 260 px menu would leave its pages too
 * little room.
 *
 * AppShell owns the skip link and the main landmark, and its main region is the only element
 * that scrolls: the document never does, so the frame cannot slide.
 */
export function AppLayout() {
  const { t } = useTranslation()
  const { pathname, hash, key } = useLocation()
  const [menuOpen, setMenuOpen] = useState(false)
  // A page change closes the drawer, whichever of its rows or account actions led there.
  const [menuPageKey, setMenuPageKey] = useState(key)
  if (menuPageKey !== key) {
    setMenuPageKey(key)
    setMenuOpen(false)
  }
  // AppShell's own switch point (`breakpoint: 'lg'`): the top bar exists only without the menu.
  const compact = useMediaQuery('(width < 1024px)')
  useHideAmountsShortcut()

  // The router resets the window's scroll only, and the page scrolls in AppShell's main region.
  // An `#anchor` address is left to the page that owns the anchor.
  useLayoutEffect(() => {
    if (!hash) document.getElementById('astryx-app-shell-main')?.scrollTo(0, 0)
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- the change of page is the trigger
  }, [pathname, hash])

  return (
    <LinkProvider component={RouterLink}>
      <AppShell
        variant="surface"
        sideNav={<AppSidebar />}
        topNav={
          compact ? (
            <TopNav
              label={t('nav.topBar')}
              className="px-4 md:px-6"
              heading={
                <Link to="/" aria-label={t('nav.homeLink')} className="block rounded-md">
                  <BalthazarWordmark className="h-6" />
                </Link>
              }
              endContent={
                <>
                  <SyncIconButton />
                  <PrivacyToggle />
                </>
              }
            />
          ) : undefined
        }
        banner={<DegradedModeBanner />}
        mobileNav={{
          breakpoint: 'lg',
          hasToggle: false,
          isOpen: menuOpen,
          onOpenChange: setMenuOpen,
          content: <MobileMenu />,
        }}
      >
        {/* `relative`: the containing block of absolutely positioned content (sr-only labels and
            tables). Without it they are placed against the window and, below the fold, stretch
            the document, which then scrolls too. Below 1024 px the 5rem bottom padding holds the
            fixed tab bar (57 px) and leaves the last card at least 16 px above it, plus the
            safe area. The sides add the safe area to their gutter as
            AppShell does around the top bar: a phone held sideways keeps the page clear of its
            camera cutout and in line with the logo. */}
        <div
          data-testid="app-main"
          className="relative mx-auto flex min-h-full w-full max-w-7xl flex-col pt-4 pr-[calc(1rem+env(safe-area-inset-right))] pb-[calc(5rem+env(safe-area-inset-bottom))] pl-[calc(1rem+env(safe-area-inset-left))] md:pr-[calc(1.5rem+env(safe-area-inset-right))] md:pl-[calc(1.5rem+env(safe-area-inset-left))] lg:px-8 lg:pt-6 lg:pb-8"
        >
          <Outlet />
        </div>
      </AppShell>
      <MobileBottomNav menuOpen={menuOpen} onOpenMenu={() => setMenuOpen(true)} />
      <SyncDialogHost />
      <InstanceStatusDialog />
    </LinkProvider>
  )
}
