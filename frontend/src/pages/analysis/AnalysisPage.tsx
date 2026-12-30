import { Suspense, useState } from 'react'
import { useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { TriangleIcon, SlidersHorizontalIcon } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { EmptyState } from '@astryxdesign/core/EmptyState'
import { Icon } from '@astryxdesign/core/Icon'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Tab, TabList } from '@astryxdesign/core/TabList'
import { PageHeader } from '@/components/shared/PageHeader'
import { ErrorState } from '@/components/shared/ErrorState'
import {
  useAllocationTargets,
  useDiversification,
  useWealthPyramid,
} from '@/features/analysis/hooks'
import { lazyWithRetry } from '@/lib/chunk-reload'
import { AllocationTargetsModal, type AllocationTargetsFocusField } from './AllocationTargetsModal'

// Each tab is its own chunk: the charts of one are not downloaded to read another.
const PyramidSection = lazyWithRetry(() =>
  import('./PyramidSection').then((m) => ({ default: m.PyramidSection })),
)
const DiversificationSection = lazyWithRetry(() =>
  import('./DiversificationSection').then((m) => ({ default: m.DiversificationSection })),
)
const ProjectionSection = lazyWithRetry(() =>
  import('./ProjectionSection').then((m) => ({ default: m.ProjectionSection })),
)
const SimulationSection = lazyWithRetry(() =>
  import('./SimulationSection').then((m) => ({ default: m.SimulationSection })),
)

const TABS = ['pyramid', 'diversification', 'projection', 'simulation'] as const

const PANEL_ID = 'analysis-panel'

export function AnalysisPage() {
  const { t } = useTranslation()
  const [searchParams, setSearchParams] = useSearchParams()
  const activeTab = TABS.find((id) => id === searchParams.get('tab')) ?? 'pyramid'
  const pyramid = useWealthPyramid()
  const targets = useAllocationTargets()
  const diversification = useDiversification(activeTab === 'diversification')
  const [editing, setEditing] = useState(false)
  const [targetsInitialFocus, setTargetsInitialFocus] = useState<
    AllocationTargetsFocusField | undefined
  >(undefined)

  function openTargets(initialFocus?: AllocationTargetsFocusField) {
    setTargetsInitialFocus(initialFocus)
    setEditing(true)
  }

  function handleTargetsOpenChange(open: boolean) {
    setEditing(open)
    if (!open) setTargetsInitialFocus(undefined)
  }

  // Net of the mortgage, the total can be zero while a shock still moves the assets behind it.
  const hasWealth =
    pyramid.data != null &&
    (pyramid.data.totalAssetsEur !== 0 ||
      pyramid.data.safetyNet.valueEur + pyramid.data.safetyNet.dailyCashEur !== 0 ||
      pyramid.data.tiers.some((tier) =>
        tier.accounts.some((line) => line.valueEur !== 0 || (line.grossValueEur ?? 0) !== 0),
      ))

  return (
    <div className="flex min-h-0 flex-1 flex-col space-y-6">
      <PageHeader
        title={t('analysis.title')}
        actions={
          <Button
            variant="secondary"
            icon={<Icon icon={SlidersHorizontalIcon} />}
            label={t('analysis.editTargets')}
            isDisabled={!targets.data}
            onClick={() => openTargets()}
          />
        }
      />

      {pyramid.isLoading && (
        <div className="flex flex-col gap-4" aria-busy="true">
          <Skeleton height={120} index={0} />
          <div className="grid gap-4 lg:grid-cols-2">
            <Skeleton height={240} index={1} />
            <Skeleton height={240} index={2} />
          </div>
        </div>
      )}

      {pyramid.isError && (
        <ErrorState title={t('analysis.error')} onRetry={() => void pyramid.refetch()} />
      )}

      {pyramid.data && !hasWealth && (
        <Card padding={5}>
          <EmptyState
            icon={<Icon icon={TriangleIcon} />}
            title={t('analysis.empty.title')}
            description={t('analysis.empty.description')}
          />
        </Card>
      )}

      {pyramid.data && hasWealth && (
        <div className="flex flex-col gap-6">
          {/* As on Accounts: the strip scrolls sideways on a phone, its first label on the
              title's line, the page's plain div giving the gutter Astryx reads. */}
          <TabList
            value={activeTab}
            onChange={(v) => setSearchParams({ tab: v }, { replace: true })}
            role="tablist"
            aria-label={t('analysis.title')}
            edge="outsetStart"
            hasDivider
            className="[--container-padding-inline-start:1rem]"
          >
            {TABS.map((id) => (
              <Tab key={id} value={id} label={t(`analysis.tabs.${id}`)} panelId={PANEL_ID} />
            ))}
          </TabList>

          <div id={PANEL_ID} role="tabpanel" aria-label={t(`analysis.tabs.${activeTab}`)}>
            {/* Keyed by tab: the router switches in a transition, which would otherwise keep the
                previous tab on screen while the next one's code loads. */}
            <Suspense key={activeTab} fallback={<Skeleton height={288} />}>
              {activeTab === 'pyramid' && (
                <PyramidSection
                  pyramid={pyramid.data}
                  onConfigureExpenses={targets.data ? () => openTargets('expenses') : undefined}
                />
              )}

              {activeTab === 'diversification' &&
                (diversification.isError ? (
                  <ErrorState
                    title={t('analysis.error')}
                    onRetry={() => void diversification.refetch()}
                  />
                ) : diversification.isLoading ? (
                  <Skeleton height={288} />
                ) : diversification.data ? (
                  <DiversificationSection data={diversification.data} />
                ) : null)}

              {activeTab === 'projection' && <ProjectionSection />}

              {activeTab === 'simulation' && (
                <SimulationSection
                  pyramid={pyramid.data}
                  onConfigureExpenses={targets.data ? () => openTargets('expenses') : undefined}
                />
              )}
            </Suspense>
          </div>
        </div>
      )}

      <AllocationTargetsModal
        open={editing}
        onOpenChange={handleTargetsOpenChange}
        targets={targets.data}
        initialFocus={targetsInitialFocus}
      />
    </div>
  )
}
