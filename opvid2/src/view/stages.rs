//! The panel below the chain: video, text, translation.
use super::*;
use crate::{
    download::{AUDIO, BROWSERS, OUTPUTS},
    profile::Choice,
    work::{Kind, MISSING, Material, Stage, State, folder, translation_config, video_note},
};
use iced::widget::column;
use iced::widget::{Column, Row, scrollable};

fn buttons<'a>(items: Vec<El<'a>>) -> El<'a> {
    container(wrapped(items))
        .padding(Padding::ZERO.top(10))
        .into()
}
pub fn panel<'a>(app: &'a App, m: &'a Material) -> Vec<El<'a>> {
    match app.work.clip {
        Stage::Video => video(app, m),
        Stage::Text => text(app, m),
        Stage::Translation => translation(app, m),
    }
}
/// Two buttons for a file on the disk.
fn file<'a>(path: &std::path::Path) -> Vec<El<'a>> {
    vec![
        glyph(
            Icon::Open,
            "Открыть",
            false,
            Look::Raise,
            go(Do::Open(path.to_owned())),
        ),
        glyph(
            Icon::Folder,
            "Показать в папке",
            false,
            Look::Raise,
            go(Do::Reveal(path.to_owned())),
        ),
    ]
}
fn fault<'a>(app: &App, m: &Material, reason: &str) -> Vec<El<'a>> {
    if m.kind == Kind::Link && m.login_needed() {
        let access = &app.session.prefs.access;
        let browser = if crate::download::has_firefox() {
            BROWSERS[2]
        } else {
            access.browser
        };
        return vec![
            note(
                Icon::Alert,
                column![
                    bold("YouTube просит войти в аккаунт"),
                    t(
                        "Без входа это видео не отдаёт форматы. OPvid может взять вход из браузера, пароль ему не нужен."
                    ),
                    buttons(vec![
                        press(format!("Взять вход из {browser}"), go(Do::SignIn(browser)))
                            .main()
                            .into(),
                        press("Повторить без входа", go(Do::Anonymous))
                            .look(Look::Alarm)
                            .into(),
                        press("Другие способы", open(Page::Youtube))
                            .look(Look::Alarm)
                            .into(),
                    ])
                ],
                Tone::Bad,
            ),
            hint(format!("Ответ сайта: {reason}")).into(),
        ];
    }
    let mut actions: Vec<El<'a>> = vec![press("Повторить", go(Do::Retry)).look(Look::Alarm).into()];
    if m.kind == Kind::Link {
        actions.push(
            press("Доступ к YouTube", open(Page::Youtube))
                .look(Look::Alarm)
                .into(),
        );
    } else {
        actions.push(
            press("Найти исходный файл", go(Do::FindSource))
                .look(Look::Alarm)
                .into(),
        );
    }
    vec![note(
        Icon::Alert,
        column![
            bold(if m.kind == Kind::Link {
                "Не удалось скачать"
            } else {
                "Файл недоступен"
            }),
            t(reason.to_owned()),
            buttons(actions)
        ],
        Tone::Bad,
    )]
}
fn steps<'a>(percent: f32, split: bool) -> El<'a> {
    let all = [
        (0., 86., "Скачивание"),
        (86., 95., "Сборка"),
        (95., 99., "Проверка"),
        (99., 101., "Сохранение"),
    ];
    all.into_iter()
        .fold(Row::new().spacing(4), |row, (from, to, name)| {
            let done = percent >= to;
            let now = !done && percent >= from;
            let bar: El<'a> = if done {
                boxed(space(), OK, 0.).width(Fill).height(4).into()
            } else {
                let part = if now {
                    ((percent - from) / (to - from) * 1000.) as u16
                } else {
                    0
                };
                let mut bar = Row::new().height(4);
                if part > 0 {
                    bar = bar.push(
                        boxed(space(), ORANGE, 0.)
                            .width(iced::Length::FillPortion(part))
                            .height(4),
                    );
                }
                boxed(
                    bar.push(space().width(iced::Length::FillPortion(1000 - part.min(999)))),
                    BAR,
                    0.,
                )
                .width(Fill)
                .into()
            };
            let label = line(name)
                .size(if split { 12. } else { SMALL })
                .color(if done || now { INK } else { MUTE });
            row.push(
                column![bar, if now { label.font(SEMI) } else { label }]
                    .spacing(9)
                    .width(Fill),
            )
        })
        .into()
}
fn video<'a>(app: &'a App, m: &'a Material) -> Vec<El<'a>> {
    if m.checking.is_some() {
        let link = m.kind == Kind::Link;
        let mut body = column![bold(if link {
            "Проверяю ссылку и доступные форматы"
        } else {
            "Читаю файл"
        })];
        if link {
            body = body
                .push(hint("Можно вставлять следующие ссылки, ждать не нужно."))
                .push(buttons(vec![
                    press("Отменить проверку", go(Do::Forget)).into(),
                ]));
        }
        return vec![note(
            if link { Icon::Link } else { Icon::File },
            body,
            Tone::Plain,
        )];
    }
    let split = tiny(app);
    if let Some(reason) = m.faults[0].as_deref().filter(|_| m.made[0].is_none()) {
        return fault(app, m, reason);
    }
    if m.kind != Kind::Link {
        let Some(path) = m.source.as_deref() else {
            return vec![t(MISSING).into()];
        };
        return vec![
            ends(
                kit::path(Icon::File, path.display().to_string()),
                wrapped(file(path)),
                split,
            ),
            hint("Файл остаётся на своём месте, OPvid его не меняет.").into(),
        ];
    }
    let active = app.work.active.as_ref();
    if m.state(Stage::Video, active) == State::Run {
        let shown = active.map_or(0., |a| a.shown);
        return vec![
            steps(shown, split),
            hint(format!(
                "Параметры зафиксированы на время загрузки: {}",
                video_note(m)
            ))
            .into(),
        ];
    }
    if let Some(made) = &m.made[0] {
        let name = made
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let dir = made
            .path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mut actions = file(&made.path);
        if m.link.is_some() {
            actions.push(
                press("Скачать в другом формате", go(Do::Redo(Stage::Video)))
                    .icon(Icon::Gear)
                    .into(),
            );
            if m.output() != 4 {
                actions.push(
                    press("Скачать обложку", go(Do::Quick(4)))
                        .icon(Icon::Image)
                        .into(),
                );
            }
        }
        return vec![ends(
            column![raw_line(name).font(BOLD), kit::path(Icon::Folder, dir)],
            wrapped(actions),
            split || area(app) < 892.,
        )];
    }
    if m.state(Stage::Video, active) == State::Off {
        return vec![
            column![
                bold("Скачивание выключено"),
                hint("Включите его переключателем на вкладке «Видео».")
            ]
            .into(),
        ];
    }
    choice(app, m)
}
fn choice<'a>(app: &'a App, m: &'a Material) -> Vec<El<'a>> {
    let width = work::room(app);
    let what = m.output();
    let outputs = m.picks.info.as_ref().map(|c| c.outputs());
    let kinds = segments(
        &what,
        [
            (0, "Видео со звуком", Some(Icon::Video)),
            (1, "Без звука", Some(Icon::Mute)),
            (2, "Только аудио", Some(Icon::Audio)),
            (3, "Субтитры", Some(Icon::Cc)),
            (4, "Обложка", Some(Icon::Image)),
        ],
        |k| {
            outputs
                .as_ref()
                .is_some_and(|o| o.contains(&OUTPUTS[k]))
                .then(|| go(Do::What(k)))
        },
    );
    let mut all = vec![kinds];
    if m.picks.info.is_none() {
        all.push(
            row![
                hint("Форматы этой ссылки ещё не прочитаны."),
                press("Проверить ссылку", go(Do::Recheck)).icon(Icon::Again)
            ]
            .spacing(12)
            .align_y(Center)
            .into(),
        );
        return all;
    }
    let tracks = m.picks.choices();
    let track_items = || {
        tracks
            .iter()
            .map(|s| Item(s.clone(), s.display_audio_label()))
            .collect::<Vec<_>>()
    };
    let mut fields: Vec<El<'a>> = Vec::new();
    if matches!(what, 0 | 1)
        && let Some(v) = &m.picks.video
    {
        let items = m
            .picks
            .videos()
            .iter()
            .map(|v| Item(v.clone(), v.to_string()))
            .collect();
        fields.push(field(
            "Качество",
            select(items, v, Fill, |v| go(Do::Quality(v))),
            None,
        ));
    }
    if matches!(what, 0 | 2)
        && let Some(main) = m.picks.audio.first()
    {
        fields.push(field(
            "Звуковая дорожка",
            select_raw(track_items(), main, Fill, |v| go(Do::MainAudio(v))),
            None,
        ));
    }
    if what == 2 {
        fields.push(field(
            "Формат",
            select(names(&AUDIO), &m.picks.ext, Fill, |v| go(Do::Ext(v))),
            None,
        ));
    }
    if what == 3 {
        if let (Some(c), Some(sub)) = (&m.picks.info, &m.picks.sub) {
            fields.push(field(
                "Язык и источник",
                select(
                    c.subs
                        .iter()
                        .map(|s| Item(s.clone(), s.to_string()))
                        .collect(),
                    sub,
                    Fill,
                    |v| go(Do::Caption(v)),
                ),
                None,
            ));
        }
        fields.push(field(
            "Формат",
            select(names(&["srt", "vtt"]), &m.picks.ext, Fill, |v| {
                go(Do::Ext(v))
            }),
            None,
        ));
    }
    all.push(if fields.is_empty() {
        hint("Скачается обложка в наибольшем доступном размере.").into()
    } else {
        forms::gather(fields, width)
    });
    if what == 0 && tracks.len() > 1 {
        let multi = app.work.multi || m.picks.audio.len() > 1;
        let mut more =
            Column::new().push(check(multi, "Добавить ещё дорожки", go(Do::Multi(!multi))));
        if multi {
            let main = m.picks.audio.first();
            let marks = tracks
                .iter()
                .map(|s| {
                    let first = main == Some(s);
                    let mut label = s.display_audio_label();
                    if first {
                        label.push_str(" (основная)");
                    }
                    check(
                        m.picks.audio.contains(s),
                        label,
                        (!first).then(|| go(Do::Track(s.clone()))),
                    )
                })
                .collect();
            more = more.push(
                container(Row::from_vec(marks).spacing(22).wrap().vertical_spacing(6))
                    .padding(Padding::ZERO.top(6).left(29)),
            );
        }
        all.push(more.into());
    }
    if matches!(what, 0 | 1) {
        let mut processing = Column::new().spacing(12).push(link(
            format!(
                "Обработка файла: {}, {}",
                m.conversion.container,
                crate::i18n::lower(false, m.conversion.mode)
            ),
            go(Do::Processing),
        ));
        if app.work.processing {
            processing = processing.push(forms::conversion(m.conversion, width, |c| {
                go(Do::Convert(c))
            }));
        }
        all.push(processing.into());
    }
    let place = folder(m, Stage::Video, &app.session.prefs)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| crate::i18n::tr("Папка не выбрана"));
    // The site chooses the kind of the picture.
    let ending = match what {
        0 | 1 => Some(format!(".{}", m.conversion.container.to_lowercase())),
        2 | 3 => Some(format!(".{}", m.picks.ext)),
        _ => None,
    };
    all.push(forms::gather(
        vec![
            field(
                "Имя файла",
                named(&m.title, &m.name, ending, |v| go(Do::Name(v))),
                None,
            ),
            field(
                "Папка",
                container(ends(
                    kit::path(Icon::Folder, place),
                    press("Сменить", go(Do::Folder)),
                    false,
                ))
                .center_y(40),
                None,
            ),
        ],
        width,
    ));
    all
}
/// `above` is what stands over the table besides the usual line of buttons.
fn lines<'a>(app: &'a App, m: &Material, two: bool, above: f32) -> El<'a> {
    let r = &app.work.reader;
    if let Some(e) = &r.error {
        return note(
            Icon::Alert,
            column![
                t(e.clone()),
                buttons(vec![
                    press("Найти исходный файл", go(Do::FindSource))
                        .look(Look::Alarm)
                        .into()
                ])
            ],
            Tone::Bad,
        );
    }
    if r.rows.is_empty() {
        return hint(if r.loading {
            "Читаю текст…"
        } else {
            "В файле нет текста."
        })
        .into();
    }
    let limit = if narrow(app.viewport) {
        300.
    } else {
        (app.viewport.height - 470. - above).max(300.)
    };
    let mut body = Column::new();
    if two {
        body = body.push(
            container(
                row![
                    space().width(table::TIME),
                    line(m.from).size(SMALL).color(MUTE),
                    line(m.to).size(SMALL).color(MUTE)
                ]
                .spacing(14),
            )
            .padding([8, 16]),
        );
    }
    let mut rows = Column::new().push(table::table(r.rows.clone(), two));
    if r.rest() > 0 {
        rows = rows.push(
            container(
                press(
                    format!("Показать ещё, осталось {}", crate::work::grouped(r.rest())),
                    go(Do::MoreText),
                )
                .flat(),
            )
            .padding([10, 16]),
        );
    }
    let table = super::bar::bar(
        scrollable(rows)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::hidden(),
            ))
            .id(if two { "opvid-both" } else { "opvid-text" }),
    );
    boxed(
        body.push(container(table).max_height(limit - if two { 36. } else { 0. })),
        BG,
        10.,
    )
    .width(Fill)
    .into()
}
fn toolbar<'a>(app: &App, m: &Material, stage: Stage) -> El<'a> {
    let translated = stage == Stage::Translation;
    let made = m.made[stage as usize].is_some();
    let mut actions: Vec<El<'a>> = vec![
        press("Копировать", go(Do::Copy(translated)))
            .icon(Icon::Copy)
            .into(),
        press("Сохранить как", go(Do::SaveAs))
            .icon(Icon::Down)
            .into(),
    ];
    if made {
        actions.push(
            press(
                if translated {
                    "Перевести иначе"
                } else {
                    "Распознать заново"
                },
                go(Do::Redo(stage)),
            )
            .icon(Icon::Again)
            .into(),
        );
    }
    // Downloaded subtitles are read on the text clip without a stage of their own.
    let title = match &m.made[0] {
        Some(file) if !made && !translated && m.output() == 3 => file.note.clone(),
        _ => m.clip_note(stage, None, ""),
    };
    ends(
        line(title).font(BOLD),
        wrapped(actions),
        narrow(app.viewport) && area(app) < 760.,
    )
}
fn stage_fault<'a>(m: &Material, stage: Stage) -> Option<El<'a>> {
    let reason = m.faults[stage as usize].as_ref()?;
    Some(note(
        Icon::Alert,
        column![
            bold(if stage == Stage::Text {
                "Распознать не удалось"
            } else {
                "Перевести не удалось"
            }),
            t(reason.clone())
        ],
        Tone::Bad,
    ))
}
fn speech_note(m: &Material) -> String {
    format!(
        "{}, язык: {}, формат {}.",
        forms::model_name(m.speech.model),
        crate::i18n::lower(true, m.language),
        m.text_format.label()
    )
}
fn text<'a>(app: &'a App, m: &'a Material) -> Vec<El<'a>> {
    let active = app.work.active.as_ref();
    let split = tiny(app);
    match m.state(Stage::Text, active) {
        State::Na => {
            if m.kind == Kind::Link && m.output() == 3 {
                let mut all: Vec<El<'a>> = vec![
                    t("Субтитры уже содержат текст, распознавать речь не нужно. Их можно сразу перевести.")
                        .into(),
                ];
                if m.made[0].is_some() {
                    all.push(toolbar(app, m, Stage::Text));
                    all.push(lines(app, m, false, 40.));
                }
                all
            } else {
                vec![t("В этом материале нет речи.").into()]
            }
        }
        State::Off => vec![
            column![
                bold("Распознавание выключено"),
                hint(
                    "Включите его переключателем на вкладке «Текст». Получится текст или субтитры с метками времени, всё считается на этом компьютере."
                )
            ]
            .into(),
        ],
        State::Done => vec![toolbar(app, m, Stage::Text), lines(app, m, false, 0.)],
        State::Run => {
            let shown = active.map_or(0., |a| a.shown.round());
            let title = active
                .and_then(|a| a.note.clone())
                .map(|n| format!("{n}, {shown}%"))
                .unwrap_or_else(|| {
                    format!(
                        "Распознаётся на {}, {shown}%",
                        if m.speech.engine == crate::speech::ENGINES[1] && !m.speech.is_tinyasr() {
                            "видеокарте"
                        } else {
                            "процессоре"
                        }
                    )
                });
            let mut all = vec![note(
                Icon::Chip,
                column![
                    bold(title),
                    hint(format!(
                        "{} Текст появится здесь, когда этап закончится.",
                        speech_note(m)
                    ))
                ],
                Tone::Plain,
            )];
            if m.state(Stage::Translation, active) == State::Wait {
                all.push(upcoming(app, m));
            }
            all
        }
        State::Wait => vec![
            column![
                bold("Распознавание начнётся само после скачивания."),
                hint(format!(
                    "{} Чтобы изменить параметры, остановите задачу.",
                    speech_note(m)
                ))
            ]
            .into(),
        ],
        State::Set | State::Fault | State::Pause => {
            let mut all: Vec<El<'a>> = stage_fault(m, Stage::Text).into_iter().collect();
            all.push(ends(
                bold("Как распознавать речь"),
                check(
                    app.work.remembered,
                    "Запомнить для следующих файлов",
                    go(Do::Remember(!app.work.remembered)),
                ),
                split,
            ));
            let width = work::room(app);
            let mut tracks = vec![Item(None, "Подобрать по языку".to_owned())];
            if let Some(media) = &m.media {
                tracks.extend(
                    media
                        .tracks
                        .iter()
                        .enumerate()
                        .map(|(i, s)| Item(Some(i), stream(i, s))),
                );
            }
            let mut first = Vec::new();
            // A link has no tracks to choose from before it is downloaded.
            if m.media.as_ref().is_some_and(|f| f.tracks.len() > 1) {
                first.push(field(
                    "Звуковая дорожка",
                    select_raw(tracks, &m.track, Fill, |v| go(Do::AudioTrack(v))),
                    None,
                ));
            }
            first.extend([
                field(
                    "Язык речи",
                    select(forms::languages(true), &m.language, Fill, |v| {
                        go(Do::Language(v))
                    }),
                    None,
                ),
                field(
                    "Формат",
                    select(
                        forms::formats(&crate::Format::ALL),
                        &m.text_format,
                        Fill,
                        |v| go(Do::TextFormat(v)),
                    ),
                    None,
                ),
                field(
                    "Метки времени",
                    select(names(&crate::speech::UNITS), &m.speech.unit, Fill, |v| {
                        go(Do::Unit(v))
                    }),
                    None,
                ),
            ]);
            all.push(forms::gather(first, width));
            all.push(forms::recognition(
                app,
                m.speech,
                width,
                |v| go(Do::Model(v)),
                |v| go(Do::Engine(v)),
                |v| go(Do::Threads(v)),
            ));
            all
        }
    }
}
fn stream(index: usize, s: &crate::speech::Track) -> String {
    let mut label = s.spoken_language().map_or_else(
        || crate::i18n::tr(format!("Дорожка {}", index + 1)),
        crate::i18n::tr,
    );
    if !s.title.is_empty() {
        label.push_str(", ");
        label.push_str(&s.title);
    }
    label
}
/// Name of the translator with the account or the model.
fn provider<'a>(app: &App, m: &Material) -> El<'a> {
    let config = m.config(&app.session.prefs);
    let ready = app.session.ready(&config);
    let (glyph, title, rest) = if config.local() {
        (
            Icon::Chip,
            format!("{}, на этом компьютере.", config.label()),
            " Текст никуда не отправляется. ",
        )
    } else {
        let state = crate::i18n::literal(if !ready {
            "не подключён"
        } else if app.session.prefs.selected == Choice::Codex {
            "подключён"
        } else {
            "модель выбрана"
        });
        (
            Icon::User,
            if config.model.is_empty() {
                format!("{}, {state}.", system::provider_name(&app.session.prefs))
            } else {
                format!(
                    "{}, {}, {state}.",
                    system::provider_name(&app.session.prefs),
                    config.model
                )
            },
            if config.style == crate::provider::STYLES[3] {
                " Текст и ваша инструкция уйдут этому сервису. "
            } else {
                " Текст уйдёт этому сервису. "
            },
        )
    };
    note(
        glyph,
        phrase(
            vec![
                Part::Strong(title),
                Part::Plain(rest.into()),
                Part::Link("Настроить", Message::Session(Action::Translation)),
            ],
            BODY,
            INK,
        ),
        Tone::Plain,
    )
}
fn upcoming<'a>(app: &App, m: &Material) -> El<'a> {
    let config = m.config(&app.session.prefs);
    note(
        Icon::Lang,
        column![
            bold(format!(
                "Потом начнётся перевод: {} → {}",
                crate::i18n::lower(true, m.from),
                crate::i18n::lower(true, m.to)
            )),
            hint(format!(
                "{}, стиль: {}, формат {}. Чтобы изменить параметры, остановите задачу.",
                system::provider_name(&app.session.prefs),
                crate::i18n::lower(false, config.style),
                m.translated_format().label()
            ))
        ],
        Tone::Plain,
    )
}
fn translation<'a>(app: &'a App, m: &'a Material) -> Vec<El<'a>> {
    let active = app.work.active.as_ref();
    let state = m.state(Stage::Translation, active);
    match state {
        State::Na => vec![t("Здесь нечего переводить.").into()],
        State::Off => vec![
            column![
                bold("Перевод выключен"),
                hint(
                    if m.text_path().is_none() && !m.want[1] && !m.absent(Stage::Text) {
                        "Включите его переключателем на вкладке «Перевод». Распознавание включится вместе с ним."
                    } else {
                        "Включите его переключателем на вкладке «Перевод». Перевод сохранится отдельным файлом."
                    }
                )
            ]
            .into(),
        ],
        State::Done => vec![toolbar(app, m, Stage::Translation), lines(app, m, true, 0.)],
        State::Wait => vec![upcoming(app, m)],
        State::Run => {
            let mut all = vec![
                provider(app, m),
                hint(format!(
                    "{} → {}, стиль: {}. Готовые блоки сохраняются, после остановки можно продолжить.",
                    m.from,
                    m.to,
                    crate::i18n::lower(false ,m.config(&app.session.prefs).style)
                ))
                .into(),
            ];
            if !app.work.reader.rows.is_empty() {
                all.push(lines(app, m, true, 60.));
            }
            all
        }
        State::Set | State::Fault | State::Pause => {
            let mut all: Vec<El<'a>> = stage_fault(m, Stage::Translation).into_iter().collect();
            if state == State::Pause {
                let (done, total) = m.saved.unwrap_or_default();
                all.push(note(
                    Icon::Info,
                    phrase(
                        vec![
                            Part::Strong(format!("Переведено {done} из {total} блоков.")),
                            Part::Plain(format!(
                                " Готовая часть сохранена, продолжение начнётся с блока {}. Смена языка или стиля потребует начать заново.",
                                done + 1
                            )),
                        ],
                        BODY,
                        INK,
                    ),
                    Tone::Plain,
                ));
            }
            all.push(provider(app, m));
            all.push(check(m.translate_title, if m.config(&app.session.prefs).local() {
                "Перевести название файла на компьютере"
            } else {
                "Отправить название переводчику для перевода имени файла"
            }, go(Do::TranslateTitle(!m.translate_title))));
            all.push(forms::translation(app, m, work::room(app)));
            if let Err(reason) = translation_config(&app.session, m)
                && m.from != "Авто"
                && !m.absent(Stage::Translation)
            {
                all.push(note(Icon::Info, t(reason), Tone::Plain));
            }
            if state == State::Pause && !app.work.reader.rows.is_empty() {
                all.push(lines(app, m, true, 200.));
            }
            all
        }
    }
}
