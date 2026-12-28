import {
  Bank,
  ChartLineUp,
  Coins,
  CurrencyBtc,
  Buildings,
  HandCoins,
  PiggyBank,
  Receipt,
  UsersThree,
  Wallet,
  type Icon,
} from '@phosphor-icons/react'
import type { AssetGroup } from '@/features/accounts/asset-groups'

/**
 * The mark of an account with no logo: what kind of money it holds, never a colour of its own.
 * The positions card draws a holding without a mark the same way.
 */
export const GROUP_ICON: Record<AssetGroup, Icon> = {
  CHECKING: Bank,
  SAVINGS: PiggyBank,
  STOCKS: ChartLineUp,
  CRYPTO: CurrencyBtc,
  METALS: Coins,
  REAL_ESTATE: Buildings,
  CROWDFUNDING: UsersThree,
  RECEIVABLES: HandCoins,
  OTHER: Wallet,
  DEBTS: Receipt,
}
