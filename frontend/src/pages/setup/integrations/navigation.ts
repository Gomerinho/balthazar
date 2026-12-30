import type { IntegrationKey } from '@/stores/setup-flow-store'

/**
 * Canonical sub-step order. Kept in sync with `CATALOG` in
 * `SetupStepIntegrations.tsx` — both lists must match or users could
 * land on a substep they didn't pick, or skip one they did.
 */
const INTEGRATION_SUBSTEP_ORDER: Array<{
  key: IntegrationKey
  route: string
}> = [
  { key: 'enablebanking', route: '/setup/integrations/enablebanking' },
  { key: 'boursobank', route: '/setup/integrations/boursobank' },
  { key: 'boursedirect', route: '/setup/integrations/boursedirect' },
  { key: 'fortuneo', route: '/setup/integrations/fortuneo' },
  { key: 'traderepublic', route: '/setup/integrations/traderepublic' },
  { key: 'lbp', route: '/setup/integrations/lbp' },
  { key: 'revolut', route: '/setup/integrations/revolut' },
  { key: 'finary', route: '/setup/integrations/finary' },
  { key: 'crypto', route: '/setup/integrations/crypto' },
]

/**
 * Resolve the next sub-step the user should see after finishing
 * (or skipping) the current integration. Walks the catalog from the
 * position AFTER the current one and returns the first route whose
 * key is still in `selected`. If none remain, returns the Done screen.
 */
export function nextIntegrationRoute(current: IntegrationKey, selected: IntegrationKey[]): string {
  const currentIdx = INTEGRATION_SUBSTEP_ORDER.findIndex((s) => s.key === current)
  const next = INTEGRATION_SUBSTEP_ORDER.slice(currentIdx + 1).find((s) => selected.includes(s.key))
  return next?.route ?? '/setup/done'
}
