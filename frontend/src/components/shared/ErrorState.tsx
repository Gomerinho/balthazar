import { useTranslation } from 'react-i18next'
import { WarningIcon } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Heading } from '@astryxdesign/core/Heading'
import { Text } from '@astryxdesign/core/Text'

interface ErrorStateProps {
  /** Heading; defaults to a localized "Error". */
  title?: string
  /** 2 under the page's title; 3 inside a card or a dialog that has its own title. */
  headingLevel?: 2 | 3
  message?: string
  onRetry?: () => void
  /** Only the message and the retry button: no icon, no heading. */
  messageOnly?: boolean
}

export function ErrorState({
  title,
  headingLevel = 2,
  message,
  onRetry,
  messageOnly,
}: ErrorStateProps) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col items-center justify-center py-12 text-center">
      {!messageOnly && <WarningIcon className="mb-4 size-10 text-destructive" />}
      {/* The classes keep the size: Astryx's own steps grow on a phone. */}
      {!messageOnly && (
        <Heading level={headingLevel} className="text-lg font-medium">
          {title ?? t('common.errorTitle')}
        </Heading>
      )}
      {message && (
        <Text as="p" color="secondary" className={messageOnly ? 'text-sm' : 'mt-1 text-sm'}>
          {message}
        </Text>
      )}
      {onRetry && (
        <Button label={t('common.retry')} variant="secondary" onClick={onRetry} className="mt-4" />
      )}
    </div>
  )
}
