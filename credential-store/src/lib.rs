//! Cross-platform credential storage abstraction and implementations.

use std::{collections::HashMap, sync::Arc};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

const SERVICE_NAME: &str = "stremio-native";
type MemoryEntry = (SecretKind, Vec<u8>);
type MemoryEntries = HashMap<CredentialRef, MemoryEntry>;

/// Validated identifier for a stored credential entry.
/// `Debug` is hand-written below: references embed profile ids.
#[derive(Clone, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct CredentialRef(String);

impl std::fmt::Debug for CredentialRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CredentialRef(<redacted>)")
    }
}

impl CredentialRef {
    /// Creates a validated credential reference.
    ///
    /// # Errors
    ///
    /// Returns [`CredentialError::InvalidReference`] if `value` is empty,
    /// longer than 240 bytes, or contains disallowed characters.
    pub fn new(value: impl Into<String>) -> Result<Self, CredentialError> {
        let value = value.into();
        if value.trim().is_empty() || value.len() > 240 {
            return Err(CredentialError::InvalidReference);
        }
        if !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'/' | b'.'))
        {
            return Err(CredentialError::InvalidReference);
        }
        Ok(Self(value))
    }

    /// Creates a credential reference for a Stremio profile's auth token.
    ///
    /// # Errors
    ///
    /// Returns [`CredentialError::InvalidReference`] if the resulting reference
    /// fails validation.
    pub fn stremio_auth(profile_id: &str) -> Result<Self, CredentialError> {
        Self::new(format!("stremio-auth/{profile_id}"))
    }

    /// Reference for the single desktop account's Stremio auth token.
    ///
    /// Upstream `stremio-core` keeps exactly one `Profile` per device
    /// (master account plus its cloud sub-profiles), so there is one
    /// account-level vault entry rather than one per local profile.
    #[must_use]
    pub fn stremio_auth_account() -> Self {
        Self("stremio-auth/default".to_owned())
    }

    /// Reference for the master account auth key kept on a `Profile`
    /// while a cloud sub-profile is active (`Profile.master_key`).
    #[must_use]
    pub fn stremio_master_key() -> Self {
        Self("stremio-master-key/default".to_owned())
    }

    /// Reference for the generation token binding a stored profile row
    /// to the credential pair committed with it.
    #[must_use]
    pub fn stremio_auth_generation() -> Self {
        Self("stremio-auth-generation/default".to_owned())
    }

    /// Returns the raw reference identifier string.
    pub fn expose_id(&self) -> &str {
        &self.0
    }
}

/// Logical category of a stored secret.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SecretKind {
    /// Stremio account authentication token.
    StremioAuth,
    /// Third-party metadata or catalog provider API key.
    ProviderApiKey,
}

/// Secret byte payload that zeroes its backing buffer on drop.
#[derive(Clone, Eq, PartialEq)]
pub struct SecretValue(Vec<u8>);

// Manual `Debug` so a stray `{:?}` log line can never dump token bytes.
impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretValue(<redacted>)")
    }
}

impl SecretValue {
    /// Wraps raw secret bytes in a [`SecretValue`].
    pub fn new(value: impl Into<Vec<u8>>) -> Self {
        Self(value.into())
    }

    /// Returns a borrowed slice of the secret bytes.
    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    /// Consumes the wrapper and returns the underlying secret bytes.
    pub fn into_bytes(mut self) -> Vec<u8> {
        std::mem::take(&mut self.0)
    }
}

impl Drop for SecretValue {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

/// Errors returned by [`CredentialStore`] operations.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum CredentialError {
    /// The supplied credential reference failed validation.
    #[error("credential reference is invalid")]
    InvalidReference,
    /// No credential exists for the requested reference.
    #[error("credential does not exist")]
    Missing,
    /// The operating-system credential vault is locked.
    #[error("the operating-system credential vault is locked")]
    Locked,
    /// The operating-system credential vault is unavailable.
    #[error("the operating-system credential vault is unavailable")]
    Unavailable,
    /// The underlying credential backend reported an error.
    #[error("credential operation failed")]
    OperationFailed,
    /// The blocking credential worker task panicked or stopped.
    #[error("credential worker stopped")]
    WorkerStopped,
}

/// Asynchronous backend for storing, retrieving, and deleting secrets.
#[async_trait]
pub trait CredentialStore: Send + Sync {
    /// Stores or replaces a secret for `reference`.
    async fn put(
        &self,
        reference: &CredentialRef,
        kind: SecretKind,
        value: SecretValue,
    ) -> Result<(), CredentialError>;

    /// Retrieves the secret stored for `reference`.
    async fn get(&self, reference: &CredentialRef) -> Result<SecretValue, CredentialError>;

    /// Deletes any secret stored for `reference`.
    async fn delete(&self, reference: &CredentialRef) -> Result<(), CredentialError>;

    /// Returns whether secrets written to this store survive process restarts.
    fn is_durable(&self) -> bool {
        true
    }
}

/// Credential store backed by the operating system's native keyring.
#[derive(Clone, Debug, Default)]
pub struct PlatformCredentialStore {
    // Native stores can have ordering limitations and Secret Service calls are
    // blocking IPC. Serialize them, then perform each call off the async worker.
    gate: Arc<Mutex<()>>,
}

#[async_trait]
impl CredentialStore for PlatformCredentialStore {
    async fn put(
        &self,
        reference: &CredentialRef,
        _kind: SecretKind,
        value: SecretValue,
    ) -> Result<(), CredentialError> {
        let _guard = self.gate.lock().await;
        let reference = reference.clone();
        tokio::task::spawn_blocking(move || {
            let entry = keyring::Entry::new(SERVICE_NAME, reference.expose_id())
                .map_err(|error| map_keyring_error(&error))?;
            entry
                .set_secret(value.expose())
                .map_err(|error| map_keyring_error(&error))
        })
        .await
        .map_err(|error| {
            tracing::warn!(error = %error, "credential worker task failed");
            CredentialError::WorkerStopped
        })?
    }

    async fn get(&self, reference: &CredentialRef) -> Result<SecretValue, CredentialError> {
        let _guard = self.gate.lock().await;
        let reference = reference.clone();
        tokio::task::spawn_blocking(move || {
            let entry = keyring::Entry::new(SERVICE_NAME, reference.expose_id())
                .map_err(|error| map_keyring_error(&error))?;
            entry
                .get_secret()
                .map(SecretValue::new)
                .map_err(|error| map_keyring_error(&error))
        })
        .await
        .map_err(|error| {
            tracing::warn!(error = %error, "credential worker task failed");
            CredentialError::WorkerStopped
        })?
    }

    async fn delete(&self, reference: &CredentialRef) -> Result<(), CredentialError> {
        let _guard = self.gate.lock().await;
        let reference = reference.clone();
        tokio::task::spawn_blocking(move || {
            let entry = keyring::Entry::new(SERVICE_NAME, reference.expose_id())
                .map_err(|error| map_keyring_error(&error))?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(error) => Err(map_keyring_error(&error)),
            }
        })
        .await
        .map_err(|error| {
            tracing::warn!(error = %error, "credential worker task failed");
            CredentialError::WorkerStopped
        })?
    }
}

fn map_keyring_error(error: &keyring::Error) -> CredentialError {
    match error {
        keyring::Error::NoEntry => CredentialError::Missing,
        keyring::Error::NoStorageAccess(inner) => {
            tracing::warn!(error = %inner, "OS credential vault is locked or inaccessible");
            CredentialError::Locked
        }
        keyring::Error::PlatformFailure(inner) => {
            tracing::warn!(error = %inner, "OS credential vault platform failure");
            CredentialError::Unavailable
        }
        other => {
            tracing::warn!(error = %other, "OS credential vault operation failed");
            CredentialError::OperationFailed
        }
    }
}

/// In-memory [`CredentialStore`] implementation for testing and fallbacks.
#[derive(Clone, Debug, Default)]
pub struct MemoryCredentialStore {
    entries: Arc<Mutex<MemoryEntries>>,
    forced_error: Arc<Mutex<Option<CredentialError>>>,
}

impl MemoryCredentialStore {
    /// Forces subsequent store operations to fail with `error` when `Some`.
    pub async fn force_error(&self, error: Option<CredentialError>) {
        *self.forced_error.lock().await = error;
    }

    async fn check_error(&self) -> Result<(), CredentialError> {
        match self.forced_error.lock().await.clone() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

#[async_trait]
impl CredentialStore for MemoryCredentialStore {
    async fn put(
        &self,
        reference: &CredentialRef,
        kind: SecretKind,
        value: SecretValue,
    ) -> Result<(), CredentialError> {
        self.check_error().await?;
        self.entries
            .lock()
            .await
            .insert(reference.clone(), (kind, value.into_bytes()));
        Ok(())
    }

    async fn get(&self, reference: &CredentialRef) -> Result<SecretValue, CredentialError> {
        self.check_error().await?;
        self.entries
            .lock()
            .await
            .get(reference)
            .map(|(_, value)| SecretValue::new(value.clone()))
            .ok_or(CredentialError::Missing)
    }

    async fn delete(&self, reference: &CredentialRef) -> Result<(), CredentialError> {
        self.check_error().await?;
        self.entries.lock().await.remove(reference);
        Ok(())
    }

    fn is_durable(&self) -> bool {
        false
    }
}

/// Selects the credential store for the current process.
///
/// Production uses the OS keyring. Setting `STREMIO_CREDENTIAL_STORE=memory`
/// selects the in-memory store instead; entries then persist only for the
/// process lifetime. This exists for headless test/CI environments with no
/// Secret Service (e.g. containers), where the platform store can only fail.
pub fn selected_store() -> Arc<dyn CredentialStore> {
    match std::env::var("STREMIO_CREDENTIAL_STORE") {
        Ok(value) if value.eq_ignore_ascii_case("memory") => {
            Arc::new(MemoryCredentialStore::default())
        }
        _ => Arc::new(PlatformCredentialStore::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_store_round_trip_and_delete() {
        let store = MemoryCredentialStore::default();
        let reference = CredentialRef::stremio_auth("owner").expect("valid reference");
        store
            .put(
                &reference,
                SecretKind::StremioAuth,
                SecretValue::new(b"canary".to_vec()),
            )
            .await
            .expect("store secret");

        assert_eq!(
            store.get(&reference).await.expect("read secret").expose(),
            b"canary"
        );
        store.delete(&reference).await.expect("delete secret");
        assert_eq!(store.get(&reference).await, Err(CredentialError::Missing));
    }

    #[test]
    fn memory_store_is_not_durable_and_platform_store_is_durable() {
        assert!(!MemoryCredentialStore::default().is_durable());
        assert!(PlatformCredentialStore::default().is_durable());
    }

    #[test]
    fn secret_value_debug_never_prints_secret_bytes() {
        let secret = SecretValue::new(b"canary-secret-bytes".to_vec());
        let rendered = format!("{secret:?}");
        assert!(
            !rendered.contains("canary"),
            "Debug output leaked secret bytes: {rendered}"
        );
        assert_eq!(rendered, "SecretValue(<redacted>)");
        // A wrapper around the secret must not leak it either.
        let rendered_opt = format!("{:?}", Some(secret.clone()));
        assert!(!rendered_opt.contains("canary"));
        assert_eq!(secret, SecretValue::new(b"canary-secret-bytes".to_vec()));
    }

    #[test]
    fn references_reject_path_and_log_injection_characters() {
        assert_eq!(
            CredentialRef::new("provider\nsecret"),
            Err(CredentialError::InvalidReference)
        );
        assert_eq!(
            CredentialRef::new("../provider?token=x"),
            Err(CredentialError::InvalidReference)
        );
    }

    #[test]
    fn reference_length_and_emptiness_boundaries() {
        assert!(
            CredentialRef::new("a".repeat(240)).is_ok(),
            "240 bytes is the limit"
        );
        assert_eq!(
            CredentialRef::new("a".repeat(241)),
            Err(CredentialError::InvalidReference),
            "241 bytes exceeds the limit"
        );
        assert_eq!(
            CredentialRef::new("   "),
            Err(CredentialError::InvalidReference),
            "whitespace-only trims to empty"
        );
        // Characterization: traversal-shaped references are accepted today.
        // They are only ever keyring account names (never filesystem paths),
        // but the test name in this module historically overclaimed this.
        assert!(CredentialRef::new("..").is_ok());
        assert!(CredentialRef::new("/abs").is_ok());
        assert!(CredentialRef::new("a//b").is_ok());
    }

    #[test]
    fn legacy_default_profile_aliases_the_account_slot_characterization() {
        // A legacy profile literally id'd "default" constructs the same
        // reference as the single-account slot. Harmless today (the
        // migration reads the legacy slot only when the account slot is
        // absent) but pinned so a future change here is deliberate.
        assert_eq!(
            CredentialRef::stremio_auth("default")
                .expect("valid reference")
                .expose_id(),
            CredentialRef::stremio_auth_account().expose_id()
        );
    }

    #[test]
    fn keyring_error_mapping_distinguishes_locked_from_unavailable() {
        // Callers retry differently on Locked (vault locked, user-actionable)
        // vs Unavailable (no backend): swapping these arms must fail here.
        fn platform_error() -> Box<dyn std::error::Error + Send + Sync> {
            Box::new(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "platform",
            ))
        }
        assert_eq!(
            map_keyring_error(&keyring::Error::NoEntry),
            CredentialError::Missing
        );
        assert_eq!(
            map_keyring_error(&keyring::Error::NoStorageAccess(platform_error())),
            CredentialError::Locked
        );
        assert_eq!(
            map_keyring_error(&keyring::Error::PlatformFailure(platform_error())),
            CredentialError::Unavailable
        );
        assert_eq!(
            map_keyring_error(&keyring::Error::BadEncoding(vec![0xFF])),
            CredentialError::OperationFailed
        );
        assert_eq!(
            map_keyring_error(&keyring::Error::NoDefaultStore),
            CredentialError::OperationFailed
        );
    }

    #[tokio::test]
    async fn put_overwrites_the_previous_secret_for_a_reference() {
        let store = MemoryCredentialStore::default();
        let reference = CredentialRef::stremio_auth_account();
        store
            .put(
                &reference,
                SecretKind::StremioAuth,
                SecretValue::new(b"first-generation".to_vec()),
            )
            .await
            .expect("seed secret");
        store
            .put(
                &reference,
                SecretKind::StremioAuth,
                SecretValue::new(b"second-generation".to_vec()),
            )
            .await
            .expect("overwrite secret");

        assert_eq!(
            store.get(&reference).await.expect("read secret").expose(),
            b"second-generation",
            "rotation must replace, not append to or shadow, the old secret"
        );
    }

    #[tokio::test]
    async fn delete_of_a_missing_secret_is_success_and_stays_missing() {
        let store = MemoryCredentialStore::default();
        let reference = CredentialRef::stremio_master_key();

        store
            .delete(&reference)
            .await
            .expect("deleting an absent secret is not an error");
        assert_eq!(store.get(&reference).await, Err(CredentialError::Missing));
        store
            .delete(&reference)
            .await
            .expect("repeated delete stays successful (logout retries)");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_puts_keep_distinct_references_independent() {
        let store = Arc::new(MemoryCredentialStore::default());

        let mut tasks = Vec::new();
        for idx in 0..16 {
            let task_store = Arc::clone(&store);
            tasks.push(tokio::spawn(async move {
                let reference =
                    CredentialRef::stremio_auth(&format!("profile-{idx}")).expect("reference");
                task_store
                    .put(
                        &reference,
                        SecretKind::StremioAuth,
                        SecretValue::new(format!("secret-{idx}").into_bytes()),
                    )
                    .await
                    .expect("concurrent put");
            }));
        }
        for task in tasks {
            task.await.expect("put task");
        }

        for idx in 0..16 {
            let reference =
                CredentialRef::stremio_auth(&format!("profile-{idx}")).expect("reference");
            assert_eq!(
                store.get(&reference).await.expect("read secret").expose(),
                format!("secret-{idx}").as_bytes(),
                "profile-{idx} must hold its own secret"
            );
        }
    }

    #[tokio::test]
    async fn forced_error_clearing_restores_normal_operation() {
        let store = MemoryCredentialStore::default();
        let reference = CredentialRef::stremio_auth_account();

        store.force_error(Some(CredentialError::Unavailable)).await;
        assert_eq!(
            store
                .put(
                    &reference,
                    SecretKind::StremioAuth,
                    SecretValue::new(b"blocked".to_vec()),
                )
                .await,
            Err(CredentialError::Unavailable)
        );

        store.force_error(None).await;
        store
            .put(
                &reference,
                SecretKind::StremioAuth,
                SecretValue::new(b"allowed".to_vec()),
            )
            .await
            .expect("store works again after the forced error clears");
        assert_eq!(
            store.get(&reference).await.expect("read secret").expose(),
            b"allowed"
        );
    }

    #[tokio::test]
    async fn forced_errors_leave_existing_entries_untouched_on_every_op() {
        // `force_error` is the fault-injection hook other crates' tests rely
        // on; pin that a forced failure never mutates the entry it touches.
        let store = MemoryCredentialStore::default();
        let reference = CredentialRef::stremio_auth("owner").expect("valid reference");
        store
            .put(
                &reference,
                SecretKind::StremioAuth,
                SecretValue::new(b"original".to_vec()),
            )
            .await
            .expect("seed secret");

        store.force_error(Some(CredentialError::Locked)).await;
        assert_eq!(
            store
                .put(
                    &reference,
                    SecretKind::StremioAuth,
                    SecretValue::new(b"overwrite".to_vec()),
                )
                .await,
            Err(CredentialError::Locked)
        );
        assert_eq!(store.get(&reference).await, Err(CredentialError::Locked));
        assert_eq!(store.delete(&reference).await, Err(CredentialError::Locked));

        store.force_error(None).await;
        assert_eq!(
            store
                .get(&reference)
                .await
                .expect("entry survives")
                .expose(),
            b"original",
            "forced put/delete must not have mutated the entry"
        );
    }
}
