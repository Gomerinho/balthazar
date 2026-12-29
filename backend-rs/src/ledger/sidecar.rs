//! The bank connectors and what their sidecars share: the identity of each, the error codes of the
//! strict `{"detail": "<CODE>"}` contract, the common transaction shape and the per-source sync
//! outcome.

use std::fmt;
use std::str::FromStr;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::model::CORUM_LIFE_EXTERNAL_ID_PREFIX;
use super::providers;
use crate::db::UnknownVariant;

/// Stable failure codes the connector sidecars return in their `detail` field, persisted on each
/// `*_session.last_sync_error` column. Variant names are the persisted and wire values: never
/// rename one. Which codes a given bank may emit is declared by [`SidecarBank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SidecarErrorCode {
    /// The bank refused the login identifier or the password.
    InvalidCredentials,
    /// The one-time code (SMS, e-mail) was wrong; the same attempt can take another try.
    InvalidOtp,
    /// The verification code by e-mail was wrong, expired, or already used. The caller can retry
    /// with a new one: the portal itself offers to re-send.
    MfaInvalid,
    /// The pending login is unknown, used, expired or belongs to someone else.
    AuthAttemptExpired,
    /// The persisted provider session is no longer accepted.
    SessionExpired,
    /// Nobody approved the app push or mobile confirmation in time.
    AppValidationTimeout,
    /// The saver refused the confirmation request in the app.
    AppValidationCancelled,
    CaptchaBlocked,
    /// BoursoBank parked the login on its fraud-education notice
    /// (`/infos-profil/pedagogie-fraude/...`). The credentials were accepted; the holder must tick
    /// the notice on the bank's website, then retry. Never auto-acknowledged: it is a legal notice.
    FraudAckRequired,
    /// The access holds several identities (`/connexion/lister-identites`) and the sidecar could
    /// not single out the personal one, or found only business identities. Business identities are
    /// not synced.
    IdentitySelectionUnsupported,
    /// The bank asked for a second factor this connector does not drive (SMS, e-mail, Digipass,
    /// Safetrans).
    MfaTypeUnsupported,
    /// The site parked the login on a notice only the saver can act on (terms to accept, contact
    /// details to fill in). The credentials were accepted.
    ActionRequired,
    /// Fortuneo requires the user to defer or complete the MiFID investor profile.
    InvestorProfileRequired,
    /// The first visit to the client space is not finished on the portal -- a choice of
    /// communication channels or a signature to place. Only the account holder can do it.
    FirstVisitPending,
    /// No e-mail address is attached to the account, so no code can be sent. Sofidy's own advice is
    /// to contact the Service Associés.
    EmailUnreachable,
    /// The account is dormant and the portal refuses to authenticate it.
    AccountInactive,
    /// Sofidy's brute-force counter is armed. A wrong password is answered with a JSON body saying
    /// so, and this must never read as INVALID_CREDENTIALS: the fix is to wait, not to retype the
    /// password.
    RateLimited,
    /// The account holds more than one real-estate contract, so one is not unambiguously the
    /// account to sync.
    MultipleContracts,
    /// The login keypad is not the one the sidecar knows; nothing was clicked or sent.
    KeypadChanged,
    /// The user took longer than the keypad's lifetime to click the digits. Nothing was clicked.
    KeypadExpired,
    /// The clicked positions are not a valid choice on a ten-key pad (length or range).
    InvalidPositions,
    InvalidSessionState,
    /// A fetched snapshot was partial or failed financial reconciliation.
    PortfolioIncomplete,
    /// The bank changed an expected page or protocol structure.
    UpstreamFormatChanged,
    /// The bank or the isolated sidecar could not be reached.
    UpstreamUnavailable,
    /// Upstream data was present but malformed or internally inconsistent.
    InvalidData,
    /// An unexpected local failure prevented safe completion.
    InternalError,
}

impl SidecarErrorCode {
    /// Every code, in declaration order.
    pub const ALL: &'static [SidecarErrorCode] = &[
        SidecarErrorCode::InvalidCredentials,
        SidecarErrorCode::InvalidOtp,
        SidecarErrorCode::MfaInvalid,
        SidecarErrorCode::AuthAttemptExpired,
        SidecarErrorCode::SessionExpired,
        SidecarErrorCode::AppValidationTimeout,
        SidecarErrorCode::AppValidationCancelled,
        SidecarErrorCode::CaptchaBlocked,
        SidecarErrorCode::FraudAckRequired,
        SidecarErrorCode::IdentitySelectionUnsupported,
        SidecarErrorCode::MfaTypeUnsupported,
        SidecarErrorCode::ActionRequired,
        SidecarErrorCode::InvestorProfileRequired,
        SidecarErrorCode::FirstVisitPending,
        SidecarErrorCode::EmailUnreachable,
        SidecarErrorCode::AccountInactive,
        SidecarErrorCode::RateLimited,
        SidecarErrorCode::MultipleContracts,
        SidecarErrorCode::KeypadChanged,
        SidecarErrorCode::KeypadExpired,
        SidecarErrorCode::InvalidPositions,
        SidecarErrorCode::InvalidSessionState,
        SidecarErrorCode::PortfolioIncomplete,
        SidecarErrorCode::UpstreamFormatChanged,
        SidecarErrorCode::UpstreamUnavailable,
        SidecarErrorCode::InvalidData,
        SidecarErrorCode::InternalError,
    ];

    /// The persisted and wire name (Java's `name()`).
    pub fn as_str(self) -> &'static str {
        match self {
            SidecarErrorCode::InvalidCredentials => "INVALID_CREDENTIALS",
            SidecarErrorCode::InvalidOtp => "INVALID_OTP",
            SidecarErrorCode::MfaInvalid => "MFA_INVALID",
            SidecarErrorCode::AuthAttemptExpired => "AUTH_ATTEMPT_EXPIRED",
            SidecarErrorCode::SessionExpired => "SESSION_EXPIRED",
            SidecarErrorCode::AppValidationTimeout => "APP_VALIDATION_TIMEOUT",
            SidecarErrorCode::AppValidationCancelled => "APP_VALIDATION_CANCELLED",
            SidecarErrorCode::CaptchaBlocked => "CAPTCHA_BLOCKED",
            SidecarErrorCode::FraudAckRequired => "FRAUD_ACK_REQUIRED",
            SidecarErrorCode::IdentitySelectionUnsupported => "IDENTITY_SELECTION_UNSUPPORTED",
            SidecarErrorCode::MfaTypeUnsupported => "MFA_TYPE_UNSUPPORTED",
            SidecarErrorCode::ActionRequired => "ACTION_REQUIRED",
            SidecarErrorCode::InvestorProfileRequired => "INVESTOR_PROFILE_REQUIRED",
            SidecarErrorCode::FirstVisitPending => "FIRST_VISIT_PENDING",
            SidecarErrorCode::EmailUnreachable => "EMAIL_UNREACHABLE",
            SidecarErrorCode::AccountInactive => "ACCOUNT_INACTIVE",
            SidecarErrorCode::RateLimited => "RATE_LIMITED",
            SidecarErrorCode::MultipleContracts => "MULTIPLE_CONTRACTS",
            SidecarErrorCode::KeypadChanged => "KEYPAD_CHANGED",
            SidecarErrorCode::KeypadExpired => "KEYPAD_EXPIRED",
            SidecarErrorCode::InvalidPositions => "INVALID_POSITIONS",
            SidecarErrorCode::InvalidSessionState => "INVALID_SESSION_STATE",
            SidecarErrorCode::PortfolioIncomplete => "PORTFOLIO_INCOMPLETE",
            SidecarErrorCode::UpstreamFormatChanged => "UPSTREAM_FORMAT_CHANGED",
            SidecarErrorCode::UpstreamUnavailable => "UPSTREAM_UNAVAILABLE",
            SidecarErrorCode::InvalidData => "INVALID_DATA",
            SidecarErrorCode::InternalError => "INTERNAL_ERROR",
        }
    }
}

impl fmt::Display for SidecarErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SidecarErrorCode {
    type Err = UnknownVariant;

    fn from_str(value: &str) -> Result<Self, UnknownVariant> {
        SidecarErrorCode::ALL
            .iter()
            .copied()
            .find(|code| code.as_str() == value)
            .ok_or_else(|| UnknownVariant {
                kind: "SidecarErrorCode",
                value: value.to_owned(),
            })
    }
}

/// A code the bank never declared, refused because its session table's CHECK would reject it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{bank} does not declare {code}")]
pub struct UndeclaredCode {
    pub bank: SidecarBank,
    pub code: SidecarErrorCode,
}

/// What `ledger` and `accounts` know about one connector. What it does is in
/// `connectors::registry`.
pub struct BankSpec {
    /// Stored in `sidecar_session.bank` and returned by the API: never rename one.
    pub code: &'static str,
    /// Stable source id shared by the scheduler, connector reports and MCP.
    pub source: &'static str,
    /// How the bank is named to the user and in logs.
    pub label: &'static str,
    /// The provider written on its accounts. A connector serving a second brand names that one
    /// itself (Hello bank!, Crédit Mutuel, a regional Banque Populaire).
    pub provider: &'static str,
    /// The `app.sidecars.<name>` key the sidecar's base URL is read from.
    pub service: &'static str,
    /// What the `external_account_id` of its accounts starts with: the source identity that
    /// scopes history reconstruction (`bnp_` covers Hello bank! too, same platform).
    pub id_prefix: &'static str,
    /// The connection that goes with its last account. None: deleting accounts keeps it.
    pub connection: Option<Connection>,
}

pub struct Connection {
    /// Named to the member who deletes its last account.
    pub name: &'static str,
    pub accounts: Accounts,
}

/// Which accounts the connection feeds, by `external_account_id`.
pub enum Accounts {
    /// Those starting with the connector's `id_prefix`.
    IdPrefix,
    Prefix(&'static str),
    Id(&'static str),
}

/// One entry per connector: the variant and its [`BankSpec`], so that neither can be missing and
/// a second entry of the same name does not compile.
macro_rules! banks {
    ($($(#[$doc:meta])* $bank:ident => $spec:expr,)+) => {
        /// The bank connectors. Declaration order is the order their interrupted syncs are
        /// recovered in at startup.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
        pub enum SidecarBank {
            $($(#[$doc])* $bank,)+
        }

        impl SidecarBank {
            /// Every connector, in declaration order.
            pub const ALL: &'static [SidecarBank] = &[$(SidecarBank::$bank),+];

            pub const fn spec(self) -> &'static BankSpec {
                match self {
                    $(SidecarBank::$bank => &$spec,)+
                }
            }
        }
    };
}

banks! {
    Amex => BankSpec {
        code: "AMEX",
        source: "amex",
        label: "Amex",
        provider: "American Express",
        service: "amex-auth",
        id_prefix: "amex_",
        connection: None,
    },
    Amundi => BankSpec {
        code: "AMUNDI",
        source: "amundi",
        label: "Amundi",
        provider: providers::AMUNDI,
        service: "amundi-auth",
        id_prefix: "amundi_",
        connection: Some(Connection {
            name: "Amundi",
            accounts: Accounts::IdPrefix,
        }),
    },
    /// Same BPCE platform and sidecar contract as `CAISSE_EPARGNE`, so the same codes.
    BanquePopulaire => BankSpec {
        code: "BANQUE_POPULAIRE",
        source: "banque-populaire",
        label: "Banque Populaire",
        provider: providers::BANQUE_POPULAIRE,
        service: "banque-populaire-auth",
        id_prefix: providers::BANQUE_POPULAIRE_ID_PREFIX,
        connection: None,
    },
    /// BNP Paribas and Hello bank! (same platform, other base URL). The customer number opens an
    /// attempt, the member clicks the six digits on the bank's shuffled keypad, then confirms the
    /// strong authentication (Clé Digitale app or SMS code). No password or code is ever stored.
    Bnp => BankSpec {
        code: "BNP",
        source: "bnp",
        label: "BNP Paribas",
        provider: providers::BNP,
        service: "bnp-auth",
        id_prefix: "bnp_",
        connection: Some(Connection {
            name: "BNP Paribas",
            accounts: Accounts::IdPrefix,
        }),
    },
    BourseDirect => BankSpec {
        code: "BOURSE_DIRECT",
        source: "bourse-direct",
        label: "Bourse Direct",
        provider: providers::BOURSE_DIRECT,
        service: "bourse-direct-auth",
        id_prefix: "bd_",
        connection: Some(Connection {
            name: "Bourse Direct",
            accounts: Accounts::IdPrefix,
        }),
    },
    /// There is no `INVALID_OTP`: BoursoBank's only supported second factor is an app push, so no
    /// code is ever submitted.
    Bourso => BankSpec {
        code: "BOURSO",
        source: "bourso",
        label: "BoursoBank",
        provider: providers::BOURSO,
        service: "bourso-auth",
        id_prefix: "bourso_",
        connection: Some(Connection {
            name: "BoursoBank",
            accounts: Accounts::IdPrefix,
        }),
    },
    /// Bricks.co always e-mails a code after the password, so no stored password can log in again
    /// unattended: the session (the browser state, about 30 days) waits for the member to reconnect.
    Bricks => BankSpec {
        code: "BRICKS",
        source: "bricks",
        label: "Bricks",
        provider: providers::BRICKS,
        service: "bricks-auth",
        id_prefix: "bricks_",
        connection: Some(Connection {
            name: "Bricks",
            accounts: Accounts::IdPrefix,
        }),
    },
    /// The codes from `INVALID_CREDENTIALS` to `INVALID_POSITIONS`, bar `SESSION_EXPIRED` and
    /// `INVALID_SESSION_STATE`, belong to the browser login (`/initiate`, `/keypad`, `/complete`).
    /// They can never deactivate a stored session: a failed login says nothing about the session
    /// already held.
    CaisseEpargne => BankSpec {
        code: "CAISSE_EPARGNE",
        source: "caisse-epargne",
        label: "Caisse d'Epargne",
        provider: providers::CAISSE_EPARGNE,
        service: "caisse-epargne-auth",
        id_prefix: providers::CAISSE_EPARGNE_ID_PREFIX,
        connection: None,
    },
    /// The second factor is a mobile confirmation or an SMS code, depending on how the saver's
    /// access is set up.
    Cic => BankSpec {
        code: "CIC",
        source: "cic",
        label: "CIC",
        provider: providers::CIC,
        service: "cic-auth",
        id_prefix: "cic_",
        connection: Some(Connection {
            name: "CIC",
            accounts: Accounts::IdPrefix,
        }),
    },
    /// The second factor is a mobile confirmation or an SMS code, depending on how the saver's
    /// access is set up.
    Cmes => BankSpec {
        code: "CMES",
        source: "cmes",
        label: "Crédit Mutuel Épargne Salariale",
        provider: providers::CMES,
        service: "cmes-auth",
        id_prefix: "cmes_",
        connection: Some(Connection {
            name: "Crédit Mutuel / CIC Épargne Salariale",
            accounts: Accounts::IdPrefix,
        }),
    },
    Corum => BankSpec {
        code: "CORUM",
        source: "corum",
        label: "CORUM",
        provider: "CORUM",
        service: "corum-auth",
        id_prefix: "corum",
        connection: Some(Connection {
            name: "CORUM",
            accounts: Accounts::Prefix(CORUM_LIFE_EXTERNAL_ID_PREFIX),
        }),
    },
    Fortuneo => BankSpec {
        code: "FORTUNEO",
        source: "fortuneo",
        label: "Fortuneo",
        provider: providers::FORTUNEO,
        service: "fortuneo-auth",
        id_prefix: "ft_",
        connection: Some(Connection {
            name: "Fortuneo",
            accounts: Accounts::IdPrefix,
        }),
    },
    /// The sidecar logs in with the phone number and PIN, then waits for an in-app confirmation (or
    /// a 4-digit code when TR falls back to the v1 login). It stores no password: the session state
    /// holds only the refresh cookie, the device cookie and the subject. `INVALID_SESSION_STATE`
    /// ends the session, as a refresh cookie the sidecar cannot read can never be renewed.
    TradeRepublic => BankSpec {
        code: "TRADE_REPUBLIC",
        source: "trade-republic",
        label: "Trade Republic",
        provider: "Trade Republic",
        service: "tr-auth",
        id_prefix: "tr_",
        connection: Some(Connection {
            name: "Trade Republic",
            accounts: Accounts::IdPrefix,
        }),
    },
    /// The sign-in is approved in the bank's mobile app: there is no `INVALID_OTP`, because no code
    /// is submitted. Certicode is no longer the flow for a modern account.
    Lbp => BankSpec {
        code: "LBP",
        source: "lbp",
        label: "La Banque Postale",
        provider: "La Banque Postale",
        service: "lbp-auth",
        id_prefix: "lbp_",
        connection: Some(Connection {
            name: "La Banque Postale",
            accounts: Accounts::IdPrefix,
        }),
    },
    /// Linxea (assurance vie and PER) asks for an e-mail code on a device it does not know; the
    /// session remembers the device for 30 days, so stored credentials can log in again unattended
    /// while it lasts. Served in-process only (no Python sidecar).
    Linxea => BankSpec {
        code: "LINXEA",
        source: "linxea",
        label: "Linxea",
        provider: "Linxea",
        service: "linxea-auth",
        id_prefix: "linxea_",
        connection: Some(Connection {
            name: "Linxea",
            accounts: Accounts::IdPrefix,
        }),
    },
    /// Natixis always asks for a second factor (SMS, voice call or e-mail code), so no stored
    /// password can log in again unattended: an expired session waits for the saver to reconnect.
    Natixis => BankSpec {
        code: "NATIXIS",
        source: "natixis",
        label: "Natixis Interépargne",
        provider: providers::NATIXIS,
        service: "natixis-auth",
        id_prefix: "natixis_",
        connection: Some(Connection {
            name: "Natixis Interépargne",
            accounts: Accounts::IdPrefix,
        }),
    },
    Sofidy => BankSpec {
        code: "SOFIDY",
        source: "sofidy",
        label: "Sofidy",
        provider: "Sofidy",
        service: "sofidy-auth",
        id_prefix: "sofidy_",
        connection: None,
    },
    /// La Première Brique: e-mail and password with a reCAPTCHA v3 token, no second factor. The
    /// session is the browser's cookies, rewritten on every read; nothing re-signs in on its own,
    /// so an expired session waits for the member and a refused reCAPTCHA is never retried.
    PremiereBrique => BankSpec {
        code: "PREMIERE_BRIQUE",
        source: "premiere-brique",
        label: "La Première Brique",
        provider: providers::PREMIERE_BRIQUE,
        service: "premiere-brique-auth",
        id_prefix: "premiere_brique_",
        connection: Some(Connection {
            name: "La Première Brique",
            accounts: Accounts::IdPrefix,
        }),
    },
    /// A sign-in is always interactive, in the sidecar's remote browser. Its sidecar has its own
    /// contract, so it declares no code here; its session is in `revolut_session`.
    Revolut => BankSpec {
        code: "REVOLUT",
        source: "revolut",
        label: "Revolut",
        provider: "Revolut",
        service: "revolut-auth",
        id_prefix: providers::REVOLUT_ID_PREFIX,
        connection: None,
    },
    /// Its sidecar has its own contract, so it declares no code here; its session is in
    /// `degiro_session`, and it has one account, whose external id is the whole prefix.
    Degiro => BankSpec {
        code: "DEGIRO",
        source: "degiro",
        label: "DEGIRO",
        provider: "DEGIRO",
        service: "degiro-auth",
        id_prefix: "degiro-portfolio",
        connection: Some(Connection {
            name: "DEGIRO",
            accounts: Accounts::Id("degiro-portfolio"),
        }),
    },
}

/// Byte equality in a `const`, where `==` on strings is not available.
pub const fn same(left: &str, right: &str) -> bool {
    left.len() == right.len() && starts_with(left, right)
}

const fn starts_with(text: &str, prefix: &str) -> bool {
    let (text, prefix) = (text.as_bytes(), prefix.as_bytes());
    if prefix.len() > text.len() {
        return false;
    }
    let mut i = 0;
    while i < prefix.len() {
        if text[i] != prefix[i] {
            return false;
        }
        i += 1;
    }
    true
}

// Two connectors must never share a stored code, a source or a sidecar, and no one's accounts may
// be taken for another's.
const _: () = {
    let mut i = 0;
    while i < SidecarBank::ALL.len() {
        let mut j = 0;
        while j < SidecarBank::ALL.len() {
            let (a, b) = (SidecarBank::ALL[i].spec(), SidecarBank::ALL[j].spec());
            if i != j {
                assert!(!same(a.code, b.code), "two connectors with one code");
                assert!(!same(a.source, b.source), "two connectors with one source");
                assert!(
                    !same(a.service, b.service),
                    "two connectors with one sidecar"
                );
                assert!(
                    !starts_with(a.id_prefix, b.id_prefix),
                    "two connectors with overlapping account ids"
                );
            }
            j += 1;
        }
        i += 1;
    }
};

impl SidecarBank {
    pub const fn source(self) -> &'static str {
        self.spec().source
    }

    pub fn from_source(source: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|bank| bank.source() == source)
    }

    /// Whether a failure leaves the session unusable, so only a fresh login can replace it.
    pub fn ends_session(self, error: SidecarErrorCode) -> bool {
        use SidecarErrorCode::{
            ActionRequired, InvalidCredentials, InvalidSessionState, SessionExpired,
        };
        match self {
            SidecarBank::CaisseEpargne
            | SidecarBank::BanquePopulaire
            | SidecarBank::Bnp
            | SidecarBank::Bricks
            | SidecarBank::Lbp
            | SidecarBank::PremiereBrique
            | SidecarBank::TradeRepublic => matches!(error, SessionExpired | InvalidSessionState),
            SidecarBank::Natixis | SidecarBank::Corum | SidecarBank::Linxea => {
                matches!(error, SessionExpired | InvalidCredentials)
            }
            // A sync only meets ActionRequired when it logs in again with the stored password.
            // It is also what a refusal in unknown words reads as, a wrong password included:
            // replayed by every scheduled sync, that password would lock the member's access.
            SidecarBank::Cic | SidecarBank::Cmes => {
                matches!(error, SessionExpired | InvalidCredentials | ActionRequired)
            }
            SidecarBank::Amex
            | SidecarBank::Amundi
            | SidecarBank::BourseDirect
            | SidecarBank::Bourso
            | SidecarBank::Fortuneo
            | SidecarBank::Sofidy => error == SessionExpired,
            // They declare no code.
            SidecarBank::Revolut | SidecarBank::Degiro => false,
        }
    }

    /// Some login errors require user action without invalidating a previous good session.
    pub fn needs_reauth(self, error: SidecarErrorCode) -> bool {
        self.ends_session(error)
            || (error == SidecarErrorCode::InvalidCredentials
                && matches!(self, Self::Bourso | Self::Lbp | Self::Bnp | Self::Bricks))
    }

    /// The stored code.
    pub fn as_str(self) -> &'static str {
        self.spec().code
    }

    pub fn id_prefix(self) -> &'static str {
        self.spec().id_prefix
    }

    pub fn label(self) -> &'static str {
        self.spec().label
    }

    pub fn service_name(self) -> &'static str {
        self.spec().service
    }

    pub fn declares(self, code: SidecarErrorCode) -> bool {
        self.messages()
            .iter()
            .any(|(declared, _)| *declared == code)
    }

    /// Guards a write to this bank's `last_sync_error`, whose CHECK accepts only [`Self::codes`].
    pub fn require_declared(
        self,
        code: SidecarErrorCode,
    ) -> Result<SidecarErrorCode, UndeclaredCode> {
        if self.declares(code) {
            Ok(code)
        } else {
            Err(UndeclaredCode { bank: self, code })
        }
    }

    /// The code named by `detail`, or None when it is unknown or this bank does not declare it.
    pub fn parse(self, detail: Option<&str>) -> Option<SidecarErrorCode> {
        let code = detail?.parse().ok()?;
        self.declares(code).then_some(code)
    }

    /// The user-facing wording for one of this bank's codes.
    pub fn message(self, code: SidecarErrorCode) -> Result<&'static str, UndeclaredCode> {
        self.messages()
            .iter()
            .find(|(declared, _)| *declared == code)
            .map(|(_, message)| *message)
            .ok_or(UndeclaredCode { bank: self, code })
    }

    fn messages(self) -> &'static [(SidecarErrorCode, &'static str)] {
        use SidecarErrorCode::*;
        match self {
            SidecarBank::Amex => &[
                (InvalidCredentials, "Amex rejected the username or password"),
                (InvalidOtp, "Amex rejected the verification code"),
                (
                    AuthAttemptExpired,
                    "The Amex authentication attempt expired",
                ),
                (SessionExpired, "The Amex session expired"),
                (UpstreamFormatChanged, "The Amex website format changed"),
                (InvalidData, "Amex returned invalid account data"),
                (UpstreamUnavailable, "Amex is temporarily unavailable"),
                (InternalError, "Amex is temporarily unavailable"),
            ],
            SidecarBank::Amundi => &[
                (InvalidCredentials, "Amundi rejected the credentials"),
                (
                    CaptchaBlocked,
                    "Amundi asked for a captcha Picsou cannot solve",
                ),
                (InvalidOtp, "Amundi rejected the verification code"),
                (
                    AppValidationTimeout,
                    "The Amundi app validation was not confirmed in time",
                ),
                (
                    AuthAttemptExpired,
                    "The Amundi authentication attempt expired",
                ),
                (SessionExpired, "The Amundi session expired"),
                (
                    PortfolioIncomplete,
                    "Amundi returned incomplete savings plans",
                ),
                (UpstreamFormatChanged, "The Amundi website format changed"),
                (InvalidData, "Amundi returned invalid savings plan data"),
                (UpstreamUnavailable, "Amundi is temporarily unavailable"),
                (InternalError, "Amundi is temporarily unavailable"),
            ],
            SidecarBank::BanquePopulaire => &[
                (SessionExpired, "The Banque Populaire session expired"),
                (
                    InvalidSessionState,
                    "The stored Banque Populaire session is unusable",
                ),
                (
                    InvalidCredentials,
                    "Banque Populaire refused the identifier or password",
                ),
                (
                    KeypadExpired,
                    "The Banque Populaire keypad expired. Start again.",
                ),
                (
                    InvalidPositions,
                    "The keypad choice is not valid. Start again.",
                ),
                (
                    KeypadChanged,
                    "Banque Populaire changed its login page. Nothing was sent.",
                ),
                (
                    AppValidationTimeout,
                    "The sign-in was not approved in Sécur'Pass in time",
                ),
                (
                    AuthAttemptExpired,
                    "This Banque Populaire sign-in attempt expired. Start again.",
                ),
                (
                    UpstreamFormatChanged,
                    "The Banque Populaire data format changed",
                ),
                (
                    UpstreamUnavailable,
                    "Banque Populaire is temporarily unavailable",
                ),
                (InternalError, "Banque Populaire is temporarily unavailable"),
            ],
            SidecarBank::Bnp => &[
                (
                    SessionExpired,
                    "The BNP Paribas session expired, reconnect to resume syncing",
                ),
                (
                    InvalidSessionState,
                    "The stored BNP Paribas session is unusable",
                ),
                (
                    InvalidCredentials,
                    "BNP Paribas refused the customer number or the code",
                ),
                (
                    KeypadExpired,
                    "The BNP Paribas keypad expired. Start again.",
                ),
                (
                    InvalidPositions,
                    "The keypad choice is not valid. Start again.",
                ),
                (
                    KeypadChanged,
                    "BNP Paribas changed its login page. Nothing was sent.",
                ),
                (
                    MfaTypeUnsupported,
                    "BNP Paribas asked for a strong authentication Picsou does not support",
                ),
                (InvalidOtp, "BNP Paribas rejected the verification code"),
                (
                    AppValidationTimeout,
                    "The sign-in was not approved in the Clé Digitale app in time",
                ),
                (
                    AuthAttemptExpired,
                    "This BNP Paribas sign-in attempt expired. Start again.",
                ),
                (
                    RateLimited,
                    "BNP Paribas locked or delayed further attempts, try again later",
                ),
                (
                    ActionRequired,
                    "BNP Paribas asks for an action on its website before Picsou can sign in",
                ),
                (
                    PortfolioIncomplete,
                    "BNP Paribas returned an incomplete portfolio",
                ),
                (UpstreamFormatChanged, "The BNP Paribas data format changed"),
                (InvalidData, "BNP Paribas returned invalid account data"),
                (
                    UpstreamUnavailable,
                    "BNP Paribas is temporarily unavailable",
                ),
                (InternalError, "BNP Paribas is temporarily unavailable"),
            ],
            SidecarBank::Bricks => &[
                (InvalidCredentials, "Bricks rejected the e-mail or password"),
                (InvalidOtp, "Bricks rejected the verification code"),
                (
                    AuthAttemptExpired,
                    "This Bricks sign-in attempt expired. Start again.",
                ),
                (SessionExpired, "The Bricks session expired"),
                (
                    CaptchaBlocked,
                    "Bricks asked for a browser check Picsou cannot pass, try again later",
                ),
                (
                    MfaTypeUnsupported,
                    "Bricks asks for an authenticator-app code, which Picsou does not support",
                ),
                (
                    RateLimited,
                    "Bricks delayed further attempts, try again later",
                ),
                (
                    InvalidSessionState,
                    "The stored Bricks session is unreadable",
                ),
                (
                    PortfolioIncomplete,
                    "Bricks returned contracts that do not add up to its portfolio total",
                ),
                (UpstreamFormatChanged, "The Bricks data format changed"),
                (InvalidData, "Bricks returned invalid portfolio data"),
                (UpstreamUnavailable, "Bricks is temporarily unavailable"),
                (InternalError, "Bricks is temporarily unavailable"),
            ],
            SidecarBank::BourseDirect => &[
                (InvalidCredentials, "Bourse Direct rejected the credentials"),
                (InvalidOtp, "Bourse Direct rejected the verification code"),
                (
                    AuthAttemptExpired,
                    "The Bourse Direct authentication attempt expired",
                ),
                (SessionExpired, "The Bourse Direct session expired"),
                (
                    PortfolioIncomplete,
                    "Bourse Direct returned an incomplete portfolio",
                ),
                (
                    UpstreamFormatChanged,
                    "The Bourse Direct website format changed",
                ),
                (InvalidData, "Bourse Direct returned invalid portfolio data"),
                (
                    UpstreamUnavailable,
                    "Bourse Direct is temporarily unavailable",
                ),
                (InternalError, "Bourse Direct is temporarily unavailable"),
            ],
            SidecarBank::Bourso => &[
                (
                    InvalidCredentials,
                    "BoursoBank rejected the customer number or password",
                ),
                (
                    FraudAckRequired,
                    "BoursoBank needs you to log in on their website and validate the fraud-prevention notice once, then retry",
                ),
                (
                    IdentitySelectionUnsupported,
                    "BoursoBank lists several identities on this access and Picsou could not pick the personal one",
                ),
                (
                    MfaTypeUnsupported,
                    "BoursoBank asked for an SMS or e-mail code, which Picsou cannot handle. Switch your BoursoBank security settings to app validation.",
                ),
                (
                    AppValidationTimeout,
                    "The BoursoBank app validation was not confirmed in time",
                ),
                (
                    AuthAttemptExpired,
                    "The BoursoBank authentication attempt expired",
                ),
                (SessionExpired, "The BoursoBank session expired"),
                (
                    PortfolioIncomplete,
                    "BoursoBank returned an incomplete portfolio",
                ),
                (
                    UpstreamFormatChanged,
                    "The BoursoBank website format changed",
                ),
                (InvalidData, "BoursoBank returned invalid account data"),
                (UpstreamUnavailable, "BoursoBank is temporarily unavailable"),
                (InternalError, "BoursoBank is temporarily unavailable"),
            ],
            SidecarBank::CaisseEpargne => &[
                (SessionExpired, "The Caisse d'Epargne session expired"),
                (
                    InvalidSessionState,
                    "The stored Caisse d'Epargne session is unusable",
                ),
                (
                    InvalidCredentials,
                    "Caisse d'Epargne refused the identifier or password",
                ),
                (
                    KeypadExpired,
                    "The Caisse d'Epargne keypad expired. Start again.",
                ),
                (
                    InvalidPositions,
                    "The keypad choice is not valid. Start again.",
                ),
                (
                    KeypadChanged,
                    "Caisse d'Epargne changed its login page. Nothing was sent.",
                ),
                (
                    AppValidationTimeout,
                    "The sign-in was not approved in Sécur'Pass in time",
                ),
                (
                    AuthAttemptExpired,
                    "This Caisse d'Epargne sign-in attempt expired. Start again.",
                ),
                (
                    UpstreamFormatChanged,
                    "The Caisse d'Epargne data format changed",
                ),
                (
                    UpstreamUnavailable,
                    "Caisse d'Epargne is temporarily unavailable",
                ),
                (InternalError, "Caisse d'Epargne is temporarily unavailable"),
            ],
            SidecarBank::Lbp => &[
                (SessionExpired, "The La Banque Postale session expired"),
                (
                    InvalidSessionState,
                    "The stored La Banque Postale session is unusable",
                ),
                (
                    InvalidCredentials,
                    "La Banque Postale refused the identifier or password",
                ),
                (
                    KeypadExpired,
                    "The La Banque Postale keypad expired. Start again.",
                ),
                (
                    InvalidPositions,
                    "The keypad choice is not valid. Start again.",
                ),
                (
                    KeypadChanged,
                    "La Banque Postale changed its login page. Nothing was sent.",
                ),
                (
                    AppValidationTimeout,
                    "The sign-in was not approved in the mobile app in time",
                ),
                (
                    AuthAttemptExpired,
                    "This La Banque Postale sign-in attempt expired. Start again.",
                ),
                (
                    UpstreamFormatChanged,
                    "The La Banque Postale data format changed",
                ),
                (
                    UpstreamUnavailable,
                    "La Banque Postale is temporarily unavailable",
                ),
                (
                    InternalError,
                    "La Banque Postale is temporarily unavailable",
                ),
            ],
            SidecarBank::Cic => &[
                (
                    InvalidCredentials,
                    "CIC rejected the customer number or password, or locked the access",
                ),
                (
                    ActionRequired,
                    "CIC refused the login without a reason Picsou can read, or needs a step on their website (terms to accept, contact details). Log in there once to see why, then retry",
                ),
                (
                    MfaTypeUnsupported,
                    "CIC asked for a Digipass or Safetrans, which Picsou cannot handle. Switch your security settings to mobile confirmation or SMS.",
                ),
                (InvalidOtp, "CIC rejected the SMS code"),
                (
                    AppValidationTimeout,
                    "The mobile confirmation was not approved in time",
                ),
                (
                    AppValidationCancelled,
                    "The mobile confirmation was refused in the app",
                ),
                (AuthAttemptExpired, "The CIC authentication attempt expired"),
                (SessionExpired, "The CIC session expired"),
                (
                    PortfolioIncomplete,
                    "CIC returned an incomplete account list",
                ),
                (UpstreamFormatChanged, "The CIC website format changed"),
                (InvalidData, "CIC returned invalid account data"),
                (UpstreamUnavailable, "CIC is temporarily unavailable"),
                (InternalError, "CIC is temporarily unavailable"),
            ],
            SidecarBank::Cmes => &[
                (
                    InvalidCredentials,
                    "Crédit Mutuel Épargne Salariale rejected the login or password, or locked the access",
                ),
                (
                    ActionRequired,
                    "Crédit Mutuel Épargne Salariale refused the login without a reason Picsou can read, or needs a step on their website (terms to accept, contact details). Log in there once to see why, then retry",
                ),
                (
                    MfaTypeUnsupported,
                    "Crédit Mutuel Épargne Salariale asked for a Digipass or Safetrans, which Picsou cannot handle. Switch your security settings to mobile confirmation or SMS.",
                ),
                (
                    InvalidOtp,
                    "Crédit Mutuel Épargne Salariale rejected the SMS code",
                ),
                (
                    AppValidationTimeout,
                    "The mobile confirmation was not approved in time",
                ),
                (
                    AppValidationCancelled,
                    "The mobile confirmation was refused in the app",
                ),
                (
                    AuthAttemptExpired,
                    "The Crédit Mutuel Épargne Salariale authentication attempt expired",
                ),
                (
                    SessionExpired,
                    "The Crédit Mutuel Épargne Salariale session expired",
                ),
                (
                    PortfolioIncomplete,
                    "Crédit Mutuel Épargne Salariale returned incomplete plans",
                ),
                (
                    UpstreamFormatChanged,
                    "The Crédit Mutuel Épargne Salariale website format changed",
                ),
                (
                    InvalidData,
                    "Crédit Mutuel Épargne Salariale returned invalid plan data",
                ),
                (
                    UpstreamUnavailable,
                    "Crédit Mutuel Épargne Salariale is temporarily unavailable",
                ),
                (
                    InternalError,
                    "Crédit Mutuel Épargne Salariale is temporarily unavailable",
                ),
            ],
            SidecarBank::Corum => &[
                (InvalidCredentials, "CORUM rejected the credentials"),
                (SessionExpired, "The CORUM session expired"),
                (
                    MultipleContracts,
                    "This CORUM login holds more than one real-estate contract",
                ),
                (
                    PortfolioIncomplete,
                    "CORUM returned an incomplete portfolio",
                ),
                (UpstreamFormatChanged, "The CORUM website format changed"),
                (InvalidData, "CORUM returned invalid portfolio data"),
                (UpstreamUnavailable, "CORUM is temporarily unavailable"),
                (InternalError, "CORUM is temporarily unavailable"),
            ],
            SidecarBank::Fortuneo => &[
                (InvalidCredentials, "Fortuneo rejected the credentials"),
                (InvalidOtp, "Fortuneo rejected the verification code"),
                (
                    AuthAttemptExpired,
                    "The Fortuneo authentication attempt expired",
                ),
                (SessionExpired, "The Fortuneo session expired"),
                (
                    InvestorProfileRequired,
                    "Fortuneo requires the investor profile to be handled",
                ),
                (
                    PortfolioIncomplete,
                    "Fortuneo returned an incomplete portfolio",
                ),
                (UpstreamFormatChanged, "The Fortuneo website format changed"),
                (InvalidData, "Fortuneo returned invalid portfolio data"),
                (UpstreamUnavailable, "Fortuneo is temporarily unavailable"),
                (InternalError, "Fortuneo is temporarily unavailable"),
            ],
            SidecarBank::Linxea => &[
                (
                    InvalidCredentials,
                    "Linxea rejected the identifier or password",
                ),
                (
                    MfaTypeUnsupported,
                    "Linxea asked for a second factor other than the e-mail code",
                ),
                (InvalidOtp, "Linxea rejected the e-mail code"),
                (
                    RateLimited,
                    "Linxea blocked further attempts, try again later",
                ),
                (
                    AuthAttemptExpired,
                    "The Linxea authentication attempt expired",
                ),
                (
                    SessionExpired,
                    "The Linxea session expired, reconnect to resume syncing",
                ),
                (PortfolioIncomplete, "Linxea returned incomplete contracts"),
                (UpstreamFormatChanged, "The Linxea website format changed"),
                (InvalidData, "Linxea returned invalid contract data"),
                (UpstreamUnavailable, "Linxea is temporarily unavailable"),
                (InternalError, "Linxea is temporarily unavailable"),
            ],
            SidecarBank::Natixis => &[
                (
                    InvalidCredentials,
                    "Natixis Interépargne rejected the e-mail or password",
                ),
                (
                    MfaTypeUnsupported,
                    "Natixis Interépargne only offers passkey login or an unsupported second factor for this account",
                ),
                (
                    InvalidOtp,
                    "Natixis Interépargne rejected the verification code",
                ),
                (
                    RateLimited,
                    "Natixis Interépargne blocked further attempts, try again later",
                ),
                (
                    AuthAttemptExpired,
                    "The Natixis Interépargne authentication attempt expired",
                ),
                (
                    SessionExpired,
                    "The Natixis Interépargne session expired, reconnect to resume syncing",
                ),
                (
                    PortfolioIncomplete,
                    "Natixis Interépargne returned incomplete savings plans",
                ),
                (
                    UpstreamFormatChanged,
                    "The Natixis Interépargne website format changed",
                ),
                (
                    InvalidData,
                    "Natixis Interépargne returned invalid savings plan data",
                ),
                (
                    UpstreamUnavailable,
                    "Natixis Interépargne is temporarily unavailable",
                ),
                (
                    InternalError,
                    "Natixis Interépargne is temporarily unavailable",
                ),
            ],
            SidecarBank::PremiereBrique => &[
                (
                    InvalidCredentials,
                    "La Première Brique rejected the e-mail or the password",
                ),
                (SessionExpired, "The La Première Brique session expired"),
                (
                    CaptchaBlocked,
                    "La Première Brique's reCAPTCHA refused the sign-in, try again later",
                ),
                (
                    RateLimited,
                    "La Première Brique is rate-limiting requests, try again later",
                ),
                (
                    InvalidSessionState,
                    "The stored La Première Brique session is unusable",
                ),
                (
                    PortfolioIncomplete,
                    "La Première Brique's loans and schedule disagree",
                ),
                (
                    UpstreamFormatChanged,
                    "The La Première Brique website format changed",
                ),
                (
                    UpstreamUnavailable,
                    "La Première Brique is temporarily unavailable",
                ),
                (InvalidData, "La Première Brique returned invalid loan data"),
                (
                    InternalError,
                    "La Première Brique is temporarily unavailable",
                ),
            ],
            SidecarBank::Sofidy => &[
                (
                    InvalidCredentials,
                    "Sofidy rejected the associate code or the password",
                ),
                (MfaInvalid, "Sofidy rejected the verification code"),
                (
                    FirstVisitPending,
                    "Finish your first visit on the Sofidy client space first",
                ),
                (
                    EmailUnreachable,
                    "No e-mail address is attached to this Sofidy account",
                ),
                (AccountInactive, "This Sofidy account is inactive"),
                (
                    RateLimited,
                    "Sofidy is rate-limiting this login, try again later",
                ),
                (
                    AuthAttemptExpired,
                    "The Sofidy authentication attempt expired",
                ),
                (SessionExpired, "The Sofidy session expired"),
                (
                    PortfolioIncomplete,
                    "Sofidy returned an incomplete portfolio",
                ),
                (UpstreamFormatChanged, "The Sofidy website format changed"),
                (InvalidData, "Sofidy returned invalid portfolio data"),
                (UpstreamUnavailable, "Sofidy is temporarily unavailable"),
                (InternalError, "Sofidy is temporarily unavailable"),
            ],
            SidecarBank::TradeRepublic => &[
                (
                    InvalidCredentials,
                    "Trade Republic rejected the phone number or PIN",
                ),
                (InvalidOtp, "Trade Republic rejected the verification code"),
                (
                    AppValidationTimeout,
                    "The Trade Republic app confirmation was not given in time",
                ),
                (
                    AppValidationCancelled,
                    "The Trade Republic app confirmation was refused",
                ),
                (
                    AuthAttemptExpired,
                    "The Trade Republic authentication attempt expired",
                ),
                (SessionExpired, "The Trade Republic session expired"),
                (
                    InvalidSessionState,
                    "The stored Trade Republic session is unusable",
                ),
                (
                    RateLimited,
                    "Trade Republic is rate-limiting this login, try again later",
                ),
                (
                    UpstreamFormatChanged,
                    "The Trade Republic API format changed",
                ),
                (InvalidData, "Trade Republic returned invalid account data"),
                (
                    UpstreamUnavailable,
                    "Trade Republic is temporarily unavailable",
                ),
                (InternalError, "Trade Republic is temporarily unavailable"),
            ],
            SidecarBank::Revolut | SidecarBank::Degiro => &[],
        }
    }
}

impl fmt::Display for SidecarBank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SidecarBank {
    type Err = UnknownVariant;

    fn from_str(value: &str) -> Result<Self, UnknownVariant> {
        SidecarBank::ALL
            .iter()
            .copied()
            .find(|bank| bank.as_str() == value)
            .ok_or_else(|| UnknownVariant {
                kind: "SidecarBank",
                value: value.to_owned(),
            })
    }
}

/// A bank-sidecar transaction in the common shape used by cash-account importers. Every field may
/// be absent; importers skip a row without date or amount.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidecarTransaction {
    pub external_id: Option<String>,
    pub date: Option<NaiveDate>,
    pub description: Option<String>,
    pub amount: Option<Decimal>,
    pub counterparty: Option<String>,
    pub kind: Option<String>,
    /// The leg's own currency when the sidecar reports one; None means the account's. A Revolut
    /// exchange leg can be in another currency than the pocket it is listed on.
    pub currency: Option<String>,
}

/// The outcome of syncing one source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SyncStatus {
    Synced,
    Queued,
    SkippedNotConnected,
    NeedsReauth,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSyncResult {
    pub source: String,
    pub status: SyncStatus,
    pub message: String,
}

impl SourceSyncResult {
    /// Classifies a failed sync of `source` from the SyncException's `code` and `message`,
    /// recognizing only provider-defined authentication or session signals. The provider message
    /// never reaches the result.
    pub fn from_sync_exception(source: &str, code: Option<&str>, message: Option<&str>) -> Self {
        let needs_reauth = match source {
            "trade-republic" if code.is_none() => message == Some("AUTHENTICATION_ERROR"),
            "revolut" => {
                code == Some("SESSION_EXPIRED")
                    || (code.is_none() && message == Some("SESSION_EXPIRED"))
            }
            "louve" => matches!(code, Some("SESSION_EXPIRED" | "INVALID_SESSION_STATE")),
            "ibkr" | "simplefin" | "wise" => code == Some("SESSION_EXPIRED"),
            _ => SidecarBank::from_source(source).is_some_and(|bank| {
                bank.parse(code)
                    .is_some_and(|error| bank.needs_reauth(error))
            }),
        };
        let (status, message) = if needs_reauth {
            (SyncStatus::NeedsReauth, "Reauthentication required")
        } else {
            (SyncStatus::Failed, "Sync failed")
        };
        Self {
            source: source.to_owned(),
            status,
            message: message.to_owned(),
        }
    }
}
