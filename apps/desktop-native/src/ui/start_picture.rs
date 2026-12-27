//! A picture that fills the start of a card: round where the card is, straight beside its words.
//! The GPU renderer mirrors the corners of a picture that rounds only one side (iced_wgpu 0.14,
//! `rounded_box_sdf`), so all four are rounded and the box runs on past the straight side.
use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::{Layout, Renderer as _, Widget, layout, mouse, renderer, widget::Tree};
use iced::widget::image::Handle;
use iced::{Element, Length, Rectangle, Size};

pub struct StartPicture {
    pub handle: Handle,
    pub corner: f32,
    /// The words are on its left (Arabic).
    pub mirrored: bool,
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for StartPicture {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }
    fn draw(
        &self,
        _: &Tree,
        renderer: &mut iced::Renderer,
        _: &iced::Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let b = layout.bounds();
        let Some(seen) = b.intersection(viewport) else {
            return;
        };
        let size = renderer.measure_image(&self.handle).unwrap_or_default();
        let size = Size::new(size.width.max(1) as f32, size.height.max(1) as f32);
        let fit = (b.width / size.width).max(b.height / size.height);
        let (width, height) = (size.width * fit, size.height * fit);
        let drawn = Rectangle {
            x: b.center_x() - width / 2.,
            y: b.center_y() - height / 2.,
            width,
            height,
        };
        let round = Rectangle {
            x: b.x - if self.mirrored { self.corner } else { 0. },
            width: b.width + self.corner,
            ..b
        };
        let picture = Image {
            border_radius: self.corner.into(),
            ..Image::new(self.handle.clone())
        };
        renderer.with_layer(seen, |renderer| renderer.draw_image(picture, drawn, round));
    }
}

impl<'a, M: 'a> From<StartPicture> for Element<'a, M> {
    fn from(picture: StartPicture) -> Self {
        Element::new(picture)
    }
}
