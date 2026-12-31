//! The open material: caption, chain of stages, panel and the main button.
use super::*;
use crate::work::{Kind, Material, STAGES, Stage, State, folder};
use iced::widget::column;
use iced::{
    border::Radius,
    widget::{Column, Row, stack},
};
use icons::Cover;

pub fn cover(m: &Material) -> Cover {
    match (m.kind, m.output()) {
        (Kind::Doc, _) => Cover::Doc,
        (Kind::Media, _)
            if m.source
                .as_deref()
                .and_then(crate::source::Kind::of)
                .is_some_and(|k| k == crate::source::Kind::Audio) =>
        {
            Cover::Voice
        }
        _ => Cover::Video,
    }
}
/// Width of the panel content.
pub fn room(app: &App) -> f32 {
    if narrow(app.viewport) {
        area(app) - 28. - 28.
    } else {
        area(app) - 52. - 44.
    }
}
fn sites<'a>(width: f32) -> El<'a> {
    const BRANDS: [(&str, &[u8]); 6] = [
        ("YouTube", include_bytes!("../../assets/studio/youtube.svg")),
        (
            "VK Видео",
            include_bytes!("../../assets/studio/vk-video.svg"),
        ),
        ("Rutube", include_bytes!("../../assets/studio/rutube.svg")),
        ("TikTok", include_bytes!("../../assets/studio/tiktok.svg")),
        (
            "Instagram",
            include_bytes!("../../assets/studio/instagram.svg"),
        ),
        ("X", include_bytes!("../../assets/studio/x.svg")),
    ];
    // Wrap as two centered groups, keeping each icon and its label together.
    let columns = if width < 580. { 3 } else { 6 };
    let rows = BRANDS.chunks(columns).map(|group| {
        Row::with_children(group.iter().map(|&(name, bytes)| {
            row![
                svg(svg::Handle::from_memory(bytes))
                    .width(18)
                    .height(18)
                    .style(|_, _| svg::Style { color: Some(MUTE) }),
                t(name).color(MUTE)
            ]
            .spacing(7)
            .align_y(Center)
            .into()
        }))
        .spacing(20)
        .align_y(Center)
        .into()
    });
    Column::with_children(rows)
        .spacing(10)
        .align_x(Center)
        .into()
}
fn empty(app: &App) -> El<'_> {
    let small = narrow(app.viewport);
    // The stages of the next link are chosen right here.
    let tile = |title, note, radius: Radius, stage: Option<Stage>| {
        let on = |s: Stage| app.work.chain[s as usize - 1];
        let flip = stage.map(|s| switch(on(s), "", go(Do::Chain(s, !on(s)))));
        let name = line(title).size(16.).font(BOLD);
        let content = if tiny(app) && flip.is_some() {
            column![name, flip].spacing(4)
        } else {
            column![
                row![name, flip].align_y(Center).height(24),
                hint(note).wrapping(iced::widget::text::Wrapping::None)
            ]
        };
        boxed(content, PANEL, 0.)
            .style(move |_| fill(PANEL, radius))
            .padding([13, 12])
            .width(Fill)
            .height(if tiny(app) { 88 } else { 69 })
    };
    let demo = row![
        tile(
            "Видео",
            if tiny(app) {
                "MP4, звук"
            } else {
                "MP4, звук, обложка"
            },
            iced::border::left(14),
            None
        ),
        tile("Текст", "SRT, VTT, TXT", 0.into(), Some(Stage::Text)),
        tile(
            "Перевод",
            "11 языков",
            iced::border::right(14),
            Some(Stage::Translation)
        ),
    ]
    .spacing(4);
    let content = column![
        head(
            "Вставьте ссылку или\nперетащите файл",
            if small { 21. } else { 27. }
        )
        .center(),
        container(
            t("Видео скачается, речь станет текстом, текст можно перевести. Включайте только нужные этапы.")
                .color(MUTE)
                .center()
        )
        .max_width(470),
        container(demo).max_width(560),
        wrapped(vec![
            press("Вставить ссылку", go(Do::Paste))
                .icon(Icon::Link)
                .main()
                .into(),
            press("Открыть файл", go(Do::Browse))
                .icon(Icon::Folder)
                .big()
                .into(),
        ]),
        sites(room(app))
    ]
    .spacing(if small { 12 } else { 18 })
    .align_x(Center);
    let pad = if small {
        Padding::new(14.).top(12).bottom(16)
    } else {
        Padding::new(26.).top(20)
    };
    let height = app.viewport.height - 64. - pad.top - pad.bottom;
    scroll(
        container(
            stack![
                container(content)
                    .center_x(Fill)
                    .center_y(iced::Length::Fixed(height.max(330.)))
                    .padding(if small { 14 } else { 24 }),
                dashed(EDGE, 2.)
            ]
            .width(Fill),
        )
        .padding(pad),
    )
    .height(Fill)
    .into()
}
fn clip<'a>(app: &'a App, m: &'a Material, stage: Stage) -> El<'a> {
    let active = app.work.active.as_ref();
    let state = m.state(stage, active);
    let chosen = app.work.clip == stage;
    let small = narrow(app.viewport);
    let glyph = match stage {
        Stage::Text => Icon::Text,
        Stage::Translation => Icon::Lang,
        Stage::Video if m.kind != Kind::Link => Icon::File,
        Stage::Video => [Icon::Video, Icon::Mute, Icon::Audio, Icon::Cc, Icon::Image][m.output()],
    };
    let part = match state {
        State::Run => active.map_or(0., |a| a.shown),
        State::Pause => crate::work::percent(m.saved),
        _ => 0.,
    };
    let flip = m.switch(stage, state).map(|on| {
        tip(
            switch(on, "", go(Do::Want(stage, !on))),
            if on {
                "Этап включён"
            } else {
                "Этап выключен"
            },
        )
    });
    // Three clips share the width of the page.
    let wide = area(app) > 780.;
    let mark: El<'a> = match state {
        State::Run | State::Pause => hint(format!("{}%", part.round()))
            .font(SEMI)
            .color(iced::Color::WHITE)
            .into(),
        State::Done => icon(Icon::Ok, OK),
        State::Fault => icon(Icon::Alert, BAD),
        State::Wait if wide => hint("Следом").font(SEMI).color(INK).into(),
        _ => space().into(),
    };
    let title = if stage == Stage::Video {
        m.clip_name()
    } else {
        stage.label()
    };
    let ink = if matches!(state, State::Off | State::Na) {
        MUTE
    } else {
        INK
    };
    let translator = system::provider_name(&app.session.prefs);
    let mut about = m.clip_note(stage, active, translator);
    // The size of the text matters more than the language in a narrow clip.
    if state == State::Done
        && stage == Stage::Translation
        && !wide
        && let Some((_, rest)) = about.split_once(", ")
    {
        about = rest.to_owned();
    }
    let below = line(about).size(SMALL).color(match state {
        State::Run | State::Pause => RUN_INK,
        State::Fault => BAD,
        _ => MUTE,
    });
    let mut top = Row::new().spacing(11).align_y(Center);
    let mut bottom = Row::new();
    if !tiny(app) {
        top = top.push(icon(glyph, INK));
        bottom = bottom.push(space().width(29));
    }
    top = top
        .push(line(title).size(16.).font(BOLD).color(ink))
        .push(mark);
    // No room beside the name: the switch takes the place of the note.
    let text = match flip {
        Some(flip) if tiny(app) => column![top, flip],
        flip => column![
            top.push(flip.map(|f| container(f).height(24))),
            bottom.push(below)
        ],
    }
    .spacing(if small { 1 } else { 3 });
    let height: f32 = if small { 60. } else { 78. };
    let radius: Radius = if chosen {
        iced::border::top(14)
    } else {
        14.into()
    };
    let height = if chosen { height + 5. } else { height };
    let content = container(text)
        .width(Fill)
        .center_y(height)
        .padding(if small {
            Padding::from([0, 12])
        } else {
            Padding::from([0, 15])
        });
    let back = if chosen { PANEL } else { SIDE };
    let filled = part.clamp(0., 100.) * 10.;
    let body: El<'a> = if matches!(state, State::Run | State::Pause) && filled >= 1. {
        let mut bar = Row::new().height(height).push(
            container(boxed(space(), ORANGE, 0.).width(2).height(Fill))
                .align_right(iced::Length::FillPortion(filled as u16))
                .height(Fill)
                .style(move |_| {
                    fill(
                        RUN,
                        Radius {
                            top_right: 0.,
                            bottom_right: 0.,
                            ..radius
                        },
                    )
                }),
        );
        if filled < 1000. {
            bar = bar.push(space().width(iced::Length::FillPortion(1000 - filled as u16)));
        }
        stack![bar, content].width(Fill).height(height).into()
    } else {
        content.into()
    };
    surface(
        body,
        Some(back),
        if chosen { PANEL } else { SOFT },
        radius,
        go(Do::Clip(stage)),
    )
    .width(Fill)
    .into()
}
fn menu<'a>(m: &'a Material) -> El<'a> {
    let item = |glyph, label, ink, message: Option<Message>| {
        let fade = if message.is_none() { 0.5 } else { 1. };
        El::from(
            surface(
                container(
                    row![
                        icon(glyph, ink_at(ink, fade)),
                        t(label).color(ink_at(ink, fade))
                    ]
                    .spacing(11)
                    .align_y(Center),
                )
                .center_y(38)
                .padding([0, 10]),
                None,
                HOVER,
                6.,
                message,
            )
            .width(Fill),
        )
    };
    let rule =
        || El::from(container(boxed(space(), LINE, 0.).width(Fill).height(1)).padding([5, 0]));
    let mut all = Vec::new();
    if m.kind == Kind::Link {
        all.push(item(
            Icon::Link,
            "Проверить форматы снова",
            INK,
            Some(go(Do::Recheck)),
        ));
        all.push(item(
            Icon::Again,
            "Скачать в другом формате",
            INK,
            Some(go(Do::Redo(Stage::Video))),
        ));
        all.push(item(
            Icon::Image,
            "Скачать обложку",
            INK,
            Some(go(Do::Quick(4))),
        ));
        all.push(item(
            Icon::Cc,
            "Скачать субтитры",
            INK,
            Some(go(Do::Quick(3))),
        ));
        all.push(rule());
    }
    let path = m.main_path();
    all.push(item(
        Icon::Open,
        "Открыть файл",
        INK,
        path.map(|p| go(Do::Open(p.to_owned()))),
    ));
    all.push(item(
        Icon::Find,
        "Найти исходный файл",
        INK,
        path.map(|_| go(Do::FindSource)),
    ));
    all.push(item(
        Icon::Info,
        "Параметры и пути",
        INK,
        Some(go(Do::Info)),
    ));
    all.push(rule());
    all.push(item(
        Icon::Trash,
        if m.made.iter().any(Option::is_some) {
            "Удалить с компьютера"
        } else {
            "Убрать из списка"
        },
        BAD,
        Some(go(Do::Remove(m.id))),
    ));
    let list = container(Column::from_vec(all).width(Fill))
        .width(290)
        .padding(6)
        .style(|_| fill(RAISE, 10.));
    super::wrap::shadow(list, 10.)
}
fn ink_at(color: iced::Color, fade: f32) -> iced::Color {
    color.scale_alpha(fade)
}
fn caption<'a>(app: &'a App, m: &'a Material) -> El<'a> {
    let small = narrow(app.viewport);
    let mut parts: Vec<&str> = Vec::new();
    let length = m.length();
    let site = crate::i18n::tr(&m.site);
    if m.checking.is_some() && m.kind == Kind::Link {
        parts.push(m.link.as_deref().unwrap_or_default());
    } else {
        parts.extend([site.as_str(), m.author.as_str(), length.as_str()]);
    }
    parts.retain(|p| !p.is_empty());
    let mut about = parts.join(", ");
    let note = iced::widget::text(if m.access.is_empty() || m.checking.is_some() {
        about
    } else {
        about.push_str(&crate::i18n::tr(". Скачивание "));
        about.push_str(&crate::i18n::tr(&m.access));
        about
    })
    .size(BODY)
    .line_height(LH)
    .color(MUTE)
    .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
    let note: El<'a> = if m.access.is_empty() {
        note.into()
    } else {
        tip(note, "Сначала OPvid пробует открытый доступ")
    };
    let mut line = Row::new()
        .spacing(if small { 12 } else { 18 })
        .align_y(Center);
    if single(app.viewport) {
        line = line.push(glyph(
            Icon::Back,
            "К списку материалов",
            false,
            Look::Raise,
            go(Do::List),
        ));
    }
    if !tiny(app) {
        line = line.push(if small {
            picture(m.cover.as_ref(), cover(m), 84., 10.)
        } else {
            picture(m.cover.as_ref(), cover(m), 150., 10.)
        });
    }
    line.push(
        column![
            iced::widget::text(m.title.as_str())
                .size(if small { 18. } else { 23. })
                .line_height(1.2)
                .font(BOLD),
            note
        ]
        .spacing(5)
        .width(Fill),
    )
    .push(
        row![
            drop::drop(
                glyph(Icon::More, "Ещё", false, Look::Raise, go(Do::Menu)),
                app.work.menu.then(|| menu(m)),
                go(Do::Menu),
            ),
            glyph(
                Icon::Broom,
                "На главный экран. Материал останется в истории",
                false,
                Look::Raise,
                go(Do::Home),
            )
        ]
        .spacing(8),
    )
    .into()
}
/// "Скачать, распознать и перевести".
pub fn chain_label(m: &Material, active: Option<&crate::work::Active>) -> Option<String> {
    let words: Vec<&str> = STAGES
        .into_iter()
        .filter(|s| matches!(m.state(*s, active), State::Set | State::Wait | State::Fault))
        .map(|s| match s {
            Stage::Video => [
                "скачать",
                "скачать",
                "скачать аудио",
                "скачать субтитры",
                "скачать обложку",
            ][m.output()],
            Stage::Text => "распознать",
            Stage::Translation => "перевести",
        })
        .collect();
    let (last, first) = words.split_last()?;
    let all = if first.is_empty() {
        (*last).to_owned()
    } else if crate::i18n::english() {
        format!(
            "{} and {}",
            first
                .iter()
                .map(|v| crate::i18n::tr(*v))
                .collect::<Vec<_>>()
                .join(", "),
            crate::i18n::tr(*last)
        )
    } else {
        format!("{} и {last}", first.join(", "))
    };
    let all = crate::i18n::tr(all);
    let mut chars = all.chars();
    let start = chars.next()?.to_uppercase();
    Some(start.chain(chars).collect())
}
/// One group for the three files, independent of the currently open clip.
fn results<'a>(app: &App, m: &Material, status: El<'a>, next: Option<El<'a>>) -> El<'a> {
    use crate::source::Kind as File;
    let width = area(app);
    let compact = width < 640.;
    let heading = row![icon(Icon::Folder, ORANGE), t("Показать в папке").font(SEMI)]
        .spacing(8)
        .align_y(Center);
    let mut group = Row::new().spacing(3);
    for stage in STAGES {
        let path = m.result_path(stage);
        let (name, glyph) = match (stage, path.and_then(File::of)) {
            (Stage::Video, Some(File::Audio)) => ("Аудио", Icon::Audio),
            (Stage::Video, _) if m.kind == Kind::Link && m.output() == 4 => {
                ("Обложка", Icon::Image)
            }
            (Stage::Video, _) => ("Видео", Icon::Video),
            (Stage::Text, _) if m.made[1].is_some() => ("Транскрибация", Icon::Text),
            (Stage::Text, Some(File::Subtitles)) => ("Субтитры", Icon::Cc),
            (Stage::Text, Some(File::Text)) => ("Текст", Icon::Text),
            (Stage::Text, _) => ("Транскрибация", Icon::Text),
            (Stage::Translation, _) => ("Перевод", Icon::Lang),
        };
        let radius = match stage {
            Stage::Video => iced::border::left(10),
            Stage::Text => 0.into(),
            Stage::Translation => iced::border::right(10),
        };
        let ink = if path.is_some() { INK } else { EDGE };
        let content = row![
            (!compact).then(|| icon(glyph, ink)),
            t(name).font(SEMI).color(ink)
        ]
        .spacing(7)
        .align_y(Center);
        group = group.push(
            surface(
                container(content).center_y(Fill),
                Some(if path.is_some() { RAISE } else { PANEL }),
                HOVER,
                radius,
                path.map(|p| go(Do::Reveal(p.to_owned()))),
            )
            .height(if compact { 36 } else { 44 })
            .padding([0, 13]),
        );
    }
    if tiny(app) {
        let top = if let Some(next) = next {
            column![row![status, next].spacing(8).align_y(Center), heading].spacing(8)
        } else {
            column![row![status, heading].spacing(8).align_y(Center)]
        };
        return top.push(group).spacing(8).into();
    }
    let files = row![heading, group].spacing(12).align_y(Center);
    let single_row_width = if next.is_some() { 980. } else { 790. };
    if width < single_row_width {
        column![row![status, next].spacing(8).align_y(Center), files]
            .spacing(8)
            .into()
    } else {
        row![status, files, next].spacing(16).align_y(Center).into()
    }
}

fn action<'a>(app: &'a App, m: &'a Material) -> Option<El<'a>> {
    if m.checking.is_some() && !app.work.queue.contains(&m.id) {
        return None;
    }
    let active = app.work.active.as_ref();
    let state = |s| m.state(s, active);
    let mut show_results = false;
    let mut showing_filename = false;
    let (title, below, buttons): (String, String, Vec<El<'a>>) =
        if let Some(a) = app.work.running(m.id) {
            let next: Vec<_> = STAGES
                .into_iter()
                .filter(|s| state(*s) == State::Wait)
                .map(|s| crate::i18n::tr(s.label()).to_lowercase())
                .collect();
            (
                format!("{}, {}%", a.title(), a.shown.round()),
                if a.token.cancelled() {
                    "Завершаю начатый шаг".into()
                } else if next.is_empty() {
                    "Последний этап".into()
                } else {
                    format!("Следом: {}", next.join(", "))
                },
                vec![
                    press(
                        if a.token.cancelled() {
                            "Останавливаю…"
                        } else {
                            "Остановить"
                        },
                        go(Do::Stop),
                    )
                    .icon(Icon::Stop)
                    .big()
                    .when(!a.token.cancelled())
                    .into(),
                ],
            )
        } else if m.faults[0].is_some() {
            (
                if m.kind == Kind::Link {
                    "Не скачано"
                } else {
                    "Файл недоступен"
                }
                .into(),
                if m.login_needed() {
                    "Исправьте доступ или повторите попытку"
                } else {
                    "Причина указана выше"
                }
                .into(),
                vec![
                    press("Повторить", go(Do::Retry))
                        .icon(Icon::Again)
                        .big()
                        .into(),
                ],
            )
        } else if app.work.queue.contains(&m.id) {
            (
                "В очереди".into(),
                if app.remote_busy() {
                    "Начнётся после внешней задачи"
                } else {
                    "Начнётся, когда закончится текущая задача"
                }
                .into(),
                vec![press("Убрать из очереди", go(Do::Unqueue)).big().into()],
            )
        } else if state(Stage::Translation) == State::Pause && m.text_path().is_some() {
            let (done, all) = m.saved.unwrap_or_default();
            (
                "Перевод остановлен".into(),
                format!("Готово {done} из {all} блоков"),
                vec![
                    press("Начать заново", go(Do::Restart)).big().into(),
                    press("Продолжить перевод", go(Do::Launch))
                        .icon(Icon::Play)
                        .main()
                        .into(),
                ],
            )
        } else if let Some(label) = chain_label(m, active) {
            let first = m.next_stage().unwrap_or(Stage::Video);
            let place = folder(m, first, &app.session.prefs)
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let mut buttons: Vec<El<'a>> = Vec::new();
            if (active.is_some() || app.remote_busy()) && !narrow(app.viewport) {
                buttons.push(hint("Встанет в очередь").into());
            }
            buttons.push(
                press(label, go(Do::Launch))
                    .icon(if first == Stage::Video {
                        Icon::Down
                    } else {
                        Icon::Play
                    })
                    .main()
                    .into(),
            );
            showing_filename = true;
            let fault = STAGES[1..]
                .iter()
                .find_map(|s| m.faults[*s as usize].clone());
            (
                if m.name.trim().is_empty() {
                    m.title.clone()
                } else {
                    m.name.clone()
                },
                fault.unwrap_or_else(|| format!("Сохранится в {place}")),
                buttons,
            )
        } else if m.idle() {
            (
                "Все этапы выключены".into(),
                "Включите нужные на вкладках".into(),
                vec![],
            )
        } else {
            let text = state(Stage::Text);
            let translate = state(Stage::Translation) == State::Off && m.text_path().is_some();
            let recognise = text == State::Off;
            show_results = m.made.iter().any(Option::is_some) || !(translate || recognise);
            let mut buttons = Vec::new();
            if translate {
                buttons.push(
                    press("Перевести", go(Do::Add(Stage::Translation)))
                        .icon(Icon::Lang)
                        .main()
                        .into(),
                );
            } else if recognise {
                buttons.push(
                    press("Распознать речь", go(Do::Add(Stage::Text)))
                        .icon(Icon::Text)
                        .main()
                        .into(),
                );
            }
            (
                "Готово".into(),
                if translate {
                    "Текст можно перевести"
                } else if recognise {
                    "Можно распознать речь"
                } else {
                    "Все этапы выполнены"
                }
                .into(),
                buttons,
            )
        };
    let small = narrow(app.viewport);
    let title = if showing_filename {
        raw_line(title)
    } else {
        line(title)
    };
    let sum = column![title.font(BOLD), line(below).size(SMALL).color(MUTE)].width(Fill);
    let has_actions = !buttons.is_empty();
    let actions = Row::from_vec(buttons).spacing(14).align_y(Center);
    let content: El<'a> = if show_results {
        results(app, m, sum.into(), has_actions.then(|| actions.into()))
    } else if tiny(app) {
        column![sum, actions.wrap().vertical_spacing(8)]
            .spacing(8)
            .into()
    } else {
        row![sum, actions].spacing(14).align_y(Center).into()
    };
    Some(
        boxed(content, SIDE, 0.)
            .padding(if small {
                Padding::from([8, 14])
            } else {
                Padding::from([11, 26])
            })
            .width(Fill)
            .into(),
    )
}
pub fn work(app: &App) -> El<'_> {
    let small = narrow(app.viewport);
    let Some(m) = app.work.current() else {
        return empty(app);
    };
    let chain = STAGES.into_iter().fold(
        Row::new().spacing(if tiny(app) { 3 } else { 4 }),
        |row, s| row.push(clip(app, m, s)),
    );
    let radius = Radius {
        top_left: if app.work.clip == Stage::Video {
            0.
        } else {
            14.
        },
        top_right: if app.work.clip == Stage::Translation {
            0.
        } else {
            14.
        },
        bottom_right: 14.,
        bottom_left: 14.,
    };
    let (gap, pad) = if small {
        (14, Padding::new(14.).bottom(16))
    } else {
        (18, Padding::new(22.).top(20))
    };
    let panel = container(
        Column::from_vec(stages::panel(app, m))
            .spacing(gap)
            .width(Fill),
    )
    .padding(pad)
    .width(Fill)
    .style(move |_| fill(PANEL, radius));
    let mut page = Column::new();
    if let Some(remote) = system::outside(app) {
        page = page.push(container(remote).padding(Padding::ZERO.bottom(16)));
    }
    if let Some(warning) = app.session.engine.warning {
        page = page.push(
            container(note(Icon::Alert, t(warning), Tone::Bad)).padding(Padding::ZERO.bottom(16)),
        );
    }
    page = page
        .push(container(caption(app, m)).padding(Padding::ZERO.bottom(if small { 12 } else { 18 })))
        .push(chain)
        .push(panel);
    let mut all = Column::new().push(
        scroll(container(page).padding(if small {
            Padding::new(14.).top(12).bottom(16)
        } else {
            Padding::new(26.).top(20)
        }))
        .height(Fill)
        .width(Fill),
    );
    if let Some(bar) = action(app, m) {
        all = all.push(bar);
    }
    all.width(Fill).height(Fill).into()
}
