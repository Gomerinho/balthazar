//! Typed configuration read from the same environment variables as the Java
//! backend's application.yml, with the same defaults.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use regex::Regex;

use crate::crypto::secrets;
use crate::env::Env;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{0}")]
    Invalid(String),
}

fn invalid(message: impl Into<String>) -> ConfigError {
    ConfigError::Invalid(message.into())
}

/// Where the database is (`DATABASE_URL`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseConfig {
    File(PathBuf),
    InMemory,
}

impl DatabaseConfig {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        if let Some(url) = env.non_blank("DATABASE_URL") {
            return Self::parse(&url);
        }
        Err(invalid(
            if env.non_blank("SPRING_DATASOURCE_URL").is_some() {
                "SPRING_DATASOURCE_URL is no longer read: rename it to DATABASE_URL"
            } else {
                "DATABASE_URL is required, for example sqlite:///data/picsou.db"
            },
        ))
    }

    /// Parses a SQLite URL (`sqlite:///path`, `sqlite::memory:`, `sqlite://:memory:`,
    /// `jdbc:sqlite:...`). Any other scheme is refused. The URL is never echoed: it can carry a
    /// password.
    pub fn parse(url: &str) -> Result<Self, ConfigError> {
        parse_sqlite_url(url.trim())?
            .ok_or_else(|| {
                invalid("DATABASE_URL must be a SQLite URL (sqlite:///path/to/picsou.db); no other database is supported")
            })
    }
}

fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

fn parse_sqlite_url(raw: &str) -> Result<Option<DatabaseConfig>, ConfigError> {
    let rest = if let Some(r) = raw.strip_prefix("jdbc:sqlite:") {
        r
    } else if let Some(r) = raw.strip_prefix("sqlite:") {
        r
    } else {
        return Ok(None);
    };

    // Strip RFC 3986 query (`?...`) and fragment (`#...`) before decoding the file path.
    let without_query_or_frag = rest.split(['?', '#']).next().unwrap_or_default();
    if without_query_or_frag == ":memory:" || without_query_or_frag == "//:memory:" {
        return Ok(Some(DatabaseConfig::InMemory));
    }

    // Handle `sqlite:///abs/path.db`, standard 3-slash Windows URIs `sqlite:///C:/Users/...`,
    // `sqlite://./rel/path.db`, `sqlite://C:/Users/...`, `sqlite:/abs/path.db`, and
    // `jdbc:sqlite:/abs/path.db`.
    let has_triple_slash = without_query_or_frag.starts_with("///");
    let raw_path = if let Some(abs) = without_query_or_frag.strip_prefix("///") {
        if abs.is_empty() {
            return Err(invalid("SQLite URL must name a database file path"));
        }
        if is_windows_drive_path(abs) {
            abs.to_owned()
        } else {
            format!("/{abs}")
        }
    } else if let Some(rel) = without_query_or_frag.strip_prefix("//") {
        if rel.is_empty() {
            return Err(invalid("SQLite URL must name a database file path"));
        }
        rel.to_owned()
    } else {
        if without_query_or_frag.is_empty() {
            return Err(invalid("SQLite URL must name a database file path"));
        }
        without_query_or_frag.to_owned()
    };

    let decoded = percent_encoding::percent_decode_str(&raw_path)
        .decode_utf8_lossy()
        .into_owned();
    let normalized = if has_triple_slash
        && let Some(stripped) = decoded.strip_prefix('/')
        && is_windows_drive_path(stripped)
    {
        stripped.to_owned()
    } else {
        decoded
    };

    Ok(Some(DatabaseConfig::File(PathBuf::from(normalized))))
}

#[derive(Debug, Clone)]
pub struct JwtConfig {
    pub secret: String,
    pub access_expiry: Duration,
    pub refresh_expiry: Duration,
    pub mfa_challenge_expiry: Duration,
}

#[derive(Debug, Clone)]
pub struct OAuthClientConfig {
    pub client_id: String,
    pub redirect_uri: String,
    pub access_token_ttl: Duration,
    pub refresh_token_ttl: Duration,
}

#[derive(Debug, Clone)]
pub struct EnableBankingConfig {
    pub application_id: String,
    pub key_id: String,
    pub redirect_uri: String,
    pub private_key: String,
    pub private_key_path: String,
    pub base_url: String,
}

/// Which peers may set the client address through X-Forwarded-For.
#[derive(Debug, Clone)]
pub enum TrustedProxies {
    None,
    Exact(IpAddr),
    Pattern(Regex),
}

impl TrustedProxies {
    pub fn trusts(&self, peer: &IpAddr) -> bool {
        match self {
            Self::None => false,
            Self::Exact(ip) => ip == peer,
            Self::Pattern(re) => re.is_match(&java_ip_string(peer)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolMode {
    /// Serve both Streamable HTTP (`/mcp`) and legacy SSE (`GET /mcp` + `/mcp/message`).
    Auto,
    Sse,
    Streamable,
}

impl ProtocolMode {
    pub fn parse(value: &str) -> Result<Self, String> {
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("AUTO") {
            Ok(Self::Auto)
        } else if trimmed.eq_ignore_ascii_case("SSE") {
            Ok(Self::Sse)
        } else if trimmed.eq_ignore_ascii_case("STREAMABLE") {
            Ok(Self::Streamable)
        } else {
            Err(format!(
                "MCP_PROTOCOL must be one of AUTO, SSE, or STREAMABLE (got '{trimmed}')"
            ))
        }
    }

    pub fn allows_streamable(self) -> bool {
        matches!(self, Self::Auto | Self::Streamable)
    }

    pub fn allows_sse(self) -> bool {
        matches!(self, Self::Auto | Self::Sse)
    }
}

/// Inet6Address.getHostAddress: eight lower-case hextets without leading zeros, no "::".
pub fn java_ip_string(ip: &IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => v6
                .segments()
                .iter()
                .map(|s| format!("{s:x}"))
                .collect::<Vec<_>>()
                .join(":"),
        },
    }
}

/// The variables `picsou export-archive` and `import-archive` read from the environment, as the
/// running server was configured with them, so the HTTP routes behave like the commands. It can
/// hold the encryption key, which `Debug` never shows.
#[derive(Clone, Default)]
pub struct ArchiveEnv(Env);

impl std::fmt::Debug for ArchiveEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ArchiveEnv(..)")
    }
}

impl ArchiveEnv {
    fn capture(env: &Env, enablebanking_key_path: &str) -> Self {
        let mut captured = Env::default();
        for key in [
            "PICSOU_SECRETS_DIR",
            "APP_CRYPTO_KEY_PATH",
            "CRYPTO_ENCRYPTION_KEY",
            "ENABLEBANKING_PRIVATE_KEY",
            "APP_VERSION",
        ] {
            if let Some(value) = env.raw(key) {
                captured.set(key, value);
            }
        }
        captured.set("ENABLEBANKING_PRIVATE_KEY_PATH", enablebanking_key_path);
        Self(captured)
    }

    pub fn env(&self) -> &Env {
        &self.0
    }

    /// Whether `CRYPTO_ENCRYPTION_KEY` is set: the server then ignores any key file.
    pub fn key_is_pinned(&self) -> bool {
        self.0
            .raw("CRYPTO_ENCRYPTION_KEY")
            .is_some_and(|v| !v.is_empty())
    }
}

/// The upload is held in memory and opened in place, and the database inside it, refused above
/// the same size once decompressed, is held beside it: the peak is about twice this value. 192 MiB
/// keeps that under the 512 MiB `mem_limit` of the `app` service in `docker/docker-compose.yml`.
/// An operator with a larger database and more memory raises it with
/// `PICSOU_ARCHIVE_MAX_UPLOAD_BYTES`.
pub const DEFAULT_ARCHIVE_MAX_UPLOAD_BYTES: u64 = 192 << 20;

#[derive(Debug, Clone)]
pub struct Config {
    pub is_dev: bool,
    pub replay_dir: Option<PathBuf>,
    pub server_address: IpAddr,
    pub server_port: u16,
    pub database: DatabaseConfig,
    pub timezone: Tz,
    /// Fixed clock instant from `PICSOU_DEV_NOW`, accepted only under `PICSOU_PROFILE=dev`.
    pub dev_now: Option<DateTime<Utc>>,
    pub app_version: String,
    pub jwt: JwtConfig,
    pub crypto_key: String,
    pub crypto_key_path: PathBuf,
    pub secrets_dir: Option<PathBuf>,
    pub spa_location: Option<PathBuf>,
    pub cors_allowed_origins: String,
    pub secure_cookies: bool,
    pub hsts_enabled: bool,
    pub trusted_proxies: TrustedProxies,
    pub login_rate_limit_enabled: bool,
    pub admin_recovery_enabled: bool,
    pub public_base_url: String,
    pub app_username: String,
    pub app_password_hash: String,
    pub mfa_issuer: String,
    pub persistent_session_expiry: Duration,
    pub persistent_session_rotation_grace: Duration,
    pub access_key_touch_throttle: Duration,
    pub oauth: OAuthClientConfig,
    pub enablebanking: EnableBankingConfig,
    pub sidecars: HashMap<&'static str, String>,
    /// APP_SIDECAR_API_KEY (app.sidecar.api-key), trimmed; None when blank.
    pub sidecar_api_key: Option<String>,
    pub mcp_enabled: bool,
    pub mcp_protocol: ProtocolMode,
    pub mcp_keep_alive_interval: String,
    pub valuation_enabled: bool,
    pub cerema_api_url: String,
    pub insee_api_url: String,
    pub geocoding_api_url: String,
    /// Price and market-data hosts Java hard-codes; overridable here so tests can stub them.
    pub yahoo_finance_base_url: String,
    /// Where a share's quote page and the logo it links are read from (market::instrument_logos).
    pub yahoo_quote_page_base_url: String,
    pub yahoo_logo_image_base_url: String,
    /// Where a mark is read from by ISIN, before Yahoo (market::instrument_logos).
    pub parqet_logo_base_url: String,
    pub coingecko_base_url: String,
    /// Optional COINGECKO_API_KEY (demo or pro); when unset, historical lookback is clamped to 364 days.
    pub coingecko_api_key: Option<String>,
    pub precious_metals_base_url: String,
    pub openfigi_base_url: String,
    pub justetf_base_url: String,
    pub boursorama_base_url: Option<String>,
    pub nasdaq_base_url: String,
    pub meria_base_url: String,
    pub okx_global_base_url: String,
    pub okx_eea_base_url: String,
    pub okx_us_base_url: String,
    /// The DuckDuckGo icon service Java hard-codes; overridable so tests can stub it.
    pub duckduckgo_icons_url: String,
    /// Base URLs of the providers Java hard-codes (sync module), overridable for tests.
    pub sync_urls: HashMap<&'static str, String>,
    /// Upstream bank base URLs for native in-process sidecars, overridable for wiremock tests.
    pub native_sidecar_urls: HashMap<&'static str, String>,
    /// Trade Republic WebSocket endpoint (`TRADE_REPUBLIC_WS_URL`).
    pub trade_republic_ws_url: String,
    pub startup_sync_enabled: bool,
    pub instrument_logos_enabled: bool,
    /// What the archive commands read from the environment, for the archive routes.
    pub archive_env: ArchiveEnv,
    /// The largest archive `POST /api/setup/import-archive` accepts (`PICSOU_ARCHIVE_MAX_UPLOAD_BYTES`).
    pub archive_max_upload_bytes: u64,
}

impl Config {
    /// The folder holding the database, the keys and the archive staging area: the SQLite file's
    /// folder. None for an in-memory database.
    pub fn data_dir(&self) -> Option<PathBuf> {
        let dir = match &self.database {
            DatabaseConfig::File(path) => path.parent().map(Path::to_path_buf),
            DatabaseConfig::InMemory => None,
        };
        dir.map(|d| {
            if d.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                d
            }
        })
    }

    /// Reads the encryption key again from `PICSOU_SECRETS_DIR` after an import replaced it,
    /// as `Config::load` would. A key set in the environment is never replaced.
    pub fn reload_crypto_key(&mut self) -> std::io::Result<()> {
        if self.archive_env.key_is_pinned() {
            return Ok(());
        }
        if let Some(dir) = &self.secrets_dir {
            let content = std::fs::read_to_string(dir.join("crypto_key"))?;
            let key = content.trim_end_matches('\n');
            if key.is_empty() {
                return Err(std::io::Error::other("the encryption key file is empty"));
            }
            self.crypto_key = key.to_owned();
        }
        Ok(())
    }
}

/// Provider name, its URL variable and the URL Java hard-codes. Java reads no variable for these;
/// the override exists so tests can point a provider at a stub.
pub const SYNC_URLS: &[(&str, &str, &str)] = &[
    ("binance", "BINANCE_BASE_URL", "https://api.binance.com"),
    ("kraken", "KRAKEN_BASE_URL", "https://api.kraken.com"),
    ("wise", "WISE_API_URL", "https://api.wise.com"),
    (
        "yomoni-cognito",
        "YOMONI_COGNITO_URL",
        "https://cognito-idp.eu-central-1.amazonaws.com",
    ),
    ("yomoni-api", "YOMONI_API_URL", "https://yomoni.fr/private"),
    (
        "ibkr-flex",
        "IBKR_FLEX_URL",
        "https://ndcdyn.interactivebrokers.com/AccountManagement/FlexWebService",
    ),
    ("louve", "LOUVE_ISSUER_URL", "https://app.louveinvest.com"),
    (
        "finary-clerk",
        "FINARY_CLERK_URL",
        "https://clerk.finary.com",
    ),
    ("finary-api", "FINARY_API_URL", "https://api.finary.com"),
    ("bitcoin", "BITCOIN_API_URL", "https://blockstream.info"),
    (
        "solana",
        "SOLANA_RPC_URL",
        "https://api.mainnet-beta.solana.com",
    ),
    // Archive nodes, for the on-chain history: they serve the state of old blocks.
    (
        "evm-ethereum-history",
        "EVM_ETHEREUM_HISTORY_RPC_URL",
        "https://rpc.mevblocker.io",
    ),
    (
        "evm-base-history",
        "EVM_BASE_HISTORY_RPC_URL",
        "https://mainnet.base.org",
    ),
    (
        "evm-ethereum",
        "EVM_ETHEREUM_RPC_URL",
        "https://ethereum-rpc.publicnode.com",
    ),
    (
        "evm-bnb",
        "EVM_BNB_RPC_URL",
        "https://bsc-rpc.publicnode.com",
    ),
    (
        "evm-polygon",
        "EVM_POLYGON_RPC_URL",
        "https://polygon-bor-rpc.publicnode.com",
    ),
    (
        "evm-arbitrum",
        "EVM_ARBITRUM_RPC_URL",
        "https://arbitrum-one-rpc.publicnode.com",
    ),
    (
        "evm-optimism",
        "EVM_OPTIMISM_RPC_URL",
        "https://optimism-rpc.publicnode.com",
    ),
    (
        "evm-base",
        "EVM_BASE_RPC_URL",
        "https://base-rpc.publicnode.com",
    ),
    (
        "evm-avalanche",
        "EVM_AVALANCHE_RPC_URL",
        "https://avalanche-c-chain-rpc.publicnode.com",
    ),
];

/// Upstream bank URLs for native in-process sidecars; overridable so tests point them at wiremock.
pub const NATIVE_SIDECAR_URLS: &[(&str, &str, &str)] = &[
    ("degiro", "DEGIRO_BASE_URL", "https://trader.degiro.nl"),
    ("cmes", "CMES_BASE_URL", "https://www.creditmutuel-ere.fr"),
    ("sofidy", "SOFIDY_BASE_URL", "https://moncompte.sofidy.com"),
    ("cic", "CIC_BASE_URL", "https://www.cic.fr"),
    (
        "credit-mutuel",
        "CREDIT_MUTUEL_BASE_URL",
        "https://www.creditmutuel.fr",
    ),
    (
        "bourso",
        "BOURSO_BASE_URL",
        "https://clients.boursobank.com",
    ),
    (
        "natixis-oauth",
        "NATIXIS_OAUTH_BASE_URL",
        "https://nie-auth.api.natixis.com/api/oauth",
    ),
    (
        "natixis-idp",
        "NATIXIS_IDP_BASE_URL",
        "https://auth-nie.natixis.com",
    ),
    (
        "natixis-api",
        "NATIXIS_API_BASE_URL",
        "https://nie.api.natixis.com",
    ),
    (
        "linxea-idp",
        "LINXEA_IDP_BASE_URL",
        "https://identity-api.linxea.com/api/v1",
    ),
    (
        "linxea-api",
        "LINXEA_API_BASE_URL",
        "https://contracts-api.linxea.com/api/v2",
    ),
    (
        "linxea-spa",
        "LINXEA_SPA_ORIGIN",
        "https://espaceclient.linxea.com",
    ),
];

/// Sidecars that exist only in-process (no container, no row in sidecars.tsv), with the URL
/// variable that may still point them elsewhere (tests point it at a wiremock sidecar).
pub const NATIVE_ONLY_SIDECAR_SERVICES: &[(&str, &str)] = &[("linxea-auth", "LINXEA_AUTH_URL")];

/// Sidecar compose service name, its URL variable, the production default and the dev default:
/// the rows of sidecars.tsv.
pub fn sidecars() -> impl Iterator<Item = [&'static str; 4]> {
    include_str!("sidecars.tsv")
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut columns = line.split('\t');
            std::array::from_fn(|_| columns.next().expect("sidecars.tsv has four columns"))
        })
}

/// Returns `true` if `url` asks for in-process native dispatch (`"native"` or `"native://..."`).
pub fn is_native_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.eq_ignore_ascii_case("native") || trimmed.to_ascii_lowercase().starts_with("native://")
}

/// Spring's relaxed boolean conversion: true/false, on/off, yes/no, 1/0.
fn parse_bool(key: &str, value: &str) -> Result<bool, ConfigError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Ok(true),
        "false" | "off" | "no" | "0" => Ok(false),
        _ => Err(invalid(format!("{key} must be a boolean"))),
    }
}

/// The dev profile of `make dev`. Anything but `dev` is production, the stricter of the two.
fn is_dev(env: &Env) -> bool {
    env.get("PICSOU_PROFILE").is_some_and(|p| p.trim() == "dev")
}

fn bool_or(env: &Env, key: &str, default: bool) -> Result<bool, ConfigError> {
    match env.get(key) {
        Some(v) => parse_bool(key, v),
        None => Ok(default),
    }
}

fn u64_or(env: &Env, key: &str, default: u64) -> Result<u64, ConfigError> {
    match env.get(key) {
        Some(v) => v
            .trim()
            .parse()
            .map_err(|_| invalid(format!("{key} must be a whole number"))),
        None => Ok(default),
    }
}

/// PICSOU_PROXY_IP: one plain IPv4 address without leading zeros (TrustedProxyBootstrap).
fn parse_proxy_ip(value: &str) -> Result<IpAddr, ConfigError> {
    // Rust refuses a leading zero, which some tools read as octal.
    value
        .parse()
        .map(IpAddr::V4)
        .map_err(|_| invalid("PICSOU_PROXY_IP must be one plain IPv4 address."))
}

/// An IANA zone id, as java.time.ZoneId.of accepts for region ids. Unknown ids fail startup.
pub fn parse_timezone(value: Option<&str>) -> Result<Tz, ConfigError> {
    let configured = value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("Europe/Paris");
    let id = if configured == "Z" { "UTC" } else { configured };
    id.parse::<Tz>().map_err(|_| {
        invalid(format!(
            "Invalid app.timezone: '{configured}'. Expected an IANA zone ID such as Europe/Paris or UTC."
        ))
    })
}

/// `PICSOU_DEV_NOW`: an RFC 3339 timestamp or `YYYY-MM-DD` date pinning `AppClock` in dev.
/// Rejected outside `PICSOU_PROFILE=dev` so production can never run on a frozen clock.
fn parse_dev_now(
    value: Option<&str>,
    dev: bool,
    timezone: Tz,
) -> Result<Option<DateTime<Utc>>, ConfigError> {
    let Some(raw) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    if !dev {
        return Err(invalid(
            "PICSOU_DEV_NOW is only allowed when PICSOU_PROFILE=dev",
        ));
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Ok(Some(dt.with_timezone(&Utc)));
    }
    if let Ok(date) = NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        let noon = date.and_hms_opt(12, 0, 0).expect("12:00:00 is valid");
        let dt = timezone
            .from_local_datetime(&noon)
            .earliest()
            .map_or_else(|| noon.and_utc(), |local| local.with_timezone(&Utc));
        return Ok(Some(dt));
    }
    Err(invalid(
        "PICSOU_DEV_NOW must be an RFC 3339 timestamp (e.g. 2026-06-15T12:00:00Z) or a YYYY-MM-DD date",
    ))
}

impl Config {
    /// Resolves the install secrets (SecretBootstrap) and then every key.
    /// LOGGING_FILE_NAME, else spring.log under LOGGING_FILE_PATH. Read on its own so the log is
    /// installed before the configuration loads: what loading warns about must reach it.
    pub fn log_file_of(env: &Env) -> Option<PathBuf> {
        env.non_blank("LOGGING_FILE_NAME")
            .map(PathBuf::from)
            .or_else(|| {
                env.non_blank("LOGGING_FILE_PATH")
                    .map(|dir| PathBuf::from(dir).join("spring.log"))
            })
    }

    /// LOGGING_FORMAT: `text`, the default, or `json`.
    pub fn log_json_of(env: &Env) -> Result<bool, ConfigError> {
        match env.non_blank("LOGGING_FORMAT").as_deref() {
            None | Some("text") => Ok(false),
            Some("json") => Ok(true),
            Some(_) => Err(invalid("LOGGING_FORMAT must be text or json")),
        }
    }

    /// Enable Banking private key path: `ENABLEBANKING_PRIVATE_KEY_PATH` when set (including an
    /// explicit empty value, which disables the file lookup so inline `ENABLEBANKING_PRIVATE_KEY`
    /// is used), otherwise `.local/keys/enablebanking-private.pem` under the `dev` profile or
    /// `/data/keys/enablebanking-private.pem`. Shared by startup, export, and import.
    pub fn enablebanking_private_key_path_of(env: &Env) -> String {
        env.or(
            "ENABLEBANKING_PRIVATE_KEY_PATH",
            if is_dev(env) {
                ".local/keys/enablebanking-private.pem"
            } else {
                "/data/keys/enablebanking-private.pem"
            },
        )
        .to_owned()
    }

    pub fn load(env: &Env) -> Result<Self, ConfigError> {
        // Used before this runs, by `main`; refused here with the other settings.
        Self::log_json_of(env)?;
        let secrets = secrets::bootstrap(env).map_err(|e| invalid(e.to_string()))?;
        Self::from_resolved(env, &secrets)
    }

    fn from_resolved(env: &Env, secrets: &secrets::Resolved) -> Result<Self, ConfigError> {
        let dev = is_dev(env);
        let private_key_path = Self::enablebanking_private_key_path_of(env);
        let database = DatabaseConfig::from_env(env)?;

        let jwt_secret = secrets
            .jwt_secret
            .clone()
            .ok_or_else(|| invalid("JWT_SECRET is required"))?;
        if jwt_secret.len() < 32 {
            return Err(invalid(
                "JWT_SECRET must be at least 32 characters (256 bits)",
            ));
        }
        let minutes = |key: &str, default: u64| {
            u64_or(env, key, default).map(|m| Duration::from_secs(m * 60))
        };
        let jwt = JwtConfig {
            secret: jwt_secret,
            access_expiry: minutes("APP_JWT_ACCESS_TOKEN_EXPIRY_MINUTES", 15)?,
            refresh_expiry: Duration::from_secs(
                u64_or(env, "APP_JWT_REFRESH_TOKEN_EXPIRY_DAYS", 7)? * 86_400,
            ),
            mfa_challenge_expiry: minutes("APP_JWT_MFA_CHALLENGE_EXPIRY_MINUTES", 5)?,
        };

        let hsts_raw = env.get("HSTS_ENABLED").unwrap_or("false");
        let hsts_enabled = matches!(
            hsts_raw.trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "yes" | "on"
        );
        if !hsts_enabled
            && !matches!(
                hsts_raw.trim().to_ascii_lowercase().as_str(),
                "false" | "0" | "no" | "off" | ""
            )
        {
            tracing::warn!("HSTS_ENABLED='{hsts_raw}' not understood, HSTS disabled.");
        }

        let proxy_ip = env
            .get("PICSOU_PROXY_IP")
            .filter(|v| !v.is_empty())
            .map(parse_proxy_ip)
            .transpose()?;
        let trusted_proxies = match env.raw("SERVER_TOMCAT_REMOTEIP_INTERNAL_PROXIES") {
            Some("") => TrustedProxies::None,
            Some(pattern) => {
                TrustedProxies::Pattern(Regex::new(&format!("^(?:{pattern})$")).map_err(|_| {
                    invalid(
                        "SERVER_TOMCAT_REMOTEIP_INTERNAL_PROXIES is not a valid regular expression",
                    )
                })?)
            }
            None => proxy_ip.map_or(TrustedProxies::None, TrustedProxies::Exact),
        };

        let sidecars = sidecars()
            .map(|[name, var, prod, dev_url]| {
                let value = match env.get(var) {
                    Some(v) => v.to_owned(),
                    None => (if dev { dev_url } else { prod }).to_owned(),
                };
                (name, value)
            })
            .chain(NATIVE_ONLY_SIDECAR_SERVICES.iter().map(|(name, var)| {
                let value = env
                    .get(var)
                    .map_or_else(|| format!("native://{name}"), str::to_owned);
                (*name, value)
            }))
            .collect();

        let replay_dir = match env.non_blank("PICSOU_REPLAY_DIR") {
            Some(dir) if dev => Some(PathBuf::from(dir)),
            Some(_) => {
                tracing::warn!("PICSOU_REPLAY_DIR is ignored outside PICSOU_PROFILE=dev");
                None
            }
            None => None,
        };
        let timezone = parse_timezone(env.get("APP_TIMEZONE"))?;
        let dev_now = parse_dev_now(env.get("PICSOU_DEV_NOW"), dev, timezone)?;
        let server_address = env
            .non_blank("SERVER_ADDRESS")
            .map(|a| {
                if a.eq_ignore_ascii_case("localhost") {
                    Ok(IpAddr::from([127, 0, 0, 1]))
                } else {
                    a.parse()
                        .map_err(|_| invalid("SERVER_ADDRESS must be an IP address"))
                }
            })
            .transpose()?
            .unwrap_or(IpAddr::from([0, 0, 0, 0]));
        Ok(Self {
            is_dev: dev,
            replay_dir,
            server_address,
            server_port: env
                .non_blank("SERVER_PORT")
                .map(|p| {
                    p.parse()
                        .map_err(|_| invalid("SERVER_PORT must be a port number"))
                })
                .transpose()?
                .unwrap_or(8080),
            database,
            timezone,
            dev_now,
            app_version: env.or("APP_VERSION", "dev").to_owned(),
            jwt,
            crypto_key: secrets.crypto_key.clone().unwrap_or_default(),
            crypto_key_path: PathBuf::from(
                env.or("APP_CRYPTO_KEY_PATH", "/data/.secrets/crypto_key"),
            ),
            secrets_dir: secrets.dir.clone(),
            spa_location: env.non_blank("SPA_LOCATION").map(PathBuf::from),
            cors_allowed_origins: env.or("ALLOWED_ORIGINS", "").to_owned(),
            secure_cookies: bool_or(env, "SECURE_COOKIES", !dev)?,
            hsts_enabled,
            trusted_proxies,
            login_rate_limit_enabled: bool_or(env, "APP_AUTH_LOGIN_RATE_LIMIT_ENABLED", !dev)?,
            admin_recovery_enabled: bool_or(env, "ADMIN_RECOVERY_ENABLED", false)?,
            public_base_url: env
                .or("PUBLIC_BASE_URL", "http://localhost:5173")
                .to_owned(),
            app_username: env.or("APP_USERNAME", "").to_owned(),
            app_password_hash: env.or("APP_PASSWORD_HASH", "").to_owned(),
            mfa_issuer: env.or("APP_MFA_ISSUER", "Balthazar").to_owned(),
            persistent_session_expiry: Duration::from_secs(
                u64_or(env, "APP_PERSISTENT_SESSION_EXPIRY_DAYS", 90)? * 86_400,
            ),
            persistent_session_rotation_grace: Duration::from_secs(u64_or(
                env,
                "APP_PERSISTENT_SESSION_ROTATION_GRACE_SECONDS",
                30,
            )?),
            access_key_touch_throttle: Duration::from_secs(u64_or(
                env,
                "APP_ACCESS_KEY_TOUCH_THROTTLE_SECONDS",
                300,
            )?),
            oauth: OAuthClientConfig {
                client_id: env.or("OAUTH_IOS_CLIENT_ID", "picsou-ios").to_owned(),
                redirect_uri: env
                    .or("OAUTH_IOS_REDIRECT_URI", "picsou://callback")
                    .to_owned(),
                access_token_ttl: minutes("OAUTH_ACCESS_TTL_MINUTES", 15)?,
                refresh_token_ttl: Duration::from_secs(
                    u64_or(env, "OAUTH_REFRESH_TTL_DAYS", 30)? * 86_400,
                ),
            },
            enablebanking: EnableBankingConfig {
                application_id: env.or("ENABLEBANKING_APPLICATION_ID", "").to_owned(),
                key_id: env.or("ENABLEBANKING_KEY_ID", "").to_owned(),
                redirect_uri: env
                    .or(
                        "ENABLEBANKING_REDIRECT_URI",
                        "https://localhost:5173/sync/callback",
                    )
                    .to_owned(),
                private_key: env.or("ENABLEBANKING_PRIVATE_KEY", "").to_owned(),
                private_key_path: private_key_path.clone(),
                base_url: env
                    .or("ENABLEBANKING_BASE_URL", "https://api.enablebanking.com")
                    .to_owned(),
            },
            sidecars,
            sidecar_api_key: env.non_blank("APP_SIDECAR_API_KEY"),
            mcp_enabled: bool_or(env, "MCP_ENABLED", true)?,
            mcp_protocol: ProtocolMode::parse(env.or("MCP_PROTOCOL", "AUTO")).map_err(invalid)?,
            mcp_keep_alive_interval: env.or("MCP_KEEP_ALIVE_INTERVAL", "60s").to_owned(),
            valuation_enabled: bool_or(env, "VALUATION_ENABLED", true)?,
            cerema_api_url: env
                .or("CEREMA_API_URL", "https://apidf-preprod.cerema.fr")
                .to_owned(),
            insee_api_url: env
                .or("INSEE_API_URL", "https://api.insee.fr/series/BDM/V1")
                .to_owned(),
            geocoding_api_url: env
                .or("GEOCODING_API_URL", "https://data.geopf.fr/geocodage")
                .to_owned(),
            yahoo_finance_base_url: env
                .or("YAHOO_FINANCE_BASE_URL", "https://query1.finance.yahoo.com")
                .to_owned(),
            yahoo_quote_page_base_url: env
                .or("YAHOO_QUOTE_PAGE_BASE_URL", "https://finance.yahoo.com")
                .to_owned(),
            yahoo_logo_image_base_url: env
                .or("YAHOO_LOGO_IMAGE_BASE_URL", "https://s.yimg.com")
                .to_owned(),
            parqet_logo_base_url: env
                .or("PARQET_LOGO_BASE_URL", "https://assets.parqet.com")
                .to_owned(),
            coingecko_base_url: env
                .or("COINGECKO_BASE_URL", "https://api.coingecko.com/api/v3")
                .to_owned(),
            coingecko_api_key: env.non_blank("COINGECKO_API_KEY"),
            precious_metals_base_url: env
                .or("PRECIOUS_METALS_BASE_URL", "https://www.loomis-fxgs.fr")
                .to_owned(),
            openfigi_base_url: env
                .or("OPENFIGI_BASE_URL", "https://api.openfigi.com")
                .to_owned(),
            justetf_base_url: env
                .or("JUSTETF_BASE_URL", "https://www.justetf.com")
                .to_owned(),
            boursorama_base_url: env.non_blank("BOURSORAMA_BASE_URL"),
            nasdaq_base_url: env
                .or("NASDAQ_BASE_URL", "https://api.nasdaq.com")
                .to_owned(),
            meria_base_url: env
                .or("MERIA_BASE_URL", "https://api.meria.com/v1")
                .to_owned(),
            okx_global_base_url: env
                .or("OKX_GLOBAL_BASE_URL", "https://www.okx.com")
                .to_owned(),
            okx_eea_base_url: env.or("OKX_EEA_BASE_URL", "https://eea.okx.com").to_owned(),
            okx_us_base_url: env.or("OKX_US_BASE_URL", "https://us.okx.com").to_owned(),
            duckduckgo_icons_url: env
                .or("DUCKDUCKGO_ICONS_URL", "https://icons.duckduckgo.com")
                .to_owned(),
            sync_urls: SYNC_URLS
                .iter()
                .map(|(name, var, default)| (*name, env.or(var, default).to_owned()))
                .collect(),
            native_sidecar_urls: NATIVE_SIDECAR_URLS
                .iter()
                .map(|(name, var, default)| (*name, env.or(var, default).to_owned()))
                .collect(),
            trade_republic_ws_url: env
                .or("TRADE_REPUBLIC_WS_URL", "wss://api.traderepublic.com/")
                .to_owned(),
            startup_sync_enabled: bool_or(env, "APP_STARTUP_SYNC_ENABLED", true)?,
            archive_env: ArchiveEnv::capture(env, &private_key_path),
            archive_max_upload_bytes: env
                .non_blank("PICSOU_ARCHIVE_MAX_UPLOAD_BYTES")
                .map(|v| {
                    v.parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(|| {
                        invalid(
                            "PICSOU_ARCHIVE_MAX_UPLOAD_BYTES must be a positive number of bytes",
                        )
                    })
                })
                .transpose()?
                .unwrap_or(DEFAULT_ARCHIVE_MAX_UPLOAD_BYTES),
            instrument_logos_enabled: bool_or(env, "INSTRUMENT_LOGOS_ENABLED", true)?,
        })
    }

    /// The base URL of a sync provider by its SYNC_URLS name.
    pub fn sync_url(&self, name: &str) -> &str {
        self.sync_urls
            .get(name)
            .map(String::as_str)
            .expect("a provider listed in SYNC_URLS")
    }

    /// The URL of a connector sidecar by its compose service name.
    pub fn sidecar_url(&self, name: &str) -> Option<&str> {
        self.sidecars.get(name).map(String::as_str)
    }

    /// The upstream bank base URL for a native in-process sidecar.
    pub fn native_sidecar_url(&self, name: &str) -> &str {
        self.native_sidecar_urls
            .get(name)
            .map(String::as_str)
            .expect("a bank listed in NATIVE_SIDECAR_URLS")
    }

    /// Rewrites configured outbound HTTP(S) base URLs to go through the dev-only local replay
    /// server at `replay_origin` (e.g. `http://127.0.0.1:43210`). No-op outside `dev`.
    pub fn apply_replay_base_url(&mut self, replay_origin: &str) {
        if !self.is_dev {
            return;
        }
        let origin = replay_origin.trim_end_matches('/');
        for field in [
            &mut self.enablebanking.base_url,
            &mut self.cerema_api_url,
            &mut self.insee_api_url,
            &mut self.geocoding_api_url,
            &mut self.yahoo_finance_base_url,
            &mut self.yahoo_quote_page_base_url,
            &mut self.yahoo_logo_image_base_url,
            &mut self.parqet_logo_base_url,
            &mut self.coingecko_base_url,
            &mut self.precious_metals_base_url,
            &mut self.openfigi_base_url,
            &mut self.justetf_base_url,
            &mut self.nasdaq_base_url,
            &mut self.meria_base_url,
            &mut self.okx_global_base_url,
            &mut self.okx_eea_base_url,
            &mut self.okx_us_base_url,
            &mut self.duckduckgo_icons_url,
        ] {
            *field = rewrite_for_replay(field, origin);
        }
        if let Some(url) = self.boursorama_base_url.as_mut() {
            *url = rewrite_for_replay(url, origin);
        }
        for url in self.sync_urls.values_mut() {
            *url = rewrite_for_replay(url, origin);
        }
        for url in self.native_sidecar_urls.values_mut() {
            *url = rewrite_for_replay(url, origin);
        }
        for (&service, url) in &mut self.sidecars {
            if !is_native_url(url) {
                *url = format!("{origin}/__replay/{service}");
            }
        }
    }
}

fn rewrite_for_replay(raw: &str, replay_origin: &str) -> String {
    let trimmed = raw.trim();
    if is_native_url(trimmed) || trimmed.starts_with(replay_origin) {
        return trimmed.to_owned();
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return trimmed.to_owned();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return trimmed.to_owned();
    }
    let Some(host) = parsed.host_str() else {
        return trimmed.to_owned();
    };
    let authority = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    let path = parsed.path().trim_end_matches('/');
    format!("{replay_origin}/__replay/{authority}{path}")
}
