import { Component, type ErrorInfo, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { ArrowsClockwiseIcon } from '@phosphor-icons/react'
import { PublicCard, PublicPage } from '@/components/shared/PublicPage'

interface Props {
  children: ReactNode
  fallback?: ReactNode
}

interface State {
  hasError: boolean
}

export function ReloadButton({ className }: { className?: string }) {
  const { t } = useTranslation()
  return (
    <Button
      label={t('error.reload')}
      variant="primary"
      icon={<Icon icon={ArrowsClockwiseIcon} />}
      onClick={() => window.location.reload()}
      className={className}
    />
  )
}

export function CrashFallback({ description }: { description?: string }) {
  const { t } = useTranslation()
  return (
    <PublicPage>
      <PublicCard title={t('error.crashTitle')} subtitle={description ?? t('error.crashDesc')}>
        <ReloadButton className="w-full" />
      </PublicCard>
    </PublicPage>
  )
}

export class ErrorBoundary extends Component<Props, State> {
  constructor(props: Props) {
    super(props)
    this.state = { hasError: false }
  }

  static getDerivedStateFromError(): State {
    return { hasError: true }
  }

  override componentDidCatch(error: Error, errorInfo: ErrorInfo) {
    console.error('ErrorBoundary caught:', error, errorInfo)
    // No-op unless the instance opted in; the scrubber strips the message before it leaves.
    console.error(error)
  }

  override render() {
    if (this.state.hasError) {
      return this.props.fallback || <CrashFallback />
    }
    return this.props.children
  }
}
