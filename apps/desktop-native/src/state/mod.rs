//! View models, one per area of the app. They hold no iced
//! types, so their tests run without a window.
pub mod add_game;
pub mod app_update;
pub mod asks;
pub mod banners;
pub mod described;
pub mod devices;
pub mod dialogs;
pub mod downloads;
pub mod exit;
pub mod ext_store;
pub mod filters;
pub mod game_page;
pub mod game_panel;
pub mod group;
pub mod kept;
pub mod launch;
#[allow(dead_code)]
pub mod library;
pub mod markdown;
pub mod marks;
pub mod menu;
pub mod navigation;
pub mod notices;
pub mod now_playing;
pub mod platforms;
pub mod play_link;
pub mod play_record;
pub mod recomp_changes;
pub mod settings;
pub mod settings_pages;
pub mod store_catalog;
pub mod stores;
#[allow(dead_code)]
pub mod titles;
pub mod wake;

/// One bridge call, and what its reply is for.
#[derive(Clone, Debug, PartialEq)]
pub struct Request<Then> {
    pub op: &'static str,
    pub payload: serde_json::Value,
    pub then: Then,
}

/// A field's text, empty without one.
pub fn text(value: &serde_json::Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}
