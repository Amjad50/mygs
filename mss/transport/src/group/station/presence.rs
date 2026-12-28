//! Members as they come and go: a member whose name appears on the LAN, or that a sync brought
//! in, is contacted, which marks it online on both sides and syncs. One whose name went away is
//! contacted too, and is offline at once when that fails. An announcement is only a hint: its
//! addresses are not used, and the pinned contact proves the member.
use super::*;
use std::collections::HashSet;
use tokio::sync::Notify;

/// Announced names kept at once.
const MAX_NAMES: usize = 256;
/// A member that does not answer yet (it is still starting, or asleep for a moment) is tried
/// again after these, unless its name went away.
const RETRY: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(30)];
/// Before listening again after the search failed or ended.
const REST: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Presence {
    /// The members' names announced now, of any group.
    names: HashSet<String>,
    /// The contacts under way, one per member.
    checks: HashMap<DeviceId, Check>,
}

#[derive(Default)]
struct Check {
    /// Something was heard since the last try: look again.
    again: bool,
    /// What was heard last is that the member's name went away.
    gone: bool,
    wake: Arc<Notify>,
}

/// The names member `id` may announce now. The next hour's is of one whose clock is ahead.
fn names_of(key: &[u8; 32], id: &DeviceId) -> [String; 3] {
    let hour = now_ms() / 3_600_000;
    [hour, hour.saturating_sub(1), hour + 1]
        .map(|hour| mygs_discovery::member_instance(key, id, hour))
}

impl Station {
    /// Listen for members on the LAN whenever this device is in a group.
    pub fn keep_watching(self: &Arc<Self>) {
        if !self.lan {
            return;
        }
        let station = self.clone();
        tokio::spawn(async move {
            let mut changes = station.subscribe();
            let grouped = || lock(&station.group).group_id().is_some();
            loop {
                while !grouped() {
                    if changes.changed().await.is_err() {
                        return;
                    }
                }
                match mygs_discovery::watch() {
                    Ok(mut watch) => {
                        while grouped() {
                            tokio::select! {
                                heard = watch.next() => match heard {
                                    Some(heard) => station.heard(&heard.instance, heard.here),
                                    None => break,
                                },
                                _ = changes.changed() => {}
                            }
                        }
                    }
                    Err(error) => log::line(&format!("not listening for members: {error:#}")),
                }
                guard(&station.presence).names.clear();
                tokio::time::sleep(REST).await;
            }
        });
    }

    /// The name `instance` appeared on the LAN (`here`), or went away.
    pub fn heard(self: &Arc<Self>, instance: &str, here: bool) {
        {
            let mut presence = guard(&self.presence);
            if !here {
                presence.names.remove(instance);
            } else if presence.names.len() < MAX_NAMES {
                presence.names.insert(instance.to_owned());
            }
        }
        let member = {
            let g = lock(&self.group);
            let Some(key) = g.reach_key() else { return };
            let me = g.me();
            g.state()
                .members
                .keys()
                .find(|id| **id != me && names_of(&key, id).iter().any(|name| name == instance))
                .cloned()
        };
        if let Some(id) = member {
            self.check(id, !here);
        }
    }

    /// A sync brought in these members, or told where they are.
    pub fn meet(&self, members: &[DeviceId]) {
        if let Some(station) = self.me.upgrade() {
            for id in members {
                station.check(id.clone(), false);
            }
        }
    }

    /// Contact member `id`, unless it is online and nothing says it went.
    fn check(self: &Arc<Self>, id: DeviceId, gone: bool) {
        let online = self.online(&id);
        let wake = {
            let mut presence = guard(&self.presence);
            if let Some(check) = presence.checks.get_mut(&id) {
                (check.again, check.gone) = (true, gone);
                check.wake.notify_one();
                return;
            }
            if !gone && online {
                return;
            }
            let check = Check {
                gone,
                ..Check::default()
            };
            let wake = check.wake.clone();
            presence.checks.insert(id.clone(), check);
            wake
        };
        let station = self.clone();
        tokio::spawn(async move {
            let mut waits = RETRY.iter();
            loop {
                let settled = station.look(&id).await;
                let wait = if settled { None } else { waits.next() };
                if let Some(wait) = wait {
                    let _ = tokio::time::timeout(*wait, wake.notified()).await;
                }
                let mut presence = guard(&station.presence);
                let again = presence
                    .checks
                    .get_mut(&id)
                    .is_some_and(|check| std::mem::take(&mut check.again));
                if again {
                    waits = RETRY.iter();
                } else if wait.is_none() {
                    presence.checks.remove(&id);
                    return;
                }
            }
        });
    }

    fn online(&self, id: &DeviceId) -> bool {
        lock(&self.group)
            .seen
            .get(id)
            .is_some_and(|at| at.elapsed() < ONLINE)
    }

    /// One contact with `id`; false when it is worth another try. One that went away and did
    /// not reach this device meanwhile either is offline.
    async fn look(&self, id: &DeviceId) -> bool {
        let Some(certificate) = lock(&self.group).member(id).map(|m| m.certificate.clone()) else {
            return true;
        };
        let started = Instant::now();
        match self.reach(id, &certificate).await {
            Ok(reached) => {
                reached.connection.close(0u32.into(), b"done");
                self.changed();
                return true;
            }
            Err(error) => log::line(&format!(
                "contact with {} failed: {error:#}",
                log::account(id)
            )),
        }
        let key = lock(&self.group).reach_key();
        {
            let presence = guard(&self.presence);
            let announced = key.is_some_and(|key| {
                names_of(&key, id)
                    .iter()
                    .any(|n| presence.names.contains(n))
            });
            if announced || !presence.checks.get(id).is_some_and(|check| check.gone) {
                return false;
            }
        }
        let went = {
            let seen = &mut lock(&self.group).seen;
            seen.get(id).is_some_and(|at| *at < started) && seen.remove(id).is_some()
        };
        if went {
            log::line(&format!("{} went offline", log::account(id)));
            self.changed();
        }
        true
    }
}
