import type { Account, AccountType } from '@/types/api'

/**
 * Brand logos that ship with the app.
 *
 * Enable Banking gives a `logoUrl` from its institution catalog, but in every shape and quality:
 * it only serves the banks this module does not know (see `docs/features/bank-logos.md`).
 *
 * Assets live in `public/` rather than being imported from `src/assets/` like the app's own
 * logo: a missing file then degrades to the account's color circle — exactly what every
 * logo-less account already shows — instead of failing the build. `provider-logos.test.ts`
 * is what keeps an entry from silently pointing at nothing. SVG is preferred where the
 * brand publishes one; a raster asset is fine as long as it is square and at least 128px,
 * since the avatar renders it at 40px.
 *
 * `public/institutions/` holds app icons, drawn to cover the disc. Anywhere else, leave a margin
 * inside the asset. The avatar is a circle, which inscribes the square the
 * image is fitted to, so a mark drawn edge to edge loses its corners — and a wide one loses
 * its ends outright. Brand SVGs are usually cropped tight to the artwork, so the ones bundled
 * here carry a padded `viewBox` (compare `trade-republic.svg`'s to the drawing's own extent).
 */

export interface ManualProviderOption {
  /** Canonical name saved to `Account.provider`. */
  readonly name: string
  /** Extra search terms (abbreviations, parent or former names) for picker filtering. */
  readonly keywords?: readonly string[]
}

/**
 * Account types that represent life-insurance or retirement contracts held at an insurer,
 * for which `BankPicker` surfaces the curated French insurers list alongside the bank catalog.
 */
export const INSURER_ACCOUNT_TYPES: ReadonlySet<AccountType> = new Set<AccountType>([
  'ASSURANCE_VIE',
  'PER',
])

/**
 * Main French life-insurance and PER insurers offered as display-only providers for manual
 * contracts. None of these names belong to the backend's `PROVIDER_VALUED` or
 * `is_insurer_contract` classifications, so selecting one never alters valuation mode, and
 * no bundled logos are shipped for them (accounts use the neutral color avatar fallback).
 */
export const INSURER_PROVIDERS: readonly ManualProviderOption[] = [
  { name: 'CNP Assurances', keywords: ['CNP'] },
  { name: 'Suravenir', keywords: ['Crédit Mutuel Arkéa', 'Arkea'] },
  { name: 'Groupama', keywords: ['Gan'] },
  { name: 'Abeille Assurances', keywords: ['Aviva'] },
  { name: 'Generali' },
  { name: 'Spirica', keywords: ['Crédit Agricole'] },
  { name: 'AXA' },
  { name: 'Allianz' },
  {
    name: 'Predica (Crédit Agricole Assurances)',
    keywords: ['Predica', 'Crédit Agricole Assurances'],
  },
  {
    name: 'Cardif (BNP Paribas)',
    keywords: ['Cardif', 'BNP Paribas Cardif'],
  },
  {
    name: 'Sogecap (Société Générale)',
    keywords: ['Sogecap', 'Société Générale Assurances', 'SG'],
  },
  { name: 'MACIF' },
  { name: 'MAIF' },
  { name: 'Apicil' },
  { name: 'SwissLife', keywords: ['Swiss Life'] },
  { name: 'AG2R La Mondiale', keywords: ['AG2R', 'La Mondiale'] },
]

function normalizeProviderSearch(value: string): string {
  return value.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().trim()
}

/**
 * Filters the curated French insurers list accent- and case-insensitively across canonical names
 * and search keywords. An empty query returns the full list so focusing the field makes every
 * insurer discoverable immediately.
 */
export function matchInsurerProviders(query: string): readonly ManualProviderOption[] {
  const needle = normalizeProviderSearch(query)
  if (!needle) return INSURER_PROVIDERS
  return INSURER_PROVIDERS.filter((provider) => {
    if (normalizeProviderSearch(provider.name).includes(needle)) return true
    return provider.keywords?.some((kw) => normalizeProviderSearch(kw).includes(needle)) ?? false
  })
}

/**
 * Logos derived from `Account.provider`, matched case-insensitively.
 *
 * Keys are the exact `provider` string the backend writes. For crypto exchanges that string is
 * `ExchangeType.name()` (`CryptoExchangeSyncService.resolveAccount`); for Amundi it is `AmundiSyncService.PROVIDER`, accent and all, for BoursoBank
 * `BoursoSyncService.PROVIDER`, for La Banque Postale `LbpSyncService.PROVIDER`, for Natixis
 * `NatixisSyncService.PROVIDER`; Trade Republic writes
 * its name inline in `TradeRepublicSyncService.upsertAccount`; both CORUM connectors (SCPI and
 * CORUM Life) write `ScpiProvider.CORUM.displayName()`, and Louve Invest writes
 * `ScpiProvider.LOUVE.displayName()`, and La Première Brique writes `providers::PREMIERE_BRIQUE`
 * (its symbol, from lapremierebrique.fr's header, in its brick red). `provider-logos.test.ts` pins
 * every literal so a rename on either side fails loudly instead of silently dropping the logo.
 */
export const PROVIDER_LOGOS: Record<string, string> = {
  'AMUNDI ÉPARGNE SALARIALE': '/providers/amundi.png',
  'LA BANQUE POSTALE': '/providers/la-banque-postale.svg',
  'TRADE REPUBLIC': '/providers/trade-republic.svg',
  'NATIXIS INTERÉPARGNE': '/providers/natixis-interepargne.svg',
  CORUM: '/providers/corum.svg',
  'LOUVE INVEST': '/providers/louve-invest.png',
  'LA PREMIÈRE BRIQUE': '/providers/la-premiere-brique.svg',
}

/**
 * App icons of banks, brokers and exchanges, by the words their name starts with: a regional bank
 * ("Banque Populaire Rives de Paris") takes its group's. Written without accents, in capitals.
 *
 * They fill the disc to its edge, on the brand's own colour, where the catalog's logos are
 * wordmarks of every shape: a known institution therefore shows its icon even when the connector
 * gave a logo.
 */
export const INSTITUTION_LOGOS: ReadonlyArray<readonly [name: string, path: string]> = [
  ['AXA BANQUE', '/institutions/axa-banque.png'],
  ['BANQUE POPULAIRE', '/institutions/banque-populaire.png'],
  ['BFORBANK', '/institutions/bforbank.png'],
  ['BINANCE', '/institutions/binance.png'],
  ['BITPANDA', '/institutions/bitpanda.png'],
  ['BITSTACK', '/institutions/bitstack.png'],
  ['BNP PARIBAS', '/institutions/bnp-paribas.png'],
  ['BOURSE DIRECT', '/institutions/bourse-direct.png'],
  ['BOURSOBANK', '/institutions/boursobank.png'],
  ['BOURSORAMA', '/institutions/boursobank.png'],
  ['CAISSE D EPARGNE', '/institutions/caisse-epargne.png'],
  ['CIC', '/institutions/cic.png'],
  ['COINBASE', '/institutions/coinbase.png'],
  ['CREDIT AGRICOLE', '/institutions/credit-agricole.png'],
  ['CREDIT MUTUEL', '/institutions/credit-mutuel.png'],
  ['DEBLOCK', '/institutions/deblock.png'],
  ['DEGIRO', '/institutions/degiro.png'],
  ['ETORO', '/institutions/etoro.png'],
  ['FINARY', '/institutions/finary.png'],
  ['FORTUNEO', '/institutions/fortuneo.png'],
  ['HELLO BANK', '/institutions/hello-bank.png'],
  ['IBKR', '/institutions/interactive-brokers.png'],
  ['INTERACTIVE BROKERS', '/institutions/interactive-brokers.png'],
  ['KRAKEN', '/institutions/kraken.png'],
  ['LCL', '/institutions/lcl.png'],
  ['LINXEA', '/institutions/linxea.png'],
  ['MERIA', '/institutions/meria.png'],
  ['MONABANQ', '/institutions/monabanq.png'],
  ['N26', '/institutions/n26.png'],
  ['OKX', '/institutions/okx.png'],
  ['REVOLUT', '/institutions/revolut.png'],
  ['SAXO', '/institutions/saxo.png'],
  ['SOCIETE GENERALE', '/institutions/societe-generale.png'],
  ['SWISSBORG', '/institutions/swissborg.png'],
  ['WISE', '/institutions/wise.png'],
  ['YOMONI', '/institutions/yomoni.png'],
]

/**
 * Logos for holdings no logo source knows, matched on the ticker's prefix.
 *
 * A CORUM Life fund line is a provider-only fund: it has no ISIN a market feed quotes, so the
 * backend stores no `logoUrl` for it and the holding would otherwise show its name's initials.
 * `CorumLifeWriter` mints its ticker as `CORUM-LIFE-<code>`, so the prefix identifies the
 * manager's own funds and the manager's mark stands in. A backend-resolved `logoUrl` always
 * wins over this map (see `HoldingLogo`).
 */
export const HOLDING_PREFIX_LOGOS: Record<string, string> = {
  'CORUM-LIFE-': '/providers/corum.svg',
  'NATIXIS-': '/providers/natixis-interepargne.svg',
  // `providers::PREMIERE_BRIQUE_LINE_PREFIX`: a loan's line (LPB-OPERATION-, LPB-RENTAL-, LPB-SUB-).
  'LPB-': '/providers/la-premiere-brique.svg',
}

/**
 * Bundled marks for common crypto assets, currencies and major European ETF tickers when the
 * backend does not return a `logoUrl` for them. Keys are the base ticker (before any exchange
 * suffix like `.PA` or `.AS`).
 */
export const HOLDING_TICKER_LOGOS: Record<string, string> = {
  BTC: '/holdings/btc.svg',
  'BTC-EUR': '/holdings/btc.svg',
  'BTC-USD': '/holdings/btc.svg',
  ETH: '/holdings/eth.svg',
  'ETH-EUR': '/holdings/eth.svg',
  'ETH-USD': '/holdings/eth.svg',
  SOL: '/holdings/sol.svg',
  'SOL-EUR': '/holdings/sol.svg',
  USDC: '/holdings/usdc.svg',
  USDT: '/holdings/usdt.svg',
  EUR: '/holdings/eur.svg',
  USD: '/holdings/usd.svg',
  GBP: '/holdings/gbp.svg',
  CHF: '/holdings/chf.svg',
  // iShares / BlackRock popular European ETFs
  WPEA: '/holdings/ishares.png',
  IWDA: '/holdings/ishares.png',
  SWDA: '/holdings/ishares.png',
  CSPX: '/holdings/ishares.png',
  SXR8: '/holdings/ishares.png',
  EUNL: '/holdings/ishares.png',
  EMIM: '/holdings/ishares.png',
  IGLN: '/holdings/ishares.png',
  // BNP Paribas Easy popular PEA ETFs
  ESE: '/institutions/bnp-paribas.png',
  ETZ: '/institutions/bnp-paribas.png',
  ECAR: '/institutions/bnp-paribas.png',
  EBBB: '/institutions/bnp-paribas.png',
  // Amundi popular PEA ETFs
  CW8: '/holdings/amundi.png',
  EWLD: '/holdings/amundi.png',
  DCAM: '/holdings/amundi.png',
  PAEEM: '/holdings/amundi.png',
  PANX: '/holdings/amundi.png',
  PUST: '/holdings/amundi.png',
  PE500: '/holdings/amundi.png',
  PCEU: '/holdings/amundi.png',
  // Vanguard popular European ETFs
  VWCE: '/holdings/vanguard.png',
  VUSA: '/holdings/vanguard.png',
  VWRP: '/holdings/vanguard.png',
  VHYL: '/holdings/vanguard.png',
}

const HOLDING_ISSUER_PATTERNS: Array<[RegExp, string]> = [
  [/\bishares\b|\bblackrock\b/i, '/holdings/ishares.png'],
  [/\bbnp\b/i, '/institutions/bnp-paribas.png'],
  [/\bamundi\b/i, '/holdings/amundi.png'],
  [/\bvanguard\b/i, '/holdings/vanguard.png'],
  [/\bbitcoin\b/i, '/holdings/btc.svg'],
  [/\bethereum\b/i, '/holdings/eth.svg'],
  [/\bsolana\b/i, '/holdings/sol.svg'],
]

/**
 * Logos an account points at explicitly, via `Account.logoKey`.
 *
 * The provider map above can't serve on-chain wallets: `WalletSyncService` writes the native
 * ticker into `provider` (BTC, SOL, ETH...), so there is no stable string to key on — and two
 * wallets with the same ticker still deserve different marks, since one may be a bare address
 * and the other a Ledger. That is a user's call, not a connector's, so the key is stored on the
 * account (`WalletSyncService.DEFAULT_LOGO_KEY` seeds `blockchain`, the form lets the user
 * change it) and resolved here. The backend treats the key as an opaque slug, so this map is
 * the only definition of which keys mean anything — an unknown one resolves to `null` and the
 * account falls back to its provider logo, then its color.
 */
export const LOGO_KEYS: Record<string, string> = {
  blockchain: '/wallets/blockchain.svg',
  ledger: '/institutions/ledger.png',
  'mt-pelerin': '/institutions/mt-pelerin.png',
  metamask: '/institutions/metamask.png',
  phantom: '/institutions/phantom.png',
  rabby: '/institutions/rabby.png',
  'trust-wallet': '/institutions/trust-wallet.png',
}

/** The keys offered for an on-chain wallet account, in the order the picker shows them. */
export const WALLET_LOGO_CHOICES = [
  { key: 'blockchain', labelKey: 'accounts.logoBlockchain' },
  { key: 'ledger', labelKey: 'accounts.logoLedger' },
  { key: 'mt-pelerin', labelKey: 'accounts.logoMtPelerin' },
  { key: 'metamask', labelKey: 'accounts.logoMetamask' },
  { key: 'phantom', labelKey: 'accounts.logoPhantom' },
  { key: 'rabby', labelKey: 'accounts.logoRabby' },
  { key: 'trust-wallet', labelKey: 'accounts.logoTrustWallet' },
] as const

/** The bundled logo for a provider, or `null` when none ships with the app. */
export function providerLogoUrl(provider: string | null | undefined): string | null {
  if (!provider) return null
  const exact = PROVIDER_LOGOS[provider.trim().toUpperCase()]
  if (exact) return exact
  const words = normalizeProviderSearch(provider).toUpperCase().replace(/[^A-Z0-9]+/g, ' ').trim()
  return INSTITUTION_LOGOS.find(([name]) => `${words} `.startsWith(`${name} `))?.[1] ?? null
}

/**
 * An account's logo: the key the member picked, the bundled mark of its provider or of the bank
 * behind a bridge, the connector's own logo, then the icon fetched for that bank.
 */
export function accountLogoUrl(
  account: Pick<Account, 'logoKey' | 'logoUrl' | 'provider' | 'institution'>,
  fetchedInstitutionLogo: string | null,
): string | null {
  return (
    logoKeyUrl(account.logoKey) ??
    providerLogoUrl(account.provider) ??
    providerLogoUrl(account.institution?.name) ??
    account.logoUrl ??
    fetchedInstitutionLogo
  )
}

/** How a logo sits in its disc: an app icon covers it, any other mark keeps a margin on white. */
export function logoFitClass(src: string): string {
  return src.startsWith('/institutions/') ? 'object-cover' : 'object-contain p-1'
}

/** The bundled logo an account explicitly points at, or `null` when it points at nothing known. */
export function logoKeyUrl(logoKey: string | null | undefined): string | null {
  if (!logoKey) return null
  return LOGO_KEYS[logoKey] ?? null
}

/** The bundled mark for a holding matched by prefix, known ticker, or issuer name, or `null`. */
export function bundledHoldingLogoUrl(
  ticker: string | null | undefined,
  name?: string | null,
): string | null {
  if (ticker) {
    const upper = ticker.toUpperCase().trim()
    for (const [prefix, url] of Object.entries(HOLDING_PREFIX_LOGOS)) {
      if (upper.startsWith(prefix)) return url
    }
    if (HOLDING_TICKER_LOGOS[upper]) return HOLDING_TICKER_LOGOS[upper]
    const base = upper.split('.')[0]
    if (base && HOLDING_TICKER_LOGOS[base]) return HOLDING_TICKER_LOGOS[base]
  }
  if (name) {
    for (const [pattern, url] of HOLDING_ISSUER_PATTERNS) {
      if (pattern.test(name)) return url
    }
  }
  return null
}
