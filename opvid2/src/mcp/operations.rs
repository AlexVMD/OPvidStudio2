use super::{Grants, Permissions, Workspace, catalog, jobs, media};
use crate::{
    engine::Queue,
    profile::{Preferences, Profile},
};
use serde_json::{Value, json};
use std::path::Path;

pub(super) const BUSY: &str =
    "Профиль занят или владелец недоступен. Дождитесь завершения работы OPvid.";
const DENIED: &str = "Операция не разрешена. Обновите список инструментов MCP.";
const INVALID: &str = "Проверьте параметры по схеме инструмента MCP.";

pub fn schema(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"additionalProperties":false,"required":required})
}

pub struct Spec {
    pub name: &'static str,
    description: &'static str,
    pub(super) input: Value,
    pub(super) output: Value,
    readonly: bool,
}

impl Spec {
    pub(super) fn new(
        name: &'static str,
        description: &'static str,
        input: Value,
        output: Value,
        readonly: bool,
    ) -> Self {
        Self {
            name,
            description,
            input,
            output,
            readonly,
        }
    }
    pub fn definition(&self) -> Value {
        let description = if jobs::long(self.name) {
            format!(
                "{} Возвращает job_id. Передайте idempotency_key для безопасного повтора. Следите за выполнением через wait_job, файлы доступны через list_artifacts.",
                self.description
            )
        } else {
            self.description.to_owned()
        };
        json!({"name":self.name,"description":description,"inputSchema":self.input,
            "outputSchema":self.output,"annotations":{"readOnlyHint":self.readonly,
            "destructiveHint":matches!(self.name,"remove_model"|"update_settings"),
            "idempotentHint":self.readonly,"openWorldHint":matches!(self.name,"inspect_source"|"download"|"translate"|"run_pipeline"|"install_model"|"list_models")}})
    }
}

// Only the schema vocabulary emitted by the built-in tools is supported.
// Never resolve caller-supplied schemas, references or expressions.
pub(super) fn accepts(rule: &Value, v: &Value) -> bool {
    if rule
        .get("enum")
        .and_then(Value::as_array)
        .is_some_and(|choices| !choices.contains(v))
        || rule.get("const").is_some_and(|c| v != c)
    {
        return false;
    }
    let fits = |n: u64, min: &str, max: &str| {
        n >= rule[min].as_u64().unwrap_or(0) && n <= rule[max].as_u64().unwrap_or(u64::MAX)
    };
    match rule["type"].as_str() {
        Some("object") => v.as_object().is_some_and(|args| {
            fits(args.len() as u64, "minProperties", "maxProperties")
                && args
                    .iter()
                    .all(|(k, v)| rule["properties"].get(k).is_some_and(|r| accepts(r, v)))
                && rule["required"].as_array().is_none_or(|fields| {
                    fields
                        .iter()
                        .all(|f| f.as_str().is_some_and(|k| args.contains_key(k)))
                })
        }),
        Some("string") => v
            .as_str()
            .is_some_and(|s| fits(s.chars().count() as u64, "minLength", "maxLength")),
        Some("integer") => v.as_u64().is_some_and(|n| fits(n, "minimum", "maximum")),
        Some("boolean") => v.is_boolean(),
        Some("number") => v.is_number(),
        Some("array") => v.as_array().is_some_and(|a| {
            fits(a.len() as u64, "minItems", "maxItems")
                && a.iter().all(|i| accepts(&rule["items"], i))
        }),
        _ => false,
    }
}

pub fn specs(g: &Grants) -> Vec<Spec> {
    let mut list = operations(g);
    jobs::extend(&mut list, g);
    list
}

fn operations(g: &Grants) -> Vec<Spec> {
    let mut list = media::specs(g);
    list.extend(catalog::specs(g));
    list
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub(super) name: String,
    pub(super) args: Value,
    pub(super) policy: [u8; 32],
    pub(super) job: Option<i64>,
}

pub(super) fn policy(root: &Path) -> Result<(Grants, [u8; 32]), &'static str> {
    use sha2::{Digest, Sha256};
    let mut p = Permissions::load(root).map_err(|_| DENIED)?;
    let grants = p.effective();
    // Permission to read a published excerpt is independent of processing.
    p.grants.read_results = false;
    let hash = Sha256::digest(serde_json::to_vec(&p).map_err(|_| DENIED)?).into();
    Ok((grants, hash))
}

impl Request {
    pub(super) fn validate(&self, root: &Path) -> Result<(Grants, Spec), &'static str> {
        let (grants, hash) = policy(root)?;
        if hash != self.policy {
            return Err(DENIED);
        }
        let spec = operations(&grants)
            .into_iter()
            .find(|s| s.name == self.name)
            .ok_or(DENIED)?;
        if !accepts(&spec.input, &self.args) {
            return Err(INVALID);
        }
        Ok((grants, spec))
    }
    pub(super) fn run(
        &self,
        q: &mut Queue,
        prefs: &mut Preferences,
    ) -> Result<Value, &'static str> {
        let root = &q.profile.as_ref().ok_or(BUSY)?.root;
        let (grants, spec) = self.validate(root)?;
        if q.pending() != 0 {
            return Err(BUSY);
        }
        crate::updates::initialize_components();
        let track = if jobs::long(spec.name) {
            Some(jobs::Tracker::attach(root, self)?)
        } else if self.job.is_some() {
            return Err(DENIED);
        } else {
            None
        };
        let result = (|| {
            let result = match spec.name {
                "install_model" => catalog::install(q, &self.args, track.as_ref().ok_or(DENIED)?)?,
                "get_settings" | "update_settings" | "list_models" | "remove_model" => {
                    catalog::call(spec.name, &self.args, &grants, q, prefs)?
                }
                _ => {
                    if self.args["cloud"] == true {
                        track.as_ref().ok_or(DENIED)?.check_destination(prefs)?;
                    }
                    let slot = match spec.name {
                        "download" | "convert" => 1,
                        "transcribe" => 2,
                        "translate" => 3,
                        "run_pipeline" if self.args.get("url").is_some() => 1,
                        "run_pipeline" => 2,
                        _ => 0,
                    };
                    let ws = Workspace::approved(&grants, slot)?;
                    media::call(
                        spec.name,
                        &self.args,
                        &grants,
                        &ws,
                        q,
                        prefs,
                        track.as_ref(),
                    )?
                }
            };
            if !accepts(&spec.output, &result) {
                return Err(
                    "Не удалось подтвердить структуру результата. Проверьте историю перед повтором.",
                );
            }
            Ok(result)
        })();
        if let Some(tracker) = track {
            tracker.finish(&result)?;
        }
        result
    }
}

pub fn execute(name: &str, args: &Value) -> Result<Value, String> {
    execute_with_progress(name, args, |_| true)
}

/// During wait_job the callback returns false to end only the current poll.
pub fn execute_with_progress(
    name: &str,
    args: &Value,
    progress: impl FnMut(u64) -> bool,
) -> Result<Value, String> {
    let root = Profile::directory()?;
    let (grants, policy) = policy(&root)?;
    let spec = specs(&grants)
        .into_iter()
        .find(|s| s.name == name)
        .ok_or(DENIED)?;
    if !accepts(&spec.input, args) {
        return Err(INVALID.into());
    }
    if jobs::is_control(name) {
        return jobs::handle(name, args, progress);
    }
    let mut args = args.clone();
    let key = args
        .as_object_mut()
        .and_then(|v| v.remove("idempotency_key"));
    let request = Request {
        name: name.into(),
        args,
        policy,
        job: None,
    };
    request.validate(&root)?;
    if jobs::long(name) {
        return jobs::submit(&root, request, key.as_ref().and_then(Value::as_str));
    }
    dispatch(&root, &request)
}
pub(super) fn dispatch(root: &Path, request: &Request) -> Result<Value, String> {
    match Queue::open(root) {
        Ok((mut queue, mut prefs)) => request.run(&mut queue, &mut prefs).map_err(String::from),
        #[cfg(windows)]
        Err(_) => super::pipe::forward(root, request),
        #[cfg(not(windows))]
        Err(_) => Err(BUSY.into()),
    }
}
