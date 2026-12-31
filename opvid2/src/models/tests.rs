use super::*;
#[cfg(feature = "desktop")]
use crate::{
    Format,
    profile::{Job, Snapshot, Status},
};
#[cfg(feature = "desktop")]
use iced::futures::{StreamExt, executor::block_on};
#[cfg(feature = "desktop")]
use iced_runtime::{Action, task::into_stream};
use std::{fs, path::Path};
use tempfile::tempdir;

#[cfg(feature = "desktop")]
fn app_at(path: &Path) -> App {
    let mut app = App {
        viewport: iced::Size::new(1520., 3000.),
        ..App::default()
    };
    app.session.models.sandbox = Some(path.to_owned());
    let _ = app.update(Message::Models(Event::Open(true)));
    app
}

#[cfg(feature = "desktop")]
fn drive(app: &mut App, event: Event, pause: bool) {
    let task = app.update(Message::Models(event));
    let Some(mut stream) = into_stream(task) else {
        return;
    };
    while let Some(item) = block_on(stream.next()) {
        if let Action::Output(msg) = item {
            let stop = pause
                && matches!(&msg,Message::Models(Event::Progress(_,p)) if p.phase==Phase::Download && p.total>1_000_000 && p.done>0);
            let _ = app.update(msg);
            if stop {
                let _ = app.update(Message::Models(Event::Cancel));
            }
        }
    }
    assert!(!app.session.models.busy());
}
#[cfg(feature = "desktop")]
fn button(app: &App, id: Id, label: &str) -> Event {
    let messages = crate::desktop::tests::Screen::default().press_in(app, id.label(), label);
    match messages.as_slice() {
        [Message::Models(e)] => e.clone(),
        _ => panic!("{messages:?}"),
    }
}

#[cfg(feature = "desktop")]
#[test]
fn controls_match_files_and_confirmation_expires_when_switching_tabs() {
    let dir = tempdir().unwrap();
    let name = dir.path().join("ggml-base.bin.part");
    fs::write(&name, b"prefix").unwrap();
    let mut app = app_at(dir.path());
    assert!(matches!(
        button(&app, Id::Small, "Установить"),
        Event::Start(Id::Small, Operation::Install)
    ));
    assert!(matches!(
        button(&app, Id::Base, "Продолжить"),
        Event::Start(Id::Base, Operation::Install)
    ));
    assert!(app.session.models.add_vad(Id::Base));
    drive(&mut app, Event::Start(Id::Base, Operation::Remove), false);
    assert!(name.exists());
    let ask = button(&app, Id::Base, "Удалить");
    assert!(matches!(ask, Event::Ask(Id::Base)));
    drive(&mut app, ask, false);
    drive(&mut app, Event::Open(false), false);
    assert_eq!(app.session.models.confirm, None);
    drive(&mut app, Event::Open(true), false);
    drive(&mut app, Event::Ask(Id::Base), false);
    let remove = button(&app, Id::Base, "Удалить");
    assert!(matches!(remove, Event::Start(Id::Base, Operation::Remove)));
    drive(&mut app, remove, false);
    assert!(!name.exists());
}

#[cfg(feature = "desktop")]
#[test]
fn queued_models_next_steps_and_shared_vad_are_protected() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ggml-small.bin");
    fs::write(&path, b"fixture").unwrap();
    let mut app = app_at(dir.path());
    drive(&mut app, Event::Ask(Id::Small), false);
    let recipe = crate::flow::Recipe {
        conversion: None,
        speech: Some(Default::default()),
        track: None,
        translation: Some(Local::Gemma26b.config().clone()),
        instruction_revision: None,
        language: "Английский",
        target: "Русский",
        format: Format::Srt,
        transcript: None,
        translated: None,
    };
    app.session.engine.jobs.push(Job {
        id: 1,
        parent: None,
        download: None,
        next: Some(Arc::new(recipe)),
        created: String::new(),
        snapshot: Snapshot {
            speech: None,
            translation: None,
            source: "in".into(),
            destination: "out".into(),
            fingerprint: [0; 32],
            format: Format::Srt,
            charset: "UTF-8",
            language: "Английский",
            target: "Русский",
        },
        status: Status::Queued,
    });
    for id in [Id::Small, Id::MoE, Id::Silero] {
        assert!(app.model_in_use(id));
    }
    for id in [Id::Base, Id::E4b] {
        assert!(!app.model_in_use(id));
    }
    drive(&mut app, Event::Start(Id::Small, Operation::Remove), false);
    assert_eq!(fs::read(path).unwrap(), b"fixture");
    app.session.engine.jobs[0].status = Status::Done;
    assert!(!app.model_in_use(Id::MoE));
}

#[cfg(feature = "desktop")]
#[test]
fn cancel_and_close_preserve_inflight_operation_until_worker_finishes() {
    let dir = tempdir().unwrap();
    let mut app = app_at(dir.path());
    let token = Arc::new(Control::default());
    app.session.models.active = Some(Active {
        id: Id::Small,
        op: Operation::Install,
        token: token.clone(),
        progress: None,
    });
    let _ = app.update(Message::Work(crate::work::Event::Help));
    let _ = app.update(Message::Models(Event::Finished(
        Arc::new(Control::default()),
        Ok(()),
    )));
    assert!(app.session.models.busy());
    let _ = app.update(Message::Close(iced::window::Id::unique()));
    assert!(token.cancelled() && app.close_after_write.is_some());
    let _ = app.update(Message::Models(Event::Finished(token, Err("stopped"))));
    assert!(!app.session.models.busy() && app.close_after_write.is_none());
}

#[test]
fn removing_whisper_preserves_the_shared_voice_detector() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let model = root.join(Id::Base.assets()[0].file.path);
    let vad = root.join(Id::Silero.assets()[0].file.path);
    fs::write(&model, b"incomplete").unwrap();
    fs::write(&vad, b"shared").unwrap();
    let remove =
        |token: &Control| Id::Base.run_in(root, Operation::Remove, true, token, &mut |_| {});
    let cancelled = Control::default();
    cancelled.cancel();
    assert!(remove(&cancelled).is_err());
    assert!(model.is_file());
    remove(&Control::default()).unwrap();
    assert!(!model.exists());
    assert_eq!(fs::read(vad).unwrap(), b"shared");
}

#[test]
fn checksum_failure_does_not_publish_or_overwrite_any_model() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let assets = Id::Silero.assets();
    let installed = root.join(assets[0].file.path);
    let part = root.join(format!("{}.part", assets[0].file.path));
    let other = root.join("notes.txt");
    fs::write(&other, b"unrelated").unwrap();
    fs::write(&part, vec![0; assets[0].file.size as usize]).unwrap();
    let run = |op| storage::run(root, assets, op, &Control::default(), &mut |_| {});
    assert!(run(Operation::Install).is_err());
    assert!(!installed.exists() && part.exists());
    fs::write(&installed, b"original").unwrap();
    assert!(run(Operation::Install).is_err());
    assert_eq!(fs::read(&installed).unwrap(), b"original");
    run(Operation::Remove).unwrap();
    assert_eq!(fs::read(other).unwrap(), b"unrelated");
    assert!(!part.exists() && !installed.exists());
}

#[test]
fn partial_files_cannot_write_through_hard_links() {
    let dir = tempdir().unwrap();
    let other = dir.path().join("unrelated");
    fs::write(&other, b"data").unwrap();
    let assets = Id::Base.assets();
    fs::hard_link(&other, dir.path().join("ggml-base.bin.part")).unwrap();
    let err = storage::run(
        dir.path(),
        assets,
        Operation::Install,
        &Control::default(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(err.contains("Ссылка"));
    assert_eq!(fs::read(other).unwrap(), b"data");
}

#[test]
fn whisper_selection_storage_and_setup_script_use_the_same_manifest() {
    let setup = include_str!("../../scripts/setup-speech.ps1");
    let mut names = std::collections::HashSet::new();
    for (key, id) in speech::WHISPER {
        assert!(names.insert(key));
        assert!(ALL.contains(&id) && id.whisper());
        assert_eq!(speech::model_id(key), Some(id));
        assert!(speech::model_summary(id).is_some());
        assert_eq!(id.assets().len(), 1);
        let asset = &id.assets()[0];
        assert_eq!(asset.file.path, format!("ggml-{key}.bin"));
        assert!(asset.url.ends_with(asset.file.path));
        assert!(setup.contains(&format!("'{key}'='{}'", asset.file.sha)));
        let selection = speech::Settings {
            model: key,
            ..Default::default()
        };
        for other in ALL {
            assert_eq!(
                other.uses_speech(selection),
                other == id || other == Id::Silero
            );
        }
    }
    assert_eq!(names.len(), speech::WHISPER.len());
    assert_eq!(speech::MODELS.len(), names.len() + 2);
    assert!(speech::model_id("distil-large-v3").is_none());
    assert!(speech::model_id("../large-v3").is_none());
}

#[test]
fn manifest_has_only_relative_unique_paths_and_pinned_digests() {
    let mut names = std::collections::HashSet::new();
    for assets in ALL
        .into_iter()
        .map(Id::assets)
        .chain([engines::CT2, engines::LLAMA])
    {
        for asset in assets {
            assert!(asset.url.starts_with("https://") && !asset.url.contains("/main/"));
            for file in std::iter::once(&asset.file).chain(asset.members) {
                assert!(
                    file.size > 0
                        && file.sha.len() == 64
                        && file.sha.bytes().all(|b| b.is_ascii_hexdigit())
                );
                assert!(
                    Path::new(file.path)
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)))
                );
                assert!(names.insert(file.path));
            }
        }
    }
}

#[cfg(feature = "desktop")]
#[test]
fn installing_local_translation_needs_its_own_confirmation() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("ct2-bridge.exe"), "fixture").unwrap();
    let mut app = app_at(dir.path());
    drive(&mut app, Event::Open(false), false);
    for id in [Id::Argos, Id::MoE, Id::E4b] {
        let _ = app.update(Message::Models(Event::Start(id, Operation::Install)));
        assert!(!app.session.models.busy());
        let _ = app.update(Message::Models(Event::AskInstall(id)));
        assert_eq!(app.session.models.confirm_install, Some(id));
        assert_eq!(app.session.models.confirm, None);
        drive(&mut app, Event::Dismiss, false);
        assert_eq!(app.session.models.confirm_install, None);
    }
    drive(&mut app, Event::AskInstall(Id::Argos), false);
    drive(&mut app, Event::Open(true), false);
    assert_eq!(app.session.models.confirm_install, None);
}

#[test]
fn uninstaller_knows_every_optional_translation_runtime_file() {
    let script = include_str!("../../installer/uninstall.iss");
    let cleanup = script
        .split("procedure CleanTranslationEngines")
        .nth(1)
        .unwrap();
    for archive in engines::CT2.iter().chain(engines::LLAMA) {
        assert!(cleanup.contains(&format!("{}.part", archive.file.path)));
        for member in archive.members {
            assert!(cleanup.contains(member.path), "{}", member.path);
        }
    }
}

#[test]
fn interrupted_runtime_counts_towards_only_its_own_install() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let inspect = || storage::inspect_model(Id::Argos, root);
    assert!(
        inspect().is_err(),
        "The application provides the native bridge."
    );
    fs::write(root.join("ct2-bridge.exe"), b"bridge").unwrap();
    let missing = inspect().unwrap();
    assert!(!missing.present && !missing.complete);
    assert_eq!(missing.remaining, 371_206_589);
    assert_eq!(missing.engine_remaining, 19_220_784);
    assert_eq!(missing.need, missing.total + missing.remaining);
    let part = root.join(format!("{}.part", engines::WHEEL));
    fs::write(&part, b"abc").unwrap();
    let paused = inspect().unwrap();
    assert!(paused.present && !paused.complete);
    assert_eq!(paused.remaining + 3, missing.remaining);
    assert_eq!(paused.engine_remaining + 3, missing.engine_remaining);
    let cancelled = Control::default();
    cancelled.cancel();
    assert!(
        Id::Argos
            .run_in(root, Operation::Install, false, &cancelled, &mut |_| {})
            .is_err()
    );
    assert_eq!(fs::read(&part).unwrap(), b"abc");
    Id::Argos
        .run_in(
            root,
            Operation::Remove,
            false,
            &Control::default(),
            &mut |_| {},
        )
        .unwrap();
    assert!(!part.exists());
    assert_eq!(fs::read(root.join("ct2-bridge.exe")).unwrap(), b"bridge");
}

#[test]
fn gemma_keeps_runtime_until_last_model_or_paused_download_is_removed() {
    let dir = tempdir().unwrap();
    let models = dir.path().join("models");
    let runtime = dir.path().join("b13810");
    fs::create_dir(&models).unwrap();
    fs::create_dir(&runtime).unwrap();
    let unknown = runtime.join("example.txt");
    let engine = runtime.join("llama-server.exe");
    let active = models.join(Id::E4b.assets()[0].file.path);
    let paused = models.join(format!("{}.part", Id::MoE.assets()[0].file.path));
    let info = storage::inspect_model(Id::E4b, &models).unwrap();
    assert_eq!(info.engine_remaining, 784_519_904);
    assert_eq!(info.remaining, info.engine_remaining + 4_590_807_392);
    for f in [&unknown, &active, &paused, &engine] {
        fs::write(f, "fixture").unwrap();
    }
    let remove = |id: Id| {
        id.run_in(
            &models,
            Operation::Remove,
            false,
            &Control::default(),
            &mut |_| {},
        )
        .unwrap()
    };
    remove(Id::E4b);
    assert!(!active.exists() && engine.exists() && paused.exists());
    remove(Id::MoE);
    assert!(!engine.exists() && !paused.exists());
    assert_eq!(fs::read(unknown).unwrap(), b"fixture");
}

#[test]
#[ignore = "Проверка двух официальных ZIP llama.cpp из target/qa12 без загрузки весов"]
fn offline_gemma_with_runtime() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("models");
    let runtime = dir.path().join("b13810");
    fs::create_dir(&runtime).unwrap();
    fs::create_dir(&root).unwrap();
    let qa = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/qa12");
    for asset in engines::LLAMA {
        fs::copy(
            qa.join(asset.file.path),
            runtime.join(format!("{}.part", asset.file.path)),
        )
        .unwrap();
    }
    let assets = [catalog::Asset {
        url: "https://example.invalid",
        file: catalog::file(
            "fixture.gguf",
            3,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        members: &[],
    }];
    fs::write(root.join("fixture.gguf.part"), b"abc").unwrap();
    let run = |op| {
        storage::run_model(
            Id::E4b,
            &root,
            &assets,
            op,
            &Control::default(),
            &mut |_| {},
        )
        .unwrap()
    };
    run(Operation::Install);
    assert!(storage::inspect(&runtime, engines::LLAMA).unwrap().complete);
    assert!(runtime.join("llama-server.exe").is_file());
    assert!(!runtime.join("ggml-rpc.dll").exists());
    assert!(!runtime.join("llama-cli.exe").exists());
    assert_eq!(fs::read(root.join("fixture.gguf")).unwrap(), b"abc");
    run(Operation::Remove);
    assert!(!storage::inspect(&runtime, engines::LLAMA).unwrap().present);
}

#[test]
#[ignore = "Нужны два пакета Argos в target/qa10/argos и официальный target/ctranslate2-4.8.1.whl"]
fn offline_argos_with_runtime() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let qa = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    let bridge = root.join("ct2-bridge.exe");
    fs::write(&bridge, "fixture").unwrap();
    for asset in engines::CT2.iter().chain(Id::Argos.assets()) {
        let folder = if asset.file.path == engines::WHEEL {
            qa.clone()
        } else {
            qa.join("qa10/argos")
        };
        fs::copy(
            folder.join(asset.file.path),
            root.join(format!("{}.part", asset.file.path)),
        )
        .unwrap();
    }
    for op in [Operation::Install, Operation::Verify] {
        let mut previous = 0;
        let mut total = 0;
        Id::Argos
            .run_in(root, op, false, &Control::default(), &mut |p| {
                assert!(p.done >= previous && p.done <= p.total);
                assert!(total == 0 || total == p.total);
                previous = p.done;
                total = p.total;
            })
            .unwrap();
        assert_eq!(previous, total);
        assert!(total > 0);
        assert!(storage::inspect_model(Id::Argos, root).unwrap().complete);
        assert!(root.join("ctranslate2.dll").exists());
        assert!(root.join("libiomp5md.dll").exists());
        assert!(!root.join("cudnn64_9.dll").exists());
        assert!(!root.join("ctranslate2").exists());
    }
    Id::Argos
        .run_in(
            root,
            Operation::Remove,
            false,
            &Control::default(),
            &mut |_| {},
        )
        .unwrap();
    assert!(!storage::inspect_model(Id::Argos, root).unwrap().present);
    assert!(bridge.exists());
}

#[test]
#[ignore = "Нужны архивы Alpha 10. Распаковка только во временном каталоге"]
fn native_manager_argos() {
    let dir = tempdir().unwrap();
    let assets = Id::Argos.assets();
    let bundled = crate::speech::app_dir().join("qa-argos");
    let art = if bundled.is_dir() {
        bundled
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target/qa10/argos")
    };
    let mut expected = 0;
    for asset in assets {
        expected += asset.members.iter().map(|s| s.size).sum::<u64>();
        fs::copy(
            art.join(asset.file.path),
            dir.path().join(format!("{}.part", asset.file.path)),
        )
        .unwrap();
    }
    let info = storage::inspect(dir.path(), assets).unwrap();
    assert_eq!((info.remaining, info.need), (0, expected));
    let run = |op| storage::run(dir.path(), assets, op, &Control::default(), &mut |_| {}).unwrap();
    run(Operation::Install);
    run(Operation::Verify);
    assert!(storage::inspect(dir.path(), assets).unwrap().complete);
    assert!(!dir.path().join("translate-en_ru-1_9/stanza").exists());
    run(Operation::Remove);
    assert!(!storage::inspect(dir.path(), assets).unwrap().present);
}

#[cfg(feature = "desktop")]
#[test]
#[ignore = "Реальная загрузка Whisper Base и Silero через интерфейс в изолированную папку"]
fn live_manager_base() {
    let dir = tempdir().unwrap();
    let mut app = app_at(dir.path());
    let install = button(&app, Id::Base, "Установить");
    assert!(matches!(
        install,
        Event::Start(Id::Base, Operation::Install)
    ));
    drive(&mut app, install, true);
    let part = dir.path().join("ggml-base.bin.part");
    let saved = part.metadata().map(|m| m.len()).unwrap_or(0);
    eprintln!("Сохранено {saved} байт. {:?}", app.session.models.notice);
    assert!(saved > 0 && !dir.path().join("ggml-base.bin").exists());
    drop(app);
    let mut app = app_at(dir.path());
    let resume = button(&app, Id::Base, "Продолжить");
    drive(&mut app, resume, false);
    eprintln!("После продолжения {:?}", app.session.models.notice);
    assert!(app.session.models.notice.unwrap().1.is_ok());
    for id in [Id::Base, Id::Silero] {
        assert!(storage::inspect(dir.path(), id.assets()).unwrap().complete);
        drive(&mut app, Event::Start(id, Operation::Verify), false);
        assert!(app.session.models.notice.unwrap().1.is_ok());
    }
    drive(&mut app, Event::Ask(Id::Base), false);
    drive(&mut app, Event::Start(Id::Base, Operation::Remove), false);
    assert!(!dir.path().join("ggml-base.bin").exists());
    assert!(dir.path().join("ggml-silero-v6.2.0.bin").exists());
}
#[test]
fn same_size_corruption_is_blocked_until_verified_again() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let file = root.join("tiny");
    let assets = [catalog::Asset {
        url: "https://example.invalid",
        file: catalog::FileSpec {
            path: "tiny",
            size: 3,
            sha: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        },
        members: &[],
    }];
    let check = || {
        storage::run(
            root,
            &assets,
            Operation::Verify,
            &Control::default(),
            &mut |_| {},
        )
    };
    fs::write(&file, "bad").unwrap();
    assert!(check().is_err());
    assert_eq!(fs::read(&file).unwrap(), b"bad");
    let info = storage::inspect(root, &assets).unwrap();
    assert!(info.failed && !info.complete);
    fs::write(&file, "abc").unwrap();
    check().unwrap();
    assert!(storage::inspect(root, &assets).unwrap().complete);
}

#[cfg(feature = "desktop")]
#[test]
#[ignore = "Проверка с настоящим Silero VAD во временной папке без сети"]
fn native_manager_silero() {
    let root = tempdir().unwrap();
    let spec = Id::Silero.assets()[0].file;
    let input = crate::speech::app_dir()
        .join("speech/models")
        .join(spec.path);
    fs::copy(input, root.path().join(format!("{}.part", spec.path))).unwrap();
    let mut app = app_at(root.path());
    let resume = button(&app, Id::Silero, "Продолжить");
    assert!(matches!(
        resume,
        Event::Start(Id::Silero, Operation::Install)
    ));
    drive(&mut app, resume, false);
    assert!(app.session.models.notice.unwrap().1.is_ok());
    assert!(root.path().join(spec.path).is_file());
    let verify = button(&app, Id::Silero, "Проверить");
    assert!(matches!(
        verify,
        Event::Start(Id::Silero, Operation::Verify)
    ));
    drive(&mut app, verify, false);
    assert!(app.session.models.notice.unwrap().1.is_ok());
    let ask = button(&app, Id::Silero, "Удалить");
    drive(&mut app, ask, false);
    let remove = button(&app, Id::Silero, "Удалить");
    drive(&mut app, remove, false);
    assert!(!root.path().join(spec.path).exists());
}
