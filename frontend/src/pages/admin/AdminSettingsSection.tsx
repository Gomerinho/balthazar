import { Suspense } from 'react'
import { useTranslation } from 'react-i18next'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { ErrorState } from '@/components/shared/ErrorState'
import { useAdminSettings } from '@/features/admin/hooks'
import { lazyWithRetry } from '@/lib/chunk-reload'

const AiActivitySection = lazyWithRetry(() =>
  import('./sections/AiActivitySection').then((m) => ({ default: m.AiActivitySection })),
)
const AiCategorizationSection = lazyWithRetry(() =>
  import('./sections/AiCategorizationSection').then((m) => ({
    default: m.AiCategorizationSection,
  })),
)
const EnableBankingDebugSection = lazyWithRetry(() =>
  import('./sections/EnableBankingDebugSection').then((m) => ({
    default: m.EnableBankingDebugSection,
  })),
)
const EnableBankingSection = lazyWithRetry(() =>
  import('./sections/EnableBankingSection').then((m) => ({ default: m.EnableBankingSection })),
)
const SecuritySection = lazyWithRetry(() =>
  import('./sections/SecuritySection').then((m) => ({ default: m.SecuritySection })),
)

export type AdminSettingsSectionId = 'access' | 'integrations' | 'ai' | 'diagnostics'

/**
 * One of Administration's sections of Settings, for an administrator: how the site is reached, the bank connector, the AI, then diagnostics. They were the tabs of
 * a page of their own, reached from the account menu only.
 */
export function AdminSettingsSection({ section }: { section: AdminSettingsSectionId }) {
  const { t } = useTranslation()
  const { data, isLoading, isError, refetch } = useAdminSettings()

  if (isLoading) return <Skeleton height={240} />
  if (isError || !data)
    return <ErrorState title={t('common.error')} onRetry={() => void refetch()} />

  return (
    <Suspense fallback={<Skeleton height={240} />}>
      <div className="flex flex-col gap-6">
        {section === 'access' && <SecuritySection settings={data.security} />}
        {/* The sync times live in Synchronisation only, beside the sync they set. */}
        {section === 'integrations' && <EnableBankingSection settings={data.enableBanking} />}
        {section === 'ai' && (
          <>
            <AiCategorizationSection settings={data.ai} />
            <AiActivitySection />
          </>
        )}
        {section === 'diagnostics' && <EnableBankingDebugSection />}
      </div>
    </Suspense>
  )
}
