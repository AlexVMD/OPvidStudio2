//! Offline inventory for the diagnostics screen and report. Only static
//! descriptions leave this module. Presence does not imply a successful run.
use crate::{codex, local::Local, models, qwen, speech, updates};
use std::{env, path::Path};

#[derive(Debug, Clone)]
pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    pub detail: &'static str,
}

fn row(name: &'static str, ok: bool, detail: &'static str) -> Check {
    Check { name, ok, detail }
}

fn optional(name: &'static str, found: bool, detail: &'static str) -> Check {
    row(
        name,
        true,
        if found {
            detail
        } else {
            "Не установлен · по выбору"
        },
    )
}

fn skipped(name: &'static str) -> Check {
    row(name, true, "Внешний путь · проверка пропущена")
}

fn space(bytes: Option<u64>) -> Check {
    const GIB: u64 = 1 << 30;
    let (ok, detail) = match bytes.map(|n| n / GIB) {
        None => (true, "Нет сведений о свободном месте"),
        Some(0) => (false, "Менее 1 ГиБ · освободите место"),
        Some(1..=3) => (true, "От 1 до 4 ГиБ свободно"),
        Some(4..=15) => (true, "От 4 до 16 ГиБ свободно"),
        Some(_) => (true, "Свободно 16 ГиБ или больше"),
    };
    row("Диск приложения", ok, detail)
}

// The application locators may follow PATH entries. Do not start network
// share discovery for UNC paths or mapped network drives during diagnostics.
#[cfg(windows)]
fn local(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    let root = [u16::from(letter), b':' as u16, b'\\' as u16, 0];
    // SAFETY: root contains a null-terminated drive root. Only removable,
    // fixed and RAM drives are eligible for local inspection.
    matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6)
}

#[cfg(not(windows))]
fn local(path: &Path) -> bool {
    path.is_absolute() && !path.as_os_str().to_string_lossy().starts_with("//")
}

fn local_override(name: &str) -> bool {
    env::var_os(name).is_none_or(|v| local(Path::new(&v)))
}

fn recognition(found: &speech::Installed) -> [Check; 2] {
    let engines = match (
        found.engines.contains(&"CPU"),
        found.engines.contains(&"CUDA"),
    ) {
        (true, true) => "Найдены программы для CPU и CUDA",
        (true, false) => "Найдена программа для CPU",
        (false, true) => "Найдена программа для CUDA",
        (false, false) => "Движок Whisper отсутствует · доступен TinyASR на CPU",
    };
    let weights = match (found.models.is_empty(), found.vad) {
        _ if found.models.contains(&"tinyasr") => "Telegram TinyASR и Silero VAD установлены",
        (false, true) => "Есть модель Whisper и Silero VAD",
        (false, false) => "Для распознавания добавьте Silero VAD",
        (true, true) => "Добавьте модель Whisper",
        (true, false) => "Нет моделей · раздел «Локальные модели»",
    };
    [
        row("Whisper", true, engines),
        row("Модели речи", true, weights),
    ]
}

pub fn run() -> Vec<Check> {
    let base = speech::app_dir();
    let tmp = env::temp_dir();
    let mut checks = vec![if local(&tmp) {
        if tmp.is_dir() {
            row("Временная папка", true, "Папка найдена")
        } else {
            row("Временная папка", false, "Проверьте путь и права доступа")
        }
    } else {
        skipped("Временная папка")
    }];
    if !local(&base) {
        checks.push(skipped("Папка приложения"));
        return checks;
    }
    checks.push(space(models::available()));
    for (name, id, exe) in [
        ("Загрузка · yt-dlp", "yt", "yt-dlp.exe"),
        ("YouTube · Deno", "deno", "deno.exe"),
    ] {
        let path = updates::folder(id)
            .unwrap_or_else(|| base.join("download"))
            .join(exe);
        checks.push(optional(name, path.is_file(), "Программа найдена"));
    }
    let path_local = env::var_os("PATH").is_none_or(|v| {
        env::split_paths(&v)
            .filter(|p| p.is_absolute())
            .all(|p| local(&p))
    });
    let media_local = if env::var_os("OPVID2_FFMPEG_DIR").is_some() {
        local_override("OPVID2_FFMPEG_DIR")
    } else {
        path_local || updates::folder("ffmpeg").is_some()
    };
    for (name, exe) in [
        ("Конвертация · FFmpeg", "ffmpeg.exe"),
        ("Анализ · ffprobe", "ffprobe.exe"),
    ] {
        checks.push(if media_local {
            optional(
                name,
                speech::utility(exe).is_some_and(|p| p.is_file()),
                "Программа найдена",
            )
        } else {
            skipped(name)
        });
    }
    if media_local && local_override("OPVID2_SPEECH_DIR") {
        checks.extend(recognition(&speech::Installed::scan()));
    } else {
        checks.push(skipped("Распознавание речи"));
    }
    for kind in Local::ALL {
        if kind == Local::Nllb && !cfg!(debug_assertions) {
            continue;
        }
        checks.push(row(
            kind.label(),
            true,
            if kind.installed() {
                "Найдены файлы модели и движка"
            } else {
                "Нет полного комплекта · по выбору"
            },
        ));
    }
    let codex_local = if env::var_os("OPVID2_CODEX_EXE").is_some() {
        local_override("OPVID2_CODEX_EXE")
    } else {
        path_local && local_override("APPDATA")
    };
    checks.push(if codex_local {
        optional(
            "Codex CLI",
            codex::executable().is_ok(),
            "Программа найдена",
        )
    } else {
        skipped("Codex CLI")
    });
    checks.push(if path_local {
        row(
            "Qwen Code",
            true,
            if qwen::available() {
                "Найдены Qwen Code и Node.js"
            } else {
                "Нужны Qwen Code и Node.js · по выбору"
            },
        )
    } else {
        skipped("Qwen Code")
    });
    checks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_space_is_distinct_from_an_unavailable_measurement() {
        assert!(!space(Some((1 << 30) - 1)).ok);
        assert!(space(Some(1 << 30)).ok);
        assert!(space(None).ok);
        assert_ne!(space(None).detail, space(Some(0)).detail);
    }

    #[test]
    fn optional_components_can_be_missing_without_failing_the_report() {
        let mut found = speech::Installed {
            engines: vec![],
            models: vec![],
            vad: false,
            ffmpeg: false,
        };
        assert!(recognition(&found).iter().all(|check| check.ok));
        assert!(optional("Codex CLI", false, "").ok);
        found.models.push("small");
        let missing = recognition(&found)[1].detail;
        assert!(missing.contains("Silero"));
        found.vad = true;
        assert_ne!(recognition(&found)[1].detail, missing);
    }

    #[cfg(windows)]
    #[test]
    fn unc_paths_are_skipped_before_filesystem_access() {
        assert!(!local(Path::new(r"\\server\share\tools")));
        assert!(!local(Path::new(r"\\?\UNC\server\share\tools")));
    }
}
