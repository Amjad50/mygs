//! The components of the stores: the pinned programs a store needs beyond MyGS itself. The
//! list (`stores/components.json`) is part of this build, so each MyGS version names the
//! exact programs it works with. The host downloads them; a store looks its program up here.
//!
//! On disk a component is the folder `<data>/mygs/store-content/<store>/<name>-<version>/`.
//! It gets that name only once it is complete, so a folder that is there is ready.
use crate::{ErrorCategory, StoreError, codes};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const LIST: &str = include_str!("../../components.json");
const FORMAT: u32 = 1;

/// One pinned download.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Component {
    pub store: String,
    pub name: String,
    pub version: String,
    /// As `std::env::consts::ARCH` names it.
    pub arch: String,
    pub url: String,
    /// Lower-case hex, of the downloaded file.
    pub sha256: String,
    /// The bytes to download.
    pub size: u64,
    /// The bytes of the unpacked folder; only a `.tar.zst` has it. Any other download is the
    /// program itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpacked: Option<u64>,
}

impl Component {
    /// Refuses an entry the host must not download or that would leave its folder.
    pub fn check(&self) -> Result<()> {
        let word = |text: &str| {
            text.starts_with(|c: char| c.is_ascii_alphanumeric())
                && text.len() <= 64
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        };
        ensure!(
            word(&self.store) && word(&self.name) && word(&self.version),
            "Invalid component name"
        );
        ensure!(
            self.url.starts_with("https://"),
            "Component {} has no https address",
            self.name
        );
        ensure!(
            self.sha256.len() == 64
                && self
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "Component {} has no checksum",
            self.name
        );
        ensure!(
            self.url.ends_with(".tar.zst") == self.unpacked.is_some(),
            "Component {} does not say how to unpack it",
            self.name
        );
        Ok(())
    }

    /// Its folder in the store's content folder.
    pub fn folder(&self) -> String {
        format!("{}-{}", self.name, self.version)
    }

    /// The file its download grows in, kept after a break so the next try goes on from there.
    pub fn partial(&self) -> String {
        format!(".partial-{}-{}", self.folder(), &self.sha256[..8])
    }

    /// Whether `name` in the store's content folder is a version of this component.
    pub fn is_version(&self, name: &str) -> bool {
        name.strip_prefix(&self.name)
            .is_some_and(|rest| rest.starts_with('-'))
    }

    /// Whether this exact version is in the store's content folder.
    pub fn ready(&self, store_folder: &Path) -> bool {
        let folder = store_folder.join(self.folder());
        if self.unpacked.is_some() {
            std::fs::symlink_metadata(folder).is_ok_and(|meta| meta.is_dir())
        } else {
            std::fs::symlink_metadata(folder.join(&self.name)).is_ok_and(|meta| meta.is_file())
        }
    }
}

/// The components of a list for this machine, in the list's order. Of one store the first is
/// the one its sign-in needs; the others are needed to play.
pub fn parse(text: &str) -> Result<Vec<Component>> {
    #[derive(Deserialize)]
    struct List {
        format: u32,
        components: Vec<Component>,
    }
    let mut list: List = serde_json::from_str(text).context("Invalid component list")?;
    ensure!(list.format == FORMAT, "Unknown component list format");
    list.components
        .retain(|component| component.arch == std::env::consts::ARCH);
    let mut names = std::collections::BTreeSet::new();
    for component in &list.components {
        component.check()?;
        ensure!(
            names.insert(component.name.clone()),
            "Component {} is listed twice",
            component.name
        );
    }
    Ok(list.components)
}

/// What this MyGS version needs for `store` on this machine.
pub fn components(store: &str) -> Vec<Component> {
    static PARSED: OnceLock<Vec<Component>> = OnceLock::new();
    PARSED
        .get_or_init(|| parse(LIST).expect("a test checks the built-in list"))
        .iter()
        .filter(|component| component.store == store)
        .cloned()
        .collect()
}

/// `store-support-required`: this sign-in step needs the store's first component. The caller
/// repeats the same step once it is there.
pub fn support_required() -> StoreError {
    StoreError::new(
        ErrorCategory::Conflict,
        codes::STORE_SUPPORT_REQUIRED,
        "This store's support is not downloaded yet",
    )
}

/// `<data>/mygs/store-content`, with one folder per store.
pub fn content_root(data_home: &Path) -> PathBuf {
    mygs_library::layout::data(data_home).join("store-content")
}

/// The program an own build is named by in `var`. A path without a file, such as one in the
/// service unit of an older install, counts as unset.
pub fn own_program(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_file())
}

/// Where `file` of `store` will be: in its first component. None where none is listed for this
/// machine.
pub fn expected(data_home: &Path, store: &str, file: &str) -> Option<PathBuf> {
    let first = components(store).into_iter().next()?;
    Some(
        content_root(data_home)
            .join(store)
            .join(first.folder())
            .join(file),
    )
}

/// Where the program `file` of `store` is now: the own build of `var`, else the one in the
/// store's components, else the first of `beside` that is there. Ask again for each start: a
/// component can arrive while the host runs.
pub fn program(
    var: &str,
    data_home: &Path,
    store: &str,
    file: &str,
    beside: &[PathBuf],
) -> Option<PathBuf> {
    let folder = content_root(data_home).join(store);
    own_program(var).or_else(|| {
        components(store)
            .iter()
            .map(|component| folder.join(component.folder()).join(file))
            .chain(beside.iter().cloned())
            .find(|path| path.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn entry(store: &str, name: &str) -> Value {
        json!({"store": store, "name": name, "version": "1", "arch": std::env::consts::ARCH,
            "url": "https://example.invalid/x", "sha256": "ab".repeat(32), "size": 5,
            "source": "ignored"})
    }

    fn list(entries: &[Value]) -> String {
        json!({"format": 1, "components": entries}).to_string()
    }

    #[test]
    fn the_built_in_list_is_complete_for_this_machine() {
        let parsed = parse(LIST).unwrap();
        if std::env::consts::ARCH == "x86_64" {
            for store in ["steam", "epic", "gog", "amazon"] {
                assert!(parsed.iter().any(|c| c.store == store), "{store}");
            }
        }
        if let Some(first) = parsed.iter().find(|c| c.store == "steam") {
            assert_eq!(first.name, "steam-helper", "a sign-in needs the first");
        }
        for component in &parsed {
            assert!(component.url.starts_with("https://"), "{}", component.name);
            assert_eq!(component.sha256.len(), 64, "{}", component.name);
        }
        let names: std::collections::BTreeSet<_> = parsed.iter().map(|c| &c.name).collect();
        assert_eq!(names.len(), parsed.len(), "a name is listed twice");
    }

    #[test]
    fn every_listed_component_has_its_final_checksum() {
        for component in parse(LIST).unwrap() {
            assert_ne!(component.sha256, "0".repeat(64), "{}", component.name);
            assert!(component.size > 0, "{}", component.name);
            assert_ne!(component.unpacked, Some(0), "{}", component.name);
        }
    }

    #[test]
    fn a_store_may_have_several_components_but_a_name_only_once() {
        let two = [entry("steam", "helper"), entry("steam", "core")];
        let names: Vec<_> = parse(&list(&two))
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["helper", "core"], "the list's order stays");
        assert!(parse(&list(&[entry("steam", "core"), entry("epic", "core")])).is_err());
        let mut other = entry("steam", "helper");
        other["arch"] = json!("other");
        assert_eq!(parse(&list(&[other, two[0].clone()])).unwrap().len(), 1);
    }

    #[test]
    fn an_unsafe_entry_refuses_the_list() {
        for (key, value) in [
            ("url", json!("http://example.invalid/x")),
            ("sha256", json!("ab")),
            ("sha256", json!("AB".repeat(32))),
            ("name", json!("../x")),
            ("version", json!("")),
            ("unpacked", json!(5)),
            ("url", json!("https://example.invalid/x.tar.zst")),
        ] {
            let mut bad = entry("steam", "helper");
            bad[key] = value.clone();
            assert!(parse(&list(&[bad])).is_err(), "{key}={value}");
        }
        assert!(parse(&json!({"format": 2, "components": []}).to_string()).is_err());
    }

    /// One variable for this test only, so no other test of this process reads it.
    #[test]
    fn a_stale_own_path_is_ignored_and_a_valid_one_wins() {
        const VAR: &str = "MYGS_TEST_CONTENT_BINARY";
        let dir = tempfile::tempdir().unwrap();
        let set = |path: &Path| unsafe { std::env::set_var(VAR, path) };
        let find = |beside: &[PathBuf]| program(VAR, dir.path(), "epic", "legendary", beside);
        let beside = dir.path().join("beside");
        std::fs::write(&beside, "").unwrap();
        set(&dir.path().join("gone/legendary"));
        assert_eq!(find(&[]), None);
        assert_eq!(find(std::slice::from_ref(&beside)), Some(beside.clone()));
        if let Some(component) = components("epic").first() {
            let folder = content_root(dir.path()).join("epic");
            let tool = folder.join(component.folder()).join("legendary");
            assert!(!component.ready(&folder));
            std::fs::create_dir_all(tool.parent().unwrap()).unwrap();
            std::fs::write(&tool, "").unwrap();
            assert!(component.ready(&folder));
            assert_eq!(find(std::slice::from_ref(&beside)), Some(tool));
        }
        let own = dir.path().join("own");
        std::fs::write(&own, "").unwrap();
        set(&own);
        assert_eq!(find(std::slice::from_ref(&beside)), Some(own));
        set(Path::new("relative"));
        assert_eq!(own_program(VAR), None);
    }
}
