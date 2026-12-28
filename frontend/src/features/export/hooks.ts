import { useMutation } from '@tanstack/react-query'
import {
  exportApi,
  type AccountsExportRequest,
  type ArchiveExportRequest,
  type ExportRequest,
} from './api'
import { triggerBlobDownload } from '@/lib/download'

export function useExportData() {
  return useMutation({
    mutationFn: async (req: ExportRequest) => {
      const { blob, filename } = await exportApi.download(req)
      triggerBlobDownload(blob, filename)
      return { filename }
    },
  })
}

export function useExportAccountsXlsx() {
  return useMutation({
    mutationFn: async (req: AccountsExportRequest) => {
      const { blob, filename } = await exportApi.downloadAccountsXlsx(req)
      triggerBlobDownload(blob, filename)
      return { filename }
    },
  })
}

export function useExportArchive() {
  return useMutation({
    mutationFn: async (req: ArchiveExportRequest) => {
      const { blob, filename } = await exportApi.downloadArchive(req)
      triggerBlobDownload(blob, filename)
      return { filename }
    },
  })
}
