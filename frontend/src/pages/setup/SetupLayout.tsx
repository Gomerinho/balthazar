import { Outlet, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Step, Stepper } from '@astryxdesign/core/Stepper'
import { BalthazarWordmark } from '@/components/shared/BalthazarWordmark'
import { SUPPORTED_LOCALES, resolveLocale } from '@/i18n/locales'

const MAIN_STEPS: { path: string; i18nKey: string }[] = [
  { path: '/setup', i18nKey: 'setup.steps.hello' },
  { path: '/setup/admin', i18nKey: 'setup.steps.admin' },
  { path: '/setup/security', i18nKey: 'setup.steps.security' },
  { path: '/setup/integrations', i18nKey: 'setup.steps.integrations' },
  { path: '/setup/done', i18nKey: 'setup.steps.done' },
]

/** The step a path belongs to: the longest prefix, so /setup/integrations/enablebanking is Integrations. */
function setupStepIndex(pathname: string): number {
  const match = [...MAIN_STEPS]
    .toSorted((a, b) => b.path.length - a.path.length)
    .find((s) => pathname === s.path || pathname.startsWith(`${s.path}/`))
  return match ? MAIN_STEPS.indexOf(match) : 0
}

/**
 * Shell for every setup route: the wordmark and the language on one row, then the five steps by
 * name, so the person installing Picsou sees what comes next rather than a count. The step comes
 * from the address, so a refresh keeps it.
 */
export function SetupLayout() {
  const { t, i18n } = useTranslation()
  const location = useLocation()
  const activeStep = setupStepIndex(location.pathname)

  const activeLanguage = resolveLocale(i18n.language).code
  const isTopAlignedStep = location.pathname.startsWith('/setup/integrations')

  return (
    <div className="flex min-h-dvh flex-col bg-background">
      <a
        href="#setup-main"
        className="sr-only focus:not-sr-only focus:fixed focus:top-4 focus:left-4 focus:z-[60] focus:inline-flex focus:h-10 focus:items-center focus:rounded-lg focus:bg-primary focus:px-6 focus:text-sm focus:font-medium focus:text-primary-foreground"
      >
        {t('setup.a11y.skipToContent')}
      </a>

      <header className="mx-auto flex w-full max-w-3xl flex-col gap-5 px-5 pt-5 sm:px-8 sm:pt-8">
        <div className="flex items-center justify-between gap-4">
          <BalthazarWordmark className="h-7" />
          <SegmentedControl
            label={t('setup.intro.language')}
            value={activeLanguage}
            onChange={(code) => void i18n.changeLanguage(code)}
            size="sm"
          >
            {SUPPORTED_LOCALES.map((locale) => (
              <SegmentedControlItem key={locale.code} value={locale.code} label={locale.label} />
            ))}
          </SegmentedControl>
        </div>
        {/* Below 5 × 112 px the steps fold into the current one's name over the track. */}
        <Stepper
          activeStep={activeStep}
          label={t('setup.progress.bar', { current: activeStep + 1, total: MAIN_STEPS.length })}
          density="compact"
          horizontalOptions={{ minimumStepWidth: 112, collapsedVariant: 'withLabel' }}
        >
          {MAIN_STEPS.map((s, i) => (
            <Step key={s.path} step={i} label={t(s.i18nKey)} />
          ))}
        </Stepper>
      </header>

      <main
        id="setup-main"
        className={
          'mx-auto flex w-full max-w-xl flex-1 flex-col px-5 pt-10 pb-16 sm:max-w-2xl sm:px-8 ' +
          (isTopAlignedStep ? 'justify-start' : 'justify-center sm:pb-24')
        }
      >
        <div key={location.pathname} className="animate-setup-slide-in w-full">
          <Outlet />
        </div>
      </main>
    </div>
  )
}
