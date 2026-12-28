//! Whether the panel that shows the tray icon is light. No desktop says so directly, and its panel
//! can differ from its apps, so each is read in its own way. A panel nobody can tell counts as dark.
use crate::desktop_appearance::{appearance, settings};
use std::path::{Path, PathBuf};

const PREFER_LIGHT: u32 = 2;
const HIGH_CONTRAST: u32 = 1;
/// Where Plasma's colour files keep the colour of a window and of the panel.
const WINDOW: &str = "Colors:Window";
const BACKGROUND: &str = "BackgroundNormal";

pub async fn light() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let plasma = if !is(&desktop, "KDE") {
        None
    } else if mygs_library::flatpak::inside() {
        plasma_portal().await
    } else {
        let (config, data) = folders();
        plasma_files(&config, &data)
    };
    let look = appearance().await.unwrap_or_default();
    let number = |key: &str| look.get(key).and_then(|v| u32::try_from(v).ok());
    decide(
        &desktop,
        plasma,
        number("color-scheme"),
        number("contrast") == Some(HIGH_CONTRAST),
    )
}

fn is(desktop: &str, name: &str) -> bool {
    desktop.split(':').any(|d| d.eq_ignore_ascii_case(name))
}

/// `plasma`: whether Plasma's own settings give a light panel, `None` where they do not say.
fn decide(desktop: &str, plasma: Option<bool>, scheme: Option<u32>, high_contrast: bool) -> bool {
    let light = scheme == Some(PREFER_LIGHT);
    if is(desktop, "KDE") {
        plasma.unwrap_or(light)
    } else if is(desktop, "GNOME-Classic") {
        !high_contrast
    } else {
        // GNOME's bar stays black in its default look, and Ubuntu's in every one.
        is(desktop, "GNOME") && !is(desktop, "ubuntu") && light && !high_contrast
    }
}

/// A Flatpak cannot read Plasma's files, but Plasma's portal tells the apps' colours. The one stock
/// look with a dark panel over light apps is known by its name.
/// shortcut: a Plasma style picked by hand is not seen there; ask for its files if that matters.
async fn plasma_portal() -> Option<bool> {
    let read = async |group: &str, key: &str| {
        let value = settings(&format!("org.kde.kdeglobals.{group}"))
            .await?
            .remove(key)?;
        String::try_from(value).ok()
    };
    if read("KDE", "LookAndFeelPackage").await.as_deref() == Some("org.kde.breezetwilight.desktop")
    {
        return Some(false);
    }
    bright(&read(WINDOW, BACKGROUND).await?)
}

/// Where Plasma looks for its settings and its styles, nearest first.
fn folders() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let own = |name: &str, usual: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map_or_else(|| home.join(usual), PathBuf::from)
    };
    let shared = |name: &str, usual: &str| {
        let value = std::env::var(name).ok().filter(|v| !v.is_empty());
        std::env::split_paths(value.as_deref().unwrap_or(usual)).collect::<Vec<_>>()
    };
    let config = own("XDG_CONFIG_HOME", ".config");
    let mut configs = vec![config.clone(), config.join("kdedefaults")];
    configs.extend(shared("XDG_CONFIG_DIRS", "/etc/xdg"));
    let mut data = vec![own("XDG_DATA_HOME", ".local/share")];
    data.extend(shared("XDG_DATA_DIRS", "/usr/local/share:/usr/share"));
    (configs, data)
}

/// Whether Plasma's panel is light: by its style's own colours, else by those of the apps, which
/// lie in the settings themselves or in the colour scheme they name.
fn plasma_files(configs: &[PathBuf], data: &[PathBuf]) -> Option<bool> {
    let setting = |file: &str, group: &str, key: &str| {
        configs
            .iter()
            .find_map(|dir| entry(&dir.join(file), group, key))
    };
    let colour_in = |file: String| {
        data.iter()
            .find_map(|dir| entry(&dir.join(&file), WINDOW, BACKGROUND))
    };
    let named = |name: &String| !name.contains('/');
    let colour = setting("plasmarc", "Theme", "name")
        .filter(named)
        .and_then(|style| colour_in(format!("plasma/desktoptheme/{style}/colors")))
        .or_else(|| setting("kdeglobals", WINDOW, BACKGROUND))
        .or_else(|| {
            let scheme = setting("kdeglobals", "General", "ColorScheme").filter(named)?;
            colour_in(format!("color-schemes/{scheme}.colors"))
        })?;
    bright(&colour)
}

/// Whether a colour written as `red,green,blue` is nearer to white than to black.
fn bright(colour: &str) -> Option<bool> {
    let parts: Vec<u32> = colour
        .split(',')
        .map(|part| part.trim().parse::<u8>().ok().map(u32::from))
        .collect::<Option<_>>()?;
    let [red, green, blue, ..] = parts[..] else {
        return None;
    };
    Some((red * 299 + green * 587 + blue * 114) / 1000 >= 128)
}

fn entry(file: &Path, group: &str, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut inside = false;
    text.lines().map(str::trim).find_map(|line| {
        if line.starts_with('[') {
            inside = line.strip_prefix('[')?.strip_suffix(']')? == group;
            return None;
        }
        let (name, value) = line.split_once('=')?;
        (inside && name.trim() == key).then(|| value.trim().to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_desktop_colours_its_panel_in_its_own_way() {
        let light = Some(PREFER_LIGHT);
        for (desktop, plasma, scheme, contrast, expected) in [
            ("KDE", None, light, false, true),
            ("KDE", None, Some(1), false, false),
            ("KDE", Some(false), light, false, false),
            ("KDE", Some(true), Some(1), false, true),
            ("KDE", None, None, false, false),
            ("GNOME", None, light, false, true),
            ("GNOME", None, Some(0), false, false),
            ("GNOME", None, light, true, false),
            ("GNOME-Classic:GNOME", None, Some(1), false, true),
            ("ubuntu:GNOME", None, light, false, false),
            ("XFCE", None, light, false, false),
            ("", None, light, false, false),
        ] {
            assert_eq!(
                decide(desktop, plasma, scheme, contrast),
                expected,
                "{desktop} {plasma:?} {scheme:?} {contrast}"
            );
        }
    }

    #[test]
    fn a_plasma_style_with_its_own_colours_wins_and_the_users_choice_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let [user, usual, data] = ["user", "usual", "data"].map(|name| dir.path().join(name));
        let write = |file: PathBuf, text: &str| {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        let styles = data.join("plasma/desktoptheme");
        write(styles.join("default/metadata.json"), "{}");
        write(
            styles.join("night/colors"),
            "[Colors:View]\nBackgroundNormal=255,255,255\n[Colors:Window]\nBackgroundNormal=32,35,38\n",
        );
        write(
            styles.join("day/colors"),
            "[Colors:Window]\nBackgroundNormal=239,240,241\n",
        );
        let read = || plasma_files(&[user.clone(), usual.clone()], std::slice::from_ref(&data));
        assert_eq!(read(), None, "nothing is set");
        write(
            data.join("color-schemes/Dawn.colors"),
            "[Colors:Window]\nBackgroundNormal=239,240,241\n",
        );
        write(usual.join("plasmarc"), "[Theme]\nname=default\n");
        write(usual.join("kdeglobals"), "[General]\nColorScheme=Dawn\n");
        assert_eq!(read(), Some(true), "the stock style follows the apps");
        write(
            user.join("kdeglobals"),
            "[Colors:Window]\nBackgroundNormal=32,35,38\n",
        );
        assert_eq!(read(), Some(false));
        write(user.join("plasmarc"), "[Wallpapers]\nname=day\n");
        assert_eq!(read(), Some(false), "another group's name is not the style");
        write(user.join("plasmarc"), "[Theme]\nname=day\n");
        assert_eq!(read(), Some(true), "a light panel over dark apps");
        write(user.join("plasmarc"), "[Theme]\nname=night\n");
        std::fs::remove_file(user.join("kdeglobals")).unwrap();
        assert_eq!(read(), Some(false), "a dark panel over light apps");
        write(
            user.join("plasmarc"),
            "[Theme]\nname=../desktoptheme/night\n",
        );
        assert_eq!(read(), Some(true), "a name is no path");
    }

    #[test]
    fn only_a_whole_colour_counts() {
        assert_eq!(bright("239, 240, 241"), Some(true));
        assert_eq!(bright("32,35,38,255"), Some(false));
        for broken in ["", "239", "239,240", "a,b,c", "999,0,0"] {
            assert_eq!(bright(broken), None, "{broken}");
        }
    }
}
