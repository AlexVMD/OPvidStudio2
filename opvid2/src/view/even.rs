//! A row of equal cells: all of them are as tall as the tallest one.
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer,
    widget::{Operation, Tree},
};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

pub struct Even<'a, Message> {
    cells: Vec<Element<'a, Message>>,
    columns: usize,
    gap: f32,
}
pub fn even<'a, Message>(
    cells: Vec<Element<'a, Message>>,
    columns: usize,
    gap: f32,
) -> Even<'a, Message> {
    Even {
        cells,
        columns: columns.max(1),
        gap,
    }
}
impl<Message> Widget<Message, Theme, Renderer> for Even<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        self.cells.iter().map(Tree::new).collect()
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.cells);
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let gaps = self.gap * (self.columns - 1) as f32;
        let cell = ((width - gaps) / self.columns as f32).max(0.);
        let mut nodes = Vec::with_capacity(self.cells.len());
        let mut y = 0.;
        for (line, trees) in self
            .cells
            .chunks_mut(self.columns)
            .zip(tree.children.chunks_mut(self.columns))
        {
            if y > 0. {
                y += self.gap;
            }
            let free = layout::Limits::new(Size::new(cell, 0.), Size::new(cell, f32::INFINITY));
            let mut tall: f32 = 0.;
            for (item, tree) in line.iter_mut().zip(trees.iter_mut()) {
                let node = item.as_widget_mut().layout(tree, renderer, &free);
                tall = tall.max(node.size().height);
            }
            let fixed = Size::new(cell, tall);
            let fixed = layout::Limits::new(fixed, fixed);
            for (i, (item, tree)) in line.iter_mut().zip(trees.iter_mut()).enumerate() {
                nodes.push(
                    item.as_widget_mut()
                        .layout(tree, renderer, &fixed)
                        .move_to(Point::new((cell + self.gap) * i as f32, y)),
                );
            }
            y += tall;
        }
        layout::Node::with_children(Size::new(width, y), nodes)
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            for ((item, tree), layout) in self
                .cells
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
            {
                item.as_widget_mut()
                    .operate(tree, layout, renderer, operation);
            }
        });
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
        for ((item, tree), layout) in self
            .cells
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            item.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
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
        self.cells
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((item, tree), layout)| {
                item.as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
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
        for ((item, tree), layout) in self
            .cells
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .filter(|(_, layout)| layout.bounds().intersects(viewport))
        {
            item.as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(
            &mut self.cells,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
impl<'a, Message: 'a> From<Even<'a, Message>> for Element<'a, Message> {
    fn from(even: Even<'a, Message>) -> Self {
        Self::new(even)
    }
}
