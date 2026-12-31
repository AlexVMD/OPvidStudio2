use crate::Profile;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};

pub const LIMIT: usize = 500;

// Only closed enums and numbers cross the storage/report boundary. In particular,
// do not add paths, service replies, CLI output, model names or free-form messages.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Area {
    Profile,
    History,
    Source,
    Document,
    Media,
    Link,
    Download,
    Convert,
    Speech,
    Translate,
    Export,
    Chain,
    Recovery,
    Catalog,
    Connection,
    Models,
    VerifyModel,
    RemoveModel,
    Updates,
    Install,
    Rollback,
    Checks,
}
impl Area {
    pub fn label(self) -> &'static str {
        use Area::*;
        match self {
            Profile => "Профиль",
            History => "История",
            Source => "Исходный файл",
            Document => "Чтение текста",
            Media => "Анализ медиа",
            Link => "Проверка ссылки",
            Download => "Скачивание",
            Convert => "Конвертация",
            Speech => "Распознавание",
            Translate => "Перевод",
            Export => "Экспорт",
            Chain => "Следующий этап",
            Recovery => "Восстановление",
            Catalog => "Список моделей",
            Connection => "Подключение",
            Models => "Установка модели",
            VerifyModel => "Проверка модели",
            RemoveModel => "Удаление модели",
            Updates => "Проверка версий",
            Install => "Обновление",
            Rollback => "Откат версий",
            Checks => "Диагностика",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Outcome {
    Ready,
    Queued,
    Started,
    Done,
    Cancelled,
    Skipped,
    Interrupted,
    Attention,
    Failed,
    Conflict,
    Storage,
    Permission,
    Folder,
    Network,
    Access,
    Limit,
    Unsupported,
    Empty,
    ProfileBusy,
}
impl Outcome {
    pub fn from_error(error: &str) -> Self {
        use Outcome::*;
        match error {
            "Формат не поддерживается. Выберите видео, аудио, текст или субтитры." => {
                Unsupported
            }
            "Выберите непустой файл." | "В документе нет текста." => {
                Empty
            }
            "Файл уже существует. Выберите другое имя." => {
                Conflict
            }
            "Недостаточно места. Выберите другой диск." => {
                Storage
            }
            "Нет доступа для записи. Выберите другую папку." => {
                Permission
            }
            "Папка недоступна. Выберите другую папку."
            | "Папка для сохранения недоступна. Выберите её в настройках." => {
                Folder
            }
            "Профиль занят. Закройте другое окно OPvid 2 и запустите программу заново." => {
                ProfileBusy
            }
            "Запрос отменён." | "Операция отменена. Активные версии не изменены." => {
                Cancelled
            }
            _ if error.starts_with("Не удалось подключиться к ")
                || error.starts_with("Истекло время ожидания") =>
            {
                Network
            }
            _ if error.starts_with("Сервис не принял API-ключ")
                || error.starts_with("Подключение изменилось") =>
            {
                Access
            }
            _ if error.starts_with("Достигнут лимит запросов") => Limit,
            _ => Failed,
        }
    }
    pub fn problem(self) -> bool {
        !matches!(
            self,
            Self::Ready
                | Self::Queued
                | Self::Started
                | Self::Done
                | Self::Cancelled
                | Self::Skipped
        )
    }
    pub fn label(self, area: Area) -> &'static str {
        use Outcome::*;
        match self {
            Ready => "Профиль открыт",
            Queued => "В очереди",
            Started => "Начало работы",
            Done if matches!(area, Area::Install | Area::Rollback) => {
                "Изменения применятся при перезапуске."
            }
            Done if area == Area::Checks => "Локальная проверка завершена.",
            Done => "Готово",
            Cancelled => "Отменено",
            Skipped => "Этап не требуется",
            Interrupted => "Работа прервана. Проверьте историю.",
            Attention => "Есть замечания. Проверьте компоненты.",
            Conflict => "Файл уже существует. Выберите другое имя.",
            Storage => "Недостаточно места. Выберите другой диск.",
            Permission => "Нет прав на запись. Выберите другую папку.",
            Folder => "Папка недоступна. Проверьте путь.",
            Network => "Нет ответа. Проверьте подключение к сети.",
            Access => "Проверьте подключение переводчика и ключ.",
            Limit => "Проверьте квоту и лимиты сервиса.",
            Empty => "Файл пуст или не содержит текста.",
            Unsupported => "Формат файла не поддерживается.",
            ProfileBusy => "Профиль занят. Закройте другое окно OPvid.",
            Failed => match area {
                Area::Profile | Area::History => "Проверьте доступ к профилю и свободное место.",
                Area::Link | Area::Download => "Проверьте ссылку, доступ и загрузчик.",
                Area::Document => "Проверьте формат текста и кодировку.",
                Area::Media | Area::Convert => "Проверьте дорожки, FFmpeg и ffprobe.",
                Area::Source | Area::Recovery => "Не удалось прочитать файл. Проверьте доступ.",
                Area::Speech => "Проверьте аудиодорожку, движок и модель.",
                Area::Translate | Area::Connection | Area::Catalog => {
                    "Проверьте переводчик, авторизацию и модель."
                }
                Area::Models | Area::VerifyModel | Area::RemoveModel => {
                    "Проверьте файлы модели и место на диске."
                }
                Area::Updates | Area::Install | Area::Rollback => "Проверьте раздел обновлений.",
                Area::Checks => "Не удалось завершить проверку.",
                Area::Chain => "Этап не запущен. Проверьте историю.",
                Area::Export => "Проверьте формат и папку для сохранения.",
            },
        }
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    stamp: u64,
    pub area: Area,
    pub outcome: Outcome,
    pub job: Option<i64>,
}

impl Entry {
    pub fn new(area: Area, outcome: Outcome, job: Option<i64>) -> Self {
        #[cfg(windows)]
        let stamp = {
            // SAFETY: GetLocalTime initializes the supplied SYSTEMTIME.
            let mut t = std::mem::MaybeUninit::uninit();
            let t = unsafe {
                windows_sys::Win32::System::SystemInformation::GetLocalTime(t.as_mut_ptr());
                t.assume_init()
            };
            [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond]
                .into_iter()
                .fold(0u64, |n, v| n * 100 + u64::from(v))
        };
        #[cfg(not(windows))]
        let stamp = 0;
        Self {
            stamp,
            area,
            outcome,
            job,
        }
    }
    pub fn time(self) -> String {
        let n = self.stamp;
        format!(
            "{:02}.{:02}.{:04}  {:02}:{:02}:{:02}",
            n / 1000000 % 100,
            n / 100000000 % 100,
            n / 10000000000,
            n / 10000 % 100,
            n / 100 % 100,
            n % 100
        )
    }
    pub fn title(self) -> String {
        let name = crate::i18n::tr(self.area.label());
        match self.job {
            Some(id) => format!("{name}  #{id}"),
            None => name,
        }
    }
    pub fn detail(self) -> &'static str {
        self.outcome.label(self.area)
    }
}

#[derive(Default)]
pub struct Journal {
    pub rows: VecDeque<Entry>,
    db: Weak<Profile>,
    pub persistent: bool,
    pub show_console: bool,
}
impl Journal {
    pub fn open(db: &Arc<Profile>) -> Self {
        let mut log = Self {
            db: Arc::downgrade(db),
            ..Self::default()
        };
        if let Ok((rows, show)) = db.read_log() {
            log.rows = rows;
            log.show_console = show;
            log.persistent = true;
        }
        log.record(Area::Profile, Outcome::Ready, None);
        log
    }
    pub fn record(&mut self, area: Area, outcome: Outcome, id: Option<i64>) {
        let row = Entry::new(area, outcome, id);
        self.rows.push_front(row);
        self.rows.truncate(LIMIT);
        if self.persistent {
            self.persistent = self
                .db
                .upgrade()
                .is_some_and(|db| db.append_log(row).is_ok());
        }
    }
    pub fn result<T, E: AsRef<str>>(&mut self, area: Area, result: &Result<T, E>) {
        let out = match result {
            Ok(_) => Outcome::Done,
            Err(e) => Outcome::from_error(e.as_ref()),
        };
        self.record(area, out, None)
    }
    pub fn clear(&mut self) -> bool {
        if let Some(db) = self.db.upgrade()
            && db.clear_log().is_err()
        {
            return false;
        }
        self.rows.clear();
        true
    }
}
