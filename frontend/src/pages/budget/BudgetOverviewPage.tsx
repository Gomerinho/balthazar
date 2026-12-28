import { SPENDING_SECTION_ID } from './budget-nav'
import { OverviewTab } from './OverviewTab'
import { SpendingSection } from './SpendingSection'

/**
 * `/budget` index, the "This month" tab: the month's recap, then where the money went. The cash
 * flow had a tab of its own; it answers the same question about the same month.
 */
export function BudgetOverviewPage() {
  return (
    <div className="flex flex-col gap-8">
      <OverviewTab />
      <div id={SPENDING_SECTION_ID} className="scroll-mt-6">
        <SpendingSection />
      </div>
    </div>
  )
}
