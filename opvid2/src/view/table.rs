//! The recognised text and its translation on a shared time scale.
//! Only visible rows are painted. Text can be selected with the mouse and copied.
use super::kit::{INK, MUTE, UI};
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, clipboard, layout, mouse, renderer,
    text::{self, Paragraph as _, Text},
    widget::{Operation, Tree, tree},
};
use iced::{
    Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, alignment,
    keyboard,
};
use std::sync::Arc;

type Paragraph = <Renderer as text::Renderer>::Paragraph;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phrase {
    pub time: String,
    pub text: String,
    pub translated: Option<String>,
}
const PAD: Vector = Vector::new(16., 8.);
const GAP: f32 = 14.;
pub const TIME: f32 = 62.;
const SIZE: f32 = 15.;

pub struct Table {
    rows: Arc<Vec<Phrase>>,
    two: bool,
}
pub fn table(rows: Arc<Vec<Phrase>>, two: bool) -> Table {
    Table { rows, two }
}
struct Row {
    y: f32,
    height: f32,
    time: Paragraph,
    text: Paragraph,
    translated: Option<Paragraph>,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Mark(usize, usize);
#[derive(Default)]
struct State {
    rows: Vec<Row>,
    source: Option<Arc<Vec<Phrase>>>,
    width: f32,
    two: bool,
    height: f32,
    // The second column has its own selection, like in a book with two columns.
    column: bool,
    anchor: Option<Mark>,
    head: Option<Mark>,
    dragging: bool,
    painted: Vec<Rectangle>,
}
fn paragraph(content: &str, width: f32, size: f32, height: f32) -> Paragraph {
    Paragraph::with_text(Text {
        content,
        bounds: Size::new(width.max(1.), f32::INFINITY),
        size: size.into(),
        line_height: text::LineHeight::Relative(height),
        font: UI,
        align_x: text::Alignment::Default,
        align_y: alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::WordOrGlyph,
    })
}
impl State {
    fn columns(&self) -> (f32, f32) {
        let first = PAD.x + TIME + GAP;
        let room = self.width - first - PAD.x;
        if self.two {
            let half = (room - GAP) / 2.;
            (half, first + half + GAP)
        } else {
            (room, first)
        }
    }
    fn arrange(&mut self, rows: &Arc<Vec<Phrase>>, two: bool, width: f32) {
        let same = self.source.as_ref().is_some_and(|r| Arc::ptr_eq(r, rows)) && self.two == two;
        if same && self.width == width {
            return;
        }
        self.width = width;
        self.two = two;
        let (room, _) = self.columns();
        if same {
            for row in &mut self.rows {
                row.text.resize(Size::new(room.max(1.), f32::INFINITY));
                if let Some(p) = &mut row.translated {
                    p.resize(Size::new(room.max(1.), f32::INFINITY));
                }
            }
        } else {
            self.rows = rows
                .iter()
                .map(|r| Row {
                    y: 0.,
                    height: 0.,
                    time: paragraph(&r.time, TIME, 13.5, 1.7),
                    text: paragraph(&r.text, room, SIZE, 1.5),
                    translated: two.then(|| {
                        paragraph(r.translated.as_deref().unwrap_or_default(), room, SIZE, 1.5)
                    }),
                })
                .collect();
            self.source = Some(rows.clone());
            self.anchor = None;
            self.head = None;
            self.dragging = false;
        }
        let mut y = 0.;
        for row in &mut self.rows {
            row.y = y;
            row.height = row
                .text
                .min_height()
                .max(row.translated.as_ref().map_or(0., Paragraph::min_height))
                .max(SIZE * 1.5)
                + PAD.y * 2.;
            y += row.height;
        }
        self.height = y;
        self.highlight();
    }
    fn mark(&self, at: Point, column: bool) -> Option<Mark> {
        let index = self
            .rows
            .partition_point(|r| r.y + r.height <= at.y)
            .min(self.rows.len().checked_sub(1)?);
        let row = &self.rows[index];
        let source = &self.source.as_ref()?[index];
        let (shape, content, x) = if column {
            (
                row.translated.as_ref()?,
                source.translated.as_deref().unwrap_or_default(),
                self.columns().1,
            )
        } else {
            (&row.text, source.text.as_str(), PAD.x + TIME + GAP)
        };
        let local = Point::new(at.x - x, at.y - row.y - PAD.y);
        let offset = if local.y < 0. {
            0
        } else if local.y >= shape.min_height() {
            content.len()
        } else {
            shape
                .hit_test(Point::new(local.x.max(0.), local.y))
                .map_or(content.len(), text::Hit::cursor)
        };
        let mut offset = offset.min(content.len());
        while !content.is_char_boundary(offset) {
            offset -= 1;
        }
        Some(Mark(index, offset))
    }
    fn range(&self) -> Option<(Mark, Mark)> {
        let (a, b) = (self.anchor?, self.head?);
        (a != b).then_some((a.min(b), a.max(b)))
    }
    fn content(&self, index: usize) -> &str {
        self.source.as_ref().map_or("", |rows| {
            let row = &rows[index];
            if self.column {
                row.translated.as_deref().unwrap_or_default()
            } else {
                &row.text
            }
        })
    }
    fn selected(&self) -> Option<String> {
        let (from, to) = self.range()?;
        let parts: Vec<_> = (from.0..=to.0)
            .map(|i| {
                let text = self.content(i);
                let start = if i == from.0 { from.1 } else { 0 };
                let end = if i == to.0 { to.1 } else { text.len() };
                &text[start..end]
            })
            .collect();
        Some(parts.join("\n"))
    }
    fn highlight(&mut self) {
        self.painted.clear();
        let Some((from, to)) = self.range() else {
            return;
        };
        let (room, second) = self.columns();
        let x = if self.column {
            second
        } else {
            PAD.x + TIME + GAP
        };
        let mut areas = Vec::new();
        for i in from.0..=to.0 {
            let text = self.content(i);
            let start = if i == from.0 { from.1 } else { 0 };
            let end = if i == to.0 { to.1 } else { text.len() };
            if start >= end {
                continue;
            }
            let spans: [text::Span<'_, ()>; 3] = [
                text::Span::new(&text[..start]),
                text::Span::new(&text[start..end]),
                text::Span::new(&text[end..]),
            ];
            let shape = Paragraph::with_spans(Text {
                content: &spans[..],
                bounds: Size::new(room.max(1.), f32::INFINITY),
                size: SIZE.into(),
                line_height: text::LineHeight::Relative(1.5),
                font: UI,
                align_x: text::Alignment::Default,
                align_y: alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::WordOrGlyph,
            });
            let top = Vector::new(x, self.rows[i].y + PAD.y);
            areas.extend(shape.span_bounds(1).into_iter().map(|b| b + top));
        }
        self.painted = areas;
    }
}
fn cell(content: &Paragraph, at: Point, color: Color, renderer: &mut Renderer, view: Rectangle) {
    use text::Renderer as _;
    renderer.fill_paragraph(content, at, color, view);
}
impl<Message> Widget<Message, Theme, Renderer> for Table {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }
    fn layout(&mut self, tree: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let width = limits.max().width;
        state.arrange(&self.rows, self.two, width);
        layout::Node::new(Size::new(width, state.height))
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let origin = layout.bounds();
        let second = state.columns().1;
        for (row, phrase) in state.rows.iter().zip(self.rows.iter()) {
            let mut say = |x: f32, p: &Paragraph, text: &str| {
                let at = Point::new(origin.x + x, origin.y + row.y + PAD.y);
                operation.text(None, Rectangle::new(at, p.min_bounds()), text);
            };
            say(PAD.x, &row.time, &phrase.time);
            say(PAD.x + TIME + GAP, &row.text, &phrase.text);
            if let (Some(p), Some(text)) = (&row.translated, &phrase.translated) {
                say(second, p, text);
            }
        }
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        board: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let inside = cursor
                    .position_over(bounds)
                    .filter(|p| viewport.contains(*p));
                let before = state.anchor.is_some();
                state.anchor = None;
                state.head = None;
                state.dragging = false;
                if let Some(p) = inside {
                    let at = p - Vector::new(bounds.x, bounds.y);
                    state.column = state.two && at.x >= state.columns().1 - GAP / 2.;
                    state.anchor = state.mark(at, state.column);
                    state.head = state.anchor;
                    state.dragging = true;
                    shell.capture_event();
                }
                if before || inside.is_some() {
                    state.highlight();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.dragging
                    && let Some(p) = cursor.land().position()
                {
                    let at = p - Vector::new(bounds.x, bounds.y);
                    let head = state.mark(at, state.column);
                    if head != state.head {
                        state.head = head;
                        state.highlight();
                    }
                }
                // Repaint the row under the pointer.
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.dragging = false;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                physical_key: keyboard::key::Physical::Code(code),
                modifiers,
                ..
            }) if modifiers.command() && !shell.is_event_captured() => match code {
                keyboard::key::Code::KeyC => {
                    if let Some(text) = state.selected() {
                        board.write(clipboard::Kind::Standard, text);
                        shell.capture_event();
                    }
                }
                keyboard::key::Code::KeyA if state.anchor.is_some() => {
                    let last = state.rows.len() - 1;
                    state.anchor = Some(Mark(0, 0));
                    state.head = Some(Mark(last, state.content(last).len()));
                    state.highlight();
                    shell.request_redraw();
                    shell.capture_event();
                }
                _ => {}
            },
            _ => {}
        }
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        if state.dragging
            || cursor
                .position_in(layout.bounds())
                .is_some_and(|p| p.x > PAD.x + TIME)
        {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let Some(view) = bounds.intersection(viewport) else {
            return;
        };
        let origin = Vector::new(bounds.x, bounds.y);
        let (_, second) = state.columns();
        let first = state
            .rows
            .partition_point(|r| bounds.y + r.y + r.height < view.y);
        let shown = || {
            state.rows[first..]
                .iter()
                .take_while(|r| bounds.y + r.y <= view.y + view.height)
        };
        if let Some(p) = cursor.position_over(view)
            && let Some(row) = shown().find(|r| {
                let y = p.y - bounds.y;
                y >= r.y && y < r.y + r.height
            })
        {
            let area = Rectangle::new(
                Point::new(bounds.x, bounds.y + row.y),
                Size::new(bounds.width, row.height),
            );
            if let Some(area) = area.intersection(&view) {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: area,
                        ..Default::default()
                    },
                    super::kit::ROW,
                );
            }
        }
        for area in &state.painted {
            if let Some(area) = (*area + origin).intersection(&view) {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: area,
                        ..Default::default()
                    },
                    super::kit::SELECTION,
                );
            }
        }
        for row in shown() {
            let top = bounds.y + row.y + PAD.y;
            let x = bounds.x + PAD.x;
            cell(&row.time, Point::new(x, top), MUTE, renderer, view);
            cell(
                &row.text,
                Point::new(x + TIME + GAP, top),
                if state.two { MUTE } else { INK },
                renderer,
                view,
            );
            if let Some(p) = &row.translated {
                cell(p, Point::new(bounds.x + second, top), INK, renderer, view);
            }
        }
    }
}
impl<'a, Message: 'a> From<Table> for Element<'a, Message> {
    fn from(table: Table) -> Self {
        Element::new(table)
    }
}
