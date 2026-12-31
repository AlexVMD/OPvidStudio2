//! MCP exposes fixed identifiers, never profile records, filesystem paths or model URLs.
use super::{Grants, Spec, schema};
use crate::{
    diagnostics::Area,
    engine::Queue,
    export::Control,
    models::{Id, Operation},
    profile::Preferences,
};
use serde_json::{Value, json};

mod settings;

// Only models available in production builds. Research weights stay outside MCP.
const IDS: [(&str, Id); 19] = [
    ("small", Id::Small),
    ("base", Id::Base),
    ("small-q5_1", Id::SmallQ5),
    ("tiny", Id::Tiny),
    ("medium", Id::Medium),
    ("large-v3", Id::LargeV3),
    ("large-v3-q5_0", Id::LargeV3Q5),
    ("large-v3-turbo", Id::LargeV3Turbo),
    ("large-v3-turbo-q5_0", Id::LargeV3TurboQ5),
    ("tinyasr", Id::TinyAsr),
    ("tinyasr-es-it-pt", Id::TinyLatin),
    ("tinyasr-fr-de", Id::TinyFrDe),
    ("tinyasr-pl", Id::TinyPl),
    ("tinyasr-tr", Id::TinyTr),
    ("tinyasr-ja", Id::TinyJa),
    ("silero", Id::Silero),
    ("argos", Id::Argos),
    ("gemma-e4b", Id::E4b),
    ("gemma-26b", Id::MoE),
];
const BAD: &str = "Проверьте параметры инструмента.";
const DENIED: &str = "Инструмент недоступен. Проверьте разрешения MCP.";

pub(super) fn specs(g: &Grants) -> Vec<Spec> {
    let mut tools = Vec::new();
    if g.models {
        let id = json!({"type":"string","enum":IDS.map(|(key,_)|key)});
        let item = schema(
            json!({
                "id":id, "label":{"type":"string"},
                "state":{"type":"string","enum":["installed","partial","missing","invalid","unavailable"]},
                "bytes":{"type":"integer","minimum":0}
            }),
            &["id", "label", "state", "bytes"],
        );
        let mut input = json!({});
        let mut output = json!({"models":{"type":"array","items":item}});
        let mut desc = "Локальные модели, состояние файлов и размер загрузки в байтах.";
        if g.catalogs && g.network {
            desc = "Локальные модели и, при указании provider, актуальные модели этого сервиса без запроса перевода.";
            let service = json!({"type":"string","enum":["codex","openai","openrouter","polza","deepseek","qwen"]});
            input["provider"] = service.clone();
            output["provider"] = service;
            output["catalog"] = json!({"type":"array","items":{"type":"string","maxLength":256}});
        }
        tools.push(Spec::new(
            "list_models",
            desc,
            schema(input, &[]),
            schema(output, &["models"]),
            true,
        ));
        let result = |status: &str| {
            schema(
                json!({"id":id,"status":{"type":"string","enum":[status]}}),
                &["id", "status"],
            )
        };
        if g.install && g.network {
            tools.push(Spec::new(
                "install_model",
                "Скачать и проверить модель. Для Whisper добавляется Silero VAD. Для Argos (CTranslate2, пакеты RU ↔ EN) и Gemma (llama.cpp, CUDA 12.4) требуется agree=true после согласия пользователя на загрузку сторонних компонентов и их условия.",
                schema(json!({"id":id,"agree":{"type":"boolean","enum":[true]}}), &["id"]),
                result("installed"),
                false,
            ));
        }
        if g.remove {
            tools.push(Spec::new(
                "remove_model",
                "Удалить файлы выбранной модели и её незавершённую загрузку. Требуется confirm=true.",
                schema(json!({"id":id,"confirm":{"type":"boolean","enum":[true]}}), &["id","confirm"]),
                result("removed"),
                false,
            ));
        }
    }
    if g.settings {
        tools.push(Spec::new(
            "get_settings",
            "Прочитать языки, формат и параметры распознавания по умолчанию.",
            schema(json!({}), &[]),
            settings::fields(true),
            true,
        ));
        if g.modify {
            tools.push(Spec::new(
                "update_settings",
                "Изменить один или несколько параметров по умолчанию для будущих задач.",
                settings::fields(false),
                schema(json!({"updated":{"type":"boolean"}}), &["updated"]),
                false,
            ));
        }
    }
    tools
}

fn list() -> Value {
    let vad = Id::Silero.inspect().map_or(0, |i| i.remaining);
    let rows = IDS.map(|(key, id)| {
        let info = id.inspect();
        let state = match info {
            Err(_) => "unavailable",
            Ok(i) if i.complete => "installed",
            Ok(i) if i.invalid || i.failed => "invalid",
            Ok(i) if i.present => "partial",
            Ok(_) => "missing",
        };
        let bytes = info.map_or(0, |i| i.remaining + if id.whisper() { vad } else { 0 });
        json!({"id":key,"label":id.label(),"state":state,"bytes":bytes})
    });
    json!({"models":rows})
}

fn remote(key: &str, q: &Queue, prefs: &Preferences) -> Result<Value, &'static str> {
    use crate::provider::{ModelCatalog, Service};
    const UNAVAILABLE: &str = "Каталог недоступен. Проверьте подключение сервиса в OPvid.";
    let root = &q.profile.as_ref().ok_or(UNAVAILABLE)?.root;
    let source = if key == "codex" {
        ModelCatalog::Codex(prefs.codex.shared)
    } else {
        let service = Service::parse(key).ok_or(BAD)?;
        let revision = if service.public_catalog() {
            None
        } else {
            Some(
                crate::vault::revision(root, service)
                    .map_err(|_| UNAVAILABLE)?
                    .ok_or(UNAVAILABLE)?,
            )
        };
        ModelCatalog::Api(service, revision)
    };
    let mut names = source
        .fetch(root, &Control::default())
        .map_err(|_| UNAVAILABLE)?;
    names.retain(|name| match source {
        ModelCatalog::Codex(_) => crate::codex::valid_model(name),
        ModelCatalog::Api(service, _) => crate::openai::supported(service, name),
    });
    names.sort_unstable();
    names.dedup();
    if names.is_empty() || names.iter().map(|s| s.len() + 3).sum::<usize>() > 384 * 1024 {
        return Err(UNAVAILABLE);
    }
    let mut result = list();
    result["provider"] = json!(key);
    result["catalog"] = json!(names);
    Ok(result)
}

fn selected(args: &Value, remove: bool) -> Result<(&'static str, Id), &'static str> {
    let fields = args.as_object().ok_or(BAD)?;
    let key = args["id"].as_str().ok_or(BAD)?;
    let item = IDS.into_iter().find(|(name, _)| *name == key).ok_or(BAD)?;
    let agree = !remove && item.1.needs_consent();
    if agree && args["agree"] != true {
        return Err(
            "Для установки модели и стороннего движка требуется согласие пользователя (agree=true).",
        );
    }
    if fields.len() != 1 + usize::from(remove || agree) || (remove && args["confirm"] != true) {
        return Err(BAD);
    }
    Ok(item)
}

fn change_model(
    q: &mut Queue,
    args: &Value,
    op: Operation,
    track: Option<&super::jobs::Tracker>,
) -> Result<Value, &'static str> {
    let remove = op == Operation::Remove;
    let (key, id) = selected(args, remove)?;
    let busy = |model: Id| {
        q.history()
            .iter()
            .any(|job| model.used_by(job, q.preparing(job.id)))
    };
    if busy(id) || (!remove && id.whisper() && busy(Id::Silero) && !Id::Silero.usable()) {
        return Err("Модель занята задачей или очередью.");
    }
    if remove && !id.inspect().is_ok_and(|info| info.present) {
        return Err("Файлы модели отсутствуют или недоступны.");
    }
    let token = track.map(|t| t.token()).unwrap_or_default();
    let result = id.run(op, &token, &mut |p| {
        if let Some(t) = track {
            t.progress(p.done as usize, p.total as usize)
        }
    });
    q.log.result(
        if remove {
            Area::RemoveModel
        } else {
            Area::Models
        },
        &result,
    );
    result.map_err(|_| "Не удалось изменить файлы модели. Проверьте журнал OPvid.")?;
    Ok(json!({"id":key,"status":if remove {"removed"} else {"installed"}}))
}

pub(super) fn install(
    q: &mut Queue,
    args: &Value,
    track: &super::jobs::Tracker,
) -> Result<Value, &'static str> {
    change_model(q, args, Operation::Install, Some(track))
}

pub(super) fn call(
    name: &str,
    args: &Value,
    g: &Grants,
    q: &mut Queue,
    prefs: &mut Preferences,
) -> Result<Value, &'static str> {
    let empty = args.as_object().is_some_and(|v| v.is_empty());
    match name {
        "list_models" if g.models && empty => Ok(list()),
        "list_models" if g.models && g.catalogs && g.network => {
            remote(args["provider"].as_str().ok_or(BAD)?, q, prefs)
        }
        "install_model" if g.models && g.install && g.network => {
            change_model(q, args, Operation::Install, None)
        }
        "remove_model" if g.models && g.remove => change_model(q, args, Operation::Remove, None),
        "get_settings" if g.settings && empty => settings::read(prefs),
        "update_settings" if g.settings && g.modify => {
            let updated = settings::patch(prefs, args)?;
            let result = q
                .profile
                .as_ref()
                .ok_or("Профиль недоступен.")?
                .apply(&updated)
                .map_err(|_| "Не удалось сохранить настройки.");
            q.log.result(Area::Profile, &result);
            result?;
            *prefs = updated;
            Ok(json!({"updated":true}))
        }
        _ => Err(DENIED),
    }
}

#[cfg(test)]
mod tests;
