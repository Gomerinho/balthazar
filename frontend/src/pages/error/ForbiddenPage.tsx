import { useTranslation } from 'react-i18next'
import { LockSimpleIcon } from '@phosphor-icons/react'
import { ErrorScreen } from './ErrorScreen'

export function ForbiddenPage() {
  const { t } = useTranslation()
  return (
    <ErrorScreen
      icon={LockSimpleIcon}
      title={t('error.forbiddenTitle')}
      message={t('error.forbidden')}
    />
  )
}
