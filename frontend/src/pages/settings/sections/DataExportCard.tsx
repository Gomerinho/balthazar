import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { ArchiveIcon, DownloadSimpleIcon, FileZipIcon } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { useAuthStore } from '@/stores/auth-store'
import { ExportArchiveDialog } from '../security/ExportArchiveDialog'
import { ExportDataDialog } from '../security/ExportDataDialog'

/**
 * What can be taken out of Picsou: the member's own data, and for an administrator the encrypted
 * archive that moves the whole instance (data, settings, bank connections, encryption key) to
 * another install. The archive is not offered in demo mode, where no server can build it.
 */
export function DataExportCard() {
  const { t } = useTranslation()
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const [dialog, setDialog] = useState<'export' | 'archive' | null>(null)

  const closeDialog = (open: boolean) => {
    if (!open) setDialog(null)
  }

  return (
    <div>
      <Card padding={5}>
        <CardHeader title={t('settings.dataExport.title')} />
        <List edge="outset" hasDividers className="picsou-list-ends-card">
          <ListItem
            startContent={<Icon icon={FileZipIcon} />}
            label={<span>{t('settings.exportButton')}</span>}
            description={<span>{t('settings.exportShortDesc')}</span>}
            endContent={<Icon icon={DownloadSimpleIcon} color="secondary" />}
            onClick={() => setDialog('export')}
          />
          {isAdmin && (
            <ListItem
              startContent={<Icon icon={ArchiveIcon} />}
              label={<span>{t('settings.archive.button')}</span>}
              description={<span>{t('settings.archive.cardDescription')}</span>}
              endContent={<Icon icon={DownloadSimpleIcon} color="secondary" />}
              onClick={() => setDialog('archive')}
            />
          )}
        </List>
      </Card>

      <ExportDataDialog open={dialog === 'export'} onOpenChange={closeDialog} />
      {isAdmin && <ExportArchiveDialog open={dialog === 'archive'} onOpenChange={closeDialog} />}
    </div>
  )
}
