//! Provider names the valuation depends on, hoisted from the sync services that own them, and
//! the account classifications built on them.

use super::model::{Account, AccountType};

pub const BOURSE_DIRECT: &str = "Bourse Direct";
pub const AMUNDI: &str = "Amundi Épargne Salariale";
pub const CMES: &str = "Crédit Mutuel Épargne Salariale";
pub const NATIXIS: &str = "Natixis Interépargne";
pub const BOURSO: &str = "BoursoBank";
pub const FORTUNEO: &str = "Fortuneo";
pub const BNP: &str = "BNP Paribas";
pub const BRICKS: &str = "Bricks";
pub const HELLO_BANK: &str = "Hello bank!";
pub const CIC: &str = "CIC";
/// Crédit Mutuel accounts the CIC connector imports; Enable Banking names its own the same.
pub const CREDIT_MUTUEL: &str = "Crédit Mutuel";
pub const CAISSE_EPARGNE: &str = "Caisse d'Epargne";
/// The externalAccountId prefix of Caisse d'Epargne accounts.
pub const CAISSE_EPARGNE_ID_PREFIX: &str = "ce_";
pub const BANQUE_POPULAIRE: &str = "Banque Populaire";
/// The externalAccountId prefix of Banque Populaire accounts.
pub const BANQUE_POPULAIRE_ID_PREFIX: &str = "bp_";
pub const PREMIERE_BRIQUE: &str = "La Première Brique";
/// Starts the external id of every account imported from a Trade Republic CSV file.
pub const TRADE_REPUBLIC_CSV_ID_PREFIX: &str = "tr_csv_";

/// The affirmative allow-list of sidecar banks that get a per-job history sweep, as
/// `external_account_id` prefixes. Source identity is the prefix (or the requisition id for
/// Enable Banking), never the display `provider` label: `bnp_` covers both BNP Paribas and
/// Hello bank! (one platform, two labels), and a label can be user-edited. Only feeds
/// proven complete over their window (a feed that silently drops rows would offset every earlier
/// day, and `ON CONFLICT DO NOTHING` would keep the wrong days). Each entry names the doc line
/// that proves it. Trade Republic (`tr_`) is deliberately absent: trade-republic.md:159 calls
/// its ledger "deliberately partial (TRANSFER_IN/OUT excluded)".
pub const COMPLETE_LEDGER_PREFIXES: &[&str] = &[
    // bourso-bank.md:34,59-60 — 90 days per account from its own /mouvements page; aggregated third-party accounts are excluded entirely
    "bourso_",
];

/// The `external_account_id` prefix of Revolut accounts. Source identity is the prefix, never
/// the display `provider` label, which is user-editable; rows synced before the prefix existed
/// still carry the raw Revolut id, so lookups match both forms.
pub const REVOLUT_ID_PREFIX: &str = "revolut_";

/// The affirmative allow-list of non-sidecar sources covered by the member-wide sweep, as
/// `external_account_id` prefixes (Enable Banking accounts are covered by their requisition id
/// instead). Only feeds proven complete over their window: revolut-sidecar.md:96 — the bounded
/// 90-day window is fetched for every real pocket, and non-EUR pockets import no transactions at
/// all, so their ledger is empty and nothing is drawn for them. The match is on the stored id
/// prefix, never on the editable `provider` label (#1447).
pub const COMPLETE_LEDGER_ID_PREFIXES: &[&str] = &[REVOLUT_ID_PREFIX];

/// Whether a stored `external_account_id` carries one of the allow-listed prefixes.
pub fn has_complete_ledger_id(external_account_id: Option<&str>) -> bool {
    external_account_id.is_some_and(|id| {
        COMPLETE_LEDGER_ID_PREFIXES
            .iter()
            .any(|prefix| id.starts_with(prefix))
    })
}

/// Providers that report an authoritative EUR valuation of every holding: a partial market total
/// would understate them, so their own total wins when a line cannot be priced, moved by the
/// quotes of the lines they valued (`value_holdings`).
pub const PROVIDER_VALUED: &[&str] = &[
    BOURSE_DIRECT,
    AMUNDI,
    CMES,
    NATIXIS,
    BOURSO,
    FORTUNEO,
    BNP,
    HELLO_BANK,
];

/// Accounts never priced from market quotes: Natixis and CMES employer funds (provider-valued)
/// are quoted nowhere, so a quote found for one of their tickers belongs to another instrument,
/// and asking for their `NATIXIS-` / `CMES-` fund codes only gets 404s. La Première Brique's
/// lines are loans, each carrying its own value (the capital still owed). Synced Linxea
/// contracts are checked separately via [`Account::is_synced_linxea`] so manual accounts labelled
/// `"Linxea"` keep live market pricing.
pub const NEVER_MARKET_PRICED: &[&str] = &[NATIXIS, CMES, PREMIERE_BRIQUE];

/// The fund codes the Natixis and CMES syncs store as tickers (their `fund_code_prefix`).
pub const NATIXIS_FUND_CODE_PREFIX: &str = "NATIXIS-";
pub const CMES_FUND_CODE_PREFIX: &str = "CMES-";
/// The ticker of a Linxea support without an ISIN (the euro fund).
pub const LINXEA_FUND_CODE_PREFIX: &str = "LINXEA-";
/// The prefix of La Première Brique's loan and subscription lines; [`is_fund_code`] keeps them away
/// from any quote.
pub const PREMIERE_BRIQUE_LINE_PREFIX: &str = "LPB-";

/// A Natixis, CMES, or Linxea fund code, or a La Première Brique loan: no market quotes it, so
/// neither Yahoo (prices, history, dividends) nor Nasdaq is asked for one.
pub fn is_fund_code(ticker: &str) -> bool {
    let upper = ticker.trim().to_uppercase();
    [
        NATIXIS_FUND_CODE_PREFIX,
        CMES_FUND_CODE_PREFIX,
        LINXEA_FUND_CODE_PREFIX,
        PREMIERE_BRIQUE_LINE_PREFIX,
    ]
    .iter()
    .any(|prefix| upper.starts_with(prefix))
}

/// Whether a line can have a security profile (sector, country, composition). A La Première
/// Brique loan has none: the weekly sweep would only spend its batch on them, ahead of the
/// member's real instruments, since a ticker never fetched goes first.
pub fn has_security_profile(ticker: &str) -> bool {
    !ticker
        .trim()
        .to_uppercase()
        .starts_with(PREMIERE_BRIQUE_LINE_PREFIX)
}

/// AccountService.isProviderValued: a synced CORUM Life, Yomoni or Linxea contract, or a
/// provider-valued provider.
pub fn is_provider_valued(account: &Account) -> bool {
    account.is_synced_corum_life()
        || account.is_synced_yomoni_life()
        || account.is_synced_linxea()
        || account
            .provider
            .as_deref()
            .is_some_and(|p| PROVIDER_VALUED.contains(&p))
}

pub fn is_never_market_priced(account: &Account) -> bool {
    account.is_synced_linxea()
        || account
            .provider
            .as_deref()
            .is_some_and(|p| NEVER_MARKET_PRICED.contains(&p))
}

/// CaisseEpargneSyncService.isInsurerContract: a synced PER or assurance vie of Caisse d'Epargne
/// or Banque Populaire, valued from the insurer's own unit prices.
///
/// Sync provenance (`ce_` / `bp_` external id prefix) is authoritative whenever an external id is
/// present, so renaming the user-editable `provider` label never drops classification between
/// syncs and accounts synced from other providers cannot be misclassified. When `external_account_id`
/// is absent (legacy rows without a stored external id), falls back to the provider name for
/// backwards compatibility.
pub fn is_insurer_contract(account: &Account) -> bool {
    if !matches!(
        account.account_type,
        AccountType::Per | AccountType::AssuranceVie
    ) || account.is_manual
    {
        return false;
    }
    match account
        .external_account_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())
    {
        Some(id) => {
            id.starts_with(CAISSE_EPARGNE_ID_PREFIX) || id.starts_with(BANQUE_POPULAIRE_ID_PREFIX)
        }
        None => {
            let provider = account.provider.as_deref();
            provider == Some(CAISSE_EPARGNE)
                || provider.is_some_and(|p| p.starts_with(BANQUE_POPULAIRE))
        }
    }
}
