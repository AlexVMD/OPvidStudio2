//! The selected provider travels with the job, including resumed translations.
//! The revision identifies the encrypted DPAPI file, never the key itself.
use crate::local::Local;
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum Service {
    #[default]
    OpenAi,
    OpenRouter,
    Polza,
    DeepSeek,
    Qwen,
}
impl Service {
    pub const ALL: [Self; 5] = [
        Self::OpenAi,
        Self::OpenRouter,
        Self::Polza,
        Self::DeepSeek,
        Self::Qwen,
    ];
    pub fn key(self) -> &'static str {
        ["openai", "openrouter", "polza", "deepseek", "qwen"][self as usize]
    }
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == name)
    }
    pub fn label(self) -> &'static str {
        ["OpenAI API", "OpenRouter", "Polza", "DeepSeek", "Qwen"][self as usize]
    }
    pub fn public_catalog(self) -> bool {
        matches!(self, Self::OpenRouter | Self::Polza)
    }
    pub fn defaults(self) -> &'static [&'static str] {
        match self {
            Self::OpenAi => &["gpt-4.1", "gpt-4o"],
            Self::OpenRouter => &["openai/gpt-4.1", "openai/gpt-4.1-mini"],
            Self::Polza => &["openai/gpt-4o", "openai/gpt-4o-mini"],
            Self::Qwen => &["qwen3.8-max"],
            Self::DeepSeek => &["deepseek-flash", "deepseek-v4-pro"],
        }
    }
    pub fn accepts(self, model: &str) -> bool {
        if (self == Self::Qwen && model.contains(':')) || model.len() > 256 {
            return false;
        }
        let model = if self == Self::OpenRouter && model.contains('/') {
            model.strip_prefix('~').unwrap_or(model)
        } else {
            model
        };
        if self == Self::OpenAi && model.starts_with("ft:") {
            let mut fields = model.split(':');
            return matches!(fields.next(), Some("ft"))
                && fields.next().is_some_and(crate::codex::valid_model)
                && fields.next().is_some_and(crate::codex::valid_model)
                && fields
                    .next()
                    .is_some_and(|s| s.is_empty() || crate::codex::valid_model(s))
                && fields.next().is_some_and(crate::codex::valid_model)
                && fields.next().is_none();
        }
        crate::codex::valid_model(model)
    }
}
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum Provider {
    #[default]
    Codex,
    Api(Service, String),
    Local(Local),
}
impl Provider {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Local(k) => k.label(),
            Self::Api(s, _) => s.label(),
        }
    }
    pub fn tag(&self) -> String {
        match self {
            Self::Codex => "codex".into(),
            Self::Local(k) => k.key().into(),
            Self::Api(s, id) => format!("{}:{id}", s.key()),
        }
    }
    pub fn parse(tag: &str) -> Option<Self> {
        if let Some(k) = Local::parse(tag) {
            return Some(Self::Local(k));
        }
        if tag == "codex" {
            return Some(Self::Codex);
        }
        let (name, id) = tag.split_once(':')?;
        let service = Service::parse(name)?;
        (id.is_empty() || id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| Self::Api(service, id.into()))
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub provider: Provider,
    pub effort: crate::codex::Effort,
    pub shared: bool,
    pub model: String,
    pub style: &'static str,
}
pub const STYLES: [&str; 4] = ["Точный", "Литературный", "Субтитры", "Своя инструкция"];
impl Default for Config {
    fn default() -> Self {
        Self {
            provider: Provider::Codex,
            effort: Default::default(),
            shared: true,
            model: String::new(),
            style: STYLES[0],
        }
    }
}
impl Local {
    pub fn config(self) -> &'static Config {
        self.with_style(STYLES[0])
    }

    pub(crate) fn with_style(self, style: &str) -> &'static Config {
        static LOCAL: std::sync::LazyLock<[[Config; STYLES.len()]; Local::ALL.len()]> =
            std::sync::LazyLock::new(|| {
                Local::ALL.map(|k| {
                    STYLES.map(|style| Config {
                        provider: Provider::Local(k),
                        effort: Default::default(),
                        model: k.model().into(),
                        shared: false,
                        style,
                    })
                })
            });
        let index = STYLES
            .iter()
            .position(|s| self.gemma() && *s == style)
            .unwrap_or(0);
        &LOCAL[self as usize][index]
    }
}
impl Config {
    pub fn engine(&self) -> Option<Local> {
        match self.provider {
            Provider::Local(k) => Some(k),
            _ => None,
        }
    }
    pub fn fixed_style(&self) -> bool {
        self.engine().is_some_and(|k| !k.gemma())
    }
    pub fn valid_local(&self) -> bool {
        self.engine().is_some_and(|k| {
            !self.shared
                && self.model == k.model()
                && if k.gemma() {
                    STYLES.contains(&self.style)
                } else {
                    self.style == STYLES[0]
                }
        })
    }
    pub fn local(&self) -> bool {
        self.engine().is_some()
    }
    pub fn supports(&self, from: &str, to: &str) -> bool {
        self.engine().is_none_or(|k| k.supports(from, to))
    }
    pub fn api() -> Self {
        Self::for_service(Service::OpenAi)
    }
    pub fn for_service(service: Service) -> Self {
        Self {
            provider: Provider::Api(service, String::new()),
            effort: Default::default(),
            shared: false,
            model: service.defaults()[0].into(),
            style: STYLES[0],
        }
    }
    pub fn same_access(&self, other: &Self) -> bool {
        self.provider == other.provider && self.shared == other.shared
    }
    pub fn is_api(&self) -> bool {
        self.service().is_some()
    }
    pub fn service(&self) -> Option<Service> {
        match self.provider {
            Provider::Api(s, _) => Some(s),
            Provider::Codex | Provider::Local(_) => None,
        }
    }
    pub fn label(&self) -> &'static str {
        self.provider.label()
    }
}

// Only the four HTTP services can send a bearer key. Qwen Code owns OAuth.
pub enum CloudClient {
    Http(Box<crate::openai::Client>),
    Qwen(crate::qwen::Client),
}
impl CloudClient {
    pub fn bound(root: &std::path::Path, service: Service, id: &str) -> Result<Self, &'static str> {
        if service == Service::Qwen {
            crate::qwen::Client::bound(root, id).map(Self::Qwen)
        } else {
            crate::openai::Client::bound(root, service, id)
                .map(Box::new)
                .map(Self::Http)
        }
    }
    pub fn models(&self, token: &opvid2::export::Control) -> Result<Vec<String>, &'static str> {
        match self {
            Self::Http(c) => c.models(token),
            Self::Qwen(c) => c.models(token),
        }
    }
    pub fn translate(
        &self,
        model: &str,
        prompt: &str,
        token: &opvid2::export::Control,
    ) -> Result<String, &'static str> {
        match self {
            Self::Http(c) => c.translate(model, prompt, token),
            Self::Qwen(c) => c.translate(model, prompt, token, 180),
        }
    }
    pub fn translate_with_timeout(
        &self,
        model: &str,
        prompt: &str,
        token: &opvid2::export::Control,
        seconds: u64,
    ) -> Result<String, &'static str> {
        match self {
            Self::Http(c) => c.translate_with_timeout(model, prompt, token, seconds),
            Self::Qwen(c) => c.translate(model, prompt, token, seconds),
        }
    }
}

/// Same read-only model lookup for Iced and MCP. No login or inference.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) enum ModelCatalog {
    Codex(bool),
    Api(Service, Option<String>),
}
impl ModelCatalog {
    pub(crate) fn fetch(
        &self,
        root: &std::path::Path,
        token: &crate::export::Control,
    ) -> Result<Vec<String>, &'static str> {
        self.fetch_catalog(root, token).map(|(models, _)| models)
    }
    pub(crate) fn fetch_catalog(
        &self,
        root: &std::path::Path,
        token: &crate::export::Control,
    ) -> Result<(Vec<String>, crate::codex::Reasoning), &'static str> {
        use crate::{codex, openai};
        let models = match self {
            Self::Codex(shared) => {
                return codex::Client::new(root, *shared)?
                    .account(codex::Account::Check, token)?
                    .map(|c| (c.models, c.reasoning))
                    .ok_or(codex::NO_ACCOUNT);
            }
            Self::Api(service, None) => openai::Client::public_models(root, *service, token),
            Self::Api(service, Some(id)) => CloudClient::bound(root, *service, id)?.models(token),
        }?;
        Ok((models, Default::default()))
    }
}
