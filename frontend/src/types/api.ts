import type * as Gen from '@/types/api.gen'
import type { Refine, Needs } from '@/types/refine'
export type PreciousMetalProduct = Gen.ProductResponse

export type AccountType = Gen.AccountType

export type PropertyKind = 'HOUSE' | 'APARTMENT' | 'BUILDING' | 'LAND' | 'PARKING' | 'COMMERCIAL'

export type PropertyCategory = Gen.PropertyCategory

export type ValuationMode = Gen.ValuationMode

export type ValuationConfidence = Gen.ValuationConfidence

export type RealEstateMetadata = Refine<
  Gen.RealEstateMetadataResponse,
  { propertyKind?: PropertyKind; category?: PropertyCategory }
>

export type PropertyValuation = Gen.PropertyValuationResponse

export type Ownership = Gen.OwnershipResponse

export type OwnershipRequest = Needs<Gen.OwnershipRequest, 'shares'>

export type DividendPolicy = 'CASH' | 'REINVEST'
type ScpiValuationStatus = 'OK' | 'PRICE_INCOMPLETE'

/** How often a declared annual SCPI distribution is paid. Null means no forecast. */
export type DistributionFrequency = 'MONTHLY' | 'QUARTERLY'

export type UpcomingDividend = Gen.UpcomingDividendResponse

export type ScpiPosition = Refine<
  Gen.ScpiPositionResponse,
  {
    dividendPolicy: DividendPolicy
    valuationStatus: ScpiValuationStatus
    distributionFrequency?: DistributionFrequency
  }
>

/** What the latest CORUM, Sofidy or Louve Invest sync did with one fund (GH issue #232). */
export type ScpiFundOutcome =
  | 'CREATED'
  | 'LINKED'
  | 'UPDATED'
  | 'PRICE_INCOMPLETE'
  | 'AMBIGUOUS'
  | 'IGNORED'
  | 'MISSING_AT_PROVIDER'
  /** Louve Invest: a nue-propriété or usufruct line, not valued as full ownership. */
  | 'UNSUPPORTED_OWNERSHIP'

export type ScpiProvider = 'CORUM' | 'SOFIDY' | 'LOUVE'

export type ScpiFund = Refine<
  Gen.ScpiFundResponse,
  { provider: ScpiProvider; lastOutcome?: ScpiFundOutcome }
>

export interface ScpiPositionRequest {
  isin?: string | null
  managementCompany?: string | null
  /** Links this account to one fund of a CORUM contract, so a sync can fill it. */
  corumFundCode?: string | null
  /** Links this account to one fund of a Sofidy portfolio, so a sync can fill it. */
  sofidyFundCode?: string | null
  /** Links this account to one Louve Invest fund (its `scpiUrlId`), so a sync can fill it. */
  louveFundCode?: string | null
  shareCount: number
  subscriptionPriceEur?: number | null
  withdrawalPriceEur?: number | null
  dividendPolicy?: DividendPolicy
  jouissanceDate?: string | null
  /**
   * Omitted leaves the stored value, the same rule as a fund code.
   * Null clears it: a number has no blank string, and the form sends null for none.
   * Must be >= 0 when set.
   */
  annualDistributionPerShareEur?: number | null
  /** Omitted leaves the stored frequency. Null clears it, same rule as the amount. */
  distributionFrequency?: DistributionFrequency | null
}

type ScpiPaperLine = Refine<Gen.PaperLine, { valuationStatus?: ScpiValuationStatus }>

export type RealEstatePropertyLine = Refine<
  Gen.PropertyLine,
  { valuationMode: ValuationMode; lastConfidence?: ValuationConfidence }
>

export type RealEstateSummary = Refine<
  Gen.RealEstateSummaryResponse,
  { properties: RealEstatePropertyLine[]; paper: ScpiPaperLine[] }
>

export type GeocodeSuggestion = Gen.GeocodeSuggestion

export type DebtInfo = Gen.DebtResponse

export type DeletedAccount = Gen.DeletedAccountResponse

export type Account = Refine<
  Gen.AccountsAccountResponse,
  { realEstate?: RealEstateMetadata; savingsConfig?: SavingsConfig; scpi?: ScpiPosition }
>

export type AccountRequest = Needs<Gen.AccountRequest, 'name' | 'type' | 'currency' | 'isManual'>

export type RealEstateMetadataRequest = Needs<Gen.RealEstateMetadataRequest, 'purchasePrice'>

export type DebtRequest = Needs<Gen.DebtRequest, 'borrowedAmount'>

// ─── Savings livrets ─────────────────────────────────────────────────────────

export type SavingsProduct = Gen.SavingsProduct
export type RateBasis = Gen.RateBasis

export type SavingsConfig = Refine<
  Gen.SavingsConfigDto,
  { product: SavingsProduct; rateBasis: RateBasis }
>

export type SavingsConfigRequest = Needs<
  Gen.SavingsConfigRequest,
  'product' | 'annualRate' | 'rateBasis',
  'taxRatePct' | 'ceiling'
>

export type SavingsInterestProjection = Gen.SavingsInterestProjection

export type SavingsSuggestion = Gen.SavingsSuggestionResponse

export type LoanInstallment = Gen.LoanInstallment

export type LoanSummary = Gen.LoansLoanSummary

export type LoanScheduleResponse = Gen.LoanScheduleResponse

// ─── Peer loans (receivables between individuals) ─────────────────────────────

export type PeerLoanRepayment = Gen.PeerLoanRepaymentResponse

export type PeerLoanRatePeriod = Gen.PeerLoanRatePeriod

export type PeerLoanTermsRequest = Needs<
  Gen.PeerLoanTermsRequest,
  'principal' | 'lentAt' | 'linkedAccountId'
>

export type PeerLoanFromTransactionRequest = Needs<
  Gen.PeerLoanFromTransactionRequest,
  'transactionId'
>

export type PeerLoanRepaymentFromTransactionRequest = Needs<
  Gen.PeerLoanRepaymentFromTransactionRequest,
  'transactionId'
>

export type PeerLoanOpen = Gen.PeerLoanOpenResponse

export type PeerLoanRepaymentRequest = Needs<Gen.PeerLoanRepaymentRequest, 'paidOn' | 'amount'>

export type PeerLoanSimulationRequest = Needs<Gen.PeerLoanSimulationRequest, 'principal'>

export type PeerLoanSimulationResponse = Gen.PeerLoanSimulationResponse

export type PeerLoanDetail = Gen.PeerLoanDetailResponse

export type PeerLoanOverviewEntry = Gen.LoanEntry

export type PeerLoansOverview = Gen.PeerLoansOverviewResponse

export type BalanceSnapshot = Gen.SnapshotResponse

export type GoalType = Gen.GoalType

export type GoalProgress = Refine<Gen.GoalProgressResponse, { accounts: Account[] }>

export type GoalRequest = Needs<
  Gen.GoalRequest,
  'name' | 'type' | 'allocations' | 'accountIds',
  'targetAmount' | 'deadline' | 'monthlyAmount' | 'expectedReturn' | 'startDate' | 'endDate'
>

// --- Analysis: wealth projection ---

export type ProjectionPoint = Gen.Point

export type ProjectionScenario = Refine<
  Gen.Scenario,
  { key: 'PESSIMISTIC' | 'CAUTIOUS' | 'REFERENCE' | 'OPTIMISTIC' }
>

export type AllocationPoint = Gen.AllocationPoint

export type Projection = Refine<Gen.ProjectionResponse, { scenarios: ProjectionScenario[] }>

export type GoalMonthEntry = Gen.GoalMonthEntryResponse

export type DashboardLiability = Gen.LiabilityEntry

export type DashboardDistributionItem = Gen.DistributionItem

export type DashboardData = Refine<Gen.DashboardResponse, { goalSummaries: GoalProgress[] }>

export type Institution = Gen.InstitutionData

export type HoldingResponse = Gen.HoldingResponse

// --- Security insight (asset type + ETF composition) ---
type AssetType = 'ETF' | 'STOCK' | 'CRYPTO' | 'UNKNOWN'

export type WeightedSlice = Gen.WeightedSlice

export type SecurityInsight = Refine<Gen.SecurityInsightResponse, { assetType: AssetType }>

/**
 * Crypto exchanges, in the order the pickers show them.
 *
 * Mirrors the backend `com.picsou.model.ExchangeType` enum *and* its `CryptoExchangePort` beans —
 * there is no codegen between them, so adding an exchange means editing both sides in the same
 * change. The credential flags and region codes mirror the adapter's requirements.
 * `CryptoExchangeSyncService` returns 400 for missing or unexpected credentials.
 */
export const SUPPORTED_EXCHANGES = [
  {
    type: 'BINANCE',
    requiresApiSecret: true,
    requiresApiPassphrase: false,
    regions: [] as readonly string[],
  },
  {
    type: 'KRAKEN',
    requiresApiSecret: true,
    requiresApiPassphrase: false,
    regions: [] as readonly string[],
  },
  {
    type: 'MERIA',
    requiresApiSecret: false,
    requiresApiPassphrase: false,
    regions: [] as readonly string[],
  },
  {
    type: 'OKX',
    requiresApiSecret: true,
    requiresApiPassphrase: true,
    regions: ['GLOBAL', 'EEA', 'US'] as readonly string[],
  },
] as const

export type ExchangeType = (typeof SUPPORTED_EXCHANGES)[number]['type']

export type AddCryptoExchangeRequest = Needs<Gen.AddExchangeRequest, 'type' | 'apiKey'>

/** Whether the exchange needs an API secret on top of its API key. */
export function exchangeRequiresApiSecret(type: ExchangeType): boolean {
  return SUPPORTED_EXCHANGES.find((exchange) => exchange.type === type)?.requiresApiSecret ?? true
}

/** Whether the exchange needs an API passphrase. */
export function exchangeRequiresApiPassphrase(type: ExchangeType): boolean {
  return (
    SUPPORTED_EXCHANGES.find((exchange) => exchange.type === type)?.requiresApiPassphrase ?? false
  )
}
/**
 * On-chain wallet chains, in the order the pickers show them.
 *
 * Mirrors the backend `com.picsou.model.Chain` enum — there is no codegen between the two, so
 * adding a chain means editing both in the same change. The backend side fails fast if you
 * forget the adapter (`WalletSyncService.verifyAdapterCoverage`); on this side a missing entry
 * shows up as a chain that never appears in the picker.
 */
export const SUPPORTED_CHAINS = ['BITCOIN', 'EVM', 'SOLANA'] as const

export type ChainType = (typeof SUPPORTED_CHAINS)[number]
export type FinaryMappingAction = Gen.FinaryMappingAction

export type ExchangePositionResponse = Refine<
  Gen.PositionsExchangePositionResponse,
  { product: 'SPOT' | 'STAKING' | 'LENDING' }
>

export type ExchangeStatus = Refine<Gen.ExchangeStatusResponse, { exchangeType: ExchangeType }>

export type WalletStatus = Gen.WalletStatusResponse

/** Same shape as every sidecar-backed session: a deactivated session reports `SESSION_EXPIRED`. */
export type TrSessionStatus = Gen.TradeRepublicSessionStatusResponse

/**
 * `confirmInApp`: the member confirms the login in the Trade Republic app and `auth/complete`
 * stays open until they do. `otp`: Trade Republic texted a 4-digit code the member types.
 * `authenticator`: the member types the 6-digit code of their authenticator (TOTP) app.
 */
type TrAuthFlow = 'confirmInApp' | 'otp' | 'authenticator'

export type TrAuthInitResponse = Refine<Gen.TradeRepublicAuthInitResponse, { flow?: TrAuthFlow }>

export type AccountDeletionImpact = Gen.DeletionImpact

export type IbkrConnectionStatus = Gen.IbkrConnectionStatusResponse

export type SimplefinConnectionStatus = Gen.SimplefinConnectionStatus

export type WiseConnectionStatus = Gen.WiseConnectionStatus

export type YomoniConnectionStatus = Refine<
  Gen.YomoniConnectionStatusResponse,
  { status: 'CONNECTED' | 'ERROR' | 'REAUTH_REQUIRED' | null }
>

export type YomoniSyncResponse = Gen.SyncResponse

/** What the shared panel and the status poll read from any provider's session status. */
export type SidecarSessionStatus = Omit<Gen.WebSessionStatusResponse, 'expiresAt'> & {
  /** Set by providers that can log in again from stored credentials. */
  canReconnect?: boolean
  /** Set by providers whose login form offers to remember the credentials. Never the credentials. */
  credentialsRemembered?: boolean
}

/** `auth/initiate` answer of a sidecar provider; `MfaType` narrows the second factors it can ask for. */
export type SidecarAuthInitResponse<MfaType extends string = string> = Refine<
  Gen.WebAuthInitResponse,
  { mfaType?: MfaType }
>

export type RevolutSessionStatus = Gen.RevolutStatusResponse

export type RevolutWebviewStartResponse = Refine<
  Gen.RevolutWebviewStartResponse,
  { status: 'WAITING_LOGIN' }
>

export type RevolutWebviewStatusResponse = Refine<
  Gen.RevolutWebviewStatusResponse,
  { status: 'WAITING_LOGIN' | 'FETCHING' | 'SYNCING' | 'DONE' | 'CANCELLED' | 'FAILED' }
>

export type RevolutWebviewCancelResponse = Gen.RevolutWebviewCancelResponse

/** `skipped` comes with `GET /bourso/status` only. */
export type BoursoSessionStatus = Gen.BoursoStatusResponse

/** `mfaType` is always `APP_PUSH` when a second factor is required. */
export type BoursoAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH'>

export type BoursoQrCode = Gen.QrCodeResponse

export type CaisseEpargneSessionStatus = Gen.BpceStatusResponse

export type CaisseEpargneAuthInitResponse = Gen.BpceInitiateResponse

export type CaisseEpargneAuthKeypadResponse = Refine<
  Gen.WebKeypadResponse,
  { status: 'SECURPASS_PENDING' }
>

export type CaisseEpargneAuthCompleteResponse = Gen.CompleteResponse

export type CaisseEpargneDeleteResponse = Gen.KeypadDeleteResponse

/**
 * Banque Populaire runs on the same BPCE platform as Caisse d'Epargne: same login,
 * keypad, Sécur'Pass, payloads and error codes. Only the login adds the regional bank.
 */
export type BanquePopulaireRegion =
  | 'ALSACE_LORRAINE_CHAMPAGNE'
  | 'AQUITAINE_CENTRE_ATLANTIQUE'
  | 'AUVERGNE_RHONE_ALPES'
  | 'BOURGOGNE_FRANCHE_COMTE'
  | 'BRED'
  | 'GRAND_OUEST'
  | 'MEDITERRANEE'
  | 'NORD'
  | 'OCCITANE'
  | 'RIVES_DE_PARIS'
  | 'SUD'
  | 'VAL_DE_FRANCE'
export type BanquePopulaireSessionStatus = CaisseEpargneSessionStatus
/** The BPCE platform's login and status payloads, shared by Caisse d'Epargne and Banque Populaire. */
export type BpceAuthInitResponse = CaisseEpargneAuthInitResponse
export type BpceSessionStatus = CaisseEpargneSessionStatus
export type BanquePopulaireAuthInitResponse = CaisseEpargneAuthInitResponse
export type BanquePopulaireAuthKeypadResponse = CaisseEpargneAuthKeypadResponse
export type BanquePopulaireAuthCompleteResponse = CaisseEpargneAuthCompleteResponse
export type BanquePopulaireDeleteResponse = CaisseEpargneDeleteResponse

// --- La Banque Postale ---

export type LbpSessionStatus = Gen.LbpSessionStatusResponse

export type LbpAuthInitResponse = Gen.LbpInitiateResponse

export type LbpAuthKeypadResponse = Refine<Gen.LbpKeypadResponse, { status: 'APPROVAL_PENDING' }>

export type LbpAuthCompleteResponse = LbpSessionStatus

export type LbpDeleteResponse = Gen.WebDeleteResponse

// --- BNP Paribas / Hello bank! ---

export type BnpBrand = 'bnp' | 'hellobank'

export type BnpSessionStatus = Gen.BnpSessionStatusResponse

export type BnpAuthInitResponse = Gen.BnpInitiateResponse

export type BnpAuthKeypadResponse = Refine<
  Gen.BnpKeypadResponse,
  { status: 'APPROVAL_PENDING' | 'CODE_REQUIRED' }
>

export type BnpAuthCompleteResponse = BnpSessionStatus

export type BnpDeleteResponse = Gen.WebDeleteResponse

type DegiroSessionStatusValue = 'ACTIVE' | 'REAUTH_REQUIRED' | 'FAILED'

export type DegiroSessionStatus = Refine<
  Gen.DegiroSessionStatusResponse,
  { status?: DegiroSessionStatusValue }
>

/**
 * A discriminated union rather than `{ processId: string | null; totpRequired: boolean }`:
 * the /complete endpoint cannot work without a processId, so the TOTP branch must not
 * type-check with a null one. The no-TOTP branch keeps it nullable — the backend has
 * nothing useful to send there and the client never reads it.
 */
export type DegiroAuthInitResponse =
  | { totpRequired: true; processId: string }
  | { totpRequired: false; processId: string | null }

export type BourseDirectSessionStatus = Gen.WebSessionStatusResponse

export type BourseDirectAuthInitResponse = SidecarAuthInitResponse

export type FortuneoSessionStatus = Gen.WebSessionStatusResponse

export type FortuneoAuthInitResponse = SidecarAuthInitResponse

export type AmundiSessionStatus = Gen.WebSessionStatusResponse

export type NatixisSessionStatus = Gen.WebSessionStatusResponse

/** Natixis always asks for a code, typed from an SMS, a voice call or an e-mail. */
export type NatixisAuthInitResponse = SidecarAuthInitResponse<'SMS' | 'VOICE' | 'EMAIL'>

/** La Première Brique: one sign-in call, no second factor; the answer is the session status. */
export type PremiereBriqueSessionStatus = Gen.WebSessionStatusResponse

export type CmesSessionStatus = Gen.WebSessionStatusResponse

/** `mfaType` is `APP_PUSH` for a mobile confirmation, `SMS` for a code to type. */
export type CmesAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH' | 'SMS'>

export type CicSessionStatus = Gen.CicStatusResponse

/** `mfaType` is `APP_PUSH` for a mobile confirmation, `SMS` for a code to type. */
export type CicAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH' | 'SMS'>

/** The site a login of the CIC connector is for: both banks run the same platform. */
export type CicBank = 'CIC' | 'CREDIT_MUTUEL'

/** `mfaType` is `APP_PUSH` when the user must approve in the Mon Épargne app, `SMS` otherwise. */
export type AmundiAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH' | 'SMS'>

// --- American Express ---

/**
 * `autoReconnect` is present only where the remote browser exists: `true` once the member stored credentials so an expired session logs in again.
 * The login and password are never returned.
 */
export type AmexSessionStatus = Gen.WebSessionStatusResponse

export type AmexWebviewStartResponse = Refine<
  Gen.AmexWebviewStartResponse,
  { status: 'WAITING_LOGIN' }
>

export type AmexWebviewStatusResponse = Refine<
  Gen.AmexWebviewStatusResponse,
  { status: 'WAITING_LOGIN' | 'FETCHING' | 'SYNCING' | 'DONE' | 'CANCELLED' | 'FAILED' }
>

export type AmexWebviewCancelResponse = Gen.AmexWebviewCancelResponse

export type SofidySessionStatus = Gen.WebSessionStatusResponse

/**
 * Sofidy always asks for a six-digit code by e-mail, so `mfaRequired` is
 * effectively always true. It is kept because a portal that stopped asking would
 * then work without a change here. No push variant: `mfaType` is null today.
 */
export type SofidyAuthInitResponse = SidecarAuthInitResponse<'EMAIL'>

export type LouveConnectionStatus = Refine<
  Gen.LouveConnectionStatusResponse,
  { status?: 'PENDING' | 'CONNECTED' | 'ERROR' | 'REAUTH_REQUIRED' }
>

export type LouveStartResponse = Gen.StartResponse

export type LouveCallback = Needs<Gen.ControllerCompleteRequest, 'code' | 'state' | 'iss'>

/**
 * `lifeAmbiguousCount`: CORUM Life contracts the last successful sync wrote nowhere, because
 * a manual "CORUM Life" account could not be adopted (several, or holdings typed by hand).
 * `credentialsRemembered`: the member ticked "remember" at login, so an expired session logs in
 * again by itself.
 */
export type CorumSessionStatus = Gen.CorumStatusResponse

export type CorumAuthInitResponse = SidecarAuthInitResponse

export type FinaryPreviewResponse = Gen.FinaryPreviewResponse

export type FinaryConnectionStatus = Gen.FinaryConnectionStatusResponse

export type FinaryAccountMapping = Gen.FinaryAccountMapping

export type FinaryImportRequest = Needs<Gen.FinaryImportRequest, 'mappings' | 'fileToken'>

export type FinaryImportResultResponse = Gen.FinaryImportResultResponse

export type FinaryAutoSyncResponse = Gen.FinaryAutoSyncResponse

export type Transaction = Gen.TransactionResponse

export type TransactionRequest = Needs<
  Gen.TransactionRequest,
  'date' | 'description' | 'amount',
  'txType'
>

// ─── Budget & Cashflow module (mirrors com.picsou.dto.*) ─────────────────────

/** Drives cashflow/envelope/allocation behaviour. Transfers feed only allocation. */
export type CategoryKind = Gen.CategoryKind
export type RuleMatchType = Gen.RuleMatchType
export type RecurringCadence = Gen.RecurringCadence
export type RecurringStatus = Gen.RecurringStatus
export type CashflowPeriod = Gen.CashflowPeriod

export type Category = Gen.CategoriesCategoryResponse

export type CategoryRequest = Needs<Gen.CategoryRequest, 'name' | 'kind'>

export type CategorizationRule = Gen.CategorizationRuleResponse

export type CategorizationRuleRequest = Needs<
  Gen.CategorizationRuleRequest,
  'matchType' | 'pattern' | 'categoryId'
>

export type CategorizeRequest = Needs<Gen.CategorizeRequest, 'createRule', 'categoryId'>

export type RulePreviewRequest = Needs<Gen.RulePreviewRequest, 'matchType' | 'pattern'>

export type RulePreviewResponse = Gen.RulePreviewResult

export type UncategorizedTransaction = Gen.TransactionResponse

export type Budget = Gen.BudgetResponse

export type BudgetRequest = Needs<Gen.BudgetRequest, 'categoryId' | 'monthlyLimit'>

/** How an AI category suggestion is applied. Mirrors the backend AiCategorizationMode enum. */
export type AiCategorizationMode = Gen.AiCategorizationMode

export type BudgetSettings = Gen.BudgetSettingsResponse

export type BudgetSettingsRequest = Needs<
  Gen.BudgetSettingsRequest,
  'cycleStartDay' | 'logoFetchEnabled' | 'aiMode' | 'aiConfidenceThreshold'
>

export type AiJobStatus = Gen.AiJobStatus

export type DiscoveredRevolutAccount = Refine<
  Gen.DiscoveredRevolutAccount,
  { type: 'CHECKING' | 'SAVINGS' }
>

export type SyncProgress = Refine<Gen.SyncProgress, { discovered: DiscoveredRevolutAccount[] }>

export type CashflowResponse = Gen.CashflowResponse

export type FlowNode = Gen.FlowNode

export type FlowLink = Gen.FlowLink

export type CashflowFlowResponse = Gen.CashflowFlowResponse

export type CategorySpend = Gen.CategorySpend

export type SpendingByCategoryResponse = Gen.SpendingByCategoryResponse

export type SpendingDetailResponse = Gen.SpendingDetailResponse

export type AllocationResponse = Gen.AllocationResponse

export type RecurringSeries = Gen.RecurringSeriesResponse

export type RecurringSeriesRequest = Needs<
  Gen.RecurringSeriesRequest,
  'label' | 'expectedAmount' | 'cadence'
>

export type RecurringOccurrence = Gen.RecurringOccurrenceResponse

export type AiCallLog = Gen.AiCallLogResponse

export type AiCallLogPage = Gen.AiCallLogPage

// --- CSV transaction import (two-phase wizard) ---

export type CsvDialectDto = Refine<Gen.DialectDto, { decimal?: 'DOT' | 'COMMA' }>

export type ColumnMappingDto = Gen.ColumnMapping

/**
 * Picked by the account type: trades on an investment account, cash lines everywhere else. A Finary
 * Crypto export is recognised on a crypto account and needs no mapping.
 */
export type TransactionImportMode = Gen.ImportMode

export type TransactionImportPreviewResponse = Refine<
  Gen.TransferCsvImportPreviewResponse,
  { dialect: CsvDialectDto }
>

export type TransactionImportRequest = Refine<
  Needs<
    Gen.CsvImportImportRequest,
    'fileToken' | 'mapping' | 'hasHeaderRow' | 'feesIncludedInAmount' | 'invertSign'
  >,
  { dialect: CsvDialectDto; sideValueMap?: Record<string, string> | null }
>

type ImportRowError = Gen.RowError

export interface TransactionImportResultResponse {
  imported: number
  skipped: number
  errors: ImportRowError[]
  /** Lines the account already held, left out: not errors, not in `skipped`. */
  duplicates: number
}

// --- Crowdfunding loans (La Première Brique) ---

export type CrowdfundingLoan = Gen.CrowdfundingLoansLoanSummary

export type CrowdfundingInstalment = Gen.InstalmentView

export type CrowdfundingLoanDetail = Gen.LoanDetail

export type UpcomingCrowdfundingInstalment = Gen.UpcomingInstalment

export type LoanRepaymentMonth = Gen.MonthRepayment

// --- Realized P&L (closed positions) ---

export type HistoryGap = Gen.UnpricedLine

export type RealizedLot = Gen.ClosedLot

export type RealizedPnlResponse = Gen.RealizedPnlResponse

// --- Analysis: the investment pyramid ---

export type WealthTier = Gen.WealthTier

export type WealthTierLine = Refine<Gen.TierLine, { tier: Exclude<Gen.WealthTier, 'SAFETY_NET'> }>

export type WealthAlert = Refine<
  Gen.Alert,
  { code: 'SINGLE_ASSET_CONCENTRATION' | 'EMPTY_TIER' | 'CUSHION_OVERFUNDED' }
>

export type WealthPyramid = Refine<
  Gen.WealthPyramidResponse,
  { alerts: WealthAlert[]; tiers: WealthTierLine[] }
>

export type AllocationTargets = Gen.AllocationTargetsResponse

export type AllocationTargetsRequest = Gen.AllocationTargetsRequest

export type EssentialExpenseEstimate = Gen.EssentialExpenseEstimateResponse

// --- Analysis: sector and geographic diversification ---

/**
 * What a country breakdown is measuring. An ETF's countries are look-through *exposure*; a
 * directly held share contributes its *domicile*. Once both are present the bar mixes two
 * different quantities, and says so.
 */
type DiversificationBasis = 'EXPOSURE' | 'MIXED'

export type AxisUnclassifiedItem = Gen.AxisUnclassifiedItem

export type DiversificationBreakdown = Refine<Gen.Breakdown, { basis: DiversificationBasis }>

export type DiversificationSlice = Gen.Slice

export type DiversificationSecurity = Gen.SecurityInfo

export type UnclassifiedLine = Gen.UnclassifiedLine

export type Diversification = Refine<
  Gen.DiversificationResponse,
  { sectors: DiversificationBreakdown; countries: DiversificationBreakdown }
>

export type HoldingClassificationRequest = Needs<
  Gen.HoldingClassificationRequest,
  never,
  'wealthTier' | 'sectorKey' | 'countryKey'
>

export type PriceAliasResponse = Gen.PriceAliasResponse

export type HoldingClassificationResponse = Gen.HoldingClassificationResponse

export type HoldingClassificationView = Gen.HoldingClassificationView

export type SecurityProfileRefresh = Gen.SecurityProfileRefreshResponse

// --- Member profile (personal + fiscal context) ---

export type HouseholdStatus = Gen.HouseholdStatus
export type RiskProfile = Gen.RiskProfile

export type MemberProfile = Gen.ProfileResponse

/** A full replacement: a null field clears what was stored. */
export type MemberProfileRequest = Gen.Profile
