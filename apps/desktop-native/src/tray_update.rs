//! The tray's notice of a MyGS that the system updated. Closing the window ends the app; the tray
//! and the host go on with the old programs, and only the tray is there to say so.
use crate::i18n::{Language, t};
use crate::state::app_update::AppUpdate;
use mygs_bridge::{cli::Role, desktop_notifications as desktop, tray_service, update};
use mygs_library::log::line;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const LOOK: Duration = Duration::from_secs(60);
/// Its id among the shown notifications; the host's ids have no dot.
const NOTE: &str = "app.restart";

/// The notice that is due for `status`, and what to keep once it was shown.
fn due(language: Language, now: f64, status: &Value, kept: &Value) -> Option<(Value, Value)> {
    let installed = env!("CARGO_PKG_VERSION");
    let mut update = AppUpdate::new(mygs_library::flatpak::inside());
    update.restore(kept, installed);
    update.progress(status, installed);
    let (words, _) = update.notice(language, now, false)?;
    let button = t(language, "update.restart");
    let note = json!({"id": NOTE, "title": words, "button": button});
    Some((note, update.kept()?))
}

/// A new version was put in place of this one. Without the `version` field it is only an old
/// host that waits, which the next start of the app looks at again.
fn replaced(status: &Value) -> bool {
    status["step"] == "restart" && status.get("version").is_some()
}

/// Looks every minute, the first time at once: the build that runs is read then.
pub async fn watch(language: Language, exiting: &'static AtomicBool) {
    let mut status = Value::Null;
    let mut every = tokio::time::interval(LOOK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        if !replaced(&status) {
            let read = tokio::task::spawn_blocking(update::status).await;
            status = read.unwrap_or_default();
        }
        // An open app tells of it itself.
        if !replaced(&status) || crate::tray_process::running(Role::App) {
            continue;
        }
        let now = crate::views::downloads::now_secs();
        let Some((note, kept)) = due(language, now, &status, &update::kept()) else {
            continue;
        };
        if update::game_runs().await || exiting.load(Ordering::SeqCst) {
            continue;
        }
        if !desktop::show_all(vec![note]).await.is_empty() {
            update::keep(&kept);
        }
    }
}

/// A click on this notice restarts MyGS, one on a host's notification opens the app at it.
pub fn on_click(language: Language) {
    let runtime = tokio::runtime::Handle::current();
    desktop::on_click(move |id| {
        if id != NOTE {
            return tray_service::open_from_notification(id);
        }
        runtime.spawn(async move {
            if let Err(error) = update::restart().await {
                line("tray", &format!("restart refused: {error:#}"));
                let why = AppUpdate::refused(language, &error.to_string());
                desktop::show_all(vec![json!({"id": "", "title": why})]).await;
            }
        });
    });
}

#[test]
fn the_tray_tells_of_a_version_that_replaced_it_once_a_day_and_after_the_app() {
    use Language::{Ar, En};
    let status = json!({"step": "restart", "version": "99.0.0"});
    assert!(replaced(&status));
    assert!(replaced(&json!({"step": "restart", "version": null})));
    for other in [
        json!(null),
        json!({"step": "restart"}),
        json!({"step": "download"}),
    ] {
        assert!(!replaced(&other), "{other}");
    }
    let day = 24. * 60. * 60.;
    let now = 100. * day;
    let (note, kept) = due(En, now, &status, &Value::Null).unwrap();
    assert_eq!(note["title"], "MyGS 99.0.0 is ready");
    assert_eq!(note["button"], "Restart to finish");
    let (arabic, _) = due(Ar, now, &status, &Value::Null).unwrap();
    assert_eq!(arabic["title"], "\u{200f}MyGS 99.0.0 جاهز");
    assert_eq!(due(En, now + day - 1., &status, &kept), None);
    assert!(due(En, now + day + 1., &status, &kept).is_some());
    // The app told of it before its window closed.
    let mut app = AppUpdate::default();
    app.progress(&status, "0.1.0");
    assert!(app.notice(En, now, false).is_some());
    assert_eq!(due(En, now + 60., &status, &app.kept().unwrap()), None);
}
