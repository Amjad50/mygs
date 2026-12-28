//! The only place a source key is edited. Submit the fields in the source's
//! declared order, test the saved keys, then enable only after a successful test.
use super::*;
use crate::i18n::{tr, tr_with};
use crate::ui::button::Look;
use crate::views::window::{Part, Press, Typed};
pub(super) const FIELD: &str = "settings:connect:";
const LINK: &str = "settings:connect-link";
pub(crate) fn fields(s: &Value) -> impl Iterator<Item = &Value> {
    s["keys"].as_array().into_iter().flatten()
}
fn key(field: &Value) -> String {
    format!("{FIELD}{}", field["field"].as_str().unwrap_or_default())
}

/// Where its window opens.
pub(super) fn first(s: &Value) -> Option<String> {
    let link = s["link"].is_string().then(|| LINK.to_owned());
    fields(s).next().map(key).or(link)
}
pub(super) fn activate(app: &mut App, s: &Value, id: &str) -> Task<Message> {
    if id == LINK {
        return iced::clipboard::write(s["link"].as_str().unwrap_or_default().to_owned());
    }
    if id.starts_with(FIELD) {
        return operation::focus(id.to_owned());
    }
    let page = &mut app.settings_page;
    if page.dialog_busy {
        return Task::none();
    }
    let Some(metadata) = &page.pages.metadata else {
        return Task::none();
    };
    let typed = |field: &Value| page.pages.secrets.0.get(&key(field)).map(String::as_str);
    let values = match entered(app.language, metadata, s, typed) {
        Ok(values) => values,
        Err(words) => {
            page.connect_error = Some(words);
            return Task::none();
        }
    };
    page.dialog_busy = true;
    page.connect_error = None;
    let epoch = page.dialog_epoch;
    Task::perform(connect(s["id"].clone(), values), move |r| {
        Message::Settings(Msg::Dialog(epoch, "metadata.test", r))
    })
}

/// What was typed for the source `s`, by field, or why it cannot be sent. `metadata` is the
/// host's `metadata.status`. A field that is set already may stay empty.
pub(crate) fn entered<'t>(
    language: i18n::Language,
    metadata: &Value,
    s: &Value,
    typed: impl Fn(&Value) -> Option<&'t str>,
) -> Result<Vec<(Value, String)>, String> {
    if metadata["keyring"] == "unavailable" {
        return Err(i18n::t(language, "info.keyringUnavailable"));
    }
    let mut values = Vec::new();
    for field in fields(s) {
        let value = typed(field).unwrap_or_default().trim();
        if value.is_empty() {
            if field["set"] == true {
                continue;
            }
            return Err(tr_with(
                "Enter the {field}.",
                &[("field", &field["label"].as_str().unwrap_or_default())],
            ));
        }
        values.push((field["field"].clone(), value.to_owned()));
    }
    Ok(values)
}

/// Saves the keys, tests them, and switches the source on after a good test.
pub(crate) async fn connect(source: Value, values: Vec<(Value, String)>) -> Result<Value, Value> {
    for (field, value) in values {
        let reply = bridge::call(
            "metadata.set_key",
            json!({"source":source,"field":field,"value":value}),
        )
        .await?;
        if reply["ok"] == false {
            return Err(Value::Null);
        }
    }
    let test = bridge::call("metadata.test", json!({"source":source})).await?;
    if test["result"]["ok"] != true {
        return Ok(test);
    }
    let reply = bridge::call(
        "metadata.set_enabled",
        json!({"source":source,"enabled":true}),
    )
    .await?;
    if reply["ok"] == false {
        return Err(Value::Null);
    }
    Ok(test)
}

/// Why the source refused the keys, if it did.
pub(crate) fn refused(language: i18n::Language, reply: &Value) -> Option<String> {
    if reply["result"]["ok"] == true {
        return None;
    }
    let words = reply["result"]["message"].as_str();
    let words = words.filter(|words| !words.is_empty()).map(str::to_owned);
    Some(words.unwrap_or_else(|| i18n::t(language, "notif.sourceSilent")))
}
pub(super) fn parts(app: &App, s: &Value) -> Vec<Part> {
    let typed = &app.settings_page.pages.secrets.0;
    let boxes = fields(s).map(|field| {
        let key = key(field);
        Part::Field {
            value: Typed(typed.get(&key).cloned().unwrap_or_default()),
            key,
            label: field["label"].as_str().unwrap_or_default().into(),
            hint: if field["set"] == true {
                tr("Set")
            } else {
                tr("Not set")
            },
            secret: true,
        }
    });
    let help = s["help"].as_array().into_iter().flatten();
    let help = help.filter_map(Value::as_str);
    let link = s["link"].as_str().map(|link| Part::Button {
        key: LINK.into(),
        label: link.into(),
        icon: Some("copy"),
        look: Look::Secondary,
        press: Press::Takes,
    });
    boxes
        .chain(help.map(|step| Part::Line(step.into())))
        .chain(link)
        .collect()
}
