import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { extractErrorMessage } from '@/lib/errors'
import type { Account } from '@/types/api'
import { useToggleAccountVisibility } from './hooks'

/**
 * The switches that show an account or not. One moves the moment it is pressed: waiting for the
 * save and the refetch behind it leaves it in place for a second, which reads as a press that did
 * not take. It moves back, with a notice, if the save fails.
 *
 * Hiding a wallet hides its pockets, so their switches read off and wait for the wallet's; each
 * finds its own setting again when the wallet is shown.
 */
export function useShownAccounts(accounts: readonly Account[] | undefined) {
  const { t } = useTranslation()
  const toggle = useToggleAccountVisibility()
  // What the member asked for, by account id, until the list catches up; a stale entry agrees
  // with the server once the save lands, so it never needs clearing on success.
  const [asked, setAsked] = useState<ReadonlyMap<number, boolean>>(new Map())

  const ownSetting = (account: Account) => asked.get(account.id) ?? !account.hidden
  const walletHidden = (account: Account) => {
    const wallet = accounts?.find((a) => a.id === account.parentAccountId)
    return wallet != null && !ownSetting(wallet)
  }
  const setShown = (id: number, shown: boolean) => {
    setAsked((current) => new Map(current).set(id, shown))
    toggle.mutate(
      { id, hidden: !shown },
      {
        onError: (err) => {
          setAsked((current) => {
            const next = new Map(current)
            next.delete(id)
            return next
          })
          toast.error(extractErrorMessage(err, t('common.error')))
        },
      },
    )
  }

  return {
    isShown: (account: Account) => ownSetting(account) && !walletHidden(account),
    walletHidden,
    setShown,
  }
}
