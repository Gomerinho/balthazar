//! The AI provider's settings: their keys in `app_setting`, the providers that can be chosen and
//! the configuration the two make. The admin page writes them.

pub const AI_PROVIDER: &str = "ai.provider";
pub const AI_MODEL: &str = "ai.model";
pub const AI_BASE_URL: &str = "ai.base-url";
pub const AI_API_KEY: &str = "ai.api-key";
pub const AI_MAX_CONCURRENCY: &str = "ai.max-concurrency";

/// Wire protocol shared by one or more AI providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProtocol {
    OpenAiChat,
    AnthropicMessages,
    Ollama,
}

/// Static description of one AI provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiProviderSpec {
    pub key: &'static str,
    pub name: &'static str,
    pub protocol: AiProtocol,
    pub default_base_url: Option<&'static str>,
    pub default_model: Option<&'static str>,
    pub key_required: bool,
    pub api_root_suffix: &'static str,
}

/// The configurable AI providers (AiProvider): default base URL, default model, key required.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProvider {
    OpenAi,
    OpenRouter,
    Anthropic,
    Ollama,
    Mistral,
    Gemini,
    Custom,
}

impl AiProvider {
    pub const ALL: [Self; 7] = [
        Self::OpenAi,
        Self::OpenRouter,
        Self::Anthropic,
        Self::Ollama,
        Self::Mistral,
        Self::Gemini,
        Self::Custom,
    ];

    pub const fn spec(self) -> &'static AiProviderSpec {
        match self {
            Self::OpenAi => &AiProviderSpec {
                key: "openai",
                name: "OPENAI",
                protocol: AiProtocol::OpenAiChat,
                default_base_url: Some("https://api.openai.com"),
                default_model: Some("gpt-4o-mini"),
                key_required: true,
                api_root_suffix: "/v1",
            },
            Self::OpenRouter => &AiProviderSpec {
                key: "openrouter",
                name: "OPENROUTER",
                protocol: AiProtocol::OpenAiChat,
                default_base_url: Some("https://openrouter.ai/api"),
                default_model: Some("anthropic/claude-3.5-haiku"),
                key_required: true,
                api_root_suffix: "/v1",
            },
            Self::Anthropic => &AiProviderSpec {
                key: "anthropic",
                name: "ANTHROPIC",
                protocol: AiProtocol::AnthropicMessages,
                default_base_url: Some("https://api.anthropic.com"),
                default_model: Some("claude-haiku-5-5"),
                key_required: true,
                api_root_suffix: "/v1",
            },
            Self::Ollama => &AiProviderSpec {
                key: "ollama",
                name: "OLLAMA",
                protocol: AiProtocol::Ollama,
                default_base_url: Some("http://ollama:11434"),
                default_model: Some("qwen3:0.6b"),
                key_required: false,
                api_root_suffix: "/api",
            },
            Self::Mistral => &AiProviderSpec {
                key: "mistral",
                name: "MISTRAL",
                protocol: AiProtocol::OpenAiChat,
                default_base_url: Some("https://api.mistral.ai"),
                default_model: Some("mistral-small-latest"),
                key_required: true,
                api_root_suffix: "/v1",
            },
            Self::Gemini => &AiProviderSpec {
                key: "gemini",
                name: "GEMINI",
                protocol: AiProtocol::OpenAiChat,
                default_base_url: Some("https://generativelanguage.googleapis.com/v1beta/openai"),
                default_model: Some("gemini-flash-latest"),
                key_required: true,
                api_root_suffix: "",
            },
            Self::Custom => &AiProviderSpec {
                key: "custom",
                name: "CUSTOM",
                protocol: AiProtocol::OpenAiChat,
                default_base_url: None,
                default_model: None,
                key_required: false,
                api_root_suffix: "/v1",
            },
        }
    }

    /// fromKey: blank or "none" is no provider; matching ignores case.
    pub fn from_key(key: Option<&str>) -> Option<Self> {
        let key = key?.trim();
        Self::ALL
            .into_iter()
            .find(|p| p.spec().key.eq_ignore_ascii_case(key))
    }

    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    pub const fn protocol(self) -> AiProtocol {
        self.spec().protocol
    }

    pub const fn default_base_url(self) -> Option<&'static str> {
        self.spec().default_base_url
    }

    pub const fn default_model(self) -> Option<&'static str> {
        self.spec().default_model
    }

    pub const fn key_required(self) -> bool {
        self.spec().key_required
    }

    pub fn api_root(self, base_url: &str) -> String {
        let base = base_url.trim().trim_end_matches('/');
        let suffix = self.spec().api_root_suffix;
        // "http://api" ends with "/api" only through the "//" of the scheme: that is a host.
        let has_suffix = base
            .strip_suffix(suffix)
            .is_some_and(|rest| !rest.ends_with(":/"));
        if suffix.is_empty() || has_suffix {
            base.to_owned()
        } else {
            format!("{base}{suffix}")
        }
    }
}

/// AiProviderConfig: the stored provider with its decrypted key.
#[derive(Clone)]
pub struct AiConfig {
    pub provider: AiProvider,
    pub api_key: Option<String>,
    pub model: String,
    pub base_url: String,
}

impl std::fmt::Debug for AiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiConfig")
            .field("provider", &self.provider)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .finish()
    }
}

impl AiConfig {
    pub fn effective_base_url(&self) -> String {
        let trimmed = self.base_url.trim();
        if trimmed.is_empty() {
            self.provider
                .default_base_url()
                .unwrap_or_default()
                .to_owned()
        } else {
            trimmed.to_owned()
        }
    }

    pub fn api_root(&self) -> String {
        self.provider.api_root(&self.effective_base_url())
    }

    pub fn effective_model(&self) -> String {
        let trimmed = self.model.trim();
        if trimmed.is_empty() {
            self.provider.default_model().unwrap_or_default().to_owned()
        } else {
            trimmed.to_owned()
        }
    }
}
