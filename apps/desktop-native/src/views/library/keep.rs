//! The place of covers that are too far away to be built. It keeps their pictures ready, which
//! the renderer throws away as soon as nothing asks for them: a search or a filter can bring any
//! of them into view at once.
use super::{App, Title, grid};
use crate::app::Message;
use crate::ui::cover::Art;
use iced::advanced::image::{Handle, Renderer as _};
use iced::advanced::widget::Tree;
use iced::advanced::{Layout, Widget, layout, mouse, renderer};
use iced::{Element, Length, Rectangle, Size};
use std::ops::Range;

/// How many covers stay ready, about 1 MB each on the graphics card.
const READY: usize = 300;

/// The titles around place `at`, of `count`, whose covers stay ready.
pub(super) fn ready(at: usize, count: usize) -> Range<usize> {
    let from = at
        .saturating_sub(READY / 2)
        .min(count.saturating_sub(READY));
    from..(from + READY).min(count)
}

struct Place {
    size: Size,
    pictures: Vec<Handle>,
}

/// An empty box for these titles, the first of which has the place `at` in the list.
pub(super) fn place<'a>(
    app: &App,
    titles: &[Title],
    at: usize,
    ready: &Range<usize>,
    size: Size,
) -> Element<'a, Message> {
    let kept = titles.iter().enumerate();
    let kept = kept.filter(|(i, _)| ready.contains(&(at + i)));
    let pictures = kept.filter_map(|(_, title)| match grid::face(app, title).shown? {
        Art::Image(handle) | Art::Icon(handle) => Some(handle.clone()),
        Art::Svg(_) => None,
    });
    Element::new(Place {
        size,
        pictures: pictures.collect(),
    })
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for Place {
    fn size(&self) -> Size<Length> {
        // A list leaves out a box that says it has no width.
        Size::new(Length::Shrink, Length::Shrink)
    }
    fn layout(
        &mut self,
        _: &mut Tree,
        renderer: &iced::Renderer,
        _: &layout::Limits,
    ) -> layout::Node {
        for picture in &self.pictures {
            // As a picture widget asks: it is decoded, and counts as used.
            let _ = renderer.measure_image(picture);
        }
        layout::Node::new(self.size)
    }
    fn draw(
        &self,
        _: &Tree,
        _: &mut iced::Renderer,
        _: &iced::Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
    }
}

#[test]
fn a_library_of_that_size_is_ready_whole_and_a_larger_one_around_the_window() {
    assert_eq!(ready(0, 12), 0..12);
    assert_eq!(ready(299, READY), 0..READY);
    assert_eq!(ready(0, 2000), 0..READY);
    assert_eq!(ready(1000, 2000), 850..1150);
    assert_eq!(ready(1999, 2000), 1700..2000);
}
