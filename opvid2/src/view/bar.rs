//! The scroll handle of a long text. The one of iced shrinks to two pixels, so
//! this one keeps a size that the pointer can catch.
use super::kit::{INK, SCROLL};
use crate::Message;
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer,
    widget::{
        Id, Operation, Tree,
        operation::scrollable::{AbsoluteOffset, Scrollable},
        tree,
    },
};
use iced::{
    Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, border, window,
};

const WIDTH: f32 = 8.;
const LEAST: f32 = 40.;

struct Bar<'a>(Element<'a, Message>);
/// `content` is a vertical scrollable without its own handle.
pub fn bar<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Bar(content.into()))
}
#[derive(Default, Clone, Copy, PartialEq)]
struct Place {
    view: Rectangle,
    full: f32,
    offset: f32,
}
impl Place {
    fn handle(&self) -> Option<Rectangle> {
        let room = self.full - self.view.height;
        if room < 1. {
            return None;
        }
        let track = self.view.height - 4.;
        let height = (track * self.view.height / self.full).max(LEAST).min(track);
        let part = (self.offset / room).clamp(0., 1.);
        Some(Rectangle::new(
            Point::new(
                self.view.x + self.view.width - WIDTH - 2.,
                self.view.y + 2. + part * (track - height),
            ),
            Size::new(WIDTH, height),
        ))
    }
    /// The scroll offset for the upper edge of the handle at `y`.
    fn offset(&self, y: f32) -> f32 {
        let Some(handle) = self.handle() else {
            return 0.;
        };
        let way = (self.view.height - 4. - handle.height).max(1.);
        ((y - self.view.y - 2.) / way).clamp(0., 1.) * (self.full - self.view.height)
    }
}
#[derive(Default)]
struct State {
    place: Place,
    /// Where inside the handle the pointer holds it.
    held: Option<f32>,
}
struct Ask<'a> {
    place: &'a mut Place,
    to: Option<f32>,
}
impl Operation for Ask<'_> {
    fn traverse(&mut self, _: &mut dyn FnMut(&mut dyn Operation)) {}
    fn scrollable(
        &mut self,
        _: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        *self.place = Place {
            view: bounds,
            full: content.height,
            offset: translation.y,
        };
        if let Some(y) = self.to {
            state.scroll_to(AbsoluteOffset {
                x: None,
                y: Some(y),
            });
            self.place.offset = y;
        }
    }
}
impl Bar<'_> {
    fn ask(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, to: Option<f32>) {
        let state = tree.state.downcast_mut::<State>();
        self.0.as_widget_mut().operate(
            &mut tree.children[0],
            layout,
            renderer,
            &mut Ask {
                place: &mut state.place,
                to,
            },
        );
    }
}
impl Widget<Message, Theme, Renderer> for Bar<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.0)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.0]);
    }
    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.0
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.0
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let mut to = None;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(handle) = state.place.handle()
                    && let Some(p) = cursor.position_over(*viewport)
                    && state.place.view.contains(p)
                    && p.x >= handle.x - 4.
                {
                    let held = if (handle.y..handle.y + handle.height).contains(&p.y) {
                        p.y - handle.y
                    } else {
                        handle.height / 2.
                    };
                    state.held = Some(held);
                    to = Some(state.place.offset(p.y - held));
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                to = state.held.map(|held| state.place.offset(position.y - held));
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.held.take().is_some() =>
            {
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            _ => {}
        }
        if to.is_some() {
            self.ask(tree, layout, renderer, to);
            shell.capture_event();
            shell.request_redraw();
            return;
        }
        self.0.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            self.ask(tree, layout, renderer, None);
        }
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        let over = state.place.handle().is_some_and(|h| {
            cursor
                .position_over(state.place.view)
                .is_some_and(|p| p.x >= h.x - 4.)
        });
        if state.held.is_some() || over {
            return mouse::Interaction::Idle;
        }
        self.0
            .as_widget()
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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
        self.0.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let state = tree.state.downcast_ref::<State>();
        let Some(handle) = state.place.handle() else {
            return;
        };
        let Some(visible) = layout.bounds().intersection(viewport) else {
            return;
        };
        let color = if state.held.is_some() {
            INK.scale_alpha(0.7)
        } else {
            SCROLL
        };
        renderer.with_layer(visible, |renderer| {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: handle,
                    border: border::rounded(4),
                    ..Default::default()
                },
                color,
            );
        });
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.0.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
#[test]
fn the_handle_stays_large_and_reaches_both_ends() {
    let mut place = Place {
        view: Rectangle::new(Point::new(10., 100.), Size::new(500., 404.)),
        full: 100_000.,
        offset: 0.,
    };
    let top = place.handle().unwrap();
    assert_eq!((top.y, top.height), (102., LEAST));
    assert_eq!(place.offset(top.y), 0.);
    let last = place.offset(1_000.);
    assert_eq!(last, 100_000. - 404.);
    place.offset = last;
    let end = place.handle().unwrap();
    assert_eq!(end.y + end.height, 502.);
    // The handle does not jump when it is caught.
    place.offset = 40_000.;
    let middle = place.handle().unwrap();
    assert!((place.offset(middle.y) - 40_000.).abs() < 1.);
    place.full = 404.;
    assert!(place.handle().is_none());
}
