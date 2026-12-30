import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { List, ListItem } from '@astryxdesign/core/List'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Switch } from '@astryxdesign/core/Switch'
import { Text } from '@astryxdesign/core/Text'
import {
  useAllAccounts,
  useToggleAccountVisibility,
  useAccountTree,
} from '@/features/accounts/hooks'
import { ErrorState } from '@/components/shared/ErrorState'
import { useMoney } from '@/hooks/use-money'
import { extractErrorMessage, formatApiError } from '@/lib/errors'
import type { Account } from '@/types/api'

/**
 * The "Shown accounts" page: every account, grouped by the provider it comes from, each with the
 * switch that shows it in the app or not. A hidden account still syncs.
 *
 * A switch moves the moment it is pressed, as in the last step of adding a bank: waiting for the
 * save and the refetch behind it leaves it in place for a second, which reads as a press that did
 * not take. It moves back, with a notice, if the save fails.
 */
export function AccountsVisibilityTab() {
  const { t } = useTranslation()
  const money = useMoney()
  const { data: accounts, isLoading, isLoadingError, error, refetch } = useAllAccounts()
  const { walletGroups, standaloneAccounts } = useAccountTree(accounts)
  const toggle = useToggleAccountVisibility()
  // What the member asked for, by account id, until the list catches up; a stale entry agrees
  // with the server once the save lands, so it never needs clearing on success.
  const [shown, setShown] = useState<ReadonlyMap<number, boolean>>(new Map())

  const setVisible = (id: number, visible: boolean) => {
    setShown((current) => new Map(current).set(id, visible))
    toggle.mutate(
      { id, hidden: !visible },
      {
        onError: (err) => {
          setShown((current) => {
            const next = new Map(current)
            next.delete(id)
            return next
          })
          toast.error(extractErrorMessage(err, t('common.error')))
        },
      },
    )
  }

  // Group standalone accounts and wallets by provider so the tree reads
  // provider -> wallet -> pockets.
  const byProvider = new Map<string, Account[]>()
  for (const a of standaloneAccounts) {
    const key = a.provider ?? t('sync.visibility.manualGroup')
    const listed = byProvider.get(key)
    if (listed) listed.push(a)
    else byProvider.set(key, [a])
  }
  const walletsByProvider = new Map<string, typeof walletGroups>()
  for (const g of walletGroups) {
    const key = g.wallet.provider ?? t('sync.visibility.manualGroup')
    const listed = walletsByProvider.get(key)
    if (listed) listed.push(g)
    else walletsByProvider.set(key, [g])
  }
  const providers = [...new Set([...byProvider.keys(), ...walletsByProvider.keys()])].toSorted()

  const row = (account: Account, pocket = false) => (
    <ListItem
      key={account.id}
      // A pocket sits under its wallet, set in so the pair reads as one.
      startContent={pocket ? <span aria-hidden className="block w-4 shrink-0" /> : undefined}
      // Nodes, not strings: Astryx cuts a string label or description on one line.
      label={<span>{account.name}</span>}
      // The balance in the account's own currency, as its bank shows it.
      description={<span>{money.amount(account.currentBalance, account.currency)}</span>}
      endContent={
        <Switch
          label={t('addAccount.chooseAccounts.show', { name: account.name })}
          isLabelHidden
          value={shown.get(account.id) ?? !account.hidden}
          onChange={(visible) => setVisible(account.id, visible)}
        />
      }
    />
  )

  if (isLoading) {
    return (
      <div role="status" aria-label={t('common.loading')} className="flex flex-col gap-3">
        {['first', 'second', 'third', 'fourth'].map((line) => (
          <Skeleton key={line} height={56} />
        ))}
      </div>
    )
  }
  if (isLoadingError) {
    return <ErrorState message={formatApiError(error, t)} onRetry={() => void refetch()} />
  }

  return (
    // As wide as the sign-in panels beside it: a switch far from its name is hard to pair.
    <div className="flex max-w-2xl flex-col gap-4">
      <Text color="secondary">{t('sync.visibility.description')}</Text>
      {providers.length === 0 && <Text color="secondary">{t('sync.visibility.none')}</Text>}
      {providers.map((provider) => (
        <Card key={provider} padding={5}>
          <List
            className="picsou-list-ends-card"
            density="compact"
            edge="outset"
            hasDividers
            header={
              <div className="mb-1">
                <Heading level={2}>{provider}</Heading>
              </div>
            }
          >
            {(walletsByProvider.get(provider) ?? []).flatMap(({ wallet, pockets }) => [
              row(wallet),
              ...pockets.map((pocket) => row(pocket, true)),
            ])}
            {(byProvider.get(provider) ?? []).map((account) => row(account))}
          </List>
        </Card>
      ))}
    </div>
  )
}
