//! Translation: the service, its access and model, defaults for new materials.
use super::*;
use crate::{
    account::Action as Auth,
    api::{Confirm, Event as Key},
    codex::{Account, Effort, NO_ACCOUNT, valid_model},
    local::Local,
    profile::Choice,
    provider::{STYLES, Service},
    vault::Secret,
};
use iced::widget::Column;
use iced::widget::column;
use settings::split;

pub fn page(app: &App) -> Vec<El<'_>> {
    let s = &app.session;
    let p = &s.prefs;
    let local = match p.selected {
        Choice::Local(k) => k,
        _ => Local::ALL
            .into_iter()
            .find(|k| s.local_ready[*k as usize])
            .unwrap_or(Local::Argos),
    };
    let choices = [
        (Choice::Local(local), "На этом компьютере"),
        (Choice::Codex, "ChatGPT через Codex"),
        (Choice::Api(Service::OpenAi), "OpenAI API"),
        (Choice::Api(Service::OpenRouter), "OpenRouter"),
        (Choice::Api(Service::Polza), "Polza"),
        (Choice::Api(Service::DeepSeek), "DeepSeek"),
        (Choice::Api(Service::Qwen), "Qwen"),
    ];
    let tiles = choices
        .into_iter()
        .map(|(choice, label)| {
            let below = match choice {
                Choice::Local(_) => hint("Текст никуда не отправляется"),
                Choice::Codex if s.auth.connected(p.codex.shared) => hint("Подключён").color(OK),
                Choice::Codex => hint("Расходует лимиты ChatGPT"),
                Choice::Api(k) if s.apis[k as usize].revision.is_some() => {
                    hint(if k == Service::Qwen {
                        "Вход сохранён"
                    } else {
                        "Ключ сохранён"
                    })
                    .color(OK)
                }
                Choice::Api(Service::Qwen) => hint("Вход через браузер"),
                Choice::Api(_) => hint("Свой ключ"),
            };
            (
                p.selected == choice,
                None,
                label.to_owned(),
                below.into(),
                Some(Message::Session(Action::Translator(choice))),
            )
        })
        .collect();
    let mut all = vec![settings::tiles(app, tiles)];
    all.extend(match p.selected {
        Choice::Local(k) => computer(app, k),
        Choice::Codex => codex(app),
        Choice::Api(service) => cloud(app, service),
    });
    let room = settings::width(app) - 36.;
    let set = |a| Message::Session(a);
    let mut body = column![
        bold("Для новых материалов"),
        forms::gather(
            vec![
                field(
                    "На какой язык",
                    select(forms::languages(false), &p.target, Fill, move |v| set(
                        Action::Target(v)
                    )),
                    None,
                ),
                forms::style(p.translator(), |v| Message::Session(Action::Style(v))),
            ],
            room,
        )
    ]
    .spacing(12);
    if p.translator().style == STYLES[3] {
        body = body.push(forms::instruction(app));
    }
    all.push(block(body));
    all
}
fn computer(app: &App, kind: Local) -> Vec<El<'_>> {
    let ready = app.session.local_ready[kind as usize];
    let items = Local::ALL
        .into_iter()
        .filter(|k| cfg!(debug_assertions) || *k != Local::Nllb)
        .map(|k| {
            let mut label = k.model().replace(" · ", ", ");
            if !app.session.local_ready[k as usize] {
                label.push_str(", не установлена");
            }
            Item(k, label)
        })
        .collect();
    let mut all = vec![card(
        None,
        vec![item(
            name("Модель"),
            Some(hint("Argos быстрее, Gemma точнее").into()),
            vec![
                select(items, &kind, 280, |k| {
                    Message::Session(Action::Translator(Choice::Local(k)))
                }),
                if ready || kind == Local::Nllb {
                    press(
                        "Управлять моделями",
                        Message::Models(crate::models::Event::Open(false)),
                    )
                    .into()
                } else {
                    press("Подготовить модель", Message::PrepareModel(kind))
                        .icon(Icon::Down)
                        .main()
                        .into()
                },
            ],
            split(app),
        )],
    )];
    if !ready {
        if kind != Local::Nllb {
            all.push(note(Icon::Info,t("Пакеты перевода и движок устанавливаются отдельно. Перед скачиванием вы увидите размер и условия."),Tone::Plain));
        } else {
            all.push(note(Icon::Alert, t(kind.missing()), Tone::Bad));
        }
    } else if kind == Local::Argos {
        all.push(hint("Argos переводит только с русского на английский и обратно.").into());
    } else if kind == Local::Nllb {
        all.push(hint("NLLB-200 можно использовать только некоммерчески.").into());
    }
    all
}
fn codex(app: &App) -> Vec<El<'_>> {
    let s = &app.session;
    let auth = &s.auth;
    let cfg = &s.draft.codex;
    let shared = cfg.shared;
    let connected = auth.connected(shared);
    let busy = auth.busy.is_some();
    let checking = s.refresh.running() && !busy;
    let act = |a| Message::Account(a);
    let mut account: Vec<El<'_>> = vec![segments(
        &shared,
        [(true, "Общий с Codex", None), (false, "Отдельный", None)],
        |v| (!busy).then(|| act(Auth::Shared(v))),
    )];
    if busy {
        account.push(press("Отменить", act(Auth::Cancel)).into());
    } else if !shared {
        let idle = s.engine.pending() == 0 && !checking;
        account.push(if connected {
            press("Отключить", act(Auth::Check(Account::Logout)))
                .flat()
                .when(idle)
                .into()
        } else {
            press("Подключить", act(Auth::Check(Account::Login)))
                .when(idle)
                .into()
        });
    }
    let mut about = Column::new().push(hint(if shared {
        "Используется вход, который уже есть в Codex"
    } else {
        "Отдельный вход только для OPvid"
    }));
    if !connected || busy {
        about = about.push(hint(auth.status(shared)).color(INK));
    }
    let catalog = auth.list(shared);
    let editing = auth.editing(cfg);
    let known = auth.contains(cfg);
    let refresh = glyph(
        Icon::Again,
        "Обновить список",
        false,
        Look::Raise,
        (!busy && !checking).then(|| act(Auth::Check(Account::Check))),
    );
    let mut model: Vec<El<'_>> = Vec::new();
    if editing {
        model.push(
            entry("ID модели", &cfg.model)
                .width(240)
                .on_input(|v| Message::Account(Auth::Manual(v)))
                .into(),
        );
    } else {
        let mut models: Vec<Item<String>> = catalog
            .iter()
            .flat_map(|c| &c.models)
            .map(|m| Item(m.clone(), m.clone()))
            .collect();
        if !cfg.model.is_empty() && !known {
            models.insert(0, Item(cfg.model.clone(), cfg.model.clone()));
        }
        model.push(if models.is_empty() {
            locked(
                if checking || busy {
                    "Загружаю список…"
                } else {
                    "Сначала войдите"
                },
                240,
            )
        } else {
            select_raw(models, &cfg.model, 240, |v| {
                Message::Account(Auth::Model(v))
            })
        });
    }
    model.push(refresh);
    model.push(
        press(
            if editing {
                "Выбрать из списка"
            } else {
                "Ввести ID"
            },
            act(if editing {
                Auth::Model(
                    catalog
                        .and_then(|c| c.models.first())
                        .cloned()
                        .unwrap_or_default(),
                )
            } else {
                Auth::Manual(if known {
                    String::new()
                } else {
                    cfg.model.clone()
                })
            }),
        )
        .flat()
        .when(connected && !busy)
        .into(),
    );
    let below = if editing && !cfg.model.is_empty() && !valid_model(&cfg.model) {
        hint("В ID не должно быть пробелов и параметров команд").color(BAD)
    } else if editing {
        hint("Модель вне списка проверится при переводе")
    } else if connected && !known && !cfg.model.is_empty() && catalog.is_some() {
        hint("Этой модели нет в списке, выберите другую").color(BAD)
    } else if s.refresh.error.is_some() {
        hint("Список не обновился, показан прежний")
    } else {
        hint("Список обновляется раз в минуту")
    };
    let levels = auth.levels(cfg);
    let mut options = vec![Effort::Auto];
    options.extend(levels.iter().flat_map(|l| &l.supported).copied());
    let effort: El<'_> = if options.len() > 1 {
        select(names(&options), &cfg.effort, 240, |v| {
            Message::Account(Auth::Effort(v))
        })
    } else {
        locked("Авто", 240)
    };
    let mut all = vec![card(
        None,
        vec![
            item(
                name("Аккаунт ChatGPT"),
                Some(about.into()),
                account,
                split(app),
            ),
            item(name("Модель"), Some(below.into()), model, split(app)),
            item(
                name("Усилие рассуждения"),
                Some(hint("Больше усилие, дольше ответ").into()),
                vec![effort],
                split(app),
            ),
        ],
    )];
    if let Some(value) = auth.notice(shared) {
        all.push(note(
            Icon::Info,
            t(if value == NO_ACCOUNT {
                if shared {
                    "Войдите в приложении Codex через ChatGPT и обновите список."
                } else {
                    "Нажмите «Подключить», вход откроется в браузере."
                }
            } else {
                value
            }),
            Tone::Plain,
        ));
    }
    all
}
fn cloud(app: &App, service: Service) -> Vec<El<'_>> {
    let s = &app.session;
    let state = &s.apis[service as usize];
    let config = &s.draft.apis[service as usize];
    let qwen = service == Service::Qwen;
    let saved = state.revision.is_some();
    let busy = state.busy.is_some();
    let idle = s.engine.pending() == 0 && !busy && s.engine.profile.is_some();
    let act = |e| Message::Api(e);
    let available = !qwen || crate::qwen::available();
    let verified = state.verified(config);
    let mut end: Vec<El<'_>> = Vec::new();
    let (title, below): (&str, El<'_>) = if qwen {
        let below: El<'_> = if state.unreadable {
            hint("Вход не читается, удалите его и войдите снова")
                .color(BAD)
                .into()
        } else if !available {
            hint("Нужны Qwen Code 0.34.0 и Node.js 22 или новее")
                .color(BAD)
                .into()
        } else if verified {
            hint("Доступ проверен").color(OK).into()
        } else if saved {
            hint("Вход сохранён и защищён Windows").color(OK).into()
        } else {
            hint("Откроется страница в браузере. Нужна подписка Qwen Plus или Pro").into()
        };
        ("Вход в Qwen", below)
    } else {
        let below: El<'_> = if state.unreadable {
            hint("Ключ не читается, удалите его и сохраните снова")
                .color(BAD)
                .into()
        } else if verified {
            hint("Ключ и модель работают").color(OK).into()
        } else if saved {
            hint("Сохранён и защищён Windows").color(OK).into()
        } else {
            hint("Хранится в защищённом хранилище Windows").into()
        };
        ("Ключ API", below)
    };
    if state.confirm == Confirm::Delete {
        end.push(
            press(
                if qwen {
                    "Удалить вход"
                } else {
                    "Удалить ключ"
                },
                act(Key::ConfirmDelete),
            )
            .red()
            .when(idle)
            .into(),
        );
        end.push(press("Отмена", act(Key::Discard)).into());
    } else if busy {
        end.push(press("Отменить", act(Key::Cancel)).into());
    } else if state.exists() && state.confirm == Confirm::None {
        end.push(
            press("Проверить", act(Key::Check))
                .icon(Icon::Pulse)
                .when(idle && saved && available && state.listed(config))
                .into(),
        );
        if !qwen {
            end.push(
                press("Заменить", act(Key::Replace))
                    .when(idle && !(state.unreadable && service == Service::DeepSeek))
                    .into(),
            );
        }
        end.push(press("Удалить", act(Key::Delete)).red().when(idle).into());
    } else if qwen {
        end.push(
            press("Войти через браузер", act(Key::Login))
                .icon(Icon::Open)
                .when(idle && available)
                .into(),
        );
    } else {
        let mut input = entry("Вставьте ключ", state.input.expose())
            .secure(true)
            .width(260);
        if idle {
            input = input
                .on_input(|v| Message::Api(Key::Input(Secret::new(v))))
                .on_submit(act(Key::Save));
        }
        end.push(input.into());
        end.push(
            press("Сохранить ключ", act(Key::Save))
                .when(idle && !state.input.expose().is_empty())
                .into(),
        );
        if state.exists() {
            end.push(press("Отмена", act(Key::Discard)).flat().into());
        }
    }
    let mut models = state.models.clone();
    if models.is_empty() {
        models = service.defaults().iter().map(|m| (*m).to_owned()).collect();
        if !config.model.is_empty() && !models.contains(&config.model) {
            models.insert(0, config.model.clone());
        }
    }
    let many = models.len() > 10;
    let search = state.search.trim().to_lowercase();
    models.retain(|m| *m == config.model || m.to_lowercase().contains(&search));
    let unknown = !state.models.is_empty()
        && !state.models.contains(&config.model)
        && !config.model.is_empty();
    let mut choice: Vec<El<'_>> = Vec::new();
    if many || !state.search.is_empty() {
        choice.push(
            entry("Найти модель", &state.search)
                .width(180)
                .on_input(|v| Message::Api(Key::Search(v)))
                .into(),
        );
    }
    choice.push(if qwen && !saved {
        locked("Сначала войдите", 260)
    } else if models.is_empty() {
        locked("Нет совпадений", 260)
    } else {
        select_raw(
            models.into_iter().map(|m| Item(m.clone(), m)).collect(),
            &config.model,
            260,
            |v| Message::Api(Key::Model(v)),
        )
    });
    choice.push(glyph(
        Icon::Again,
        "Обновить список",
        false,
        Look::Raise,
        (!busy && available && (saved || service.public_catalog())).then(|| act(Key::Models)),
    ));
    let under = if unknown {
        hint("Этой модели нет в списке, выберите другую").color(BAD)
    } else if s.refresh.error.is_some() {
        hint("Список не обновился, показан прежний")
    } else if state.models.is_empty() {
        hint("Полный список появится после подключения")
    } else {
        hint(format!("Моделей в списке: {}", state.models.len()))
    };
    let mut all = vec![card(
        None,
        vec![
            item(name(title), Some(below), end, split(app)),
            item(name("Модель"), Some(under.into()), choice, split(app)),
        ],
    )];
    if state.confirm == Confirm::Delete {
        all.push(
            hint(if qwen {
                "Вход удалится только из OPvid, общий профиль Qwen Code останется."
            } else {
                "Ключ удалится с этого компьютера. Чтобы подключиться снова, его нужно будет ввести."
            })
            .into(),
        );
    } else if let Some(value) = state.note {
        all.push(note(Icon::Info, t(value), Tone::Plain));
    } else if s.engine.pending() > 0 {
        all.push(hint("Подключение можно изменить, когда закончится очередь.").into());
    } else if saved {
        all.push(
            hint(if qwen {
                "Проверка переведёт слово «Hello» и израсходует часть подписки."
            } else {
                "Проверка переведёт слово «Hello», запрос может быть платным."
            })
            .into(),
        );
    }
    all
}
