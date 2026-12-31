import { useLayoutEffect, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useSearchParams } from 'react-router'
import { Card } from '@astryxdesign/core/Card'
import { useMediaQuery } from '@astryxdesign/core/hooks'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { CardHeader } from '@/components/shared/CardHeader'
import { PageHeader } from '@/components/shared/PageHeader'
import { resolveBackTarget } from '@/lib/back-navigation'
import { lazy, LazyBoundary } from '@/lib/lazy'
import { useAuthStore } from '@/stores/auth-store'
import { useWebInstallStore } from '@/stores/web-install-store'
import { InstallPicsouButton } from './InstallPicsouButton'
import { SettingsNav } from './SettingsNav'
import type { SettingsSectionId } from './settings-paths'
import { requestedSection, visibleSections } from './settings-sections'

// Each section loads apart: a visit reads one or two of them, and Budget, Security or
// Administration bring screens of their own with them.
const AccessKeysSection = lazy(() =>
  import('./sections/AccessKeysSection').then((m) => ({ default: m.AccessKeysSection })),
)
const AccountCard = lazy(() =>
  import('./sections/AccountCard').then((m) => ({ default: m.AccountCard })),
)
const AppearanceSection = lazy(() =>
  import('./sections/AppearanceSection').then((m) => ({ default: m.AppearanceSection })),
)
const ConnectedAppsSection = lazy(() =>
  import('./sections/ConnectedAppsSection').then((m) => ({ default: m.ConnectedAppsSection })),
)
const ProfileSection = lazy(() =>
  import('./sections/ProfileSection').then((m) => ({ default: m.ProfileSection })),
)
const SyncSettingsSection = lazy(() =>
  import('./sections/SyncSettingsSection').then((m) => ({ default: m.SyncSettingsSection })),
)
const SystemSection = lazy(() =>
  import('./sections/SystemSection').then((m) => ({ default: m.SystemSection })),
)
const SecuritySection = lazy(() =>
  import('./security/SecuritySection').then((m) => ({ default: m.SecuritySection })),
)
const ManageTab = lazy(() =>
  import('@/pages/budget/ManageTab').then((m) => ({ default: m.ManageTab })),
)
const AdminSettingsSection = lazy(() =>
  import('@/pages/admin/AdminSettingsSection').then((m) => ({ default: m.AdminSettingsSection })),
)

/** A titled card around a section's block that brings no card of its own yet. */
function SettingsCard({
  title,
  hint,
  children,
}: {
  title: string
  hint?: string
  children: ReactNode
}) {
  return (
    <Card padding={5}>
      {/* What the section is for, behind the title's info icon rather than a line under it. */}
      <CardHeader title={title} help={hint} />
      {children}
    </Card>
  )
}

/**
 * Settings: from 1024 px, the list of sections stands beside the open one, one click from any
 * other; below, the list is the page and each section opens on a page of its own with the way
 * back to it. A section is `?tab=<id>`, the addresses the former tabs had.
 */
export function SettingsPage() {
  const { t } = useTranslation()
  const [searchParams] = useSearchParams()
  const location = useLocation()
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const installed = useWebInstallStore((s) => s.offer === 'installed')
  // AppShell's own switch point, as in AppLayout.
  const compact = useMediaQuery('(width < 1024px)')

  const access = { isAdmin }
  const sections = visibleSections(access)
  const requested = requestedSection(searchParams, access)
  // Beside the list, a section is always open: the first one when the address names none.
  const shownSection =
    sections.find((section) => section.id === requested) ?? (compact ? undefined : sections[0])
  const shownId = shownSection?.id

  // The layout resets the scroll on a change of page only, and a section is the same page.
  useLayoutEffect(() => {
    if (!location.hash) document.getElementById('astryx-app-shell-main')?.scrollTo(0, 0)
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- the change of section is the trigger
  }, [shownId, location.hash])

  const install = !installed ? <InstallPicsouButton /> : undefined
  // A section returns where the member came from: the Budget for the AI it linked to, the list of
  // sections otherwise.
  const backTo = resolveBackTarget(
    '/settings',
    location.state,
    `${location.pathname}${location.search}`,
  )
  // Below 1024 px an open section is the page, under its own name; otherwise the page is Settings.
  const sectionPage = compact ? shownSection : undefined
  // Beside the list, a way back only for a section another page linked to: not to the row left, nor
  // on arriving from the app's menu.
  const back = sectionPage
    ? { to: backTo, label: backTo === '/settings' ? t('settings.title') : undefined }
    : !compact && requested && !backTo.startsWith('/settings')
      ? { to: backTo }
      : undefined

  return (
    <div data-testid="page-settings">
      <PageHeader
        title={t(sectionPage?.labelKey ?? 'settings.title')}
        actions={sectionPage ? undefined : install}
        back={back && { ...back, ignoreState: true }}
      />
      {/* One tree at every width: turning a tablet must not remount the section and lose a draft. */}
      <div className={compact ? undefined : 'flex items-start gap-6'}>
        {!sectionPage && (
          <div
            className={
              compact
                ? undefined
                : 'sticky top-6 max-h-[calc(100dvh-3rem)] w-52 shrink-0 overflow-y-auto'
            }
          >
            <SettingsNav sections={sections} current={compact ? undefined : shownId} />
          </div>
        )}
        {shownSection && (
          <div className="min-w-0 flex-1">
            <SectionContent section={shownSection.id} label={t(shownSection.labelKey)} />
          </div>
        )}
      </div>
    </div>
  )
}

function SectionContent({ section, label }: { section: SettingsSectionId; label: string }) {
  const { t } = useTranslation()
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')

  return (
    // Named by its section, which the title or the list beside it shows.
    <section
      data-testid={`settings-section-content-${section}`}
      aria-label={label}
      className="flex min-w-0 flex-col gap-6"
    >
      {/* Keyed: another section shows its own placeholder, not the last one while it loads. */}
      <LazyBoundary key={section} fallback={<Skeleton height={240} />}>
        {section === 'appearance' && <AppearanceSection />}

        {section === 'profile' && (
          <>
            <AccountCard />
            <SettingsCard
              title={t('settings.profile.title')}
              hint={t('settings.profile.description')}
            >
              <ProfileSection />
            </SettingsCard>
          </>
        )}

        {section === 'security' && <SecuritySection />}

        {section === 'sync' && <SyncSettingsSection isAdmin={isAdmin} />}

        {/* The budget's categories, rules, pay cycle, logos and automatic classification: they
            were a seventh tab of the Budget, apart from every other setting. */}
        {section === 'budget' && <ManageTab />}

        {section === 'api' && (
          <>
            <AccessKeysSection />
            <ConnectedAppsSection />
          </>
        )}

        {section === 'system' && <SystemSection />}

        {(section === 'access' ||
          section === 'integrations' ||
          section === 'ai' ||
          section === 'diagnostics') && <AdminSettingsSection section={section} />}
      </LazyBoundary>
    </section>
  )
}
