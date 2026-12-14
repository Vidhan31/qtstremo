//! Plain-string scope keys for desktop-only per-account features.
//!
//! These replace the removed local multi-profile `ProfileId` (strict
//! UUID). Upstream `stremio-core` owns cloud profiles inside a signed-in
//! account, so desktop-only features that need per-account isolation
//! key their rows by the active upstream `UserId`; logged-out/guest
//! use falls back to [`DEFAULT_SCOPE`]. Device-wide features (for
//! example downloads) use [`DEFAULT_SCOPE`] directly.

use anyhow::Context;
use stremio_core::types::profile::UserId;

/// Scope used when logged out and for device-wide features.
pub const DEFAULT_SCOPE: &str = "default";

/// Returns the scope key for an optional upstream user id. An empty or
/// whitespace-only id (malformed stored profile) falls back to
/// [`DEFAULT_SCOPE`] instead of minting a distinct empty scope that no
/// other path would ever clean up or migrate from.
#[must_use]
pub fn scope_for_uid(uid: Option<&UserId>) -> String {
    match uid {
        Some(uid) if !uid.0.trim().is_empty() => uid.0.clone(),
        _ => DEFAULT_SCOPE.to_owned(),
    }
}

/// Desktop per-account setting keys stored under a profile scope. Keep in
/// sync with the literals written by `app_session` / `event_loop`.
const PROFILE_SETTING_KEYS: [&str; 2] = ["stream-ranking-mode", "stream-show-filtered"];

/// Drops the known desktop settings rows for a deleted profile's scope.
/// Refuses the device-wide [`DEFAULT_SCOPE`] (and empty scopes) so a
/// mistaken call can never wipe guest/device-shared preferences. Failures
/// are logged and swallowed per key: cleanup is best-effort retention
/// hygiene, not part of the cloud delete succeeding.
pub async fn cleanup_deleted_profile_scope(scope_id: &str) {
    if scope_id.trim().is_empty() || scope_id == DEFAULT_SCOPE {
        tracing::warn!(scope = %core_env::opaque_id_tag(scope_id), "refusing to clean up the device/guest profile scope");
        return;
    }
    for key in PROFILE_SETTING_KEYS {
        if let Err(error) = crate::db::delete_profile_setting(scope_id, key).await {
            tracing::warn!(%error, scope = %core_env::opaque_id_tag(scope_id), key, "could not clean up deleted profile setting");
        }
    }
    if let Err(error) = crate::secure_settings::delete_scope_credentials(scope_id).await {
        tracing::warn!(%error, scope = %core_env::opaque_id_tag(scope_id), "could not delete deleted profile's credential settings");
    }
}

/// Returns the scope key for the currently stored upstream profile:
/// its `UserId` when authenticated, otherwise [`DEFAULT_SCOPE`] for a
/// confirmed guest session (no stored profile).
///
/// A vault/storage read error is returned instead of falling back to
/// [`DEFAULT_SCOPE`]: selecting the guest scope on error could read or
/// write another account's per-account rows. Callers that hold the
/// live session identity should prefer [`scope_for_uid`] with it;
/// device-wide operations use [`DEFAULT_SCOPE`] directly.
pub async fn active_scope() -> anyhow::Result<String> {
    match core_env::load_profile().await {
        Ok(Some(profile)) => Ok(scope_for_uid(profile.uid().as_ref())),
        Ok(None) => Ok(DEFAULT_SCOPE.to_owned()),
        Err(error) => Err(anyhow::anyhow!(error.to_string()))
            .context("could not read the active profile identity"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_falls_back_to_default_without_a_user() {
        assert_eq!(scope_for_uid(None), DEFAULT_SCOPE);
    }

    #[test]
    fn scope_uses_the_upstream_user_id_when_authenticated() {
        let uid = UserId("5f3d2c1b-user".to_owned());
        assert_eq!(scope_for_uid(Some(&uid)), "5f3d2c1b-user");
    }

    #[test]
    fn scope_falls_back_to_default_for_empty_user_ids() {
        assert_eq!(scope_for_uid(Some(&UserId(String::new()))), DEFAULT_SCOPE);
        assert_eq!(scope_for_uid(Some(&UserId("  ".to_owned()))), DEFAULT_SCOPE);
    }

    #[tokio::test]
    async fn cleanup_refuses_the_default_scope() {
        // Must be a no-op (and must not require a database) for the
        // device/guest scope: deleting a cloud profile never wipes it.
        cleanup_deleted_profile_scope(DEFAULT_SCOPE).await;
        cleanup_deleted_profile_scope("").await;
        cleanup_deleted_profile_scope("   ").await;
    }

    #[tokio::test]
    async fn confirmed_delete_cleanup_drops_the_scope_vault_credential_only() {
        use std::sync::Arc;

        use credential_store::{CredentialRef, SecretKind, SecretValue};

        let store: Arc<dyn credential_store::CredentialStore> =
            Arc::new(credential_store::MemoryCredentialStore::default());
        crate::secure_settings::install(Arc::clone(&store));
        let deleted_ref =
            CredentialRef::new("provider/sub-deleted/theintrodb").expect("deleted reference");
        let kept_ref = CredentialRef::new("provider/sub-kept/theintrodb").expect("kept reference");
        store
            .put(
                &deleted_ref,
                SecretKind::ProviderApiKey,
                SecretValue::new(b"deleted-secret".to_vec()),
            )
            .await
            .expect("seed deleted scope secret");
        store
            .put(
                &kept_ref,
                SecretKind::ProviderApiKey,
                SecretValue::new(b"kept-secret".to_vec()),
            )
            .await
            .expect("seed kept scope secret");

        cleanup_deleted_profile_scope("sub-deleted").await;

        assert!(
            matches!(
                store.get(&deleted_ref).await,
                Err(credential_store::CredentialError::Missing)
            ),
            "a deleted profile's vault credential is removed with the profile"
        );
        assert_eq!(
            store
                .get(&kept_ref)
                .await
                .expect("kept scope secret survives")
                .into_bytes(),
            b"kept-secret",
            "cleanup never touches another scope's credential"
        );

        // The device/guest scope is refused before any vault work.
        store
            .put(
                &CredentialRef::new("provider/default/theintrodb").expect("default reference"),
                SecretKind::ProviderApiKey,
                SecretValue::new(b"guest-secret".to_vec()),
            )
            .await
            .expect("seed guest scope secret");
        cleanup_deleted_profile_scope(DEFAULT_SCOPE).await;
        assert_eq!(
            store
                .get(&CredentialRef::new("provider/default/theintrodb").expect("default reference"))
                .await
                .expect("guest scope secret survives")
                .into_bytes(),
            b"guest-secret",
        );
    }
}
