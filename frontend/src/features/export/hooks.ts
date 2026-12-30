import {
  exportApi,
  type AccountsExportRequest,
  type ArchiveExportRequest,
  type ExportRequest,
} from './api'
import { triggerBlobDownload } from '@/lib/download'
import { useReadOnlyMutation } from '@/hooks/use-read-only-mutation'

export function useExportData() {
  return useReadOnlyMutation({
    mutationFn: async (req: ExportRequest) => {
      const { blob, filename } = await exportApi.download(req)
      triggerBlobDownload(blob, filename)
      return { filename }
    },
  })
}

export function useExportAccountsXlsx() {
  return useReadOnlyMutation({
    mutationFn: async (req: AccountsExportRequest) => {
      const { blob, filename } = await exportApi.downloadAccountsXlsx(req)
      triggerBlobDownload(blob, filename)
      return { filename }
    },
  })
}

export function useExportArchive() {
  return useReadOnlyMutation({
    mutationFn: async (req: ArchiveExportRequest) => {
      const { blob, filename } = await exportApi.downloadArchive(req)
      triggerBlobDownload(blob, filename)
      return { filename }
    },
  })
}
