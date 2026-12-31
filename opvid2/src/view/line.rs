//! One line of text that ends with an ellipsis when it does not fit.
use super::kit::{BODY, LH, ORANGE};
use iced::advanced::{
    Layout, Widget, layout, mouse, renderer,
    text::{self, Paragraph as _, Text},
    widget::{Operation, Tree, tree},
};
use iced::{Color, Element, Font, Length, Rectangle, Renderer, Size, Theme, alignment};

type Paragraph = <Renderer as text::Renderer>::Paragraph;

pub struct Line {
    content: String,
    size: f32,
    font: Font,
    color: Option<Color>,
    width: Length,
    height: f32,
    underline: Option<Color>,
}
pub fn line(content: impl Into<String>) -> Line {
    raw_line(crate::i18n::tr(content))
}
pub fn raw_line(content: impl Into<String>) -> Line {
    Line {
        content: content.into(),
        size: BODY,
        font: super::kit::UI,
        color: None,
        width: Length::Fill,
        height: LH,
        underline: None,
    }
}
impl Line {
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
    pub fn font(mut self, font: Font) -> Self {
        self.font = font;
        self
    }
    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }
    pub fn shrink(mut self) -> Self {
        self.width = Length::Shrink;
        self
    }
    /// A rule below the words. It turns orange under the pointer.
    pub fn underline(mut self, color: Color) -> Self {
        self.underline = Some(color);
        self
    }
    fn paragraph(&self, content: &str) -> Paragraph {
        Paragraph::with_text(Text {
            content,
            bounds: Size::INFINITE,
            size: self.size.into(),
            line_height: text::LineHeight::Relative(self.height),
            font: self.font,
            align_x: text::Alignment::Default,
            align_y: alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        })
    }
}
#[derive(Default)]
struct State {
    paragraph: Paragraph,
    content: String,
    font: Option<Font>,
    size: f32,
    room: f32,
}
impl<Message> Widget<Message, Theme, Renderer> for Line {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }
    fn layout(&mut self, tree: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let room = limits.width(self.width).max().width;
        if state.content != self.content
            || state.size != self.size
            || state.font != Some(self.font)
            || state.room != room
        {
            state.paragraph = self.paragraph(&self.content);
            if state.paragraph.min_width() > room + 0.5 {
                let ends: Vec<_> = self.content.char_indices().map(|(i, _)| i).collect();
                let (mut low, mut high) = (0, ends.len());
                while low < high {
                    let middle = (low + high).div_ceil(2);
                    let end = ends.get(middle).copied().unwrap_or(self.content.len());
                    let text = format!("{}…", self.content[..end].trim_end());
                    if self.paragraph(&text).min_width() <= room {
                        low = middle;
                    } else {
                        high = middle - 1;
                    }
                }
                let end = ends.get(low).copied().unwrap_or(0);
                state.paragraph = self.paragraph(&format!("{}…", self.content[..end].trim_end()));
            }
            state.content.clone_from(&self.content);
            state.size = self.size;
            state.font = Some(self.font);
            state.room = room;
        }
        let used = state.paragraph.min_bounds();
        layout::Node::new(limits.width(self.width).resolve(
            self.width,
            Length::Shrink,
            Size::new(used.width.ceil(), self.size * self.height),
        ))
    }
    fn operate(
        &mut self,
        _: &mut Tree,
        layout: Layout<'_>,
        _: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.text(None, layout.bounds(), &self.content);
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        use text::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let color = self.color.unwrap_or(style.text_color);
        renderer.fill_paragraph(&state.paragraph, bounds.position(), color, *viewport);
        if let Some(rule) = self.underline {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: bounds.x,
                        y: (bounds.y + self.size * (self.height * 0.5 + 0.56)).round(),
                        width: state.paragraph.min_width().min(bounds.width),
                        height: 1.,
                    },
                    ..Default::default()
                },
                if cursor.is_over(bounds) { ORANGE } else { rule },
            );
        }
    }
}
impl<'a, Message: 'a> From<Line> for Element<'a, Message> {
    fn from(line: Line) -> Self {
        Element::new(line)
    }
}
