import type * as Gen from '@/types/api.gen'
import type { Needs } from '@/types/refine'
import { api } from '@/lib/api-client'
import type { AiCallLogPage } from '@/types/api'

export type AdminSecuritySettings = Gen.SecuritySettings

export type AdminEnableBankingCredentials = Needs<
  Gen.EnableBankingRequest,
  'applicationId' | 'redirectUri'
>

/** Read shape: credentials plus the server-derived key-present flag. */
export interface AdminEnableBankingSettings extends AdminEnableBankingCredentials {
  privateKeyPresent: boolean
}

export type EnableBankingKeypairResponse = Gen.SettingsKeypairResponse

export type AdminAiSettings = Gen.AiSettings

export type AdminAiRequest = Needs<Gen.AiRequest, 'provider' | 'model' | 'baseUrl'>

export interface AdminAiModelsRequest {
  provider: string
  baseUrl: string
  apiKey: string
}

export type AiTestResult = Gen.AiTestResponse

export type AiModelsResult = Gen.AiModelsResponse

export type AdminSyncScheduleSettings = Gen.SyncScheduleSettings

export type AdminSettings = Gen.SettingsResponse

export const adminApi = {
  getSettings: () => api.get<AdminSettings>('/admin/settings').then((r) => r.data),

  updateSecurity: (body: AdminSecuritySettings) =>
    api.put<void>('/admin/settings/security', body).then((r) => r.data),

  updateSyncSchedule: (times: string[]) =>
    api.put<void>('/admin/settings/sync-schedule', { times }).then((r) => r.data),

  updateEnableBanking: (body: AdminEnableBankingCredentials) =>
    api.put<void>('/admin/settings/enablebanking', body).then((r) => r.data),

  generateEnableBankingKeyPair: () =>
    api
      .post<EnableBankingKeypairResponse>('/admin/settings/enablebanking/keypair')
      .then((r) => r.data),

  importEnableBankingPrivateKey: (privatePem: string) =>
    api
      .post<EnableBankingKeypairResponse>('/admin/settings/enablebanking/keypair/import', {
        privatePem,
      })
      .then((r) => r.data),

  reloadCorsFromEnv: () =>
    api
      .post<{ allowedOrigins: string[] }>('/admin/settings/cors/reload-from-env')
      .then((r) => r.data),

  updateAi: (body: AdminAiRequest) => api.put<void>('/admin/settings/ai', body).then((r) => r.data),

  testAi: (body: AdminAiRequest) =>
    api.post<AiTestResult>('/admin/settings/ai/test', body).then((r) => r.data),

  listAiModels: (body: AdminAiModelsRequest) =>
    api.post<AiModelsResult>('/admin/settings/ai/models', body).then((r) => r.data),

  listAiCalls: (limit: number, offset: number) =>
    api.get<AiCallLogPage>('/admin/ai-calls', { params: { limit, offset } }).then((r) => r.data),

  getInstanceStatus: () =>
    api
      .get<InstanceStatus>('/admin/instance-status', { skipGlobalErrorRedirect: true })
      .then((r) => r.data),

  getEbCallLog: () => api.get<EbCallEntry[]>('/admin/enablebanking/call-log').then((r) => r.data),

  clearEbCallLog: () => api.delete<void>('/admin/enablebanking/call-log').then((r) => r.data),
}

export type InstanceStatusIssue = Gen.SidecarIssue

export type InstanceStatus = Gen.InstanceStatusResponse

export type EbCallEntry = Gen.CallEntry
