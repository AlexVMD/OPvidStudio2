//! A field with a list of values. The list of iced does not clip half-hidden rows
//! and stays open on Escape, so this one is drawn by the ordinary widgets.
use super::kit::{self, BG, BOLD, EDGE, HOVER, INK, MUTE, ORANGE, RAISE};
use crate::Message;
use iced::advanced::{
    Clipboard, Layout, Overlay, Shell, Widget, layout, mouse, overlay, renderer,
    widget::{Operation, Tree, tree},
};
use iced::widget::{Column, button};
use iced::{
    Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme, Vector, keyboard, touch,
};

const HEIGHT: f32 = 40.;
const ROW: f32 = 36.;
/// Longer lists scroll.
const ROWS: f32 = 12.;
const EDGES: f32 = 2.;

type El<'a> = Element<'a, Message>;
pub struct Entry {
    pub text: String,
    pub chosen: bool,
    pub message: Message,
}
struct Pick<'a> {
    value: El<'a>,
    items: Vec<Entry>,
    list: Option<El<'a>>,
}
#[derive(Default)]
struct State {
    open: bool,
    over: bool,
    list: Option<Tree>,
}
pub fn pick<'a>(items: Vec<Entry>) -> El<'a> {
    let value = match items.iter().find(|i| i.chosen) {
        Some(item) => kit::raw_line(item.text.clone()).color(INK),
        None => kit::line("Выберите").color(MUTE),
    };
    Element::new(Pick {
        value: value.into(),
        items,
        list: None,
    })
}
fn rows<'a>(items: &[Entry]) -> El<'a> {
    let rows = items.iter().map(|item| {
        let chosen = item.chosen;
        let mut name = kit::raw_line(item.text.clone()).color(INK);
        if chosen {
            name = name.font(BOLD);
        }
        button(iced::widget::container(name).center_y(Fill))
            .width(Fill)
            .height(ROW)
            .padding([0, 12])
            .style(move |_, status| button::Style {
                background: match status {
                    button::Status::Hovered | button::Status::Pressed => Some(HOVER.into()),
                    _ if chosen => Some(RAISE.into()),
                    _ => None,
                },
                text_color: INK,
                ..Default::default()
            })
            .on_press(item.message.clone())
            .into()
    });
    iced::widget::container(kit::scroll(Column::with_children(rows)))
        .padding(EDGES / 2.)
        .style(|_| iced::widget::container::Style {
            border: kit::round(EDGE, 1., 6.),
            ..kit::fill(BG, 6.)
        })
        .into()
}
impl Widget<Message, Theme, Renderer> for Pick<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.value)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.value]);
    }
    fn size(&self) -> Size<Length> {
        Size::new(Fill, Length::Fixed(HEIGHT))
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let room = layout::Limits::new(Size::ZERO, Size::new((width - 46.).max(0.), HEIGHT));
        let value = self
            .value
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &room);
        let y = (HEIGHT - value.size().height) / 2.;
        layout::Node::with_children(
            Size::new(width, HEIGHT),
            vec![value.move_to(Point::new(12., y))],
        )
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(value) = layout.children().next() {
            self.value
                .as_widget_mut()
                .operate(&mut tree.children[0], value, renderer, operation);
        }
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let over = cursor
            .position_over(layout.bounds())
            .is_some_and(|p| viewport.contains(p));
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        | Event::Touch(touch::Event::FingerPressed { .. }) = event
            && over
            && !self.items.is_empty()
        {
            state.open = !state.open;
            state.list = None;
            shell.capture_event();
            shell.request_redraw();
        }
        if state.over != over {
            state.over = over;
            shell.request_redraw();
        }
    }
    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let edge = match (state.open, state.over) {
            (true, _) => ORANGE,
            (_, true) => MUTE,
            _ => EDGE,
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds: layout.bounds(),
                border: kit::round(edge, 1., 6.),
                ..Default::default()
            },
            BG,
        );
        if let Some(value) = layout.children().next() {
            self.value.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                value,
                cursor,
                viewport,
            );
        }
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        _: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let State { open, list, .. } = tree.state.downcast_mut::<State>();
        // A field that was scrolled away takes its list with it.
        if !*open || !viewport.intersects(&layout.bounds()) {
            *open = false;
            return None;
        }
        let items = &self.items;
        let view = self.list.get_or_insert_with(|| rows(items));
        match list {
            Some(tree) => tree.diff(&*view),
            None => *list = Some(Tree::new(&*view)),
        }
        Some(overlay::Element::new(Box::new(List {
            view,
            tree: list.as_mut()?,
            open,
            anchor: layout.bounds() + translation,
            height: (items.len() as f32).min(ROWS) * ROW + EDGES,
        })))
    }
}
struct List<'a, 'b> {
    view: &'b mut El<'a>,
    tree: &'b mut Tree,
    open: &'b mut bool,
    anchor: Rectangle,
    height: f32,
}
impl Overlay<Message, Theme, Renderer> for List<'_, '_> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let below = bounds.height - self.anchor.y - self.anchor.height - 6.;
        let above = self.anchor.y - 6.;
        let down = below >= self.height || below >= above;
        let room = if down { below } else { above };
        // Whole rows only, so the first look at a long list is never cut.
        let height = if self.height > room {
            ((room - EDGES) / ROW).floor().max(2.) * ROW + EDGES
        } else {
            self.height
        };
        let size = Size::new(self.anchor.width, height);
        let node =
            self.view
                .as_widget_mut()
                .layout(self.tree, renderer, &layout::Limits::new(size, size));
        let y = if down {
            self.anchor.y + self.anchor.height + 1.
        } else {
            self.anchor.y - height - 1.
        };
        node.move_to(Point::new(self.anchor.x, y))
    }
    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.view
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }
    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.view.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &layout.bounds(),
        );
    }
    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let outside = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_))
                | Event::Touch(touch::Event::FingerPressed { .. })
        ) && !cursor.is_over(layout.bounds());
        let escape = matches!(
            event,
            Event::Keyboard(keyboard::Event::KeyPressed {
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
                ..
            })
        );
        if outside || escape {
            *self.open = false;
            if escape {
                shell.publish(Message::ListClosed);
            }
            shell.capture_event();
            shell.request_redraw();
            return;
        }
        let mut chosen = vec![];
        let mut inner = Shell::new(&mut chosen);
        self.view.as_widget_mut().update(
            self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            &mut inner,
            &layout.bounds(),
        );
        if !inner.is_empty() {
            *self.open = false;
            inner.request_redraw();
        }
        shell.merge(inner, |message| message);
        // The page below must not scroll together with the list.
        if matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. })) {
            shell.capture_event();
        }
    }
    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.view.as_widget().mouse_interaction(
            self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        )
    }
}
