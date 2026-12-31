import { useState, useCallback, useEffect, useRef } from 'react'
import { useNavigate } from 'react-router'
import { useTranslation } from 'react-i18next'
import type { TFunction } from 'i18next'
import { useQueryClient, type UseQueryResult } from '@tanstack/react-query'
import { isLostConfirmation } from '@/features/sync/use-lost-confirmation'
import { useNoAccountsMessageKey } from '@/features/sync/use-no-accounts-message'
import { Badge, type BadgeVariant } from '@astryxdesign/core/Badge'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Icon } from '@astryxdesign/core/Icon'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { SourceDisc } from '@/components/shared/AddAccountSourceList'
import { exchangeName } from '@/features/sync/crypto-names'
import {
  ArrowsClockwiseIcon,
  ArrowSquareOutIcon,
  BankIcon,
  CoinsIcon,
  WalletIcon,
  BuildingsIcon,
  ChartLineUpIcon,
  CreditCardIcon,
  PiggyBankIcon,
} from '@phosphor-icons/react'
import {
  useBankSyncStatus,
  useProviderStatus,
  useProviderSync,
  useCryptoExchangeStatuses,
  useCryptoWallets,
  useTrSessionStatus,
  useRevolutStatus,
  useFinaryConnectionStatus,
  useRetryBankSync,
  useReconnectBankSync,
  useSyncCryptoExchange,
  useSyncCryptoWallet,
  useSyncTradeRepublic,
  useInitiateTrAuth,
  useReconnectTrAuth,
  useCompleteTrAuth,
  useLostTrConfirmation,
  useDegiroSessionStatus,
  useSyncDegiro,
  useIbkrStatus,
  useSyncIbkr,
  useSimplefinStatus,
  useSyncSimplefin,
  useYomoniStatus,
  useSyncYomoni,
  useWiseStatus,
  useSyncWise,
  useLouveStatus,
  useSyncLouve,
} from '@/features/sync/hooks'
import { useAccounts } from '@/features/accounts/hooks'
import { omit } from '@/lib/omit'
import { formatDateTime, formatSince, isHttpUrl } from '@/lib/utils'
import { ConnectorDiagnostic } from './ConnectorDiagnostic'
import type { SidecarProviderId } from '@/features/sync/providers'
import {
  extractTypedErrorCode,
  sanitizeConnectorErrorCode,
  SIDECAR_PROVIDER_TO_CONNECTOR_ID,
} from '@/lib/connector-report'
import {
  formatApiError,
  formatCryptoExchangeError,
  formatTrAuthError,
  formatYomoniError,
  isTrAttemptOverError,
  isTrInvalidSessionStateError,
  isTrSessionDeadError,
} from '@/lib/errors'
import { TrAppConfirmation } from '@/components/sync/TrAppConfirmation'
import { syncKeys } from '@/features/sync/keys'
import {
  TR_AUTHENTICATOR_CODE_LENGTH,
  TR_PIN_MAX_LENGTH,
  TR_VERIFICATION_CODE_LENGTH,
} from '@/lib/constants'
import type { Account, SidecarSessionStatus, TrAuthInitResponse } from '@/types/api'

const REVOLUT_CONNECTION_ID = 'revolut'

/**
 * The provider labels the Banque Populaire sync stamps: the official name of the regional bank the
 * session was opened at (`BanquePopulaireRegion.institutionName()` on the backend), one per region.
 */
const BANQUE_POPULAIRE_PROVIDERS: ReadonlySet<string> = new Set([
  'Banque Populaire Alsace Lorraine Champagne',
  'Banque Populaire Aquitaine Centre Atlantique',
  'Banque Populaire Auvergne Rhône Alpes',
  'Banque Populaire Bourgogne Franche-Comté',
  'BRED Banque Populaire',
  'Banque Populaire Grand Ouest',
  'Banque Populaire Méditerranée',
  'Banque Populaire du Nord',
  'Banque Populaire Occitane',
  'Banque Populaire Rives de Paris',
  'Banque Populaire du Sud',
  'Banque Populaire Val de France',
])

type SyncConnection = {
  /** The connector's server-side job is queued or running. */
  running?: boolean
  id: string
  providerType:
    | 'bank'
    | 'exchange'
    | 'wallet'
    | 'tr'
    | 'finary'
    | 'revolut'
    | 'degiro'
    | 'ibkr'
    | 'simplefin'
    | 'wise'
    | 'yomoni'
    | 'louve'
    | (typeof SIDECAR_PROVIDER_TO_CONNECTOR_ID)[SidecarProviderId]
  syncSidecar?: ReturnType<typeof useProviderSync>['mutate']
  retryStatus?: () => void
  failureCode?: string
  lastFailedAt?: string | null
  name: string
  status: string
  lastSyncedAt?: string | null
  syncId?: number
  /** Session-based providers open their tab to re-authenticate instead of firing a doomed sync. */
  needsReauth?: boolean
  /** Its tab can log in again from stored credentials, so the row asks it to start at once. */
  canReconnect?: boolean
}

type SessionProvider = Pick<
  SyncConnection,
  | 'name'
  | 'lastSyncedAt'
  | 'lastFailedAt'
  | 'syncSidecar'
  | 'retryStatus'
  | 'failureCode'
  | 'running'
  | 'canReconnect'
> & {
  type: SyncConnection['providerType']
  provider: string | null
  ownsAccount?: (account: Account) => boolean
  active: boolean
  failed: boolean
  reauth?: boolean
  isLoading?: boolean
  hasSession?: boolean
}

const ProviderIcon: Record<
  SyncConnection['providerType'],
  React.ComponentType<{ className?: string }>
> = {
  bank: BankIcon,
  exchange: CoinsIcon,
  wallet: WalletIcon,
  tr: BuildingsIcon,
  finary: ChartLineUpIcon,
  bourso: BuildingsIcon,
  revolut: CreditCardIcon,
  amundi: PiggyBankIcon,
  fortuneo: PiggyBankIcon,
  'bourse-direct': ChartLineUpIcon,
  degiro: ChartLineUpIcon,
  ibkr: ChartLineUpIcon,
  simplefin: BankIcon,
  yomoni: ChartLineUpIcon,
  wise: PiggyBankIcon,
  corum: BuildingsIcon,
  sofidy: BuildingsIcon,
  louve: BuildingsIcon,
  'caisse-epargne': BankIcon,
  'banque-populaire': BankIcon,
  lbp: BankIcon,
  cmes: PiggyBankIcon,
  natixis: PiggyBankIcon,
  cic: PiggyBankIcon,
}

/**
 * The Sync-page tab a row's button opens instead of syncing in place, or undefined when the
 * row syncs inline. Single source of truth for both the row button (`handleSync`) and the
 * batch filter (`isBatchSyncable`) so the two cannot disagree about who navigates:
 * - Finary is a manual two-phase import;
 * - an expired session re-authenticates through its own tab's form;
 * - Revolut needs its own tab to log in: every sync is a new sign-in.
 */
function ownTab(c: SyncConnection): string | undefined {
  if (c.providerType === 'finary') return 'finary'
  // Session connector ids are their tab slugs. Enable Banking reconnects inline.
  if (c.needsReauth && c.providerType !== 'bank') return c.providerType
  if (c.providerType === 'revolut') return 'revolut'
  return undefined
}

/**
 * The badge a row wears, or none. A connection that works says so with its last sync alone, so
 * the rows that need the member stand out; a failure is the only red one.
 */
function statusBadge(
  status: string,
  isTr: boolean,
  isRevolut: boolean,
  t: TFunction,
): { variant: BadgeVariant; label: string } | null {
  switch (status) {
    case 'LINKED':
    case 'CONNECTED':
    case 'active':
      return null
    case 'SESSION_EXPIRED':
      // Trade Republic and Revolut sign in on demand: no session is their resting state.
      if (isTr) return { variant: 'neutral', label: t('sync.tr.noSession') }
      if (isRevolut) return { variant: 'neutral', label: t('sync.revolut.notConnected') }
      return { variant: 'warning', label: t('sync.all.sessionExpired') }
    case 'EXPIRED':
    case 'NO_ACCOUNTS':
    case 'TOTP_REQUIRED':
      return { variant: 'warning', label: t(`sync.connectionStatus.${status}`) }
    case 'FAILED':
    case 'ERROR':
      return { variant: 'error', label: t(`sync.connectionStatus.${status}`) }
    default:
      return {
        variant: 'neutral',
        label: t(`sync.connectionStatus.${status}`, { defaultValue: status }),
      }
  }
}

/**
 * A sidecar sync is asynchronous: the request is accepted at once and the job runs on the
 * server, so the row's spinner follows the polled job state rather than the request.
 */
function isJobRunning(syncStatus: string | undefined): boolean {
  return syncStatus === 'QUEUED' || syncStatus === 'RUNNING'
}

function sessionDates(status: SidecarSessionStatus | undefined) {
  // Older backends only expose the completion time. It proves a successful
  // import only when the corresponding job actually succeeded.
  return {
    lastSyncedAt:
      status?.lastSuccessfulSyncAt ??
      (status?.syncStatus === 'SUCCESS' ? status.lastSyncCompletedAt : null) ??
      null,
    lastFailedAt: status?.syncStatus === 'FAILED' ? status.lastSyncCompletedAt : null,
  }
}

/** "Dernière synchronisation il y a 4 heures", "… le 15 mars": the exact time on hover. */
function SyncTime({ label, at }: { label: string; at: string }) {
  const { t } = useTranslation()
  return (
    <Text type="supporting" color="secondary">
      {label}{' '}
      <time aria-label={label} dateTime={at} title={formatDateTime(at)}>
        {formatSince(at, t)}
      </time>
    </Text>
  )
}

/** A failed status read gives no evidence that the provider wants a fresh login: its row says so. */
function statusFailure({
  isLoadingError,
  error,
  refetch,
}: Pick<UseQueryResult, 'isLoadingError' | 'error' | 'refetch'>) {
  return isLoadingError
    ? { retryStatus: () => void refetch(), failureCode: extractTypedErrorCode(error) }
    : undefined
}

// Keep one mutation observer per bank. Sharing one observer across a batch would
// only run the last mutate call's callbacks, leaving the other rows spinning.
function useSidecarRow(
  id: SidecarProviderId,
  name: string,
  provider: string | null = name,
  ownsAccount?: (account: Account) => boolean,
): SessionProvider {
  const query = useProviderStatus(id)
  const { data, isLoading } = query
  const { mutate } = useProviderSync(id)
  const failed = data?.syncStatus === 'FAILED'
  return {
    type: SIDECAR_PROVIDER_TO_CONNECTOR_ID[id],
    name,
    provider,
    ownsAccount,
    active: data?.isActive === true,
    isLoading,
    // A first import can fail before the connector has created a single account.
    hasSession:
      data != null &&
      (data.syncStatus !== 'IDLE' || ('savedIdentifier' in data && data.savedIdentifier != null)),
    canReconnect: data != null && 'canReconnect' in data && data.canReconnect,
    ...sessionDates(data),
    failed,
    failureCode: failed ? sanitizeConnectorErrorCode(data.lastSyncError) : undefined,
    ...statusFailure(query),
    running: isJobRunning(data?.syncStatus),
    syncSidecar: mutate,
  }
}

/** Whether a connection feeds the account, by the provider name its sync stamps. */
function feedsAccount(
  connection: SyncConnection,
  account: Account,
  sessionProviders: SessionProvider[],
): boolean {
  const provider = account.provider?.toLowerCase()
  const session = sessionProviders.find((p) => p.type === connection.providerType)
  if (session) {
    return (
      (session.provider !== null && provider === session.provider.toLowerCase()) ||
      session.ownsAccount?.(account) === true
    )
  }
  return provider === connection.name.toLowerCase()
}

interface SyncAllModalProps {
  open: boolean
  /** Its connection comes first and syncs as the dialog opens, as a click on its button would. */
  account?: Account | null
  onOpenChange: (open: boolean) => void
  /** Signals whether an in-modal sync (e.g. Revolut discover -> confirm) needs the modal kept mounted while closed. */
  onActiveSyncChange?: (active: boolean) => void
}

/**
 * Every provider connection with its status, synced in place from one dialog. A row that needs its
 * own form (Finary, an expired session, Revolut) opens its Sync
 * tab instead, and a row spins while its server-side job is queued or running.
 */
export function SyncAllModal({
  open,
  account = null,
  onOpenChange,
  onActiveSyncChange,
}: SyncAllModalProps) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const queryClient = useQueryClient()
  const noAccountsKey = useNoAccountsMessageKey()

  // Queries
  const banksQuery = useBankSyncStatus()
  const exchangesQuery = useCryptoExchangeStatuses()
  const walletsQuery = useCryptoWallets()
  const { data: banks } = banksQuery
  const { data: exchanges } = exchangesQuery
  const { data: wallets } = walletsQuery
  const trQuery = useTrSessionStatus()
  const { data: trStatus } = trQuery
  const { data: revolutStatus } = useRevolutStatus()
  const { data: finaryStatus } = useFinaryConnectionStatus()
  const degiroQuery = useDegiroSessionStatus()
  const { data: degiroStatus } = degiroQuery
  const ibkrQuery = useIbkrStatus()
  const { data: ibkrStatus } = ibkrQuery
  const simplefinQuery = useSimplefinStatus()
  const { data: simplefinStatus } = simplefinQuery
  const yomoniQuery = useYomoniStatus()
  const { data: yomoniStatus } = yomoniQuery
  const wiseQuery = useWiseStatus()
  const { data: wiseStatus } = wiseQuery
  const louveQuery = useLouveStatus()
  const { data: louveStatus } = louveQuery
  const { data: accounts } = useAccounts()

  // Show TR in modal if: there are active TR accounts, the session is active, or the session
  // is deactivated but a sync once ran on it. This keeps TR visible even when accounts were
  // soft-deleted — the session still exists and the user can reconnect from here.
  // isActive=false + no sync ever started means no session has ever been created → hide TR.
  const hasTrSession =
    trStatus?.isActive === true ||
    trStatus?.lastSyncStartedAt != null ||
    trStatus?.lastSyncCompletedAt != null
  const hasTrAccount =
    (accounts?.some((a) => a.provider === 'Trade Republic') ?? false) || hasTrSession
  // Same "keep visible across soft-delete" rule as TR — see comment above.
  // The session row plays the role expiresAt played for TR: it means a Revolut connection
  // exists even if every synced account was soft-deleted.
  const hasRevolutSession = revolutStatus?.connected === true
  const hasRevolutAccount =
    (accounts?.some((a) => a.provider === 'Revolut') ?? false) || hasRevolutSession

  // The provider string matches the accounts the connector stamps. An adopted
  // manual SCPI keeps its original provider, so also match its fund code.
  const sessionProviders: SessionProvider[] = [
    useSidecarRow('amundi', 'Amundi', 'Amundi Épargne Salariale'),
    useSidecarRow('fortuneo', 'Fortuneo'),
    useSidecarRow('bourso', 'BoursoBank'),
    // The second name is the `provider` stored on its accounts, written without the accent.
    useSidecarRow('caisseEpargne', "Caisse d'Épargne", "Caisse d'Epargne"),
    // Manual accounts picked from the regional bank catalog are not imports.
    useSidecarRow(
      'banquePopulaire',
      'Banque Populaire',
      null,
      (a) => !a.isManual && a.provider != null && BANQUE_POPULAIRE_PROVIDERS.has(a.provider),
    ),
    useSidecarRow('lbp', 'La Banque Postale'),
    useSidecarRow('bourseDirect', 'Bourse Direct'),
    {
      type: 'degiro' as const,
      name: 'DEGIRO',
      provider: 'DEGIRO',
      active: degiroStatus?.isActive ?? false,
      lastSyncedAt: degiroStatus?.lastSyncedAt ?? null,
      failed: degiroStatus?.status === 'FAILED',
      // DEGIRO says so explicitly; the others only ever report an inactive session.
      reauth: degiroStatus?.status === 'REAUTH_REQUIRED',
      ...statusFailure(degiroQuery),
    },
    {
      // `connected` stays true through a failed sync -- the Flex connection exists, it is the
      // last run that broke -- so without `failed` an errored IBKR row would read as healthy.
      type: 'ibkr' as const,
      name: 'Interactive Brokers',
      provider: 'Interactive Brokers',
      active: ibkrStatus?.connected ?? false,
      lastSyncedAt: ibkrStatus?.lastSyncedAt ?? null,
      failed: ibkrStatus?.status === 'ERROR' || ibkrStatus?.status === 'REAUTH_REQUIRED',
      // A refused Flex token (expired, revoked or mistyped) only clears with a new one, pasted on the IBKR tab.
      reauth: ibkrStatus?.status === 'REAUTH_REQUIRED',
      ...statusFailure(ibkrQuery),
    },
    {
      type: 'simplefin' as const,
      name: 'SimpleFIN',
      provider: 'SimpleFIN',
      active: simplefinStatus?.connected ?? false,
      lastSyncedAt: simplefinStatus?.lastSyncedAt ?? null,
      failed: simplefinStatus?.status === 'ERROR',
      ...statusFailure(simplefinQuery),
    },
    {
      type: 'yomoni' as const,
      name: 'Yomoni',
      provider: 'Yomoni',
      active: yomoniStatus?.connected ?? false,
      lastSyncedAt: yomoniStatus?.lastSyncedAt ?? null,
      failed: yomoniStatus?.status === 'ERROR' || yomoniStatus?.status === 'REAUTH_REQUIRED',
      reauth: yomoniStatus?.status === 'REAUTH_REQUIRED',
      ...statusFailure(yomoniQuery),
    },
    {
      type: 'wise' as const,
      name: 'Wise Jars',
      provider: 'Wise Jars',
      active: wiseStatus?.connected ?? false,
      lastSyncedAt: wiseStatus?.lastSyncedAt ?? null,
      failed: wiseStatus?.status === 'ERROR' || wiseStatus?.status === 'REAUTH_REQUIRED',
      // A refused token only clears with a new one, pasted on the Wise Jars tab.
      reauth: wiseStatus?.status === 'REAUTH_REQUIRED',
      ...statusFailure(wiseQuery),
    },
    useSidecarRow('corum', 'CORUM', 'CORUM', (a) => a.scpi?.corumFundCode != null),
    useSidecarRow('sofidy', 'Sofidy', 'Sofidy', (a) => a.scpi?.sofidyFundCode != null),
    {
      type: 'louve' as const,
      name: 'Louve Invest',
      provider: 'Louve Invest',
      ownsAccount: (a: Account) => a.scpi?.louveFundCode != null,
      active: louveStatus?.connected ?? false,
      lastSyncedAt: louveStatus?.lastSyncedAt ?? null,
      failed: louveStatus?.status === 'ERROR' || louveStatus?.status === 'REAUTH_REQUIRED',
      // A refused grant only clears with a new consent, given from the Louve Invest tab.
      reauth: louveStatus?.status === 'REAUTH_REQUIRED',
      ...statusFailure(louveQuery),
    },
    useSidecarRow(
      'cmes',
      'Crédit Mutuel / CIC Épargne Salariale',
      'Crédit Mutuel Épargne Salariale',
    ),
    useSidecarRow('natixis', 'Natixis Interépargne'),
    // Crédit Mutuel also names Enable Banking accounts. Only match CIC by name.
    useSidecarRow('cic', 'CIC / Crédit Mutuel (livrets)', 'CIC'),
  ]

  const retryBankMutation = useRetryBankSync()
  const reconnectBankMutation = useReconnectBankSync()
  const syncExchangeMutation = useSyncCryptoExchange()
  const syncWalletMutation = useSyncCryptoWallet()
  const syncTrMutation = useSyncTradeRepublic()
  const initiateTrMutation = useInitiateTrAuth()
  const reconnectTrMutation = useReconnectTrAuth()
  const completeTrMutation = useCompleteTrAuth()
  const syncDegiroMutation = useSyncDegiro()
  const syncIbkrMutation = useSyncIbkr()
  const syncSimplefinMutation = useSyncSimplefin()
  const syncYomoniMutation = useSyncYomoni()
  const syncWiseMutation = useSyncWise()
  const syncLouveMutation = useSyncLouve()

  // Track syncing state per connection
  const [syncingIds, setSyncingIds] = useState<Set<string>>(new Set())

  // TR inline auth state
  const [trAuthStep, setTrAuthStep] = useState<'idle' | 'phone' | 'app' | 'tan'>('idle')
  const [trPhone, setTrPhone] = useState('')
  const [trPin, setTrPin] = useState('')
  const [trTan, setTrTan] = useState('')
  const [trTanAttempted, setTrTanAttempted] = useState(false)
  const [trProcessId, setTrProcessId] = useState<string | null>(null)
  const [trCountdown, setTrCountdown] = useState<number | null>(null)
  const [trAuthenticator, setTrAuthenticator] = useState(false)
  const [trReconnectOff, setTrReconnectOff] = useState(false)
  const trMaskedPhone = trStatus?.maskedPhone ?? null
  const trReconnecting = trMaskedPhone !== null && !trReconnectOff
  const trCodeLength = trAuthenticator ? TR_AUTHENTICATOR_CODE_LENGTH : TR_VERIFICATION_CODE_LENGTH
  const [trAuthError, setTrAuthError] = useState<string | null>(null)

  // Per-connection sync/retry errors, keyed by connection id
  const [rowErrors, setRowErrors] = useState<
    Record<
      string,
      | string
      | {
          code: string
          completedAt?: string | null
        }
    >
  >({})

  // Keep the modal mounted while an in-modal sync is in flight so closing the dialog does not
  // drop the handoff.
  const hasActiveInModalSync =
    syncingIds.size > 0 ||
    reconnectBankMutation.isPending ||
    // A sidecar or Trade Republic sync answers QUEUED at once and keeps running server-side: keep
    // the status hooks mounted until it ends so they refresh the account views when it completes.
    sessionProviders.some((p) => p.running) ||
    isJobRunning(trStatus?.syncStatus)

  useEffect(() => {
    onActiveSyncChange?.(hasActiveInModalSync)
  }, [hasActiveInModalSync, onActiveSyncChange])

  useEffect(
    () => () => {
      onActiveSyncChange?.(false)
    },
    [onActiveSyncChange],
  )

  const areStatusesLoading =
    trQuery.isLoading ||
    degiroQuery.isLoading ||
    ibkrQuery.isLoading ||
    simplefinQuery.isLoading ||
    yomoniQuery.isLoading ||
    wiseQuery.isLoading ||
    louveQuery.isLoading
  const listQueries = [banksQuery, exchangesQuery, walletsQuery]
  const isLoading = listQueries.some((query) => query.isLoading)
  // Banks, exchanges and wallets have no row to say it on: one line stands for the missing ones.
  const failedLists = listQueries.filter((query) => query.isLoadingError)

  const connections: SyncConnection[] = []
  if (banks) {
    banks
      .filter((b) => b.status !== 'CREATED')
      .forEach((b) => {
        const noAccounts = b.errorCode === 'ENABLE_BANKING_NO_ACCOUNTS'
        connections.push({
          id: `bank-${b.id}`,
          providerType: 'bank',
          name: b.institutionName,
          status: noAccounts ? 'NO_ACCOUNTS' : b.status,
          lastSyncedAt: b.lastSyncedAt,
          syncId: b.id,
          needsReauth: noAccounts,
        })
      })
  }
  if (exchanges) {
    exchanges.forEach((e) => {
      connections.push({
        id: `exchange-${e.id}`,
        providerType: 'exchange',
        name: exchangeName(e.exchangeType),
        status: e.status,
        lastSyncedAt: e.lastSyncedAt,
        syncId: e.id,
      })
    })
  }
  if (wallets) {
    wallets.forEach((w) => {
      connections.push({
        id: `wallet-${w.id}`,
        providerType: 'wallet',
        name: w.label || `${w.chain} - ${w.address.slice(0, 8)}...`,
        status: 'CONNECTED',
        lastSyncedAt: w.lastSyncedAt,
        syncId: w.id,
      })
    })
  }
  // Show TR when user has a TR account, regardless of session status
  if (hasTrAccount) {
    const trAccount = accounts?.find((a) => a.provider === 'Trade Republic')
    const trFailure = statusFailure(trQuery)
    connections.push({
      id: 'tr',
      providerType: 'tr',
      name: 'Trade Republic',
      status: trFailure
        ? 'ERROR'
        : !trStatus?.isActive
          ? 'SESSION_EXPIRED'
          : trStatus.syncStatus === 'FAILED'
            ? 'FAILED'
            : 'active',
      failureCode:
        trStatus?.syncStatus === 'FAILED'
          ? sanitizeConnectorErrorCode(trStatus.lastSyncError)
          : trFailure?.failureCode,
      retryStatus: trFailure?.retryStatus,
      running: isJobRunning(trStatus?.syncStatus),
      ...(hasTrSession
        ? sessionDates(trStatus)
        : { lastSyncedAt: trAccount?.lastSyncedAt ?? null }),
    })
  }
  for (const provider of sessionProviders) {
    if (provider.isLoading) continue
    const hasAccount =
      accounts?.some(
        (a) =>
          (provider.provider !== null && a.provider === provider.provider) ||
          provider.ownsAccount?.(a) === true,
      ) ?? false
    if (!provider.active && !provider.hasSession && !hasAccount) continue
    // A rejected request has no job of its own. Stop showing it once a later
    // background run takes over, even if the member never clicked Retry.
    const request = rowErrors[provider.type]
    const completedAt = provider.lastFailedAt ?? provider.lastSyncedAt
    const requestCode =
      !provider.running && typeof request === 'object' && request.completedAt === completedAt
        ? request.code
        : undefined
    const failureCode = requestCode ?? provider.failureCode
    const { retryStatus } = provider
    // A live session can have a failed job. Only a rejected session or an
    // explicit provider instruction should lead the user through login again.
    const needsReauth =
      !retryStatus &&
      (!provider.active ||
        provider.reauth === true ||
        failureCode === 'SESSION_EXPIRED' ||
        failureCode === 'INVALID_SESSION_STATE')
    let status = provider.active ? 'active' : 'SESSION_EXPIRED'
    if (provider.failed || requestCode) status = 'FAILED'
    if (retryStatus) status = 'ERROR'
    connections.push({
      id: provider.type,
      providerType: provider.type,
      name: provider.name,
      status,
      retryStatus,
      lastSyncedAt: provider.lastSyncedAt,
      needsReauth,
      canReconnect: provider.canReconnect,
      syncSidecar: provider.syncSidecar,
      failureCode: failureCode ?? (provider.failed ? 'UNKNOWN' : undefined),
      lastFailedAt: provider.lastFailedAt,
      running: provider.running,
    })
  }
  if (hasRevolutAccount) {
    const revolutAccount = accounts?.find((a) => a.provider === 'Revolut')
    connections.push({
      id: REVOLUT_CONNECTION_ID,
      providerType: 'revolut',
      name: 'Revolut',
      status: 'SESSION_EXPIRED',
      lastSyncedAt: revolutAccount?.lastSyncedAt ?? revolutStatus?.lastSyncedAt ?? null,
    })
  }
  if (finaryStatus?.connected) {
    connections.push({
      id: 'finary',
      providerType: 'finary',
      name: 'Finary',
      status: finaryStatus.status || 'CONNECTED',
      lastSyncedAt: finaryStatus.lastSyncedAt,
    })
  }

  const clearRowErrorById = useCallback((id: string) => {
    setRowErrors((prev) => {
      return id in prev ? omit(prev, [id]) : prev
    })
  }, [])

  /**
   * Fires the in-place sync of one row. Never navigates and never closes the modal: callers
   * must have routed rows that own a surface (`ownTab`) beforehand, which is why the batch
   * path calls this directly instead of going through `handleSync`.
   */
  const syncInPlace = useCallback(
    (connection: SyncConnection) => {
      setSyncingIds((prev) => new Set(prev).add(connection.id))

      const clearSyncing = () =>
        setSyncingIds((prev) => {
          const next = new Set(prev)
          next.delete(connection.id)
          return next
        })
      const clearRowError = () => clearRowErrorById(connection.id)
      /** Row-scoped mutation callbacks: clear the spinner, and show the row's error on failure. */
      const rowCallbacks = (formatError: (err: unknown) => string) => ({
        onSettled: clearSyncing,
        onSuccess: clearRowError,
        onError: (err: unknown) =>
          setRowErrors((prev) => ({ ...prev, [connection.id]: formatError(err) })),
      })
      const formatGeneric = (err: unknown) => formatApiError(err, t, 'common.errors.serverError')

      if (connection.syncSidecar) {
        connection.syncSidecar(undefined, {
          onSettled: clearSyncing,
          onSuccess: clearRowError,
          onError: (err) => {
            const code = extractTypedErrorCode(err)
            setRowErrors((prev) => ({
              ...prev,
              [connection.id]: {
                code,
                completedAt: connection.lastFailedAt ?? connection.lastSyncedAt,
              },
            }))
          },
        })
        return
      }

      switch (connection.providerType) {
        case 'bank':
          if (connection.syncId !== undefined) {
            retryBankMutation.mutate(connection.syncId, {
              onSettled: clearSyncing,
              onSuccess: clearRowError,
              onError: (err: unknown) => {
                // Refetching `/sync/status` transitions the row to `NO_ACCOUNTS`, which already
                // renders the no-accounts note (`useNoAccountsMessageKey`) — avoid duplicating it in `rowErrors`.
                if (extractTypedErrorCode(err) === 'ENABLE_BANKING_NO_ACCOUNTS') {
                  clearRowError()
                } else {
                  setRowErrors((prev) => ({ ...prev, [connection.id]: formatGeneric(err) }))
                }
              },
            })
          }
          break
        case 'exchange':
          if (connection.syncId !== undefined) {
            syncExchangeMutation.mutate(
              connection.syncId,
              rowCallbacks((err) => formatCryptoExchangeError(err, t, 'common.errors.serverError')),
            )
          }
          break
        case 'wallet':
          if (connection.syncId !== undefined)
            syncWalletMutation.mutate(connection.syncId, rowCallbacks(formatGeneric))
          break
        case 'tr':
          syncTrMutation.mutate(undefined, {
            onSettled: clearSyncing,
            onSuccess: clearRowError,
            onError: (err: unknown) => {
              setRowErrors((prev) => ({ ...prev, [connection.id]: formatTrAuthError(err, t) }))
              // Session truly dead (refresh rejected or session cleared): refetch
              // the now-inactive status and fall back to the inline phone/PIN form.
              if (isTrSessionDeadError(err)) {
                void queryClient.invalidateQueries({ queryKey: syncKeys.tr() })
                setTrAuthStep('phone')
              }
            },
          })
          break
        case 'degiro':
          syncDegiroMutation.mutate(undefined, rowCallbacks(formatGeneric))
          break
        case 'ibkr':
          syncIbkrMutation.mutate(undefined, rowCallbacks(formatGeneric))
          break
        case 'simplefin':
          syncSimplefinMutation.mutate(undefined, rowCallbacks(formatGeneric))
          break
        case 'yomoni':
          syncYomoniMutation.mutate(
            undefined,
            rowCallbacks((err) => formatYomoniError(err, t, 'sync.yomoni.errors.syncFailed')),
          )
          break
        case 'wise':
          syncWiseMutation.mutate(undefined, rowCallbacks(formatGeneric))
          break
        case 'louve':
          syncLouveMutation.mutate(undefined, rowCallbacks(formatGeneric))
          break
        case 'revolut':
        case 'finary':
          // Unreachable: both always own their tab (see `ownTab`). Kept so the switch stays exhaustive.
          clearSyncing()
          break
        case 'amundi':
        case 'banque-populaire':
        case 'bourse-direct':
        case 'bourso':
        case 'caisse-epargne':
        case 'cic':
        case 'cmes':
        case 'corum':
        case 'natixis':
        case 'sofidy':
        case 'fortuneo':
        case 'lbp':
          // Unreachable: `syncSidecar` above synced them.
          clearSyncing()
          break
      }
    },
    [
      retryBankMutation,
      syncExchangeMutation,
      syncWalletMutation,
      syncTrMutation,
      syncDegiroMutation,
      syncIbkrMutation,
      syncSimplefinMutation,
      syncYomoniMutation,
      syncWiseMutation,
      syncLouveMutation,
      clearRowErrorById,
      queryClient,
      t,
    ],
  )

  const handleSync = useCallback(
    (connection: SyncConnection) => {
      if (connection.retryStatus) {
        connection.retryStatus()
        return
      }
      // TR without active session: open inline auth instead of syncing
      if (connection.providerType === 'tr' && !trStatus?.isActive) {
        setTrAuthError(null)
        setTrAuthStep('phone')
        return
      }
      // Rows that own a surface (expired session, Finary, Revolut) go to their tab:
      // those flows need multi-step forms or a mobile approval, and firing a sync would only 401.
      const tab = ownTab(connection)
      if (tab) {
        // A lapsed session with stored credentials only needs the phone confirmation: the tab
        // starts that reconnect on arrival instead of showing the login form.
        const reconnect = connection.needsReauth && connection.canReconnect ? '&reconnect=1' : ''
        void navigate(`/sync?tab=${tab}${reconnect}`)
        onOpenChange(false)
        return
      }
      syncInPlace(connection)
    },
    [trStatus?.isActive, syncInPlace, navigate, onOpenChange],
  )

  // "Sync all" only fires what a single click can actually complete in place: every row that
  // owns a surface (`ownTab`) is excluded, as is TR without a session (inline auth). Those rows
  // keep their own button. The batch calls `syncInPlace` directly, so it can never navigate.
  const isBatchSyncable = useCallback(
    (c: SyncConnection) =>
      !c.retryStatus &&
      !ownTab(c) &&
      !(c.providerType === 'bank' && c.needsReauth) &&
      !(c.providerType === 'tr' && !trStatus?.isActive),
    [trStatus?.isActive],
  )

  const handleSyncAll = () => {
    connections.filter(isBatchSyncable).forEach((connection) => {
      if (!syncingIds.has(connection.id) && !connection.running) {
        syncInPlace(connection)
      }
    })
  }

  // Two connections to one bank cannot be told apart: both come first, and the member picks.
  const accountConnections = account
    ? connections.filter((c) => feedsAccount(c, account, sessionProviders))
    : []
  const orderedConnections = [
    ...accountConnections,
    ...connections.filter((c) => !accountConnections.includes(c)),
  ]
  const accountConnection = accountConnections.length === 1 ? accountConnections[0] : null
  const startedFor = useRef<Account | null>(null)
  useEffect(() => {
    // Until every status is in, a live connection reads as signed out and would open its sign-in.
    if (!open || !account) {
      startedFor.current = null
      return
    }
    if (isLoading || areStatusesLoading || !accountConnection) return
    if (startedFor.current === account) return
    // A sync already under way is the one asked for, and a bank to reconnect has its own button.
    if (
      accountConnection.running ||
      syncingIds.has(accountConnection.id) ||
      (accountConnection.providerType === 'bank' && accountConnection.needsReauth)
    ) {
      startedFor.current = account
      return
    }
    const start = setTimeout(() => {
      startedFor.current = account
      handleSync(accountConnection)
    }, 0)
    return () => clearTimeout(start)
  }, [
    open,
    account,
    isLoading,
    areStatusesLoading,
    accountConnection,
    syncingIds,
    handleSync,
    startedFor,
  ])

  // With only Finary rows and expired sessions in the list there is nothing for "Sync all" to
  // do, and an enabled button that quietly does nothing reads as a broken one.
  const hasBatchSyncable = connections.some(isBatchSyncable)

  const isSyncAll =
    connections.some((c) => syncingIds.has(c.id) || c.running === true) &&
    connections.filter(isBatchSyncable).every((c) => syncingIds.has(c.id) || c.running === true)

  // --- TR inline auth ---
  // Error-state semantics: an initiate
  // failure has no valid processId, so stay on the phone/PIN step and clear
  // pending state; a complete failure keeps the processId so the user can
  // retry the code without re-entering phone/PIN.
  const watchLostTrConfirmation = useLostTrConfirmation(trAuthStep === 'app')

  /** With `startedAt`, there is no code: the request stays open until the member confirms in the app. */
  function completeTrLogin(
    processId: string,
    { tan, startedAt }: { tan?: string; startedAt?: string },
  ) {
    completeTrMutation.mutate(
      { processId, tan },
      {
        onSuccess: () => {
          resetTrAuth()
          // Query invalidation (status, accounts, dashboard) is handled by
          // useCompleteTrAuth itself; the background sync results arrive via
          // the existing refetch intervals.
        },
        onError: (err: unknown) => {
          if (startedAt !== undefined && isLostConfirmation(err)) {
            watchLostTrConfirmation(startedAt, {
              onConnected: resetTrAuth,
              onTimeout: () => {
                setTrAuthError(t('sync.tr.errors.appValidationTimeout'))
                setTrProcessId(null)
                setTrAuthStep('phone')
              },
            })
            return
          }
          setTrAuthError(formatTrAuthError(err, t))
          setTrTan('')
          setTrTanAttempted(false)
          // An in-app confirmation or a dead attempt cannot be retried: start over.
          if (tan === undefined || isTrAttemptOverError(err)) {
            setTrProcessId(null)
            setTrAuthStep('phone')
          }
        },
      },
    )
  }

  function handleTrInitiate(e: React.SubmitEvent) {
    e.preventDefault()
    const callbacks = {
      onSuccess: (data: TrAuthInitResponse) => {
        setTrProcessId(data.processId)
        setTrAuthError(null)
        if (data.flow === 'confirmInApp') {
          setTrCountdown(data.countdownInSeconds ?? null)
          setTrAuthStep('app')
          completeTrLogin(data.processId, { startedAt: data.startedAt })
          return
        }
        setTrAuthenticator(data.flow === 'authenticator')
        setTrAuthStep('tan')
      },
      onError: (err: unknown) => {
        if (trReconnecting && isTrInvalidSessionStateError(err)) {
          // No phone stored server-side: fall back to the full phone + PIN form.
          setTrReconnectOff(true)
          setTrPin('')
          setTrAuthError(null)
        } else {
          setTrAuthError(formatTrAuthError(err, t))
        }
        setTrProcessId(null)
        setTrTan('')
        setTrTanAttempted(false)
        setTrAuthStep('phone')
      },
    }
    if (trReconnecting) reconnectTrMutation.mutate({ pin: trPin }, callbacks)
    else initiateTrMutation.mutate({ phoneNumber: trPhone, pin: trPin }, callbacks)
  }

  function handleTrComplete(e: React.SubmitEvent) {
    e.preventDefault()
    if (!trProcessId) return
    if (trTan.length !== trCodeLength) {
      setTrTanAttempted(true)
      return
    }
    completeTrLogin(trProcessId, { tan: trTan })
  }

  function resetTrAuth() {
    setTrTanAttempted(false)
    setTrAuthStep('idle')
    setTrPhone('')
    setTrPin('')
    setTrTan('')
    setTrTanAttempted(false)
    setTrProcessId(null)
    setTrAuthError(null)
    setTrAuthenticator(false)
    setTrReconnectOff(false)
  }

  /** A Trade Republic code keeps digits only, cut at its length, as the old fields did. */
  const digitsOnly = (raw: string, max?: number) => {
    const digits = raw.replace(/\D/g, '')
    return max == null ? digits : digits.slice(0, max)
  }

  return (
    <Dialog
      data-testid="sync-all-modal"
      isOpen={open}
      onOpenChange={onOpenChange}
      width={560}
      padding={6}
      purpose="info"
    >
      <DialogLayout
        title={t('sync.all.title')}
        onClose={() => onOpenChange(false)}
        footer={
          connections.length > 0 && (
            <DialogActions>
              <Button
                label={t('sync.all.syncAll')}
                // While Trade Republic signs in below, its form holds the main action.
                variant={trAuthStep === 'idle' ? 'primary' : 'secondary'}
                icon={<Icon icon={ArrowsClockwiseIcon} />}
                isLoading={isSyncAll}
                isDisabled={isLoading || !hasBatchSyncable}
                onClick={handleSyncAll}
              />
            </DialogActions>
          )
        }
      >
        {failedLists.length > 0 && (
          <Banner
            status="error"
            title={formatApiError(failedLists[0]?.error, t)}
            role="alert"
            endContent={
              <Button
                label={t('common.retry')}
                variant="secondary"
                size="sm"
                onClick={() => {
                  for (const query of failedLists) void query.refetch()
                }}
              />
            }
          />
        )}
        {isLoading ? (
          <ul className="flex flex-col" aria-busy="true">
            {['first', 'second', 'third'].map((line) => (
              <li
                key={line}
                className="flex items-center gap-3 border-b border-[var(--color-border)] py-3 last:border-b-0"
              >
                {/* The provider's disc, round as on a loaded row. */}
                <span className="size-10 shrink-0 overflow-hidden rounded-full">
                  <Skeleton width={40} height={40} radius="none" />
                </span>
                <div className="flex flex-1 flex-col gap-2">
                  <Skeleton width="45%" height={16} />
                  <Skeleton width="65%" height={12} />
                </div>
              </li>
            ))}
          </ul>
        ) : connections.length === 0 ? (
          failedLists.length === 0 && <Text color="secondary">{t('sync.all.noConnections')}</Text>
        ) : (
          // One list with dividers, as in the dialogs that list accounts: a card per connection
          // boxed every row and pushed the action of a short row to the far side of a long one.
          <ul className="flex flex-col">
            {orderedConnections.map((connection) => {
              const ProviderGlyph = ProviderIcon[connection.providerType]
              const isSyncing = syncingIds.has(connection.id) || connection.running === true
              const rowError = rowErrors[connection.id]
              const failureCode = connection.failureCode
              const isTr = connection.providerType === 'tr'
              const isRevolut = connection.providerType === 'revolut'
              const revolutNeedsEnrolment =
                isRevolut && revolutStatus?.webviewLoginSupported !== true
              const tab = ownTab(connection)
              const trSignIn = isTr && !connection.retryStatus && !trStatus?.isActive
              // The accessible name says which connection and where the button leads; the visible
              // words are the short verb, contained in that name.
              const action = connection.retryStatus
                ? { name: t('common.retry'), text: t('common.retry') }
                : tab === 'finary'
                  ? { name: t('sync.all.openFinary'), text: t('sync.all.actions.open') }
                  : tab === 'revolut'
                    ? { name: t('sync.all.openRevolut'), text: t('sync.all.actions.connect') }
                    : tab
                      ? { name: t('sync.all.reconnect'), text: t('sync.all.actions.reconnect') }
                      : trSignIn
                        ? // handleSync opens the phone sign-in here instead of syncing.
                          {
                            name: t('sync.all.connectOne', { name: connection.name }),
                            text: t('sync.all.actions.connect'),
                          }
                        : {
                            name: t('sync.all.syncOne', { name: connection.name }),
                            text: t('sync.all.actions.sync'),
                          }
              const badge = statusBadge(connection.status, isTr, isRevolut, t)
              const manualInfo = isTr
                ? t('sync.all.trManualInfo')
                : revolutNeedsEnrolment
                  ? t('sync.all.revolutManualInfo')
                  : null
              const bankNeedsReconnect =
                connection.providerType === 'bank' &&
                (connection.status === 'FAILED' || connection.status === 'NO_ACCOUNTS') &&
                connection.syncId !== undefined
              const canSync = !(
                connection.providerType === 'bank' && connection.status === 'NO_ACCOUNTS'
              )
              return (
                <li
                  key={connection.id}
                  className="flex flex-col gap-3 border-b border-[var(--color-border)] py-4 first:pt-0 last:border-b-0 last:pb-0"
                >
                  {/* Centred: a row with one line of text sits level with its disc and button. On a
                      phone the button goes under the text, which keeps the width to wrap in. */}
                  <div className="grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3 gap-y-2 sm:grid-cols-[auto_minmax(0,1fr)_auto]">
                    <SourceDisc>
                      <ProviderGlyph className="size-5" />
                    </SourceDisc>
                    <div className="flex min-w-0 flex-1 flex-col gap-1">
                      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                        <Text weight="semibold">{connection.name}</Text>
                        {badge && <Badge variant={badge.variant} label={badge.label} />}
                        {manualInfo && (
                          <InfoTip label={t('sync.all.whyManual')} content={manualInfo} />
                        )}
                      </div>
                      {connection.lastSyncedAt && (
                        <SyncTime
                          label={t(
                            connection.syncSidecar || isTr
                              ? 'sync.all.lastSuccess'
                              : 'sync.all.lastSync',
                          )}
                          at={connection.lastSyncedAt}
                        />
                      )}
                      {connection.lastFailedAt && (
                        <SyncTime
                          label={t('sync.failure.lastAttempt')}
                          at={connection.lastFailedAt}
                        />
                      )}
                    </div>
                    <div className="col-start-2 flex flex-wrap gap-2 sm:col-start-3 sm:justify-end">
                      {bankNeedsReconnect &&
                        (() => {
                          const { syncId } = connection
                          if (syncId === undefined) return null
                          // Pending state scoped to THIS row — the mutation is shared,
                          // so isPending alone would spin every bank's button at once.
                          const isReconnecting =
                            reconnectBankMutation.isPending &&
                            reconnectBankMutation.variables === syncId
                          return (
                            <Button
                              label={t('sync.banks.reconnect')}
                              variant="secondary"
                              size="sm"
                              isLoading={isReconnecting}
                              onClick={() =>
                                reconnectBankMutation.mutate(syncId, {
                                  onSuccess: (data) => {
                                    clearRowErrorById(connection.id)
                                    if (!data.authLink) return
                                    if (!isHttpUrl(data.authLink)) {
                                      setRowErrors((prev) => ({
                                        ...prev,
                                        [connection.id]: t('sync.banks.initiateError'),
                                      }))
                                      return
                                    }
                                    window.location.href = data.authLink
                                  },
                                  onError: (err: unknown) =>
                                    setRowErrors((prev) => ({
                                      ...prev,
                                      [connection.id]: formatApiError(
                                        err,
                                        t,
                                        'sync.banks.initiateError',
                                      ),
                                    })),
                                })
                              }
                            >
                              {t('sync.all.actions.reconnect')}
                            </Button>
                          )
                        })()}
                      {canSync && (
                        <Button
                          label={action.name}
                          variant="secondary"
                          size="sm"
                          isLoading={isSyncing}
                          endContent={
                            tab ? <Icon icon={ArrowSquareOutIcon} size="sm" /> : undefined
                          }
                          onClick={() => handleSync(connection)}
                        >
                          {action.text}
                        </Button>
                      )}
                    </div>
                  </div>

                  {/* What went wrong, under the name it belongs to and level with it. */}
                  <div className="flex flex-col gap-3 ps-[3.25rem] empty:hidden">
                    {connection.providerType === 'bank' && connection.status === 'NO_ACCOUNTS' && (
                      <Text type="supporting">{t(noAccountsKey)}</Text>
                    )}
                    {typeof rowError === 'string' ? (
                      <Banner status="error" title={rowError} role="alert" />
                    ) : (
                      failureCode &&
                      !isSyncing &&
                      !(isTr && trAuthStep !== 'idle') && (
                        <ConnectorDiagnostic
                          key={failureCode}
                          code={failureCode}
                          statusUnavailable={!!connection.retryStatus}
                          reconnect={connection.needsReauth || trSignIn}
                        />
                      )
                    )}

                    {/* Trade Republic signs in here, in the row, without leaving the dialog. */}
                    {trSignIn && trAuthStep !== 'idle' && (
                      <div className="flex flex-col gap-3">
                        <Text type="supporting" color="secondary">
                          {t('sync.all.trSlowWarning')}
                        </Text>
                        {trAuthError && <Banner status="error" title={trAuthError} role="alert" />}
                        {trAuthStep === 'phone' && (
                          <form
                            onSubmit={handleTrInitiate}
                            className="flex flex-col gap-3"
                            noValidate
                          >
                            {trReconnecting ? (
                              <div className="flex flex-col gap-1">
                                <Text type="supporting" color="secondary">
                                  {t('sync.tr.reconnectPhone')}
                                </Text>
                                <Text hasTabularNumbers data-testid="tr-modal-masked-phone">
                                  {trMaskedPhone}
                                </Text>
                              </div>
                            ) : (
                              <TextInput
                                label={t('sync.tr.phone')}
                                type="tel"
                                inputMode="tel"
                                autoComplete="tel"
                                placeholder="+49…"
                                value={trPhone}
                                onChange={setTrPhone}
                              />
                            )}
                            <TextInput
                              label={t('sync.tr.pin')}
                              type="password"
                              autoComplete="current-password"
                              value={trPin}
                              // A PIN or a password: any characters, up to the longest one.
                              onChange={(value) => setTrPin(value.slice(0, TR_PIN_MAX_LENGTH))}
                            />
                            <div className="flex flex-wrap gap-2">
                              <Button
                                type="submit"
                                label={t('sync.tr.connect')}
                                variant="primary"
                                size="sm"
                                isLoading={
                                  initiateTrMutation.isPending || reconnectTrMutation.isPending
                                }
                              />
                              <Button
                                type="button"
                                label={t('common.cancel')}
                                variant="secondary"
                                size="sm"
                                onClick={resetTrAuth}
                              />
                            </div>
                          </form>
                        )}
                        {trAuthStep === 'app' && (
                          <TrAppConfirmation countdownInSeconds={trCountdown} />
                        )}
                        {trAuthStep === 'tan' && (
                          <form
                            onSubmit={handleTrComplete}
                            className="flex flex-col gap-3"
                            noValidate
                          >
                            <TextInput
                              label={
                                trAuthenticator ? t('sync.tr.authenticatorCode') : t('sync.tr.tan')
                              }
                              description={
                                trAuthenticator ? t('sync.tr.authenticatorPrompt') : undefined
                              }
                              inputMode="numeric"
                              autoComplete="one-time-code"
                              hasAutoFocus
                              value={trTan}
                              onChange={(value) => setTrTan(digitsOnly(value, trCodeLength))}
                              status={
                                trTanAttempted && trTan.length !== trCodeLength
                                  ? {
                                      type: 'error',
                                      message: t('sync.field.digitsExact', {
                                        digits: trCodeLength,
                                      }),
                                    }
                                  : undefined
                              }
                            />
                            <div className="flex flex-wrap gap-2">
                              <Button
                                type="submit"
                                label={t('sync.tr.connect')}
                                variant="primary"
                                size="sm"
                                isLoading={completeTrMutation.isPending}
                              />
                              <Button
                                type="button"
                                label={t('common.cancel')}
                                variant="secondary"
                                size="sm"
                                onClick={resetTrAuth}
                              />
                            </div>
                          </form>
                        )}
                      </div>
                    )}
                  </div>
                </li>
              )
            })}
          </ul>
        )}
      </DialogLayout>
    </Dialog>
  )
}
