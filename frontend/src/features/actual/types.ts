import type * as Gen from '@/types/api.gen'
import type { Needs } from '@/types/refine'

export type ActualAccountPreview = Gen.TransferActualAccountPreview

export type ActualPreviewResponse = Gen.TransferActualPreviewResponse

export type ActualAccountMapping = Needs<Gen.TransferActualAccountMapping, 'sourceId' | 'action'>

export type ActualCategoryMapping = Needs<Gen.ActualCategoryMapping, 'sourceId' | 'action'>

export type ActualImportRequest = Needs<
  Gen.ActualImportRequest,
  'fileToken' | 'currency' | 'accountMappings' | 'categoryMappings' | 'acknowledgeLargeDeletion'
>

export type ActualImportWarning = Gen.Warning

export type ActualImportPlan = Gen.PlanResponse

export type ActualImportResult = Gen.ResultResponse
