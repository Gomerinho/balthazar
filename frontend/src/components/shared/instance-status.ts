import type { InstanceStatus } from '@/features/admin/api'

/** Equality key for the dismiss store: sorted `code:sidecar`. */
export function instanceStatusFingerprint(status: Pick<InstanceStatus, 'issues'>): string {
  return status.issues
    .map((issue) => `${issue.code}:${issue.sidecar}`)
    .toSorted()
    .join(',')
}
