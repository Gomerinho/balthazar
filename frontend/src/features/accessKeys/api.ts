import type * as Gen from '@/types/api.gen'
import type { Needs } from '@/types/refine'
import { api } from '@/lib/api-client'

export type AccessKey = Gen.AccessKeyResponse

export type AccessKeyCreated = Gen.CreatedResponse

export type CreateAccessKeyInput = Needs<Gen.CreateRequest, 'name' | 'scopes'>

export const accessKeysApi = {
  list: () => api.get<AccessKey[]>('/access-keys').then((r) => r.data),

  create: (data: CreateAccessKeyInput) =>
    api.post<AccessKeyCreated>('/access-keys', data).then((r) => r.data),

  revoke: (id: number) => api.delete(`/access-keys/${id}`),
}
