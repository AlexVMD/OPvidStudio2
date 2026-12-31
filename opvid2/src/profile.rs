use crate::local::Local;
use crate::provider::Service;
mod flow;
mod journal;
mod location;
#[cfg(feature = "desktop")]
#[cfg(feature = "desktop")]
pub(crate) mod materials;
#[cfg(feature = "desktop")]
pub(crate) fn downloads_folder() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Downloads"))
}
use crate::flow::Recipe;
use crate::speech::{self, Selection, Settings};
use crate::{
    Format, LANGUAGES,
    codex::{Config, Effort, STYLES, valid_model},
};
use opvid2::source::CHARSETS;
use rusqlite::{Connection, Result, params};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Codex,
    Api(Service),
    Local(Local),
}
impl Choice {
    pub fn key(self) -> Option<&'static str> {
        match self {
            Self::Codex => None,
            Self::Api(s) => Some(s.key()),
            Self::Local(k) => Some(k.key()),
        }
    }
    fn parse(value: Option<String>) -> Result<Self> {
        match value.as_deref() {
            None => Ok(Self::Codex),
            Some(name) => Local::parse(name)
                .map(Self::Local)
                .or_else(|| Service::parse(name).map(Self::Api))
                .ok_or(rusqlite::Error::InvalidQuery),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preferences {
    pub conversion: crate::convert::Settings,
    pub access: crate::download::Access,
    pub speech: Settings,
    pub codex: Config,
    pub gemma_style: &'static str,
    pub apis: [Config; Service::ALL.len()],
    pub selected: Choice,
    pub video: &'static str,
    pub audio: &'static str,
    pub target: &'static str,
    pub format: Format,
    pub folders: [Option<PathBuf>; 4],
}
impl Preferences {
    pub fn translator(&self) -> &Config {
        match self.selected {
            Choice::Codex => &self.codex,
            Choice::Api(s) => &self.apis[s as usize],
            Choice::Local(k) => k.with_style(self.gemma_style),
        }
    }
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            conversion: Default::default(),
            access: Default::default(),
            speech: Settings::default(),
            codex: Config::default(),
            gemma_style: STYLES[0],
            apis: Service::ALL.map(Config::for_service),
            selected: Choice::Codex,
            video: "Русский",
            audio: "Авто",
            target: "Русский",
            format: Format::Srt,
            folders: Default::default(),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Queued,
    Running,
    Publishing,
    Done,
    Cancelled,
    Failed,
    Interrupted,
    Unavailable,
}
impl Status {
    fn key(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Publishing => "publishing",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
            Self::Unavailable => "unavailable",
        }
    }
    pub fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Running | Self::Publishing)
    }
}
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub speech: Option<Selection>,
    pub translation: Option<Config>,
    pub source: PathBuf,
    pub destination: PathBuf,
    pub fingerprint: [u8; 32],
    pub format: Format,
    pub charset: &'static str,
    pub language: &'static str,
    pub target: &'static str,
}
#[derive(Debug, Clone)]
pub struct Job {
    pub parent: Option<i64>,
    pub next: Option<Arc<Recipe>>,
    pub download: Option<String>,
    pub id: i64,
    pub snapshot: Snapshot,
    pub status: Status,
    pub created: String,
}

fn fmt_key(f: Format) -> &'static str {
    match f {
        Format::Text => "txt",
        Format::TimedText => "timed",
        Format::Srt => "srt",
        Format::Vtt => "vtt",
    }
}
fn allowed<T: Copy>(items: &[T], key: impl Fn(T) -> &'static str, value: String) -> Result<T> {
    items
        .iter()
        .copied()
        .find(|x| key(*x) == value)
        .ok_or(rusqlite::Error::InvalidQuery)
}
fn lang(value: String, speech: bool) -> Result<&'static str> {
    if speech && value == "Авто" {
        return Ok("Авто");
    }
    allowed(&LANGUAGES, |x| x, value)
}
fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|_| path.is_absolute())
        .ok_or(rusqlite::Error::InvalidPath(path.to_owned()))
}

const JOBS: &str = "
CREATE TABLE jobs (
 id INTEGER PRIMARY KEY,
 created TEXT NOT NULL DEFAULT (datetime('now','localtime')),
 source TEXT NOT NULL, destination TEXT NOT NULL,
 fingerprint BLOB NOT NULL CHECK(length(fingerprint)=32),
 format TEXT NOT NULL, charset TEXT NOT NULL,
 language TEXT NOT NULL, target TEXT NOT NULL,
 status TEXT NOT NULL DEFAULT 'queued',
 result_hash BLOB
);
PRAGMA user_version=1;";
const PREFS: &str = "
CREATE TABLE preferences (
 id INTEGER PRIMARY KEY CHECK(id=1),
 video TEXT NOT NULL, audio TEXT NOT NULL, target TEXT NOT NULL, format TEXT NOT NULL,
 export TEXT, download TEXT, transcript TEXT, translation TEXT
);
INSERT INTO preferences VALUES(1,'Русский','Авто','Русский','timed',NULL,NULL,NULL,NULL);
PRAGMA user_version=2;";

const TRANSLATION: &str = "
ALTER TABLE preferences ADD COLUMN model TEXT NOT NULL DEFAULT '';
ALTER TABLE preferences ADD COLUMN style INTEGER NOT NULL DEFAULT 0;
ALTER TABLE preferences ADD COLUMN shared INTEGER NOT NULL DEFAULT 1;
ALTER TABLE jobs ADD COLUMN model TEXT;
ALTER TABLE jobs ADD COLUMN style INTEGER;
ALTER TABLE jobs ADD COLUMN shared INTEGER;
PRAGMA user_version=3;";

const SPEECH: &str = "
ALTER TABLE preferences ADD COLUMN speech TEXT NOT NULL DEFAULT '[\"CPU\",\"small\",false,8]';
ALTER TABLE jobs ADD COLUMN stream INTEGER;
ALTER TABLE jobs ADD COLUMN speech TEXT;
ALTER TABLE jobs ADD COLUMN detected TEXT;
PRAGMA user_version=4;";

fn speech_config(value: &str) -> Result<Settings> {
    let (engine, model, words, threads): (String, String, bool, u32) =
        serde_json::from_str(value).map_err(|_| rusqlite::Error::InvalidQuery)?;
    if !speech::THREADS.contains(&threads) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(Settings {
        engine: allowed(&speech::ENGINES, |x| x, engine)?,
        model: allowed(&speech::MODELS, |x| x, model)?,
        unit: speech::UNITS[usize::from(words)],
        threads,
    })
}
fn encode_speech(s: Settings) -> Result<String> {
    let value = serde_json::json!([s.engine, s.model, s.unit == "Слова", s.threads]).to_string();
    if speech_config(&value)? != s {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(value)
}

fn style_id(config: &Config) -> Result<i64> {
    if config.effort != Effort::Auto
        && (config.provider != crate::provider::Provider::Codex || config.model.is_empty())
    {
        return Err(rusqlite::Error::InvalidQuery);
    }
    if !match config.service() {
        None if config.local() => config.valid_local(),
        Some(service) => service.accepts(&config.model) && !config.shared,
        None => config.model.is_empty() || valid_model(&config.model),
    } {
        return Err(rusqlite::Error::InvalidQuery);
    }
    STYLES
        .iter()
        .position(|s| *s == config.style)
        .map(|v| v as i64)
        .ok_or(rusqlite::Error::InvalidQuery)
}
fn config(
    row: &rusqlite::Row<'_>,
    i: usize,
    provider: crate::provider::Provider,
    effort: Effort,
) -> Result<Config> {
    let c = Config {
        provider,
        effort,
        model: row.get(i)?,
        style: STYLES
            .get(row.get::<_, u32>(i + 1)? as usize)
            .ok_or(rusqlite::Error::InvalidQuery)?,
        shared: row.get(i + 2)?,
    };
    style_id(&c)?;
    Ok(c)
}

fn read_effort(raw: Option<String>) -> Result<Effort> {
    Effort::parse(raw.as_deref().unwrap_or("auto")).ok_or(rusqlite::Error::InvalidQuery)
}

fn model_effort(db: &Connection, shared: bool, model: &str) -> Result<Effort> {
    if model.is_empty() || !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='codex_efforts')",
        [], |r|r.get::<_,bool>(0),
    )? {
        return Ok(Effort::Auto);
    }
    read_effort(db.query_row(
        "SELECT (SELECT effort FROM codex_efforts WHERE shared=?1 AND model=?2)",
        params![shared, model],
        |r| r.get(0),
    )?)
}

#[derive(Debug)]
pub struct Profile {
    pub root: PathBuf,
    db: Mutex<Connection>,
    _lock: Option<File>,
}
pub type Initial = (Arc<Profile>, Preferences, Vec<Job>);
const DB_ERROR: &str =
    "Профиль недоступен. Проверьте доступ к папке и версию OPvid 2. Экспорт отключён.";
impl Profile {
    pub fn directory() -> Result<PathBuf, &'static str> {
        location::resolve(
            std::env::var_os("OPVID2_PROFILE_DIR").map(PathBuf::from),
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        )
    }
    pub fn load() -> Result<Initial, &'static str> {
        Self::open(&Self::directory()?)
    }
    pub fn open(dir: &Path) -> Result<Initial, &'static str> {
        fs::create_dir_all(dir).map_err(|_| DB_ERROR)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("profile.lock"))
            .map_err(|_| DB_ERROR)?;
        lock.try_lock().map_err(
            |_| "Профиль занят. Закройте другое окно OPvid 2 и запустите программу заново.",
        )?;
        crate::qwen::recover(dir);
        let db = Connection::open(dir.join("profile.sqlite3")).map_err(|_| DB_ERROR)?;
        Self::initialize(db, Some(lock)).map_err(|_| DB_ERROR)
    }
    pub(crate) fn initialize(mut db: Connection, lock: Option<File>) -> Result<Initial> {
        db.busy_timeout(std::time::Duration::from_millis(300))?;
        // A removed material leaves no names in the free space of the file.
        db.pragma_update(None, "secure_delete", true)?;
        let tx = db.transaction()?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if !(0..=12).contains(&version) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if version == 0 {
            tx.execute_batch(JOBS)?;
        }
        if version <= 1 {
            tx.execute_batch(PREFS)?;
        }
        if version <= 2 {
            tx.execute_batch(TRANSLATION)?;
        }
        if version <= 3 {
            tx.execute_batch(SPEECH)?;
        }
        if version <= 4 {
            tx.execute_batch(
                "ALTER TABLE jobs ADD COLUMN download TEXT;
            ALTER TABLE preferences ADD COLUMN browser TEXT NOT NULL DEFAULT 'Chrome';
            ALTER TABLE preferences ADD COLUMN access TEXT NOT NULL DEFAULT 'Без cookies';
            PRAGMA user_version=5;",
            )?;
        }
        if version <= 5 {
            tx.execute_batch(
                "ALTER TABLE preferences ADD COLUMN conversion TEXT;
                ALTER TABLE jobs ADD COLUMN parent INTEGER;
                ALTER TABLE jobs ADD COLUMN follow TEXT;
                PRAGMA user_version=6;",
            )?;
        }
        if version <= 6 {
            tx.execute_batch(
                "ALTER TABLE preferences ADD COLUMN use_api INTEGER NOT NULL DEFAULT 0;
                ALTER TABLE preferences ADD COLUMN api TEXT;
                ALTER TABLE jobs ADD COLUMN provider TEXT NOT NULL DEFAULT 'codex';
                PRAGMA user_version=7;",
            )?;
        }
        if version <= 7 {
            tx.execute_batch(
                "ALTER TABLE preferences ADD COLUMN selected_api TEXT;
            ALTER TABLE preferences ADD COLUMN providers TEXT;
            UPDATE preferences SET selected_api='openai' WHERE use_api=1;
            PRAGMA user_version=8;",
            )?;
        }
        if version <= 8 {
            tx.execute_batch("PRAGMA user_version=9;")?;
        }
        if version <= 9 {
            tx.execute_batch("PRAGMA user_version=10;")?;
        }
        if version <= 10 {
            tx.execute_batch("PRAGMA user_version=11;")?;
        }
        if version <= 11 {
            tx.execute_batch("PRAGMA user_version=12;")?;
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS removed_results(job INTEGER PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS youtube_selection(id INTEGER PRIMARY KEY CHECK(id=1), changed TEXT NOT NULL);
             CREATE TRIGGER IF NOT EXISTS stamp_youtube_selection AFTER UPDATE OF browser,access ON preferences
             WHEN OLD.browser IS NOT NEW.browser OR OLD.access IS NOT NEW.access
             BEGIN
               INSERT OR REPLACE INTO youtube_selection VALUES(1,strftime('%d.%m.%Y %H:%M','now','localtime'));
             END;"
        )?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS gemma_selection(
                id INTEGER PRIMARY KEY CHECK(id=1), style TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS instruction_steps(
                job INTEGER PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
                recipe TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS codex_efforts(
                shared INTEGER NOT NULL, model TEXT NOT NULL, effort TEXT NOT NULL,
                PRIMARY KEY(shared,model)
            );
            CREATE TABLE IF NOT EXISTS codex_jobs(
                job INTEGER PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
                effort TEXT, recipe TEXT
            );",
        )?;
        // Beta 7 and earlier used this exact tuple by default. Upgrade it just
        // once, leaving custom preferences and recipes of existing jobs intact.
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS download_defaults(version INTEGER PRIMARY KEY);",
        )?;
        if tx.execute("INSERT OR IGNORE INTO download_defaults VALUES(8)", [])? == 1 {
            tx.execute(
                "UPDATE preferences SET conversion=?1 WHERE conversion=?2",
                [
                    flow::encode_conversion(crate::convert::Settings::default())?,
                    flow::encode_conversion(crate::convert::Settings::lossless())?,
                ],
            )?;
        }
        if version == 0 && lock.is_some() {
            let initial = encode_speech(speech::recommended())?;
            tx.execute("UPDATE preferences SET speech=?1 WHERE id=1", [&initial])?;
            // Subtitles keep the time marks for the translation as well.
            tx.execute("UPDATE preferences SET format='srt' WHERE id=1", [])?;
        }
        #[cfg(feature = "desktop")]
        tx.execute_batch(materials::SCHEMA)?;
        tx.commit()?;
        let prefs = Self::read_preferences(&db)?;
        let profile = Arc::new(Self {
            root: db
                .path()
                .and_then(|p| Path::new(p).parent())
                .unwrap_or(Path::new(""))
                .to_path_buf(),
            db: Mutex::new(db),
            _lock: lock,
        });
        let _ = profile.init_log();
        profile.recover()?;
        let jobs = profile.history()?;
        Ok((profile, prefs, jobs))
    }
    /// Read a consistent snapshot without taking ownership, migrating the
    /// profile or triggering recovery in another instance.
    pub(crate) fn saved_preferences(dir: &Path) -> Result<Preferences> {
        let mut db = Connection::open_with_flags(
            dir.join("profile.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        db.busy_timeout(std::time::Duration::from_millis(300))?;
        let tx = db.transaction()?;
        let prefs = Self::read_preferences(&tx)?;
        tx.commit()?;
        Ok(prefs)
    }
    fn read_preferences(db: &Connection) -> Result<Preferences> {
        // A read-only client may open a profile last written by Beta 1.
        let gemma_style = if db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='gemma_selection')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            let style = db.query_row(
                "SELECT COALESCE((SELECT style FROM gemma_selection WHERE id=1), ?1)",
                [STYLES[0]],
                |r| r.get(0),
            )?;
            allowed(&STYLES, |s| s, style)?
        } else {
            STYLES[0]
        };
        db.query_row(
            "SELECT video,audio,target,format,export,download,transcript,translation,model,style,shared,speech,browser,access,conversion,selected_api,api,providers
             FROM preferences WHERE id=1",
            [],
            |r| {
                let folder = |i: usize| -> Result<_> {
                    let p = r.get::<_, Option<String>>(i)?.map(PathBuf::from);
                    if let Some(path) = &p {
                        path_text(path)?;
                    }
                    Ok(p)
                };
                Ok(Preferences {
                    gemma_style,
                    conversion:r.get::<_,Option<String>>(14)?.map(flow::decode_conversion).transpose()?.unwrap_or_default(),
                    access:crate::download::Access{browser:allowed(&crate::download::BROWSERS,|x|x,r.get(12)?)?,mode:allowed(&crate::download::MODES,|x|x,r.get(13)?)?,file:None},
                    speech:speech_config(&r.get::<_,String>(11)?)?,
                    codex:config(r,8,Default::default(),model_effort(db,r.get(10)?,&r.get::<_,String>(8)?)?)?,
                    selected:Choice::parse(r.get(15)?)?,
                    apis:flow::api_configs(r.get(16)?,r.get(17)?)?,
                    video: lang(r.get(0)?, true)?,
                    audio: lang(r.get(1)?, true)?,
                    target: lang(r.get(2)?, false)?,
                    format: allowed(&Format::ALL, fmt_key, r.get(3)?)?,
                    folders: [folder(4)?, folder(5)?, folder(6)?, folder(7)?],
                })
            },
        )
    }
    fn connection(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.db.lock().map_err(|_| rusqlite::Error::InvalidQuery)
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn removed_results(&self) -> Result<std::collections::HashSet<i64>> {
        self.connection()?
            .prepare("SELECT job FROM removed_results")?
            .query_map([], |r| r.get(0))?
            .collect()
    }
    pub fn apply(&self, p: &Preferences) -> Result<()> {
        let mut db = self.connection()?;
        let tx = db.transaction()?;
        Self::write_preferences(&tx, p)?;
        tx.commit()
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn codex_effort(&self, shared: bool, model: &str) -> Result<Effort> {
        let db = self.connection()?;
        model_effort(&db, shared, model)
    }
    fn write_preferences(db: &rusqlite::Transaction<'_>, p: &Preferences) -> Result<()> {
        let folder = |i: usize| p.folders[i].as_deref().map(path_text).transpose();
        let count = db.execute(
            "UPDATE preferences SET video=?,audio=?,target=?,format=?,
             export=?,download=?,transcript=?,translation=?,model=?,style=?,shared=?,speech=?,browser=?,access=?,conversion=?,selected_api=?,providers=?,use_api=0,api=NULL WHERE id=1",
            params![
                lang(p.video.into(), true)?,
                lang(p.audio.into(), true)?,
                lang(p.target.into(), false)?,
                fmt_key(p.format),
                folder(0)?,
                folder(1)?,
                folder(2)?,
                folder(3)?,
                p.codex.model,
                style_id(&p.codex)?,
                p.codex.shared,encode_speech(p.speech)?,allowed(&crate::download::BROWSERS,|x|x,p.access.browser.into())?,allowed(&crate::download::MODES,|x|x,p.access.mode.into())?,flow::encode_conversion(p.conversion)?,p.selected.key(),flow::encode_apis(&p.apis)?
            ],
        )?;
        if count != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        if !p.codex.model.is_empty() {
            db.execute(
                "INSERT OR REPLACE INTO codex_efforts(shared,model,effort) VALUES(?1,?2,?3)",
                params![p.codex.shared, p.codex.model, p.codex.effort.key()],
            )?;
        }
        db.execute(
            "INSERT OR REPLACE INTO gemma_selection(id, style) VALUES (1, ?1)",
            [allowed(&STYLES, |s| s, p.gemma_style.to_owned())?],
        )?;
        Ok(())
    }
    #[cfg(test)]
    pub fn enqueue(&self, s: Snapshot) -> Result<Job> {
        self.insert(s, None, None, None)
    }
    pub fn enqueue_download(
        &self,
        path: PathBuf,
        label: String,
        next: Option<Arc<Recipe>>,
    ) -> Result<Job> {
        // Downloads only keep the local result and its stream description.
        // The document columns of the existing table are NOT NULL.
        self.insert(
            Snapshot {
                source: path.clone(),
                destination: path,
                format: Format::Text,
                charset: "UTF-8",
                fingerprint: [0; 32],
                translation: None,
                speech: None,
                language: "Русский",
                target: "Английский",
            },
            Some(label),
            None,
            next,
        )
    }
    pub fn clear_next(&self, id: i64) -> Result<()> {
        let mut db = self.connection()?;
        let tx = db.transaction()?;
        tx.execute("UPDATE jobs SET follow=NULL WHERE id=?", [id])?;
        tx.execute("DELETE FROM instruction_steps WHERE job=?", [id])?;
        tx.commit()
    }
    pub fn insert(
        &self,
        s: Snapshot,
        download: Option<String>,
        parent: Option<i64>,
        next: Option<Arc<Recipe>>,
    ) -> Result<Job> {
        if s.speech.is_some() && s.translation.is_some() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        // Beta 1 rejects unknown recipe styles on opening the entire profile.
        // Leave follow NULL for those jobs so older versions stop at the artifact.
        let custom = next
            .as_ref()
            .is_some_and(|r| r.instruction_revision.is_some());
        let reasoning_step = next
            .as_ref()
            .and_then(|r| r.translation.as_ref())
            .is_some_and(|c| c.effort != Effort::Auto);
        let effort = s
            .translation
            .as_ref()
            .filter(|c| c.effort != Effort::Auto)
            .map(|c| c.effort.key());
        let recipe = next.as_deref().map(flow::encode).transpose()?;
        let mut db = self.connection()?;
        let tx = db.transaction()?;
        let (id, created) = tx.query_row(
            "INSERT INTO jobs(source,destination,fingerprint,format,charset,language,target,model,style,shared,stream,speech,download,parent,follow,provider)
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) RETURNING id,created",
            params![
                path_text(&s.source)?,
                path_text(&s.destination)?,
                s.fingerprint,
                fmt_key(s.format),
                allowed(&CHARSETS, |x| x, s.charset.into())?,
                lang(s.language.into(), s.speech.is_some())?,
                lang(s.target.into(), false)?,
                s.translation.as_ref().map(|c|&c.model),
                s.translation.as_ref().map(style_id).transpose()?,
                s.translation.as_ref().map(|c|c.shared),
                s.speech.map(|c|c.stream),s.speech.map(|c|encode_speech(c.settings)).transpose()?,download,parent,recipe.as_ref().filter(|_| !custom && !reasoning_step),s.translation.as_ref().map(|c|c.provider.tag()).unwrap_or_else(||"codex".into())
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        // Keep extended recipes outside fields read by earlier builds.
        if reasoning_step || effort.is_some() {
            tx.execute(
                "INSERT INTO codex_jobs(job,effort,recipe) VALUES (?1,?2,?3)",
                params![id, effort, recipe.as_ref().filter(|_| reasoning_step)],
            )?;
        }
        if custom && !reasoning_step {
            tx.execute(
                "INSERT INTO instruction_steps(job, recipe) VALUES (?,?)",
                params![id, recipe],
            )?;
        }
        tx.commit()?;
        Ok(Job {
            parent,
            next,
            download,
            id,
            created,
            snapshot: s,
            status: Status::Queued,
        })
    }
    pub fn mark(&self, id: i64, status: Status, hash: Option<[u8; 32]>) -> Result<()> {
        let count = self.connection()?.execute(
            "UPDATE jobs SET status=?,result_hash=COALESCE(?,result_hash)
             WHERE id=? AND status IN ('queued','running','publishing','unavailable')",
            params![status.key(), hash, id],
        )?;
        if count != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }
    pub fn record_language(&self, id: i64, language: &str) -> Result<()> {
        self.connection()?.execute(
            "UPDATE jobs SET detected=? WHERE id=? AND status='running'",
            params![lang(language.to_owned(), false)?, id],
        )?;
        Ok(())
    }
    pub fn result_info(&self, id: i64) -> Result<([u8; 32], Option<&'static str>)> {
        self.connection()?.query_row(
            "SELECT result_hash,detected FROM jobs WHERE id=? AND status='done'",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, Option<String>>(1)?
                        .map(|s| lang(s, false))
                        .transpose()?,
                ))
            },
        )
    }
    fn recover(&self) -> Result<()> {
        use crate::diagnostics::{Area, Entry, Outcome};
        let pending = {
            let db = self.connection()?;
            let mut stmt = db
                .prepare("SELECT id,destination,result_hash,status FROM jobs WHERE status IN ('publishing','unavailable')")?;
            stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<[u8; 32]>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>>>()?
        };
        for (id, name, expected, previous) in pending {
            let status = match expected.map(|_| file_hash(Path::new(&name))) {
                Some(Ok(actual)) if Some(actual) == expected => Status::Done,
                Some(Err(err)) if err.kind() != io::ErrorKind::NotFound => Status::Unavailable,
                _ => Status::Interrupted,
            };
            self.mark(id, status, None)?;
            if previous != status.key() {
                let outcome = match status {
                    Status::Done => Outcome::Done,
                    Status::Unavailable => Outcome::Failed,
                    _ => Outcome::Interrupted,
                };
                let _ = self.append_log(Entry::new(Area::Recovery, outcome, Some(id)));
            }
        }
        let interrupted = {
            let db = self.connection()?;
            let mut stmt=db.prepare("UPDATE jobs SET status='interrupted' WHERE status IN ('queued','running') RETURNING id")?;
            stmt.query_map([], |r| r.get::<_, i64>(0))?
                .collect::<Result<Vec<_>>>()?
        };
        for id in interrupted.into_iter().take(crate::diagnostics::LIMIT) {
            let _ = self.append_log(Entry::new(Area::Recovery, Outcome::Interrupted, Some(id)));
        }
        Ok(())
    }
    pub fn history(&self) -> Result<Vec<Job>> {
        let db = self.connection()?;
        let mut stmt=db.prepare("SELECT id,created,status,source,destination,fingerprint,format,charset,language,target,model,style,shared,stream,speech,download,parent,
            COALESCE(codex_jobs.recipe,instruction_steps.recipe,jobs.follow),provider,codex_jobs.effort
            FROM jobs LEFT JOIN instruction_steps ON instruction_steps.job=jobs.id
            LEFT JOIN codex_jobs ON codex_jobs.job=jobs.id ORDER BY id DESC")?;
        use Status::*;
        stmt.query_map([], |r| {
            Ok(Job {
                download: r.get(15)?,
                parent: r.get(16)?,
                next: r
                    .get::<_, Option<String>>(17)?
                    .map(flow::decode)
                    .transpose()?
                    .map(Arc::new),
                id: r.get(0)?,
                created: r.get(1)?,
                status: allowed(
                    &[
                        Queued,
                        Running,
                        Publishing,
                        Done,
                        Cancelled,
                        Failed,
                        Interrupted,
                        Unavailable,
                    ],
                    Status::key,
                    r.get(2)?,
                )?,
                snapshot: Snapshot {
                    speech: match r.get::<_, Option<u32>>(13)? {
                        Some(stream) => Some(Selection {
                            stream,
                            settings: speech_config(&r.get::<_, String>(14)?)?,
                        }),
                        None => None,
                    },
                    translation: if r.get::<_, Option<String>>(10)?.is_some() {
                        Some(config(
                            r,
                            10,
                            crate::provider::Provider::parse(&r.get::<_, String>(18)?)
                                .ok_or(rusqlite::Error::InvalidQuery)?,
                            read_effort(r.get(19)?)?,
                        )?)
                    } else {
                        None
                    },
                    source: r.get::<_, String>(3)?.into(),
                    destination: r.get::<_, String>(4)?.into(),
                    fingerprint: r.get(5)?,
                    format: allowed(&Format::ALL, fmt_key, r.get(6)?)?,
                    charset: allowed(&CHARSETS, |x| x, r.get(7)?)?,
                    language: lang(r.get(8)?, r.get::<_, Option<u32>>(13)?.is_some())?,
                    target: lang(r.get(9)?, false)?,
                },
            })
        })?
        .collect()
    }
}
pub(crate) fn file_hash(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    Ok(hash.finalize().into())
}

#[cfg(test)]
mod tests;
