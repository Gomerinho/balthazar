import {
  BankIcon,
  ChartLineUpIcon,
  CoinsIcon,
  CurrencyBtcIcon,
  BuildingsIcon,
  HandCoinsIcon,
  PiggyBankIcon,
  ReceiptIcon,
  UsersThreeIcon,
  WalletIcon,
  type Icon,
} from '@phosphor-icons/react'
import type { AssetGroup } from '@/features/accounts/asset-groups'

/**
 * The mark of an account with no logo: what kind of money it holds, never a colour of its own.
 * The positions card draws a holding without a mark the same way.
 */
export const GROUP_ICON: Record<AssetGroup, Icon> = {
  CHECKING: BankIcon,
  SAVINGS: PiggyBankIcon,
  STOCKS: ChartLineUpIcon,
  CRYPTO: CurrencyBtcIcon,
  METALS: CoinsIcon,
  REAL_ESTATE: BuildingsIcon,
  CROWDFUNDING: UsersThreeIcon,
  RECEIVABLES: HandCoinsIcon,
  OTHER: WalletIcon,
  DEBTS: ReceiptIcon,
}
