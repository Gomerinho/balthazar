import { useTranslation } from 'react-i18next'
import { FileDashedIcon } from '@phosphor-icons/react'
import { ErrorScreen } from './ErrorScreen'

export function NotFoundPage() {
  const { t } = useTranslation()
  return (
    <ErrorScreen
      icon={FileDashedIcon}
      title={t('error.notFoundTitle')}
      message={t('error.notFound')}
    />
  )
}
