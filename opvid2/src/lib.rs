//! Shared OPvid operations. Build without default features for a windowless host.
extern crate self as opvid2;

pub mod codex;
pub mod convert;
pub mod diagnostics;
pub mod document;
pub mod download;
pub mod engine;
pub mod export;
pub mod flow;
mod gemma;
mod i18n;
pub mod local;
pub mod mcp;
pub mod models;
mod openai;
pub mod profile;
pub mod provider;
mod qwen;
pub mod source;
pub mod speech;
pub mod translate;
pub mod updates;
mod vault;

#[cfg(any(test, feature = "desktop"))]
use diagnostics::{Area, Outcome};
use document::Format;
use local::Local;
use profile::Profile;
#[cfg(feature = "desktop")]
use provider::Service;

pub const LANGUAGES: [&str; 11] = [
    "Русский",
    "Английский",
    "Украинский",
    "Немецкий",
    "Французский",
    "Испанский",
    "Итальянский",
    "Португальский",
    "Польский",
    "Турецкий",
    "Японский",
];

pub const CODES: [&str; LANGUAGES.len()] = [
    "ru", "en", "uk", "de", "fr", "es", "it", "pt", "pl", "tr", "ja",
];
pub fn document_language(path: &std::path::Path) -> &'static str {
    let hint = path
        .file_stem()
        .and_then(|stem| std::path::Path::new(stem).extension())
        .and_then(|ext| ext.to_str());

    CODES
        .iter()
        .position(|code| hint.is_some_and(|s| s.eq_ignore_ascii_case(code)))
        .map_or("Английский", |i| LANGUAGES[i])
}

#[cfg(feature = "desktop")]
mod account;
#[cfg(feature = "desktop")]
mod api;
#[cfg(feature = "desktop")]
mod catalog;
#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
mod session;
#[cfg(feature = "desktop")]
mod view;
#[cfg(feature = "desktop")]
mod work;
#[cfg(feature = "desktop")]
pub use desktop::run;
#[cfg(feature = "desktop")]
use desktop::{App, Message, io_job};
#[cfg(feature = "desktop")]
use session::{Action, Page, Session};
