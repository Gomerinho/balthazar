//! Typed configuration read from the same environment variables as the Java
//! backend's application.yml, with the same defaults.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono_tz::Tz;
use regex::Regex;

use crate::crypto::secrets;

/// Where configuration values come from: the process environment in production,
/// an explicit map in tests.
#[derive(Debug, Clone, Default)]
pub struct Env(HashMap<String, String>);

impl Env {
    pub fn from_process() -> Self {
        Self(std::env::vars().collect())
    }

    pub fn from_map<I, K, V>(vars: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self(
            vars.into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        )
    }

    /// The raw value, present even when empty.
    pub fn raw(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    /// The value as set; Spring's placeholder defaults apply only to an absent variable.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.raw(key)
    }

    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.0.insert(key.into(), value.into());
    }

    fn or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.get(key).unwrap_or(default)
    }

    fn non_blank(&self, key: &str) -> Option<String> {
        self.get(key)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{0}")]
    Invalid(String),
}

fn invalid(message: impl Into<String>) -> ConfigError {
    ConfigError::Invalid(message.into())
}

/// Target for the embedded SQLite engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SqliteTarget {
    File(PathBuf),
    InMemory,
}

/// Database configuration (`DATABASE_URL` or `SPRING_DATASOURCE_URL`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseConfig {
    Sqlite(SqliteTarget),
}

impl DatabaseConfig {
    /// Parses a SQLite URL (`sqlite:///path`, `sqlite::memory:`, `sqlite://:memory:`,
    /// `jdbc:sqlite:...`). Any other scheme is refused. The URL is never echoed: it can carry a
    /// password.
    pub fn parse(url: &str) -> Result<Self, ConfigError> {
        parse_sqlite_url(url.trim())?
            .map(Self::Sqlite)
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

fn parse_sqlite_url(raw: &str) -> Result<Option<SqliteTarget>, ConfigError> {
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
        return Ok(Some(SqliteTarget::InMemory));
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

    Ok(Some(SqliteTarget::File(PathBuf::from(normalized))))
}

#[derive(Debug, Clone)]
pub struct JwtConfig {
    pub secret: String,
    pub access_expiry: Duration,
    pub refresh_expiry: Duration,
    pub mfa_challenge_expiry: Duration,
    pub reauth_proof_expiry: Duration,
}

#[derive(Debug, Clone)]
pub struct OAuthClientConfig {
    pub client_id: String,
    pub redirect_uri: String,
    pub access_token_ttl: Duration,
    pub refresh_token_ttl: Duration,
}

#[derive(Debug, Clone)]
pub struct SsoConfig {
    pub issuer_uri: String,
    pub client_id: String,
    pub client_secret: String,
    pub provider_name: String,
    pub scopes: Vec<String>,
    pub groups_claim: String,
    pub admin_group: String,
    pub session_revalidate_after: Duration,
    pub idp_logout: bool,
}

impl SsoConfig {
    /// SsoProperties.evaluate: the issuer must be an absolute http(s) URI with a host, the client
    /// id set and the revalidation window positive. Anything else leaves SSO off.
    pub fn enabled(&self) -> bool {
        let issuer = self.issuer_uri.trim();
        if issuer.is_empty() || self.client_id.trim().is_empty() {
            return false;
        }
        let absolute = url::Url::parse(issuer).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| !h.is_empty())
        });
        absolute && !self.session_revalidate_after.is_zero()
    }

    /// Independent of `enabled`, as in SsoProperties: SSO settings that do not hold together must
    /// never reopen the password bootstrap of the first admin.
    pub fn admin_group_configured(&self) -> bool {
        !self.admin_group.trim().is_empty()
    }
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
            Self::Pattern(re) => re.is_match(&crate::http::client_ip::java_ip_string(peer)),
        }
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
    pub server_address: IpAddr,
    pub server_port: u16,
    pub database: DatabaseConfig,
    pub timezone: Tz,
    pub app_version: String,
    pub jwt: JwtConfig,
    pub crypto_key: String,
    pub crypto_key_path: PathBuf,
    pub secrets_dir: Option<PathBuf>,
    pub spa_location: Option<PathBuf>,
    pub log_file: Option<PathBuf>,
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
    pub sso: SsoConfig,
    pub enablebanking: EnableBankingConfig,
    pub sidecars: HashMap<&'static str, String>,
    /// APP_NATIVE_SIDECARS, true by default: the 5 pure-HTTP bank connectors run in-process
    /// (`native://<service>`). `false` sends them back to their Python sidecars for one release.
    pub native_sidecars: bool,
    /// APP_SIDECAR_API_KEY (app.sidecar.api-key), trimmed; None when blank.
    pub sidecar_api_key: Option<String>,
    pub mcp_enabled: bool,
    pub mcp_protocol: crate::mcp::ProtocolMode,
    pub mcp_keep_alive_interval: String,
    pub telemetry_dsn: String,
    pub telemetry_environment: String,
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
    pub update_check_enabled: bool,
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
    pub startup_sync_enabled: bool,
    pub instrument_logos_enabled: bool,
    pub dev_profile: bool,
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
            DatabaseConfig::Sqlite(SqliteTarget::File(path)) => {
                path.parent().map(Path::to_path_buf)
            }
            DatabaseConfig::Sqlite(SqliteTarget::InMemory) => None,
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
];

/// Sidecars with built-in native Rust implementations, used unless `APP_NATIVE_SIDECARS=false`
/// or an explicit `<BANK>_AUTH_URL` says otherwise.
pub const NATIVE_SIDECAR_SERVICES: &[&str] = &[
    "bourso-auth",
    "cic-auth",
    "cmes-auth",
    "degiro-auth",
    "natixis-auth",
];

/// Sidecars that exist only in-process (no container, no row in sidecars.tsv), with the URL
/// variable that may still point them elsewhere (tests point it at a wiremock sidecar).
pub const NATIVE_ONLY_SIDECAR_SERVICES: &[(&str, &str)] = &[("linxea-auth", "LINXEA_AUTH_URL")];

/// Sidecar compose service name, its URL variable, the production default and the dev default:
/// the rows of sidecars.tsv, which the Helm chart check and the workflow tests read too.
pub fn sidecars() -> impl Iterator<Item = [&'static str; 4]> {
    include_str!("sidecars.tsv")
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut columns = line.split('\t');
            std::array::from_fn(|_| columns.next().expect("sidecars.tsv has four columns"))
        })
}

/// Spring's relaxed boolean conversion: true/false, on/off, yes/no, 1/0.
fn parse_bool(key: &str, value: &str) -> Result<bool, ConfigError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Ok(true),
        "false" | "off" | "no" | "0" => Ok(false),
        _ => Err(invalid(format!("{key} must be a boolean"))),
    }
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

/// Spring's Duration conversion: a bare number of the default unit, or a value with a unit
/// suffix (ns, us, ms, s, m, h, d), or an ISO-8601 PT form.
pub fn parse_duration(value: &str, default_unit: Duration) -> Option<Duration> {
    let v = value.trim();
    if let Some(iso) = v.strip_prefix("PT").or_else(|| v.strip_prefix("pt")) {
        let (num, unit) = iso.split_at(iso.find(|c: char| c.is_ascii_alphabetic())?);
        let n: u64 = num.parse().ok()?;
        return match unit.to_ascii_uppercase().as_str() {
            "S" => Some(Duration::from_secs(n)),
            "M" => Some(Duration::from_secs(n * 60)),
            "H" => Some(Duration::from_secs(n * 3600)),
            _ => None,
        };
    }
    let split = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    let (num, unit) = v.split_at(split);
    let n: u64 = num.parse().ok()?;
    match unit {
        "" => Some(default_unit * u32::try_from(n).ok()?),
        "ns" => Some(Duration::from_nanos(n)),
        "us" => Some(Duration::from_micros(n)),
        "ms" => Some(Duration::from_millis(n)),
        "s" => Some(Duration::from_secs(n)),
        "m" => Some(Duration::from_secs(n * 60)),
        "h" => Some(Duration::from_secs(n * 3600)),
        "d" => Some(Duration::from_secs(n * 86_400)),
        _ => None,
    }
}

/// PICSOU_PROXY_IP: one plain IPv4 address without leading zeros (TrustedProxyBootstrap).
fn parse_proxy_ip(value: &str) -> Result<IpAddr, ConfigError> {
    let plain =
        Regex::new(r"^(0|[1-9][0-9]{0,2})(\.(0|[1-9][0-9]{0,2})){3}$").expect("static regex");
    let message = || invalid("PICSOU_PROXY_IP must be one plain IPv4 address.");
    if !plain.is_match(value)
        || value
            .split('.')
            .any(|o| o.parse::<u16>().map_or(true, |n| n > 255))
    {
        return Err(message());
    }
    value.parse().map_err(|_| message())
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

    /// Enable Banking private key path: `ENABLEBANKING_PRIVATE_KEY_PATH` when set (including an
    /// explicit empty value, which disables the file lookup so inline `ENABLEBANKING_PRIVATE_KEY`
    /// is used), otherwise `.local/keys/enablebanking-private.pem` under the `dev` profile or
    /// `/data/keys/enablebanking-private.pem`. Shared by startup, export, and import.
    pub fn enablebanking_private_key_path_of(env: &Env) -> String {
        let dev = env
            .get("SPRING_PROFILES_ACTIVE")
            .is_some_and(|p| p.split(',').any(|p| p.trim() == "dev"));
        env.or(
            "ENABLEBANKING_PRIVATE_KEY_PATH",
            if dev {
                ".local/keys/enablebanking-private.pem"
            } else {
                "/data/keys/enablebanking-private.pem"
            },
        )
        .to_owned()
    }

    pub fn load(env: &Env) -> Result<Self, ConfigError> {
        let secrets = secrets::bootstrap(env).map_err(|e| invalid(e.to_string()))?;
        Self::from_resolved(env, &secrets)
    }

    fn from_resolved(env: &Env, secrets: &secrets::Resolved) -> Result<Self, ConfigError> {
        let dev = env
            .get("SPRING_PROFILES_ACTIVE")
            .is_some_and(|p| p.split(',').any(|p| p.trim() == "dev"));

        let private_key_path = Self::enablebanking_private_key_path_of(env);
        let raw_db_url = env
            .non_blank("DATABASE_URL")
            .or_else(|| env.non_blank("SPRING_DATASOURCE_URL"))
            .ok_or_else(|| {
                invalid("DATABASE_URL is required, for example sqlite:///data/picsou.db")
            })?;
        let database = DatabaseConfig::parse(&raw_db_url)?;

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
            reauth_proof_expiry: minutes("APP_JWT_REAUTH_PROOF_EXPIRY_MINUTES", 5)?,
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

        let native_sidecars = bool_or(env, "APP_NATIVE_SIDECARS", true)?;
        let sidecars = sidecars()
            .map(|[name, var, prod, dev_url]| {
                let value = match env.get(var) {
                    Some(v) => v.to_owned(),
                    None if native_sidecars && NATIVE_SIDECAR_SERVICES.contains(&name) => {
                        format!("native://{name}")
                    }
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

        let log_file = Self::log_file_of(env);

        let sso = SsoConfig {
            issuer_uri: env.or("SSO_ISSUER_URI", "").to_owned(),
            client_id: env.or("SSO_CLIENT_ID", "").to_owned(),
            client_secret: env.or("SSO_CLIENT_SECRET", "").to_owned(),
            provider_name: env
                .non_blank("SSO_PROVIDER_NAME")
                .unwrap_or_else(|| "SSO".to_owned()),
            scopes: env
                .or("SSO_SCOPES", "openid,profile,email")
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            groups_claim: env
                .non_blank("SSO_GROUPS_CLAIM")
                .unwrap_or_else(|| "groups".to_owned()),
            admin_group: env.or("SSO_ADMIN_GROUP", "").to_owned(),
            session_revalidate_after: env
                .non_blank("SSO_SESSION_REVALIDATE_AFTER")
                .map(|v| {
                    parse_duration(&v, Duration::from_millis(1))
                        .ok_or_else(|| invalid("SSO_SESSION_REVALIDATE_AFTER must be a duration"))
                })
                .transpose()?
                .unwrap_or(Duration::from_secs(24 * 3600)),
            idp_logout: bool_or(env, "SSO_IDP_LOGOUT", false)?,
        };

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
            timezone: parse_timezone(env.get("APP_TIMEZONE"))?,
            app_version: env.or("APP_VERSION", "dev").to_owned(),
            jwt,
            crypto_key: secrets.crypto_key.clone().unwrap_or_default(),
            crypto_key_path: PathBuf::from(
                env.or("APP_CRYPTO_KEY_PATH", "/data/.secrets/crypto_key"),
            ),
            secrets_dir: secrets.dir.clone(),
            spa_location: env.non_blank("SPA_LOCATION").map(PathBuf::from),
            log_file,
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
            sso,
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
            native_sidecars,
            sidecar_api_key: env.non_blank("APP_SIDECAR_API_KEY"),
            mcp_enabled: bool_or(env, "MCP_ENABLED", true)?,
            mcp_protocol: crate::mcp::ProtocolMode::parse(env.or("MCP_PROTOCOL", "AUTO"))
                .map_err(invalid)?,
            mcp_keep_alive_interval: env.or("MCP_KEEP_ALIVE_INTERVAL", "60s").to_owned(),
            telemetry_dsn: env.or("APP_TELEMETRY_DSN", "").to_owned(),
            telemetry_environment: env.or("APP_TELEMETRY_ENVIRONMENT", "production").to_owned(),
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
            update_check_enabled: bool_or(env, "APP_UPDATE_CHECK_ENABLED", true)?,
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
            dev_profile: dev,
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_env() -> Env {
        Env::from_map([
            ("JWT_SECRET", "0123456789abcdef0123456789abcdef"),
            ("CRYPTO_ENCRYPTION_KEY", "0123456789abcdef0123456789abcdef"),
            ("DATABASE_URL", "sqlite::memory:"),
        ])
    }

    #[test]
    fn the_default_upload_limit_leaves_room_for_the_archive_in_the_app_memory_budget() {
        let config = Config::load(&base_env()).unwrap();
        assert_eq!(config.archive_max_upload_bytes, 192 << 20);
        assert!(2 * config.archive_max_upload_bytes < 512 << 20);
        let mut env = base_env();
        env.set("PICSOU_ARCHIVE_MAX_UPLOAD_BYTES", "4096");
        assert_eq!(Config::load(&env).unwrap().archive_max_upload_bytes, 4096);
    }

    #[test]
    fn the_archive_environment_keeps_the_inline_enable_banking_key() {
        let mut env = base_env();
        env.set("ENABLEBANKING_PRIVATE_KEY_PATH", "");
        env.set("ENABLEBANKING_PRIVATE_KEY", "inline-key");
        let config = Config::load(&env).unwrap();
        assert_eq!(
            config.archive_env.env().raw("ENABLEBANKING_PRIVATE_KEY"),
            Some("inline-key")
        );
    }

    #[test]
    fn native_sidecars_default_on_and_opt_out_for_the_five_http_banks() {
        let mut env = base_env();
        env.set("APP_NATIVE_SIDECARS", "false");
        let off = Config::load(&env).unwrap();
        assert!(!off.native_sidecars);
        assert_eq!(
            off.sidecar_url("bourso-auth"),
            Some("http://bourso-auth:8001")
        );
        assert_eq!(
            off.sidecar_url("degiro-auth"),
            Some("http://degiro-auth:8001")
        );
        assert_eq!(off.sidecar_url("tr-auth"), Some("http://tr-auth:8001"));

        let mut env = base_env();
        let on = Config::load(&env).unwrap();
        assert!(on.native_sidecars);
        for service in NATIVE_SIDECAR_SERVICES {
            assert_eq!(
                on.sidecar_url(service),
                Some(format!("native://{service}").as_str()),
                "{service}"
            );
        }
        // Browser-based sidecars keep their HTTP defaults.
        assert_eq!(on.sidecar_url("tr-auth"), Some("http://tr-auth:8001"));
        assert_eq!(on.sidecar_url("bnp-auth"), Some("http://bnp-auth:8001"));

        // An explicit per-bank URL wins over the default.
        env.set("BOURSO_AUTH_URL", "http://127.0.0.1:8004");
        let overridden = Config::load(&env).unwrap();
        assert_eq!(
            overridden.sidecar_url("bourso-auth"),
            Some("http://127.0.0.1:8004")
        );
        assert_eq!(
            overridden.sidecar_url("cic-auth"),
            Some("native://cic-auth")
        );
    }

    #[test]
    fn sofidy_runs_natively_unless_a_url_is_set() {
        let default = Config::load(&base_env()).unwrap();
        assert_eq!(
            default.sidecar_url("sofidy-auth"),
            Some("native://sofidy-auth")
        );

        let mut env = base_env();
        env.set("SOFIDY_AUTH_URL", "http://sofidy-auth:8001");
        assert_eq!(
            Config::load(&env).unwrap().sidecar_url("sofidy-auth"),
            Some("http://sofidy-auth:8001")
        );
    }

    #[test]
    fn sqlite_url_parser_handles_percent_encoding_special_chars_and_windows_uris() {
        // Percent-encoded spaces, `?`, `#`, and `%` in path, plus query & fragment stripping.
        assert_eq!(
            DatabaseConfig::parse(
                "sqlite:///Users/Alice%20Smith/a%3Fb%23c%2520/picsou.db?mode=rwc#frag"
            )
            .unwrap(),
            DatabaseConfig::Sqlite(SqliteTarget::File(PathBuf::from(
                "/Users/Alice Smith/a?b#c%20/picsou.db"
            )))
        );

        // Literal spaces (hand-written env var) remain supported.
        assert_eq!(
            DatabaseConfig::parse("sqlite:///Users/Alice/Application Support/picsou.db#ignored")
                .unwrap(),
            DatabaseConfig::Sqlite(SqliteTarget::File(PathBuf::from(
                "/Users/Alice/Application Support/picsou.db"
            )))
        );

        // Standard 3-slash Windows URI (`sqlite:///C:/...`) strips the leading `/`.
        assert_eq!(
            DatabaseConfig::parse("sqlite:///C:/Users/Alice/picsou.db").unwrap(),
            DatabaseConfig::Sqlite(SqliteTarget::File(PathBuf::from(
                "C:/Users/Alice/picsou.db"
            )))
        );
        assert_eq!(
            DatabaseConfig::parse(
                "sqlite:///C%3A/Users/Alice%20B/a%3Fb%23c%25/picsou.db?cache=shared"
            )
            .unwrap(),
            DatabaseConfig::Sqlite(SqliteTarget::File(PathBuf::from(
                "C:/Users/Alice B/a?b#c%/picsou.db"
            )))
        );
        assert_eq!(
            DatabaseConfig::parse("sqlite://C:/Users/Alice/picsou.db").unwrap(),
            DatabaseConfig::Sqlite(SqliteTarget::File(PathBuf::from(
                "C:/Users/Alice/picsou.db"
            )))
        );
    }

    #[test]
    fn empty_enablebanking_private_key_path_disables_default_file_lookup() {
        let default_cfg = Config::load(&base_env()).unwrap();
        assert_eq!(
            default_cfg.enablebanking.private_key_path,
            "/data/keys/enablebanking-private.pem"
        );

        let mut dev_env = base_env();
        dev_env.set("SPRING_PROFILES_ACTIVE", "dev");
        let dev_cfg = Config::load(&dev_env).unwrap();
        assert_eq!(
            dev_cfg.enablebanking.private_key_path,
            ".local/keys/enablebanking-private.pem"
        );

        // An explicitly empty variable must stay empty (not fall back to the profile default)
        // so the loader ignores any default PEM file and uses inline ENABLEBANKING_PRIVATE_KEY.
        let mut empty_env = base_env();
        empty_env.set("ENABLEBANKING_PRIVATE_KEY_PATH", "");
        assert_eq!(Config::enablebanking_private_key_path_of(&empty_env), "");
        assert_eq!(
            Config::load(&empty_env)
                .unwrap()
                .enablebanking
                .private_key_path,
            ""
        );

        let mut empty_dev_env = dev_env;
        empty_dev_env.set("ENABLEBANKING_PRIVATE_KEY_PATH", "");
        assert_eq!(
            Config::enablebanking_private_key_path_of(&empty_dev_env),
            ""
        );
        assert_eq!(
            Config::load(&empty_dev_env)
                .unwrap()
                .enablebanking
                .private_key_path,
            ""
        );
    }

    #[test]
    fn mcp_protocol_defaults_to_auto_and_rejects_unknown_values() {
        use crate::mcp::ProtocolMode;

        assert_eq!(
            Config::load(&base_env()).unwrap().mcp_protocol,
            ProtocolMode::Auto
        );

        for (raw, expected) in [
            ("", ProtocolMode::Auto),
            ("  ", ProtocolMode::Auto),
            ("auto", ProtocolMode::Auto),
            ("AUTO", ProtocolMode::Auto),
            ("sse", ProtocolMode::Sse),
            ("SSE", ProtocolMode::Sse),
            ("streamable", ProtocolMode::Streamable),
            ("STREAMABLE", ProtocolMode::Streamable),
        ] {
            let mut env = base_env();
            env.set("MCP_PROTOCOL", raw);
            assert_eq!(
                Config::load(&env).unwrap().mcp_protocol,
                expected,
                "MCP_PROTOCOL={raw:?}"
            );
        }

        let mut bad = base_env();
        bad.set("MCP_PROTOCOL", "STREAM");
        let err = Config::load(&bad).unwrap_err();
        assert!(err.to_string().contains("MCP_PROTOCOL"), "{err}");
    }
}
