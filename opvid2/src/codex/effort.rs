use serde_json::Value;
use std::collections::BTreeMap;

/// Auto deliberately omits the CLI setting. It follows the selected model's
/// default even when a later Codex release changes that default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effort {
    #[default]
    Auto,
    None,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
    Ultra,
    Persistent,
}

impl Effort {
    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::None => "none",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
            Self::Ultra => "ultra",
            Self::Persistent => "persistent",
        }
    }

    pub(crate) fn parse(key: &str) -> Option<Self> {
        [
            Self::Auto,
            Self::None,
            Self::Minimal,
            Self::Low,
            Self::Medium,
            Self::High,
            Self::Xhigh,
            Self::Max,
            Self::Ultra,
            Self::Persistent,
        ]
        .into_iter()
        .find(|v| v.key() == key)
    }

    pub(super) fn override_arg(self) -> Option<String> {
        (self != Self::Auto).then(|| format!("model_reasoning_effort=\"{}\"", self.key()))
    }
}

impl std::fmt::Display for Effort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Auto => "Авто",
            Self::None => "Без рассуждения",
            Self::Minimal => "Минимальное",
            Self::Low => "Низкое",
            Self::Medium => "Среднее",
            Self::High => "Высокое",
            Self::Xhigh => "Очень высокое",
            Self::Max => "Максимальное",
            Self::Ultra => "Ультра",
            Self::Persistent => "Длительное (persistent)",
        })
    }
}

pub type Reasoning = BTreeMap<String, Levels>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Levels {
    pub supported: Vec<Effort>,
    pub default: Option<Effort>,
}
impl Levels {
    pub(super) fn from_model(item: &Value) -> Option<Self> {
        let mut supported = Vec::new();
        for v in item.get("supported_reasoning_levels")?.as_array()? {
            if let Some(level) = v
                .get("effort")
                .unwrap_or(v)
                .as_str()
                .and_then(Effort::parse)
                && level != Effort::Auto
                && !supported.contains(&level)
            {
                supported.push(level);
            }
        }
        let default = item["default_reasoning_level"]
            .as_str()
            .and_then(Effort::parse)
            .filter(|level| supported.contains(level));
        (!supported.is_empty()).then_some(Self { supported, default })
    }
}
