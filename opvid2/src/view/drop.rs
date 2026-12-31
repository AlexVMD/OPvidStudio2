//! A button with a list below it. The list floats above the page, a click
//! anywhere else closes it.
use iced::advanced::{
    Clipboard, Layout, Overlay, Shell, Widget, layout, mouse, overlay, renderer,
    widget::{Operation, Tree, tree},
};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

pub struct Drop<'a, Message> {
    button: Element<'a, Message>,
    list: Option<Element<'a, Message>>,
    close: Message,
}
/// `list` is aligned with the right edge of the button.
pub fn drop<'a, Message: Clone + 'a>(
    button: impl Into<Element<'a, Message>>,
    list: Option<Element<'a, Message>>,
    close: Message,
) -> Element<'a, Message> {
    Element::new(Drop {
        button: button.into(),
        list,
        close,
    })
}
impl<'a, Message: Clone + 'a> Widget<Message, Theme, Renderer> for Drop<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }
    fn children(&self) -> Vec<Tree> {
        std::iter::once(&self.button)
            .chain(&self.list)
            .map(Tree::new)
            .collect()
    }
    fn diff(&self, tree: &mut Tree) {
        let all: Vec<_> = std::iter::once(&self.button).chain(&self.list).collect();
        tree.diff_children(&all);
    }
    fn size(&self) -> Size<Length> {
        self.button.as_widget().size()
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.button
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
        self.button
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
        self.button.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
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
        self.button.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.button.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let (first, rest) = tree.children.split_first_mut()?;
        match (&mut self.list, rest.first_mut()) {
            (Some(list), Some(tree)) => Some(overlay::Element::new(Box::new(List {
                list,
                tree,
                anchor: layout.bounds() + translation,
                close: self.close.clone(),
            }))),
            _ => {
                self.button
                    .as_widget_mut()
                    .overlay(first, layout, renderer, viewport, translation)
            }
        }
    }
}
struct List<'a, 'b, Message> {
    list: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    anchor: Rectangle,
    close: Message,
}
impl<Message: Clone> Overlay<Message, Theme, Renderer> for List<'_, '_, Message> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let node = self.list.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        let size = node.size();
        // Above the button when there is no room below it.
        let below = self.anchor.y + self.anchor.height + 6.;
        let y = if below + size.height > bounds.height {
            (bounds.height - size.height - 6.).max(0.)
        } else {
            below
        };
        let x = (self.anchor.x + self.anchor.width - size.width).max(0.);
        node.move_to(Point::new(x, y))
    }
    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.list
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
        self.list.as_widget().draw(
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
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_)) | Event::Touch(_)
        ) && !cursor.is_over(layout.bounds())
        {
            shell.publish(self.close.clone());
            shell.capture_event();
            return;
        }
        self.list.as_widget_mut().update(
            self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );
    }
    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.list.as_widget().mouse_interaction(
            self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        )
    }
}
