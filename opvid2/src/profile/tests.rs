use super::*;
use opvid2::{
    document::Document,
    export::{Control, save_checked},
};
use std::process::{self, Command};
use tempfile::tempdir;

const CONTENT: &str = "Private test document 18e43ac4 — Доброе утро!";

fn snapshot(dir: &Path, name: &str) -> Snapshot {
    Snapshot {
        speech: None,
        translation: None,
        source: dir.join("Оригинал.txt"),
        destination: dir.join(name),
        fingerprint: Sha256::digest(CONTENT.as_bytes()).into(),
        format: Format::Text,
        charset: "UTF-8",
        language: "Русский",
        target: "Английский",
    }
}

#[cfg(windows)]
#[test]
fn retry_when_publish_destination_is_temporarily_locked() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempdir().unwrap();
    let (db, _, _) = Profile::open(dir.path()).unwrap();
    let job = db.enqueue(snapshot(dir.path(), "locked.txt")).unwrap();
    db.mark(job.id, Status::Running, None).unwrap();
    db.mark(job.id, Status::Publishing, Some(job.snapshot.fingerprint))
        .unwrap();
    drop(db);
    fs::write(&job.snapshot.destination, CONTENT).unwrap();
    let lock = File::options()
        .read(true)
        .share_mode(0)
        .open(&job.snapshot.destination)
        .unwrap();
    assert_ne!(Profile::open(dir.path()).unwrap().2[0].status, Status::Done);
    drop(lock);
    assert_eq!(Profile::open(dir.path()).unwrap().2[0].status, Status::Done);
}

fn version(db: &Connection) -> i64 {
    db.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

#[test]
fn alpha_three_settings_and_paths_survive_upgrade_without_enabling_cloud() {
    let dir = tempdir().unwrap();
    let db = Connection::open(dir.path().join("profile.sqlite3")).unwrap();
    db.execute_batch(JOBS).unwrap();
    db.execute_batch(PREFS).unwrap();
    db.execute(
        "UPDATE preferences SET target='Японский',translation=?",
        [dir.path().to_str().unwrap()],
    )
    .unwrap();
    drop(db);
    let (db, prefs, _) = Profile::open(dir.path()).unwrap();
    assert_eq!(version(&db.connection().unwrap()), 12);
    assert_eq!(prefs.target, "Японский");
    assert_eq!(prefs.folders[3].as_deref(), Some(dir.path()));
    assert!(prefs.codex.model.is_empty());
}

#[test]
fn migration_from_v1_retains_job_and_adds_default_preferences() {
    let dir = tempdir().unwrap();
    let db = Connection::open(dir.path().join("profile.sqlite3")).unwrap();
    db.execute_batch(JOBS).unwrap();
    assert_eq!(version(&db), 1);
    let s = snapshot(dir.path(), "Копия.txt");
    db.execute("INSERT INTO jobs(id,created,source,destination,fingerprint,format,charset,language,target,status)
        VALUES(37,'2026-01-01 12:00:00',?,?,?,'txt','UTF-8','Русский','Английский','done')",
        params![s.source.to_str().unwrap(), s.destination.to_str().unwrap(), s.fingerprint]).unwrap();
    drop(db);
    let (profile, prefs, jobs) = Profile::open(dir.path()).unwrap();
    assert_eq!(version(&profile.connection().unwrap()), 12);
    // An existing profile keeps its format, only a new one starts with SRT.
    assert_eq!(prefs.format, Format::TimedText);
    assert!(
        prefs
            == Preferences {
                speech: prefs.speech,
                format: prefs.format,
                ..Default::default()
            }
    );
    let [job] = jobs.as_slice() else {
        panic!("expected one migrated job")
    };
    assert_eq!((job.id, job.status), (37, Status::Done));
    assert_eq!(job.created, "2026-01-01 12:00:00");
    assert_eq!(job.snapshot.source, s.source);
    assert_eq!(job.snapshot.destination, s.destination);
    assert_eq!(job.snapshot.fingerprint, s.fingerprint);
    assert_eq!(job.snapshot.format, s.format);
    assert_eq!(job.snapshot.charset, s.charset);
    assert_eq!(job.snapshot.language, s.language);
    assert_eq!(job.snapshot.target, s.target);
}

#[test]
fn future_profile_is_rejected_without_running_recovery() {
    let dir = tempdir().unwrap();
    let (profile, _, _) = Profile::open(dir.path()).unwrap();
    profile.enqueue(snapshot(dir.path(), "out.txt")).unwrap();
    profile
        .connection()
        .unwrap()
        .execute_batch("PRAGMA user_version=999")
        .unwrap();
    drop(profile);
    assert!(Profile::open(dir.path()).is_err());
    let db = Connection::open(dir.path().join("profile.sqlite3")).unwrap();
    assert_eq!(version(&db), 999);
    let status: String = db
        .query_row("SELECT status FROM jobs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(status, "queued");
}

#[test]
fn second_instance_cannot_interrupt_a_live_job() {
    let dir = tempdir().unwrap();
    let (profile, _, _) = Profile::open(dir.path()).unwrap();
    let job = profile.enqueue(snapshot(dir.path(), "a.txt")).unwrap();
    profile.mark(job.id, Status::Running, None).unwrap();
    assert!(Profile::open(dir.path()).is_err());
    assert_eq!(profile.history().unwrap()[0].status, Status::Running);
    drop(profile);
    assert_eq!(
        Profile::open(dir.path()).unwrap().2[0].status,
        Status::Interrupted
    );
}

#[test]
fn preferences_round_trip_and_do_not_change_queued_snapshot() {
    let dir = tempdir().unwrap();
    let (profile, defaults, _) = Profile::open(dir.path()).unwrap();
    assert!(speech::MODELS.contains(&defaults.speech.model));
    assert!(speech::ENGINES.contains(&defaults.speech.engine));
    assert_eq!(
        defaults,
        Preferences {
            speech: defaults.speech,
            ..Preferences::default()
        }
    );
    let job = profile.enqueue(snapshot(dir.path(), "Задача.txt")).unwrap();
    let prefs = Preferences {
        gemma_style: STYLES[3],
        apis: Service::ALL.map(Config::for_service),
        selected: Choice::Codex,
        conversion: Default::default(),
        access: Default::default(),
        speech: Settings {
            engine: "CUDA",
            model: "base",
            threads: 4,
            unit: "Слова",
        },
        codex: Config {
            provider: Default::default(),
            effort: Default::default(),
            shared: false,
            style: STYLES[2],
            model: "demo-1".into(),
        },
        video: "Английский",
        audio: "Японский",
        target: "Немецкий",
        format: Format::Vtt,
        folders: ["Экспорт", "Загрузки", "Речь", "Перевод"].map(|name| Some(dir.path().join(name))),
    };
    profile.apply(&prefs).unwrap();
    let mut invalid = prefs.clone();
    invalid.folders[2] = Some("relative".into());
    assert!(profile.apply(&invalid).is_err());
    // The style is written after the main settings row. Both must roll back together.
    let mut invalid = prefs.clone();
    invalid.gemma_style = "несуществующий стиль";
    invalid.codex.style = STYLES[0];
    assert!(profile.apply(&invalid).is_err());
    drop(profile);
    let (_, restored, jobs) = Profile::open(dir.path()).unwrap();
    assert_eq!(restored, prefs);
    assert_eq!(jobs[0].snapshot.format, job.snapshot.format);
    assert_eq!(jobs[0].snapshot.target, job.snapshot.target);
    assert_eq!(jobs[0].snapshot.destination, job.snapshot.destination);
}

#[test]
fn recovery_only_confirms_verified_publications_and_is_idempotent() {
    use Status::*;
    let dir = tempdir().unwrap();
    let (profile, _, _) = Profile::open(dir.path()).unwrap();
    let digest: [u8; 32] = Sha256::digest(b"result").into();
    let cases = [
        (Queued, None, Some("result"), Interrupted),
        (Running, None, Some("result"), Interrupted),
        (Publishing, Some(digest), Some("result"), Done),
        (Publishing, Some(digest), Some("other!"), Interrupted),
        (Publishing, Some(digest), None, Interrupted),
        (Publishing, None, Some("result"), Interrupted),
        (Cancelled, None, None, Cancelled),
        (Failed, None, None, Failed),
    ];
    let mut expected = Vec::new();
    for (i, (status, hash, contents, recovered)) in cases.into_iter().enumerate() {
        let job = profile
            .enqueue(snapshot(dir.path(), &format!("{i}.txt")))
            .unwrap();
        if status != Queued {
            profile.mark(job.id, Running, None).unwrap();
            if status != Running {
                profile.mark(job.id, status, hash).unwrap();
            }
        }
        if let Some(text) = contents {
            fs::write(&job.snapshot.destination, text).unwrap();
        }
        expected.push((job.id, recovered));
    }
    drop(profile);
    expected.reverse();
    for _ in 0..2 {
        let (profile, _, jobs) = Profile::open(dir.path()).unwrap();
        let (rows, _) = profile.read_log().unwrap();
        assert_eq!(rows.len(), 6);
        for (id, status) in &expected {
            let recovered = rows.iter().find(|r| r.job == Some(*id));
            if matches!(status, Cancelled | Failed) {
                assert!(recovered.is_none());
            } else {
                let row = recovered.unwrap();
                assert_eq!(row.area, crate::Area::Recovery);
                assert_eq!(
                    row.outcome,
                    if *status == Done {
                        crate::Outcome::Done
                    } else {
                        crate::Outcome::Interrupted
                    }
                );
            }
        }
        assert_eq!(
            jobs.iter().map(|j| (j.id, j.status)).collect::<Vec<_>>(),
            expected
        );
        for (i, (_, _, contents, _)) in cases.iter().enumerate() {
            let path = dir.path().join(format!("{i}.txt"));
            match contents {
                Some(text) => assert_eq!(fs::read_to_string(path).unwrap(), *text),
                None => assert!(!path.try_exists().unwrap()),
            }
        }
    }
}

#[test]
fn abrupt_exit_at_publication_boundary_recovers_without_storing_document() {
    // Exit inside a separate test process so the SQLite connection, lock and
    // temporary file cannot rely on Rust destructors to simulate recovery.
    const CHILD: &str = "OPVID2_TEST_PUBLICATION_BOUNDARY";
    const CODE: i32 = 83;
    if let Ok(phase) = std::env::var(CHILD) {
        let dir = std::env::current_dir().unwrap();
        let s = snapshot(&dir, "export.txt");
        assert_eq!(fs::read_to_string(&s.source).unwrap(), CONTENT);
        let doc = Document::parse(CONTENT.into(), Format::Text).unwrap();
        let (profile, _, _) = Profile::open(&dir).unwrap();
        let job = profile.enqueue(s).unwrap();
        profile.mark(job.id, Status::Running, None).unwrap();
        save_checked(
            &doc,
            Format::Text,
            &job.snapshot.destination,
            &Control::default(),
            |hash| {
                profile
                    .mark(job.id, Status::Publishing, Some(hash))
                    .unwrap();
                if phase == "before" {
                    process::exit(CODE);
                }
                Ok(())
            },
        )
        .unwrap();
        process::exit(CODE);
    }
    let (_, module) = module_path!().split_once("::").unwrap();
    let test_name =
        format!("{module}::abrupt_exit_at_publication_boundary_recovers_without_storing_document");
    for (phase, expected) in [("before", Status::Interrupted), ("after", Status::Done)] {
        let dir = tempdir().unwrap();
        let s = snapshot(dir.path(), "export.txt");
        fs::write(&s.source, CONTENT).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .current_dir(dir.path())
            .args(["--exact", &test_name])
            .env(CHILD, phase)
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(CODE), "{child:?}");
        let (profile, _, jobs) = Profile::open(dir.path()).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].status, expected);
        assert_eq!(fs::read_to_string(&s.source).unwrap(), CONTENT);
        assert_eq!(
            s.destination.try_exists().unwrap(),
            expected == Status::Done
        );
        if expected == Status::Done {
            assert_eq!(fs::read_to_string(&s.destination).unwrap(), CONTENT);
        }
        drop(profile);
        let bytes = fs::read(dir.path().join("profile.sqlite3")).unwrap();
        assert!(
            !bytes
                .windows(CONTENT.len())
                .any(|w| w == CONTENT.as_bytes())
        );
    }
}
#[test]
fn effort_survives_restart_for_saved_translator_jobs_and_pending_recipes() {
    let root = tempdir().unwrap();
    let (db, mut prefs, _) = Profile::open(root.path()).unwrap();
    prefs.codex.model = "fixture".into();
    prefs.codex.effort = Effort::Xhigh;
    db.apply(&prefs).unwrap();
    let mut source = snapshot(root.path(), "one.txt");
    source.translation = Some(prefs.codex.clone());
    let first = db.enqueue(source).unwrap();
    let mut recipe = Recipe {
        conversion: None,
        speech: None,
        track: None,
        translation: Some(prefs.codex.clone()),
        instruction_revision: None,
        language: "Русский",
        target: "Английский",
        format: Format::Text,
        transcript: None,
        translated: None,
    };
    let next = db
        .enqueue_download(
            root.path().join("two.txt"),
            "test".into(),
            Some(Arc::new(recipe.clone())),
        )
        .unwrap();
    recipe.translation.as_mut().unwrap().style = STYLES[3];
    recipe.instruction_revision = Some([4; 32]);
    let third = db
        .enqueue_download(
            root.path().join("three.txt"),
            "test".into(),
            Some(Arc::new(recipe.clone())),
        )
        .unwrap();
    prefs.codex.effort = Effort::Low;
    db.apply(&prefs).unwrap();
    drop(db);
    let saved = Profile::saved_preferences(root.path()).unwrap();
    assert_eq!(saved.codex.effort, Effort::Low);
    let (_, current, jobs) = Profile::open(root.path()).unwrap();
    assert_eq!(current.codex, saved.codex);
    let job = |id| jobs.iter().find(|j| j.id == id).unwrap();
    assert_eq!(
        job(first.id).snapshot.translation.as_ref().unwrap().effort,
        Effort::Xhigh
    );
    assert_eq!(job(next.id).next, next.next);
    assert_eq!(job(third.id).next.as_deref(), Some(&recipe));
}

#[test]
fn alpha_four_upgrade_preserves_translation_and_pending_work() {
    let db = Connection::open_in_memory().unwrap();
    for sql in [JOBS, PREFS, TRANSLATION] {
        db.execute_batch(sql).unwrap();
    }
    assert_eq!(version(&db), 3);
    db.execute_batch("UPDATE preferences SET model='test-model', shared=0;
        INSERT INTO jobs(source,destination,fingerprint,format,charset,language,target,model,style,shared)
        VALUES('test.txt','test.ru.txt',zeroblob(32),'txt','UTF-8','Английский','Русский','test-model',0,0);").unwrap();
    let (db, prefs, jobs) = Profile::initialize(db, None).unwrap();
    assert_eq!(version(&db.connection().unwrap()), 12);
    assert_eq!(prefs.codex.model, "test-model");
    assert!(!prefs.codex.shared);
    assert_eq!(prefs.speech, Settings::default());
    assert_eq!(jobs[0].status, Status::Interrupted);
    assert_eq!(jobs[0].snapshot.translation.as_ref(), Some(&prefs.codex));
    assert!(jobs[0].snapshot.speech.is_none());
}
#[test]
fn alpha_five_migration_preserves_speech_and_defaults_to_public() {
    let db = Connection::open_in_memory().unwrap();
    for sql in [JOBS, PREFS, TRANSLATION, SPEECH] {
        db.execute_batch(sql).unwrap();
    }
    db.execute(
        "UPDATE preferences SET speech=?",
        [encode_speech(Settings {
            engine: "CUDA",
            ..Default::default()
        })
        .unwrap()],
    )
    .unwrap();
    let (db, prefs, _) = Profile::initialize(db, None).unwrap();
    assert_eq!(version(&db.connection().unwrap()), 12);
    assert_eq!(prefs.access, Default::default());
    assert_eq!(prefs.speech.engine, "CUDA");
}
#[test]
fn alpha_six_preserves_access_and_old_downloads_without_adding_steps() {
    let db = Connection::open_in_memory().unwrap();
    for sql in [JOBS, PREFS, TRANSLATION, SPEECH] {
        db.execute_batch(sql).unwrap();
    }
    db.execute_batch("ALTER TABLE jobs ADD COLUMN download TEXT;
        ALTER TABLE preferences ADD COLUMN browser TEXT NOT NULL DEFAULT 'Edge';
        ALTER TABLE preferences ADD COLUMN access TEXT NOT NULL DEFAULT 'Браузер';
        INSERT INTO jobs(source,destination,fingerprint,format,charset,language,target,download) VALUES('a.mp4','a.mp4',zeroblob(32),'txt','UTF-8','Английский','Русский','MP4');
        PRAGMA user_version=5;").unwrap();
    let (db, p, jobs) = Profile::initialize(db, None).unwrap();
    assert_eq!(version(&db.connection().unwrap()), 12);
    assert_eq!(p.access.browser, "Edge");
    assert_eq!(p.access.mode, "Браузер");
    assert_eq!(p.conversion, Default::default());
    assert!(jobs[0].next.is_none() && jobs[0].parent.is_none());
    assert_eq!(jobs[0].download.as_deref(), Some("MP4"));
}
#[test]
fn upgrade_download_policy_once_without_resetting_custom_settings() {
    use crate::convert::Settings as C;
    for old in [
        C::lossless(),
        C {
            container: "MKV",
            ..C::lossless()
        },
        C {
            audio: "Максимальное качество",
            ..C::lossless()
        },
    ] {
        let dir = tempdir().unwrap();
        let (db, mut prefs, _) = Profile::open(dir.path()).unwrap();
        assert!(prefs.conversion.editing_mp4());
        prefs.conversion = old;
        db.apply(&prefs).unwrap();
        db.db
            .lock()
            .unwrap()
            .execute("DROP TABLE download_defaults", [])
            .unwrap();
        drop(db);
        let (db, after, _) = Profile::open(dir.path()).unwrap();
        assert_eq!(
            after.conversion,
            if old == C::lossless() {
                C::default()
            } else {
                old
            }
        );
        db.apply(&prefs).unwrap();
        drop(db);
        assert_eq!(Profile::open(dir.path()).unwrap().1.conversion, old);
    }
}
#[test]
fn conversion_settings_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut p, _) = Profile::open(dir.path()).unwrap();
    p.conversion = crate::convert::Settings {
        container: "MKV",
        mode: "По необходимости",
        fallback: "Перекодировать MP4",
        audio: "AAC",
    };
    db.apply(&p).unwrap();
    drop(db);
    assert_eq!(Profile::open(dir.path()).unwrap().1, p);
}
fn alpha_seven_database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    for sql in [JOBS, PREFS, TRANSLATION, SPEECH] {
        db.execute_batch(sql).unwrap();
    }
    db.execute_batch(
        "ALTER TABLE jobs ADD COLUMN download TEXT;
        ALTER TABLE preferences ADD COLUMN browser TEXT NOT NULL DEFAULT 'Chrome';
        ALTER TABLE preferences ADD COLUMN access TEXT NOT NULL DEFAULT 'Без cookies';
        ALTER TABLE preferences ADD COLUMN conversion TEXT;
        ALTER TABLE jobs ADD COLUMN parent INTEGER;
        ALTER TABLE jobs ADD COLUMN follow TEXT;
        UPDATE preferences SET model='codex-old',shared=0;
        PRAGMA user_version=6;",
    )
    .unwrap();
    db
}
#[test]
fn alpha_seven_chain_keeps_its_original_provider() {
    let db = alpha_seven_database();
    let old = serde_json::json!([
        null,
        null,
        null,
        ["codex-old", "Точный", false],
        "Английский",
        "Русский",
        "srt",
        null,
        null
    ])
    .to_string();
    db.execute("INSERT INTO jobs(source,destination,fingerprint,format,charset,language,target,model,style,shared,follow)
        VALUES('old.srt','new.srt',zeroblob(32),'srt','UTF-8','Английский','Русский','codex-old',0,0,?)",[old]).unwrap();
    let (db, p, jobs) = Profile::initialize(db, None).unwrap();
    assert_eq!(version(&db.connection().unwrap()), 12);
    assert!(p.selected == Choice::Codex && !p.codex.shared);
    assert_eq!(jobs[0].snapshot.translation.as_ref(), Some(p.translator()));
    let next = jobs[0].next.as_ref().unwrap();
    assert_eq!(next.translation.as_ref(), Some(&p.codex));
    let mut api = (**next).clone();
    let mut config = Config::api();
    config.provider = crate::provider::Provider::Api(Service::OpenAi, "b".repeat(64));
    api.translation = Some(config);
    assert_eq!(flow::decode(flow::encode(&api).unwrap()).unwrap(), api);
    let invalid = flow::encode(&api).unwrap().replace("openai:", "unknown:");
    assert!(flow::decode(invalid).is_err());
}
#[test]
fn alpha_eight_preserves_selected_openai_and_rejects_mixed_service_tags() {
    let db = alpha_seven_database();
    db.execute_batch(
        "ALTER TABLE preferences ADD COLUMN use_api INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE preferences ADD COLUMN api TEXT;
        ALTER TABLE jobs ADD COLUMN provider TEXT NOT NULL DEFAULT 'codex';
        PRAGMA user_version=7;",
    )
    .unwrap();
    let id = "c".repeat(64);
    let raw = serde_json::json!(["gpt-4o", STYLES[2], format!("openai:{id}")]).to_string();
    db.execute("UPDATE preferences SET use_api=1,api=?", [raw])
        .unwrap();
    let (db, mut p, _) = Profile::initialize(db, None).unwrap();
    assert_eq!(p.selected, Choice::Api(Service::OpenAi));
    assert_eq!(
        p.translator().provider,
        crate::provider::Provider::Api(Service::OpenAi, id)
    );
    assert_eq!(p.translator().model, "gpt-4o");
    assert_eq!(p.translator().style, STYLES[2]);
    assert_eq!(p.codex.model, "codex-old");
    assert_eq!(p.apis[1..], Preferences::default().apis[1..]);
    db.apply(&p).unwrap();
    p.apis.swap(1, 2);
    assert!(db.apply(&p).is_err());
    assert!(flow::api_configs(None, Some("[]".into())).is_err());
}
#[test]
fn alpha_nine_catalogs_survive_switching_to_offline_and_back() {
    let dir = tempdir().unwrap();
    let (profile, mut prefs, _) = Profile::open(dir.path()).unwrap();
    prefs.selected = Choice::Api(Service::Polza);
    prefs.codex.model = "codex-fixture".to_owned();
    prefs.apis[Service::Polza as usize].model = "vendor/future-family:free".to_owned();
    profile.apply(&prefs).unwrap();
    // Alpha 9 has the same columns, but does not know the local provider tag.
    profile
        .connection()
        .unwrap()
        .execute_batch("PRAGMA user_version=8;")
        .unwrap();
    drop(profile);
    let (db, mut next, _) = Profile::open(dir.path()).unwrap();
    assert_eq!(version(&db.connection().unwrap()), 12);
    assert_eq!(next, prefs);
    next.selected = Choice::Local(Local::Argos);
    db.apply(&next).unwrap();
    drop(db);
    let (_, mut loaded, _) = Profile::open(dir.path()).unwrap();
    assert!(loaded.translator().local());
    loaded.selected = prefs.selected;
    assert_eq!(loaded, prefs);
}
#[test]
fn alpha_ten_argos_profile_can_switch_to_nllb_and_reopen() {
    let dir = tempdir().unwrap();
    let (db, mut prefs, _) = Profile::open(dir.path()).unwrap();
    prefs.selected = Choice::Local(Local::Argos);
    db.apply(&prefs).unwrap();
    db.connection()
        .unwrap()
        .execute_batch("PRAGMA user_version=9;")
        .unwrap();
    drop(db);
    let (db, mut loaded, _) = Profile::open(dir.path()).unwrap();
    assert_eq!(version(&db.connection().unwrap()), 12);
    assert_eq!(loaded, prefs);
    loaded.selected = Choice::Local(Local::Nllb);
    assert!(!prefs.translator().same_access(loaded.translator()));
    db.apply(&loaded).unwrap();
    drop(db);
    let (_, restored, _) = Profile::open(dir.path()).unwrap();
    assert_eq!(restored, loaded);
    assert_eq!(restored.translator().engine(), Some(Local::Nllb));
}
#[test]
fn alpha_thirteen_four_accounts_survive_qwen_upgrade() {
    let dir = tempdir().unwrap();
    let (db, mut prefs, _) = Profile::open(dir.path()).unwrap();
    prefs.selected = Choice::Api(Service::DeepSeek);
    prefs.apis[3].model = "deepseek-flash".into();
    prefs.apis[3].provider = crate::provider::Provider::Api(Service::DeepSeek, "a".repeat(64));
    prefs.apis[3].style = STYLES[2];
    db.apply(&prefs).unwrap();
    db.connection().unwrap().execute_batch("UPDATE preferences SET providers=json_remove(providers,'$[4]'); PRAGMA user_version=11;").unwrap();
    drop(db);
    let (db, after, _) = Profile::open(dir.path()).unwrap();
    assert_eq!(version(&db.connection().unwrap()), 12);
    assert_eq!(prefs, after);
    assert_eq!(after.apis[4], Config::for_service(Service::Qwen));
}

#[test]
fn alpha_eleven_preserves_nllb_and_gemma_variants_are_distinct() {
    let dir = tempdir().unwrap();
    let (db, mut prefs, _) = Profile::open(dir.path()).unwrap();
    prefs.selected = Choice::Local(Local::Nllb);
    db.apply(&prefs).unwrap();
    db.connection()
        .unwrap()
        .execute_batch("PRAGMA user_version=10;")
        .unwrap();
    drop(db);
    let (db, mut loaded, _) = Profile::open(dir.path()).unwrap();
    assert_eq!(version(&db.connection().unwrap()), 12);
    assert_eq!(loaded, prefs);
    drop(db);
    for kind in [Local::GemmaE4b, Local::Gemma26b] {
        let (db, _, _) = Profile::open(dir.path()).unwrap();
        loaded.selected = Choice::Local(kind);
        db.apply(&loaded).unwrap();
        drop(db);
        let (_, restored, _) = Profile::open(dir.path()).unwrap();
        assert_eq!(restored, loaded);
        for style in STYLES {
            let mut cfg = kind.config().clone();
            cfg.style = style;
            assert!(style_id(&cfg).is_ok());
            cfg.shared = true;
            assert!(style_id(&cfg).is_err());
        }
    }
    let mut wrong = Local::GemmaE4b.config().clone();
    wrong.model = Local::Gemma26b.model().to_owned();
    assert!(style_id(&wrong).is_err());
    assert!(!wrong.same_access(Local::Gemma26b.config()));
    let mut fixed = Local::Argos.config().clone();
    fixed.style = STYLES[3];
    assert!(style_id(&fixed).is_err());
}
