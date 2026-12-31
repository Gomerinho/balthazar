import type * as Gen from '@/types/api.gen'
import type { Refine, Needs } from '@/types/refine'
export type PreciousMetalProduct = Gen.ProductResponse

export type PriceRefreshStatus = Gen.PriceRefreshStatus

export type AccountType = Gen.AccountType

export type PropertyKind = Gen.PropertyKind

export type PropertyCategory = Gen.PropertyCategory

export type ValuationMode = Gen.ValuationMode

export type ValuationConfidence = Gen.ValuationConfidence

export type RealEstateMetadata = Gen.RealEstateMetadataResponse

export type PropertyValuation = Gen.PropertyValuationResponse

export type Ownership = Gen.OwnershipResponse

export type OwnershipRequest = Needs<Gen.OwnershipRequest, 'shares'>

export type DividendPolicy = Gen.DividendPolicy

/** How often a declared annual SCPI distribution is paid. Null means no forecast. */
export type DistributionFrequency = Gen.DistributionFrequency

export type UpcomingDividend = Gen.UpcomingDividendResponse

export type ScpiPosition = Gen.ScpiPositionResponse

/** What the latest CORUM, Sofidy or Louve Invest sync did with one fund (GH issue #232). */
export type ScpiFundOutcome = Gen.Outcome

export type ScpiProvider = Gen.Provider

export type ScpiFund = Gen.ScpiFundResponse

export type ScpiPositionRequest = Needs<Gen.ScpiPositionRequest, 'shareCount'>

export type RealEstatePropertyLine = Gen.PropertyLine

export type RealEstateSummary = Gen.RealEstateSummaryResponse

export type GeocodeSuggestion = Gen.GeocodeSuggestion

export type DebtInfo = Gen.DebtResponse

export type DeletedAccount = Gen.DeletedAccountResponse

export type Account = Gen.AccountsAccountResponse

export type AccountRequest = Needs<Gen.AccountRequest, 'name' | 'type' | 'currency' | 'isManual'>

export type RealEstateMetadataRequest = Needs<Gen.RealEstateMetadataRequest, 'purchasePrice'>

export type DebtRequest = Needs<Gen.DebtRequest, 'borrowedAmount'>

// ─── Savings livrets ─────────────────────────────────────────────────────────

export type SavingsProduct = Gen.SavingsProduct
export type RateBasis = Gen.RateBasis

export type SavingsConfig = Gen.SavingsConfigDto

export type SavingsConfigRequest = Needs<
  Gen.SavingsConfigRequest,
  'product' | 'annualRate' | 'rateBasis',
  'taxRatePct' | 'ceiling'
>

export type SavingsInterestProjection = Gen.SavingsInterestProjection

export type SavingsSuggestion = Gen.SavingsSuggestionResponse

export type LoanInstallment = Gen.LoanInstallment

export type LoanSummary = Gen.LoanSummary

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

export type GoalProgress = Gen.GoalProgressResponse

export type GoalRequest = Needs<
  Gen.GoalRequest,
  'name' | 'type' | 'allocations' | 'accountIds',
  'targetAmount' | 'deadline' | 'monthlyAmount' | 'expectedReturn' | 'startDate' | 'endDate'
>

// --- Analysis: wealth projection ---

export type ProjectionPoint = Gen.Point

export type ProjectionScenario = Gen.Scenario

export type AllocationPoint = Gen.AllocationPoint

export type Projection = Gen.ProjectionResponse

export type GoalMonthEntry = Gen.GoalMonthEntryResponse

export type DashboardLiability = Gen.LiabilityEntry

export type DashboardDistributionItem = Gen.DistributionItem

export type DashboardData = Gen.DashboardResponse

export type Institution = Gen.InstitutionData

export type HoldingResponse = Gen.HoldingResponse

// --- Security insight (asset type + ETF composition) ---
export type WeightedSlice = Gen.WeightedSlice

export type SecurityInsight = Gen.SecurityInsightResponse

export type ExchangeType = Gen.ExchangeType

export type AddCryptoExchangeRequest = Needs<Gen.AddExchangeRequest, 'type' | 'apiKey'>

export type ChainType = Gen.Chain

export type FinaryMappingAction = Gen.FinaryMappingAction

/** `product` is as stored: the column takes any text, so a screen must show one it does not know. */
export type ExchangePositionResponse = Gen.ExchangePositionResponse

/** `exchangeType` is as stored: `exchangeName` reads it, a later version's exchange included. */
export type ExchangeStatus = Gen.ExchangeStatusResponse

export type WalletStatus = Gen.WalletStatusResponse

/** Same shape as every sidecar-backed session: a deactivated session reports `SESSION_EXPIRED`. */
export type TrSessionStatus = Gen.TradeRepublicSessionStatusResponse

export type TrAuthInitResponse = Gen.TradeRepublicAuthInitResponse

export type AccountDeletionImpact = Gen.DeletionImpact

export type IbkrConnectionStatus = Gen.IbkrConnectionStatusResponse

export type SimplefinConnectionStatus = Gen.SimplefinConnectionStatus

export type WiseConnectionStatus = Gen.WiseConnectionStatus

/** `status`: no Rust enum, a text column whose CHECK holds these. */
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

/**
 * `auth/initiate` answer of a sidecar provider; `MfaType` narrows the second factors it can ask for.
 * No Rust enum: the name comes from the bank's sidecar, and Rust passes it on.
 */
export type SidecarAuthInitResponse<MfaType extends string = string> = Refine<
  Gen.WebAuthInitResponse,
  { mfaType?: MfaType }
>

export type RevolutSessionStatus = Gen.RevolutStatusResponse

/** `status`, here and below: no Rust enum, the Revolut bridge names it. */
export type RevolutWebviewStartResponse = Refine<
  Gen.WebviewStartResponse,
  { status: 'WAITING_LOGIN' }
>

export type RevolutWebviewStatusResponse = Refine<
  Gen.WebviewStatusResponse,
  { status: 'WAITING_LOGIN' | 'FETCHING' | 'SYNCING' | 'DONE' | 'CANCELLED' | 'FAILED' }
>

export type RevolutWebviewCancelResponse = Gen.WebviewCancelResponse

/** `skipped` comes with `GET /bourso/status` only. */
export type BoursoSessionStatus = Gen.BoursoStatusResponse

/** `mfaType` is always `APP_PUSH` when a second factor is required. */
export type BoursoAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH'>

export type BoursoQrCode = Gen.QrCodeResponse

export type CaisseEpargneSessionStatus = Gen.BpceStatusResponse

export type CaisseEpargneAuthInitResponse = Gen.BpceInitiateResponse

/** `status`: no Rust enum, the one text this route answers. */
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

/** `status`: no Rust enum, the one text this route answers. */
export type LbpAuthKeypadResponse = Refine<Gen.LbpKeypadResponse, { status: 'APPROVAL_PENDING' }>

export type LbpAuthCompleteResponse = LbpSessionStatus

export type LbpDeleteResponse = Gen.WebDeleteResponse

/** No Rust enum: a text column whose CHECK holds these. */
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

export type CmesSessionStatus = Gen.WebSessionStatusResponse

/** `mfaType` is `APP_PUSH` for a mobile confirmation, `SMS` for a code to type. */
export type CmesAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH' | 'SMS'>

export type CicSessionStatus = Gen.CicStatusResponse

/** `mfaType` is `APP_PUSH` for a mobile confirmation, `SMS` for a code to type. */
export type CicAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH' | 'SMS'>

/**
 * The site a login of the CIC connector is for: both banks run the same platform. By hand: Rust reads
 * it as text, to refuse another name with its own message.
 */
export type CicBank = 'CIC' | 'CREDIT_MUTUEL'

/** `mfaType` is `APP_PUSH` when the user must approve in the Mon Épargne app, `SMS` otherwise. */
export type AmundiAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH' | 'SMS'>

export type SofidySessionStatus = Gen.WebSessionStatusResponse

/**
 * Sofidy always asks for a six-digit code by e-mail, so `mfaRequired` is
 * effectively always true. It is kept because a portal that stopped asking would
 * then work without a change here. No push variant: `mfaType` is null today.
 */
export type SofidyAuthInitResponse = SidecarAuthInitResponse<'EMAIL'>

/** `status`: no Rust enum, a text column whose CHECK holds these. */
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
export type UncategorizedCountResponse = Gen.UncategorizedCountResponse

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

export type DiscoveredRevolutAccount = Gen.DiscoveredRevolutAccount

export type SyncProgress = Gen.SyncProgress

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

export type CsvDialectDto = Gen.DialectDto

export type ColumnMappingDto = Gen.ColumnMapping

/**
 * Picked by the account type: trades on an investment account, cash lines everywhere else. A Finary
 * Crypto export is recognised on a crypto account and needs no mapping.
 */
export type TransactionImportMode = Gen.ImportMode

export type TransactionImportPreviewResponse = Gen.TransferCsvImportPreviewResponse

export type TransactionImportRequest = Needs<
  Gen.CsvImportImportRequest,
  'fileToken' | 'mapping' | 'dialect' | 'hasHeaderRow' | 'feesIncludedInAmount' | 'invertSign'
>

export type TransactionImportResultResponse = Gen.CsvImportImportResult

// --- Crowdfunding loans (La Première Brique) ---

// --- Realized P&L (closed positions) ---

export type HistoryGap = Gen.UnpricedLine

export type RealizedLot = Gen.ClosedLot

export type RealizedPnlResponse = Gen.RealizedPnlResponse

// --- Analysis: the investment pyramid ---

export type WealthTier = Gen.WealthTier

/** By hand: Rust measures the safety net apart, and never lists it among these. */
export type WealthTierLine = Refine<Gen.TierLine, { tier: Exclude<Gen.WealthTier, 'SAFETY_NET'> }>

export type WealthAlert = Gen.Alert

export type WealthPyramid = Refine<Gen.WealthPyramidResponse, { tiers: WealthTierLine[] }>

export type AllocationTargets = Gen.AllocationTargetsResponse

export type AllocationTargetsRequest = Gen.AllocationTargetsRequest

export type EssentialExpenseEstimate = Gen.EssentialExpenseEstimateResponse

// --- Analysis: sector and geographic diversification ---

export type AxisUnclassifiedItem = Gen.AxisUnclassifiedItem

export type DiversificationBreakdown = Gen.Breakdown

export type DiversificationSlice = Gen.Slice

export type DiversificationSecurity = Gen.SecurityInfo

export type UnclassifiedLine = Gen.UnclassifiedLine

export type Diversification = Gen.DiversificationResponse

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
