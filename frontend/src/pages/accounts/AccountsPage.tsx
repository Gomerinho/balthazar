import { useState, useMemo } from 'react'
import { useNavigate } from 'react-router'
import { useTranslation } from 'react-i18next'
import {
  useAccounts,
  useAccountTree,
  useRealEstateSummary,
  useSetDisplayOrder,
  useSetListCollapsed,
} from '@/features/accounts/hooks'
import { orderAccountsForList, splitCollapsed } from '@/features/accounts/display'
import { useHistory } from '@/features/history/hooks'
import type { NetWorthPoint } from '@/features/history/api'
import { useSavingsSuggestions } from '@/features/savings/hooks'
import { usePeerLoansOverview } from '@/features/peer-loans/hooks'
import { AddPropertyModal } from '@/components/property/AddPropertyModal'
import { lazy, LazyBoundary } from '@/lib/lazy'
import { ExportAccountsModal } from '@/components/shared/ExportAccountsModal'
import { AddScpiModal } from '@/components/scpi/AddScpiModal'
import { EmptyState } from '@/components/shared/EmptyState'
import { ErrorState } from '@/components/shared/ErrorState'
import { PageHeader } from '@/components/shared/PageHeader'
import { SyncButton } from '@/components/sync/SyncButton'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Tab, TabList } from '@astryxdesign/core/TabList'
import { Text } from '@astryxdesign/core/Text'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import {
  ArrowsDownUpIcon,
  CheckIcon,
  DownloadSimpleIcon,
  EyeIcon,
  EyeSlashIcon,
  HandCoinsIcon,
  PiggyBankIcon,
  PlugsConnectedIcon,
  PlusIcon,
  WalletIcon,
} from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { historyMonths } from '@/lib/periods'
import { HOLDING_ACCOUNT_TYPES } from '@/lib/constants'
import {
  ASSET_GROUP_OF,
  ASSET_GROUP_ORDER,
  type AssetGroup,
} from '@/features/accounts/asset-groups'
import {
  accountInvestedAt,
  accountPnlAt,
  hasMeasurableGain,
  hasStandInCost,
} from '@/features/accounts/pnl'
import type { Account, AccountType } from '@/types/api'
import {
  groupAccountEntries,
  moveInGroup,
  netWorthContribution,
  type AccountEntry,
} from './account-list'
import { AccountGroupList } from './AccountGroupList'
import { PositionsCard } from './PositionsCard'
import { AccountsSummaryCard } from './AccountsSummaryCard'
import { gainFact, realEstateFacts, receivableFacts } from './summary-facts'

type AssetFilter = 'ALL' | AssetGroup

// The tab panel the type tabs control: the summary and the list below them.
const PANEL_ID = 'accounts-panel'

const AddAccountModal = lazy(() =>
  import('@/components/shared/AddAccountModal').then((m) => ({ default: m.AddAccountModal })),
)

/** Whether the account's gain is measured: it was bought, where money in a bank account was not. */
const measuresGain = (a: Account) =>
  (HOLDING_ACCOUNT_TYPES.includes(a.type) && !hasStandInCost(a)) || hasMeasurableGain(a)

// ─── Main page ────────────────────────────────────────────────────────────────

export function AccountsPage() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const money = useMoney()

  const {
    data: accounts,
    isLoading: isAccountsLoading,
    isError: isAccountsError,
    refetch: refetchAccounts,
  } = useAccounts()
  const { data: savingsSuggestions } = useSavingsSuggestions()
  const firstSuggestion = savingsSuggestions?.[0]

  const [showCreateModal, setShowCreateModal] = useState(false)
  const [createModalMounted, setCreateModalMounted] = useState(false)
  const [createType, setCreateType] = useState<AccountType | undefined>()
  const [showPropertyModal, setShowPropertyModal] = useState(false)
  const [showExportModal, setShowExportModal] = useState(false)
  const [showScpiModal, setShowScpiModal] = useState(false)
  const [selectedFilter, setFilter] = useState<AssetFilter>('ALL')
  // A type is offered once the member has an account of it, in the list's order. An empty type
  // had its own tab behind a "More" menu; everything it led to (a property, a loan to a relative)
  // is in "Add an account".
  const { nonPocketAccounts: allNonPocketAccounts } = useAccountTree(accounts)
  const tabs = useMemo<AssetFilter[]>(() => {
    // Use the same groups as the list. A pocket alone never creates a tab.
    const groups = new Set(allNonPocketAccounts.map((account) => ASSET_GROUP_OF[account.type]))
    return ['ALL', ...ASSET_GROUP_ORDER.filter((group) => groups.has(group))]
  }, [allNonPocketAccounts])
  // A tab that empties (its last account deleted) hands over to "All" rather than an empty page.
  const filter: AssetFilter = tabs.includes(selectedFilter) ? selectedFilter : 'ALL'
  const [reorderMode, setReorderMode] = useState(false)
  const reorderActive = reorderMode && filter === 'ALL'
  const setDisplayOrder = useSetDisplayOrder()
  const setListCollapsed = useSetListCollapsed()
  const [showClosed, setShowClosed] = useState(false)

  // A closed peer loan is a 0 EUR receivable. It stays reachable under the Receivables
  // filter, but it is not an "active" account on the default list.
  const peerLoansOverview = usePeerLoansOverview(
    accounts?.some((a) => a.type === 'PEER_LOAN') ?? false,
  )
  // Closed loans are filtered out with the overview response, so wait for it before
  // painting the list: otherwise a closed (0 EUR) loan flashes for a frame before vanishing.
  const isLoading = isAccountsLoading || peerLoansOverview.isLoading
  const closedPeerLoanIds = useMemo(
    () =>
      new Set(
        (peerLoansOverview.data?.loans ?? [])
          .filter((loan) => loan.closedAt)
          .map((loan) => loan.accountId),
      ),
    [peerLoansOverview.data],
  )
  // Each loan's state and progress, read by its row in the list.
  const peerLoansById = useMemo(
    () => new Map((peerLoansOverview.data?.loans ?? []).map((loan) => [loan.accountId, loan])),
    [peerLoansOverview.data],
  )
  const visibleAccounts = useMemo(() => {
    if (!accounts) return accounts
    const hideClosed =
      closedPeerLoanIds.size > 0 && (filter === 'ALL' || (filter === 'RECEIVABLES' && !showClosed))
    return hideClosed ? accounts.filter((account) => !closedPeerLoanIds.has(account.id)) : accounts
  }, [accounts, filter, showClosed, closedPeerLoanIds])

  // Every loan closed and hidden: the tab says so and offers them back, rather than "no account".
  const onlyClosedLoans = filter === 'RECEIVABLES' && !showClosed && closedPeerLoanIds.size > 0

  // ── Pocket grouping ──────────────────────────────────────────────────────────
  //
  // Pockets (accounts with parentAccountId set) are excluded from the flat list
  // to avoid double-counting their balance. They are listed under their parent
  // wallet instead. See useAccountTree for the orphaned-pocket
  // fallback (parent wallet soft-deleted) that keeps such a pocket from vanishing.

  const { nonPocketAccounts, walletGroups: allWalletGroups } = useAccountTree(visibleAccounts)

  // Split history of every non-pocket account, closed loans included: the request then does not
  // change once the loans' overview says which are closed, nor between tabs. Twelve months until
  // "All" is picked; the whole history then serves the other periods too.
  const allAccountIds = useMemo(() => allNonPocketAccounts.map((a) => a.id), [allNonPocketAccounts])
  const [fullHistory, setFullHistory] = useState(false)
  const {
    data: historyData,
    isLoadingError: isHistoryError,
    refetch: refetchHistory,
    isPlaceholderData: isHistoryPartial,
  } = useHistory(allAccountIds, historyMonths(fullHistory ? 'ALL' : '1Y'), true)

  const filteredNonPockets = useMemo(
    () =>
      filter === 'ALL'
        ? nonPocketAccounts
        : nonPocketAccounts.filter((a) => ASSET_GROUP_OF[a.type] === filter),
    [nonPocketAccounts, filter],
  )

  // A wallet's pockets, shown under it whatever the filter: the filter picks the wallet by its own type.
  const pocketsOf = useMemo(
    () => new Map(allWalletGroups.map(({ wallet, pockets }) => [wallet.id, pockets])),
    [allWalletGroups],
  )
  // The manual order applies to the "All" list only; a category keeps the natural order. Wallets
  // and plain accounts share one order now that both sit in their family's group.
  const orderedEntries = useMemo<AccountEntry[]>(() => {
    const ordered = filter === 'ALL' ? orderAccountsForList(filteredNonPockets) : filteredNonPockets
    return ordered.map((account) => ({ account, pockets: pocketsOf.get(account.id) ?? [] }))
  }, [filteredNonPockets, filter, pocketsOf])
  // Collapsed accounts hide behind the recap under "All", and stay counted in every total and
  // chart. Arranging shows them all, to expand one again.
  const { shown: shownEntries, collapsed: collapsedEntries } = useMemo(
    () =>
      filter === 'ALL'
        ? splitCollapsed(orderedEntries, (e) => e.account)
        : { shown: orderedEntries, collapsed: [] as AccountEntry[] },
    [orderedEntries, filter],
  )
  const listGroups = useMemo(
    () => groupAccountEntries(reorderActive ? orderedEntries : shownEntries),
    [reorderActive, orderedEntries, shownEntries],
  )
  // The positions of the tab's accounts and of their pockets, collapsed ones included: like every
  // total and chart, the card counts what the list folds away.
  const positionAccountIds = useMemo(
    () =>
      new Set(
        filteredNonPockets.flatMap((a) => [a.id, ...(pocketsOf.get(a.id) ?? []).map((p) => p.id)]),
      ),
    [filteredNonPockets, pocketsOf],
  )
  const collapsedCount = collapsedEntries.length
  const collapsedTotal = collapsedEntries.reduce(
    (sum, { account }) => sum + netWorthContribution(account),
    0,
  )

  // Display prefs are per (member, account): every viewer arranges their own view,
  // owned or shared — nothing leaks from one viewer to another.
  const moveAccount = (accountId: number, step: -1 | 1) => {
    const ids = moveInGroup(listGroups, accountId, step)
    if (ids) setDisplayOrder.mutate(ids)
  }

  // Whether the current filter has a gain/loss worth showing: an investment account, whose
  // basis comes from its holdings, or a property, whose basis is its purchase price plus fees.
  // Cash-only filters are excluded on purpose -- their PnL is always 0.
  const hasPnl = filteredNonPockets.some(measuresGain)

  // Property has its gain under its own tab, against its purchase price.
  const gainAccounts = useMemo(
    () => filteredNonPockets.filter((a) => HOLDING_ACCOUNT_TYPES.includes(a.type)),
    [filteredNonPockets],
  )

  // Summary card values (pockets excluded — their balance is already in the wallet). The
  // member's share only, like the gain beside it, which comes from the server-weighted history.
  const totalBalance = filteredNonPockets.reduce((sum, a) => sum + netWorthContribution(a), 0)

  // PnL from the latest history point for filtered non-pocket accounts
  const { pnl, pnlPct, totalInvested } = useMemo(() => {
    if (!historyData || filteredNonPockets.length === 0) {
      return { pnl: null, pnlPct: null, totalInvested: null }
    }
    const latest = historyData.at(-1)
    if (!latest?.accounts) return { pnl: null, pnlPct: null, totalInvested: null }

    let inv = 0
    let pnlSum = 0
    let hasObservation = false
    let hasUnknownBasis = false
    // Bought accounts only: a current account or a savings book has no gain, and its balance in the
    // cost gave one gain two percentages, the lower under "All".
    for (const a of filteredNonPockets.filter(measuresGain)) {
      const ap = latest.accounts[a.id]
      if (ap) {
        hasObservation = true
        const accountInvested = accountInvestedAt(a, ap)
        const accountPnl = accountPnlAt(a, ap)
        if (accountInvested == null || accountPnl == null) {
          hasUnknownBasis = true
          continue
        }
        inv += accountInvested
        pnlSum += accountPnl
      }
    }
    if (!hasObservation || hasUnknownBasis) {
      return { pnl: null, pnlPct: null, totalInvested: null }
    }
    const pct = inv > 0 ? (pnlSum / inv) * 100 : null
    return { pnl: pnlSum, pnlPct: pct, totalInvested: inv }
  }, [historyData, filteredNonPockets])

  // The selection's amount at each reading, from the per-account history the page already holds:
  // each account's point is its share of net worth (a loan counts against it), as in the total.
  // Under Debts both read as what is owed.
  const isDebtFilter = filter === 'DEBTS'
  const summaryHistory = useMemo<NetWorthPoint[] | null>(() => {
    // While "All" loads, the twelve months at hand would read as the whole history.
    if (isHistoryPartial) return null
    if (!historyData) return null
    const ids = filteredNonPockets.map((a) => a.id)
    return historyData.flatMap((point) => {
      const { accounts: byId, leftOutAccountIds = [] } = point
      if (!byId) return []
      const leftOut = leftOutAccountIds.filter((id) => ids.includes(id))
      let total = 0
      for (const id of ids) {
        if (leftOut.includes(id)) continue
        const own = byId[id]
        // Absent without the point saying so: its total is not known.
        if (!own) return []
        total += own.total
      }
      return [{ ...point, total: isDebtFilter ? -total : total, leftOutAccountIds: leftOut }]
    })
  }, [historyData, isHistoryPartial, filteredNonPockets, isDebtFilter])
  const isReceivables = filter === 'RECEIVABLES'
  const summaryLabel =
    filter === 'ALL'
      ? t('dashboard.netWorth')
      : isDebtFilter
        ? t('accounts.stillOwed')
        : isReceivables
          ? t('accounts.owedToYou')
          : t('accounts.total')
  // Under Real estate the server's position gives the gain against each purchase price, with the
  // debt and equity the history cannot give; the other types measure theirs from the history.
  // Asked for as soon as the member holds a property, not when the tab opens: arriving after the
  // card, the figures pushed the list down on every first visit.
  const realEstate = useRealEstateSummary(tabs.includes('REAL_ESTATE'))
  const { facts: summaryFacts, footnote: summaryFootnote } = useMemo(() => {
    if (filter === 'REAL_ESTATE')
      return realEstate.data ? realEstateFacts(realEstate.data, t, money) : { facts: [] }
    if (isReceivables)
      return {
        facts: peerLoansOverview.data ? receivableFacts(peerLoansOverview.data, t, money) : [],
      }
    const hasGain = hasPnl && pnl !== null && totalInvested > 0
    return { facts: hasGain ? [gainFact({ amount: pnl, percent: pnlPct }, t, money)] : [] }
  }, [
    filter,
    isReceivables,
    realEstate.data,
    peerLoansOverview.data,
    hasPnl,
    pnl,
    pnlPct,
    totalInvested,
    t,
    money,
  ])
  // Read once per visit: the period's first day must not move under the member's eyes.
  const [now] = useState(() => new Date())

  // With the Immobilier filter on, "add an account" almost certainly means "add a property",
  // so the primary action goes straight to the guided flow instead of the generic picker.
  const addingProperty = filter === 'REAL_ESTATE'

  function handleOpenCreate(type?: AccountType) {
    if (!type && addingProperty) {
      setShowPropertyModal(true)
      return
    }
    setCreateType(type)
    setCreateModalMounted(true)
    setShowCreateModal(true)
  }

  const hasAnyAccounts = (accounts?.length ?? 0) > 0

  const showsTabs = hasAnyAccounts && !reorderActive && tabs.length > 1
  const addLabel =
    filter === 'RECEIVABLES'
      ? t('peerLoan.create')
      : addingProperty
        ? t('property.add.action')
        : t('accounts.addAccount')
  // One main action, and the rest behind "More": four buttons wrapped onto two lines on a phone.
  const moreActions: DropdownMenuOption[] = [
    ...(filter === 'ALL'
      ? [
          {
            label: t('accounts.reorder'),
            icon: <Icon icon={ArrowsDownUpIcon} />,
            onClick: () => setReorderMode(true),
          },
        ]
      : []),
    ...(addingProperty
      ? [
          {
            label: t('scpi.add.action'),
            icon: <Icon icon={PlusIcon} />,
            onClick: () => setShowScpiModal(true),
          },
        ]
      : []),
    ...(filter === 'RECEIVABLES' && closedPeerLoanIds.size > 0
      ? [
          {
            label: t(showClosed ? 'accounts.hideClosedLoans' : 'accounts.showClosedLoans'),
            icon: <Icon icon={showClosed ? EyeSlashIcon : EyeIcon} />,
            onClick: () => setShowClosed((value) => !value),
          },
        ]
      : []),
    // The connections are part of Accounts: they feed it, and a stale row sends the member there.
    { label: t('sync.connections'), icon: <Icon icon={PlugsConnectedIcon} />, href: '/sync' },
    ...(hasAnyAccounts
      ? [
          {
            label: t('accounts.export.button'),
            icon: <Icon icon={DownloadSimpleIcon} />,
            onClick: () => setShowExportModal(true),
          },
        ]
      : []),
  ]

  return (
    <div data-testid="page-accounts" className="space-y-6">
      <PageHeader
        title={t('accounts.title')}
        actions={
          reorderActive ? (
            <Button
              label={t('accounts.doneReordering')}
              variant="primary"
              icon={<Icon icon={CheckIcon} />}
              onClick={() => setReorderMode(false)}
            />
          ) : (
            <div className="flex items-center gap-2">
              {hasAnyAccounts && <SyncButton />}
              <Button
                data-testid="accounts-add-button"
                label={addLabel}
                variant="primary"
                icon={<Icon icon={PlusIcon} />}
                onClick={() =>
                  filter === 'RECEIVABLES' ? handleOpenCreate('PEER_LOAN') : handleOpenCreate()
                }
              />
              <MoreMenu
                label={t('accounts.moreActions')}
                variant="secondary"
                items={moreActions}
                alignment="end"
                presentation="adaptive"
              />
            </div>
          )
        }
      />

      {savingsSuggestions && firstSuggestion && (
        <Card padding={4}>
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
            <span
              aria-hidden
              className="flex size-9 shrink-0 items-center justify-center rounded-full bg-muted text-muted-foreground"
            >
              <PiggyBankIcon className="size-5" />
            </span>
            <Text weight="medium">
              {t('savings.suggestionsBanner', { count: savingsSuggestions.length })}
            </Text>
            <span className="ms-auto">
              <Button
                label={t('savings.configureSavings')}
                variant="secondary"
                size="sm"
                onClick={() => navigate(`/accounts/${firstSuggestion.accountId}?tab=config`)}
              />
            </span>
          </div>
        </Card>
      )}

      {/* The account types as tabs over one panel: a few for most members, scrolled sideways
          when there are more than the row holds. Hidden while arranging, which covers "All", and
          kept with a single type: its tab is where that type's own cards and actions are. */}
      {showsTabs && (
        // `outsetStart` puts the first label on the title's line, its hover paint in the gutter. It
        // reads the gutter from an Astryx container; the page's is a plain div, so it is given
        // here. Its smallest value (1rem, on a phone) is enough: the move stops at a tab's 12px.
        <TabList
          value={filter}
          onChange={(v) => setFilter(v as AssetFilter)}
          role="tablist"
          edge="outsetStart"
          hasDivider
          className="[--container-padding-inline-start:1rem]"
        >
          {tabs.map((f) => (
            <Tab key={f} value={f} label={t(`accounts.filters.${f}`)} panelId={PANEL_ID} />
          ))}
        </TabList>
      )}

      {/* A tab panel only under tabs: without them it is a plain block, not a panel of nothing. */}
      <div
        className="space-y-6"
        {...(showsTabs
          ? { id: PANEL_ID, role: 'tabpanel', 'aria-label': t(`accounts.filters.${filter}`) }
          : {})}
      >
        {/* One card per tab, Receivables and Real estate included: their own figures (what a
            property still owes, the interest a relative owes) sit under its curve. */}
        {hasAnyAccounts && !isLoading && filteredNonPockets.length > 0 && (
          <AccountsSummaryCard
            // A new type starts on its own figures, not on the period picked for the last one.
            key={filter}
            label={summaryLabel}
            value={isDebtFilter ? -totalBalance : totalBalance}
            history={summaryHistory}
            accounts={filteredNonPockets}
            onRetryHistory={isHistoryError ? () => void refetchHistory() : undefined}
            changeIsGain={filter === 'REAL_ESTATE'}
            gainAccounts={gainAccounts}
            leadsWithGain={filter !== 'ALL'}
            facts={summaryFacts}
            footnote={summaryFootnote}
            foldsCurveOnPhone
            now={now}
            onPeriodChange={(period) => period === 'ALL' && setFullHistory(true)}
          />
        )}

        {isAccountsError ? (
          <ErrorState title={t('common.error')} onRetry={() => void refetchAccounts()} />
        ) : isLoading ? (
          <Card padding={5}>
            <div className="space-y-4" aria-hidden>
              {['first', 'second', 'third', 'fourth'].map((line) => (
                <Skeleton key={line} height={40} />
              ))}
            </div>
          </Card>
        ) : filteredNonPockets.length === 0 ? (
          <Card padding={5}>
            {onlyClosedLoans ? (
              <EmptyState
                className="py-8"
                icon={<HandCoinsIcon className="size-10" />}
                title={t('accounts.allLoansClosed')}
                action={{
                  label: t('accounts.showClosedLoans'),
                  onClick: () => setShowClosed(true),
                }}
              />
            ) : (
              <EmptyState
                className="py-8"
                icon={<WalletIcon className="size-10" />}
                title={t('accounts.noAccounts')}
              />
            )}
          </Card>
        ) : (
          <div className="space-y-4">
            <AccountGroupList
              groups={listGroups}
              showHeadings={filter === 'ALL'}
              peerLoans={peerLoansById}
              arrange={
                reorderActive
                  ? {
                      onMove: moveAccount,
                      onToggleCollapsed: (account) =>
                        setListCollapsed.mutate({
                          id: account.id,
                          collapsed: !account.listCollapsed,
                        }),
                      isPending: setDisplayOrder.isPending || setListCollapsed.isPending,
                    }
                  : undefined
              }
            />

            {/* Collapsed recap: hidden accounts stay counted in every total and chart */}
            {filter === 'ALL' && !reorderActive && collapsedCount > 0 && (
              <Card padding={4}>
                <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
                  <EyeSlashIcon className="size-4 text-muted-foreground" aria-hidden />
                  <Text weight="medium">
                    {t('accounts.collapsedRecap', { count: collapsedCount })}
                  </Text>
                  <Text weight="medium" hasTabularNumbers>
                    {money.amount(collapsedTotal)}
                  </Text>
                  <Text color="secondary">{t('accounts.collapsedHint')}</Text>
                  <span className="ms-auto">
                    <Button
                      label={t('accounts.manageCollapsed')}
                      variant="secondary"
                      size="sm"
                      onClick={() => setReorderMode(true)}
                    />
                  </span>
                </div>
              </Card>
            )}
          </div>
        )}

        {/* What the tab's accounts hold, line by line. It renders nothing on a tab whose accounts
            hold no position (current accounts, property). */}
        {!isAccountsError && !isLoading && <PositionsCard accountIds={positionAccountIds} />}
      </div>

      {showPropertyModal && <AddPropertyModal open onOpenChange={setShowPropertyModal} />}

      <ExportAccountsModal
        open={showExportModal}
        onOpenChange={setShowExportModal}
        accounts={accounts ?? []}
      />
      {showScpiModal && <AddScpiModal open onOpenChange={setShowScpiModal} />}

      {createModalMounted && (
        <LazyBoundary fallback={null}>
          <AddAccountModal
            open={showCreateModal}
            onOpenChange={setShowCreateModal}
            defaultType={createType}
            onCreated={(created) => {
              if (created.type === 'PEER_LOAN') {
                void navigate(`/accounts/${created.id}`)
              }
            }}
          />
        </LazyBoundary>
      )}
    </div>
  )
}
