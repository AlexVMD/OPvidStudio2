//! The same allowlist drives discovery and dispatch, including after revocation.
use opvid2::{
    CODES, LANGUAGES, diagnostics,
    document::Format,
    mcp::{self, Grants, Permissions},
    profile::Profile,
    source, updates,
};
use serde_json::{Value, json};

#[derive(Clone, Copy)]
enum Tool {
    Capabilities,
    Access,
    Components,
}

fn policy() -> Permissions {
    Profile::directory()
        .ok()
        .and_then(|root| Permissions::load(&root).ok())
        .unwrap_or_default()
}
fn allowed(permissions: &Permissions) -> impl Iterator<Item = Tool> {
    [Tool::Capabilities, Tool::Access, Tool::Components]
        .into_iter()
        .filter(move |tool| {
            permissions.enabled && (!matches!(tool, Tool::Components) || permissions.diagnostics)
        })
}

fn object(properties: Value) -> Value {
    let required: Vec<_> = properties.as_object().unwrap().keys().collect();
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

fn strings() -> Value {
    json!({"type":"array","items":{"type":"string"}})
}

fn rows(properties: Value) -> Value {
    json!({"type":"array","items":object(properties)})
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Capabilities => "capabilities",
            Self::Access => "check_access",
            Self::Components => "check_components",
        }
    }

    fn schema(self) -> Value {
        let (description, output) = match self {
            Self::Capabilities => (
                "Версия OPvid, форматы файлов и языки перевода в приложении. Доступные команды перечислены в tools/list.",
                json!({
                    "version":{"type":"string"},
                    "languages":rows(json!({"code":{"type":"string"},"name":{"type":"string"}})),
                    "inputs":rows(json!({"category":{"type":"string"},"extensions":strings()})),
                    "exports":strings()
                }),
            ),
            Self::Access => (
                "Разрешения текущего профиля для MCP. Без проверки аккаунтов и платных запросов.",
                json!({
                    "tools":strings(), "files":{"type":"boolean"},"network":{"type":"boolean"},
                    "paidRequests":{"type":"boolean"},"modifyProfile":{"type":"boolean"}
                }),
            ),
            Self::Components => (
                "Локальная диагностика OPvid. У необязательных компонентов отсутствие допустимо. Подробности в detail.",
                json!({
                    "checks":rows(json!({"name":{"type":"string"},"ok":{"type":"boolean"},"detail":{"type":"string"}}))
                }),
            ),
        };
        json!({
            "name":self.name(), "description":description,
            "inputSchema":object(json!({})), "outputSchema":object(output),
            "annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}
        })
    }

    fn run(self, available: &[&str], g: &Grants) -> Value {
        match self {
            Self::Capabilities => json!({
                "version":env!("CARGO_PKG_VERSION"),
                "languages": CODES.iter().zip(LANGUAGES).map(|(code,name)|json!({"code":code,"name":name})).collect::<Vec<_>>(),
                "inputs":source::TYPES.iter().map(|(_,name,ext)|json!({"category":name,"extensions":ext})).collect::<Vec<_>>(),
                "exports":Format::ALL.map(Format::label)
            }),
            Self::Access => json!({
                "tools":available,
                "files":g.files(),"network":g.network,"paidRequests":g.cloud,"modifyProfile":g.modify
            }),
            Self::Components => {
                updates::initialize_components();
                let checks: Vec<_> = diagnostics::checks::run()
                    .iter()
                    .map(|c| json!({"name":c.name,"ok":c.ok,"detail":c.detail}))
                    .collect();
                json!({"checks":checks})
            }
        }
    }
}

pub(crate) fn list() -> Value {
    let p = policy();
    let mut tools: Vec<_> = allowed(&p).map(Tool::schema).collect();
    tools.extend(mcp::specs(&p.effective()).iter().map(mcp::Spec::definition));
    json!({"tools":tools})
}

fn failure(reason: &str) -> Value {
    json!({"isError":true, "content":[{"type":"text","text":reason}],
        "_meta":{"opvid/error":{"code":"operation_rejected","retryable":false}}})
}

pub(crate) fn call(
    name: &str,
    arguments: Option<&Value>,
    progress: impl FnMut(u64) -> bool,
) -> Result<Value, Value> {
    let p = policy();
    let grants = p.effective();
    let extra = mcp::specs(&grants);
    let empty = json!({});
    let args = arguments.unwrap_or(&empty);
    let result = if let Some(tool) = allowed(&p).find(|t| t.name() == name) {
        if args != &empty {
            return Ok(failure(
                "Инструмент принимает только пустой объект аргументов.",
            ));
        }
        let names: Vec<_> = allowed(&p)
            .map(Tool::name)
            .chain(extra.iter().map(|s| s.name))
            .collect();
        tool.run(&names, &grants)
    } else if extra.iter().any(|spec| spec.name == name) {
        match mcp::execute_with_progress(name, args, progress) {
            Ok(result) => result,
            Err(reason) => return Ok(failure(&reason)),
        }
    } else {
        return Err(json!({
            "code":-32602, "message":"Инструмент недоступен. Проверьте разрешения MCP в OPvid и обновите список.",
            "data":{"retryable":false}
        }));
    };
    Ok(
        json!({"structuredContent":result,"content":[{"type":"text","text":result.to_string()}],"isError":false}),
    )
}
