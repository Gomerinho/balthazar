import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Code } from '@astryxdesign/core/Code'
import { CodeBlock } from '@astryxdesign/core/CodeBlock'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Heading } from '@astryxdesign/core/Heading'
import { Text } from '@astryxdesign/core/Text'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useInstanceStatus } from '@/features/admin/hooks'
import type { InstanceStatusIssue } from '@/features/admin/api'
import { useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'
import { instanceStatusFingerprint } from './instance-status'

function explanationKey(issue: InstanceStatusIssue): string {
  if (issue.code === 'SIDECAR_OUTDATED') return 'admin.instanceStatus.outdated'
  if (issue.expectedBase != null) return 'admin.instanceStatus.unreachableWithBase'
  return 'admin.instanceStatus.unreachable'
}

/**
 * Admin-only alert when a sidecar the household uses is unreachable or still on a pre-base image.
 * Dismiss persists a fingerprint; the dialog returns only when that fingerprint changes. A clean
 * status clears it, so the same problem coming back alerts again.
 */
export function InstanceStatusDialog() {
  const { t } = useTranslation()
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const dismissedFingerprint = useAppStore((s) => s.dismissedInstanceStatusFingerprint)
  const dismiss = useAppStore((s) => s.setDismissedInstanceStatusFingerprint)
  const enabled = isAdmin
  const { data: status } = useInstanceStatus(enabled)

  const fingerprint = status ? instanceStatusFingerprint(status) : null
  const hasAlert = (status?.issues.length ?? 0) > 0
  const open = enabled && hasAlert && fingerprint != null && fingerprint !== dismissedFingerprint

  const clean = status != null && !hasAlert
  useEffect(() => {
    if (clean && dismissedFingerprint != null) dismiss(null)
  }, [clean, dismissedFingerprint, dismiss])

  function remember() {
    if (fingerprint) dismiss(fingerprint)
  }

  return (
    // "info": the alert explains and asks nothing; Escape, the close button and « Plus tard » all
    // remember the fingerprint, so the same state does not come back on the next page.
    <Dialog
      isOpen={open}
      onOpenChange={(next) => {
        if (!next) remember()
      }}
      width={560}
      padding={6}
      purpose="info"
    >
      {open && status && (
        <DialogLayout
          title={t('admin.instanceStatus.title')}
          subtitle={t('admin.instanceStatus.description')}
          onClose={remember}
          footer={
            <DialogActions>
              <Button
                label={t('admin.instanceStatus.later')}
                variant="primary"
                onClick={remember}
                className="picsou-touch-hit"
              />
            </DialogActions>
          }
        >
          {status.issues.length > 0 && (
            <section aria-labelledby="instance-issues" className="flex flex-col gap-3">
              <Heading level={3} id="instance-issues">
                {t('admin.instanceStatus.issuesTitle')}
              </Heading>
              <ul className="flex flex-col gap-3">
                {status.issues.map((issue) => (
                  <li key={`${issue.code}:${issue.sidecar}`} className="flex flex-col gap-0.5">
                    <Text weight="semibold">{issue.sidecar}</Text>
                    <Text type="supporting" color="secondary">
                      {t(explanationKey(issue))}
                    </Text>
                    {issue.expectedBase != null && (
                      <Text type="supporting" color="secondary">
                        {t('admin.instanceStatus.expectedBase')} <Code>{issue.expectedBase}</Code>
                      </Text>
                    )}
                  </li>
                ))}
              </ul>
              <Text type="supporting" color="secondary">
                {t('admin.instanceStatus.fixIntro')}
              </Text>
              <Commands
                lines={[
                  ...status.issues.map(
                    ({ sidecar }) =>
                      `systemctl --user restart picsou-${sidecar.replace(/-auth$/, '')}`,
                  ),
                  'make deploy',
                ]}
              />
            </section>
          )}
        </DialogLayout>
      )}
    </Dialog>
  )
}

/** Commands to copy, one per line; plain text, since syntax colours would add hues the palette keeps off chrome. */
function Commands({ lines }: { lines: string[] }) {
  return (
    <CodeBlock
      code={lines.join('\n')}
      language="plaintext"
      hasLanguageLabel={false}
      size="sm"
      width="100%"
      isWrapped
    />
  )
}
