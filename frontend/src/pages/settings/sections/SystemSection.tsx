import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { ArrowSquareOut, CaretRight, UsersThree } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { APP_VERSION } from '@/lib/app-version'
import { PICSOU_GITHUB_URL } from '@/lib/release'
import { DataExportCard } from './DataExportCard'
import { DeletedAccountsSection } from './DeletedAccountsSection'

const GITHUB_REPOSITORY = PICSOU_GITHUB_URL.replace('https://github.com/', '')

/**
 * The household and the instance: who shares this Picsou, the accounts deleted and still
 * restorable, what can be exported, and the version under way.
 */
export function SystemSection() {
  const { t } = useTranslation()

  return (
    <div className="flex flex-col gap-6">
      {/* The card is the link: its one row fills it, corners included, as the list of sections
          does. Inside the card's padding, its hover band left more room above than beside it. */}
      <Card padding={0}>
        <List edge="bleed" density="spacious">
          <ListItem
            startContent={<Icon icon={UsersThree} />}
            label={<span>{t('settings.family')}</span>}
            description={<span>{t('settings.familyDescription')}</span>}
            endContent={<Icon icon={CaretRight} color="secondary" />}
            href="/settings/family"
          />
        </List>
      </Card>

      <Card padding={5}>
        <CardHeader
          title={t('settings.deletedAccounts.title')}
          help={t('settings.deletedAccounts.description')}
        />
        <DeletedAccountsSection />
      </Card>

      <DataExportCard />

      <AboutCard />
    </div>
  )
}

function AboutCard() {
  const { t } = useTranslation()

  return (
    <Card padding={5}>
      <CardHeader title={t('settings.about')} />
      <List edge="outset" hasDividers className="picsou-list-ends-card">
        <ListItem
          label={<span>{t('settings.version')}</span>}
          description={<span className="tabular-nums">Picsou {APP_VERSION}</span>}
        />
        <ListItem
          label={<span>{t('settings.sourceCode')}</span>}
          description={<span>{GITHUB_REPOSITORY}</span>}
          endContent={<Icon icon={ArrowSquareOut} color="secondary" />}
          href={PICSOU_GITHUB_URL}
          target="_blank"
          rel="noreferrer"
        />
        <ListItem
          label={<span>{t('settings.contributors.link')}</span>}
          endContent={<Icon icon={CaretRight} color="secondary" />}
          href="/settings/contributors"
        />
      </List>
    </Card>
  )
}
