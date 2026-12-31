import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Button } from '@astryxdesign/core/Button'
import { HelloGreeting } from './HelloGreeting'
import { ImportArchiveEntry } from './components/ImportArchiveEntry'
import { ErrorState } from '@/components/shared/ErrorState'
import { formatApiError } from '@/lib/errors'
import { useSetupStatus } from '@/features/setup/hooks'

/**
 * Step 0 of the wizard — the signature moment. Cycles through 12 locales before
 * fading in the welcome hero.
 */
export function SetupStepIntro() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const [phase, setPhase] = useState<'greeting' | 'content'>('greeting')
  const { data: setupStatus, isLoading, isLoadingError, error, refetch } = useSetupStatus()

  if (isLoading) {
    return null
  }
  // Which step comes next is the server's answer: a guess could ask for the admin account twice.
  if (isLoadingError) {
    return <ErrorState message={formatApiError(error, t)} onRetry={() => void refetch()} />
  }

  return (
    <div className="relative">
      {phase === 'greeting' ? (
        <>
          <HelloGreeting onFinish={() => setPhase('content')} />
          <div className="mt-2 flex justify-center">
            <Button
              label={t('setup.intro.skip')}
              variant="ghost"
              size="sm"
              onClick={() => setPhase('content')}
            />
          </div>
        </>
      ) : (
        <div className="animate-hello-in flex flex-col items-center gap-8 text-center">
          <div className="flex flex-col gap-3">
            <h1 className="text-4xl leading-[1.08] font-semibold tracking-tight text-balance sm:text-5xl">
              {t('setup.intro.title')}
            </h1>
            <p className="mx-auto max-w-lg text-base leading-relaxed text-pretty text-muted-foreground sm:text-lg">
              {t('setup.intro.subtitle')}
            </p>
          </div>
          <div className="flex flex-col items-center gap-3">
            <Button
              label={t('setup.intro.cta')}
              variant="primary"
              size="lg"
              className="min-w-44"
              onClick={() =>
                navigate(setupStatus?.state === 'IN_PROGRESS' ? '/setup/security' : '/setup/admin')
              }
            />
            <ImportArchiveEntry />
          </div>
        </div>
      )}
    </div>
  )
}
