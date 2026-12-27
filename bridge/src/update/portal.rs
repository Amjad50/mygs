//! A Flatpak's updates come through Flatpak: its portal looks where MyGS was installed from,
//! tells of a new version, and downloads and installs it when asked. MyGS fetches nothing there.
use super::install::{deployed, lock};
use super::*;
use mygs_library::flatpak;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use zbus::blocking::{Connection, MessageIterator, connection::Builder, fdo::DBusProxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value as Variant};
use zbus::{MatchRule, message::Type};

const PORTAL: &str = "org.freedesktop.portal.Flatpak";
const PATH: &str = "/org/freedesktop/portal/Flatpak";
const MONITOR: &str = "org.freedesktop.portal.Flatpak.UpdateMonitor";
/// MyGS's page in the desktop's software center.
pub(crate) const STORE: &str = "appstream://app.mygamestation.MyGS";

/// The portal's answer lasts as long as this connection. It first looks half an hour after it is
/// asked, and every half hour from then on.
static WATCH: Mutex<Option<(Connection, OwnedObjectPath)>> = Mutex::new(None);
static AVAILABLE: AtomicBool = AtomicBool::new(false);

type Fields = HashMap<String, OwnedValue>;

#[derive(Debug, PartialEq, Eq)]
enum Said {
    Available(bool),
    /// How far the update is, in percent.
    Runs(u64),
    /// The error's name, when it failed.
    Ended(Option<String>),
    /// The portal left the bus, and what it was asked for with it.
    Gone,
}

fn text(fields: &Fields, key: &str) -> Option<String> {
    String::try_from(fields.get(key)?.try_clone().ok()?).ok()
}

fn available(fields: &Fields) -> Said {
    let remote = text(fields, "remote-commit");
    Said::Available(remote.is_some() && remote != text(fields, "local-commit"))
}

fn progress(fields: &Fields) -> Said {
    let number = |key| {
        let value = fields.get(key).and_then(|v| u32::try_from(v).ok());
        u64::from(value.unwrap_or(0))
    };
    match number("status") {
        0 => {
            let done = number("op") * 100 + number("progress");
            Said::Runs((done / number("n_ops").max(1)).min(100))
        }
        // Nothing to update any more: something else was faster.
        1 | 2 => Said::Ended(None),
        _ => Said::Ended(Some(text(fields, "error").unwrap_or_default())),
    }
}

fn said(message: &zbus::Message) -> Result<Option<Said>> {
    let header = message.header();
    let interface = header.interface().map_or("", |i| i.as_str());
    let member = header.member().map_or("", |m| m.as_str());
    let body = message.body();
    Ok(match (interface, member) {
        (MONITOR, "UpdateAvailable") => Some(available(&body.deserialize()?)),
        (MONITOR, "Progress") => Some(progress(&body.deserialize()?)),
        ("org.freedesktop.DBus", "NameOwnerChanged") => {
            let (name, _, owner): (String, String, String) = body.deserialize()?;
            (name == PORTAL && owner.is_empty()).then_some(Said::Gone)
        }
        _ => None,
    })
}

fn watch() -> Result<(Connection, OwnedObjectPath)> {
    let mut watch = lock(&WATCH);
    if let Some(watch) = &*watch {
        return Ok(watch.clone());
    }
    let bus = Builder::session()?
        .method_timeout(Duration::from_secs(10))
        .build()?;
    let dbus = DBusProxy::new(&bus)?;
    let signals = || MatchRule::builder().msg_type(Type::Signal);
    dbus.add_match_rule(signals().sender(PORTAL)?.interface(MONITOR)?.build())?;
    let owner = signals().sender("org.freedesktop.DBus")?;
    dbus.add_match_rule(owner.member("NameOwnerChanged")?.add_arg(PORTAL)?.build())?;
    let messages = MessageIterator::from(&bus);
    let options = HashMap::<&str, Variant>::new();
    let made = bus.call_method(
        Some(PORTAL),
        PATH,
        Some(PORTAL),
        "CreateUpdateMonitor",
        &options,
    )?;
    let made = (bus, made.body().deserialize::<OwnedObjectPath>()?);
    std::thread::spawn(move || {
        for message in messages.flatten() {
            match said(&message) {
                Ok(Some(Said::Available(new))) => AVAILABLE.store(new, Ordering::SeqCst),
                Ok(Some(Said::Gone)) => break,
                _ => {}
            }
        }
        // The next look asks a new portal.
        *lock(&WATCH) = None;
    });
    Ok(watch.insert(made).clone())
}

/// `check` for the Flatpak. Flatpak names a build, not a version, so the version stays empty.
pub(super) fn check() -> Result<Value> {
    drop(watch().context("Could not check for updates.")?);
    Ok(if AVAILABLE.load(Ordering::SeqCst) {
        json!({"version": "", "page": STORE, "inPlace": true})
    } else {
        json!({})
    })
}

/// Has Flatpak install the update, after the desktop asked the person the first time. One that
/// Flatpak does not install for an app, such as one that needs new permissions, is left to the
/// software center: `{store: true}`.
pub(super) fn update(step: impl Fn(Value)) -> Result<Value> {
    step(json!({"step": "download"}));
    let (bus, monitor) = watch().context("update-failed")?;
    let messages = MessageIterator::from(&bus);
    let options = HashMap::<&str, Variant>::new();
    bus.call_method(
        Some(PORTAL),
        &monitor,
        Some(MONITOR),
        "Update",
        &("", options),
    )
    .context("update-failed")?;
    for message in messages {
        let message = message.context("update-failed")?;
        match said(&message).context("update-failed")? {
            Some(Said::Runs(percent)) => step(json!({"step": "download", "percent": percent})),
            Some(Said::Ended(error)) => return ended(error.as_deref()),
            Some(Said::Gone) => break,
            Some(Said::Available(_)) | None => {}
        }
    }
    Err(anyhow::anyhow!("the portal stopped").context("update-failed"))
}

fn ended(error: Option<&str>) -> Result<Value> {
    match error {
        None => {
            AVAILABLE.store(false, Ordering::SeqCst);
            ensure!(Path::new(flatpak::UPDATED).exists(), "update-failed");
            Ok(json!({"ok": true, "version": deployed(Path::new("flatpak-spawn"))}))
        }
        Some("org.freedesktop.DBus.Error.NotSupported") => {
            crate::app::open_browser(STORE).map_err(|_| anyhow::anyhow!("update-failed"))?;
            Ok(json!({"store": true}))
        }
        Some("org.freedesktop.DBus.Error.AccessDenied") => bail!("update-not-allowed"),
        Some(error) => Err(anyhow::anyhow!("{error}").context("update-failed")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields<const N: usize>(fields: [(&str, Variant<'static>); N]) -> Fields {
        let owned = |(key, value): (&str, Variant<'static>)| {
            (key.to_owned(), value.try_to_owned().unwrap())
        };
        fields.map(owned).into()
    }

    #[test]
    fn an_update_is_there_while_the_remote_has_another_build_than_the_installed_one() {
        let of = |local: &'static str, remote: &'static str| {
            available(&fields([
                ("running-commit", "a".into()),
                ("local-commit", local.into()),
                ("remote-commit", remote.into()),
            ]))
        };
        assert_eq!(of("a", "b"), Said::Available(true));
        assert_eq!(
            of("b", "b"),
            Said::Available(false),
            "in place, for a restart"
        );
        assert_eq!(available(&fields([])), Said::Available(false));
    }

    #[test]
    fn progress_counts_every_part_and_names_how_it_ended() {
        let of = |status: u32, op: u32, percent: u32| {
            progress(&fields([
                ("status", status.into()),
                ("n_ops", 2_u32.into()),
                ("op", op.into()),
                ("progress", percent.into()),
                ("error", "org.freedesktop.DBus.Error.AccessDenied".into()),
            ]))
        };
        assert_eq!(of(0, 0, 0), Said::Runs(0));
        assert_eq!(of(0, 1, 50), Said::Runs(75));
        assert_eq!(of(0, 2, 100), Said::Runs(100));
        assert_eq!(of(2, 1, 100), Said::Ended(None));
        let Said::Ended(Some(error)) = of(3, 0, 0) else {
            panic!("it failed");
        };
        let refused = ended(Some(&error)).unwrap_err();
        assert_eq!(refused.to_string(), "update-not-allowed");
        let other = ended(Some("org.example.Broken")).unwrap_err();
        assert_eq!(other.to_string(), "update-failed");
        assert_eq!(progress(&fields([])), Said::Runs(0));
    }
}
