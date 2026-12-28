//! Read-only appearance settings from the desktop portal.
use std::{collections::HashMap, time::Duration};
use zbus::{Connection, Proxy, zvariant::OwnedValue};

/// The portal takes a list; an array goes over D-Bus as a structure, which it refuses.
fn question(group: &str) -> (Vec<&str>,) {
    (vec![group],)
}

/// One group of the portal's settings. `None` when no portal answers soon.
pub(crate) async fn settings(group: &str) -> Option<HashMap<String, OwnedValue>> {
    static SESSION: tokio::sync::OnceCell<Connection> = tokio::sync::OnceCell::const_new();
    let read = async {
        let connection = SESSION.get_or_try_init(Connection::session).await.ok()?;
        let proxy = Proxy::new(
            connection,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
        )
        .await
        .ok()?;
        let mut all: HashMap<String, HashMap<String, OwnedValue>> =
            proxy.call("ReadAll", &question(group)).await.ok()?;
        all.remove(group)
    };
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .ok()?
}

/// The settings every desktop names alike.
pub(crate) async fn appearance() -> Option<HashMap<String, OwnedValue>> {
    settings("org.freedesktop.appearance").await
}

pub async fn reduced_motion() -> Option<bool> {
    let value = appearance().await?.remove("reduced-motion")?;
    Some(u32::try_from(value).ok()? == 1)
}

#[test]
fn the_portal_is_asked_with_a_list() {
    use zbus::zvariant::DynamicType as _;
    assert_eq!(question("a").signature().to_string(), "(as)");
}
