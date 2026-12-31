//! Models, updates, events and outside programs.
use super::*;
use crate::{
    desktop::mcp::{Event as Grant, Right, Scope, Tab as Rights},
    diagnostics::{Event as Log, Tab},
    mcp::Grants,
    models::{Event as Pack, Id, Info, Operation, Phase},
    profile::{Choice, Preferences},
    updates::Event as New,
};
use iced::widget::column;
use iced::widget::{Column, text};
use settings::split;

pub fn provider_name(prefs: &Preferences) -> &'static str {
    match prefs.selected {
        Choice::Codex => "ChatGPT через Codex",
        _ => prefs.translator().label(),
    }
}
/// Engine notes use middle dots, the window uses commas.
fn plain(value: &str) -> String {
    crate::i18n::tr(value)
        .split('·')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}
pub(super) fn size(bytes: u64) -> String {
    match bytes {
        0..=999 => format!("{bytes} Б"),
        1_000..=999_999 => format!("{} КБ", bytes.div_ceil(1_000)),
        1_000_000..=999_999_999 => format!("{:.1} МБ", bytes as f64 / 1e6),
        100_000_000_000.. => format!("{:.0} ГБ", bytes as f64 / 1e9),
        _ => format!("{:.2} ГБ", bytes as f64 / 1e9),
    }
    .replace('.', if crate::i18n::english() { "." } else { "," })
}
fn good<'a>(value: impl text::IntoFragment<'a>) -> El<'a> {
    t(value).font(SEMI).color(OK).into()
}

/// A task that another program has started.
pub fn outside(app: &App) -> Option<El<'_>> {
    let work = app.remote.as_ref()?;
    let id = work.id?;
    let action = match work.stage {
        "Скачивание" => "скачивает видео",
        "Конвертация" => "обрабатывает видео",
        "Распознавание речи" => "распознаёт речь",
        "Перевод" => "переводит текст",
        "Экспорт" => "сохраняет документ",
        "Установка модели" => "устанавливает модель",
        _ => "готовит задачу",
    };
    let title = if work.stopping {
        "Останавливаю внешнюю задачу".to_owned()
    } else {
        format!("Внешняя программа {action}, {}%", work.percent)
    };
    Some(
        boxed(
            row![
                column![
                    bold(title),
                    hint(
                        "Ваши задачи продолжатся после неё. Настраивать материалы можно уже сейчас."
                    )
                    .color(RUN_INK)
                ]
                .width(Fill),
                press("Остановить", Message::McpCancel(id))
                    .icon(Icon::Stop)
                    .when(!work.stopping)
            ]
            .spacing(14)
            .align_y(Center),
            RUN,
            10.,
        )
        .padding(Padding::from([9, 10]).left(16))
        .width(Fill)
        .into(),
    )
}

fn about(id: Id) -> String {
    match id {
        Id::Silero => "Находит речь в записи",
        Id::Argos => "Только русский и английский, быстрый",
        Id::Nllb => "Некоммерческая лицензия",
        Id::E4b => "Стили и своя инструкция, видеокарта",
        Id::MoE => "Стили и своя инструкция, нужна мощная видеокарта",
        _ => {
            return crate::speech::model_summary(id)
                .unwrap_or_else(|| "Только процессор. Русский, английский, украинский".into());
        }
    }
    .into()
}
fn model<'a>(app: &'a App, id: Id, info: &Result<Info, &'static str>) -> El<'a> {
    let m = &app.session.models;
    let event = |e| Message::Models(e);
    let used = app.model_in_use(id);
    let idle = !m.busy() && !used && app.session.engine.profile.is_some();
    let info = match info {
        Ok(info) => info,
        Err(e) => {
            return item(
                name(id.label()),
                Some(hint(*e).color(BAD).into()),
                vec![],
                split(app),
            );
        }
    };
    let mut below = Column::new().spacing(4).push(hint(if id.needs_consent() {
        format!(
            "{}, {}",
            crate::i18n::tr(about(id)),
            crate::i18n::tr(format!("на диске {}", size(info.total)))
        )
    } else {
        format!("{}, {}", crate::i18n::tr(about(id)), size(info.total))
    }));
    let mut end: Vec<El<'a>> = Vec::new();
    if let Some(a) = m.active.as_ref().filter(|a| a.id == id) {
        let stopping = a.token.cancelled();
        if let Some(p) = &a.progress {
            let part = p.done as f32 / p.total.max(1) as f32 * 100.;
            below = below
                .push(hint(if id.needs_consent() {
                    format!(
                        "{}, {}",
                        match p.phase {
                            Phase::Download => "Загрузка",
                            Phase::Verify => "Проверка файлов",
                            Phase::Extract => "Распаковка",
                        },
                        p.file
                    )
                } else {
                    format!(
                        "{}, {} из {}",
                        match p.phase {
                            Phase::Download => "Загрузка",
                            Phase::Verify => "Проверка файлов",
                            Phase::Extract => "Распаковка",
                        },
                        size(p.done),
                        size(p.total)
                    )
                }))
                .push(container(meter(part, 6.)).max_width(340));
            end.push(t(format!("{}%", part.round())).into());
        } else {
            end.push(
                hint(if a.op == Operation::Remove {
                    "Удаляю…"
                } else {
                    "Готовлю…"
                })
                .into(),
            );
        }
        if a.op != Operation::Remove {
            end.push(
                press(
                    if stopping {
                        "Останавливаю…"
                    } else {
                        "Остановить"
                    },
                    event(Pack::Cancel),
                )
                .when(!stopping)
                .into(),
            );
        }
    } else if m.confirm_install == Some(id) {
        let terms = if id == Id::Argos {
            "Argos 1.9, русский ↔ английский. Пакеты Argos и движок CTranslate2 загружаются из внешних источников. В данных обучения есть QED с ограничениями на использование. Перед применением проверьте условия пакетов."
        } else {
            "Gemma 4 и движок llama.cpp с CUDA загружаются отдельно. Нужна совместимая видеокарта NVIDIA."
        };
        let space = if info.engine_remaining > 0 {
            format!(
                "Скачать {}, включая движок {}. Свободное место для установки — {}.",
                size(info.remaining),
                size(info.engine_remaining),
                size(info.need)
            )
        } else {
            format!(
                "Скачать {}. Свободное место для установки — {}.",
                size(info.remaining),
                size(info.need)
            )
        };
        below = below
            .push(t("Скачать из интернета?").font(SEMI))
            .push(hint(terms))
            .push(t(space));
        end.push(press("Отмена", event(Pack::Dismiss)).flat().into());
        end.push(
            press(
                "Скачать и установить",
                event(Pack::Start(id, Operation::Install)),
            )
            .main()
            .when(idle && m.free.is_none_or(|free| free >= info.need))
            .into(),
        );
    } else if m.confirm == Some(id) {
        below = below.push(
            hint(format!(
                "Удалить {}? Чтобы вернуть модель, её нужно будет скачать снова.",
                size(info.bytes)
            ))
            .color(BAD),
        );
        end.push(
            press("Удалить", event(Pack::Start(id, Operation::Remove)))
                .red()
                .when(idle)
                .into(),
        );
        end.push(press("Отмена", event(Pack::Dismiss)).into());
    } else {
        if used {
            end.push(hint("В работе").color(ORANGE).into());
        } else if info.failed || info.invalid {
            end.push(hint("Файлы повреждены").color(BAD).into());
        } else if info.complete {
            end.push(good("Установлена"));
        } else if info.present {
            end.push(hint("Остановлено").into());
        }
        if info.complete || info.failed {
            end.push(
                press("Проверить", event(Pack::Start(id, Operation::Verify)))
                    .flat()
                    .when(idle)
                    .into(),
            );
        } else if !info.invalid {
            let vad = m.add_vad(id);
            let need = info.need
                + if vad {
                    Id::Silero.assets()[0].file.size
                } else {
                    0
                };
            let enough = m.free.is_none_or(|free| free >= need);
            if !enough {
                below =
                    below.push(hint(format!("Нужно {} свободного места", size(need))).color(BAD));
            }
            end.push(
                press(
                    if info.present {
                        "Продолжить"
                    } else {
                        "Установить"
                    },
                    event(if id.needs_consent() {
                        Pack::AskInstall(id)
                    } else {
                        Pack::Start(id, Operation::Install)
                    }),
                )
                .icon(Icon::Down)
                .when(idle && enough)
                .into(),
            );
        }
        if info.present || info.complete {
            end.push(
                press("Удалить", event(Pack::Ask(id)))
                    .red()
                    .when(idle)
                    .into(),
            );
        }
        if let Some((_, result)) = m.notice.filter(|(i, _)| *i == id) {
            below = below.push(match result {
                Ok(v) => hint(v).color(OK),
                Err(v) => hint(v).color(BAD),
            });
        }
    }
    item(
        name(id.label()),
        Some(below.into()),
        end,
        split(app) || m.confirm_install == Some(id),
    )
}
pub fn models(app: &App) -> Vec<El<'_>> {
    let m = &app.session.models;
    let again = Message::Models(Pack::Open(m.speech));
    let mut right: Vec<El<'_>> = Vec::new();
    if let Some(free) = m.free {
        right.push(hint(format!("Свободно на диске {}", size(free))).into());
    }
    right.push(press("Обновить", again).icon(Icon::Again).into());
    let mut all = vec![ends(
        segments(
            &m.speech,
            [(true, "Распознавание", None), (false, "Перевод", None)],
            |v| Some(Message::Models(Pack::Open(v))),
        ),
        wrapped(right),
        split(app),
    )];
    if let Some(a) = &m.active
        && a.id.local().is_none() != m.speech
    {
        all.push(
            hint(format!(
                "На соседней вкладке сейчас загружается или проверяется {}.",
                a.id.label()
            ))
            .into(),
        );
    }
    all.push(card(
        None,
        m.rows
            .iter()
            .filter(|(id, _)| id.local().is_none() == m.speech)
            .map(|(id, info)| model(app, *id, info))
            .collect(),
    ));
    all
}

pub fn updates(app: &App) -> Vec<El<'_>> {
    let u = &app.updates;
    let event = |e| Message::Updates(e);
    let found = u.rows.iter().filter(|r| r.bytes > 0).count();
    let total = u.rows.iter().fold(0u64, |n, r| n.saturating_add(r.bytes));
    let title = if u.app.problem.is_some() && u.error {
        "Установка не завершена".to_owned()
    } else if u.busy {
        "Идёт работа с компонентами".to_owned()
    } else if u.restart {
        "Обновление готово".into()
    } else if found > 0 {
        format!("Есть обновления: {found}")
    } else if u.error {
        "Проверить не удалось".into()
    } else if u.status == "Проверка ещё не запускалась." {
        "Проверка обновлений".into()
    } else if u.partial_check() {
        "Проверены доступные источники".into()
    } else if u.app.details().is_some() {
        "Компоненты актуальны".into()
    } else {
        "Новых версий нет".into()
    };
    let mut below = Column::new().spacing(6);
    if u.restart {
        below = below.push(hint(
            "Изменения вступят в силу при следующем запуске OPvid.",
        ));
    }
    if !u.status.is_empty() {
        let status = u
            .status
            .split(" · ")
            .map(crate::i18n::tr)
            .collect::<Vec<_>>()
            .join(" ");
        below = below.push(hint(status).color(if u.error { BAD } else { MUTE }));
    } else if found > 0 {
        below = below.push(hint(format!("Загрузка {}", size(total))));
    }
    if let Some((done, all)) = u.progress.filter(|p| u.busy && p.1 > 0) {
        below = below
            .push(hint(format!("{} из {}", size(done), size(all))))
            .push(container(meter(done.min(all) as f32 / all as f32 * 100., 6.)).max_width(340));
    }
    let mut end: Vec<El<'_>> = Vec::new();
    if u.busy {
        end.push(
            press("Остановить", event(New::Cancel))
                .icon(Icon::Stop)
                .into(),
        );
    } else if !u.app.waiting() {
        end.push(
            press("Проверить сейчас", event(New::Check))
                .icon(Icon::Again)
                .into(),
        );
        if u.rollback {
            end.push(press("Откатить", event(New::Rollback)).flat().into());
        }
        if found > 0 && !u.restart {
            end.push(
                press(
                    if u.rows.first().is_some_and(|r| r.bytes > 0) {
                        "Обновить всё"
                    } else {
                        "Обновить компоненты"
                    },
                    event(New::Install(None)),
                )
                .main()
                .into(),
            );
        }
    }
    let mut all = vec![];
    if let Some(details) = u.app.details() {
        all.push(card(
            None,
            vec![item(
                name(format!("OPvid Studio  {}", details.version)),
                Some(
                    hint(format!(
                        "{}  ·  {}",
                        crate::i18n::tr(format!(
                            "Установлена версия {}",
                            env!("CARGO_PKG_VERSION")
                        )),
                        crate::i18n::tr(size(details.bytes)),
                    ))
                    .into(),
                ),
                vec![
                    press(
                        "Обновить OPvid",
                        event(New::Release(crate::updates::Decision::Review)),
                    )
                    .main()
                    .when(!u.busy && !u.app.pending())
                    .into(),
                ],
                split(app),
            )],
        ));
    }
    all.push(card(
        None,
        vec![
            item(name(title), Some(below.into()), end, split(app)),
            item(
                name("Проверять обновления автоматически"),
                Some(hint("При запуске и каждый час. Установка только с вашего согласия.").into()),
                vec![switch(u.auto, "", event(New::Auto(!u.auto)))],
                false,
            ),
        ],
    ));
    let rows: Vec<_> = u
        .rows
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 0 || u.app.details().is_none())
        .map(|(i, r)| {
            let use_for = match r.name {
                "yt-dlp" => "Скачивание с сайтов",
                "Deno" => "Помогает читать страницы YouTube",
                "FFmpeg и ffprobe" => "Собирает видео и звук",
                "Whisper CPU" => "Распознавание на процессоре",
                "Whisper CUDA" => "Распознавание на видеокарте",
                "llama.cpp" => "Перевод моделями Gemma",
                "CTranslate2" => "Перевод моделью NLLB",
                "Qwen Code" => "Вход в Qwen",
                _ => "",
            };
            let version = plain(&r.installed);
            let version = if version
                .trim_start_matches('b')
                .starts_with(|c: char| c.is_ascii_digit())
            {
                format!("Версия {version}")
            } else {
                version
            };
            let below = if use_for.is_empty() {
                version
            } else {
                format!("{}. {}", crate::i18n::tr(use_for), crate::i18n::tr(version))
            };
            let mut end: Vec<El<'_>> = vec![
                hint(if r.available.is_empty() || r.available == "Актуально" {
                    "Новых версий нет".into()
                } else if r.available == "—" {
                    match r.installed.as_str() {
                        "Отсутствует" | "Недоступен" => String::new(),
                        _ if i == 0 => String::new(),
                        _ => "Входит в сборку".into(),
                    }
                } else if r.bytes > 0 {
                    format!("{}, {}", plain(&r.available), size(r.bytes))
                } else {
                    plain(&r.available)
                })
                .into(),
            ];
            if r.bytes > 0 && !u.restart {
                end.push(
                    press("Обновить", event(New::Install(Some(i))))
                        .when(!u.busy && !u.app.pending())
                        .into(),
                );
            }
            let title = if i == 0 { "OPvid Studio" } else { r.name };
            item(name(title), Some(hint(below).into()), end, split(app))
        })
        .collect();
    if !rows.is_empty() {
        all.push(card(Some("Компоненты"), rows));
    }
    all
}

/// "19:42" for today, "28.12, 19:42" for other days.
fn moment(value: &str) -> String {
    let today = crate::diagnostics::Entry::new(
        crate::diagnostics::Area::Checks,
        crate::diagnostics::Outcome::Done,
        None,
    )
    .time();
    let clock = value.get(12..17).unwrap_or_default();
    if value.get(..10) == today.get(..10) {
        clock.to_owned()
    } else {
        format!("{}, {clock}", value.get(..5).unwrap_or_default())
    }
}
fn events<'a>(
    rows: impl Iterator<Item = &'a crate::diagnostics::Entry>,
    empty: &'static str,
) -> El<'a> {
    let mut list: Vec<El<'a>> = rows
        .map(|e| {
            let problem = e.outcome.problem();
            item(
                t(e.detail())
                    .font(SEMI)
                    .color(if problem { BAD } else { INK }),
                Some(hint(e.title().replace("  #", &crate::i18n::tr(", задача "))).into()),
                vec![hint(moment(&e.time())).into()],
                false,
            )
        })
        .collect();
    if list.is_empty() {
        list.push(container(hint(empty)).padding([14, 0]).into());
    }
    card(None, list)
}
pub fn diagnostics(app: &App) -> Vec<El<'_>> {
    let d = &app.diagnostics;
    let log = &app.session.engine.log;
    let event = |e| Message::Diagnostics(e);
    let ready = !d.checks.is_empty();
    let mut all = vec![ends(
        segments(
            &d.tab,
            [
                (Tab::All, "События", None),
                (Tab::Problems, "Требуют внимания", None),
                (Tab::Checks, "Компоненты", None),
            ],
            |v| Some(event(Log::Tab(v))),
        ),
        wrapped(vec![
            press("Скопировать отчёт", event(Log::Copy))
                .icon(Icon::Copy)
                .when(ready)
                .into(),
            press("Сохранить", event(Log::Save))
                .icon(Icon::Down)
                .when(ready && !d.saving)
                .into(),
        ]),
        app.viewport.width < 1180.,
    )];
    if !log.persistent {
        all.push(note(
            Icon::Alert,
            t("Журнал хранится только до закрытия программы."),
            Tone::Bad,
        ));
    }
    if d.tab == Tab::Checks {
        let mut rows: Vec<El<'_>> = d
            .checks
            .iter()
            .map(|c| {
                item(
                    name(plain(c.name)),
                    Some(hint(plain(c.detail)).into()),
                    vec![if c.ok {
                        hint("В порядке").color(OK).into()
                    } else {
                        hint("Требует внимания").color(BAD).into()
                    }],
                    false,
                )
            })
            .collect();
        if rows.is_empty() {
            rows.push(
                container(hint("Проверяю компоненты…"))
                    .padding([14, 0])
                    .into(),
            );
        }
        all.push(card(None, rows));
    } else {
        let only = d.tab == Tab::Problems;
        let limit = 30 + d.extra;
        let fits = |e: &&crate::diagnostics::Entry| !only || e.outcome.problem();
        all.push(events(
            log.rows.iter().filter(fits).take(limit),
            if only {
                "Замечаний нет."
            } else {
                "Событий пока нет."
            },
        ));
        if log.rows.iter().filter(fits).count() > limit {
            all.push(wrapped(vec![
                press("Показать ещё", event(Log::More)).into(),
            ]));
        }
    }
    let console = d.console.is_some();
    all.push(wrapped(vec![
        press(
            if d.running {
                "Проверяю…"
            } else {
                "Проверить снова"
            },
            event(Log::Check),
        )
        .icon(Icon::Again)
        .when(!d.running)
        .into(),
        press("Очистить журнал", event(Log::Ask))
            .icon(Icon::Trash)
            .red()
            .when(!log.rows.is_empty())
            .into(),
        switch(console, "Окно консоли", event(Log::Console(!console))),
    ]));
    if let Some(value) = d.notice {
        all.push(hint(value).color(INK).into());
    }
    all.push(hint("В отчёт не попадают имена файлов, ссылки, ключи и тексты.").into());
    all
}
/// A separate window with the last events.
pub fn console(app: &App) -> El<'_> {
    let status = match &app.work.active {
        Some(a) => format!("{}, {}%", a.title(), a.shown.round()),
        None => "Очередь свободна".to_owned(),
    };
    boxed(
        column![
            row![
                container(head("Консоль OPvid", 20.)).width(Fill),
                hint(status)
            ]
            .align_y(Center),
            scroll(events(
                app.session.engine.log.rows.iter().take(50),
                "Событий пока нет."
            ))
            .height(Fill)
        ]
        .spacing(14),
        BG,
        0.,
    )
    .padding(18)
    .width(Fill)
    .height(Fill)
    .into()
}

pub fn mcp(app: &App) -> Vec<El<'_>> {
    let s = &app.session.mcp;
    let g = &s.draft.grants;
    let event = |e| Message::Mcp(e);
    let on = s.draft.enabled;
    let status = if s.loading {
        "Читаю разрешения…"
    } else if s.saved.is_none() {
        "Разрешения не прочитаны, проверьте доступ к профилю"
    } else if on {
        "Включён"
    } else {
        "Выключен"
    };
    let mut access: Vec<El<'_>> = Vec::new();
    if s.saved.is_none() && !s.loading {
        access.push(press("Повторить", open(Page::Mcp)).into());
    }
    access.push(switch(
        on,
        "",
        (s.editable() && (on || !s.changed())).then(|| event(Grant::Enable(!on))),
    ));
    let mut all = vec![
        t("Другие программы могут поручать OPvid работу по протоколу MCP. Разрешите только то, что нужно.")
            .into(),
        card(
            None,
            vec![
                item(
                    name("Доступ внешних программ"),
                    Some(hint(status).into()),
                    access,
                    false,
                ),
                item(
                    name("Путь для подключения"),
                    Some(if !s.loading && !s.installed {
                        hint("Рядом с OPvid нет файла opvid2-mcp.exe").color(BAD).into()
                    } else {
                        line(s.executable.as_str()).size(SMALL).color(MUTE).into()
                    }),
                    vec![
                        press(
                            if s.copied {
                                "Путь скопирован"
                            } else {
                                "Копировать путь"
                            },
                            event(Grant::Copy),
                        )
                        .icon(Icon::Copy)
                        .when(!s.executable.is_empty())
                        .into(),
                    ],
                    split(app),
                ),
            ],
        ),
    ];
    if let Some(Err(e)) = s.notice {
        all.push(note(Icon::Alert, t(e), Tone::Bad));
    }
    if !on {
        return all;
    }
    all.push(segments(
        &s.tab,
        [
            (Rights::Files, "Файлы", None),
            (Rights::Network, "Сеть и облако", None),
            (Rights::Management, "Модели и настройки", None),
        ],
        |v| Some(event(Grant::Tab(v))),
    ));
    let own = s.scope == Scope::Folder;
    if s.tab == Rights::Files {
        let mut line_ = vec![segments(
            &s.scope,
            [
                (Scope::Studio, "Папки OPvid", None),
                (Scope::Folder, "Отдельная папка", None),
            ],
            |v| Some(event(Grant::Scope(v))),
        )];
        if own {
            line_.push(
                press("Выбрать папку", event(Grant::Choose))
                    .icon(Icon::Folder)
                    .when(s.editable())
                    .into(),
            );
            if g.folder.is_some() {
                line_.push(press("Сбросить", event(Grant::ClearFolder)).flat().into());
            }
        }
        all.push(wrapped(line_));
        if own {
            all.push(match &g.folder {
                Some(p) => path(Icon::Folder, p.display().to_string()),
                None => {
                    hint("Выберите папку, после этого можно разрешить действия с файлами.").into()
                }
            });
        } else {
            let current = Grants::studio_paths(&app.session.prefs);
            let approved = g.studio.as_ref();
            if let Some(dirs) = approved.or(current.as_ref()) {
                let mut names: Vec<String> = Vec::new();
                for d in dirs.iter() {
                    let v = d.display().to_string();
                    if !names.contains(&v) {
                        names.push(v);
                    }
                }
                all.push(path(Icon::Folder, names.join(", ")));
            } else {
                all.push(
                    hint("Не удалось определить папки OPvid. Проверьте раздел «Папки».")
                        .color(BAD)
                        .into(),
                );
            }
            if approved.is_some() && current.is_some() && approved != current.as_ref() {
                all.push(note(
                    Icon::Info,
                    column![
                        t("Папки OPvid изменились. Внешним программам пока открыты прежние."),
                        container(wrapped(vec![
                            press("Обновить разрешение", event(Grant::RefreshStudio)).into()
                        ]))
                        .padding(Padding::ZERO.top(10))
                    ],
                    Tone::Plain,
                ));
            }
        }
    }
    let rights: &[(Right, bool, &str)] = match s.tab {
        Rights::Files => &[
            (Right::Inspect, g.inspect, "Смотреть сведения о файлах"),
            (Right::ReadResults, g.read_results, "Читать результаты"),
            (Right::Export, g.export, "Экспортировать"),
            (Right::Convert, g.convert, "Конвертировать"),
            (Right::Transcribe, g.transcribe, "Распознавать речь"),
            (Right::Translate, g.translate, "Переводить"),
            (Right::Download, g.download, "Скачивать по ссылке"),
            (Right::YoutubeAccess, g.youtube_access, "Доступ к YouTube"),
            (Right::Instruction, g.instruction, "Своя инструкция"),
        ],
        Rights::Network => &[
            (Right::Network, g.network, "Выход в сеть"),
            (Right::Cloud, g.cloud, "Облачные переводчики"),
        ],
        Rights::Management => &[
            (Right::Models, g.models, "Смотреть модели"),
            (Right::Catalogs, g.catalogs, "Обновлять каталоги"),
            (Right::Install, g.install, "Устанавливать модели"),
            (Right::Remove, g.remove, "Удалять модели"),
            (Right::Settings, g.settings, "Читать настройки"),
            (Right::Modify, g.modify, "Менять настройки"),
        ],
    };
    let mut marks: Vec<El<'_>> = rights
        .iter()
        .map(|&(right, value, label)| {
            let mark = check(
                value,
                label.to_owned(),
                s.available(right)
                    .then(|| event(Grant::Grant(right, !value))),
            );
            match requires(right).filter(|_| !s.available(right) && s.editable()) {
                Some(why) => tip(mark, why),
                None => mark,
            }
        })
        .collect();
    if s.tab == Rights::Management {
        marks.push(check(
            s.draft.diagnostics,
            "Проверять компоненты",
            s.editable()
                .then(|| event(Grant::Diagnostics(!s.draft.diagnostics))),
        ));
    }
    let mut content =
        Column::new()
            .spacing(14)
            .push(grid(marks, settings::width(app) - 36., 200., 16.));
    if s.tab == Rights::Network {
        let mut limit = entry("20000", &s.limit);
        if g.cloud && s.editable() {
            limit = limit.on_input(|v| Message::Mcp(Grant::Limit(v)));
        }
        content = content
            .push(
                container(field(
                    "Не больше знаков в облако за раз",
                    limit,
                    Some("От 1 до 50 000".into()),
                ))
                .max_width(320),
            )
            .push(hint(
                "Облачный перевод расходует ваши лимиты и деньги. Для него нужны выход в сеть и право «Переводить».",
            ));
    }
    all.push(
        boxed(content, PANEL, 14.)
            .padding([14, 18])
            .width(Fill)
            .into(),
    );
    let changed = s.editable() && s.changed();
    all.push(wrapped(vec![
        press(
            if s.saving {
                "Сохраняю…"
            } else {
                "Сохранить права"
            },
            event(Grant::Save),
        )
        .big()
        .when(changed && !s.invalid_limit())
        .into(),
        press("Отменить изменения", event(Grant::Discard))
            .big()
            .flat()
            .when(changed)
            .into(),
    ]));
    all.push(if s.invalid_limit() {
        hint("Укажите предел от 1 до 50 000 знаков на вкладке «Сеть и облако».")
            .color(BAD)
            .into()
    } else if let (Some(Ok(v)), false) = (s.notice, changed) {
        hint(v).color(OK).into()
    } else {
        hint("Права меняются только этой кнопкой. Остальные настройки сохраняются сразу.").into()
    });
    all
}
fn requires(right: Right) -> Option<&'static str> {
    Some(match right {
        Right::ReadResults => "Сначала разрешите действие, которое создаёт результаты",
        Right::YoutubeAccess => "Нужны «Папки OPvid» и право «Скачивать по ссылке»",
        Right::Instruction => "Нужны «Папки OPvid» и право «Переводить»",
        Right::Cloud => "Нужны «Выход в сеть» и право «Переводить»",
        Right::Catalogs | Right::Install => "Нужны «Смотреть модели» и «Выход в сеть»",
        Right::Remove => "Нужно право «Смотреть модели»",
        Right::Modify => "Нужно право «Читать настройки»",
        Right::Network | Right::Models | Right::Settings => return None,
        _ => "Сначала выберите папку",
    })
}
