import type * as Gen from '@/types/api.gen'
import { api } from '@/lib/api-client'

export type ConnectedApp = Gen.ConnectedApp

export const connectedAppsApi = {
  list: () => api.get<ConnectedApp[]>('/connected-apps').then((r) => r.data),

  revoke: (id: string) => api.delete(`/connected-apps/${id}`),
}
