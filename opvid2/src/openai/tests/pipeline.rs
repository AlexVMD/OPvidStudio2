//! Exercise the app's real event handlers, storage, network client, queue and export.
//! No platform credentials or remote endpoints participate.
use super::*;
use crate::{
    Action, App, Message, Page, account,
    api::{Confirm, Event as E},
    codex,
    desktop::tests::{Screen, open, run as send},
    profile::{Choice, Status},
    provider::{Provider, STYLES},
    work::{Dialog, Event as Work, Stage, State},
};
use iced::futures::{StreamExt, executor::block_on};
use iced_runtime::{Action as Output, task::into_stream};
use std::{fs, path::PathBuf};

fn page(app: &mut App, p: Page) {
    send(app, Message::Session(Action::Page(p)));
}
fn api(app: &mut App, e: E) {
    send(app, Message::Api(e));
}
fn work(app: &mut App, e: Work) {
    send(app, Message::Work(e));
}
fn input(app: &mut App, s: &str) {
    api(app, E::Input(Secret::new(s.to_owned())));
}
fn mock_one(root: &Path, code: u16, data: Value) -> JoinHandle<(String, Value)> {
    let (client, worker) = response(code, data);
    ENDPOINTS
        .lock()
        .unwrap()
        .insert(root.into(), client.port.unwrap());
    worker
}
fn answer(root: &Path, text: &str) -> JoinHandle<(String, Value)> {
    let content = json!({"items":[{"id":1,"text":text}]}).to_string();
    mock_one(
        root,
        200,
        json!({"choices":[{"message":{"content":content},"finish_reason":"stop"}]}),
    )
}
/// A translation asks for the title first, then sends the document.
fn named(root: &Path, title: &str, content: String) -> JoinHandle<(String, Value)> {
    let chat = |content: String| json!({"choices":[{"message":{"content":content},"finish_reason":"stop"}]});
    let title = chat(json!({"items":[{"id":1,"text":title}]}).to_string());
    let content = chat(content);
    let bind = || TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let (first, second) = (bind(), bind());
    let port = first.local_addr().unwrap().port();
    ENDPOINTS.lock().unwrap().insert(root.into(), port);
    let root = root.to_owned();
    thread::spawn(move || {
        // An address is given out once, the second one follows the first request.
        let (_, asked) = serve(first, |socket| {
            let port = second.local_addr().unwrap().port();
            ENDPOINTS.lock().unwrap().insert(root, port);
            json_reply(200, title)(socket);
        });
        assert!(asked.to_string().contains("только название файла"));
        serve(second, json_reply(200, content))
    })
}
fn document(root: &Path, title: &str, text: &str) -> JoinHandle<(String, Value)> {
    named(
        root,
        title,
        json!({"items":[{"id":1,"text":text}]}).to_string(),
    )
}
fn verified(app: &App, service: Service) -> bool {
    app.session.apis[service as usize].verified(&app.session.prefs.apis[service as usize])
}
fn save_key(app: &mut App) {
    page(app, Page::Api(Service::OpenAi));
    input(app, KEY);
    api(app, E::Save);
    assert!(app.session.apis[0].input.expose().is_empty());
    assert!(app.session.apis[0].revision.is_some());
    assert!(!verified(app, Service::OpenAi));
    // The key is bound to the tasks at once.
    assert!(app.session.apis[0].ready(&app.session.prefs.apis[0]));
}
fn check(app: &mut App, root: &Path) {
    let w = answer(root, "Привет");
    api(app, E::Check);
    assert!(verified(app, Service::OpenAi), "{:?}", app.error);
    let (_, body) = w.join().unwrap();
    assert!(body.to_string().contains("Hello"));
    assert!(!body.to_string().contains("window"));
}
fn choose(app: &mut App, service: Service) {
    send(
        app,
        Message::Session(Action::Translator(Choice::Api(service))),
    );
    assert_eq!(app.session.prefs.selected, Choice::Api(service));
}
/// Translations go into the folder of the test.
fn folders(app: &mut App, root: &Path) {
    let mut prefs = app.session.prefs.clone();
    prefs.folders = std::array::from_fn(|_| Some(root.to_owned()));
    assert!(app.save_prefs(prefs));
}
fn translated(app: &App) -> PathBuf {
    let m = app.work.current().unwrap();
    assert!(m.faults.iter().all(Option::is_none), "{:?}", m.faults);
    m.made[2].as_ref().unwrap().path.clone()
}

#[cfg(windows)]
#[test]
fn qwen_uses_separate_access_and_requires_explicit_removal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let service = Service::Qwen;
    let i = service as usize;
    let mut app = open(root);
    page(&mut app, Page::Api(service));
    assert!(app.catalog_target().is_none());
    input(&mut app, KEY);
    api(&mut app, E::Save);
    assert!(!app.session.apis[i].exists());
    assert!(app.session.apis[i].input.expose().is_empty());
    // Simulate completing the browser step without touching an external account.
    app.session.apis[i].busy = Some(Arc::new(Control::default()));
    app.session.inspections += 1;
    api(
        &mut app,
        E::Finished(
            service,
            Ok(crate::api::Reply::Validated(
                crate::qwen::tests::fixture(),
                vec!["qwen3.8-max".into()],
            )),
        ),
    );
    assert!(app.session.apis[i].exists());
    assert!(!verified(&app, service));
    assert_eq!(app.session.prefs.selected, Choice::Codex);
    drop(app);
    crate::vault::save(root, Service::OpenAi, &Secret::new(KEY.into())).unwrap();
    let mut app = open(root);
    page(&mut app, Page::Api(service));
    assert!(app.catalog_target().is_some());
    api(&mut app, E::Delete);
    api(&mut app, E::Discard);
    api(&mut app, E::ConfirmDelete);
    assert!(app.session.apis[i].exists());
    api(&mut app, E::Delete);
    api(&mut app, E::ConfirmDelete);
    assert!(app.catalog_target().is_none());
    assert!(crate::vault::revision(root, service).unwrap().is_none());
    assert!(
        crate::vault::revision(root, Service::OpenAi)
            .unwrap()
            .is_some()
    );
}
#[cfg(windows)]
#[test]
#[ignore = "Qwen Code 0.34.0 + Node 22.15+. Isolated mock transport, no account."]
fn native_qwen_account_catalog_probe_srt_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let s = Service::Qwen;
    let i = s as usize;
    let source = root.join("private-name.en.srt");
    let original = "1\r\n00:00:01,100 --> 00:00:03,400\r\n<i>The window</i>\r\n";
    fs::write(&source, original).unwrap();
    crate::vault::save(root, s, &crate::qwen::tests::fixture()).unwrap();
    let mut app = open(root);
    folders(&mut app, root);
    work(&mut app, Work::Dropped(source.clone()));
    work(&mut app, Work::TranslateTitle(true));
    page(&mut app, Page::Api(s));
    refresh(&mut app);
    assert_eq!(
        app.session.apis[i].models,
        ["new-family", "qwen3.8-max"],
        "{:?}",
        app.session.refresh.error
    );
    api(&mut app, E::Check);
    assert!(verified(&app, s), "{:?}", app.error);
    choose(&mut app, s);
    send(&mut app, Message::Session(Action::Style(STYLES[2])));
    let config = app.session.prefs.translator().clone();
    assert_eq!(config.service(), Some(s));
    page(&mut app, Page::Task);
    work(&mut app, Work::Launch);
    let out = translated(&app);
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    assert_eq!(
        fs::read_to_string(&out).unwrap(),
        original.replace("The window", "Окно")
    );
    drop(app);
    let app = open(root);
    assert_eq!(app.session.prefs.translator(), &config);
    assert_eq!(
        app.session.engine.jobs[0].snapshot.translation.as_ref(),
        Some(&config)
    );
    assert!(
        !String::from_utf8_lossy(&fs::read(root.join("profile.sqlite3")).unwrap())
            .contains("synthetic-local-session")
    );
}

#[test]
fn api_from_settings_through_translation_to_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = open(root);
    folders(&mut app, root);
    let source = root.join("private-name.en.srt");
    let original = "1\r\n00:00:01,100 --> 00:00:03,400\r\n<i>The window</i>\r\n";
    fs::write(&source, original).unwrap();
    work(&mut app, Work::Dropped(source.clone()));
    work(&mut app, Work::TranslateTitle(true));
    send(
        &mut app,
        Message::Account(account::Action::Manual("codex-fixture".into())),
    );
    save_key(&mut app);
    let server = mock_one(
        root,
        200,
        json!({"data":[{"id":"gpt-4o"},{"id":"gpt-4.1"}]}),
    );
    api(&mut app, E::Models);
    assert_eq!(app.session.apis[0].models, ["gpt-4.1", "gpt-4o"]);
    server.join().unwrap();
    check(&mut app, root);
    api(&mut app, E::Model("gpt-4o".into()));
    // Another model has to be checked again. The translator is still the old one.
    assert!(!verified(&app, Service::OpenAi));
    assert_eq!(app.session.prefs.apis[0].model, "gpt-4o");
    assert_eq!(app.session.prefs.selected, Choice::Codex);
    let err = mock_one(root, 401, json!({"error":{"message":KEY}}));
    api(&mut app, E::Check);
    err.join().unwrap();
    assert!(!app.error.unwrap().contains(KEY));
    assert!(app.session.apis[0].exists());
    check(&mut app, root);
    choose(&mut app, Service::OpenAi);
    send(&mut app, Message::Session(Action::Style(STYLES[2])));
    page(&mut app, Page::Task);
    assert_eq!(app.work.current().unwrap().style, STYLES[2]);
    let worker = document(root, "Личное: имя", "Окно");
    work(&mut app, Work::Launch);
    let out = translated(&app);
    assert_eq!(out, root.join("Личное - имя.ru.srt"));
    assert_eq!(app.session.engine.jobs[0].status, Status::Done);
    let (url, body) = worker.join().unwrap();
    assert_eq!(url, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(body["model"], "gpt-4o");
    let payload = body.to_string();
    assert!(payload.contains("The window"));
    for x in ["private-name", "00:00:01", "<i>", KEY] {
        assert!(!payload.contains(x));
    }
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    assert_eq!(
        fs::read_to_string(&out).unwrap(),
        original.replace("The window", "Окно")
    );
    assert_eq!(app.work.reader.text(true), "Окно");
    let config = app.session.prefs.translator().clone();
    drop(app);
    let mut app = open(root);
    let id = app.work.items[0].id;
    work(&mut app, Work::Select(id));
    assert_eq!(app.work.clip, Stage::Translation);
    assert_eq!(app.work.reader.text(true), "Окно");
    assert_eq!(app.session.prefs.translator(), &config);
    assert!(app.session.apis[0].ready(&config));
    assert_eq!(
        app.session.engine.jobs[0].snapshot.translation.as_ref(),
        Some(&config)
    );
    assert_eq!(app.session.prefs.codex.model, "codex-fixture");
    let bytes = fs::read(root.join("profile.sqlite3")).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains(KEY));
    // Back to Codex: the settings of the other service stay as they were.
    send(
        &mut app,
        Message::Session(Action::Translator(Choice::Codex)),
    );
    assert_eq!(app.session.prefs.translator().provider, Provider::Codex);
    assert_eq!(app.session.prefs.apis[0], config);
    page(&mut app, Page::Task);
    app.session
        .auth
        .failed(app.session.prefs.codex.shared, codex::NO_ACCOUNT);
    work(&mut app, Work::Redo(Stage::Translation));
    work(&mut app, Work::Launch);
    let m = app.work.current().unwrap();
    assert!(m.faults[2].as_ref().unwrap().contains("не подключён"));
    assert_eq!(app.session.engine.jobs.len(), 1);
}

#[test]
fn a_failed_or_stopped_translation_continues_from_the_ready_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = open(root);
    folders(&mut app, root);
    save_key(&mut app);
    check(&mut app, root);
    choose(&mut app, Service::OpenAi);
    page(&mut app, Page::Task);
    let source = root.join("long.en.srt");
    let cue = |i: usize, text: &str| {
        let (minute, sec) = (i / 60, i % 60);
        format!(
            "{i}\r\n00:{minute:02}:{sec:02},000 --> 00:{minute:02}:{sec:02},900\r\n{text}\r\n\r\n"
        )
    };
    fs::write(
        &source,
        (1..102).map(|i| cue(i, "Good morning")).collect::<String>(),
    )
    .unwrap();
    work(&mut app, Work::Dropped(source));
    work(&mut app, Work::TranslateTitle(true));
    let id = app.work.selected.unwrap();
    // The first block of one hundred phrases is answered, then the server disappears.
    let items: Vec<_> = (1..101)
        .map(|i| json!({"id":i,"text":"Доброе утро"}))
        .collect();
    let content = json!({ "items": items }).to_string();
    let w = named(root, "Длинный", content);
    work(&mut app, Work::Launch);
    w.join().unwrap();
    let m = app.work.get(id).unwrap();
    assert!(m.faults[2].is_some() && m.made[2].is_none());
    assert_eq!(m.saved, Some((1, 2)));
    assert_eq!(m.state(Stage::Translation, None), State::Fault);
    // The ready part is shown at once.
    let ready = |app: &App| {
        let rows = &app.work.reader.all;
        (
            rows.len(),
            rows.iter().filter(|r| r.translated.is_some()).count(),
        )
    };
    assert_eq!(ready(&app), (101, 100));
    // A stop leaves the material ready to continue, also after a restart.
    let _plan = app.update(Message::Work(Work::Launch));
    let token = app.work.active.as_ref().unwrap().token.clone();
    let _ = app.update(Message::Work(Work::Stop));
    assert!(token.cancelled());
    let late = crate::work::run::once(Err("поздно".into()));
    work(&mut app, Work::Prepared(id, token, late));
    drop(app);
    let mut app = open(root);
    work(&mut app, Work::Select(id));
    let m = app.work.current().unwrap();
    assert_eq!(m.state(Stage::Translation, None), State::Pause);
    assert_eq!(ready(&app), (101, 100));
    let mut screen = Screen::default();
    assert!(matches!(
        screen.press(&app, "Начать заново").as_slice(),
        [Message::Work(Work::Restart)]
    ));
    let go = screen.press(&app, "Продолжить перевод");
    let w = document(root, "Длинный", "Последняя фраза");
    send(&mut app, go[0].clone());
    // Only the missing phrase is sent as text to translate.
    let (_, body) = w.join().unwrap();
    assert!(!body.to_string().contains("\\\"id\\\":2"));
    let text = fs::read_to_string(translated(&app)).unwrap();
    assert_eq!(text.matches("Доброе утро").count(), 100);
    assert_eq!(text.matches("Последняя фраза").count(), 1);
    assert_eq!(app.work.current().unwrap().saved, None);
}
#[test]
fn a_stopped_material_leaves_the_queue_to_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = open(root);
    folders(&mut app, root);
    save_key(&mut app);
    check(&mut app, root);
    choose(&mut app, Service::OpenAi);
    page(&mut app, Page::Task);
    let mut ids = vec![];
    for name in ["one.en.txt", "two.en.txt"] {
        fs::write(root.join(name), "Good morning").unwrap();
        work(&mut app, Work::Dropped(root.join(name)));
        work(&mut app, Work::TranslateTitle(true));
        ids.push(app.work.selected.unwrap());
    }
    work(&mut app, Work::Select(ids[0]));
    let _plan = app.update(Message::Work(Work::Launch));
    assert_eq!(app.work.active.as_ref().unwrap().stage, Stage::Translation);
    let _select = app.update(Message::Work(Work::Select(ids[1])));
    let _said = app.update(Message::Work(Work::Launch));
    assert_eq!(app.work.queue, [ids[1]]);
    assert_eq!(app.work.toast.as_ref().unwrap().text, "Добавлено в очередь");
    let _select = app.update(Message::Work(Work::Select(ids[0])));
    let _ = app.update(Message::Work(Work::Stop));
    let token = app.work.active.as_ref().unwrap().token.clone();
    assert!(token.cancelled());
    let w = document(root, "Два", "Доброе утро");
    let late = crate::work::run::once(Err("поздно".into()));
    work(&mut app, Work::Prepared(ids[0], token, late));
    w.join().unwrap();
    let first = app.work.get(ids[0]).unwrap();
    assert!(first.faults[2].is_none() && first.made[2].is_none());
    let second = app.work.get(ids[1]).unwrap();
    assert_eq!(
        fs::read_to_string(&second.made[2].as_ref().unwrap().path).unwrap(),
        "Доброе утро"
    );
}

#[test]
fn key_edits_are_confirmed_and_never_redirect_a_saved_job() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = open(root);
    save_key(&mut app);
    choose(&mut app, Service::OpenAi);
    let old = app.session.prefs.apis[0].clone();
    input(&mut app, "unit-test-only-replacement-key");
    api(&mut app, E::Save);
    assert!(app.session.apis[0].confirm == Confirm::Replace);
    page(&mut app, Page::Folders);
    assert!(app.session.apis[0].input.expose().is_empty());
    assert!(app.session.apis[0].ready(&old));
    page(&mut app, Page::Api(Service::OpenAi));
    api(&mut app, E::Replace);
    input(&mut app, "unit-test-only-replacement-key");
    api(&mut app, E::Save);
    assert!(!app.session.apis[0].ready(&old));
    assert!(app.session.apis[0].ready(&app.session.prefs.apis[0]));
    let Provider::Api(Service::OpenAi, id) = &old.provider else {
        panic!()
    };
    assert!(Client::bound(root, Service::OpenAi, id).is_err());
    api(&mut app, E::Delete);
    page(&mut app, Page::Folders);
    page(&mut app, Page::Api(Service::OpenAi));
    // Leaving the page takes the confirmation back.
    api(&mut app, E::ConfirmDelete);
    assert!(app.session.apis[0].exists());
    api(&mut app, E::Delete);
    api(&mut app, E::ConfirmDelete);
    assert!(
        crate::vault::revision(root, Service::OpenAi)
            .unwrap()
            .is_none()
    );
    assert!(app.session.before.is_none());
    drop(app);
    let app = open(root);
    assert_eq!(app.session.prefs.selected, Choice::Api(Service::OpenAi));
    assert!(!app.session.apis[0].ready(app.session.prefs.translator()));
}
#[test]
fn a_key_of_an_earlier_build_is_used_after_opening_its_page() {
    let dir = tempfile::tempdir().unwrap();
    crate::vault::save(dir.path(), Service::OpenAi, &Secret::new(KEY.into())).unwrap();
    let mut app = open(dir.path());
    assert!(!app.session.apis[0].ready(&app.session.prefs.apis[0]));
    choose(&mut app, Service::OpenAi);
    assert!(app.session.apis[0].ready(app.session.prefs.translator()));
    assert!(open_saved(dir.path()).apis[0] == app.session.prefs.apis[0]);
}
fn open_saved(root: &Path) -> crate::profile::Preferences {
    crate::Profile::saved_preferences(root).unwrap()
}
#[test]
fn changing_provider_preserves_the_saved_custom_instruction() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = open(root);
    folders(&mut app, root);
    let path = root.join("sample.en.txt");
    fs::write(&path, "Good morning").unwrap();
    work(&mut app, Work::Dropped(path));
    work(&mut app, Work::TranslateTitle(true));
    work(&mut app, Work::Style(STYLES[3]));
    save_key(&mut app);
    choose(&mut app, Service::OpenAi);
    page(&mut app, Page::Task);
    assert_eq!(app.work.current().unwrap().style, STYLES[3]);
    // An empty instruction is reported before anything is sent.
    work(&mut app, Work::Launch);
    let fault = app.work.current().unwrap().faults[2].clone().unwrap();
    assert!(fault.contains("Напишите инструкцию"), "{fault}");
    let _timer = app.edit_instruction("General instruction".to_owned());
    // The start does not wait for the timer of the editor.
    let w = document(root, "Образец", "Доброе утро");
    work(&mut app, Work::Launch);
    let body = w.join().unwrap().1.to_string();
    assert!(body.contains("General instruction"));
    assert_eq!(app.session.instruction(), "General instruction");
    assert!(translated(&app).is_file());
}
#[test]
fn choosing_a_service_by_pointer_and_leaving_keeps_the_old_key() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = open(temp.path());
    page(&mut app, Page::Codex);
    let mut screen = Screen::default();
    for service in [
        Service::OpenRouter,
        Service::Polza,
        Service::DeepSeek,
        Service::Qwen,
        Service::OpenAi,
    ] {
        let tile = screen.press(&app, service.label());
        assert!(
            matches!(tile.as_slice(), [Message::Session(Action::Translator(Choice::Api(s)))] if *s == service),
            "{service:?} {tile:?}"
        );
        send(&mut app, tile[0].clone());
        assert_eq!(app.session.page, Page::Api(service));
    }
    input(&mut app, KEY);
    let save = screen.press(&app, "Сохранить ключ");
    assert!(
        matches!(save.as_slice(), [Message::Api(E::Save)]),
        "{save:?}"
    );
    send(&mut app, save[0].clone());
    let id = app.session.apis[0].revision.clone().unwrap();
    let delete = screen.press(&app, "Удалить");
    send(&mut app, delete[0].clone());
    assert!(app.session.apis[0].confirm == Confirm::Delete);
    send(&mut app, Message::Escape);
    assert_eq!(app.session.page, Page::Task);
    assert!(app.session.apis[0].confirm == Confirm::None);
    assert_eq!(
        crate::vault::revision(temp.path(), Service::OpenAi).unwrap(),
        Some(id)
    );
}
#[test]
fn missing_model_in_catalog_requires_explicit_selection() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = open(temp.path());
    save_key(&mut app);
    let server = mock_one(temp.path(), 200, json!({"data":[{"id":"gpt-4o"}]}));
    api(&mut app, E::Models);
    server.join().unwrap();
    assert!(!app.session.apis[0].ready(&app.session.prefs.apis[0]));
    assert_eq!(app.session.prefs.apis[0].model, "gpt-4.1");
    api(&mut app, E::Model("gpt-4o".into()));
    assert!(app.session.apis[0].ready(&app.session.prefs.apis[0]));
    assert!(!verified(&app, Service::OpenAi));
}

#[test]
fn new_services_from_catalog_to_file_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = open(root);
    folders(&mut app, root);
    let source = root.join("confidential.en.srt");
    let original = "1\r\n00:00:00,100 --> 00:00:01,150\r\n<i>Good morning</i>\r\n";
    fs::write(&source, original).unwrap();
    work(&mut app, Work::Dropped(source.clone()));
    work(&mut app, Work::TranslateTitle(true));
    for (n, service) in [Service::OpenRouter, Service::Polza, Service::DeepSeek]
        .into_iter()
        .enumerate()
    {
        let i = service as usize;
        page(&mut app, Page::Api(service));
        let model = service.defaults()[1];
        let w = mock_one(root, 200, json!({"data":[{"id":model}]}));
        if service.public_catalog() {
            api(&mut app, E::Models);
            assert!(!app.session.apis[i].exists());
            assert_eq!(app.session.apis[i].models, [model]);
        }
        input(&mut app, KEY);
        api(&mut app, E::Save);
        assert!(app.session.apis[i].exists(), "{:?}", app.error);
        assert_eq!(app.session.apis[i].models, [model]);
        assert!(w.join().unwrap().0.starts_with("GET "));
        api(&mut app, E::Model(model.to_owned()));
        let w = answer(root, "Привет");
        api(&mut app, E::Check);
        assert!(verified(&app, service), "{:?}", app.error);
        assert_eq!(w.join().unwrap().1["model"], model);
        choose(&mut app, service);
        page(&mut app, Page::Task);
        if n > 0 {
            work(&mut app, Work::Redo(Stage::Translation));
        }
        let w = document(root, "Тайна", "Доброе утро");
        work(&mut app, Work::Launch);
        let out = translated(&app);
        let (_, body) = w.join().unwrap();
        assert_eq!(body["model"], model);
        assert!(!body.to_string().contains("confidential"));
        assert_eq!(
            fs::read_to_string(out).unwrap(),
            original.replace("Good morning", "Доброе утро")
        );
        assert_eq!(
            app.session.engine.jobs[0].snapshot.translation.as_ref(),
            Some(app.session.prefs.translator())
        );
    }
    let prefs = app.session.prefs.clone();
    drop(app);
    let app = open(root);
    assert_eq!(app.session.prefs, prefs);
    assert_eq!(app.session.engine.jobs.len(), 3);
    for job in &app.session.engine.jobs {
        assert_eq!(job.status, Status::Done);
        // A repeated translation never overwrites the file of the previous one.
        assert!(job.snapshot.destination.is_file());
        let c = job.snapshot.translation.as_ref().unwrap();
        assert_eq!(c, &prefs.apis[c.service().unwrap() as usize]);
        assert!(app.session.ready(c));
    }
    assert_eq!(app.work.items.len(), 1);
}

#[test]
fn deepseek_refusal_or_dismissal_keeps_the_existing_key() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let service = Service::DeepSeek;
    let old = Secret::new("test-only-old-key-123456789".into());
    crate::vault::save(root, service, &old).unwrap();
    let id = crate::vault::revision(root, service).unwrap().unwrap();
    let mut app = open(root);
    page(&mut app, Page::Api(service));
    api(&mut app, E::Replace);
    input(&mut app, KEY);
    let w = mock_one(root, 401, json!({"error":{"message":KEY}}));
    api(&mut app, E::Save);
    assert!(!app.error.unwrap().contains(KEY));
    assert_eq!(w.join().unwrap().0, "GET /models HTTP/1.1");
    assert_eq!(
        crate::vault::load_bound(root, service, &id)
            .unwrap()
            .expose(),
        old.expose()
    );
    api(&mut app, E::Replace);
    input(&mut app, KEY);
    let w = mock_one(root, 200, json!({"data":[{"id":"deepseek-flash"}]}));
    let mut stream = into_stream(app.update(Message::Api(E::Save))).unwrap();
    let Some(Output::Output(message)) = block_on(stream.next()) else {
        panic!()
    };
    w.join().unwrap();
    page(&mut app, Page::Api(Service::Polza));
    page(&mut app, Page::Api(service));
    send(&mut app, message);
    assert_eq!(app.session.inspections, 0);
    assert_eq!(
        crate::vault::load_bound(root, service, &id)
            .unwrap()
            .expose(),
        old.expose()
    );
}

#[test]
fn private_local_filename_is_not_sent_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = root.join("SecretIdentifier.txt");
    fs::write(&source, "Good morning").unwrap();
    let mut app = open(root);
    folders(&mut app, root);
    save_key(&mut app);
    choose(&mut app, Service::OpenAi);
    page(&mut app, Page::Task);
    work(&mut app, Work::Dropped(source));
    assert!(!app.work.current().unwrap().translate_title);
    let w = answer(root, "Доброе утро");
    work(&mut app, Work::Launch);
    let (_, body) = w.join().unwrap();
    assert!(!body.to_string().contains("SecretIdentifier"));
    assert!(body.to_string().contains("Good morning"));
    assert!(
        translated(&app)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .contains("SecretIdentifier")
    );
}

#[test]
fn explicit_name_preview_never_sends_the_document_or_reuses_stale_results() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = root.join("The Journey.txt");
    fs::write(&source, "Unrelated private document").unwrap();
    let mut app = open(root);
    folders(&mut app, root);
    save_key(&mut app);
    choose(&mut app, Service::OpenAi);
    page(&mut app, Page::Task);
    work(&mut app, Work::Dropped(source.clone()));
    work(&mut app, Work::TranslateTitle(true));
    let w = document(root, "The Journey", "Перевод");
    work(&mut app, Work::Launch);
    w.join().unwrap();
    translated(&app);
    let _timer = app.edit_instruction("Private instruction".to_owned());
    let name = |app: &App| match &app.work.dialog {
        Some(Dialog::Save(s)) => (s.name.clone(), s.error.is_some()),
        _ => panic!("the dialog is closed"),
    };
    work(&mut app, Work::SaveAs);
    let first = "The Journey (русский)";
    assert_eq!(name(&app), (first.into(), false));
    let w = answer(root, "Путешествие");
    work(&mut app, Work::Propose);
    assert_eq!(name(&app), ("Путешествие".into(), false));
    let body = w.join().unwrap().1.to_string();
    assert!(body.contains("The Journey"));
    for part in [
        ".txt",
        "Unrelated private document",
        "Private instruction",
        root.file_name().unwrap().to_str().unwrap(),
    ] {
        assert!(!body.contains(part));
    }
    // An edited name is only brought back, nothing is sent for it.
    work(&mut app, Work::SaveName("Своё имя".into()));
    work(&mut app, Work::Propose);
    assert_eq!(name(&app), ("Путешествие".into(), false));
    let w = answer(root, "../escape");
    work(&mut app, Work::Propose);
    w.join().unwrap();
    assert_eq!(name(&app), ("Путешествие".into(), true));
    // The answer for a closed dialog does not reach the next one.
    let w = answer(root, "Поздний ответ");
    let mut stream = into_stream(app.update(Message::Work(Work::Propose))).unwrap();
    assert!(app.work.naming());
    let Some(Output::Output(message)) = block_on(stream.next()) else {
        panic!()
    };
    w.join().unwrap();
    work(&mut app, Work::CloseDialog);
    work(&mut app, Work::SaveAs);
    send(&mut app, message);
    assert_eq!(app.session.inspections, 0);
    assert_eq!(name(&app), (first.into(), false));
    work(&mut app, Work::SaveNow);
    assert!(app.work.dialog.is_none());
    assert_eq!(
        fs::read_to_string(root.join(format!("{first}.txt"))).unwrap(),
        "Перевод"
    );
    assert_eq!(
        fs::read_to_string(source).unwrap(),
        "Unrelated private document"
    );
}

#[test]
fn regression_hidden_model_cannot_be_checked_or_billed() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    save_key(&mut app);
    check(&mut app, dir.path());
    app.session.apis[0].models = (0..15).map(|i| format!("gpt-4.{i}")).collect();
    api(&mut app, E::Search("4.8".into()));
    let task = app.update(Message::Api(E::Check));
    assert!(into_stream(task).is_none());
    assert_eq!(app.session.inspections, 0);
    assert!(app.error.is_some());
    api(&mut app, E::Search(String::new()));
    assert!(app.session.apis[0].ready(&app.session.prefs.apis[0]));
}
#[test]
fn regression_unreadable_deepseek_key_needs_removal_before_network() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("deepseek.key.dpapi"), []).unwrap();
    let mut app = open(dir.path());
    let service = Service::DeepSeek;
    page(&mut app, Page::Api(service));
    assert!(app.session.apis[service as usize].unreadable);
    api(&mut app, E::Replace);
    input(&mut app, KEY);
    let task = app.update(Message::Api(E::Save));
    assert!(into_stream(task).is_none());
    assert_eq!(app.session.inspections, 0);
    assert!(app.error.is_some());
    api(&mut app, E::Delete);
    api(&mut app, E::ConfirmDelete);
    assert!(!app.session.apis[service as usize].exists());
}
fn refresh(app: &mut App) {
    let target = app.catalog_target().unwrap();
    send(app, Message::Catalog(crate::catalog::Event::Tick(target)));
}
#[test]
fn discovery_shows_a_new_model_without_changing_the_users_selection() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for service in Service::ALL.into_iter().filter(|s| *s != Service::Qwen) {
        let mut app = open(root);
        let i = service as usize;
        page(&mut app, Page::Api(service));
        if !service.public_catalog() {
            assert!(app.catalog_target().is_none());
            input(&mut app, KEY);
            let server = (service == Service::DeepSeek)
                .then(|| mock_one(root, 200, json!({"data":[{"id":"deepseek-flash"}]})));
            api(&mut app, E::Save);
            if let Some(w) = server {
                w.join().unwrap();
            }
        }
        let initial = app.session.prefs.apis[i].clone();
        let chosen = app.session.prefs.clone();
        let name = match service {
            Service::OpenRouter => "~new-vendor/new-chat:free",
            Service::Polza => "new-vendor/new-chat",
            _ => "next-family-chat-2030",
        };
        let w = mock_one(root, 200, json!({"data":[{"id":initial.model}]}));
        refresh(&mut app);
        assert!(w.join().unwrap().0.starts_with("GET "));
        assert_eq!(app.session.apis[i].models, [initial.model.as_str()]);
        api(&mut app, E::Search("new".into()));
        let w = mock_one(
            root,
            200,
            json!({"data":[{"id":initial.model},{"id":name}]}),
        );
        refresh(&mut app);
        assert!(w.join().unwrap().0.starts_with("GET "));
        let state = &app.session.apis[i];
        assert_eq!(state.search, "new");
        assert!(
            state.models.iter().any(|m| m == name),
            "{service:?}: {:?}",
            state.models
        );
        assert_eq!(app.session.prefs.apis[i], initial);
        assert_eq!(app.session.prefs, chosen);
        assert_eq!(app.session.inspections, 0);
        let w = mock_one(root, 503, json!({}));
        refresh(&mut app);
        w.join().unwrap();
        assert!(app.session.refresh.error.is_some());
        assert_eq!(app.session.apis[i].models.len(), 2);
        assert_eq!(app.session.prefs, chosen);
        assert!(app.session.engine.jobs.is_empty());
    }
}
#[test]
fn discovery_discards_late_responses_after_switching_service() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = open(temp.path());
    page(&mut app, Page::Api(Service::Polza));
    let w = mock_one(temp.path(), 200, json!({"data":[{"id":"vendor/late"}]}));
    let tick = crate::catalog::Event::Tick(app.catalog_target().unwrap());
    let mut stream = into_stream(app.update(Message::Catalog(tick.clone()))).unwrap();
    assert!(into_stream(app.update(Message::Catalog(tick))).is_none());
    let Some(Output::Output(message)) = block_on(stream.next()) else {
        panic!()
    };
    w.join().unwrap();
    page(&mut app, Page::Api(Service::OpenRouter));
    send(&mut app, message);
    assert!(app.session.apis.iter().all(|s| s.models.is_empty()));
    assert_eq!(app.session.inspections, 0);
}
