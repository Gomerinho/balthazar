import type * as Gen from '@/types/api.gen'
import type { Needs } from '@/types/refine'
import axios from 'axios'

/**
 * What `GET /api/setup/status` says about an archive import: staged and restarting (`pending`),
 * applied by the new process (`done`), or refused at start with the previous data kept (`failed`).
 */
export type ArchiveImportStatus =
  | { state: 'pending' }
  | { state: 'done'; tables: number; rows: number }
  | { state: 'failed'; code: string }

export type ArchiveImportAccepted = Gen.Accepted

export type SetupStatus = Gen.SetupStatusResponse

export type SetupAdminRequest = Needs<Gen.AdminRequest, 'username' | 'password'>

export type SetupAdminResponse = Gen.AdminResponse

export type SetupSecurityRequest = Needs<
  Gen.SetupSecurityRequest,
  'allowedOrigins' | 'secureCookies'
>

export type EnableBankingConfigRequest = Needs<
  Gen.EnableBankingConfigRequest,
  'applicationId' | 'redirectUri'
>

export type EnableBankingImportRequest = Needs<Gen.SettingsImportRequest, 'privatePem'>

export type EnableBankingKeypairResponse = Gen.SettingsKeypairResponse

export type EnableBankingTestResponse = Gen.TestResponse

export type BoursoBankHealthResponse = Gen.BoursoHealthResponse

export type CryptoKeyGenerateResponse = Gen.CryptoKeyResponse

/**
 * Dedicated axios instance for the wizard.
 *
 * The main app's `api` client has a 401 → refresh → /login interceptor that
 * would bounce unauthenticated setup requests to the login page. The wizard
 * is explicitly public, so it gets its own thin client with no interceptor
 * and no credential pass-through (there are no cookies to send pre-admin).
 */
const setupClient = axios.create({
  baseURL: '/api/setup',
  headers: { 'Content-Type': 'application/json' },
})

/** The connectors set up from Accounts after the wizard: their step only turns them on. */
export type AcknowledgedIntegration =
  | 'traderepublic'
  | 'revolut'
  | 'finary'
  | 'boursedirect'
  | 'fortuneo'
  | 'lbp'

export const setupApi = {
  getStatus: () => setupClient.get<SetupStatus>('/status').then((r) => r.data),

  submitAdmin: (body: SetupAdminRequest) =>
    setupClient.post<SetupAdminResponse>('/admin', body).then((r) => r.data),

  submitSecurity: (body: SetupSecurityRequest) =>
    setupClient.post<void>('/security', body).then((r) => r.data),

  writeEnableBankingConfig: (body: EnableBankingConfigRequest) =>
    setupClient.post<void>('/integrations/enablebanking/config', body).then((r) => r.data),

  generateEnableBankingKeyPair: () =>
    setupClient
      .post<EnableBankingKeypairResponse>('/integrations/enablebanking/keypair')
      .then((r) => r.data),

  importEnableBankingPrivateKey: (body: EnableBankingImportRequest) =>
    setupClient
      .post<EnableBankingKeypairResponse>('/integrations/enablebanking/keypair/import', body)
      .then((r) => r.data),

  testEnableBanking: () =>
    setupClient
      .post<EnableBankingTestResponse>('/integrations/enablebanking/test')
      .then((r) => r.data),

  checkBoursoBankSidecar: () =>
    setupClient
      .get<BoursoBankHealthResponse>('/integrations/boursobank/health')
      .then((r) => r.data),

  generateCryptoKey: () =>
    setupClient
      .post<CryptoKeyGenerateResponse>('/integrations/crypto/generate-key')
      .then((r) => r.data),

  acknowledgeIntegration: (key: AcknowledgedIntegration) =>
    setupClient.post<void>(`/integrations/${key}/acknowledge`).then((r) => r.data),

  complete: () => setupClient.post<void>('/complete').then((r) => r.data),

  /**
   * Stages an encrypted archive; the server then restarts to apply it (202). The passphrase
   * travels in the multipart body only and is never kept.
   */
  importArchive: (
    file: File,
    passphrase: string,
    /** Null while the browser cannot tell the size to send. */
    onUploadProgress?: (fraction: number | null) => void,
    signal?: AbortSignal,
  ) => {
    const form = new FormData()
    form.append('passphrase', passphrase)
    form.append('archive', file, file.name)
    return setupClient
      .post<ArchiveImportAccepted>('/import-archive', form, {
        signal,
        // Let the browser write the multipart boundary.
        headers: { 'Content-Type': undefined },
        onUploadProgress: (event) => onUploadProgress?.(event.progress ?? null),
      })
      .then((r) => r.data)
  },
}
