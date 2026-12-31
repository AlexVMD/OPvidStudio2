//! Windows above the page and short messages.
use super::*;
use crate::updates::{Decision, Event as Update, Phase};
use crate::work::{Dialog, Erasing, Kind, Material, Saving, Stage, Toast, folder};
use iced::widget::column;
use iced::widget::{Column, Row, mouse_area, opaque, text};

fn dim<'a>(content: impl Into<El<'a>>) -> iced::widget::Container<'a, Message> {
    container(content)
        .center(Fill)
        .padding(16)
        .style(|_| fill(iced::Color::from_rgba8(18, 16, 15, 0.85), 0.))
}
fn window<'a>(content: Vec<El<'a>>, close: Message) -> El<'a> {
    let card = boxed(
        scroll(
            Column::from_vec(content)
                .spacing(14)
                .width(Fill)
                .padding([22, 24]),
        ),
        PANEL,
        14.,
    )
    .width(Fill)
    .max_width(560);
    opaque(mouse_area(dim(opaque(card))).on_press(close))
}
pub fn toast(toast: &Toast) -> El<'_> {
    let mut line = Row::new()
        .spacing(16)
        .align_y(Center)
        .push(t(toast.text.as_str()).font(SEMI).color(BG));
    if toast.undo {
        line = line.push(press("Вернуть", go(Do::Undo)).look(Look::Toast));
    }
    container(super::wrap::shadow(
        container(line)
            .padding(
                Padding::new(10.)
                    .left(18)
                    .right(if toast.undo { 12 } else { 18 }),
            )
            .style(|_| fill(INK, 10.)),
        10.,
    ))
    .align_x(Center)
    .align_bottom(Fill)
    .width(Fill)
    .padding(Padding::new(14.).bottom(84))
    .into()
}
pub fn landing<'a>() -> El<'a> {
    let text = t("Отпустите файл, OPvid сам поймёт, что с ним делать")
        .size(22)
        .font(BOLD)
        .center();
    container(
        stack![
            dim(text).style(|_| fill(iced::Color::from_rgba8(18, 16, 15, 0.85), 14.)),
            dashed(ORANGE, 3.)
        ]
        .width(Fill)
        .height(Fill),
    )
    .padding(8)
    .into()
}
pub fn closing<'a>() -> El<'a> {
    opaque(dim(column![
        head("Завершаю начатую запись", 20.),
        t("Окно закроется само, когда файлы будут в порядке.").color(MUTE)
    ]
    .spacing(8)
    .align_x(Center)))
}
fn table<'a>(rows: Vec<(El<'a>, El<'a>)>) -> El<'a> {
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for (a, b) in rows {
        left.push(container(a).center_y(28).into());
        right.push(container(b).center_y(28).into());
    }
    row![
        Column::from_vec(left).spacing(8),
        Column::from_vec(right).spacing(8).width(Fill)
    ]
    .spacing(18)
    .into()
}
fn keys<'a>() -> El<'a> {
    let rows = [
        ("Ctrl+V", "Вставить ссылку из буфера"),
        ("Ctrl+O", "Открыть файл"),
        ("Ctrl+Enter", "Запустить выбранный материал"),
        ("Ctrl+S", "Сохранить результат как"),
        ("Ctrl+F", "Найти материал"),
        ("Ctrl+B", "Скрыть или показать список"),
        ("Esc", "Назад или закрыть"),
        ("F1", "Этот список"),
    ]
    .into_iter()
    .map(|(key, what)| {
        let cap = boxed(text(key).size(13).line_height(1.).font(SEMI), RAISE, 5.).padding([6, 9]);
        (cap.into(), t(what).into())
    })
    .collect();
    window(
        vec![
            head("Сочетания клавиш", 20.).into(),
            table(rows),
            press("Закрыть", go(Do::Help)).big().into(),
        ],
        go(Do::Help),
    )
}
fn save<'a>(app: &'a App, s: &'a Saving) -> El<'a> {
    let both = app.save_source(true).is_some() && app.save_source(false).is_some();
    let what = [(true, "Перевод"), (false, "Исходный текст")];
    let formats = app.save_formats(s.translated);
    let choice: El<'a> = if both {
        select(
            what.map(|(v, name)| Item(v, name.to_owned())).into(),
            &s.translated,
            Fill,
            |v| go(Do::SaveWhat(v)),
        )
    } else {
        locked(what[usize::from(!s.translated)].1, Fill)
    };
    let mut all: Vec<El<'a>> = vec![
        head("Сохранить как", 20.).into(),
        field(
            "Имя файла",
            entry("Имя файла", &s.name)
                .on_input(|v| go(Do::SaveName(v)))
                .on_submit(go(Do::SaveNow)),
            app.save_folder().map(|p| {
                format!(
                    "Папка: {}. Если имя занято, OPvid добавит номер.",
                    p.display()
                )
            }),
        ),
        row![
            field("Что сохранить", choice, None),
            field(
                "Формат",
                if formats.len() == 1 {
                    locked(formats[0].label(), Fill)
                } else {
                    select(forms::formats(formats), &s.format, Fill, |v| {
                        go(Do::SaveFormat(v))
                    })
                },
                None
            )
        ]
        .spacing(16)
        .into(),
    ];
    if let Some(e) = &s.error {
        all.push(t(e.as_str()).color(BAD).into());
    }
    all.push(wrapped(vec![
        press("Сохранить", go(Do::SaveNow))
            .main()
            .when(!s.name.trim().is_empty())
            .into(),
        press("Отмена", go(Do::CloseDialog)).big().into(),
        press(
            if s.naming.is_some() {
                "Подбираю имя…"
            } else {
                "Вернуть предложенное имя"
            },
            go(Do::Propose),
        )
        .flat()
        .when(s.naming.is_none())
        .into(),
    ]));
    window(all, go(Do::CloseDialog))
}
fn info<'a>(app: &'a App, m: &'a Material) -> El<'a> {
    let raw = |v: String| {
        El::from(
            text(v)
                .size(BODY)
                .line_height(LH)
                .wrapping(text::Wrapping::WordOrGlyph),
        )
    };
    let long = |v: String| El::from(t(v).wrapping(text::Wrapping::WordOrGlyph));
    let mut rows: Vec<(&str, El<'a>)> = vec![(
        "Источник",
        long(match (&m.link, m.site.as_str()) {
            (Some(link), site) => format!("{site}, {link}"),
            (None, site) => site.to_owned(),
        }),
    )];
    let first = m.made[0]
        .as_ref()
        .map(|f| f.path.clone())
        .or(m.source.clone());
    let prefs = &app.session.prefs;
    let place = |made: Option<std::path::PathBuf>, stage| {
        made.or_else(|| folder(m, stage, prefs))
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    };
    rows.push((
        if first.is_some() {
            "Файл"
        } else {
            "Папка"
        },
        raw(place(first, Stage::Video)),
    ));
    if m.kind == Kind::Link && m.output() < 2 {
        let c = m.conversion;
        rows.push((
            "Обработка",
            long(format!(
                "{}, {}, звук: {}",
                c.container,
                crate::i18n::tr(c.mode).to_lowercase(),
                crate::i18n::tr(c.audio).to_lowercase()
            )),
        ));
    }
    if m.kind != Kind::Doc && !m.absent(Stage::Text) {
        rows.push((
            "Распознавание",
            long(format!(
                "{}, {}, {}",
                forms::model_name(m.speech.model),
                crate::i18n::tr(forms::engine_name(if m.speech.is_tinyasr() {
                    "CPU"
                } else {
                    m.speech.engine
                }))
                .to_lowercase(),
                m.text_format.label()
            )),
        ));
        if let Some(made) = &m.made[1] {
            rows.push(("Текст", raw(made.path.display().to_string())));
        }
    }
    if !m.absent(Stage::Translation) {
        rows.push((
            "Перевод",
            long(format!(
                "{}, {}, {}",
                system::provider_name(prefs),
                crate::i18n::lower(true, m.to),
                crate::i18n::tr(m.config(prefs).style).to_lowercase()
            )),
        ));
        if let Some(made) = &m.made[2] {
            rows.push(("Файл перевода", raw(made.path.display().to_string())));
        }
    }
    let mut body = Column::new().spacing(8);
    for (name, value) in rows {
        body = body.push(
            row![
                container(bold(name)).width(130),
                container(value).width(Fill)
            ]
            .spacing(18),
        );
    }
    window(
        vec![
            head("Параметры и пути", 20.).into(),
            body.into(),
            press("Закрыть", go(Do::CloseDialog)).big().into(),
        ],
        go(Do::CloseDialog),
    )
}
fn erase<'a>(e: &'a Erasing) -> El<'a> {
    const SHOWN: usize = 6;
    let mut files = Column::new().spacing(8);
    for path in e.files.iter().take(SHOWN) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let dir = path.parent().unwrap_or(path).display();
        files = files.push(column![
            raw_line(name.into_owned()).font(SEMI),
            raw_line(dir.to_string()).size(SMALL).color(MUTE)
        ]);
    }
    if e.files.len() > SHOWN {
        files = files.push(hint(format!("И ещё {}", e.files.len() - SHOWN)));
    }
    let mut rest = "Файлы удалятся навсегда, мимо корзины Windows, вместе с записью в списке. Копии, сделанные через «Сохранить как», останутся.".to_owned();
    if e.own {
        rest.push_str(" Ваш исходный файл тоже останется.");
    }
    window(
        vec![
            head("Удалить с компьютера?", 20.).into(),
            text(e.title.as_str()).size(BODY).font(SEMI).into(),
            files.into(),
            hint(rest).into(),
            wrapped(vec![
                press("Удалить навсегда", go(Do::Erase)).big().red().into(),
                press("Только из списка", go(Do::RemoveEntry)).big().into(),
                press("Отмена", go(Do::CloseDialog)).big().into(),
            ]),
        ],
        go(Do::CloseDialog),
    )
}
fn decide(value: Decision) -> Message {
    Message::Updates(Update::Release(value))
}

pub(super) fn queued_update<'a>() -> El<'a> {
    boxed(
        row![
            icon(Icon::Down, ORANGE),
            t("Когда задачи завершатся, OPvid закроется для обновления.")
                .width(Fill)
                .color(RUN_INK),
            press("Отменить", decide(Decision::Cancel))
        ]
        .align_y(Center)
        .spacing(12),
        RUN,
        0.,
    )
    .padding([8, 14])
    .width(Fill)
    .into()
}

fn release(app: &App) -> Option<El<'_>> {
    let u = &app.updates;
    if u.app.closing.is_some() {
        let resume = decide(Decision::Later);
        return Some(window(
            vec![
                head("Отменить обновление и выйти?", 20.).into(),
                t("Если закрыть OPvid, текущие задачи остановятся. Новую версию можно будет установить позже.").into(),
                wrapped(vec![
                    press("Остаться", resume.clone()).main().into(),
                    press("Отменить и выйти", decide(Decision::CloseNow)).red().into(),
                ]),
            ],
            resume,
        ));
    }
    let details = u.app.details()?;
    let confirm = u.app.phase == Phase::Confirm;
    let preparing = u.app.phase == Phase::Preparing;
    let blocked = app.release_blocked();
    let heading = match u.app.phase {
        Phase::Confirm => "Настройки изменятся",
        Phase::Preparing => "Обновление OPvid Studio",
        _ => "Доступна новая версия",
    };
    let version = format!(
        "OPvid Studio  {} → {}  ·  {}",
        env!("CARGO_PKG_VERSION"),
        details.version,
        crate::i18n::tr(system::size(details.bytes))
    );
    let title = row![
        logo(),
        column![head(heading, 21.), hint(version).color(ORANGE)]
            .spacing(4)
            .width(Fill)
    ]
    .spacing(14)
    .align_y(Center);
    let mut content = vec![title.into()];
    let mut actions: Vec<El<'_>> = Vec::new();
    if preparing {
        content.push(t(u.status.as_str()).into());
        if let Some((done, total)) = u.progress.filter(|p| p.1 > 0) {
            let ratio = done.min(total) as f32 / total as f32;
            content.push(meter(100. * ratio, 6.));
            content.push(hint(format!("{} из {}", system::size(done), system::size(total))).into());
        }
        actions.push(press("Отменить", Message::Updates(Update::Cancel)).into());
    } else {
        if details.offline {
            content.push(
                hint("Сведения из сохранённого каталога. Для загрузки нужен интернет.").into(),
            );
        }
        if !confirm {
            content.push(bold("Что нового").into());
            // Signed release notes are already localized. Render plain text only.
            content.push(
                container(scroll(text(details.notes).size(BODY).line_height(LH)))
                    .max_height((app.viewport.height - 360.).clamp(96., 240.))
                    .width(Fill)
                    .into(),
            );
        }
        let consequence = if confirm {
            "Новая версия несовместима с частью настроек. После установки потребуется снова войти в аккаунты и настроить приложение. Продолжить?"
        } else if details.reset {
            "После обновления потребуется повторный вход и настройка приложения."
        } else {
            "OPvid закроется для установки. Ваши настройки сохранятся."
        };
        content.push(
            boxed(
                row![
                    icon(
                        if details.reset {
                            Icon::Alert
                        } else {
                            Icon::Info
                        },
                        if details.reset { BAD } else { MUTE }
                    ),
                    t(consequence).width(Fill)
                ]
                .spacing(10),
                if details.reset { ALARM } else { SIDE },
                10.,
            )
            .padding(12)
            .width(Fill)
            .into(),
        );
        if blocked {
            content.push(hint("OPvid дождётся завершения задач и закроется для установки.").into());
        } else if details.reset {
            content.push(hint("Для установки OPvid закроется.").into());
        }
        if let Some(error) = u.app.problem {
            content.push(t(error).color(BAD).into());
        }
        let (label, action) = if confirm {
            ("Подтвердить обновление", Decision::Confirm)
        } else if blocked && !details.reset {
            ("Обновить после очереди", Decision::Accept)
        } else {
            ("Обновить", Decision::Accept)
        };
        actions.push(press(label, decide(action)).main().into());
        actions.push(press("Позже", decide(Decision::Later)).big().into());
        if !confirm {
            actions.push(
                press("Пропустить версию", decide(Decision::Skip))
                    .flat()
                    .into(),
            );
        }
    }
    content.push(wrapped(actions));
    Some(window(content, decide(Decision::Later)))
}

pub fn dialog(app: &App) -> Option<El<'_>> {
    if app.release_dialog() {
        return release(app);
    }
    if app.work.help {
        return Some(keys());
    }
    if app.diagnostics.confirm {
        use crate::diagnostics::Event as E;
        let close = Message::Diagnostics(E::Dismiss);
        return Some(window(
            vec![
                head("Очистить журнал?", 20.).into(),
                t("Удалятся записи о событиях. Материалы и файлы останутся.").into(),
                wrapped(vec![
                    press("Очистить журнал", Message::Diagnostics(E::Clear))
                        .big()
                        .red()
                        .into(),
                    press("Отмена", close.clone()).big().into(),
                ]),
            ],
            close,
        ));
    }
    Some(match app.work.dialog.as_ref()? {
        Dialog::Save(s) => save(app, s),
        Dialog::Erase(e) => erase(e),
        Dialog::Info => info(app, app.work.current()?),
        Dialog::Find => window(
            vec![
                head("Найти исходный файл", 20.).into(),
                t("Если вы переместили файл, укажите новое место. OPvid сверит его содержимое и продолжит с того же этапа.")
                    .into(),
                wrapped(vec![
                    press("Указать файл", go(Do::PickSource)).main().into(),
                    press("Отмена", go(Do::CloseDialog)).big().into(),
                ]),
            ],
            go(Do::CloseDialog),
        ),
    })
}
