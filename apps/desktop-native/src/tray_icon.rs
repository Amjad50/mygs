//! The tray's drawings: the cross alone, light or dark to suit the panel, plain, with a dot while a
//! game runs, or struck through while hosting is off. They go to the desktop as pixels, which every
//! desktop takes and every package can send: a Flatpak's own files cannot be seen from outside.
use resvg::{tiny_skia, usvg};
use serde_json::Value;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Normal,
    Playing,
    Offline,
}

/// A host that does not answer counts as normal: the tooltip says the rest.
pub fn state(status: Option<&Value>) -> State {
    match status {
        Some(s) if s["stream_game_running"] == true || s["local_game_running"] == true => {
            State::Playing
        }
        Some(s) if s["hosting_enabled"] == false => State::Offline,
        _ => State::Normal,
    }
}

/// The pixels a panel asks for at the usual icon sizes and screen scales, so none is stretched.
const SIZES: [u32; 20] = [
    16, 18, 20, 22, 24, 26, 28, 30, 32, 33, 36, 38, 40, 44, 48, 56, 64, 72, 80, 96,
];

macro_rules! drawing {
    ($name:literal) => {
        include_bytes!(concat!("../../../assets/brand/tray/tray-", $name, ".svg"))
    };
}

fn drawing(state: State, light_panel: bool) -> &'static [u8] {
    match (state, light_panel) {
        (State::Normal, false) => drawing!("normal-light"),
        (State::Normal, true) => drawing!("normal-dark"),
        (State::Playing, false) => drawing!("playing-light"),
        (State::Playing, true) => drawing!("playing-dark"),
        (State::Offline, false) => drawing!("offline-light"),
        (State::Offline, true) => drawing!("offline-dark"),
    }
}

/// The icon at every size. Each is drawn once: the tray asks again at every status.
pub fn pixmaps(state: State, light_panel: bool) -> Vec<ksni::Icon> {
    static DRAWN: [OnceLock<Vec<ksni::Icon>>; 6] = [const { OnceLock::new() }; 6];
    DRAWN[state as usize * 2 + usize::from(light_panel)]
        .get_or_init(|| {
            let tree = usvg::Tree::from_data(drawing(state, light_panel), &Default::default())
                .expect("the tray drawings are part of the program");
            SIZES.iter().map(|&size| draw(&tree, size)).collect()
        })
        .clone()
}

fn draw(tree: &usvg::Tree, size: u32) -> ksni::Icon {
    let mut pixels = tiny_skia::Pixmap::new(size, size).expect("a size above zero");
    let scale = size as f32 / tree.size().width();
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    ksni::Icon {
        width: size as i32,
        height: size as i32,
        data: pixels
            .pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.alpha(), c.red(), c.green(), c.blue()]
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_running_game_comes_before_hosting_off_and_silence_is_normal() {
        let of = |v: Value| state(Some(&v));
        assert_eq!(state(None), State::Normal);
        assert_eq!(of(json!({"state": "Starting"})), State::Normal);
        assert_eq!(
            of(json!({"state": "Ready", "hosting_enabled": true})),
            State::Normal
        );
        assert_eq!(of(json!({"hosting_enabled": false})), State::Offline);
        assert_eq!(
            of(json!({"hosting_enabled": false, "local_game_running": true})),
            State::Playing
        );
        assert_eq!(of(json!({"stream_game_running": true})), State::Playing);
    }

    /// Alpha, red, green and blue at a point of the drawing's own 256 by 256.
    fn at(icon: &ksni::Icon, x: i32, y: i32) -> [u8; 4] {
        let i = (y * icon.height / 256 * icon.width + x * icon.width / 256) as usize * 4;
        icon.data[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn every_size_shows_the_cross_without_a_box_its_mark_and_the_panels_contrast() {
        for light_panel in [false, true] {
            for state in [State::Normal, State::Playing, State::Offline] {
                let icons = pixmaps(state, light_panel);
                assert_eq!(icons.len(), SIZES.len());
                for (icon, size) in icons.iter().zip(SIZES) {
                    assert_eq!((icon.width, icon.height), (size as i32, size as i32));
                    assert_eq!(icon.data.len(), (size * size * 4) as usize);
                    assert_eq!(at(icon, 8, 8)[0], 0, "no box behind the cross");
                    let [alpha, red, green, blue] = at(icon, 135, 45);
                    if state == State::Offline {
                        assert!((130..180).contains(&alpha), "dimmed, not {alpha}");
                    } else {
                        assert_eq!(alpha, 255);
                    }
                    assert_eq!(red > 128, !light_panel, "{red} {green} {blue}");
                    let [_, red, green, blue] = at(icon, 204, 204);
                    assert_eq!(
                        green.saturating_sub(red.max(blue)) > 60,
                        state == State::Playing
                    );
                }
            }
        }
    }
}
