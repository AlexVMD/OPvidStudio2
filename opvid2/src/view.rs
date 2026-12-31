//! The window. Views only draw the state, every rule lives in the sections.
mod bar;
mod dialogs;
mod drop;
mod even;
mod forms;
mod icons;
mod kit;
mod line;
mod list;
mod pick;
pub(crate) mod settings;
mod stages;
mod system;
mod table;
#[cfg(test)]
mod tests;
mod translators;
mod work;
mod wrap;
use crate::{
    Action, App, Message,
    session::Page,
    work::{Event as Do, URL},
};
use iced::{
    Alignment::Center,
    Element, Fill, Padding, Size, Theme,
    widget::{column, container, row, space, stack, svg},
};
use icons::Icon;
pub use kit::UI as FONT;
use kit::*;
pub use table::Phrase;

/// Title bar of every window. The taskbar takes the same logo from the program file.
pub(crate) fn window_icon() -> Option<iced::window::Icon> {
    let png = include_bytes!("../assets/studio/window.png");
    let logo = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let (width, height) = logo.dimensions();
    iced::window::icon::from_rgba(logo.into_raw(), width, height).ok()
}
#[cfg(test)]
#[test]
fn windows_get_the_logo() {
    let (pixels, size) = window_icon().expect("decoded").into_raw();
    assert_eq!((size.width, size.height), (32, 32));
    assert!(pixels.chunks(4).any(|p| p[3] == 255));
}

pub fn theme() -> Theme {
    Theme::custom(
        "OPvid",
        iced::theme::Palette {
            background: BG,
            text: INK,
            primary: ORANGE,
            ..iced::theme::Palette::DARK
        },
    )
}
/// Smaller captions and margins.
pub fn narrow(size: Size) -> bool {
    size.width <= 1000.
}
/// Too narrow for the list and the material side by side: they take turns.
pub fn single(size: Size) -> bool {
    size.width < 760.
}
/// Width of the list beside the material.
fn side(app: &App) -> f32 {
    if app.session.page != Page::Task || !app.work.panel || single(app.viewport) {
        0.
    } else if narrow(app.viewport) {
        300.
    } else {
        348.
    }
}
/// Width that is left for the page itself.
fn area(app: &App) -> f32 {
    app.viewport.width - side(app)
}
/// Everything goes one under another.
fn tiny(app: &App) -> bool {
    area(app) <= 560.
}
fn go(event: Do) -> Message {
    Message::Work(event)
}
fn open(page: Page) -> Message {
    Message::Session(Action::Page(page))
}

pub fn window(app: &App, id: iced::window::Id) -> Element<'_, Message> {
    if Some(id) == app.main_window {
        screen(app)
    } else {
        system::console(app)
    }
}
fn logo<'a>() -> El<'a> {
    svg(svg::Handle::from_memory(
        include_bytes!("../assets/studio/icon.svg").as_slice(),
    ))
    .width(36)
    .height(36)
    .into()
}
fn bar(app: &App) -> El<'_> {
    let small = narrow(app.viewport);
    let tight = app.viewport.width <= 560.;
    let placeholder = if app.viewport.width < 680. {
        "YouTube, VK Видео"
    } else if app.viewport.width < 910. {
        "Ссылка YouTube, VK Видео или Rutube"
    } else {
        "Ссылка YouTube, VK Видео, Rutube, TikTok, Instagram или X"
    };
    let field = container(
        row![
            icon(Icon::Link, INK),
            entry(placeholder, &app.work.url)
                .id(URL)
                .padding([9, 0])
                .style(|_, _| plain_input(INK))
                .on_input(|v| go(Do::Url(v)))
                .on_submit(go(Do::Submit)),
            (!app.work.url.is_empty()).then(|| glyph(
                Icon::Close,
                "Очистить поле",
                false,
                Look::Quiet,
                go(Do::Url(String::new()))
            )),
            (!tight).then(|| press("Вставить", go(Do::Paste)))
        ]
        .spacing(8)
        .align_y(Center)
        .height(Fill)
        .padding(Padding::ZERO.left(14).right(5)),
    )
    .height(44)
    .style(|_| container::Style {
        border: round(EDGE, 1., 10.),
        ..fill(BG, 10.)
    });
    let pick: El<'_> = if small {
        glyph(
            Icon::Folder,
            "Открыть файл, Ctrl+O",
            true,
            Look::Raise,
            go(Do::Browse),
        )
    } else {
        tip(
            press("Открыть файл", go(Do::Browse))
                .icon(Icon::Folder)
                .big(),
            "Открыть файл, Ctrl+O",
        )
    };
    let set = app.session.page != Page::Task;
    let news = app.updates.notice();
    let gear = glyph(
        Icon::Gear,
        if news {
            "Настройки, есть обновления"
        } else {
            "Настройки"
        },
        true,
        if set { Look::Pressed } else { Look::Flat },
        open(if set { Page::Task } else { Page::Folders }),
    );
    let gear: El<'_> = if news {
        let dot = container(boxed(space(), ORANGE, 4.5).width(9).height(9))
            .align_right(44)
            .height(44)
            .padding(Padding::ZERO.top(10).right(9));
        stack![gear, dot].into()
    } else {
        gear
    };
    let shown = if single(app.viewport) {
        !set && app.work.list
    } else {
        side(app) > 0.
    };
    let panel = glyph(
        Icon::Panel,
        if shown {
            "Скрыть список материалов, Ctrl+B"
        } else {
            "Показать список материалов, Ctrl+B"
        },
        true,
        Look::Flat,
        go(Do::Panel),
    );
    let mut line = row![
        panel,
        (app.viewport.width > 860.).then(logo),
        container(field).width(Fill).max_width(900),
        pick
    ]
    .spacing(12)
    .align_y(Center);
    // Leave the link field all the available room on smaller windows.
    if app.viewport.width > 1180. {
        line = line.push(space().width(app.viewport.width - 1180.));
    }
    boxed(
        line.push(
            row![
                glyph(
                    Icon::Help,
                    "Сочетания клавиш, F1",
                    true,
                    Look::Flat,
                    go(Do::Help)
                ),
                gear
            ]
            .spacing(12),
        ),
        SIDE,
        0.,
    )
    .padding([10, 14])
    .width(Fill)
    .into()
}
pub fn screen(app: &App) -> El<'_> {
    let body: El<'_> = if app.initializing {
        container(hint("Открываю профиль…")).center(Fill).into()
    } else if app.session.page != Page::Task {
        settings::page(app)
    } else if single(app.viewport) && app.work.list {
        list::list(app)
    } else {
        row![
            (side(app) > 0.).then(|| container(list::list(app)).width(side(app)).height(Fill)),
            work::work(app)
        ]
        .into()
    };
    let base = boxed(
        column![
            bar(app),
            app.updates.app.waiting().then(dialogs::queued_update),
            container(body).width(Fill).height(Fill)
        ],
        BG,
        0.,
    )
    .width(Fill)
    .height(Fill);
    let mut layers = stack![base].width(Fill).height(Fill);
    if let Some(toast) = &app.work.toast {
        layers = layers.push(dialogs::toast(toast));
    }
    if let Some(dialog) = dialogs::dialog(app) {
        layers = layers.push(dialog);
    }
    if app.work.dragging {
        layers = layers.push(dialogs::landing());
    }
    if app.close_after_write.is_some() {
        layers = layers.push(dialogs::closing());
    }
    layers.into()
}
