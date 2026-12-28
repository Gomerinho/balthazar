// Written by `make types` from the Rust sources. Never edit it: change the Rust type.
// An absent value is an absent field (`field?: T`) unless the type says `T | null`.
// In a request, both mean the same.

export interface Accepted {
  restarting: boolean
  tables: number
  rows: number
}

/**
 * Safe projection of an access-key (mirrors backend `AccessKeyResponse`). The raw
 * secret and its hash are NEVER part of this shape — the secret is returned exactly
 * once, at creation, inside {@link AccessKeyCreated}.
 */
export interface AccessKeyResponse {
  id: number
  name: string
  keyPrefix: string
  scopes: string[]
  lastUsedAt?: string
  expiresAt?: string
  revokedAt?: string
  createdAt: string
}

export interface AccountExportExportRequest {
  accountIds?: number[] | null
  /**
   * Column and section headings, keyed by the backend's `LabelKey` in lowerCamelCase.
   *
   * The server carries no message bundle, so the localized wording travels with the request;
   * anything omitted falls back to that key's English default. See
   * `docs/decisions/2026-08-18-client-supplied-labels-for-xlsx-export.md`.
   */
  labels?: Record<string, unknown> | null
}

/** The AccountRequest body. */
export interface AccountRequest {
  name?: string | null
  type?: AccountType | null
  provider?: string | null
  currency?: string | null
  currentBalance?: number | null
  isManual?: boolean
  color?: string | null
  ticker?: string | null
  /** Omitted leaves the stored key untouched — the backend only overwrites it when set. */
  logoKey?: string | null
  /**
   * The bank picked in the account form, as the catalog's own id. Consumed server-side to
   * resolve the logo (never sent as a URL — see `docs/features/bank-logos.md`) and not stored.
   */
  institutionId?: string | null
  /**
   * ISO date. **Omitting it leaves the stored value alone** — the backend cannot tell an absent
   * field from a cleared one, and treating null as "clear" would let any client that predates
   * the field wipe it. The form can change the date but not blank it.
   */
  openedAt?: string | null
  /** The ISIN of the single fund the account holds: missing keeps it, blank clears it. */
  trackedIsin?: string | null
}

export interface AccountRow {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listCollapsed: boolean
  cardNature?: CardNature
}

export type AccountType = 'LEP' | 'LIVRET_A' | 'LDDS' | 'LIVRET_JEUNE' | 'PEL' | 'CEL' | 'PEA' | 'COMPTE_TITRES' | 'CRYPTO' | 'CHECKING' | 'SAVINGS' | 'REAL_ESTATE' | 'SCPI' | 'LOAN' | 'EMPLOYEE_SAVINGS' | 'ASSURANCE_VIE' | 'PER' | 'CREDIT_CARD' | 'PEER_LOAN' | 'CROWDFUNDING' | 'PRECIOUS_METALS' | 'BROKERAGE' | 'OTHER'

export interface AccountView {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listCollapsed: boolean
  cardNature?: CardNature
  contract?: ContractView
  institution?: InstitutionView
}

/** AccountContractResponse. */
export interface AccountsAccountContract {
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

export interface AccountsAccountContractResponse {
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

export interface AccountsAccountResponse {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  /** Key of a bundled frontend asset (`lib/provider-logos.ts`); null for accounts with no choice made. */
  logoKey?: string
  createdAt: string
  /**
   * When the member says the wrapper was opened — a PEA's fifth anniversary and an
   * assurance-vie's eighth turn on it. Distinct from `createdAt`, which dates the Picsou row.
   * Omitted by the API when never stated.
   */
  openedAt?: string
  realEstate?: RealEstateMetadataResponse
  debt?: DebtResponse
  savingsConfig?: SavingsConfigDto
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  /**
   * Set for Revolut pocket sub-accounts: the id of the parent Revolut wallet.
   * Null / absent for regular top-level accounts.
   */
  parentAccountId?: number
  /** Display-only visibility flag; hidden account still syncs normally. */
  hidden: boolean
  /** Member-defined position in the account list; null keeps natural order. Display-only. */
  listPosition?: number
  /** Collapsed in the account list only; still counted in every total, budget and chart. */
  listCollapsed: boolean
  /** Set only when the member owns less than all of it — the co-ownership badge signal. */
  sharePercent?: number
  /** Whether the viewer administers the account. Holding a share does not grant write access. */
  isOwner?: boolean
  /** Present only for a SCPI account. */
  scpi?: ScpiPositionResponse
  /** Cards only: immediate debit, deferred debit or credit. Absent when the bank does not say. */
  cardNature?: CardNature
  /** Insurer-reported contract figures (a synced assurance-vie); null when the provider reports none. */
  contract?: AccountsAccountContractResponse
  /**
   * The bank behind an account an aggregator (SimpleFIN) delivered. Absent when `provider`
   * already is the bank. `hasLogo` says only that a logo can be requested, never the domain.
   */
  institution?: AccountsInstitutionResponse
  trackedIsin?: string
  /** The ticker the tracked ISIN resolves to; filled in by the response builder when known. */
  trackedTicker?: string
  /**
   * True for a synced Caisse d'Epargne or Banque Populaire PER or assurance vie, derived from
   * sync provenance so the frontend does not rely on the user-editable provider label.
   */
  isInsurerContract?: boolean
  /**
   * True when the member can switch this synced Enable Banking cash-ledger account to manual
   * management (#560); omitted when false.
   */
  canTakeOver?: boolean
  /**
   * True for an account imported from a Trade Republic CSV file, which no session updates;
   * omitted when false.
   */
  isCsvImport?: boolean
  /** Share the edit rule without exposing the connector's external account ID. */
  providerLocked?: boolean
  /** The viewer pinned the account to their dashboard; omitted when false. */
  dashboardPinned?: boolean
}

export interface AccountsHistoryAccountPoint {
  total: number
  invested?: number
  pnl?: number
}

export interface AccountsHistoryNetWorthPoint {
  date: string
  total: number
  invested?: number
  pnl?: number
  accounts?: Record<number, AccountsHistoryAccountPoint>
}

/** InstitutionResponse. */
export interface AccountsInstitution {
  name: string
  hasLogo: boolean
}

export interface AccountsInstitutionResponse {
  name: string
  hasLogo: boolean
}

/** SavingsConfigDto. */
export interface AccountsSavingsConfig {
  product: string
  annualRate: number
  rateBasis: string
  taxRatePct?: number
  ceiling?: number
}

export interface ActivationRequest {
  password?: string | null
  acknowledgedWarning?: boolean
}

export type ActivityType = 'AUTO_CONFIRMED' | 'PRICE_CHANGE'

export type ActualAccountAction = 'SKIP' | 'MAP_EXISTING' | 'CREATE_NEW'

export interface ActualAccountContractResponse {
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

export type ActualCategoryAction = 'MAP_EXISTING' | 'CREATE_NEW' | 'UNCATEGORIZED'

export interface ActualCategoryMapping {
  sourceId?: string | null
  action?: ActualCategoryAction | null
  targetCategoryId?: number | null
  name?: string | null
}

export interface ActualCategoryPreview {
  sourceId: string
  name: string
  groupName?: string
  income: boolean
  transactionCount: number
}

export interface ActualCategoryResponse {
  id: number
  name: string
  kind: CategoryKind
  color: string
  icon?: string
  isDefault: boolean
  archived: boolean
  sortOrder: number
  parentId?: number
}

export interface ActualImportRequest {
  fileToken?: string | null
  currency?: string | null
  accountMappings?: (TransferActualAccountMapping | null)[] | null
  categoryMappings?: (ActualCategoryMapping | null)[] | null
  /** Confirms a plan's largeDeletion; the import is refused without it. */
  acknowledgeLargeDeletion?: boolean
}

export interface ActualTransactionPreview {
  sourceId: string
  accountSourceId: string
  date: string
  amount: number
  payee?: string
  notes?: string
  categorySourceId?: string
  kind: Kind
}

/** AddExchangeRequest. Its Debug never shows the credentials, nor do validation errors. */
export interface AddExchangeRequest {
  type?: ExchangeType | null
  apiKey?: string | null
  apiSecret?: string | null
  apiPassphrase?: string | null
  region?: string | null
}

/** PropertyValuationResponse.AdjustmentDto. */
export interface AdjustmentDto {
  code: string
  factor?: number
  sqm?: number
  amount?: number
}

export interface AdminRequest {
  username?: string | null
  password?: string | null
  displayName?: string | null
  avatarColor?: string | null
}

export interface AdminResponse {
  username: string
  displayName: string
}

export interface AiCallLogPage {
  items: AiCallLogResponse[]
  total: number
  totalTokens: number
}

export interface AiCallLogResponse {
  id: number
  createdAt: string
  memberId?: number
  transactionId?: number
  merchantLabel?: string
  batchId?: string
  provider: string
  model?: string
  prompt?: string
  response?: string
  /** Omitted from the JSON when the provider reported no usage (`non_null`). */
  promptTokens?: number
  completionTokens?: number
  totalTokens?: number
  latencyMs?: number
  status: string
  error?: string
  chosenSlug?: string
  confidence?: number
  applied: boolean
}

export type AiCategorizationMode = 'SUGGEST' | 'AUTO_HIGH_CONFIDENCE' | 'AUTO_ALL'

export interface AiCategorizationProgress {
  state: JobStateKind
  total: number
  processed: number
  applied: number
  suggested: number
  unresolved: number
}

export interface AiCategorizationStart {
  started: boolean
  job: AiCategorizationProgress
}

/** AiJobStatus: a snapshot of the member's job. */
export interface AiJobStatus {
  running: boolean
  total: number
  processed: number
  applied: number
  suggested: number
  done: boolean
  error?: string
}

export interface AiModelsResponse {
  ok: boolean
  message?: string
  models: string[]
}

/** Write body. apiKey omitted/empty = keep the existing stored key. */
export interface AiRequest {
  provider?: string | null
  model?: string | null
  baseUrl?: string | null
  apiKey?: string | null
  maxConcurrency?: number | null
}

export interface AiSettings {
  /** 'none' | 'anthropic' | 'openai' | 'gemini' | 'mistral' | 'openrouter' | 'ollama' | 'custom' */
  provider: string
  model: string
  baseUrl: string
  apiKeyPresent: boolean
  maxConcurrency: number
}

export interface AiTestResponse {
  ok: boolean
  message: string
}

/**
 * An observation about the portfolio's shape that holds whatever the member's targets say.
 *
 * The score measures conformity to self-chosen targets, so it cannot question the targets. These
 * come from the portfolio alone and cannot be silenced by editing one.
 */
export interface Alert {
  code: string
  label?: string
  valueEur: number
  percent: number
}

export interface AllocationContribution {
  accountId: number
  accountName: string
  assetClass: AssetClass
  color: string
  amount: number
}

/** The mix at one horizon, under the reference scenario, beside the member's own targets. */
export interface AllocationPoint {
  date: string
  tiers: TierShare[]
}

export interface AllocationResponse {
  period: CashflowPeriod
  from: string
  to: string
  totalStock: number
  stock: AllocationStock[]
  totalContributions: number
  contributions: AllocationContribution[]
}

export interface AllocationStock {
  assetClass: AssetClass
  amount: number
  percent: number
}

export interface AllocationTargetsRequest {
  monthlyEssentialExpenses?: number | null
  safetyNetMonths?: number | null
  realEstatePct?: number | null
  equityPct?: number | null
  cryptoPct?: number | null
  alternativePct?: number | null
}

export interface AllocationTargetsResponse {
  monthlyEssentialExpenses?: number
  safetyNetMonths: number
  realEstatePct: number
  equityPct: number
  cryptoPct: number
  alternativePct: number
}

export interface AmexWebviewCancelResponse {
  cancelled: boolean
}

/** The optional body of the start request. */
export interface AmexWebviewStartRequest {
  viewport?: Viewport | null
}

export interface AmexWebviewStartResponse {
  processId: string
  status: string
  /**
   * True when the login runs in the sidecar's browser, which the client views over the
   * WebSocket.
   */
  remoteView?: boolean
}

export interface AmexWebviewStatusResponse {
  status: string
  errorCode?: SidecarErrorCode
  session?: WebSessionStatusResponse
}

/** `code` is absent for an app push: there is nothing to type, so it is checked only when present. */
export interface AmundiCompleteRequest {
  processId?: string | null
  code?: string | null
}

export interface AmundiInitiateRequest {
  login?: string | null
  password?: string | null
}

/** A @RequestBody JsonNode: any JSON, checked by hand by the controller. */
export type AnyBody = unknown

export interface ArchiveExportRequest {
  passphrase?: string | null
  /** Omitted when a `reauth_proof` cookie, authorizes the export. */
  reAuth?: ReAuth | null
}

export type AssetClass = 'CURRENT' | 'SAVINGS' | 'INVESTMENT' | 'OTHER'

export interface AuthLoginRequest {
  username?: string | null
  password?: string | null
  rememberMe?: boolean
}

/**
 * The login and password the member lets Picsou store; never printed, never returned. Both values
 * are cleared from memory, in a refused body too; the raw body they came in is not
 * (docs/features/amex-sidecar.md).
 */
export interface AutoReconnectRequest {
  login?: string | null
  password?: string | null
}

export type AutoSyncStatus = 'OK' | 'NEEDS_MAPPING' | 'TOTP_REQUIRED' | 'NOT_CONNECTED'

/** One position's unclassified contribution on a single diversification axis. */
export interface AxisUnclassifiedItem {
  ticker: string
  isin?: string
  name?: string
  accountId?: number
  accountName?: string
  totalValueEur: number
  unclassifiedValueEur: number
  unclassifiedPercent: number
  reason: UnclassifiedReason
}

export type Basis = 'HISTORY_CADENCE' | 'ANNOUNCED' | 'SCPI_DECLARED'

export interface BnpInitiateResponse {
  processId: string
  keypad: Keypad
  /** Lifetime of the keypad step, not of the second-factor wait. */
  expiresInSeconds: number
}

/** `CODE_REQUIRED`: an SMS code is typed in Picsou. `APPROVAL_PENDING`: approve in the bank's app. */
export interface BnpKeypadResponse {
  processId: string
  status: string
}

/** BnpSyncService.SessionStatusResponse. */
export interface BnpSessionStatusResponse {
  isActive: boolean
  syncStatus: SidecarSyncStatus
  lastSyncStartedAt?: string
  lastSyncCompletedAt?: string
  lastSuccessfulSyncAt?: string
  lastSyncError?: SidecarErrorCode
  unsupported: BnpUnsupportedProduct[]
  unsupportedCount: number
}

/** A product the sidecar saw but does not import: family code only, never the account id. */
export interface BnpUnsupportedProduct {
  externalId: string
  familyCode: string
}

export interface BourseDirectCompleteRequest {
  processId?: string | null
  code?: string | null
}

export interface BourseDirectInitiateRequest {
  login?: string | null
  password?: string | null
}

/** No code: the app push is the only second factor this connector drives. */
export interface BoursoCompleteRequest {
  processId?: string | null
}

export interface BoursoHealthResponse {
  ok: boolean
  url: string
  hint?: string
}

export interface BoursoInitiateRequest {
  customerId?: string | null
  password?: string | null
}

export interface BoursoStatusResponse extends WebSessionStatusResponse {
  skipped: SkippedView[]
}

/** The pending login to show: the bank's keypad, to be clicked by the user, and its lifetime. */
export interface BpceInitiateResponse {
  processId: string
  keypad: KeypadView
  /** Lifetime of the keypad step (90 s), not of the Sécur'Pass wait. */
  expiresInSeconds: number
}

/** SessionStatusResponse of the BPCE banks. */
export interface BpceStatusResponse {
  isActive: boolean
  syncStatus: SidecarSyncStatus
  lastSyncStartedAt?: string
  lastSyncCompletedAt?: string
  lastSuccessfulSyncAt?: string
  lastSyncError?: SidecarErrorCode
  unsupported: UnsupportedContract[]
  /** An identifier is remembered: a reconnect can send a blank one. Never the value itself. */
  remembered: boolean
  unsupportedCount: number
}

export interface Breakdown {
  score: number
  effectiveCount: number
  targetCount: number
  basis: string
  /**
   * What this axis alone could place. Not the same as the other axis's: a share often has a
   * known sector and no domicile, and a fund may disclose its countries far more completely than
   * its sectors. The top-level coveragePercent reports the more generous of the two.
   */
  classifiedValueEur: number
  unclassifiedValueEur: number
  coveragePercent: number
  slices: Slice[]
  unclassified: AxisUnclassifiedItem[]
}

export interface BricksCompleteRequest {
  processId?: string | null
  code?: string | null
}

export interface BricksInitiateRequest {
  email?: string | null
  password?: string | null
}

export interface BudgetDashboard {
  cashflow: CashflowResponse
  topCategories: CategorySpend[]
  upcomingSubscriptions: RecurringOccurrenceResponse[]
}

export interface BudgetRequest {
  categoryId?: number | null
  monthlyLimit?: number | null
}

/** A monthly envelope with its current-cycle progress (computed on read). */
export interface BudgetResponse {
  id: number
  categoryId: number
  categoryName: string
  categoryKind: CategoryKind
  categoryColor: string
  categoryIcon?: string
  monthlyLimit: number
  spent: number
  remaining: number
  percent: number
  overBudget: boolean
  /** True when the category is a parent — `spent` then covers its whole subtree. */
  rollup: boolean
  cycleStart: string
  cycleEnd: string
}

/** BudgetSettingsRequest. Primitive fields read a missing or null value as 0 / false. */
export interface BudgetSettingsRequest {
  cycleStartDay?: number | null
  logoFetchEnabled?: boolean | null
  aiMode?: AiCategorizationMode | null
  aiConfidenceThreshold?: number | null
}

export interface BudgetSettingsResponse {
  cycleStartDay: number
  logoFetchEnabled: boolean
  /** Whether an AI provider is configured, so "categorize with AI" can do something. */
  aiAvailable: boolean
  /** How an AI suggestion is applied: suggest-only / auto on high confidence / auto-all. */
  aiMode: AiCategorizationMode
  /** Sensitivity gate (0–100) for AUTO_HIGH_CONFIDENCE. */
  aiConfidenceThreshold: number
  currentCycleStart: string
  currentCycleEnd: string
}

/** DividendCadence: (months, min gap days, max gap days), fastest first. */
export type Cadence = 'MONTHLY' | 'QUARTERLY' | 'SEMI_ANNUAL' | 'ANNUAL'

export interface CallEntry {
  timestamp: string
  method: string
  url: string
  requestBody: string
  responseStatus: number
  responseBody: string
}

export type CardNature = 'IMMEDIATE_DEBIT' | 'DEFERRED_DEBIT' | 'CREDIT'

export interface CashflowBucket {
  start: string
  end: string
  label: string
  income: number
  /** positive magnitude */
  expense: number
  net: number
}

export interface CashflowFlowResponse {
  period: CashflowPeriod
  from: string
  to: string
  income: number
  /** positive magnitude */
  expense: number
  net: number
  /** net moved into savings/investment accounts (sum of positive per-account nets) */
  saved: number
  /** net taken out of savings/investment accounts (sum of negative per-account nets, positive magnitude) */
  withdrawn: number
  /** net sent to accounts not linked in Picsou (>= 0, mutually exclusive with transferredIn) */
  transferredOut: number
  /** net received from accounts not linked in Picsou (>= 0) */
  transferredIn: number
  nodes: FlowNode[]
  links: FlowLink[]
}

/** CashflowPeriod: the current cycle, or the calendar year to date. */
export type CashflowPeriod = 'CYCLE' | 'YTD'

export interface CashflowResponse {
  period: CashflowPeriod
  from: string
  to: string
  income: number
  /** positive magnitude */
  expense: number
  net: number
  series: CashflowBucket[]
}

export interface CategoriesCategoryResponse {
  id: number
  name: string
  kind: CategoryKind
  color: string
  icon?: string
  isDefault: boolean
  archived: boolean
  sortOrder: number
  /** Parent category id, or null for a top-level category (one level of nesting only). */
  parentId?: number
}

export interface CategorizationRuleRequest {
  matchType?: RuleMatchType | null
  pattern?: string | null
  categoryId?: number | null
  priority?: number | null
}

export interface CategorizationRuleResponse {
  id: number
  matchType: RuleMatchType
  pattern: string
  categoryId: number
  categoryName: string
  priority: number
  source: RuleSource
}

/** Assign a category to a transaction, optionally learning a rule from it. */
export interface CategorizeRequest {
  /**
   * Left out: refused, as it always was. `null`: the operation goes back to the ones to
   * categorize, which is how a client undoes a categorization. A number: that category.
   */
  categoryId?: number | null
  createRule?: boolean
  /** Explicit rule pattern from RuleDialog (KEYWORDS_ALL/KEYWORDS_ANY). When set, ruleMatchType must also be set. */
  rulePattern?: string | null
  /** Match type for the explicit rule pattern. */
  ruleMatchType?: RuleMatchType | null
  /** Cherry-pick: if non-empty, retro-apply the rule only to these transaction ids. */
  applyToTransactionIds?: (number | null)[] | null
}

export type CategoryKind = 'INCOME' | 'EXPENSE' | 'TRANSFER'

export interface CategoryRequest {
  name?: string | null
  kind?: CategoryKind | null
  color?: string | null
  icon?: string | null
  sortOrder?: number | null
  /** Attach as a sub-category of this parent (must share kind, be a root). null/omit = top-level. */
  parentId?: number | null
}

/**
 * One row of the ranked expense breakdown. `categoryId`/`slug`/`name` null = uncategorized.
 * Rows are always leaf-scoped (no double-counting); `parent*` lets the client group a subtree.
 * `parentId` null = a root category or the uncategorized bucket.
 */
export interface CategorySpend {
  categoryId?: number
  slug?: string
  name?: string
  color?: string
  icon?: string
  /** positive magnitude */
  amount: number
  count: number
  /** fraction of totalExpense, 0..1 (4 decimals) */
  share: number
  parentId?: number
  parentName?: string
  parentColor?: string
}

/** com.picsou.model.Chain, in declaration order (Jackson binds an index to it). */
export type Chain = 'SOLANA' | 'EVM' | 'BITCOIN'

export interface ChangePasswordRequest {
  currentPassword?: string | null
  newPassword?: string | null
}

export interface ChangeUsernameRequest {
  newUsername?: string | null
}

export interface CheckTotpResponse {
  totpRequired: boolean
}

/** Per-child rollup shown above the transaction list when drilling a parent. `total` signed. */
export interface ChildSpend {
  categoryId: number
  name: string
  color: string
  icon?: string
  /** signed sum */
  total: number
  count: number
}

/** `code` is the SMS code; a mobile confirmation has none, so it is only checked when present. */
export interface CicCompleteRequest {
  processId?: string | null
  code?: string | null
}

export interface CicInitiateRequest {
  login?: string | null
  password?: string | null
  bank?: string | null
}

/**
 * CicSyncService.SessionStatusResponse: the shared status plus whether stored credentials can
 * log in again.
 */
export interface CicStatusResponse {
  isActive: boolean
  syncStatus: SidecarSyncStatus
  lastSyncStartedAt?: string
  lastSyncCompletedAt?: string
  lastSuccessfulSyncAt?: string
  lastSyncError?: SidecarErrorCode
  canReconnect: boolean
}

export interface ClosedLot {
  ticker: string
  name?: string
  date: string
  quantity: number
  avgCost: number
  proceeds: number
  realized: number
}

export interface CmesCompleteRequest {
  processId?: string | null
  code?: string | null
}

export interface CmesInitiateRequest {
  login?: string | null
  password?: string | null
}

export interface CodeRequest {
  code?: string | null
}

export interface ColumnMapping {
  date?: number
  side?: number
  tickerOrIsin?: number
  name?: number
  quantity?: number
  unitPrice?: number
  fees?: number
  currency?: number
  amount?: number
  description?: number
  debit?: number
  credit?: number
}

export interface CompleteResponse {
  connected: boolean
}

export interface Computed {
  principalRemaining: number
  interestAccrued: number
  interestReceived: number
  principalPaid: number
  writtenOff: number
  splits: PaymentSplit[]
}

export interface ConfirmSyncRequest {
  selectedExternalIds?: (string | null)[] | null
  voluntary?: boolean | null
}

/**
 * An OAuth2-connected remote-MCP client (e.g. claude.ai) the current user has approved via the
 * `/consent` screen. Mirrors backend `ConnectedAppResponse` — camelCase, unlike the OAuth2
 * `consent-info` endpoint (see `features/oauthConsent/api.ts`), because this one is a regular
 * first-party `/api/**` resource, not part of the OAuth2 wire vocabulary.
 */
export interface ConnectedApp {
  id: string
  clientName: string
  scopes: string[]
  issuedAt?: string
  /** The JDBC schema keeps no last-use time; the field stays for the frontend contract. */
  lastUsedAt?: string
}

export interface ConsentInfoQuery {
  client_id?: string | null
  scope?: string | null
  state?: string | null
}

/**
 * Backend response shape for `GET /api/oauth2/consent-info` (see
 * `com.picsou.dto.ConsentInfoResponse`). This one endpoint is snake_case — it mirrors the OAuth2
 * wire vocabulary (`client_id`, `scope`, `state`) rather than the rest of Picsou's camelCase API —
 * so it is mapped to a camelCase shape below before anything else in the app touches it.
 */
export interface ConsentInfoResponse {
  client_name: string
  requested_scopes: string[]
  state?: string
}

/**
 * What the insurer reports about a life-insurance contract as a whole. Each field is null when
 * the provider does not report it. `netInvestedEur` is the contract's cost basis: the gain is
 * the balance minus it, never a sum over the fund lines (see `docs/features/corum-life.md`).
 */
export interface Contract {
  /** Gross payments, entry fees included. */
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

export interface ContractView {
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

/** ContributionInfo and ContributionBreakdownResponse: the same two fields. */
export interface ContributionInfo {
  memberName: string
  amount: number
}

/** One holding's share of one slice — why "France" is 8.4 %. */
export interface Contributor {
  /** Null on the folded tail of small contributors, rendered as "and N others". */
  ticker?: string
  valueEur: number
  sharePercent: number
}

/** iss is required: Louve advertises RFC 9207, so a callback without it is refused. */
export interface ControllerCompleteRequest {
  code?: string | null
  state?: string | null
  iss?: string | null
}

export interface CorsReloaded {
  allowedOrigins: string[]
}

/**
 * \`login\` is a CORUM client id, not an e-mail address; \`remember\` (false when absent) stores
 * the credentials for the unattended re-login.
 */
export interface CorumAuthenticateRequest {
  login?: string | null
  password?: string | null
  remember?: boolean
}

/** CorumSyncService.SessionStatusResponse: never the credentials, only whether they are stored. */
export interface CorumStatusResponse {
  isActive: boolean
  syncStatus: SidecarSyncStatus
  lastSyncStartedAt?: string
  lastSyncCompletedAt?: string
  lastSuccessfulSyncAt?: string
  lastSyncError?: SidecarErrorCode
  /** CORUM Life contracts the last successful sync left unwritten (AMBIGUOUS). */
  lifeAmbiguousCount: number
  credentialsRemembered: boolean
}

/** Body for `POST /access-keys` (mirrors backend `AccessKeyCreateRequest`). */
export interface CreateRequest {
  name?: string | null
  scopes?: string[] | null
  /** ISO-8601 instant; omit / null for a key that never expires. Must be in the future. */
  expiresAt?: string | null
}

/** Returned once at creation: the one-time plaintext `secret` plus the persisted metadata. */
export interface CreatedResponse {
  secret: string
  key: AccessKeyResponse
}

export interface Credentials {
  username: string
  password: string
}

/** A loan with what it has paid so far. */
export interface CrowdfundingLoansLoanSummary {
  id: number
  provider: LoanProvider
  product: LoanProduct
  /** `ONGOING`, `LATE` or `FINISHED`: the import's judgement (`repaid`, `late`), in one field. */
  state: LoanState
  /**
   * The ticker of the account's line for this loan while capital is still owed (the line's key,
   * whatever the last import read): a loan is in the account's positions when its ticker is
   * among the account's holdings.
   */
  ticker?: string
  name: string
  /** The platform's word for the loan, when it gives one. */
  status?: string
  ratePercent?: number
  collectedOn?: string
  maturityOn?: string
  investedEur: number
  capitalRepaidEur: number
  /** Invested minus repaid; 0 once the loan is repaid. */
  remainingEur: number
  /**
   * What the paid instalments paid on top of the capital: interest, bonus and late-payment
   * penalty, which all count as interest.
   */
  interestEur: number
  /** The bonus and penalty already in `interest_eur`, for the detail. */
  bonusEur: number
  penaltyEur: number
  /** The gain: `interest_eur`. */
  gainEur: number
  /** Gain ÷ invested, in percent; absent when nothing was invested. */
  gainPercent?: number
  /** For a repaid loan only: repaid + interest (bonus and penalty included) − invested. */
  realizedEur?: number
  repaid: boolean
  /** As the last import judged it (`premiere_brique::loans::is_late`). */
  late: boolean
  /**
   * For a late loan: its oldest overdue instalment's due date, or, with none (only zero
   * instalments past due), its first instalment in extension. Absent when it is not late.
   */
  lateSince?: string
  /** How many instalments are overdue (0 unless the loan is late). */
  overdueCount: number
  nextDueOn?: string
  lastSyncedAt: string
  /**
   * The loan's details are older than the account's last import: the loan was not in that
   * export, or the import could not read the loans' details. Its line, if any, is still the
   * account's (`ticker`): show it with its date, do not drop it.
   */
  stale: boolean
}

export interface CryptoKeyResponse {
  existed: boolean
  path: string
}

export interface CsvImportImportRequest {
  fileToken?: string | null
  mapping?: ColumnMapping | null
  dialect?: DialectDto | null
  hasHeaderRow?: boolean
  feesIncludedInAmount?: boolean
  sideValueMap?: Record<string, unknown> | null
  invertSign?: boolean
}

/** `non_eur`: rows the export states in a currency other than EUR, left out. */
export interface CsvImportResult {
  inserted: number
  skipped: number
  nonEur: number
}

export interface CurvePoint {
  date: string
  actual: number
  /** Null when the loan has no plan. */
  scheduled?: number
}

export interface DashboardResponse {
  totalNetWorth: number
  totalLiabilities: number
  totalMonthlyPayment?: number
  netWorthHistory: AccountsHistoryNetWorthPoint[]
  /** The allocation donut: investments and cash, never a receivable. */
  distribution: DistributionItem[]
  /** Every asset, receivables included: the wealth modes and history build on it. */
  assets: DistributionItem[]
  liabilities: LiabilityEntry[]
  goalSummaries: unknown[]
}

export interface DebtRequest {
  linkedAccountId?: number | null
  borrowedAmount?: number | null
  interestRate?: number | null
  monthlyPayment?: number | null
  lenderName?: string | null
  startDate?: string | null
  endDate?: string | null
  insuranceMonthly?: number | null
  fileFees?: number | null
}

export interface DebtResponse {
  linkedAccountId?: number
  linkedAccountName?: string
  borrowedAmount: number
  interestRate?: number
  monthlyPayment?: number
  lenderName?: string
  startDate?: string
  endDate?: string
  insuranceMonthly?: number
  fileFees?: number
}

export interface DegiroAuthInitResponse {
  processId?: string
  totpRequired: boolean
}

export interface DegiroCompleteRequest {
  processId?: string | null
  code?: string | null
}

export interface DegiroInitiateRequest {
  username?: string | null
  password?: string | null
}

export interface DegiroSessionStatusResponse {
  isActive: boolean
  /** `null` when no session has ever been stored for this member. */
  status?: string
  lastSyncedAt?: string
}

export interface DeletedAccountResponse {
  id: number
  name: string
  type: AccountType
  provider?: string
  institutionName?: string
  currency: string
  currentBalance: number
  isManual: boolean
  deletedAt: string
}

/**
 * What deleting an account costs beyond the account itself. `connectionLabel` names the
 * connection that goes with it — null when nothing else is removed.
 */
export interface DeletionImpact {
  removesConnection: boolean
  connectionLabel?: string
}

export interface DialectDto {
  delimiter?: string
  decimal?: string
  dateFormat?: string
}

export interface DisableRequest {
  currentPassword?: string | null
  code?: string | null
  isRecoveryCode?: boolean | null
}

/** DiscoveredRevolutAccount: one harvested wallet, pocket or vault offered for selection. */
export interface DiscoveredRevolutAccount {
  externalId: string
  name: string
  type: string
  currency: string
  balance: number
  parentExternalId?: string
  alreadyImported: boolean
  transactionCount: number
}

/**
 * The body of PUT /members/{id}, a Map<String, String>: Jackson turns a scalar into its text
 * and refuses an object or an array.
 */
export type DisplayNameBody = Record<string, unknown>

export interface DisplayOrderRequest {
  accountIds?: (number | null)[] | null
}

export interface DisplayRequest {
  collapsed?: boolean
}

export interface DistributionItem {
  accountId: number
  name: string
  color: string
  balanceEur: number
  /** A Java double, rounded to two places with Math.round. */
  percentage: number
  accountType: AccountType
  hasHoldings: boolean
}

export interface DiversificationResponse {
  totalValueEur: number
  classifiedValueEur: number
  unclassifiedValueEur: number
  coveragePercent: number
  unclassified: UnclassifiedLine[]
  sectors: Breakdown
  countries: Breakdown
  securities: SecurityInfo[]
}

export interface EnableBankingConfigRequest {
  applicationId?: string | null
  redirectUri?: string | null
}

/** SyncService.InitiateResponse. */
export interface EnableBankingInitiateResponse {
  requisitionId?: string
  authLink: string
}

/**
 * The user-editable credential fields (the PUT body). The Key ID is derived
 * server-side from the Application ID (they are the same value in EB).
 */
export interface EnableBankingRequest {
  applicationId?: string | null
  redirectUri?: string | null
}

export interface EnableBankingView {
  applicationId: string
  redirectUri: string
  privateKeyPresent: boolean
}

export interface EnrollInitResponse {
  qrCodeDataUri: string
  secret: string
}

export interface EssentialExpenseEstimateResponse {
  estimate?: number
  monthsObserved: number
  excludedTransferCount: number
}

/** EtfComposition. */
export interface EtfComposition {
  companies: WeightedSlice[]
  countries: WeightedSlice[]
  sectors: WeightedSlice[]
  source?: string
  asOf?: string
  facts?: FundFacts
}

/** CryptoExchangeSyncService.ExchangeStatusResponse. */
export interface ExchangeStatusResponse {
  id: number
  exchangeType: string
  status: string
  lastSyncedAt?: string
  region?: string
}

/** ExchangeType, stored and serialized by name. */
export type ExchangeType = 'BINANCE' | 'KRAKEN' | 'MERIA' | 'OKX'

/** ExchangePositionResponse: one line of an exchange account's per-product breakdown. */
export interface ExchangesExchangePositionResponse {
  product: string
  ticker: string
  logoUrl?: string
  quantity: number
  principal?: number
  interest?: number
  averageBuyIn?: number
  currentPriceEur?: number
  currentValueEur?: number
  costBasisEur?: number
  pnlEur?: number
  pnlPercent?: number
  priceAsOf?: string
  priceStale: boolean
}

export interface ExchangesSeamsAccountResponse {
  id: number
  name: string
  type: string
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  savingsConfig?: SeamsSavingsConfig
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listCollapsed: boolean
  cardNature?: CardNature
  contract?: Contract
  institution?: SeamsInstitution
}

export interface ExecuteRequest {
  syncToken?: string | null
  mappings?: FinaryAccountMapping[] | null
}

/**
 * AccountResponse.from(account, account.getCurrentBalance()): the fields an entity carries,
 * the EUR balance left unconverted, every enrichment (debt, savings, viewer share) absent.
 */
export interface ExistingAccount {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listCollapsed: boolean
  cardNature?: CardNature
  contract?: ImportContractResponse
  institution?: HomebankImportInstitutionResponse
}

/** CategoryResponse.from. */
export interface ExistingCategory {
  id: number
  name: string
  kind: CategoryKind
  color: string
  icon?: string
  isDefault: boolean
  archived: boolean
  sortOrder: number
  parentId?: number
}

/** PropertyValuationResponse.failed. */
export interface FailedValuation {
  status: string
  mode: ValuationMode
  appliedToBalance: boolean
  adjustments: unknown[]
}

export interface FamilyDashboardResponse {
  sharedAccounts: SharedAccountInfo[]
  sharedGoals: SharedGoalInfo[]
  totalSharedNetWorth: number
}

export interface FamilyMemberRequest {
  displayName?: string | null
  avatarColor?: string | null
}

export interface FamilyMemberResponse {
  id: number
  displayName: string
  avatarColor: string
  managed: boolean
  hasLogin: boolean
  activated: boolean
  loginName?: string
  mfaEnabled: boolean
  hasPassword: boolean
  ssoLinked: boolean
}

export interface FinaryAccountContractResponse {
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

export interface FinaryAccountMapping {
  finaryId?: string
  finaryName?: string
  finaryCategory?: string
  action?: FinaryMappingAction
  targetAccountId?: number
  newAccount?: FinaryNewAccountDetails
}

export interface FinaryAccountPreview {
  finaryId?: string
  finaryName?: string
  finaryInstitution?: string
  finaryCategory: string
  suggestedType: AccountType
  currentBalance: FinaryJavaDouble
  nativeCurrency: string
  transactionCount: number
}

/**
 * AccountResponse.from(account, account.currentBalance): the plain projection the preview
 * lists as mapping targets, with no viewer, real-estate, debt or savings overlay.
 */
export interface FinaryAccountResponse {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listCollapsed: boolean
  cardNature?: CardNature
  contract?: FinaryAccountContractResponse
  institution?: FinaryInstitutionResponse
}

/** FinaryAutoSyncResponse; MemberSyncService maps the status. */
export interface FinaryAutoSyncResponse {
  status: AutoSyncStatus
  accountsSynced: number
  newAccountCount: number
}

export interface FinaryConnectionStatusResponse {
  connected: boolean
  sessionId?: number
  status?: string
  lastSyncedAt?: string
  maskedEmail?: string
}

export interface FinaryContractResponse {
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

export interface FinaryImportRequest {
  mappings?: TransferFinaryAccountMapping[] | null
  fileToken?: string | null
}

export interface FinaryImportResultResponse {
  accountsCreated: number
  accountsMapped: number
  accountsSkipped: number
  snapshotsCreated: number
  transactionsImported: number
  importedAccounts: FinaryImportedAccountSummary[]
}

export interface FinaryImportedAccountSummary {
  id: number
  name: string
  type: AccountType
  currentBalance: FinaryJavaDouble
  color: string
}

export interface FinaryInstitutionResponse {
  name: string
  hasLogo: boolean
}

export type FinaryJavaDouble = number

export interface FinaryLoginRequest {
  email?: string | null
  password?: string | null
}

export type FinaryMappingAction = 'SKIP' | 'MAP_EXISTING' | 'CREATE_NEW'

export interface FinaryNewAccountDetails {
  name?: string
  type?: AccountType
  provider?: string
  currency?: string
  color?: string
}

export interface FinaryPreviewResponse {
  accounts: FinaryAccountPreview[]
  existingPicsouAccounts: FinaryAccountResponse[]
  totalTransactionCount: number
  fileToken: string
  autoMapped: boolean
  suggestedMappings: FinaryAccountMapping[]
}

/** A weighted edge: indices into the response's `nodes` array. */
export interface FlowLink {
  source: number
  target: number
  value: number
}

/**
 * One node in the income→budget→expense Sankey. `key` is `cat:<id>` for a real category,
 * `acct:<id>` for a savings/investment account, sink or withdrawal source (carries the account's name/colour), or a
 * `__…__` sentinel for a synthetic node (hub, "other income", unspent, shortfall,
 * uncategorized, rolled-up tail). Synthetic nodes carry `label`/`color` null and are
 * labelled/coloured on the frontend.
 */
export interface FlowNode {
  key: string
  label?: string
  color?: string
  type: NodeType
  /** Only on account (`SAVINGS`/`WITHDRAWAL`) nodes: SAVINGS or INVESTMENT; the UI prefixes the name with it. */
  assetClass?: AssetClass
}

export interface FortuneoCompleteRequest {
  processId?: string | null
  code?: string | null
}

export interface FortuneoInitiateRequest {
  login?: string | null
  password?: string | null
}

/** FundFacts: what a fund costs and how it behaves. */
export interface FundFacts {
  terPercent?: number
  distributionPolicy?: string
  replication?: string
  domicileCountryKey?: string
  source?: string
}

/** GeocodingController.GeocodeSuggestion. */
export interface GeocodeSuggestion {
  label: string
  score?: number
  postcode?: string
  city?: string
  inseeCode?: string
  latitude?: number
  longitude?: number
}

export interface GoalAllocationRequest {
  ticker?: string | null
  monthlyAmount?: number | null
}

/** One line of a recurring plan's monthly split. */
export interface GoalAllocationResponse {
  ticker: string
  /** The holding's name in the funded account; the ticker is what identifies the line. */
  name?: string
  monthlyAmount: number
}

export interface GoalMonthEntryResponse {
  yearMonth: string
  objective: number
  actual?: number
  manualActual?: number
  override?: number
  effective?: number
}

/**
 * One goal's state; the target figures are absent for a RECURRING_INVESTMENT, which reports
 * monthsLeft 0 and isOnTrack true. allocations is always a list.
 */
export interface GoalProgressResponse {
  id: number
  name: string
  type: GoalType
  /**
   * The target machinery. All null for a RECURRING_INVESTMENT — discriminate on `type`, which is
   * always present, rather than on which of these happens to be missing.
   */
  targetAmount?: number
  deadline?: string
  createdAt: string
  historyStartMonth?: string
  /** AccountResponse JSON, from the AccountResponses seam. */
  accounts: unknown[]
  currentTotal: number
  percentComplete?: number
  /**
   * Primitives on the backend, so they cannot be dropped from the JSON: a recurring plan reports
   * 0 and true. Meaningless for it — never render them without checking `type` first.
   */
  monthsLeft: number
  monthlyNeeded?: number
  avgMonthlyContribution?: number
  isOnTrack: boolean
  surplus?: number
  /** RECURRING_INVESTMENT only. */
  monthlyAmount?: number
  expectedReturn?: number
  startDate?: string
  endDate?: string
  /**
   * Where the monthly amount goes. **Always an array** — empty for a savings target and for a
   * plan nobody has detailed, never omitted. The backend sends `[]` on purpose here, against its
   * own `non_null` rule, precisely so this can be mapped over without a guard.
   */
  allocations: GoalAllocationResponse[]
}

/** One request shape for both kinds of goal; a missing type means SAVINGS_TARGET. */
export interface GoalRequest {
  name?: string | null
  type?: GoalType | null
  targetAmount?: number | null
  deadline?: string | null
  monthlyAmount?: number | null
  expectedReturn?: number | null
  startDate?: string | null
  endDate?: string | null
  /** Only tickers the funded account already holds; the backend answers 400 for any other. */
  allocations?: GoalAllocationRequest[] | null
  accountIds?: number[] | null
}

export type GoalType = 'SAVINGS_TARGET' | 'RECURRING_INVESTMENT'

export interface HandlersCompleteRequest {
  code?: string | null
  state?: string | null
}

export interface HandlersInitiateRequest {
  institutionId?: string | null
  institutionName?: string | null
}

export interface HoldingClassificationRequest {
  wealthTier?: WealthTier | null
  sectorKey?: string | null
  countryKey?: string | null
}

/** HoldingClassificationResponse: all three null means no override is in force. */
export interface HoldingClassificationResponse {
  ticker: string
  wealthTier?: WealthTier
  sectorKey?: string
  countryKey?: string
}

/** HoldingClassificationView: the override in force and, apart, what the providers inferred. */
export interface HoldingClassificationView {
  ticker: string
  wealthTier?: WealthTier
  sectorKey?: string
  countryKey?: string
  inferredSectorKey?: string
  inferredCountryKey?: string
  /**
   * The instrument whose price the line follows, when the inferred sector is its profile's
   * because the line has none of its own (price aliases, #1034).
   */
  inferredSectorFrom?: string
  /** The same for the inferred country. */
  inferredCountryFrom?: string
  profileLooked: boolean
}

/** HoldingRequest. */
export interface HoldingRequest {
  quantity?: number | null
  averageBuyIn?: number | null
}

/** HoldingResponse. */
export interface HoldingResponse {
  ticker: string
  /** The line's ISIN on a non-crypto account: its price history is recorded under it (#702). */
  isin?: string
  name?: string
  /**
   * The image to show beside the ticker, or null when the asset has no known logo. A crypto
   * mark is a CoinGecko URL; a share or fund mark is Picsou's own /api/instrument-logos
   * endpoint, present once the background lookup stored one. A null is a normal answer, not a
   * failure — see docs/features/holding-logos.md.
   */
  logoUrl?: string
  /** The same mark drawn for a dark background, when the source has a distinct one. */
  logoUrlDark?: string
  quantity: number
  averageBuyIn?: number
  currentPrice?: number
  quoteCurrency?: string
  currentValueEur?: number
  costBasisEur?: number
  pnlEur?: number
  pnlPercent?: number
  priceUpdatedAt?: string
  /**
   * The day the EUR price is for, and whether it is a recorded price rather than a live quote.
   * Set by the backend when the price provider could not be reached; the value is still shown,
   * marked, instead of leaving the line blank.
   */
  priceAsOf?: string
  priceStale: boolean
  /**
   * The wealth tier the provider's own classification implies (a CORUM Life real-estate fund
   * line → REAL_ESTATE), or null when it implies none. A member override still wins.
   */
  providerWealthTier?: WealthTier
  /** The stored name, when `name` is a readable form of it: what a form writes back. */
  registeredName?: string
}

export interface HomebankImportAccountMapping {
  sourceId?: string | null
  action?: ImportAccountAction | null
  targetAccountId?: number | null
  newAccount?: HomebankImportNewAccountDetails | null
}

export interface HomebankImportAccountPreview {
  sourceId: string
  name: string
  institution?: string
  sourceType: string
  suggestedType: AccountType
  currency: string
  initialBalance: number
  balance: number
  transactionCount: number
  closed: boolean
}

export interface HomebankImportInstitutionResponse {
  name: string
  hasLogo: boolean
}

export interface HomebankImportNewAccountDetails {
  name?: string | null
  type?: AccountType | null
  provider?: string | null
  currency?: string | null
  color?: string | null
}

export interface HomebankImportPreviewResponse {
  fileToken: string
  accounts: HomebankImportAccountPreview[]
  categories: ImportCategoryPreview[]
  existingAccounts: ExistingAccount[]
  existingCategories: ExistingCategory[]
  sampleTransactions: ImportTransactionPreview[]
  totalTransactions: number
  forecastTransactions: number
}

export interface HookRequest {
  accountId?: number | null
  date?: string | null
  amount?: number | null
  description?: string | null
  currency?: string | null
  idempotencyKey?: string | null
}

export interface HookResponse {
  transaction: TransactionResponse
  /** The envelope covering the assigned category this cycle, when there is one. */
  envelope: BudgetResponse | null
}

export type HouseholdStatus = 'SINGLE' | 'COUPLE'

export interface IbkrAccountContract {
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

export interface IbkrAccountResponse {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  savingsConfig?: IbkrSavingsConfig
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listPosition?: number
  listCollapsed: boolean
  cardNature?: CardNature
  contract?: IbkrAccountContract
  institution?: IbkrInstitution
}

export interface IbkrConnectRequest {
  token?: string | null
  queryId?: string | null
}

export interface IbkrConnectionStatusResponse {
  connected: boolean
  connectionId?: number
  status?: string
  lastSyncedAt?: string
  maskedToken?: string
}

export interface IbkrInstitution {
  name: string
  hasLogo: boolean
}

export interface IbkrSavingsConfig {
  product: string
  annualRate: number
  rateBasis: string
  taxRatePct?: number
  ceiling?: number
}

export type ImportAccountAction = 'SKIP' | 'MAP_EXISTING' | 'CREATE_NEW'

export type ImportCategoryAction = 'MAP_EXISTING' | 'CREATE_NEW' | 'UNCATEGORIZED'

export interface ImportCategoryMapping {
  sourceId?: string | null
  action?: ImportCategoryAction | null
  targetCategoryId?: number | null
  name?: string | null
}

export interface ImportCategoryPreview {
  sourceId: string
  name: string
  parentSourceId?: string
  income: boolean
  /** Kind guessed from amount signs (QIF without I/E flags): either income or expense target is accepted. */
  kindInferred: boolean
  transactionCount: number
}

export interface ImportContractResponse {
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

export interface ImportImportRequest {
  fileToken?: string | null
  accountMappings?: (HomebankImportAccountMapping | null)[] | null
  categoryMappings?: (ImportCategoryMapping | null)[] | null
}

export interface ImportImportResult {
  accountsCreated: number
  accountsMapped: number
  accountsSkipped: number
  categoriesCreated: number
  transactionsImported: number
  transactionsSkipped: number
}

/**
 * TransactionImportMode: which mapping fields an import reads, decided by the account's type
 * and, for an export the app knows, by the file itself.
 */
export type ImportMode = 'TRADES' | 'CASH' | 'FINARY_CRYPTO'

/** What `GET /api/setup/status` says about an archive import. */
export type ImportStatus = { state: 'pending' } | ({ state: 'done' } & { tables: number; rows: number }) | ({ state: 'failed' } & { code: string })

export interface ImportTransactionPreview {
  sourceId: string
  accountSourceId: string
  date: string
  amount: number
  currency: string
  payee?: string
  notes?: string
  categorySourceId?: string
  transfer: boolean
}

export interface InsightQuery {
  name?: string | null
  /**
   * The account of the line shown and its ticker: the owner's price alias of that line
   * (#1034) stands in when the line's own insight says nothing.
   */
  accountId?: number | null
  line?: string | null
}

/** One instalment of a loan's schedule, paid or scheduled. Amounts are gross. */
export interface InstalmentView {
  number?: number
  /** The platform's own wording, shown as it is. */
  status: string
  paid: boolean
  /** Scheduled, its due date past, on a loan that is late, and not a zero instalment. */
  overdue: boolean
  dueOn?: string
  paidOn?: string
  amountEur?: number
  capitalOwedBeforeEur?: number
  capitalEur?: number
  /** Interest, bonus and penalty; absent when the platform gave none of them. */
  interestEur?: number
  /** The bonus and penalty already in `interest_eur`, for the detail. */
  bonusEur?: number
  penaltyEur?: number
  /** Falls in an extension of the loan. */
  extended: boolean
}

export interface InstanceStatusResponse {
  currentVersion: string
  /** Always present, null when there is nothing to show. */
  update: ReleaseUpdate | null
  issues: SidecarIssue[]
}

/** BankConnectorPort.InstitutionData. */
export interface InstitutionData {
  /** Opaque round-trip token "name::country::psuType"; clients pass it back verbatim. */
  id: string
  name: string
  bic?: string
  logoUrl?: string
  country?: string
  /** 'personal' | 'business' — kept as a string so an unknown provider value degrades to no badge. */
  psuType: string
}

export interface InstitutionView {
  name: string
  hasLogo: boolean
}

export interface InstitutionsQuery {
  query?: string | null
  country?: string | null
}

export type Integrations = Record<string, boolean>

export type IssueCode = 'SIDECAR_UNREACHABLE' | 'SIDECAR_OUTDATED'

export type JavaDoubleJavaDouble = number

export type JobStateKind = 'IDLE' | 'RUNNING' | 'COMPLETED' | 'FAILED'

export interface JsonRpcError {
  code: number
  message: string
}

export interface JsonRpcResponse {
  jsonrpc: string
  id: unknown
  result?: unknown
  error?: JsonRpcError
}

/** A keypad that can be shown as it is. */
export interface Keypad {
  keys: string[]
  columns: number
}

/** The positions are the user's password in disguise: never printed. */
export interface KeypadBody {
  processId: string
  positions: number[]
}

/** The disconnect answer: only Picsou's stored copy is deleted, never the bank's session. */
export interface KeypadDeleteResponse {
  removed: boolean
  bankSessionRevoked: boolean
  message: string
}

/**
 * The bank's virtual keypad for this login: 10 `data:image/png` images in the bank's DOM
 * order. The user reads and clicks his digits himself; only the clicked positions go back.
 */
export interface KeypadView {
  images: string[]
  columns: number
}

/** How a row moves money, which decides whether it may count as income or spending. */
export type Kind = 'REGULAR' | 'TRANSFER' | 'STARTING_BALANCE'

/** The pending login to show: the bank's keypad and its lifetime. */
export interface LbpInitiateResponse {
  processId: string
  keypad: Keypad
  /** Lifetime of the keypad step, not of the mobile-approval wait. */
  expiresInSeconds: number
}

/** The second factor is a notification in the bank's mobile app: a human approves it. */
export interface LbpKeypadResponse {
  processId: string
  status: string
}

/** LbpSyncService.SessionStatusResponse. */
export interface LbpSessionStatusResponse {
  isActive: boolean
  syncStatus: SidecarSyncStatus
  lastSyncStartedAt?: string
  lastSyncCompletedAt?: string
  lastSuccessfulSyncAt?: string
  lastSyncError?: SidecarErrorCode
  unsupported: LbpUnsupportedProduct[]
  unsupportedCount: number
  /** The identifier the user asked to remember, decrypted for the form. Never a password. */
  savedIdentifier?: string
}

/** A product the sidecar saw but does not import: family code only, never the account id. */
export interface LbpUnsupportedProduct {
  externalId: string
  familyCode: string
}

/**
 * The backend serialises with `default-property-inclusion: non_null`, so a null field is
 * omitted from the JSON rather than sent as null. Optional + nullable is the honest type.
 */
export interface LiabilityEntry {
  accountId: number
  name: string
  color: string
  balanceEur: number
  percentage: number
  accountType: AccountType
  hasHoldings: boolean
  /** Loans with configured parameters only. */
  monthlyPayment?: number
  /** Loans with a borrowed amount only. */
  percentPaid?: number
  /** Credit cards only, when the statement is known. */
  paymentDueAmountEur?: number
  /** Credit cards only, `yyyy-MM-dd`. */
  paymentDueDate?: string
  /**
   * A card's nature: the liabilities card reads a past due date as the last statement only
   * for a deferred-debit card.
   */
  cardNature?: CardNature
}

export interface LinkedIdentity {
  id: number
  email?: string
  displayName?: string
  createdAt: string
  /** Absent until the identity first signs in: the server omits null fields. */
  lastLoginAt?: string
  currentIssuer: boolean
}

export interface LinkedLoan {
  accountId: number
  name: string
  lenderName?: string
  outstandingBalance: number
  sharePercent: number
  monthlyPayment?: number
  endDate?: string
}

export interface LoanDetail extends CrowdfundingLoansLoanSummary {
  /** The whole schedule, by due date. */
  instalments: InstalmentView[]
}

/** One row of the member-wide peer-loan view. */
export interface LoanEntry {
  accountId: number
  name: string
  principal: number
  principalRemaining: number
  repaidPct: number
  interestAccrued: number
  interestReceived: number
  lentAt: string
  expectedBack?: string
  /** Null without a plan; 0 or negative means on or ahead of schedule. */
  installmentsBehind?: number
  lastPaymentDate?: string
  lastPaymentAmount?: number
  closedAt?: string
}

/** One row of the amortisation table. */
export interface LoanInstallment {
  number: number
  date: string
  capital: number
  interest: number
  insurance: number
  totalPayment: number
  remainingBalance: number
}

export type LoanProduct = 'OPERATION' | 'RENTAL'

export type LoanProvider = 'PREMIERE_BRIQUE'

export interface LoanScheduleResponse {
  summary: LoansLoanSummary
  schedule: LoanInstallment[]
}

/** Where a loan stands, the one word the loan sheet shows: finished (repaid), late, or ongoing. */
export type LoanState = 'ONGOING' | 'LATE' | 'FINISHED'

/** The loan page's figures at a given date. */
export interface LoansLoanSummary {
  totalInstallments: number
  paidInstallments: number
  remainingInstallments: number
  endDate?: string
  monthlyPayment: number
  monthlyCapital: number
  monthlyInterest: number
  monthlyInsurance: number
  totalCost: number
  totalCapitalCost: number
  totalInterestCost: number
  totalInsuranceCost: number
  fileFees: number
  totalRepaid: number
  capitalRepaid: number
  interestRepaid: number
  insuranceRepaid: number
  remainingBalance: number
  capitalRepaidPct: number
}

export interface LogoQuery {
  variant?: string | null
}

export interface LogoutResponse {
  endSessionUrl: string
}

/** The panel's view: never a token. connected is true once a token set is stored. */
export interface LouveConnectionStatusResponse {
  connected: boolean
  status?: string
  lastSyncedAt?: string
}

export interface MeExportExportRequest {
  /** Omitted when a `reauth_proof` cookie (minted by `/auth/reauth` or an SSO round trip) authorizes the export. */
  reAuth?: ReAuth | null
  includeBalanceSnapshots?: boolean | null
}

export interface MemberShare {
  memberId: number
  displayName: string
  avatarColor: string
  sharePercent: number
  isOwner: boolean
}

export interface MessageResponse {
  message: string
}

export interface MfaRequired {
  mfaRequired: boolean
  username: string
}

export interface MfaStatusResponse {
  enabled: boolean
  enrolledAt?: string
  remainingRecoveryCodes: number
}

export interface MfaVerifyRequest {
  code?: string | null
  trustDevice?: boolean | null
  isRecoveryCode?: boolean | null
}

/** GoalMonthOverrideRequest and GoalManualContributionRequest: the same constraints. */
export interface MonthAmountRequest {
  amount?: number | null
}

/** One month of repayments, for the account page's chart. */
export interface MonthRepayment {
  /** `YYYY-MM`. */
  month: string
  /** The capital paid back that month. */
  capitalEur: number
  /** The interest, bonus and penalty paid that month, as `interestEur` counts them. */
  gainEur: number
  /** A paid line of the month gave no capital: `capital_eur` counts only the known ones. */
  capitalPartial: boolean
  /**
   * A paid line of the month gave no interest, bonus nor penalty (its `interestEur` is
   * unknown): `gain_eur` counts only the known ones. An unknown part is never counted as 0.
   */
  gainPartial: boolean
}

export interface NatixisCompleteRequest {
  processId?: string | null
  code?: string | null
}

export interface NatixisInitiateRequest {
  email?: string | null
  password?: string | null
  companyNumber?: number | null
}

export interface NetWorthIntradayPoint {
  timestamp: string
  total: number
  invested?: number
}

export type NodeType = 'INCOME' | 'HUB' | 'EXPENSE' | 'SAVINGS' | 'WITHDRAWAL' | 'TRANSFER_IN' | 'TRANSFER_OUT' | 'UNSPENT' | 'SHORTFALL'

export interface OAuth2Configuration {
  issuer?: string
  authorizationEndpoint: string
  tokenEndpoint: string
  jwkSetEndpoint: string
  clientId: string
  pkceRequired: boolean
  supportedScopes: string[]
}

export interface OAuth2SessionStatus {
  keyId?: number
  keyName?: string
  scopes: string[]
  createdAt?: string
  lastUsedAt?: string
  expiresAt?: string
  mfaEnabled: boolean
  source: string
}

export type Origin = 'HOLDING' | 'SCPI'

export interface OverviewPoint {
  date: string
  outstanding: number
}

export interface OwnershipRequest {
  shares?: ShareRequest[] | null
}

export interface OwnershipResponse {
  shares: MemberShare[]
  totalAssigned: number
  /** 100 − totalAssigned: held outside Picsou, so counted in nobody's net worth. */
  unassigned: number
}

/** One SCPI vehicle in the property summary. Kept out of the open-data gross. */
export interface PaperLine {
  accountId: number
  name: string
  color: string
  managementCompany?: string
  shareCount?: number
  sharePercent: number
  withdrawalPriceEur?: number
  subscriptionPriceEur?: number
  grossValue: number
  outstandingDebt: number
  netValue: number
  valuationStatus?: string
  loans: LinkedLoan[]
}

export interface PasswordRequest {
  currentPassword?: string | null
}

/** How one ledger row was applied: interest first, then capital (or a write-off). */
export interface PaymentSplit {
  repaymentId: number
  interest: number
  capital: number
  writtenOff: number
}

/** Facts only: no score, no predicted risk. */
export interface PeerLoanDetailResponse {
  accountId: number
  /** The borrower: one account is one loan, so its own name identifies the debt. */
  accountName: string
  /** False while the account exists without terms yet. */
  configured: boolean
  principal: number
  lentAt?: string
  expectedBack?: string
  annualRate?: number
  /** How the rate was stated, so the page shows it as agreed. */
  ratePeriod: PeerLoanRatePeriod
  plannedMonthlyAmount?: number
  plannedMonths?: number
  linkedAccountId?: number
  linkedAccountName?: string
  note?: string
  closedAt?: string
  principalRemaining: number
  interestAccrued: number
  interestReceived: number
  principalRepaid: number
  totalRepaid: number
  writtenOff: number
  repaidPct: number
  /** Forecast only; null without a plan. */
  scheduledRemaining?: number
  installmentsBehind?: number
  /** Total interest the plan implies over its whole duration; null without a plan. */
  plannedInterest?: number
  repayments: PeerLoanRepaymentResponse[]
  /** Actual capital over time, plus the forecast when a plan exists. */
  curve: CurvePoint[]
}

export interface PeerLoanFromTransactionRequest {
  transactionId?: number | null
  /** Defaults to the transaction's merchant label or description. */
  beneficiary?: string | null
}

/** The peer loan a transaction belongs to, if any. */
export interface PeerLoanLink {
  kind: PeerLoanLinkKind
  accountId?: number
  accountName?: string
}

/** A transaction's role in a peer loan, serialized as its name. */
export type PeerLoanLinkKind = 'LENDING' | 'REPAYMENT'

/** An open loan a received transaction can be assigned to. */
export interface PeerLoanOpenResponse {
  accountId: number
  name: string
  remaining: number
}

export type PeerLoanRatePeriod = 'ANNUAL' | 'MONTHLY'

export interface PeerLoanRepaymentFromTransactionRequest {
  transactionId?: number | null
  /** Omitted: a payment, interest first then capital. */
  kind?: PeerLoanRepaymentKind | null
}

export type PeerLoanRepaymentKind = 'PRINCIPAL' | 'INTEREST' | 'WRITE_OFF'

export interface PeerLoanRepaymentRequest {
  paidOn?: string | null
  amount?: number | null
  /** Omitted: a payment, interest first then capital. */
  kind?: PeerLoanRepaymentKind | null
  note?: string | null
  /**
   * Whether Picsou writes the matching cash movement on a manual linked account.
   * False records a compensation: the receivable falls, the cash account is untouched.
   */
  withCashLeg?: boolean | null
}

export interface PeerLoanRepaymentResponse {
  id: number
  paidOn: string
  amount: number
  kind: PeerLoanRepaymentKind
  note?: string
  /** Interest applied by this row (interest first, then capital). */
  interestPart?: number
  capitalPart?: number
  /** True when this row has a cash movement in a linked account. */
  hasCashLeg: boolean
  /**
   * True when Picsou wrote that movement and deletes it with the row; false when the row only
   * links a transaction that stays in its account.
   */
  cashLegOwned: boolean
}

export interface PeerLoanSimulationRequest {
  principal?: number | null
  annualRate?: number | null
  months?: number | null
  monthlyPayment?: number | null
}

export interface PeerLoanSimulationResponse {
  monthlyPayment: number
  months: number
  totalInterest: number
  totalCost: number
}

export interface PeerLoanTermsRequest {
  principal?: number | null
  lentAt?: string | null
  expectedBack?: string | null
  /** Annual rate as a fraction (0.06 = 6 %), whatever the period it was entered in. */
  annualRate?: number | null
  /** How the member stated the rate; defaults to annual. */
  ratePeriod?: PeerLoanRatePeriod | null
  /** Forecast only: both fields go together, or neither. */
  plannedMonthlyAmount?: number | null
  plannedMonths?: number | null
  /** Required: the receivable must balance a real cash movement. */
  linkedAccountId?: number | null
  note?: string | null
  /**
   * Whether Picsou writes the lending outflow on a manual linked account. False is for a
   * loan recorded after the fact, already reflected in the account's typed balance.
   */
  withCashLeg?: boolean | null
}

/** The member's peer loans as one view: who owes what, and the total over time. */
export interface PeerLoansOverviewResponse {
  totalOutstanding: number
  openCount: number
  closedCount: number
  interestAccrued: number
  /** Open loans first, then by name. */
  loans: LoanEntry[]
  history: OverviewPoint[]
}

export interface PinnedRequest {
  pinned?: boolean
}

export interface Plan {
  scheduledRemaining: number
  installmentsBehind?: number
  plannedInterest: number
}

/** What an import request would change, computed by the dry run before the user confirms. */
export interface PlanResponse {
  transactionsToAdd: number
  transactionsToDelete: number
  transactionsToMove: number
  warnings: Warning[]
  /** The deletions exceed the safety threshold; the user must acknowledge them. */
  largeDeletion: boolean
}

export interface PnlResponse {
  total: number
  invested?: number
  pnl?: number
  pnlPercent?: number
  valueAtFrom?: number
  rangePnl?: number
  rangePnlPercent?: number
  /** Insurer contracts left out of `invested` and `pnl` because their cost basis is unknown. */
  excludedAccountIds?: number[]
}

export interface Point {
  date: string
  valueEur: number
  /** Capital in — the base plus everything paid in since, so the chart can shade the gain. */
  contributedEur: number
}

/** One line of a crypto exchange account's per-product breakdown. */
export interface PositionsExchangePositionResponse {
  product: string
  ticker: string
  /** The coin's image, or null when CoinGecko has no mark for it. See HoldingResponse.logoUrl. */
  logoUrl?: string
  quantity: number
  /** Capital part of `quantity`; null when the exchange doesn't split it. */
  principal?: number
  /** Yield *already included* in `quantity` — a decomposition, never an addition. */
  interest?: number
  /** Unit cost basis, shared by every line of the same asset (cost is tracked per asset). */
  averageBuyIn?: number
  currentPriceEur?: number
  currentValueEur?: number
  costBasisEur?: number
  pnlEur?: number
  pnlPercent?: number
  /** The day `currentPriceEur` is for; null when no price could be resolved. */
  priceAsOf?: string
  /** True when the price is the last one recorded rather than a live quote — shown, but marked. */
  priceStale: boolean
}

/**
 * The e-mail address and password of the member's LPB account (an account opened with Google,
 * Apple or LinkedIn sets a password through LPB's "Mot de passe oublié" first).
 */
export interface PremiereBriqueAuthenticateRequest {
  email?: string | null
  password?: string | null
}

export interface PreviewTransaction {
  id: number
  date: string
  label: string
  amount: number
  nativeCurrency: string
  currentCategoryName?: string
}

export interface PriceAliasRequest {
  /** An ISIN or a ticker; blank or null stops following another price. */
  target?: string | null
}

/**
 * The alias in force for a line; `target` is absent when the line follows its own price.
 * `editable` says whether the caller may change it (the account's owner).
 */
export interface PriceAliasResponse {
  ticker: string
  target?: string
  /** Whether the caller may change it: the account's owner. */
  editable: boolean
}

/** PreciousMetalProductResponse. */
export interface ProductResponse {
  ticker: string
  name: string
  unit: Unit
}

/** One profile, stored or requested: every field is optional and null clears it. */
export interface Profile {
  birthDate?: string | null
  marginalTaxRate?: number | null
  householdStatus?: HouseholdStatus | null
  taxHouseholdParts?: number | null
  dependents?: number | null
  annualGrossIncome?: number | null
  monthlyNetBeforeTax?: number | null
  withholdingTaxRate?: number | null
  monthlySavingsCapacity?: number | null
  targetRetirementAge?: number | null
  riskProfile?: RiskProfile | null
}

/**
 * Every field is nullable and stays that way: null means "never stated", which is not the same
 * as zero. The API omits nulls, so read these with `== null`, never `=== null`.
 */
export interface ProfileResponse {
  birthDate?: string
  /** Derived server-side from `birthDate`, so it cannot go stale in a cache. */
  age?: number
  marginalTaxRate?: number
  householdStatus?: HouseholdStatus
  taxHouseholdParts?: number
  dependents?: number
  /** Gross: the figure a payslip states. Fiscal context; nothing is computed from it. */
  annualGrossIncome?: number
  /** The payslip's "net à payer avant impôt" — after contributions, before withholding. */
  monthlyNetBeforeTax?: number
  /** Taux de prélèvement à la source, in percent. */
  withholdingTaxRate?: number
  /**
   * What reaches the account: `monthlyNetBeforeTax × (1 − withholdingTaxRate)`, derived
   * server-side. **Null unless both inputs are stated** — a blank rate means "not said", not
   * zero, so the savings rate is withheld rather than built on a guess.
   */
  monthlyNetIncome?: number
  monthlySavingsCapacity?: number
  targetRetirementAge?: number
  riskProfile?: RiskProfile
}

export interface ProjectionResponse {
  /** Investable only: no property, no loans, no alternative assets. */
  baseValueEur: number
  monthlyInflowEur: number
  /** Observed monthly net external inflow into investments (member-weighted, rounded to 10 €), omitted when none. */
  detectedMonthlyInflowEur?: number
  /** Unweighted monthly amount (rounded to 10 €) for the suggested account, used to prefill a recurring goal without double-weighting ownership shares. */
  detectedInflowPrefillAmountEur?: number
  /** Number of active months with positive net inflow in the 6-month rolling window. */
  detectedInflowActiveMonths?: number
  /** Primary owned investment account id to prefill when creating a recurring plan from the suggestion. */
  detectedInflowAccountId?: number
  years: number
  scenarios: Scenario[]
  /** Where the mix is heading — the question the pyramid asks and a total could never answer. */
  allocation: AllocationPoint[]
}

export type PropertyCategory = 'PRIMARY_RESIDENCE' | 'SECONDARY_RESIDENCE' | 'RENTAL' | 'LAND' | 'OTHER'

export interface PropertyLine {
  accountId: number
  name: string
  color: string
  propertyType?: string
  category?: string
  city?: string
  sharePercent: number
  grossValue: number
  outstandingDebt: number
  netValue: number
  costBasis: number
  unrealizedGain: number
  surfaceArea?: number
  rentalIncome: number
  valuationMode: string
  lastValuedAt?: string
  lastConfidence?: string
  loans: LinkedLoan[]
}

/** PropertyValuationResponse. */
export interface PropertyValuationResponse {
  status: ValuationStatus
  mode: ValuationMode
  appliedToBalance: boolean
  estimatedValue?: number
  lowValue?: number
  highValue?: number
  pricePerSqm?: number
  sampleSize?: number
  confidence?: ValuationConfidence
  sourceYear?: number
  provider?: string
  scale?: string
  valuedAt?: string
  reindexRatio?: number
  adjustments: AdjustmentDto[]
}

/** The proximity code as an image, when BoursoBank asks for it. */
export interface QrCodeResponse {
  qrCodeDataUri: string | null
}

export type RateBasis = 'GROSS' | 'NET'

export interface ReAuth {
  password?: string | null
  totpCode?: string | null
}

export interface ReAuthRequest {
  password?: string | null
  totpCode?: string | null
}

export interface RealEstateMetadataRequest {
  purchasePrice?: number | null
  purchaseDate?: string | null
  agencyFees?: number | null
  notaryFees?: number | null
  worksCost?: number | null
  propertyType?: string | null
  category?: PropertyCategory | null
  description?: string | null
  address?: string | null
  postalCode?: string | null
  city?: string | null
  country?: string | null
  surfaceArea?: number | null
  landArea?: number | null
  constructionYear?: number | null
  rooms?: number | null
  bedrooms?: number | null
  bathrooms?: number | null
  floorNumber?: number | null
  floorsTotal?: number | null
  hasElevator?: boolean | null
  garageCount?: number | null
  parkingCount?: number | null
  hasGarden?: boolean | null
  hasTerrace?: boolean | null
  hasBalcony?: boolean | null
  energyClass?: string | null
  valuationMode?: ValuationMode | null
  rentalIncome?: number | null
}

export interface RealEstateMetadataResponse {
  purchasePrice: number
  purchaseDate?: string
  agencyFees?: number
  notaryFees?: number
  worksCost?: number
  /** Purchase price plus every acquisition fee — what gain/loss is measured against. */
  costBasis: number
  propertyType?: string
  /**
   * `propertyType` normalised by the backend's lenient `PropertyKind.parse`, or null when the
   * free-text column holds something it does not recognise. Branch on this, not on the raw
   * string — old rows predate the enum and may hold French labels.
   */
  propertyKind?: string
  category?: string
  description?: string
  address?: string
  postalCode?: string
  city?: string
  country: string
  /** Present once geocoded; its absence is why a valuation cannot run. */
  inseeCode?: string
  latitude?: number
  longitude?: number
  geocodeScore?: number
  geocodedAt?: string
  surfaceArea?: number
  landArea?: number
  constructionYear?: number
  rooms?: number
  bedrooms?: number
  bathrooms?: number
  floorNumber?: number
  floorsTotal?: number
  hasElevator?: boolean
  garageCount: number
  parkingCount: number
  hasGarden: boolean
  hasTerrace: boolean
  hasBalcony: boolean
  energyClass?: string
  valuationMode: ValuationMode
  /** Date of the newest valuation (`YYYY-MM-DD`), or null if the property was never valued. */
  lastValuedAt?: string
  rentalIncome?: number
}

/** RealEstateSummaryResponse. */
export interface RealEstateSummaryResponse {
  grossValue: number
  outstandingDebt: number
  netValue: number
  costBasis: number
  unrealizedGain: number
  unrealizedGainPercent?: number
  loanToValue?: number
  monthlyRentalIncome: number
  properties: PropertyLine[]
  /** SCPI shares. Not included in grossValue, which is the open-data figure for physical property. */
  paperGross: number
  paperDebt: number
  paperNet: number
  paper: PaperLine[]
}

export interface RealizedPnlResponse {
  currency: string
  realizedTotal: number
  byTicker: TickerRealized[]
  lots: ClosedLot[]
}

/** ReceivedDividendResponse. */
export interface ReceivedDividendResponse {
  id: string
  transactionId: number
  accountId: number
  accountName: string
  accountType: AccountType
  ticker?: string
  name?: string
  receivedDate: string
  amount: number
  currency: string
  exDate?: string
  amountPerShare?: number
  countsInBudget: boolean
}

export interface ReconnectRequest {
  pin?: string | null
}

export interface RecoveryCodesResponse {
  recoveryCodes: string[]
}

export interface RecurringActivityResponse {
  seriesId: number
  label: string
  type: ActivityType
  occurredOn?: string
  expectedAmount: number
  previousAmount?: number
  cadence: RecurringCadence
  categoryId?: number
  categoryName?: string
  categoryColor?: string
  categoryIcon?: string
}

export type RecurringCadence = 'WEEKLY' | 'BIWEEKLY' | 'MONTHLY' | 'QUARTERLY' | 'YEARLY'

export interface RecurringOccurrenceResponse {
  seriesId: number
  label: string
  counterparty?: string
  expectedAmount: number
  dueDate: string
  categoryId?: number
  categoryName?: string
  categoryColor?: string
  categoryIcon?: string
  rewardPoints?: number
  creditCardPayment: boolean
}

export interface RecurringSeriesRequest {
  label?: string | null
  counterparty?: string | null
  expectedAmount?: number | null
  cadence?: RecurringCadence | null
  nextDueDate?: string | null
  categoryId?: number | null
}

export interface RecurringSeriesResponse {
  id: number
  label: string
  counterparty?: string
  /** signed */
  expectedAmount: number
  cadence: RecurringCadence
  status: RecurringStatus
  nextDueDate?: string
  lastSeenDate?: string
  categoryId?: number
  categoryName?: string
  categoryColor?: string
  categoryIcon?: string
  /**
   * ── Detection v2 (M3) ──
   * 0–1; null for a manually-declared series
   */
  confidence?: number
  /** observed amount envelope (signed) */
  amountMin?: number
  amountMax?: number
  /** amount legitimately drifts each period (e.g. a utility bill) */
  variable: boolean
  /** expected amount before the last price step */
  previousAmount?: number
  /** ISO date the expected amount last moved */
  priceChangedAt?: string
  /** confirmed silently by the detector, not the user */
  autoConfirmed: boolean
  runtimeStatus: RuntimeStatus
}

export type RecurringStatus = 'SUGGESTED' | 'CONFIRMED' | 'IGNORED'

export interface RegenerateRequest {
  currentPassword?: string | null
  code?: string | null
}

export interface RegistrationRequest {
  client_name?: string | null
  redirect_uris?: string[] | null
  scope?: string | null
}

export interface RegistrationResponse {
  client_id: string
  client_id_issued_at: number
  redirect_uris: string[]
  token_endpoint_auth_method: string
  grant_types: string[]
  scope: string
}

export interface ReleaseUpdate {
  latestVersion: string
  releaseUrl: string
}

/**
 * The body of `POST /remote/relogin`. It borrows the zeroized credentials rather than copying
 * them into a JSON value; the bytes the HTTP client serializes are the one copy left unzeroized.
 */
export interface ReloginRequest {
  profileKey: string
  login: string
  password: string
}

/** The row, and the JSON GET /api/sync/status lists (member and oauth_state are @JsonIgnore). */
export interface Requisition {
  createdAt: string
  updatedAt: string
  id: number
  /** The Enable Banking authorization id until the code exchange, the session id after it. */
  requisitionId: string
  /** Composite "name::country::psuType". */
  institutionId: string
  institutionName?: string
  logoUrl?: string
  /** Set the first time a logo backfill is attempted, so a permanent miss is not retried. */
  logoBackfillAttemptedAt?: string
  status: RequisitionStatus
  errorCode?: string
  authLink?: string
  lastSyncedAt?: string
}

export type RequisitionStatus = 'CREATED' | 'LINKED' | 'EXPIRED' | 'FAILED'

export interface ResultResponse {
  accountsCreated: number
  accountsMapped: number
  accountsSkipped: number
  categoriesCreated: number
  transactionsImported: number
  transactionsSkipped: number
  transactionsDeleted: number
  transactionsMoved: number
  warnings: Warning[]
}

/** StatusResponse: whether the connector has synced and when it last ran. */
export interface RevolutStatusResponse {
  connected: boolean
  lastSyncedAt?: string
  /** Present and `true` when the remote-browser sign-in is available. */
  webviewLoginSupported?: boolean
  /**
   * Present and `true` only on server and Docker installs, where the member signs in through
   * the remote browser.
   */
  remoteLogin?: boolean
}

export interface RevolutWebviewCancelResponse {
  cancelled: boolean
}

/** The optional body of the start request. */
export interface RevolutWebviewStartRequest {
  viewport?: Viewport | null
}

export interface RevolutWebviewStartResponse {
  processId: string
  status: string
  /**
   * True when the login runs in the sidecar's browser, which the client views over the
   * WebSocket.
   */
  remoteView?: boolean
}

export interface RevolutWebviewStatusResponse {
  status: string
  errorCode?: string
  session?: RevolutStatusResponse
}

export type RiskProfile = 'PRUDENT' | 'BALANCED' | 'DYNAMIC' | 'AGGRESSIVE'

export interface RowError {
  rowNumber: number
  message: string
}

export type RuleMatchType = 'COUNTERPARTY' | 'KEYWORD' | 'KEYWORDS_ALL' | 'KEYWORDS_ANY'

export interface RulePreviewRequest {
  matchType?: RuleMatchType | null
  pattern?: string | null
}

export interface RulePreviewResult {
  matchCount: number
  transactions: PreviewTransaction[]
}

export type RuleSource = 'USER' | 'AUTO'

export type RuntimeStatus = 'STALE' | 'LATE' | 'DUE_SOON' | 'SCHEDULED'

export interface SafetyNet {
  /** Savings passbooks only — a current account is not an emergency fund. */
  valueEur: number
  /** Current-account money: reported so it is visible, scored nowhere. */
  dailyCashEur: number
  /** null until the member states their monthly expenses. */
  targetEur?: number
  coverage?: number
  excessEur: number
  known: boolean
  score?: number
}

export interface SavingsConfigDto {
  product: string
  annualRate: number
  rateBasis: string
  taxRatePct?: number
  ceiling?: number
}

/** SavingsConfigDto as the PUT body (no bean validation on it in Java). */
export interface SavingsConfigRequest {
  product?: SavingsProduct | null
  annualRate?: number | null
  rateBasis?: RateBasis | null
  taxRatePct?: number | null
  ceiling?: number | null
}

/** SavingsInterestProjection. */
export interface SavingsInterestProjection {
  estimatedInterestYtd: number
  projectedInterestFullYear: number
  nextCapitalizationDate: string
  annualRatePct: number
  basis: RateBasis
  netOfTax: boolean
}

export type SavingsProduct = 'LIVRET_A' | 'LDDS' | 'LEP' | 'COMMERCIAL'

/** SavingsSuggestionResponse. */
export interface SavingsSuggestionResponse {
  accountId: number
  accountName: string
  suggestedProduct: SavingsProduct
  defaultAnnualRate?: number
  uncertain: boolean
}

export interface Scenario {
  key: string
  /**
   * The effective blended rate this scenario works out to, given where the money sits and where
   * each plan sends it. Not a headline applied to everything — the same "optimistic" curve is
   * 10 % for someone fully invested and 3 % for someone whose plans mostly feed a passbook.
   */
  annualPercent: number
  /** Points added to risky assets to obtain this scenario. Cash does not have a good year. */
  riskyDelta: number
  points: Point[]
}

export interface Score {
  /** Null when neither sub-score could be computed — nothing to allocate and no stated expenses. */
  global?: number
  /** Null when nothing is allocatable. Having no allocation is not a perfect allocation. */
  allocation?: number
  misplacedPercent: number
  cryptoPenalty: number
  leverageBonus: number
  cryptoTopTenShare?: number
  loanToValue?: number
}

/** ScpiFundResponse. */
export interface ScpiFundResponse {
  provider: string
  fundCode: string
  label?: string
  ignored: boolean
  lastOutcome?: string
  lastSeenAt?: string
  /** Shared by every fund the same sync run wrote. */
  lastSyncedAt?: string
  accountId?: number
  accountName?: string
}

export type ScpiPositionRequest = unknown

export interface ScpiPositionResponse {
  isin?: string
  managementCompany?: string
  corumFundCode?: string
  sofidyFundCode?: string
  louveFundCode?: string
  shareCount: number
  subscriptionPriceEur?: number
  withdrawalPriceEur?: number
  /** Withdrawal price times share count. Null when the withdrawal price is missing. */
  withdrawalValueEur?: number
  dividendPolicy: string
  jouissanceDate?: string
  /** Gross distribution per share, in euros. Null when the member has not declared one. */
  annualDistributionPerShareEur?: number
  distributionFrequency?: string
  valuationStatus: string
}

export interface SeamsInstitution {
  name: string
  hasLogo: boolean
}

export interface SeamsSavingsConfig {
  product: string
  annualRate: number
  rateBasis: string
  taxRatePct?: number
  ceiling?: number
}

/** Every security appearing as a contributor, once, so slices need not repeat its name. */
export interface SecurityInfo {
  ticker: string
  name?: string
  accountId?: number
  valueEur: number
}

/** SecurityInsightResponse. */
export interface SecurityInsightResponse {
  ticker?: string
  assetType: string
  composition?: EtfComposition
  /**
   * The instrument whose price the line follows (#1034), when this insight is that
   * instrument's because the line's own says nothing. Never cached.
   */
  followed?: string
}

export interface SecurityProfileRefreshResponse {
  queuedTickers: number
  alreadyRunning: boolean
}

export interface SecuritySettings {
  allowedOrigins: string[]
  secureCookies: boolean
}

export interface SessionResponse {
  id: number
  userAgent?: string
  ipPrefix?: string
  createdAt: string
  lastUsedAt: string
  expiresAt: string
  trustedFor2fa: boolean
  current: boolean
}

export interface SetPasswordRequest {
  newPassword?: string | null
}

export interface SettingsImportRequest {
  privatePem?: string | null
}

export interface SettingsKeypairResponse {
  publicKeyPem: string
  regenerated: boolean
}

export interface SettingsResponse {
  security: SecuritySettings
  enableBanking: EnableBankingView
  integrations: Record<string, boolean>
  ai: AiSettings
  syncSchedule: SyncScheduleSettings
}

export interface SettingsSecurityRequest {
  allowedOrigins?: (string | null)[] | null
  secureCookies?: boolean
}

export interface SetupImportRequest {
  privatePem?: string | null
}

export interface SetupKeypairResponse {
  publicKeyPem: string
  regenerated: boolean
}

export interface SetupSecurityRequest {
  allowedOrigins?: (string | null)[] | null
  secureCookies?: boolean
}

export type SetupState = 'PENDING_ADMIN' | 'IN_PROGRESS' | 'COMPLETE'

export interface SetupStatusResponse {
  state: SetupState
  needsSetup: boolean
  integrations: Integrations
  /** Optional: the wizard's separate client has no demo adapter. */
  sso: SsoInfo
  /** ISO 4217 code of the instance's converted totals. Absent from a backend older than #849. */
  referenceCurrency: string
  /** An archive import staged from the first screen: `pending`, `done` or `failed` with a code. */
  archiveImport?: ImportStatus
}

export interface ShareRequest {
  memberId?: number | null
  sharePercent?: number | null
}

export interface SharedAccountInfo {
  id: number
  ownerName: string
  name: string
  type: string
  currency: string
  balance: number
  balanceEur: number
}

export interface SharedGoalInfo {
  id: number
  ownerName: string
  name: string
  targetAmount?: number
  currentTotal: number
  contributions: ContributionInfo[]
}

export type SharingLevel = 'ALL' | 'NONE' | 'MANUAL'

export interface SharingSettingsRequest {
  resourceType?: string | null
  sharingLevel?: SharingLevel | null
  sharedResourceIds?: (number | null)[] | null
}

export interface SharingSettingsResponse {
  resourceType: string
  sharingLevel: SharingLevel
  sharedResourceIds: number[]
}

/**
 * Stable failure codes the connector sidecars return in their `detail` field, persisted on each
 * `*_session.last_sync_error` column. Variant names are the persisted and wire values: never
 * rename one. Which codes a given bank may emit is declared by [`SidecarBank`].
 */
export type SidecarErrorCode = 'INVALID_CREDENTIALS' | 'INVALID_OTP' | 'MFA_INVALID' | 'AUTH_ATTEMPT_EXPIRED' | 'SESSION_EXPIRED' | 'APP_VALIDATION_TIMEOUT' | 'APP_VALIDATION_CANCELLED' | 'CAPTCHA_BLOCKED' | 'FRAUD_ACK_REQUIRED' | 'IDENTITY_SELECTION_UNSUPPORTED' | 'MFA_TYPE_UNSUPPORTED' | 'ACTION_REQUIRED' | 'INVESTOR_PROFILE_REQUIRED' | 'FIRST_VISIT_PENDING' | 'EMAIL_UNREACHABLE' | 'ACCOUNT_INACTIVE' | 'RATE_LIMITED' | 'MULTIPLE_CONTRACTS' | 'KEYPAD_CHANGED' | 'KEYPAD_EXPIRED' | 'INVALID_POSITIONS' | 'INVALID_SESSION_STATE' | 'PORTFOLIO_INCOMPLETE' | 'UPSTREAM_FORMAT_CHANGED' | 'UPSTREAM_UNAVAILABLE' | 'INVALID_DATA' | 'INTERNAL_ERROR'

export interface SidecarIssue {
  code: IssueCode
  sidecar: string
  /** Always present, null when no base is declared. */
  expectedBase: string | null
}

/** SidecarSyncStatus: the lifecycle of one sync, stored in `sync_status`. */
export type SidecarSyncStatus = 'IDLE' | 'QUEUED' | 'RUNNING' | 'SUCCESS' | 'FAILED'

/**
 * A bank-sidecar transaction in the common shape used by cash-account importers. Every field may
 * be absent; importers skip a row without date or amount.
 */
export interface SidecarTransaction {
  externalId: string | null
  date: string | null
  description: string | null
  amount: number | null
  counterparty: string | null
  kind: string | null
  /**
   * The leg's own currency when the sidecar reports one; None means the account's. A Revolut
   * exchange leg can be in another currency than the pocket it is listed on.
   */
  currency: string | null
}

export interface SignInMethodsResponse {
  hasPassword: boolean
  mfaEnabled: boolean
  identities: LinkedIdentity[]
  ssoEnabled: boolean
  providerName: string
  adminGroupManaged: boolean
}

export interface SimplefinAccountResponse {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listCollapsed: boolean
  cardNature?: CardNature
  contract?: SimplefinContractResponse
  institution?: SimplefinInstitutionResponse
}

export interface SimplefinConnectRequest {
  token?: string | null
}

/** SimplefinConnectionStatusResponse. The access URL itself is never returned. */
export interface SimplefinConnectionStatus {
  connected: boolean
  connectionId?: number
  status?: string
  lastSyncedAt?: string
  maskedToken?: string
}

export interface SimplefinContractResponse {
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

/** The bank behind an aggregator account; the domain itself is never exposed. */
export interface SimplefinInstitutionResponse {
  name: string
  hasLogo: boolean
}

export interface Simulation {
  monthlyPayment: number
  months: number
  totalInterest: number
  totalCost: number
}

/**
 * An account the dashboard lists that the last sync neither imported nor refreshed, as stored
 * on the session. Only an unreadable account carries its external id.
 */
export interface SkippedAccount {
  kind: SkippedKind
  reason: string
  externalId: string | null
}

export type SkippedKind = 'PER_UNREADABLE' | 'ACCOUNT_UNREADABLE' | 'THIRD_PARTY'

/**
 * One skipped account as the Sync tab shows it: an unreadable one is named from the member's own
 * account, never by its BoursoBank id.
 */
export interface SkippedView {
  kind: SkippedKind
  reason: string
  /** The member's own account an unreadable one keeps stale; `null` when it is not in Picsou. */
  accountName: string | null
  lastSyncedAt: string | null
}

/**
 * One bar of a breakdown, with the holdings behind it.
 *
 * Distinct from WeightedSlice, which is shared with the single-security insight modal where a
 * contributor means nothing.
 */
export interface Slice {
  label: string
  percent: number
  valueEur: number
  contributors: Contributor[]
  /** The real number of holdings, which exceeds contributors.length once the tail is folded. */
  contributorCount: number
}

export interface SnapshotRequest {
  balance?: number | null
  date?: string | null
}

/** A balance_snapshot row as Jackson writes the entity. */
export interface SnapshotResponse {
  id: number
  date: string
  balance: number
  investedAmount: number
  createdAt: string
  source: SnapshotSource
  nativeBalance?: number
  statementEnteredAt?: string
}

export type SnapshotSource = 'MANUAL' | 'DERIVED'

export interface SofidyCompleteRequest {
  processId?: string | null
  code?: string | null
}

export interface SofidyInitiateRequest {
  associateCode?: string | null
  password?: string | null
}

/**
 * What the panel shows after /auth/initiate, with the session status folded in: the panel
 * writes this answer straight into its status cache.
 */
export interface SofidyInitiateResponse {
  processId?: string
  mfaRequired: boolean
  mfaType?: string
  isActive: boolean
  syncStatus: SidecarSyncStatus
  lastSyncError?: SidecarErrorCode
  lastSyncStartedAt?: string
  lastSyncCompletedAt?: string
  lastSuccessfulSyncAt?: string
}

export interface SpendingByCategoryResponse {
  period: CashflowPeriod
  from: string
  to: string
  totalExpense: number
  categories: CategorySpend[]
}

/**
 * A single category's transactions over the period (the spending drill page). When the
 * category is a parent, `total`/`count`/`transactions` span its whole subtree and `children`
 * carries the per-child rollup; for a leaf category `children` is empty.
 */
export interface SpendingDetailResponse {
  categoryId: number
  slug?: string
  name: string
  color: string
  icon?: string
  period: CashflowPeriod
  from: string
  to: string
  /** signed sum */
  total: number
  count: number
  transactions: TransactionResponse[]
  children: ChildSpend[]
}

export interface SsoInfo {
  enabled: boolean
  providerName: string
  adminBootstrap: boolean
}

export interface SsoInfoResponse {
  enabled: boolean
  providerName: string
}

/** Louve's consent page, where the browser goes next. */
export interface StartResponse {
  authorizeUrl: string
}

/** A contract the sidecar saw but Picsou does not import, as stored on the session row. */
export interface StoredUnsupported {
  externalId: string | null
  familyCode: string | null
  subFamilyCode: string | null
}

/** SyncProgress: the snapshot GET /api/revolut/sync/progress answers. */
export interface SyncProgress {
  running: boolean
  phase?: string
  elapsedSeconds?: number
  remainingSeconds?: number
  accountsFound?: number
  done: boolean
  error?: string
  /** Stable code for `error` when the UI translates it (e.g. `HUMAN_VERIFICATION_REQUIRED`). */
  errorCode?: string
  discovered: DiscoveredRevolutAccount[]
}

export interface SyncResponse {
  contracts: number
}

export interface SyncScheduleRequest {
  times?: (string | null)[] | null
}

export interface SyncScheduleSettings {
  times: string[]
  timezone: string
}

export interface TestResponse {
  ok: boolean
  code: string
  hint: string
}

export interface TickerRealized {
  ticker: string
  name?: string
  realized: number
  quantitySold: number
  proceeds: number
  costBasis: number
  warning: boolean
}

export interface TierAccount {
  accountId: number
  name: string
  color: string
  valueEur: number
  grossValueEur?: number
}

/** Only the four investment tiers appear; the cushion is measured in euros, not as a share. */
export interface TierLine {
  tier: WealthTier
  valueEur: number
  actualPercent: number
  targetPercent: number
  /** What the target percentage is worth today — a gap in euros is actionable, points are not. */
  targetEur: number
  gapPercent: number
  accounts: TierAccount[]
}

export interface TierShare {
  tier: WealthTier
  valueEur: number
  percent: number
  targetPercent?: number
}

/**
 * The stored token set. redirect_uri names the registration client_id belongs to, so a refused
 * client can be forgotten. Field order is Java's.
 */
export interface TokenState {
  v: number
  clientId: string
  redirectUri: string
  accessToken: string
  refreshToken: string
  expiresAt: number
}

export interface TradeRepublicAuthInitResponse {
  processId: string
  flow?: string
  /** How long the member has to confirm in the app. */
  countdownInSeconds?: number
  /**
   * On the clock of `connected_at`: a page whose `complete` answer is lost tells by it the
   * session this login stored from an older one, which stays active until then (#1476).
   */
  startedAt: string
}

/** `tan`: a 4-digit code, a 6-digit authenticator code, or absent for the in-app confirmation. */
export interface TradeRepublicCompleteRequest {
  processId?: string | null
  tan?: string | null
}

/** The PIN is a 4-digit code or a password: any non-empty string up to 128 characters. */
export interface TradeRepublicInitiateRequest {
  phoneNumber?: string | null
  pin?: string | null
}

/** SessionStatusResponse of Trade Republic: no expiry, the masked phone instead. */
export interface TradeRepublicSessionStatusResponse {
  isActive: boolean
  syncStatus: SidecarSyncStatus
  lastSyncStartedAt?: string
  lastSyncCompletedAt?: string
  lastSuccessfulSyncAt?: string
  lastSyncError?: SidecarErrorCode
  maskedPhone?: string
  /** When the member's login stored this session. A sync never moves it. */
  connectedAt?: string
}

/** The TransactionRequest body of the manual-entry endpoints. */
export interface TransactionRequest {
  /** ISO date "YYYY-MM-DD" */
  date?: string | null
  description?: string | null
  /** signed: positive=deposit, negative=withdrawal */
  amount?: number | null
  txType?: TransactionType | null
  ticker?: string | null
  name?: string | null
  quantity?: number | null
  pricePerUnit?: number | null
  currency?: string | null
  categoryId?: number | null
  /** per-trade fees, folded into the PMP cost basis */
  fees?: number | null
}

/**
 * TransactionResponse: a transaction as the API returns it (nulls omitted, as Jackson's
 * non_null inclusion does).
 */
export interface TransactionResponse {
  id: number
  date: string
  description: string
  amount: number
  type?: string
  /** The bank's own free-text category, kept from the import; not the Budget's category. */
  category?: string
  nativeCurrency: string
  createdAt: string
  isManual: boolean
  /** Omitted from the JSON for a plain cash movement (`non_null`). */
  txType?: TransactionType
  ticker?: string
  name?: string
  quantity?: number
  pricePerUnit?: number
  categoryId?: number
  /** The Budget category's name, sent with `categoryId`. */
  categoryName?: string
  counterparty?: string
  /** Clean merchant name derived offline from the raw bank fields (null until enriched). */
  merchantLabel?: string
  /** Matched brand id from the offline knowledge base, or null. */
  merchantBrandId?: number
  /** AI-proposed category id pending the member's confirmation, or null when there is no suggestion. */
  aiSuggestedCategoryId?: number
  /** Self-reported confidence (0–100) attached to the AI suggestion, or null. */
  aiConfidence?: number
  /** Account the transaction belongs to (populated by cross-account endpoints). */
  accountId: number
  accountName: string
  /** Per-trade broker fees folded into the PMP cost basis (null when none recorded). */
  fees?: number
  /**
   * Shown on its account only, excluded from the budget: a CORUM Life contract operation, an
   * investment wrapper's internal move, or an immediate-debit card's purchase (#667).
   */
  budgetNeutral: boolean
  /** The peer loan this row belongs to, if any: hides the link actions, links to the loan. */
  peerLoanLink?: PeerLoanLink
}

export type TransactionType = 'DEPOSIT' | 'WITHDRAWAL' | 'BUY' | 'SELL' | 'DIVIDEND' | 'FEE' | 'INTEREST'

export interface TransferActualAccountMapping {
  sourceId?: string | null
  action?: ActualAccountAction | null
  targetAccountId?: number | null
  newAccount?: TransferActualNewAccountDetails | null
}

export interface TransferActualAccountPreview {
  sourceId: string
  name: string
  offBudget: boolean
  closed: boolean
  suggestedType: AccountType
  balance: number
  transactionCount: number
  /** The Picsou account an earlier import created for this source, if any. */
  importedAccountId?: number
}

/**
 * AccountResponse.from(account, account.currentBalance): the plain row, without the
 * real-estate, debt, savings, SCPI or viewer overlays the accounts page adds.
 */
export interface TransferActualAccountResponse {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listCollapsed: boolean
  cardNature?: CardNature
  contract?: ActualAccountContractResponse
  institution?: TransferActualInstitutionResponse
}

export interface TransferActualInstitutionResponse {
  name: string
  hasLogo: boolean
}

export interface TransferActualNewAccountDetails {
  name?: string | null
  type?: AccountType | null
  provider?: string | null
  currency?: string | null
  color?: string | null
}

export interface TransferActualPreviewResponse {
  fileToken: string
  /** The budget's own currency, or null when the file does not record one. */
  currency?: string
  accounts: TransferActualAccountPreview[]
  categories: ActualCategoryPreview[]
  existingAccounts: TransferActualAccountResponse[]
  /** Existing accounts any Actual import created; each is offered only to its own source account. */
  actualAccountIds: number[]
  existingCategories: ActualCategoryResponse[]
  sampleTransactions: ActualTransactionPreview[]
  totalTransactions: number
  transferTransactions: number
}

export interface TransferCsvImportPreviewResponse {
  fileToken: string
  detectedColumns: string[]
  sampleRows: string[][]
  totalRows: number
  hasHeaderRow: boolean
  dialect: DialectDto
  suggestedMapping: ColumnMapping
  mode: ImportMode
}

export interface TransferFinaryAccountMapping {
  finaryId?: string
  finaryName?: string
  finaryCategory?: string
  action?: TransferFinaryMappingAction
  targetAccountId?: number
  newAccount?: TransferFinaryNewAccountDetails
}

export interface TransferFinaryAccountPreview {
  finaryId: string
  finaryName: string
  finaryInstitution: string
  finaryCategory: string
  suggestedType: AccountType
  currentBalance: JavaDoubleJavaDouble
  nativeCurrency: string
  transactionCount: number
}

/**
 * AccountResponse.from(account, account.getCurrentBalance()): no viewer, display or
 * per-type overlays.
 */
export interface TransferFinaryAccountResponse {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listCollapsed: boolean
  cardNature?: CardNature
  contract?: FinaryContractResponse
  institution?: TransferFinaryInstitutionResponse
}

export interface TransferFinaryImportResultResponse {
  accountsCreated: number
  accountsMapped: number
  accountsSkipped: number
  snapshotsCreated: number
  transactionsImported: number
  importedAccounts: TransferFinaryImportedAccountSummary[]
}

export interface TransferFinaryImportedAccountSummary {
  id: number
  name: string
  type: AccountType
  currentBalance: JavaDoubleJavaDouble
  color: string
}

export interface TransferFinaryInstitutionResponse {
  name: string
  hasLogo: boolean
}

export type TransferFinaryMappingAction = 'SKIP' | 'MAP_EXISTING' | 'CREATE_NEW'

export interface TransferFinaryNewAccountDetails {
  name?: string
  type?: AccountType
  provider?: string
  currency?: string
  color?: string
}

export interface TransferFinaryPreviewResponse {
  accounts: TransferFinaryAccountPreview[]
  existingPicsouAccounts: TransferFinaryAccountResponse[]
  totalTransactionCount: number
  fileToken: string
  autoMapped: boolean
  suggestedMappings: TransferFinaryAccountMapping[]
}

/** A holding a breakdown could not fully place, with what the editor needs to fix it. */
export interface UnclassifiedLine {
  ticker: string
  isin?: string
  name?: string
  /** An owned account holding it — the write is account-scoped because ownership authorises it. */
  accountId?: number
  accountName?: string
  valueEur: number
  sectorMissing: boolean
  countryMissing: boolean
  /** False means no provider lookup has run yet, so a refresh may still fix it on its own. */
  profileLooked: boolean
}

export type UnclassifiedReason = 'NO_PROFILE' | 'LOOKUP_FAILED' | 'NO_DATA' | 'INCOMPLETE_COMPOSITION'

export type Unit = 'GRAM' | 'COIN'

/** A line without a price over a period the history would otherwise have drawn. */
export interface UnpricedLine {
  ticker: string
  name?: string
  from: string
  to: string
}

/** UnsupportedContract as the status shows it. */
export interface UnsupportedContract {
  externalId: string
  familyCode?: string
  subFamilyCode?: string
}

/** UpcomingDividendResponse. */
export interface UpcomingDividendResponse {
  /** Deterministic: SOURCE:accountId:ticker-or-isin-or-'-':expectedDate */
  id: string
  source: Origin
  accountId: number
  accountName: string
  /** Null for an SCPI that has no ticker. */
  ticker?: string
  /** Holding name, or the account name for an SCPI. */
  name: string
  /** HOLDING: projected ex-date. SCPI: projected payment date. */
  expectedDate: string
  /**
   * Null on an announced line when no cadence was learned. The UI omits the
   * badge rather than inventing one.
   */
  cadence?: Cadence
  basis: Basis
  quantity: number
  amountPerShare: number
  currency: string
  /** quantity * amountPerShare * fx * member ownership share, already in euros. */
  amountEur: number
  /** True only for an SCPI whose dividend policy is REINVEST. */
  reinvested: boolean
  accountType: AccountType
  countsInBudget: boolean
  /**
   * HOLDING: the projected ex-date, equal to `expectedDate`.
   * SCPI: null — a declared distribution has a payment date, not an ex-date.
   */
  exDate?: string
  /**
   * HOLDING: ex-date plus a lag learned from the member's own DIVIDEND transactions,
   * or null when nothing was learned. SCPI: the projected payment date (`expectedDate`).
   * Never a made-up default lag.
   */
  paymentDate?: string
  /** True when the payment date was derived (learned lag or the SCPI declared rule). */
  paymentDateEstimated: boolean
  /** `amountPerShare` converted to euros. The row total stays `amountEur`. */
  amountPerShareEur: number
}

export interface UpcomingInstalment extends InstalmentView {
  loanId: number
  name: string
  product: LoanProduct
}

/** The body every successful sign-in returns, in the Java HashMap's order. */
export interface UserPayload {
  role: string
  displayName: string
  username: string
  memberId: number
}

export interface UsernameResponse {
  username: string
}

export type ValuationConfidence = 'HIGH' | 'MEDIUM' | 'LOW'

/** RealEstateController.ValuationHistoryEntry. */
export interface ValuationHistoryEntry {
  valuedAt: string
  estimatedValue: number
  lowValue?: number
  highValue?: number
  pricePerSqm?: number
  provider: string
  confidence?: string
  sampleSize?: number
  sourceYear?: number
}

export type ValuationMode = 'ESTIMATED' | 'MANUAL'

export type ValuationStatus = 'OK' | 'UNSUPPORTED_AREA' | 'NOT_ESTIMABLE' | 'INCOMPLETE_DATA' | 'GEOCODING_FAILED' | 'NO_COMPARABLE_DATA' | 'PROVIDER_UNAVAILABLE'

/** The size of the client's screen, for the sidecar's virtual display (the sidecar clamps it). */
export interface Viewport {
  width: number
  height: number
}

export interface VisibilityRequest {
  hidden?: boolean
}

export interface WalletStatusResponse {
  id: number
  chain: Chain
  address: string
  label?: string
  lastSyncedAt?: string
}

export interface WalletsAccountResponse {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  savingsConfig?: WalletsSavingsConfig
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listPosition?: number
  listCollapsed: boolean
  cardNature?: CardNature
  contract?: WalletsContractResponse
  institution?: WalletsInstitutionResponse
}

/** AccountContractResponse: what a provider reports about the contract. */
export interface WalletsContractResponse {
  paidInEur?: number
  netInvestedEur?: number
  scheduledPaymentEur?: number
  scheduledPaymentCadence?: RecurringCadence
}

export interface WalletsInstitutionResponse {
  name: string
  hasLogo: boolean
}

export interface WalletsSavingsConfig {
  product: string
  annualRate: number
  rateBasis: string
  taxRatePct?: number
  ceiling?: number
}

export interface Warning {
  reason: WarningReason
  count: number
}

/** Rows a re-import leaves in place on an append-only account (one the user created). */
export type WarningReason = 'KEPT_MISSING' | 'KEPT_MOVED'

/** DashboardResponse.AccountPoint. */
export interface WealthHistoryAccountPoint {
  total: number
  invested?: number
  pnl?: number
}

/** DashboardResponse.NetWorthPoint; accounts is set only by a split history. */
export interface WealthHistoryNetWorthPoint {
  date: string
  total: number
  invested?: number
  pnl?: number
  accounts?: Record<number, WealthHistoryAccountPoint>
}

export interface WealthPyramidResponse {
  totalAssetsEur: number
  allocatableEur: number
  safetyNet: SafetyNet
  tiers: TierLine[]
  score: Score
  alerts: Alert[]
}

export type WealthTier = 'SAFETY_NET' | 'REAL_ESTATE' | 'EQUITY' | 'CRYPTO' | 'ALTERNATIVE'

/** AuthInitResponse: the pending challenge, if the login needs a second factor. */
export interface WebAuthInitResponse {
  processId?: string
  mfaRequired: boolean
  mfaType?: string
}

/** `bankSessionRevoked` is always false: only Picsou's stored copy is deleted. */
export interface WebDeleteResponse {
  removed: boolean
  bankSessionRevoked: boolean
  message: string
}

/** The second factor is always Sécur'Pass: a human approves it on the phone. */
export interface WebKeypadResponse {
  processId: string
  status: string
}

/** SessionStatusResponse of most sidecar banks. */
export interface WebSessionStatusResponse {
  isActive: boolean
  expiresAt?: string
  syncStatus: SidecarSyncStatus
  lastSyncStartedAt?: string
  lastSyncCompletedAt?: string
  lastSuccessfulSyncAt?: string
  lastSyncError?: SidecarErrorCode
  /** Present and `true` for connectors that offer the remote-browser sign-in. */
  webviewLoginSupported?: boolean
  /**
   * AMEX on server and Docker installs only: whether the member stored a login that lets the
   * sync log in again by itself. Never the login or the password.
   */
  autoReconnect?: boolean
}

/** WeightedSlice: a company, country or sector and its weight in percent. */
export interface WeightedSlice {
  label: string
  percent: number
}

export interface WiseAccountsAccountResponse {
  id: number
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number
  lastSyncedAt?: string
  isManual: boolean
  color: string
  ticker?: string
  logoUrl?: string
  logoKey?: string
  createdAt: string
  openedAt?: string
  savingsConfig?: AccountsSavingsConfig
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  parentAccountId?: number
  hidden: boolean
  listCollapsed: boolean
  cardNature?: CardNature
  contract?: AccountsAccountContract
  institution?: AccountsInstitution
}

export interface WiseConnectRequest {
  token?: string | null
}

/** WiseConnectionStatusResponse. The token itself is never returned. */
export interface WiseConnectionStatus {
  connected: boolean
  connectionId?: number
  status?: string
  lastSyncedAt?: string
  maskedToken?: string
}

export interface YomoniConnectionStatusResponse {
  connected: boolean
  status: string | null
  lastSyncedAt: string | null
}
