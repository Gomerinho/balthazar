import { useTranslation } from 'react-i18next'
import { Text } from '@astryxdesign/core/Text'
import { leftOutInRange, type Period } from '@/lib/periods'
import { formatDate, getLocale } from '@/lib/utils'

interface LeftOutNoteProps {
  /** The whole history behind the curve, oldest first. */
  history: readonly { date: string; leftOutAccountIds?: number[] }[]
  period: Period
  now: Date
  /** Names those left out. */
  accounts: readonly { id: number; name: string }[]
}

/** Under a curve: which accounts its earlier points do not count, and since when they do. */
export function LeftOutNote({ history, period, now, accounts }: LeftOutNoteProps) {
  const { t } = useTranslation()
  const list = new Intl.ListFormat(getLocale(), { type: 'conjunction' })
  return leftOutInRange(history, period, now).map(({ date, ids }) => {
    const names = accounts.filter((a) => ids.includes(a.id)).map((a) => a.name)
    return (
      <Text key={date} type="supporting" color="secondary">
        {t('dashboard.leftOutOfCurve', { date: formatDate(date), names: list.format(names) })}
      </Text>
    )
  })
}
