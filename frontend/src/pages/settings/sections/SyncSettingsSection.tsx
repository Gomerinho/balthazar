import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { ArrowsClockwiseIcon, CaretRightIcon, PlugsConnectedIcon } from '@phosphor-icons/react'
import { useSyncDialogStore } from '@/stores/sync-dialog-store'
import { useAdminSettings } from '@/features/admin/hooks'
import { SyncScheduleSection } from '@/pages/admin/sections/SyncScheduleSection'

/**
 * Settings → Sync: the way to the connections page, which used to be reachable only from the
 * account menu or a reconnect prompt, a sync of every account, and, for an administrator, the
 * daily sync times, set here only.
 */
export function SyncSettingsSection({ isAdmin }: { isAdmin: boolean }) {
  const { t } = useTranslation()
  const openSync = useSyncDialogStore((s) => s.open)
  const admin = useAdminSettings(isAdmin)

  return (
    <div className="flex flex-col gap-6">
      <Card padding={5}>
        <List edge="outset" hasDividers className="picsou-list-starts-card picsou-list-ends-card">
          {/* An app link carries where it was followed from, so the connections page returns here. */}
          <ListItem
            startContent={<Icon icon={PlugsConnectedIcon} />}
            label={<span>{t('sync.connections')}</span>}
            description={<span>{t('settings.sync.connectionsDescription')}</span>}
            endContent={<Icon icon={CaretRightIcon} color="secondary" />}
            href="/sync"
          />
          <ListItem
            startContent={<Icon icon={ArrowsClockwiseIcon} />}
            label={<span>{t('settings.sync.syncNow')}</span>}
            description={<span>{t('settings.sync.syncNowDescription')}</span>}
            endContent={<Icon icon={CaretRightIcon} color="secondary" />}
            onClick={() => openSync()}
          />
        </List>
      </Card>

      {isAdmin && admin.data && <SyncScheduleSection settings={admin.data.syncSchedule} />}
    </div>
  )
}
