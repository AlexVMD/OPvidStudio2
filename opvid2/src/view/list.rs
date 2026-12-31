//! All materials: search, filters, days.
use super::*;
use crate::work::{Filter, Material, STAGES, Stage, State};
use iced::widget::column;
use iced::widget::{Column, Row};

fn mini<'a>(app: &App, m: &Material, stage: Stage) -> El<'a> {
    let active = app.work.active.as_ref();
    let state = m.state(stage, active);
    let part = match state {
        State::Run => active.map_or(0., |a| a.shown),
        State::Pause => crate::work::percent(m.saved),
        _ => 0.,
    };
    match state {
        State::Run | State::Pause => meter(part, 4.),
        State::Off | State::Na => container(space())
            .width(Fill)
            .height(4)
            .style(|_| container::Style {
                border: round(BAR, 1., 2.),
                ..Default::default()
            })
            .into(),
        _ => boxed(
            space(),
            match state {
                State::Done => OK,
                State::Fault => BAD,
                _ => BAR,
            },
            2.,
        )
        .width(Fill)
        .height(4)
        .into(),
    }
}
fn entry<'a>(app: &App, m: &'a Material) -> El<'a> {
    let (status, group) = app.work.status(m);
    let current = app.work.selected == Some(m.id);
    let marks = STAGES
        .into_iter()
        .fold(Row::new().spacing(3), |row, s| row.push(mini(app, m, s)));
    surface(
        row![
            picture(m.cover.as_ref(), work::cover(m), 72., 5.),
            column![
                raw_line(m.title.as_str()).font(SEMI),
                line(status).size(13.).color(match group {
                    Filter::Bad => BAD,
                    Filter::Work => ORANGE,
                    _ => MUTE,
                }),
                container(marks).padding(Padding::ZERO.top(6))
            ]
            .width(Fill),
            glyph(
                Icon::Trash,
                "Удалить с компьютера",
                false,
                Look::Quiet,
                go(Do::Remove(m.id))
            )
        ]
        .spacing(11)
        .align_y(Center)
        .padding(Padding::new(8.).right(4)),
        current.then_some(RAISE),
        if current { RAISE } else { SOFT },
        10.,
        go(Do::Select(m.id)),
    )
    .width(Fill)
    .into()
}
pub fn list(app: &App) -> El<'_> {
    let w = &app.work;
    let search = container(
        row![
            icon(Icon::Find, MUTE),
            kit::entry("Найти материал", &w.search)
                .id(crate::work::SEARCH)
                .padding([6, 0])
                .style(|_, _| plain_input(INK))
                .on_input(|v| go(Do::Search(v)))
        ]
        .spacing(8)
        .align_y(Center),
    )
    .height(36)
    .padding([0, 10])
    .style(|_| fill(BG, 6.));
    let filters = [
        (Filter::All, "Все".to_owned()),
        (Filter::Work, format!("В работе {}", w.count(Filter::Work))),
        (Filter::Done, "Готовые".into()),
        (Filter::Bad, format!("Ошибки {}", w.count(Filter::Bad))),
    ]
    .into_iter()
    .fold(Row::new().spacing(2), |row, (kind, label)| {
        let on = w.filter == kind;
        row.push(
            iced::widget::button(
                container(
                    hint(label)
                        .font(SEMI)
                        .color(if on { INK } else { MUTE })
                        .wrapping(iced::widget::text::Wrapping::None),
                )
                .center(Fill),
            )
            .width(iced::Length::FillPortion(match kind {
                Filter::All => 40,
                Filter::Work => 89,
                Filter::Done => 72,
                Filter::Bad => 80,
            }))
            .height(32)
            .padding(0)
            .style(move |_, _| iced::widget::button::Style {
                background: on.then_some(RAISE.into()),
                text_color: INK,
                border: round(iced::Color::TRANSPARENT, 0., 6.),
                ..Default::default()
            })
            .on_press(go(Do::Filter(kind))),
        )
    });
    let found = w.filtered();
    let total = found.len();
    let mut rows = Column::new();
    let mut day = String::new();
    for m in found.into_iter().take(w.visible) {
        let own = w.day(m);
        if own != day {
            rows = rows.push(
                container(hint(own.clone()).size(13)).padding(Padding::new(8.).top(12).bottom(6)),
            );
            day = own;
        }
        rows = rows.push(entry(app, m));
    }
    if total == 0 {
        rows = rows.push(
            container(
                hint(if w.items.is_empty() {
                    "Здесь появятся ваши материалы."
                } else {
                    "Ничего не найдено. Измените запрос или фильтр."
                })
                .size(13),
            )
            .padding(Padding::new(8.).top(12).bottom(6)),
        );
    }
    if total > w.visible {
        rows = rows.push(container(press("Показать ещё 25", go(Do::More)).flat()).padding([10, 8]));
    }
    boxed(
        column![
            container(column![search, filters].spacing(10))
                .padding(Padding::new(14.).top(8).bottom(10)),
            container(
                scroll(rows.width(Fill).padding(Padding::new(8.).top(0).bottom(10))).height(Fill)
            )
            .height(Fill),
            container(link_sized("Папки", SMALL, open(Page::Folders)))
                .padding(Padding::new(14.).top(8).bottom(12))
        ],
        SIDE,
        0.,
    )
    .width(Fill)
    .height(Fill)
    .into()
}
