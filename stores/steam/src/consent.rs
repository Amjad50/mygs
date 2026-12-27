//! The account acknowledgement the helper owns: it alone writes `consent.json`. The host reads
//! it before a launch, and for a sign-in that begins before the helper is downloaded.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::path::Path;

pub const POLICY_VERSION: &str = "steam-auth-v1";

/// The notice of `POLICY_VERSION`, as the helper has it (`helper/src/consent.ts`).
pub const NOTICE: &str = "MyGS is not affiliated with Valve. MyGS-managed Steam access uses an unofficial integration. Compatibility and continued access are not guaranteed. Review the Steam Subscriber Agreement: https://store.steampowered.com/subscriber_agreement/ . Acknowledgement does not authorize MyGS on Valve's behalf.";

#[derive(Deserialize)]
struct Receipt {
    version: String,
    accounts: Vec<String>,
    #[serde(default)]
    pending: bool,
    #[serde(default)]
    review_required: bool,
}

/// Whether the notice needs no new yes, by the helper's own rule (`Consent.status`).
/// `account` is the saved session's. A file that cannot be read is no yes.
pub(crate) fn acknowledged(root: &Path, account: Option<&str>) -> bool {
    let receipt = crate::state_files::read_bytes(&root.join("consent.json"), 64 * 1024, true)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice::<Receipt>(&bytes).ok())
        .filter(|receipt| receipt.version == POLICY_VERSION);
    receipt.is_some_and(|receipt| match account {
        Some(account) => receipt.accounts.iter().any(|id| id == account),
        None => !receipt.review_required && (receipt.pending || !receipt.accounts.is_empty()),
    })
}

pub fn ensure_account_acknowledged(root: &Path, account: &str) -> Result<()> {
    let bytes = crate::state_files::read_bytes(&root.join("consent.json"), 64 * 1024, true)?
        .context("Review the Steam account notice in Settings > Accounts before playing")?;
    let receipt: Receipt = serde_json::from_slice(&bytes)
        .map_err(|_| anyhow::anyhow!("Invalid Steam acknowledgement"))?;
    ensure!(
        receipt.version == POLICY_VERSION && receipt.accounts.iter().any(|id| id == account),
        "Review the Steam account notice in Settings > Accounts before playing"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    /// The host shows the notice before the helper is there, so both must say the same.
    #[test]
    fn the_notice_is_the_helpers() {
        let helper = include_str!("../helper/src/consent.ts");
        assert!(helper.contains(&format!("CONSENT_NOTICE =\n  \"{NOTICE}\";")));
        assert!(helper.contains(&format!("CONSENT_VERSION = \"{POLICY_VERSION}\";")));
    }
    #[test]
    fn a_yes_counts_as_the_helper_counts_it() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("consent.json");
        assert!(!acknowledged(root.path(), None));
        for (receipt, anyone, owner) in [
            (
                r#"{"version":"steam-auth-v1","pending":true,"accounts":[]}"#,
                true,
                false,
            ),
            (
                r#"{"version":"steam-auth-v1","pending":false,"accounts":["1"]}"#,
                true,
                true,
            ),
            (
                r#"{"version":"steam-auth-v1","pending":false,"accounts":["1"],"review_required":true}"#,
                false,
                true,
            ),
            (
                r#"{"version":"steam-auth-v1","pending":false,"accounts":[]}"#,
                false,
                false,
            ),
            (
                r#"{"version":"steam-auth-v0","pending":true,"accounts":["1"]}"#,
                false,
                false,
            ),
            ("{", false, false),
        ] {
            std::fs::write(&path, receipt).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(acknowledged(root.path(), None), anyone, "{receipt}");
            assert_eq!(acknowledged(root.path(), Some("1")), owner, "{receipt}");
        }
    }
    #[test]
    fn acknowledgement_is_versioned_account_bound_and_not_a_pending_login() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("consent.json");
        let save = |version: &str, accounts: Vec<&str>| {
            std::fs::write(
                &path,
                serde_json::to_vec(
                    &serde_json::json!({"version":version,"pending":true,"accounts":accounts}),
                )
                .unwrap(),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        };
        save(POLICY_VERSION, vec![]);
        assert!(ensure_account_acknowledged(root.path(), "76561197960265729").is_err());
        save("old-policy", vec!["76561197960265729"]);
        assert!(ensure_account_acknowledged(root.path(), "76561197960265729").is_err());
        save(POLICY_VERSION, vec!["76561197960265729"]);
        assert!(ensure_account_acknowledged(root.path(), "76561197960265729").is_ok());
        assert!(ensure_account_acknowledged(root.path(), "76561197960265730").is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(ensure_account_acknowledged(root.path(), "76561197960265729").is_err());
    }
}
