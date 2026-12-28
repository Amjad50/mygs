//! A turned cover, as the resting game page has it (`.detail-cover`): the art turned about its
//! centre, the corners of all art, a 1 px light edge and `box-shadow: 0 18px 32px #0005` that turns with it.
//! The same signed-distance shape as the cover flight's CPU path (`ui/motion/depth/art.rs`),
//! so the flight lands on what the page then shows. Antialiased to one raster pixel.
use crate::tokens;
use ::image::RgbaImage;
use iced::Color;
use iced::widget::image::Handle;

/// Raster pixels per logical pixel.
const DENSITY: f32 = 2.;
/// Pictures kept: the game page's, and the three of the first open.
const KEPT: usize = 6;
/// Room around the cover for the turned corners and the shadow, in logical pixels.
pub const PAD: f32 = tokens::SPACE_12 + tokens::SPACE_6;

/// How a cover lies. The default is the game page's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub degrees: f32,
    /// Greyed (`grayscale(1) brightness(.75)`).
    pub dim: bool,
    /// How bright the art is, 1 as it is.
    pub light: f32,
    pub shadow: Color,
    pub edge: Color,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            degrees: 3.,
            dim: false,
            light: 1.,
            shadow: tokens::DETAIL_COVER_SHADOW,
            edge: tokens::DETAIL_COVER_EDGE,
        }
    }
}

impl Look {
    /// One of the covers that lie on each other on the first open, with a deeper shadow and no edge.
    pub fn stacked(degrees: f32, light: f32) -> Self {
        Self {
            degrees,
            light,
            dim: false,
            shadow: tokens::SETUP_COVER_SHADOW,
            edge: Color::TRANSPARENT,
        }
    }
}

/// The cover `w` by `h` logical pixels, with `PAD` on every side. `source` is the art already
/// cropped to the cover's shape.
pub fn cover(source: &Handle, w: f32, h: f32, look: Look) -> Option<Handle> {
    type Cache = Vec<(iced::advanced::image::Id, u32, u32, Look, Handle)>;
    thread_local! {static CACHE: std::cell::RefCell<Cache> = const { std::cell::RefCell::new(Vec::new()) };}
    let (bw, bh) = (w.round() as u32, h.round() as u32);
    let id = source.id();
    CACHE.with_borrow_mut(|cache| {
        if let Some(hit) = cache
            .iter()
            .find(|(i, cw, ch, d, _)| *i == id && *cw == bw && *ch == bh && *d == look)
        {
            return Some(hit.4.clone());
        }
        let art = match source {
            Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } => RgbaImage::from_raw(*width, *height, pixels.to_vec())?,
            Handle::Bytes(_, bytes) => ::image::load_from_memory(bytes).ok()?.into_rgba8(),
            Handle::Path(..) => return None,
        };
        let out = bake(&art, w, h, look);
        let handle = Handle::from_rgba(out.width(), out.height(), out.into_raw());
        cache.push((id, bw, bh, look, handle.clone()));
        if cache.len() > KEPT {
            cache.remove(0);
        }
        Some(handle)
    })
}

fn sample(image: &RgbaImage, u: f32, v: f32) -> [f32; 4] {
    let x = (u.clamp(0., 1.) * image.width() as f32 - 0.5).max(0.);
    let y = (v.clamp(0., 1.) * image.height() as f32 - 0.5).max(0.);
    let (i, j) = (x as u32, y as u32);
    let (fx, fy) = (x.fract(), y.fract());
    let at = |i: u32, j: u32| {
        image
            .get_pixel(i.min(image.width() - 1), j.min(image.height() - 1))
            .0
    };
    let mut out = [0.; 4];
    for (pixel, weight) in [
        (at(i, j), (1. - fx) * (1. - fy)),
        (at(i + 1, j), fx * (1. - fy)),
        (at(i, j + 1), (1. - fx) * fy),
        (at(i + 1, j + 1), fx * fy),
    ] {
        for k in 0..4 {
            out[k] += pixel[k] as f32 * weight;
        }
    }
    out
}

fn bake(art: &RgbaImage, w: f32, h: f32, look: Look) -> RgbaImage {
    let width = ((w + 2. * PAD) * DENSITY).round() as u32;
    let height = ((h + 2. * PAD) * DENSITY).round() as u32;
    let (sin, cos) = look.degrees.to_radians().sin_cos();
    let (hw, hh) = (w / 2., h / 2.);
    let radius = tokens::art_corner(w, h);
    let (cx, cy) = (PAD + hw, PAD + hh);
    let coverage = |d: f32| 0.5 + 0.5 * (d * 0.052).tanh();
    let shadow = look.shadow.a;
    let edge_ink = look.edge;
    let feather = 1. / DENSITY;
    RgbaImage::from_fn(width, height, |ix, iy| {
        let dx = (ix as f32 + 0.5) / DENSITY - cx;
        let dy = (iy as f32 + 0.5) / DENSITY - cy;
        // Into the cover's own frame: it is turned clockwise.
        let x = dx * cos + dy * sin;
        let y = dy * cos - dx * sin;
        let ex = x.abs() - hw + radius;
        let ey = y.abs() - hh + radius;
        let distance = ex.max(0.).hypot(ey.max(0.)) + ex.max(ey).min(0.) - radius;
        let mask = ((feather * 0.5 - distance) / feather).clamp(0., 1.);
        // Premultiplied colour and alpha, 0 to 1.
        let mut out = [0f32; 4];
        if mask < 1. {
            out[3] = shadow
                * coverage(hw - x.abs())
                * coverage(hh - (y - tokens::DETAIL_COVER_DROP).abs())
                * (1. - mask);
        }
        if mask > 0. {
            let mut ink = sample(art, (x + hw) / w, (y + hh) / h);
            if look.dim {
                let grey = (0.213 * ink[0] + 0.715 * ink[1] + 0.072 * ink[2]) * 0.75;
                ink[..3].fill(grey);
            }
            for ink in &mut ink[..3] {
                *ink *= look.light;
            }
            let a = mask * ink[3] / 255.;
            for k in 0..3 {
                out[k] = out[k] * (1. - a) + ink[k] / 255. * a;
            }
            out[3] = a + out[3] * (1. - a);
            // The 1 px border, inside the edge.
            let rim = ((distance + 1. + feather * 0.5) / feather).clamp(0., 1.) * mask * edge_ink.a;
            out[0] = out[0] * (1. - rim) + edge_ink.r * rim;
            out[1] = out[1] * (1. - rim) + edge_ink.g * rim;
            out[2] = out[2] * (1. - rim) + edge_ink.b * rim;
            out[3] = rim + out[3] * (1. - rim);
        }
        let alpha = out[3];
        ::image::Rgba(std::array::from_fn(|k| {
            if k == 3 {
                (alpha * 255.).round() as u8
            } else if alpha > 0. {
                (out[k] / alpha * 255.).round().clamp(0., 255.) as u8
            } else {
                0
            }
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(img: &RgbaImage, x: f32, y: f32) -> [u8; 4] {
        img.get_pixel(((x + PAD) * DENSITY) as u32, ((y + PAD) * DENSITY) as u32)
            .0
    }

    #[test]
    fn the_turned_cover_keeps_its_art_and_has_soft_edges_and_a_dropped_shadow() {
        let mut art = RgbaImage::from_pixel(160, 213, ::image::Rgba([200, 40, 40, 255]));
        art.put_pixel(80, 106, ::image::Rgba([10, 200, 10, 255]));
        let out = bake(&art, 160., 213., Look::default());
        assert_eq!(out.width(), ((160. + 2. * PAD) * DENSITY) as u32);
        // The centre is the art's centre: no stretch, no shift.
        let centre = at(&out, 80., 106.5);
        assert!(centre[1] > 100 && centre[0] < 100, "{centre:?}");
        assert_eq!(at(&out, 40., 60.), [200, 40, 40, 255]);
        // Turned clockwise: the top right corner moves down, the top left corner up.
        // Only the faint shadow is left where the corner was.
        assert!(at(&out, 158., 1.)[3] < 30);
        assert!(at(&out, 16., -2.)[0] > 150);
        // The edge has partial coverage somewhere along the left side.
        let left = (0..400)
            .map(|i| out.get_pixel(i, ((PAD + 100.) * DENSITY) as u32).0)
            .collect::<Vec<_>>();
        assert!(left.iter().any(|p| p[0] > 0 && p[0] < 200 && p[3] > 100));
        // The shadow falls about 18 px below the cover, about a third dark at its centre line.
        let below = at(&out, 80., 213. + 6.)[3] as f32 / 255.;
        assert!((0.12..0.34).contains(&below), "{below}");
        assert!(at(&out, 80., -14.)[3] < at(&out, 80., 213. + 14.)[3]);
        let grey = bake(
            &art,
            160.,
            213.,
            Look {
                dim: true,
                ..Look::default()
            },
        );
        let [r, g, b, _] = at(&grey, 40., 60.);
        assert_eq!((r, g), (g, b));
    }
}
