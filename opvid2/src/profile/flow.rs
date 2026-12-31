use super::*;
use crate::convert::{self, Settings as Conversion};
use crate::provider::Provider;
use rusqlite::Error::InvalidQuery;

pub(super) fn encode_conversion(c: Conversion) -> Result<String> {
    c.validate().map_err(|_| InvalidQuery)?;
    Ok(serde_json::json!([c.container, c.mode, c.fallback, c.audio]).to_string())
}
pub(super) fn decode_conversion(raw: String) -> Result<Conversion> {
    let [container, mode, fallback, audio]: [String; 4] =
        serde_json::from_str(&raw).map_err(|_| InvalidQuery)?;
    let c = Conversion {
        container: allowed(&convert::CONTAINERS, |s| s, container)?,
        mode: allowed(&convert::MODES, |s| s, mode)?,
        fallback: allowed(&convert::FALLBACKS, |s| s, fallback)?,
        audio: allowed(&convert::AUDIO, |s| s, audio)?,
    };
    c.validate().map_err(|_| InvalidQuery)?;
    Ok(c)
}
// Persist only the remaining steps. Never store the link, credentials or custom instructions.
pub(super) fn encode(r: &Recipe) -> Result<String> {
    let conversion = r.conversion.map(encode_conversion).transpose()?;
    let speech = r.speech.map(encode_speech).transpose()?;
    let translator = r.translation.as_ref().map(|c| {
        let mut fields = vec![
            serde_json::json!(c.model),
            serde_json::json!(c.style),
            serde_json::json!(c.shared),
            serde_json::json!(c.provider.tag()),
        ];
        if r.instruction_revision.is_some() || c.effort != Effort::Auto {
            fields.push(serde_json::json!(r.instruction_revision));
        }
        if c.effort != Effort::Auto {
            fields.push(serde_json::json!(c.effort.key()));
        }
        fields
    });
    let transcript = r.transcript.as_deref().map(path_text).transpose()?;
    let translated = r.translated.as_deref().map(path_text).transpose()?;
    let raw = serde_json::json!([
        conversion,
        speech,
        r.track,
        translator,
        r.language,
        r.target,
        fmt_key(r.format),
        transcript,
        translated
    ])
    .to_string();
    decode(raw.clone())?;
    Ok(raw)
}
type Stored = (
    Option<String>,
    Option<String>,
    Option<u32>,
    Option<serde_json::Value>,
    String,
    String,
    String,
    Option<PathBuf>,
    Option<PathBuf>,
);
pub(super) fn decode(raw: String) -> Result<Recipe> {
    let (conversion,speech,track,translator,language,target,format,transcript,translated):Stored=serde_json::from_str(&raw).map_err(|_|InvalidQuery)?;
    for dir in [&transcript, &translated].into_iter().flatten() {
        path_text(dir)?;
    }
    let mut instruction_revision = None;
    let translation = match translator {
        Some(mut data) => {
            // Alpha 7 only stored Codex and had three fields.
            let fields = data.as_array_mut().ok_or(InvalidQuery)?;
            if fields.len() == 3 {
                fields.push(serde_json::json!("codex"));
            }
            let effort = if fields.len() == 6 {
                fields
                    .pop()
                    .and_then(|v| v.as_str().and_then(Effort::parse))
                    .ok_or(InvalidQuery)?
            } else {
                Effort::Auto
            };
            if fields.len() == 5 {
                instruction_revision = serde_json::from_value(fields.pop().ok_or(InvalidQuery)?)
                    .map_err(|_| InvalidQuery)?;
            }
            let (model, style, shared, tag): (String, String, bool, String) =
                serde_json::from_value(data).map_err(|_| InvalidQuery)?;
            let provider = Provider::parse(&tag).ok_or(InvalidQuery)?;
            if effort != Effort::Auto && provider != Provider::Codex {
                return Err(InvalidQuery);
            }
            if (style == STYLES[3]) != instruction_revision.is_some() {
                return Err(InvalidQuery);
            }
            if !match &provider {
                Provider::Codex => valid_model(&model),
                Provider::Local(k) => {
                    !shared && model == k.model() && (k.gemma() || style == STYLES[0])
                }
                Provider::Api(s, _) => !shared && s.accepts(&model),
            } {
                return Err(InvalidQuery);
            }
            Some(Config {
                provider,
                effort,
                model,
                style: allowed(&STYLES, |s| s, style)?,
                shared,
            })
        }
        None => None,
    };
    Ok(Recipe {
        conversion: conversion.map(decode_conversion).transpose()?,
        speech: speech.as_deref().map(speech_config).transpose()?,
        track,
        translation,
        instruction_revision,
        language: lang(language, true)?,
        target: lang(target, false)?,
        format: allowed(&Format::ALL, fmt_key, format)?,
        transcript,
        translated,
    })
}
type StoredApi = (String, String, String);
pub(super) fn api_configs(
    legacy: Option<String>,
    raw: Option<String>,
) -> Result<[Config; Service::ALL.len()]> {
    let mut result = Service::ALL.map(Config::for_service);
    let rows: Vec<StoredApi> = if let Some(raw) = raw {
        let rows: Vec<StoredApi> = serde_json::from_str(&raw).map_err(|_| InvalidQuery)?;
        if rows.len() != 4 && rows.len() != Service::ALL.len() {
            return Err(InvalidQuery);
        }
        rows
    } else if let Some(old) = legacy {
        vec![serde_json::from_str(&old).map_err(|_| InvalidQuery)?]
    } else {
        return Ok(result);
    };
    for (service, (model, style, tag)) in Service::ALL.into_iter().zip(rows) {
        let provider = Provider::parse(&tag).ok_or(InvalidQuery)?;
        if !matches!(provider,Provider::Api(s,_) if s==service) || !service.accepts(&model) {
            return Err(InvalidQuery);
        }
        result[service as usize] = Config {
            provider,
            effort: Default::default(),
            model,
            style: allowed(&STYLES, |s| s, style)?,
            shared: false,
        };
    }
    Ok(result)
}
pub(super) fn encode_apis(configs: &[Config; Service::ALL.len()]) -> Result<String> {
    let raw = serde_json::to_string(
        &configs
            .each_ref()
            .map(|c| (&c.model, c.style, c.provider.tag())),
    )
    .map_err(|_| InvalidQuery)?;
    if &api_configs(None, Some(raw.clone()))? != configs {
        return Err(InvalidQuery);
    }
    Ok(raw)
}
