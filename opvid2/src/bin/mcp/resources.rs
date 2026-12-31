//! Resources are opaque job references. A URI is never interpreted as a path.
use opvid2::mcp::jobs;
use serde_json::{Value, json};

const PAGE: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resource {
    Job(i64),
    Excerpt(i64, usize),
}

impl Resource {
    fn parse(uri: &str) -> Option<Self> {
        let mut parts = uri.strip_prefix("opvid://jobs/")?.split('/');
        let raw = parts.next()?;
        let id = raw.parse::<i64>().ok()?;
        if id <= 0 || raw != id.to_string() {
            return None;
        }
        match parts.next() {
            None => Some(Self::Job(id)),
            Some("artifacts") => {
                let raw = parts.next()?;
                let index = raw.parse::<usize>().ok()?;
                (raw == index.to_string() && parts.next().is_none())
                    .then_some(Self::Excerpt(id, index))
            }
            _ => None,
        }
    }
}

pub(crate) fn capabilities() -> Value {
    if jobs::enabled() {
        json!({"tools":{}, "resources":{}})
    } else {
        json!({"tools":{}})
    }
}

pub(crate) fn templates() -> Value {
    if !jobs::enabled() {
        return json!({"resourceTemplates":[]});
    }
    let mut templates = json!({"resourceTemplates":[
        {"uriTemplate":"opvid://jobs/{job_id}", "name":"job_status",
            "title":"Состояние задачи OPvid", "mimeType":"application/json"},
        {"uriTemplate":"opvid://jobs/{job_id}/artifacts/{index}", "name":"document_excerpt",
            "title":"Фрагмент текстового результата", "mimeType":"text/plain",
            "description":"Фрагмент TXT, SRT или VTT по URI из list_artifacts."}
    ]});
    if !jobs::can_read_results() {
        templates["resourceTemplates"]
            .as_array_mut()
            .unwrap()
            .truncate(1)
    }
    templates
}

// The jobs API bounds the index to the most recent jobs. Only published
// metadata is needed here. No document or media is opened on discovery.
fn index(list: &Value, mut artifacts: impl FnMut(i64) -> Option<Value>) -> Vec<Value> {
    let mut resources = Vec::new();
    for job in list["jobs"].as_array().into_iter().flatten().take(PAGE) {
        let Some(id) = job["job_id"].as_i64().filter(|id| *id > 0) else {
            continue;
        };
        resources.push(json!({
            "uri":format!("opvid://jobs/{id}"), "name":format!("job-{id}"),
            "title":format!("Состояние задачи #{id}"), "mimeType":"application/json"
        }));
        if job["operation"] == "install_model" || job["status"] == "queued" {
            continue;
        }
        let Some(items) = artifacts(id).filter(|v| v["job_id"] == id) else {
            continue;
        };
        for item in items["artifacts"].as_array().into_iter().flatten() {
            if !matches!(item["kind"].as_str(), Some("txt" | "srt" | "vtt"))
                || item["bytes"].as_u64().is_none_or(|n| n > 4 * 1024 * 1024)
            {
                continue;
            }
            let Some(uri) = item["uri"].as_str() else {
                continue;
            };
            if let Some(Resource::Excerpt(owner, index)) = Resource::parse(uri)
                && owner == id
            {
                resources.push(json!({
                    "uri":uri,"name":format!("job-{id}-text-{index}"),
                    "title":format!("Задача #{id} · фрагмент документа {index}"),
                    "mimeType":"text/plain"
                }));
            }
        }
    }
    resources
}

fn cursor(id: i64) -> String {
    format!("jobs.{id:016x}")
}

fn page_args(after: Option<&Value>) -> Option<Value> {
    let mut args = json!({"limit":PAGE+1});
    if let Some(token) = after {
        let text = token.as_str()?;
        let id = i64::from_str_radix(text.strip_prefix("jobs.")?, 16).ok()?;
        if id <= 0 || cursor(id) != text {
            return None;
        }
        args["before_id"] = json!(id);
    }
    Some(args)
}

pub(crate) fn list(after: Option<&Value>) -> Option<Value> {
    let args = page_args(after)?;
    let empty = || json!({"resources":[]});
    if !jobs::enabled() {
        return Some(empty());
    }
    let Ok(list) = jobs::control("list_jobs", &args) else {
        return Some(empty());
    };
    let allow = jobs::can_read_results();
    let resources = index(&list, |id| {
        if !allow {
            return None;
        }
        jobs::control("list_artifacts", &json!({"job_id":id})).ok()
    });
    if !jobs::enabled() {
        return Some(empty());
    }
    let mut page = json!({"resources":resources});
    if let Some(rows) = list["jobs"].as_array()
        && rows.len() > PAGE
        && let Some(id) = rows[PAGE - 1]["job_id"].as_i64()
    {
        page["nextCursor"] = json!(cursor(id));
    }
    Some(page)
}

fn status(id: i64, job: &Value) -> Option<String> {
    if job["job_id"] != id {
        return None;
    }
    // Explicit projection keeps any future queue metadata out of MCP resources.
    let label = |key: &str| {
        job[key].as_str().filter(|s| {
            s.len() <= 128 && !s.contains(['/', '\\', ':']) && !s.contains(char::is_control)
        })
    };
    let progress = job["progress"].as_u64().filter(|n| *n <= 100)?;
    Some(
        json!({
            "job_id":id, "operation":label("operation")?, "status":label("status")?,
            "stage":label("stage")?, "progress":progress
        })
        .to_string(),
    )
}

pub(crate) fn read(uri: &str) -> Option<Value> {
    let resource = Resource::parse(uri)?;
    if !jobs::enabled() {
        return None;
    }
    let (mime, text) = match resource {
        Resource::Job(id) => {
            let job = jobs::control("job_status", &json!({"job_id":id})).ok()?;
            ("application/json", status(id, &job)?)
        }
        Resource::Excerpt(id, index) => ("text/plain", jobs::excerpt(id, index).ok()?),
    };
    Some(json!({"contents":[{"uri":uri,"mimeType":mime,"text":text}]}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_references_are_accepted() {
        assert_eq!(Resource::parse("opvid://jobs/52"), Some(Resource::Job(52)));
        assert_eq!(
            Resource::parse("opvid://jobs/52/artifacts/0"),
            Some(Resource::Excerpt(52, 0))
        );
        for bad in [
            "file:///document",
            "opvid://jobs/0",
            "opvid://jobs/01",
            "opvid://jobs/-1",
            "opvid://jobs/+1",
            "opvid://jobs/1/",
            "opvid://jobs/9223372036854775808",
            "opvid://jobs/1/artifacts/../0",
            "opvid://jobs/1/artifacts/0?path=x",
            "opvid://jobs/1/artifacts/%30",
            "opvid://jobs/1/artifacts/00",
            "opvid://jobs/1/artifacts/0/extra",
        ] {
            assert!(Resource::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn pagination_uses_the_last_visible_job_and_rejects_unknown_cursors() {
        let args = page_args(Some(&json!(cursor(42)))).unwrap();
        assert_eq!(args["before_id"], 42);
        assert_eq!(args["limit"], PAGE + 1);
        for invalid in [
            json!(42),
            json!("jobs.2a"),
            json!("jobs.0000000000000000"),
            json!(""),
        ] {
            assert!(page_args(Some(&invalid)).is_none());
        }
    }

    #[test]
    fn discovery_omits_media_paths_and_foreign_results() {
        let list = json!({"jobs":[{"job_id":7,"file":"private"}]});
        let rows = index(&list, |id| {
            assert_eq!(id, 7);
            Some(json!({"job_id":7,"artifacts":[
                {"uri":"opvid://jobs/7/artifacts/0","kind":"mp4","bytes":3},
                {"uri":"opvid://jobs/7/artifacts/1","kind":"vtt","bytes":42,"name":"private"},
                {"uri":"opvid://jobs/8/artifacts/2","kind":"txt","bytes":3},
                {"uri":"file:///private","kind":"txt","bytes":3},
                {"uri":"opvid://jobs/7/artifacts/4","kind":"txt","bytes":4194305}
            ]}))
        });
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["uri"], "opvid://jobs/7");
        assert_eq!(rows[1]["uri"], "opvid://jobs/7/artifacts/1");
        assert!(!json!(rows).to_string().contains("private"));
        let job = json!({"job_id":7,"operation":"export","status":"done","stage":"done","progress":100,"path":"private"});
        assert!(!status(7, &job).unwrap().contains("private"));
        assert!(status(8, &job).is_none());
    }
}
