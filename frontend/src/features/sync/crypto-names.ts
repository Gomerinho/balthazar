import type { ChainType, ExchangeType } from '@/types/api'
import { keysOf } from '@/lib/utils'

// The API speaks in enum codes; the member reads the names these platforms and networks go by.
// Proper names, so the same in every language. One value of the Rust enum left out does not compile.

/** What each exchange's form asks for: the backend answers 400 for a credential missing or in excess. */
export const EXCHANGES: Record<
  ExchangeType,
  {
    name: string
    requiresApiSecret: boolean
    requiresApiPassphrase: boolean
    regions: readonly string[]
  }
> = {
  BINANCE: { name: 'Binance', requiresApiSecret: true, requiresApiPassphrase: false, regions: [] },
  KRAKEN: { name: 'Kraken', requiresApiSecret: true, requiresApiPassphrase: false, regions: [] },
  MERIA: { name: 'Meria', requiresApiSecret: false, requiresApiPassphrase: false, regions: [] },
  OKX: {
    name: 'OKX',
    requiresApiSecret: true,
    requiresApiPassphrase: true,
    regions: ['GLOBAL', 'EEA', 'US'],
  },
}

/** In the order the picker shows them. */
export const SUPPORTED_EXCHANGES = keysOf(EXCHANGES)

/** The name of a stored exchange, or its code when this version does not know it. */
export const exchangeName = (type: string): string =>
  SUPPORTED_EXCHANGES.some((known) => known === type) ? EXCHANGES[type as ExchangeType].name : type

export const CHAIN_NAMES: Record<ChainType, string> = {
  BITCOIN: 'Bitcoin',
  // Not one network: a single address covers every EVM chain, which the form's hint lists.
  EVM: 'EVM',
  SOLANA: 'Solana',
}

/** In the order the picker shows them. */
export const SUPPORTED_CHAINS = keysOf(CHAIN_NAMES)
