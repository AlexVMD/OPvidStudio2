//! Colours, type and controls of the OPvid Studio window.
pub use super::{
    icons::{Cover, Icon},
    line::{line, raw_line},
};
use crate::Message;
use iced::{
    Border, Center, Color, Element, Fill, Font, Length, Padding, Shrink, Theme,
    border::Radius,
    color,
    font::{Family, Weight},
    widget::{
        Button, Column, Container, Row, button, canvas, column, container, rich_text, row,
        scrollable, space, stack, svg, text, text_input, tooltip,
    },
};

pub const BG: Color = color!(0x1d1b1a);
pub const SIDE: Color = color!(0x242120);
pub const PANEL: Color = color!(0x2c2927);
pub const RAISE: Color = color!(0x393532);
pub const HOVER: Color = color!(0x443f3b);
pub const LINE: Color = color!(0x453f3b);
pub const EDGE: Color = color!(0x8a8079);
pub const INK: Color = color!(0xf6f2ee);
pub const MUTE: Color = color!(0xb9afa7);
pub const ORANGE: Color = color!(0xff8a1f);
pub const ORANGE_HOVER: Color = color!(0xffa04a);
pub const ORANGE_INK: Color = color!(0x1c0f03);
pub const OK: Color = color!(0x7fd1a2);
pub const BAD: Color = color!(0xff9b87);
pub const SOFT: Color = color!(0x2f2b29);
pub const ROW: Color = color!(0x262322);
pub const RUN: Color = color!(0x6a3b12);
pub const RUN_INK: Color = color!(0xffe3c9);
pub const BAR: Color = color!(0x5a524d);
pub const ALARM: Color = color!(0x4a2620);
pub const ALARM_BUTTON: Color = color!(0x6a372e);
pub const SELECTION: Color = color!(0x7a4a1c);
pub const SCROLL: Color = color!(0x6b625c);

pub const UI: Font = Font::with_name("Segoe UI");
pub const SEMI: Font = Font {
    family: Family::Name("Segoe UI"),
    weight: Weight::Semibold,
    ..Font::DEFAULT
};
pub const BOLD: Font = Font {
    family: Family::Name("Segoe UI"),
    weight: Weight::Bold,
    ..Font::DEFAULT
};
pub const BODY: f32 = 14.5;
pub const SMALL: f32 = 13.5;
pub const LH: f32 = 1.45;

pub type El<'a> = Element<'a, Message>;

pub fn t<'a>(value: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(crate::i18n::label(value.into_fragment()))
        .size(BODY)
        .line_height(LH)
}
pub fn hint<'a>(value: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(crate::i18n::label(value.into_fragment()))
        .size(SMALL)
        .line_height(LH)
        .color(MUTE)
}
pub fn bold<'a>(value: impl text::IntoFragment<'a>) -> text::Text<'a> {
    t(value).font(BOLD)
}
pub fn head<'a>(value: impl text::IntoFragment<'a>, size: f32) -> text::Text<'a> {
    text(crate::i18n::label(value.into_fragment()))
        .size(size)
        .line_height(1.2)
        .font(BOLD)
}
/// Part of a sentence. `Some(message)` makes it a link.
pub enum Part {
    Plain(String),
    Strong(String),
    Link(&'static str, Message),
}
pub fn phrase<'a>(parts: Vec<Part>, size: f32, color: Color) -> El<'a> {
    let spans: Vec<text::Span<'a, Message>> = parts
        .into_iter()
        .map(|p| match p {
            Part::Plain(s) => text::Span::new(crate::i18n::tr(s)),
            Part::Strong(s) => text::Span::new(crate::i18n::tr(s)).font(BOLD).color(INK),
            Part::Link(s, m) => text::Span::new(crate::i18n::tr(s))
                .font(SEMI)
                .color(INK)
                .underline(true)
                .link(m),
        })
        .collect();
    rich_text(spans)
        .on_link_click(|m| m)
        .size(size)
        .line_height(LH)
        .color(color)
        .into()
}
pub fn icon_sized<'a>(icon: Icon, size: f32, color: Color) -> El<'a> {
    svg(icon.handle())
        .width(size)
        .height(size)
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}
pub fn icon<'a>(icon: Icon, color: Color) -> El<'a> {
    icon_sized(icon, 18., color)
}
pub fn round(color: Color, width: f32, radius: impl Into<Radius>) -> Border {
    Border {
        color,
        width,
        radius: radius.into(),
    }
}
pub fn fill(color: Color, radius: impl Into<Radius>) -> container::Style {
    container::Style {
        background: Some(color.into()),
        border: round(Color::TRANSPARENT, 0., radius),
        ..Default::default()
    }
}
pub fn boxed<'a>(content: impl Into<El<'a>>, color: Color, radius: f32) -> Container<'a, Message> {
    container(content).style(move |_| fill(color, radius))
}

/// The role of a button decides its colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Raise,
    Main,
    Flat,
    /// Flat and grey: a secondary action that repeats in every row.
    Quiet,
    Red,
    Alarm,
    Toast,
    Pressed,
}
impl Look {
    pub fn ink(self) -> Color {
        match self {
            Self::Main => ORANGE_INK,
            Self::Red => BAD,
            Self::Quiet => MUTE,
            Self::Pressed => BG,
            Self::Toast => Color::WHITE,
            _ => INK,
        }
    }
    pub fn style(self, status: button::Status, radius: f32) -> button::Style {
        let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let back = match (self, over) {
            (Self::Main, false) => ORANGE,
            (Self::Main, true) => ORANGE_HOVER,
            (Self::Flat | Self::Quiet, false) => Color::TRANSPARENT,
            (Self::Flat, true) => RAISE,
            (Self::Alarm, false) => ALARM_BUTTON,
            (Self::Toast, false) => BG,
            (Self::Pressed, _) => INK,
            (_, true) => HOVER,
            _ => RAISE,
        };
        let fade = if status == button::Status::Disabled {
            0.55
        } else {
            1.
        };
        button::Style {
            background: Some(back.scale_alpha(fade).into()),
            text_color: self.ink().scale_alpha(fade),
            border: round(Color::TRANSPARENT, 0., radius),
            ..Default::default()
        }
    }
}
pub struct Press<'a> {
    icon: Option<Icon>,
    label: Option<std::borrow::Cow<'a, str>>,
    look: Look,
    big: bool,
    message: Option<Message>,
}
pub fn press<'a>(
    label: impl Into<std::borrow::Cow<'a, str>>,
    message: impl Into<Option<Message>>,
) -> Press<'a> {
    Press {
        icon: None,
        label: Some(label.into()),
        look: Look::Raise,
        big: false,
        message: message.into(),
    }
}
/// A square button. The name is shown when the pointer rests on it.
pub fn glyph<'a>(
    icon: Icon,
    name: &'a str,
    big: bool,
    look: Look,
    message: impl Into<Option<Message>>,
) -> El<'a> {
    let side = if big { 44. } else { 36. };
    let message = message.into();
    let ink = look
        .ink()
        .scale_alpha(if message.is_none() { 0.55 } else { 1. });
    tip(
        button(container(self::icon(icon, ink)).center(Fill))
            .width(side)
            .height(side)
            .padding(0)
            .style(move |_, s| look.style(s, if big { 10. } else { 6. }))
            .on_press_maybe(message),
        name,
    )
}
pub fn tip<'a>(content: impl Into<El<'a>>, label: impl text::IntoFragment<'a>) -> El<'a> {
    tooltip(
        content,
        container(
            text(crate::i18n::label(label.into_fragment()))
                .size(13)
                .line_height(1.35)
                .color(INK),
        )
        .padding([5, 9])
        .max_width(420)
        .style(|_| container::Style {
            border: round(LINE, 1., 6.),
            ..fill(RAISE, 6.)
        }),
        tooltip::Position::Bottom,
    )
    .gap(6)
    .delay(std::time::Duration::from_millis(450))
    .into()
}
impl<'a> Press<'a> {
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }
    pub fn main(self) -> Self {
        self.look(Look::Main)
    }
    pub fn flat(self) -> Self {
        self.look(Look::Flat)
    }
    pub fn red(self) -> Self {
        self.look(Look::Red)
    }
    pub fn big(mut self) -> Self {
        self.big = true;
        self
    }
    pub fn when(mut self, on: bool) -> Self {
        if !on {
            self.message = None;
        }
        self
    }
}
impl<'a> From<Press<'a>> for El<'a> {
    fn from(p: Press<'a>) -> Self {
        let main = p.look == Look::Main;
        let big = p.big || main;
        let fade = if p.message.is_none() { 0.55 } else { 1. };
        let mut inner = Row::new().spacing(8).align_y(Center);
        if let Some(i) = p.icon {
            inner = inner.push(icon(i, p.look.ink().scale_alpha(fade)));
        }
        if let Some(label) = p.label {
            inner = inner.push(
                text(crate::i18n::label(label))
                    .size(if main { 15.5 } else { BODY })
                    .line_height(LH)
                    .font(SEMI)
                    .wrapping(text::Wrapping::None),
            );
        }
        button(container(inner).center_y(Fill))
            .height(if big { 44 } else { 36 })
            .padding([0., if main { 22. } else { 14. }])
            .style(move |_, s| p.look.style(s, if big { 10. } else { 6. }))
            .on_press_maybe(p.message)
            .into()
    }
}
pub fn link<'a>(label: impl Into<String>, message: Message) -> El<'a> {
    link_sized(label, BODY, message)
}
pub fn link_sized<'a>(label: impl Into<String>, size: f32, message: Message) -> El<'a> {
    button(line(label).size(size).font(SEMI).shrink().underline(EDGE))
        .padding(0)
        .style(|_, _| bare(INK))
        .on_press(message)
        .into()
}
pub fn bare(ink: Color) -> button::Style {
    button::Style {
        background: None,
        text_color: ink,
        ..Default::default()
    }
}
/// A button whose whole area is drawn by the caller.
pub fn surface<'a>(
    content: impl Into<El<'a>>,
    normal: Option<Color>,
    hover: Color,
    radius: impl Into<Radius>,
    message: impl Into<Option<Message>>,
) -> Button<'a, Message> {
    let radius = radius.into();
    button(content)
        .padding(0)
        .style(move |_, s| button::Style {
            background: if matches!(s, button::Status::Hovered | button::Status::Pressed) {
                Some(hover.into())
            } else {
                normal.map(Into::into)
            },
            text_color: INK,
            border: round(Color::TRANSPARENT, 0., radius),
            ..Default::default()
        })
        .on_press_maybe(message.into())
}
pub fn segments<'a, T: PartialEq + 'a>(
    chosen: &T,
    items: impl IntoIterator<Item = (T, &'a str, Option<Icon>)>,
    message: impl Fn(T) -> Option<Message>,
) -> El<'a> {
    let row = items
        .into_iter()
        .fold(Row::new().spacing(3), |row, (value, label, glyph)| {
            let on = &value == chosen;
            let message = message(value);
            let ink =
                if on { INK } else { MUTE }.scale_alpha(if message.is_none() { 0.5 } else { 1. });
            let mut inner = Row::new().spacing(8).align_y(Center);
            if let Some(g) = glyph {
                inner = inner.push(icon(g, ink));
            }
            inner = inner.push(
                t(label.to_owned())
                    .font(SEMI)
                    .wrapping(text::Wrapping::None),
            );
            row.push(
                button(container(inner).center_y(Fill))
                    .height(36)
                    .padding([0, 13])
                    .style(move |_, s| button::Style {
                        background: on.then_some(RAISE.into()),
                        text_color: if s == button::Status::Hovered {
                            INK
                        } else {
                            ink
                        },
                        border: round(Color::TRANSPARENT, 0., 7.),
                        ..Default::default()
                    })
                    .on_press_maybe(message),
            )
        });
    boxed(row.wrap().vertical_spacing(3), BG, 10.)
        .padding(3)
        .into()
}
pub fn check<'a>(
    on: bool,
    label: impl text::IntoFragment<'a>,
    message: impl Into<Option<Message>>,
) -> El<'a> {
    let message = message.into();
    let fade = if message.is_none() { 0.6 } else { 1. };
    let mark: El<'a> = if on {
        container(icon_sized(Icon::Ok, 15., ORANGE_INK))
            .center(Fill)
            .into()
    } else {
        space().into()
    };
    button(
        row![
            container(mark)
                .width(20)
                .height(20)
                .style(move |_| container::Style {
                    border: round(if on { ORANGE } else { EDGE }.scale_alpha(fade), 1.5, 5.),
                    ..fill(if on { ORANGE } else { BG }.scale_alpha(fade), 5.)
                }),
            t(label).color(INK.scale_alpha(fade))
        ]
        .spacing(9)
        .align_y(Center)
        .height(32),
    )
    .padding(0)
    .style(|_, _| bare(INK))
    .on_press_maybe(message)
    .into()
}
pub fn switch<'a>(
    on: bool,
    label: impl text::IntoFragment<'a>,
    message: impl Into<Option<Message>>,
) -> El<'a> {
    let message = message.into();
    let fade = if message.is_none() { 0.55 } else { 1. };
    let knob = boxed(
        space(),
        if on { ORANGE_INK } else { MUTE }.scale_alpha(fade),
        7.,
    )
    .width(14)
    .height(14);
    let track = container(knob)
        .width(44)
        .height(24)
        .padding(5)
        .align_x(if on {
            iced::alignment::Horizontal::Right
        } else {
            iced::alignment::Horizontal::Left
        })
        .style(move |_| container::Style {
            border: round(if on { ORANGE } else { EDGE }.scale_alpha(fade), 1.5, 12.),
            ..fill(if on { ORANGE } else { BG }.scale_alpha(fade), 12.)
        });
    let label = label.into_fragment();
    let mut inner = Row::new().push(track).align_y(Center).height(32);
    if !label.is_empty() {
        inner = inner.spacing(11).push(t(label).font(SEMI));
    }
    button(inner)
        .padding(0)
        .style(|_, _| bare(INK))
        .on_press_maybe(message)
        .into()
}

/// A list item with its own caption.
#[derive(Clone, Debug)]
pub struct Item<T>(pub T, pub String);
impl<T: PartialEq> PartialEq for Item<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<T> std::fmt::Display for Item<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}
pub fn names<T: Copy + ToString>(items: &[T]) -> Vec<Item<T>> {
    items.iter().map(|v| Item(*v, v.to_string())).collect()
}
pub fn select<'a, T: Clone + PartialEq + 'a>(
    items: Vec<Item<T>>,
    chosen: &T,
    width: impl Into<Length>,
    message: impl Fn(T) -> Message + 'a,
) -> El<'a> {
    select_raw(
        items
            .into_iter()
            .map(|Item(value, label)| Item(value, crate::i18n::tr(label)))
            .collect(),
        chosen,
        width,
        message,
    )
}
/// Names from the user or provider are display data, never translation keys.
pub fn select_raw<'a, T: Clone + PartialEq + 'a>(
    items: Vec<Item<T>>,
    chosen: &T,
    width: impl Into<Length>,
    message: impl Fn(T) -> Message + 'a,
) -> El<'a> {
    let list = super::pick::pick(
        items
            .into_iter()
            .map(|Item(value, text)| super::pick::Entry {
                text,
                chosen: value == *chosen,
                message: message(value),
            })
            .collect(),
    );
    let arrow = container(chevron())
        .align_right(Fill)
        .center_y(Fill)
        .padding(Padding::ZERO.right(12));
    stack![list, arrow].width(width).height(40).into()
}
fn chevron<'a>() -> El<'a> {
    svg(svg::Handle::from_memory(
        br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 8" fill="none" stroke="#b9afa7" stroke-width="2"><path d="m1 1 5 5 5-5"/></svg>"##
            .as_slice(),
    ))
    .width(12)
    .height(8)
    .into()
}
/// Shown instead of a list when only one value is possible.
pub fn locked<'a>(value: impl Into<String>, width: impl Into<Length>) -> El<'a> {
    container(line(value).color(INK.scale_alpha(0.6)))
        .width(width)
        .height(40)
        .padding([0, 12])
        .center_y(40)
        .style(|_| container::Style {
            border: round(EDGE.scale_alpha(0.6), 1., 6.),
            ..fill(BG, 6.)
        })
        .into()
}
pub fn input_style(status: text_input::Status) -> text_input::Style {
    let edge = match status {
        text_input::Status::Focused { .. } => ORANGE,
        text_input::Status::Hovered => MUTE,
        _ => EDGE,
    };
    text_input::Style {
        background: BG.into(),
        border: round(edge, 1., 6.),
        icon: MUTE,
        placeholder: MUTE,
        value: INK,
        selection: SELECTION,
    }
}
pub fn plain_input(ink: Color) -> text_input::Style {
    text_input::Style {
        background: Color::TRANSPARENT.into(),
        border: Border::default(),
        icon: MUTE,
        placeholder: MUTE,
        value: ink,
        selection: SELECTION,
    }
}
pub fn entry<'a>(placeholder: &str, value: &str) -> text_input::TextInput<'a, Message> {
    raw_entry(&crate::i18n::tr(placeholder), value)
}
fn raw_entry<'a>(placeholder: &str, value: &str) -> text_input::TextInput<'a, Message> {
    text_input(placeholder, value)
        .size(BODY)
        .font(UI)
        .line_height(text::LineHeight::Absolute(24.into()))
        .padding([8, 12])
        .style(|_, s| input_style(s))
}
/// The ending of a file name stays outside of the editable part.
pub fn named<'a>(
    placeholder: &str,
    value: &str,
    ending: Option<String>,
    write: impl Fn(String) -> Message + 'a,
) -> El<'a> {
    let input = raw_entry(placeholder, value).on_input(write);
    let Some(ending) = ending else {
        return input.into();
    };
    container(row![
        input
            .padding(Padding::new(8.).left(12).right(4))
            .style(|_, _| plain_input(INK)),
        container(t(ending).color(MUTE)).padding([8, 12])
    ])
    .style(|_| container::Style {
        background: Some(BG.into()),
        border: round(EDGE, 1., 6.),
        ..Default::default()
    })
    .into()
}
pub fn field<'a>(
    label: impl text::IntoFragment<'a>,
    control: impl Into<El<'a>>,
    note: Option<String>,
) -> El<'a> {
    let mut c = column![hint(label), control.into()].spacing(6).width(Fill);
    if let Some(note) = note {
        c = c.push(hint(note));
    }
    c.into()
}
/// Equal columns no narrower than `least`, as many as fit in `width`.
pub fn grid<'a>(items: Vec<El<'a>>, width: f32, least: f32, gap: f32) -> El<'a> {
    let columns = (((width + gap) / (least + gap)).floor() as usize).clamp(1, items.len().max(1));
    let mut all = Column::new().spacing(gap).width(Fill);
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        let mut line = Row::new().spacing(gap);
        for _ in 0..columns {
            line = line.push(match items.next() {
                Some(item) => container(item).width(Fill),
                None => container(space()).width(Fill),
            });
        }
        all = all.push(line);
    }
    all.into()
}
/// Left part, then the actions at the far edge. Two lines if there is no room.
pub fn ends<'a>(left: impl Into<El<'a>>, right: impl Into<El<'a>>, split: bool) -> El<'a> {
    if split {
        column![left.into(), right.into()].spacing(8).into()
    } else {
        row![container(left).width(Fill), right.into()]
            .spacing(8)
            .align_y(Center)
            .into()
    }
}
pub fn wrapped<'a>(items: Vec<El<'a>>) -> El<'a> {
    Row::from_vec(items)
        .spacing(8)
        .align_y(Center)
        .wrap()
        .vertical_spacing(8)
        .into()
}
pub fn path<'a>(icon_name: Icon, value: impl Into<String>) -> El<'a> {
    row![icon(icon_name, MUTE), raw_line(value).color(MUTE)]
        .spacing(10)
        .align_y(Center)
        .into()
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Bad,
}
pub fn note<'a>(glyph: Icon, content: impl Into<El<'a>>, tone: Tone) -> El<'a> {
    let (back, ink) = if tone == Tone::Bad {
        (ALARM, BAD)
    } else {
        (RAISE, INK)
    };
    boxed(
        row![
            container(icon(glyph, ink)).padding(Padding::ZERO.top(2)),
            container(content).width(Fill)
        ]
        .spacing(11),
        back,
        10.,
    )
    .padding([12, 14])
    .width(Fill)
    .into()
}
pub fn card<'a>(title: Option<&'a str>, rows: Vec<El<'a>>) -> El<'a> {
    let mut body = Column::new().width(Fill);
    if let Some(title) = title {
        body = body.push(
            container(t(title).size(16).line_height(LH).font(BOLD))
                .padding(Padding::ZERO.top(14).bottom(6)),
        );
    }
    for (i, item) in rows.into_iter().enumerate() {
        if i > 0 {
            body = body.push(boxed(space(), LINE, 0.).width(Fill).height(1));
        }
        body = body.push(item);
    }
    boxed(body, PANEL, 14.).padding([4, 18]).width(Fill).into()
}
pub fn block<'a>(content: impl Into<El<'a>>) -> El<'a> {
    boxed(content, PANEL, 14.)
        .padding([18, 18])
        .width(Fill)
        .into()
}
/// A settings row. The caption is on the left and the controls are on the right.
pub fn item<'a>(
    title: impl Into<El<'a>>,
    note: Option<El<'a>>,
    controls: Vec<El<'a>>,
    split: bool,
) -> El<'a> {
    let mut left = Column::new().push(title).width(Fill);
    if let Some(note) = note {
        left = left.push(note);
    }
    let right = wrapped(controls);
    container(if split {
        Element::from(column![left, right].spacing(6))
    } else {
        row![left, container(right).width(Shrink)]
            .spacing(24)
            .align_y(Center)
            .into()
    })
    .padding([12, 0])
    .into()
}
pub fn name<'a>(value: impl text::IntoFragment<'a>) -> El<'a> {
    t(value).font(SEMI).into()
}
pub fn meter<'a>(percent: f32, height: f32) -> El<'a> {
    let part = (percent.clamp(0., 100.) * 10.) as u16;
    let mut bar = Row::new().height(height).width(Fill);
    if part > 0 {
        bar = bar.push(
            boxed(space(), ORANGE, height / 2.)
                .width(Length::FillPortion(part))
                .height(Fill),
        );
    }
    if part < 1000 {
        bar = bar.push(space().width(Length::FillPortion(1000 - part)));
    }
    boxed(bar, BAR, height / 2.)
        .width(Fill)
        .height(height)
        .into()
}
pub fn scroll<'a>(content: impl Into<El<'a>>) -> scrollable::Scrollable<'a, Message> {
    scrollable(content)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(10)
                .scroller_width(8)
                .margin(2),
        ))
        .style(scroll_style)
}
pub fn scroll_style(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let mut style = scrollable::default(theme, status);
    for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
        rail.background = None;
        rail.border = Border::default();
        rail.scroller.background = SCROLL.into();
        rail.scroller.border = round(Color::TRANSPARENT, 0., 4.);
    }
    style
}
/// A dashed frame: an empty start and the target for dropped files.
struct Dashes(Color, f32);
impl<M> canvas::Program<M> for Dashes {
    type State = ();
    fn draw(
        &self,
        (): &(),
        renderer: &iced::Renderer,
        _: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let half = self.1 / 2.;
        let shape = canvas::Path::rounded_rectangle(
            iced::Point::new(half, half),
            iced::Size::new(bounds.width - self.1, bounds.height - self.1),
            14.into(),
        );
        let dashes = [self.1 * 3., self.1 * 2.];
        frame.stroke(
            &shape,
            canvas::Stroke {
                line_dash: canvas::LineDash {
                    segments: &dashes,
                    offset: 0,
                },
                ..canvas::Stroke::default()
                    .with_color(self.0)
                    .with_width(self.1)
            },
        );
        vec![frame.into_geometry()]
    }
}
pub fn dashed<'a>(color: Color, width: f32) -> El<'a> {
    canvas(Dashes(color, width)).width(Fill).height(Fill).into()
}
pub fn picture<'a>(
    preview: Option<&iced::widget::image::Handle>,
    cover: Cover,
    width: f32,
    radius: f32,
) -> El<'a> {
    let height = (width * 9. / 16.).round();
    match preview {
        Some(handle) => iced::widget::image(handle.clone())
            .width(width)
            .height(height)
            .content_fit(iced::ContentFit::Cover)
            .border_radius(radius)
            .into(),
        None => svg(cover.handle()).width(width).height(height).into(),
    }
}
