import type * as Gen from '@/types/api.gen'
import { api } from '@/lib/api-client'

export type FamilyMemberItem = Gen.FamilyMemberResponse

export type FamilyDashboard = Gen.FamilyDashboardResponse

export type SharedAccountInfo = Gen.SharedAccountInfo

export type SharedGoalInfo = Gen.SharedGoalInfo

export type SharingSettings = Gen.SharingSettingsResponse

export const familyApi = {
  listMembers: () => api.get<FamilyMemberItem[]>('/family/members').then((r) => r.data),

  createMember: (data: { displayName: string; avatarColor?: string }) =>
    api.post<FamilyMemberItem>('/family/members', data).then((r) => r.data),

  deleteMember: (id: number) => api.delete(`/family/members/${id}`),

  generateActivationLink: (id: number) =>
    api.post<{ activationLink: string }>(`/family/members/${id}/activate`).then((r) => r.data),

  resetMemberPassword: (id: number) =>
    api.post<{ resetLink: string }>(`/family/members/${id}/reset-password`).then((r) => r.data),

  getDashboard: () => api.get<FamilyDashboard>('/family/dashboard').then((r) => r.data),

  getSharingSettings: (resourceType: string) =>
    api.get<SharingSettings>('/family/sharing', { params: { resourceType } }).then((r) => r.data),

  updateSharingSettings: (data: {
    resourceType: string
    sharingLevel: string
    sharedResourceIds?: number[]
  }) => api.put('/family/sharing', data),
}
