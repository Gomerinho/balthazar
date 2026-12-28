import { api } from '@/lib/api-client'

export const authApi = {
  changeUsername: (newUsername: string) => api.patch('/auth/username', { newUsername }),
  changePassword: (req: { currentPassword: string; newPassword: string }) =>
    api.post('/auth/change-password', req),
  login: (username: string, password: string) =>
    api
      .post<{ username: string; role: string; memberId: number; displayName: string }>(
        '/auth/login',
        { username, password },
      )
      .then((r) => ({
        ...r.data,
        role: r.data.role as 'ADMIN' | 'MEMBER',
      })),
  logout: () => api.post('/auth/logout'),
  refresh: (config?: { skipGlobalErrorRedirect?: boolean }) =>
    api
      .post<{ username: string; role: string; memberId: number; displayName: string }>(
        '/auth/refresh',
        undefined,
        config,
      )
      .then((r) => ({
        ...r.data,
        role: r.data.role as 'ADMIN' | 'MEMBER',
      })),
  activate: (token: string, password: string, acknowledgedWarning: boolean) =>
    api.post(`/auth/activate/${token}`, { password, acknowledgedWarning }),
}
