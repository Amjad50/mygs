//! `reach-hints.json`: where a member was last seen, keyed by device id. A finding cache, never
//! a list of devices: ids that are not current members are dropped and no screen reads it.
use crate::group::{
    DeviceId,
    store::{load_private, save_private},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const FILE: &str = "reach-hints.json";
const VERSION: u32 = 1;
const MAX_FILE: u64 = 1024 * 1024;
/// The most saved addresses tried for a member: fewer than `reach`'s connects, so the LAN
/// search and the names always get their turn.
const MAX_TRIED: usize = 12;
/// The most addresses kept of what other members tell of one.
pub(crate) const MAX_TOLD: usize = 4;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Hints {
    /// "ip:port" addresses last seen.
    pub addresses: Vec<String>,
    /// "name:port" Tailscale names.
    pub names: Vec<String>,
    /// Network card addresses, for Wake.
    pub wake: Vec<String>,
    /// "ip:port" addresses the member reported in its status: every network it has.
    #[serde(default)]
    pub reported: Vec<String>,
    /// "ip:port" addresses another member knows it at. Never passed on: only what a device
    /// saw or was told by the member itself is, so an old address does not go round for ever.
    #[serde(default)]
    pub told: Vec<String>,
}

impl Hints {
    /// What this device knows itself: where the member answered last, then what it reported.
    pub fn known(&self) -> Vec<String> {
        joined([&self.addresses, &self.reported])
    }
    /// Every address to try: `known`, then what other members told, at most `MAX_TRIED`.
    pub fn every_address(&self) -> Vec<String> {
        let mut all = joined([&self.addresses, &self.reported, &self.told]);
        all.truncate(MAX_TRIED);
        all
    }
}

/// The lists one after the other, each address once.
pub(crate) fn joined<const N: usize>(lists: [&Vec<String>; N]) -> Vec<String> {
    let mut all = Vec::new();
    for address in lists.into_iter().flatten() {
        if !all.contains(address) {
            all.push(address.clone());
        }
    }
    all
}

/// The usable "ip:port" addresses among `list`, at most 8.
pub(crate) fn usable<'a>(list: impl Iterator<Item = &'a str>) -> Vec<String> {
    list.filter_map(|a| a.parse::<std::net::SocketAddr>().ok())
        .filter(|a| a.port() != 0 && !a.ip().is_unspecified() && !a.ip().is_multicast())
        .take(8)
        .map(|a| a.to_string())
        .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReachHints {
    pub version: u32,
    pub devices: BTreeMap<DeviceId, Hints>,
}

impl Default for ReachHints {
    fn default() -> Self {
        Self {
            version: VERSION,
            devices: BTreeMap::new(),
        }
    }
}

impl ReachHints {
    /// A missing file is empty.
    pub fn load(directory: &Path) -> Result<ReachHints> {
        let Some(file) = load_private::<ReachHints>(directory, FILE, MAX_FILE, "reach hints file")?
        else {
            return Ok(Self::default());
        };
        ensure!(file.version == VERSION, "unsupported reach hints version");
        Ok(file)
    }
    pub fn save(&self, directory: &Path) -> Result<()> {
        save_private(directory, FILE, &serde_json::to_vec(self)?)
    }
    pub fn retain_members(&mut self, members: &BTreeSet<DeviceId>) {
        self.devices.retain(|id, _| members.contains(id));
    }
    pub fn record(&mut self, id: &DeviceId, hints: Hints) {
        self.devices.insert(id.clone(), hints);
    }
}

/// What a member reports of itself in its `status` reply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reported {
    /// Its Tailscale names (`reach_names`, "name:port").
    pub names: Vec<String>,
    /// The enabled network cards it can be woken on (`wake_interfaces`, lowercase MACs).
    pub wake: Vec<String>,
    /// Every address it can be reached at (`reach`, "ip:port"), VPNs included.
    pub addresses: Vec<String>,
}

/// [`Reported`] from a `status` reply. Anything malformed is skipped.
pub fn reported(status: &serde_json::Value) -> Reported {
    let list = |key: &str| status[key].as_array().into_iter().flatten();
    let names = list("reach_names")
        .filter_map(serde_json::Value::as_str)
        .filter(|name| name.len() <= 260)
        .take(8)
        .map(str::to_owned)
        .collect();
    let wake = list("wake_interfaces")
        .filter(|card| card["enabled"] != false)
        .filter_map(|card| card["mac"].as_str())
        .filter(|mac| mygs_discovery::wake::packet(mac).is_some())
        .take(16)
        .map(str::to_ascii_lowercase)
        .collect();
    let addresses = usable(list("reach").filter_map(serde_json::Value::as_str));
    Reported {
        names,
        wake,
        addresses,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reported_keeps_valid_enabled_cards_and_names() {
        let got = reported(&serde_json::json!({
            "reach": ["192.168.7.3:48200", "100.64.0.22:48200", "[fd7a:115c:a1e0::1]:48200", "x", "0.0.0.0:1", "10.0.0.1:0"],
            "reach_names": ["gamingpc:48200", 7],
            "wake_interfaces": [
                {"mac": "02:AB:CD:EF:00:01", "enabled": true},
                {"mac": "02:ab:cd:ef:00:02", "enabled": false},
                {"mac": "ff:ff:ff:ff:ff:ff"},
                {"mac": "nonsense"}
            ]
        }));
        assert_eq!(got.names, ["gamingpc:48200"]);
        assert_eq!(got.wake, ["02:ab:cd:ef:00:01"]);
        assert_eq!(
            got.addresses,
            [
                "192.168.7.3:48200",
                "100.64.0.22:48200",
                "[fd7a:115c:a1e0::1]:48200"
            ]
        );
        assert_eq!(
            reported(&serde_json::json!({"ok": true})),
            Reported::default()
        );
        let hints = Hints {
            addresses: vec!["192.168.7.3:48200".into()],
            reported: got.addresses,
            ..Hints::default()
        };
        assert_eq!(
            hints.every_address(),
            [
                "192.168.7.3:48200",
                "100.64.0.22:48200",
                "[fd7a:115c:a1e0::1]:48200"
            ]
        );
    }

    /// Whatever members tell, room is left for the LAN search and the names, and what this
    /// device knows itself comes first.
    #[test]
    fn told_addresses_never_use_up_the_tries() {
        let some = |net: u8, count: u8| (0..count).map(|i| format!("10.0.{net}.{i}:1")).collect();
        let hints = Hints {
            addresses: some(1, 4),
            reported: some(2, 8),
            told: some(3, 8),
            ..Hints::default()
        };
        assert_eq!(hints.every_address(), hints.known());
        assert!(hints.every_address().len() < crate::reach::MAX_CONNECTS);
    }

    #[test]
    fn reach_hints_drop_non_members() {
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let mut hints = ReachHints::default();
        hints.record(
            &a,
            Hints {
                addresses: vec!["10.0.0.2:48200".into()],
                ..Hints::default()
            },
        );
        hints.record(&b, Hints::default());
        hints.retain_members(&BTreeSet::from([a.clone()]));
        assert_eq!(hints.devices.keys().collect::<Vec<_>>(), [&a]);
    }

    #[test]
    fn reach_hints_round_trip_with_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap().keep().join("state");
        let a = "a".repeat(64);
        let mut hints = ReachHints::default();
        hints.record(
            &a,
            Hints {
                names: vec!["gamingpc:48200".into()],
                ..Hints::default()
            },
        );
        hints.save(&directory).unwrap();
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&directory), 0o700);
        assert_eq!(mode(&directory.join("reach-hints.json")), 0o600);
        assert_eq!(ReachHints::load(&directory).unwrap(), hints);
        assert_eq!(
            ReachHints::load(&directory.join("none")).unwrap(),
            ReachHints::default()
        );
    }
}
