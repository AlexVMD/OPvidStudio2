use super::*;
use crate::mcp::schema;

const ACTIONS: [&str; 6] = [
    "list_jobs",
    "job_status",
    "wait_job",
    "cancel_job",
    "resume_job",
    "list_artifacts",
];

pub(in crate::mcp) fn long(name: &str) -> bool {
    matches!(
        name,
        "download"
            | "convert"
            | "transcribe"
            | "translate"
            | "export"
            | "run_pipeline"
            | "install_model"
    )
}
pub(in crate::mcp) fn is_control(name: &str) -> bool {
    ACTIONS.contains(&name)
}
pub(super) fn available(g: &Grants) -> bool {
    g.download || g.convert || g.transcribe || g.translate || g.export || g.install
}
fn status() -> Value {
    schema(
        json!({
            "job_id":{"type":"integer","minimum":1},"operation":{"type":"string"},
            "status":{"type":"string","enum":["queued","running","done","failed","cancelled","interrupted"]},
            "stage":{"type":"string"},"progress":{"type":"integer","minimum":0,"maximum":100},
            "cancel_requested":{"type":"boolean"},"resumable":{"type":"boolean"},
            "created":{"type":"string"},"updated":{"type":"string"},"error":{"type":"string"}
        }),
        &[
            "job_id",
            "operation",
            "status",
            "stage",
            "progress",
            "cancel_requested",
            "resumable",
            "created",
            "updated",
        ],
    )
}
pub(in crate::mcp) fn extend(list: &mut Vec<Spec>, g: &Grants) {
    if !available(g) {
        return;
    }
    for spec in list.iter_mut().filter(|s| long(s.name)) {
        spec.input["properties"]["idempotency_key"] = json!({"type":"string","minLength":1,"maxLength":128,
            "description":"Повторите тот же ключ и параметры для получения исходного job_id без повторного запуска."});
        spec.output = status();
    }
    let id = json!({"type":"integer","minimum":1,"maximum":i64::MAX});
    let job = schema(json!({"job_id":id}), &["job_id"]);
    let artifact = schema(
        json!({
            "uri":{"type":"string"},"name":{"type":"string"},"kind":{"type":"string"},
            "bytes":{"type":"integer","minimum":0},"sha256":{"type":"string","minLength":64,"maxLength":64}
        }),
        &["uri", "name", "kind", "bytes", "sha256"],
    );
    list.extend([
        Spec::new("list_jobs","История доступных задач MCP от новых к старым. Для следующей страницы передайте before_id последней записи.",
            schema(json!({"before_id":id,"limit":{"type":"integer","minimum":1,"maximum":100}}),&[]),
            schema(json!({"jobs":{"type":"array","items":status()}}),&["jobs"]),true),
        Spec::new("job_status","Состояние задачи, текущий этап и прогресс в процентах.",job.clone(),status(),true),
        Spec::new("wait_job","Ожидать завершения до 10 секунд. Для уведомлений передайте progressToken в _meta.",
            schema(json!({"job_id":id,"timeout_ms":{"type":"integer","minimum":0,"maximum":10000}}),&["job_id"]),status(),true),
        Spec::new("cancel_job","Запросить остановку задания. Уже сохранённые файлы остаются.",job.clone(),status(),false),
        Spec::new("resume_job","Продолжить прерванную локальную работу с последней проверенной точки без замены файлов.",job.clone(),status(),false),
        Spec::new("list_artifacts","Опубликованные результаты с размерами и SHA-256 на момент сохранения.",
            job,schema(json!({"job_id":id,"artifacts":{"type":"array","items":artifact}}),&["job_id","artifacts"]),true),
    ]);
}
