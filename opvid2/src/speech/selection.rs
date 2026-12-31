//! Multilingual whisper.cpp models. Keys are also the stems after "ggml-".
use super::{Installed, Settings};
use crate::models::Id;

pub(crate) const WHISPER: [(&str, Id); 9] = [
    ("small", Id::Small),
    ("base", Id::Base),
    ("small-q5_1", Id::SmallQ5),
    ("tiny", Id::Tiny),
    ("medium", Id::Medium),
    ("large-v3", Id::LargeV3),
    ("large-v3-q5_0", Id::LargeV3Q5),
    ("large-v3-turbo", Id::LargeV3Turbo),
    ("large-v3-turbo-q5_0", Id::LargeV3TurboQ5),
];

pub const MODELS: [&str; WHISPER.len() + 2] = {
    let mut keys = [""; WHISPER.len() + 2];
    let mut i = 0;
    while i < WHISPER.len() {
        keys[i] = WHISPER[i].0;
        i += 1;
    }
    keys[i] = "tinyasr";
    keys[i + 1] = "tinyasr-fast";
    keys
};

impl Settings {
    pub fn is_tinyasr(self) -> bool {
        model_id(self.model) == Some(Id::TinyAsr)
    }
    pub fn choose_model(&mut self, model: &'static str) {
        self.model = model;
        if self.is_tinyasr() {
            self.engine = "CPU";
        }
    }
    pub fn choose_engine(&mut self, engine: &'static str) {
        self.engine = if self.is_tinyasr() { "CPU" } else { engine };
    }
    pub(crate) fn validate_engine(&mut self, explicit: bool) -> super::Result<()> {
        if self.is_tinyasr() && self.engine != "CPU" {
            if explicit {
                return Err("TinyASR работает только на CPU. Выберите cpu.");
            }
            self.engine = "CPU";
        }
        Ok(())
    }
}

pub fn model_id(key: &str) -> Option<Id> {
    if matches!(key, "tinyasr" | "tinyasr-fast") {
        return Some(Id::TinyAsr);
    }
    WHISPER
        .into_iter()
        .find(|&(name, _)| key == name)
        .map(|(_, id)| id)
}

// Conservative free-VRAM budgets for auto-selection, not hard runtime limits.
// Manual choice remains available. Actual speed and memory depend on the backend.
fn traits(id: Id) -> Option<(u32, &'static str)> {
    Some(match id {
        Id::Tiny => (1024, "Самая быстрая, для черновиков"),
        Id::Base => (1024, "Быстрая, для чёткой речи"),
        Id::Small => (1536, "Баланс скорости и точности"),
        Id::SmallQ5 => (1024, "Компактная Small, возможна потеря точности"),
        Id::Medium => (3072, "Точнее Small, медленнее на CPU"),
        Id::LargeV3 => (5120, "Приоритет точности, самая медленная"),
        Id::LargeV3Q5 => (3072, "Сжатая Large-v3, возможна потеря точности"),
        Id::LargeV3Turbo => (3072, "Быстрее Large-v3, высокая точность"),
        Id::LargeV3TurboQ5 => (2048, "Быстрая Turbo, возможна потеря точности"),
        _ => return None,
    })
}
pub fn model_summary(id: Id) -> Option<String> {
    use crate::i18n::{english, tr};
    if id == Id::TinyAsr {
        return Some(tr(
            "Только процессор, обычный и быстрый вариант. Русский, английский, украинский",
        ));
    }
    if id.tinyasr_pack() {
        return Some(tr(
            "Дополнительные языки. Установятся при первом использовании",
        ));
    }
    let (free, hint) = traits(id)?;
    let mut gib = (free as f32 / 1024.).to_string();
    if !english() {
        gib = gib.replace('.', ",");
    }
    Some(format!(
        "{}. {} {gib} {}",
        tr(hint),
        tr("Для видеокарты от"),
        tr("ГиБ свободной памяти")
    ))
}

fn preferred(models: &[&str]) -> &'static str {
    [
        "large-v3",
        "large-v3-q5_0",
        "large-v3-turbo",
        "large-v3-turbo-q5_0",
        "medium",
        "small",
        "small-q5_1",
        "base",
        "tiny",
    ]
    .into_iter()
    .find(|key| models.contains(key))
    .unwrap_or("small")
}

// A conservative Windows CUDA 12.4 GA driver baseline. Only auto-select on a
// single unambiguous device; CUDA_VISIBLE_DEVICES can reorder the device list.
#[cfg(any(windows, test))]
fn free_vram(csv: &str) -> Option<u32> {
    let mut rows = csv.trim().lines();
    let mut row = rows.next()?.split(',').map(str::trim);
    let (major, minor) = row.next()?.split_once('.')?;
    let driver = (major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?);
    let compute = row.next()?.split_once('.')?.0.parse::<u32>().ok()?;
    let free = row.next()?.parse::<u32>().ok()?;
    (rows.next().is_none() && row.next().is_none() && driver >= (551, 61) && compute >= 6)
        .then_some(free)
}

#[cfg(windows)]
fn cuda_free() -> Option<u32> {
    use super::{Control, command, engine_path, run, runtime};
    use std::path::PathBuf;
    if std::env::var_os("CUDA_VISIBLE_DEVICES").is_some() {
        return None;
    }
    let cli = engine_path(&runtime(), "CUDA");
    let folder = cli.parent()?;
    if ![
        "whisper-cli.exe",
        "whisper.dll",
        "ggml-cuda.dll",
        "cublas64_12.dll",
        "cublasLt64_12.dll",
        "cudart64_12.dll",
    ]
    .iter()
    .all(|part| folder.join(part).is_file())
    {
        return None;
    }
    let root = PathBuf::from(std::env::var_os("SystemRoot")?);
    if !root.is_absolute() {
        return None;
    }
    let mut query = command(&root.join("System32/nvidia-smi.exe"));
    query.args([
        "--query-gpu=driver_version,compute_cap,memory.free",
        "--format=csv,noheader,nounits",
    ]);
    let output = run(
        query,
        &Control::default(),
        3,
        "Проверка CUDA недоступна.",
        |_| {},
    )
    .ok()?;
    free_vram(std::str::from_utf8(&output).ok()?)
}
#[cfg(not(windows))]
fn cuda_free() -> Option<u32> {
    None
}

fn select(models: &[&str], requested: Option<&'static str>, free: Option<u32>) -> Settings {
    let model = requested
        .filter(|v| MODELS.contains(v))
        .unwrap_or_else(|| preferred(models));
    let cuda = model_id(model)
        .and_then(traits)
        .is_some_and(|(need, _)| free.is_some_and(|n| n >= need));
    Settings {
        model,
        engine: if cuda { "CUDA" } else { "CPU" },
        ..Settings::default()
    }
}

/// Only for a fresh profile. Never replace a saved choice.
pub fn recommended() -> Settings {
    let installed = Installed::scan();
    let free = if installed.engines.contains(&"CUDA") {
        cuda_free()
    } else {
        None
    };
    select(&installed.models, None, free)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_selection_prefers_full_large_and_falls_back_without_changing_manual_models() {
        let list = ["small", "large-v3-q5_0", "large-v3"];
        let settings = select(&list, None, Some(6144));
        assert_eq!((settings.model, settings.engine), ("large-v3", "CUDA"));
        assert_eq!(select(&list, None, Some(1024)).engine, "CPU");
        assert_eq!(select(&list[..2], None, Some(4096)).model, "large-v3-q5_0");
        assert_eq!(select(&list, Some("medium"), None).model, "medium");
        assert_eq!(
            select(&["large-v3-turbo"], None, None).model,
            "large-v3-turbo"
        );
        assert_eq!(select(&[], None, None), Settings::default());
        assert_eq!(free_vram("616.92, 8.9, 6547\r\n"), Some(6547));
        for line in [
            "551.60, 8.9, 10000",
            "550.1, 5.0, 2048",
            "616.92, 8.9, N/A",
            "616.92, 8.9, 6100\n616.92, 8.9, 6100",
        ] {
            assert_eq!(free_vram(line), None);
        }
    }
}
