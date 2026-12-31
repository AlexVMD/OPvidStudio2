//! Steps that follow a finished job in the engine.
use crate::{Format, convert, provider::Config, speech};
use std::{path::PathBuf, sync::Arc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    pub conversion: Option<convert::Settings>,
    pub speech: Option<speech::Settings>,
    pub track: Option<u32>,
    pub translation: Option<Config>,
    /// Bind delayed translations to the saved ciphertext, never to plaintext.
    pub instruction_revision: Option<[u8; 32]>,
    pub language: &'static str,
    pub target: &'static str,
    pub format: Format,
    pub transcript: Option<PathBuf>,
    pub translated: Option<PathBuf>,
}
impl Recipe {
    pub fn remaining(self) -> Option<Arc<Self>> {
        (self.conversion.is_some() || self.speech.is_some() || self.translation.is_some())
            .then(|| Arc::new(self))
    }
    pub fn label(&self) -> String {
        let mut steps = vec![];
        if let Some(c) = self.conversion {
            steps.push(c.container.to_owned());
        }
        if self.speech.is_some() {
            steps.push(self.format.label().to_string());
        }
        if let Some(c) = &self.translation {
            steps.push(format!("{} · {} · {}", c.label(), c.model, self.target));
        }
        steps.join(" → ")
    }
}
