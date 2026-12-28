import type * as Gen from '@/types/api.gen'
import type { Needs } from '@/types/refine'

export type HomeBankAccountPreview = Gen.HomebankImportAccountPreview

export type HomeBankCategoryPreview = Gen.ImportCategoryPreview

export type HomeBankPreviewResponse = Gen.HomebankImportPreviewResponse

export type HomeBankAccountMappingAction = Gen.ImportAccountAction
export type HomeBankAccountMapping = Needs<Gen.HomebankImportAccountMapping, 'sourceId' | 'action'>

export type HomeBankCategoryMapping = Needs<Gen.ImportCategoryMapping, 'sourceId' | 'action'>

export type HomeBankImportRequest = Needs<
  Gen.ImportImportRequest,
  'fileToken' | 'accountMappings' | 'categoryMappings'
>

export type HomeBankImportResult = Gen.ImportImportResult
