//! Document-local translation context, rebuilt from verified checkpoints.
use super::*;
use crate::document::translation::Limits;
use crate::provider::{Provider, Service};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub(crate) fn limits(cfg: &Config) -> Limits {
    let id = cfg.model.to_ascii_lowercase();
    let model = id.strip_prefix("openai/").unwrap_or(&id);
    let gpt = matches!(
        model
            .strip_prefix("gpt-")
            .and_then(|s| s.split(['.', '-']).next())
            .and_then(|s| s.parse::<u16>().ok()),
        Some(5..)
    );
    match &cfg.provider {
        Provider::Local(_) => Limits::COMPACT,
        Provider::Codex
        | Provider::Api(Service::OpenAi | Service::OpenRouter | Service::Polza, _)
            if gpt && !model.contains("nano") =>
        {
            Limits::LARGE
        }
        Provider::Api(Service::DeepSeek | Service::Qwen, _) => Limits::STANDARD,
        _ if gpt
            || model.starts_with("gpt-4.1")
            || (model.starts_with("gpt-4o") && !model.contains("2024-05-13")) =>
        {
            Limits::STANDARD
        }
        _ => Limits::COMPACT,
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub(super) struct Term {
    source: String,
    target: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Block {
    pub lines: Vec<String>,
    pub terms: Vec<Term>,
}

impl Block {
    pub fn parse(input: &[String], raw: &str) -> Result<Self, String> {
        let json: Value = serde_json::from_str(raw)
            .map_err(|_| "Неверная структура ответа переводчика. Повторите задачу.")?;
        let lines = read_lines(input, &json)?;
        // Only accept terminology actually present on both sides. Bad or
        // missing suggestions must never invalidate an otherwise good translation.
        let terms = json["glossary"]
            .as_array()
            .into_iter()
            .flatten()
            .take(12)
            .filter_map(|v| {
                let source = v["source"].as_str()?.trim();
                let target = v["target"].as_str()?.trim();
                if [source, target]
                    .iter()
                    .any(|s| s.chars().count() > 64 || !s.chars().any(char::is_alphabetic))
                    || !input
                        .iter()
                        .zip(&lines)
                        .any(|(a, b)| has_term(a, source) && has_term(b, target))
                {
                    return None;
                }
                Some(Term {
                    source: source.to_owned(),
                    target: target.to_owned(),
                })
            })
            .collect();
        Ok(Self { lines, terms })
    }
}

fn has_term(text: &str, term: &str) -> bool {
    // Japanese and Chinese normally have no whitespace between words.
    let word = |c: char| {
        c.is_alphanumeric()
            && !matches!(c,'\u{3040}'..='\u{30ff}'|'\u{3400}'..='\u{9fff}'|'\u{20000}'..='\u{323af}')
    };
    !term.is_empty()
        && text.match_indices(term).any(|(i, _)| {
            !(term.starts_with(word) && text[..i].ends_with(word)
                || term.ends_with(word) && text[i + term.len()..].starts_with(word))
        })
}

#[derive(Default)]
pub(super) struct Context {
    pub timed: bool,
    pub previous: Vec<String>,
    pub next: Vec<String>,
    pub glossary: Vec<Term>,
}

#[derive(Default)]
pub(super) struct Memory {
    terms: VecDeque<Term>,
}

impl Memory {
    pub fn learn(&mut self, terms: Vec<Term>) {
        for term in terms {
            let key = term.source.to_lowercase();
            if self.terms.iter().any(|t| t.source.to_lowercase() == key) {
                continue;
            }
            if self.terms.len() == 256 {
                self.terms.pop_front();
            }
            self.terms.push_back(term);
        }
    }

    pub fn context(
        &self,
        results: &[Vec<String>],
        block: &[String],
        next: Option<&Vec<String>>,
        limits: Limits,
    ) -> Context {
        let (mut remaining, lookahead, term_budget) = match limits {
            Limits::LARGE => (2000, 500, 1200),
            Limits::STANDARD => (1200, 500, 800),
            _ => (600, 180, 320),
        };
        let mut previous = Vec::new();
        for line in results.iter().flatten().rev() {
            if remaining == 0 || previous.len() == 60 {
                break;
            }
            let tail = match line.char_indices().rev().nth(remaining - 1) {
                Some((i, _)) => &line[i..],
                None => line,
            };
            remaining -= tail.chars().count();
            previous.push(tail.to_owned());
        }
        previous.reverse();
        let mut future = Vec::new();
        remaining = lookahead;
        for line in next.into_iter().flatten().take(24) {
            if remaining == 0 {
                break;
            }
            let part: String = line.chars().take(remaining).collect();
            remaining -= part.chars().count();
            future.push(part);
        }
        let mut glossary = Vec::new();
        if !self.terms.is_empty() {
            let text = block.join("\n").to_lowercase();
            let mut budget = term_budget;
            for term in &self.terms {
                let size = term.source.chars().count() + term.target.chars().count();
                if size <= budget && has_term(&text, &term.source.to_lowercase()) {
                    glossary.push(term.clone());
                    budget -= size;
                    if glossary.len() == 24 {
                        break;
                    }
                }
            }
        }
        Context {
            timed: false,
            previous,
            next: future,
            glossary,
        }
    }
}
