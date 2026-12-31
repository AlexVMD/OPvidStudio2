//! Settings: sections on the left, the open section on the right.
//! Everything except the rights of outside programs is saved at once.
use super::*;
use crate::{
    convert::Change,
    download::{BROWSERS, Event as Tube, MODES},
};
use iced::widget::column;
use iced::widget::{Column, Row, scrollable};

const NAV: [(&str, Icon, Page); 9] = [
    ("Папки", Icon::Folder, Page::Folders),
    ("Доступ к YouTube", Icon::Key, Page::Youtube),
    ("Обработка видео", Icon::Video, Page::Conversion),
    ("Распознавание", Icon::Text, Page::Speech),
    ("Перевод", Icon::Lang, Page::Codex),
    ("Модели", Icon::Chip, Page::Models),
    ("Обновления", Icon::Again, Page::Updates),
    ("Журнал и проверка", Icon::Pulse, Page::Diagnostics),
    ("Внешние программы", Icon::Plug, Page::Mcp),
];
fn same(a: Page, b: Page) -> bool {
    a == b || a.translation() && b.translation()
}
pub fn title(page: Page) -> &'static str {
    NAV.into_iter()
        .find(|n| same(n.2, page))
        .map_or("Настройки", |n| n.0)
}
/// Width of the section content.
pub fn width(app: &App) -> f32 {
    let room = if narrow(app.viewport) {
        app.viewport.width - 28.
    } else {
        app.viewport.width - 250. - 52.
    };
    room.min(980.)
}
/// Captions and controls go one under another.
pub fn split(app: &App) -> bool {
    tiny(app)
}
fn locale(app: &App) -> El<'_> {
    use crate::i18n::Language;
    select_raw(
        vec![
            Item(Language::System, crate::i18n::tr("Как в Windows")),
            Item(Language::Russian, "Русский (RU)".into()),
            Item(Language::English, "English (EN)".into()),
        ],
        &app.language,
        195,
        Message::Language,
    )
}
fn nav(app: &App) -> El<'_> {
    let flat = narrow(app.viewport);
    let mut all: Vec<El<'_>> = Vec::new();
    for (i, (name, glyph, page)) in NAV.into_iter().enumerate() {
        if !flat && (i == 0 || i == 6) {
            all.push(
                container(
                    hint(if i == 0 {
                        "Работа"
                    } else {
                        "Система"
                    })
                    .size(13),
                )
                .padding(Padding::new(10.).top(12).bottom(4))
                .into(),
            );
        }
        let on = same(page, app.session.page);
        let mut row = Row::new()
            .spacing(11)
            .align_y(Center)
            .push(icon(glyph, INK));
        let label = t(name).font(if on { SEMI } else { UI });
        row = row.push(if flat { label } else { label.width(Fill) });
        let fresh = app.updates.new_count();
        if page == Page::Updates && fresh > 0 {
            row = row.push(hint(fresh.to_string()).size(13).font(SEMI).color(ORANGE));
        }
        let target = match page {
            Page::Codex => Message::Session(Action::Translation),
            Page::Models => Message::Models(crate::models::Event::Open(
                app.session.page != Page::Models || app.session.models.speech,
            )),
            _ => open(page),
        };
        let button = surface(
            container(row).center_y(40).padding([0, 10]),
            on.then_some(RAISE),
            if on { RAISE } else { SOFT },
            6.,
            target,
        );
        all.push(if flat { button } else { button.width(Fill) }.into());
    }
    if flat {
        boxed(
            scrollable(Row::from_vec(all).spacing(2))
                .direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::new().width(6).scroller_width(4),
                ))
                .style(scroll_style),
            SIDE,
            0.,
        )
        .padding([6, 10])
        .width(Fill)
        .into()
    } else {
        boxed(
            column![
                scroll(Column::from_vec(all).spacing(2).width(Fill)).height(Fill),
                container(column![hint("Язык интерфейса"), locale(app)].spacing(6)).padding(10)
            ]
            .spacing(6),
            SIDE,
            0.,
        )
        .padding(10)
        .width(250)
        .height(Fill)
        .into()
    }
}
pub fn page(app: &App) -> El<'_> {
    let page = app.session.page;
    let mut end: Vec<El<'_>> = Vec::new();
    if app.session.before.is_some() {
        end.push(
            row![icon(Icon::Ok, OK), hint("Сохранено").color(OK)]
                .spacing(7)
                .align_y(Center)
                .into(),
        );
        end.push(
            press("Отменить", Message::Session(Action::Undo))
                .flat()
                .into(),
        );
    }
    end.push(tip(press("Готово", open(Page::Task)).big(), "Esc"));
    let mut body = Column::new().spacing(22).width(Fill).push(
        row![
            container(head(title(page), 24.)).width(Fill),
            Row::from_vec(end).spacing(8).align_y(Center)
        ]
        .spacing(8)
        .align_y(Center),
    );
    if narrow(app.viewport) {
        body = body.push(ends(hint("Язык интерфейса"), locale(app), false));
    }
    if let Some(remote) = system::outside(app) {
        body = body.push(remote);
    }
    if let Some(error) = app.error {
        body = body.push(note(Icon::Alert, t(error), Tone::Bad));
    }
    let content = match page {
        Page::Folders => folders(app),
        Page::Youtube => youtube(app),
        Page::Conversion => conversion(app),
        Page::Speech => speech(app),
        Page::Models => system::models(app),
        Page::Updates => system::updates(app),
        Page::Diagnostics => system::diagnostics(app),
        Page::Mcp => system::mcp(app),
        _ => translators::page(app),
    };
    for part in content {
        body = body.push(part);
    }
    let small = narrow(app.viewport);
    let main = scroll(container(container(body).max_width(980)).padding(if small {
        Padding::new(14.).top(12).bottom(16)
    } else {
        Padding::new(26.).top(20)
    }))
    .id(iced::widget::Id::new(title(page)))
    .width(Fill)
    .height(Fill);
    if small {
        column![nav(app), main].into()
    } else {
        row![nav(app), main].into()
    }
}
/// Chosen, picture, title, description and the action.
pub type Tile<'a> = (bool, Option<El<'a>>, String, El<'a>, Option<Message>);
/// Tiles with one choice, at least 170 wide.
pub fn tiles<'a>(app: &App, items: Vec<Tile<'a>>) -> El<'a> {
    const GAP: f32 = 8.;
    let columns = (((width(app) + GAP) / (170. + GAP)).floor() as usize).min(items.len());
    super::even::even(
        items
            .into_iter()
            .map(|(on, picture, title, below, message)| {
                let mut top = Row::new().spacing(9).align_y(Center);
                if let Some(p) = picture {
                    top = top.push(p);
                }
                let content = column![top.push(bold(title)), below]
                    .spacing(2)
                    .padding([14, 16]);
                iced::widget::button(content)
                    .padding(0)
                    .width(Fill)
                    .style(move |_, s| {
                        let over = s == iced::widget::button::Status::Hovered;
                        let back = if over { RAISE } else { PANEL };
                        iced::widget::button::Style {
                            background: Some(back.into()),
                            text_color: INK,
                            border: round(if on { ORANGE } else { back }, 2., 10.),
                            ..Default::default()
                        }
                    })
                    .on_press_maybe(message)
                    .into()
            })
            .collect(),
        columns,
        GAP,
    )
    .into()
}
fn folders(app: &App) -> Vec<El<'_>> {
    // Position in the preferences, not on the screen.
    let rows = [
        (1, "Скачанные видео"),
        (2, "Распознанные тексты"),
        (3, "Переводы"),
        (0, "Экспорт документов"),
    ]
    .into_iter()
    .map(|(i, label)| {
        let own = app.session.prefs.folders[i].as_ref();
        let place = match own {
            Some(p) => p.display().to_string(),
            None if i == 0 => crate::i18n::tr("Рядом с исходным файлом"),
            None => crate::profile::downloads_folder().map_or_else(
                || crate::i18n::tr("Папка не выбрана"),
                |p| p.display().to_string(),
            ),
        };
        item(
            name(label),
            Some(raw_line(place).size(SMALL).color(MUTE).into()),
            vec![
                press("Выбрать папку", Message::Session(Action::Folder(i)))
                    .icon(Icon::Folder)
                    .into(),
                press("По умолчанию", Message::Session(Action::Reset(i)))
                    .flat()
                    .when(own.is_some())
                    .into(),
            ],
            split(app),
        )
    })
    .collect();
    vec![
        card(None, rows),
        hint("Если файл с таким именем уже есть, OPvid добавит номер.").into(),
    ]
}
fn browser<'a>(name: &str) -> El<'a> {
    let bytes: &'static [u8] = match name {
        "Firefox" => include_bytes!("../../assets/browsers/firefox.svg"),
        "Chrome" => include_bytes!("../../assets/browsers/chrome.svg"),
        "Brave" => include_bytes!("../../assets/browsers/brave.svg"),
        _ => {
            return iced::widget::image(edge()).width(20).height(20).into();
        }
    };
    svg(svg::Handle::from_memory(bytes))
        .width(20)
        .height(20)
        .style(|_, _| svg::Style { color: Some(INK) })
        .into()
}
/// Decoded once, the handle keeps the texture.
fn edge() -> iced::widget::image::Handle {
    static EDGE: std::sync::LazyLock<iced::widget::image::Handle> =
        std::sync::LazyLock::new(|| {
            let png = include_bytes!("../../assets/browsers/edge.png");
            image::load_from_memory_with_format(png, image::ImageFormat::Png).map_or_else(
                |_| iced::widget::image::Handle::from_rgba(1, 1, vec![0; 4]),
                |logo| {
                    let logo = logo.thumbnail(60, 60).to_rgba8();
                    let (width, height) = logo.dimensions();
                    iced::widget::image::Handle::from_rgba(width, height, logo.into_raw())
                },
            )
        });
    EDGE.clone()
}
fn youtube(app: &App) -> Vec<El<'_>> {
    let access = &app.session.prefs.access;
    let mode = MODES.iter().position(|m| *m == access.mode).unwrap_or(0);
    let tube = |e| Message::Download(e);
    let modes = [
        ("Без входа", "Только открытый доступ"),
        ("Автоматически", "Вход берётся, если без него не вышло"),
        ("Через браузер", "Всегда со входом из браузера"),
        ("Файл cookies", "Экспортированный вход"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (label, below))| {
        (
            i == mode,
            None,
            label.to_owned(),
            hint(below).into(),
            Some(tube(Tube::Mode(MODES[i]))),
        )
    })
    .collect();
    let mut all: Vec<El<'_>> = vec![
        t("Большинство видео скачивается без входа. Вход нужен для роликов с ограничениями и некоторых вариантов качества.")
            .into(),
        tiles(app, modes),
    ];
    if matches!(mode, 1 | 2) {
        let names = [BROWSERS[2], BROWSERS[0], BROWSERS[1], BROWSERS[3]]
            .into_iter()
            .map(|b| {
                (
                    b == access.browser,
                    Some(browser(b)),
                    b.to_owned(),
                    hint(if b == BROWSERS[2] {
                        "Рекомендуется"
                    } else {
                        ""
                    })
                    .into(),
                    Some(tube(Tube::Browser(b))),
                )
            })
            .collect();
        all.push(
            column![
                hint("Из какого браузера взять вход. OPvid не спрашивает пароль Google."),
                tiles(app, names)
            ]
            .spacing(8)
            .into(),
        );
    }
    if mode == 3 {
        let file = access.file.as_deref();
        let label = file.and_then(|p| p.file_name()).map_or_else(
            || "Файл не выбран".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let below = if file.is_some() {
            let when = app
                .youtube
                .file_modified
                .as_ref()
                .map(|d| format!("Изменён {d}. "))
                .unwrap_or_default();
            format!("{when}После перезапуска файл нужно выбрать снова.")
        } else {
            "Текстовый файл cookies в формате Netscape".into()
        };
        let mut controls: Vec<El<'_>> = vec![
            press(
                if file.is_some() {
                    "Заменить файл"
                } else {
                    "Выбрать файл"
                },
                tube(Tube::File),
            )
            .icon(Icon::File)
            .into(),
        ];
        if file.is_some() {
            controls.push(press("Отключить", tube(Tube::Forget)).flat().into());
        }
        all.push(card(
            None,
            vec![item(
                name(label),
                Some(hint(below).into()),
                controls,
                split(app),
            )],
        ));
    }
    let y = &app.youtube;
    let (label, color, below) = if y.checking.is_some() {
        (
            "Проверяю доступ…",
            INK,
            "Обычно это занимает несколько секунд".to_owned(),
        )
    } else {
        match &y.checked {
            Some(Ok(_)) if y.verified() => (
                "Доступ работает",
                OK,
                "Проверено только что на текущей ссылке".to_owned(),
            ),
            Some(Ok(_)) => (
                "Связь с YouTube есть",
                OK,
                "Для проверки входа откройте материал с YouTube".to_owned(),
            ),
            Some(Err(e)) => ("Доступа нет", BAD, (*e).to_owned()),
            None => (
                "Доступ ещё не проверен",
                INK,
                "Проверка использует текущую ссылку, а без неё только связь с YouTube".to_owned(),
            ),
        }
    };
    all.push(card(
        None,
        vec![item(
            t(label).font(SEMI).color(color),
            Some(hint(below).into()),
            vec![
                press(
                    if y.checking.is_some() {
                        "Остановить"
                    } else {
                        "Проверить"
                    },
                    tube(Tube::Check),
                )
                .icon(if y.checking.is_some() {
                    Icon::Stop
                } else {
                    Icon::Pulse
                })
                .into(),
                press("Открыть YouTube", tube(Tube::OpenYoutube))
                    .icon(Icon::Open)
                    .into(),
            ],
            split(app),
        )],
    ));
    if y.verified() {
        all.push(
            press("Вернуться к форматам", tube(Tube::Formats))
                .big()
                .into(),
        );
    }
    all
}
fn conversion(app: &App) -> Vec<El<'_>> {
    vec![
        t("Эти значения подставляются в каждый новый материал. В карточке их можно изменить для одного файла.").into(),
        block(forms::conversion(
            app.session.prefs.conversion,
            width(app) - 36.,
            |c: Change| Message::Session(Action::Convert(c)),
        )),
        hint("Файлы с диска перед распознаванием не перекодируются.").into(),
    ]
}
fn speech(app: &App) -> Vec<El<'_>> {
    let p = &app.session.prefs;
    let room = width(app) - 36.;
    let set = |a| Message::Session(a);
    let first = forms::gather(
        vec![
            field(
                "Язык речи в видео",
                select(forms::languages(true), &p.video, Fill, move |v| {
                    set(Action::Video(v))
                }),
                None,
            ),
            field(
                "Язык речи в аудио",
                select(forms::languages(true), &p.audio, Fill, move |v| {
                    set(Action::Audio(v))
                }),
                None,
            ),
            field(
                "Формат",
                select(
                    forms::formats(&crate::Format::ALL),
                    &p.format,
                    Fill,
                    move |v| set(Action::Format(v)),
                ),
                None,
            ),
            field(
                "Метки времени",
                select(
                    names(&crate::speech::UNITS),
                    &p.speech.unit,
                    Fill,
                    move |v| set(Action::Unit(v)),
                ),
                None,
            ),
        ],
        room,
    );
    vec![
        t("Эти значения подставляются в каждый новый материал.").into(),
        block(
            column![
                first,
                forms::recognition(
                    app,
                    p.speech,
                    room,
                    |v| Message::Session(Action::Model(v)),
                    |v| Message::Session(Action::Engine(v)),
                    |v| Message::Session(Action::Threads(v)),
                )
            ]
            .spacing(16),
        ),
        wrapped(vec![
            link(
                "Управлять моделями",
                Message::Models(crate::models::Event::Open(true)),
            ),
            link("Папка для текстов", open(Page::Folders)),
        ]),
    ]
}

#[cfg(test)]
#[test]
fn the_logo_of_edge_is_a_real_picture() {
    let iced::widget::image::Handle::Rgba { width, height, .. } = edge() else {
        panic!("not decoded");
    };
    assert_eq!((width, height), (60, 60));
}
