import type * as Gen from '@/types/api.gen'
import { api } from '@/lib/api-client'

export type SsoInfo = Gen.SsoInfoResponse

export type LinkedIdentity = Gen.LinkedIdentity

export type SignInMethods = Gen.SignInMethodsResponse

export const ssoApi = {
  getInfo: () =>
    api.get<SsoInfo>('/auth/sso', { skipGlobalErrorRedirect: true }).then((r) => r.data),
  getSignInMethods: () => api.get<SignInMethods>('/auth/sign-in-methods').then((r) => r.data),
  reauth: (body: { password: string; totpCode?: string }) => api.post('/auth/reauth', body),
  removePassword: () => api.delete('/auth/password'),
  setPassword: (newPassword: string) => api.put('/auth/password', { newPassword }),
  unlinkIdentity: (id: number) => api.delete(`/auth/identities/${id}`),
  adminUnlinkIdentities: (memberId: number) => api.delete(`/admin/members/${memberId}/identities`),
}
