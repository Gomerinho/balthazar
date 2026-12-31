import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Text } from '@astryxdesign/core/Text'
import { PlusIcon } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { formatPercent, toLocalIsoDate } from '@/lib/utils'
import { GoalStateLabel } from '@/pages/goals/GoalCards'
import { savingsGoalState } from '@/pages/goals/plan-math'
import type { GoalProgress } from '@/types/api'
import { CardTitleRow, CardLink } from '@/components/shared/CardTitleRow'
import { EarlierPrices } from '@/components/shared/PriceFreshnessDot'

const SHOWN = 3

/**
 * The savings targets closest to done, each with its state: the old card showed amounts in
 * large type and never said whether a goal was keeping pace.
 */
export function GoalsCard({ goals }: { goals: readonly GoalProgress[] }) {
  const { t } = useTranslation()
  const money = useMoney()
  const whole = (v: number) => money.amount(v, undefined, { maximumFractionDigits: 0 })
  const today = toLocalIsoDate()
  // Savings targets only: the backend already leaves recurring plans out of the summaries, and
  // every line below is built on a completion percentage.
  const targets = goals
    .flatMap((goal) =>
      goal.percentComplete != null && goal.targetAmount != null
        ? [{ goal, percent: goal.percentComplete, target: goal.targetAmount }]
        : [],
    )
    .toSorted((a, b) => b.percent - a.percent)

  return (
    <Card padding={5} height="100%">
      <CardTitleRow
        title={t('dashboard.goals')}
        action={
          targets.length > 0 ? (
            // Past three, the link says how many more there are.
            <CardLink
              label={
                targets.length > SHOWN
                  ? t('dashboard.otherGoals', { count: targets.length - SHOWN })
                  : t('dashboard.goalsCard.all')
              }
              href="/goals"
            />
          ) : undefined
        }
      >
        <EarlierPrices path="/dashboard" />
      </CardTitleRow>
      {targets.length === 0 ? (
        <div className="flex flex-col items-start gap-3">
          <Text color="secondary">{t('dashboard.noGoals')}</Text>
          <Button
            label={t('goals.addGoal')}
            variant="secondary"
            size="sm"
            icon={<Icon icon={PlusIcon} />}
            href="/goals"
          />
        </div>
      ) : (
        <List density="compact" edge="outset" hasDividers className="picsou-list-ends-card">
          {targets.slice(0, SHOWN).map(({ goal, percent, target }) => {
            const state = savingsGoalState(goal, today)
            return (
              <ListItem
                key={goal.id}
                href={`/goals/${goal.id}`}
                // The state sits in the label row rather than in the item's end column: an end
                // column takes each row's own width, so the bars below would end at a different
                // place on every row.
                label={
                  <span className="flex items-baseline justify-between gap-3">
                    <span className="min-w-0">{goal.name}</span>
                    {state && (
                      <span className="shrink-0 self-center">
                        <GoalStateLabel state={state} />
                      </span>
                    )}
                  </span>
                }
                description={
                  <span className="mt-1.5 flex flex-col gap-1.5">
                    <ProgressBar
                      label={t('dashboard.goalsCard.progressLabel', { name: goal.name })}
                      value={Math.min(100, percent)}
                      isLabelHidden
                    />
                    <span className="flex items-baseline justify-between gap-3">
                      <Text color="secondary" hasTabularNumbers>
                        {t('dashboard.goalsCard.progress', {
                          current: whole(goal.currentTotal),
                          target: whole(target),
                        })}
                      </Text>
                      <Text color="secondary" hasTabularNumbers>
                        {formatPercent(percent, { fractionDigits: 0 })}
                      </Text>
                    </span>
                  </span>
                }
              />
            )
          })}
        </List>
      )}
    </Card>
  )
}
