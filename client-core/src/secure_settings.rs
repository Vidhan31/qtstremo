use std::sync::{
    Arc, OnceLock, RwLock,
    atomic::{AtomicU64, Ordering},
};

use credential_store::{CredentialError, CredentialRef, CredentialStore, SecretKind, SecretValue};

static STORE: OnceLock<Arc<dyn CredentialStore>> = OnceLock::new();

/// The scope and cached key currently bound for credential updates,
/// plus the activation generation that committed them.
struct ActiveSettings {
    scope_id: String,
    key: Vec<u8>,
    committed_generation: u64,
}

static ACTIVE_SETTINGS: RwLock<ActiveSettings> = RwLock::new(ActiveSettings {
    scope_id: String::new(),
    key: Vec::new(),
    committed_generation: 0,
});

/// Generation of the newest scope activation claimed so far.
/// Cloud switching changes the live identity synchronously while
/// rebinds run asynchronously, so activations are fenced by the
/// generation claimed at dispatch time: a slower older task must
/// never publish its scope or cached key over a newer activation.
static CLAIMED_GENERATION: AtomicU64 = AtomicU64::new(0);

fn claimed_generation() -> u64 {
    CLAIMED_GENERATION.load(Ordering::SeqCst)
}

/// Claims the next activation generation. Callers dispatching an
/// asynchronous rebind must claim synchronously, in event order,
/// before spawning the task that will commit under it.
pub fn begin_scope_activation() -> u64 {
    CLAIMED_GENERATION.fetch_add(1, Ordering::SeqCst) + 1
}

pub fn install(store: Arc<dyn CredentialStore>) {
    let _ = STORE.set(store);
}

struct PreparedScope {
    scope_id: String,
    key: Vec<u8>,
}

impl std::fmt::Debug for PreparedScope {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PreparedScope")
            .field("scope_id", &self.scope_id)
            .field("key", &"[REDACTED]")
            .finish()
    }
}

impl Drop for PreparedScope {
    fn drop(&mut self) {
        self.key.fill(0);
    }
}

async fn prepare_scope(
    scope_id: &str,
    legacy_tidb_key: Option<String>,
) -> Result<PreparedScope, CredentialError> {
    let reference = tidb_reference(scope_id)?;
    let store = STORE.get().ok_or(CredentialError::Unavailable)?;
    if let Some(mut legacy) = legacy_tidb_key {
        store
            .put(
                &reference,
                SecretKind::ProviderApiKey,
                SecretValue::new(legacy.as_bytes().to_vec()),
            )
            .await?;
        // Strings cannot be guaranteed to zero their capacity, but removing it
        // from SQLite and replacing the active cache happens in this operation.
        legacy.clear();
    }
    // The vault entry itself is the configured state: a missing entry
    // means no key was ever stored for this scope.
    let key = match store.get(&reference).await {
        Ok(value) => value.into_bytes(),
        Err(CredentialError::Missing) => Vec::new(),
        Err(error) => return Err(error),
    };
    Ok(PreparedScope {
        scope_id: scope_id.to_owned(),
        key,
    })
}

/// Publishes a prepared scope only if its generation is still the
/// newest claimed one. Returns whether the scope was published.
fn commit_prepared_scope(mut prepared: PreparedScope, generation: u64) -> bool {
    let mut active = ACTIVE_SETTINGS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if generation != claimed_generation() {
        return false;
    }
    let mut replaced_key = std::mem::replace(&mut active.key, std::mem::take(&mut prepared.key));
    replaced_key.fill(0);
    active.scope_id = std::mem::take(&mut prepared.scope_id);
    active.committed_generation = generation;
    true
}

pub async fn activate_scope(
    scope_id: &str,
    legacy_tidb_key: Option<String>,
) -> Result<(), CredentialError> {
    let generation = begin_scope_activation();
    activate_scope_fenced(generation, scope_id, legacy_tidb_key).await
}

/// Activates `scope_id` under a previously claimed `generation`,
/// unless a newer activation has been claimed meanwhile (in which
/// case this stale activation publishes nothing).
pub async fn activate_scope_fenced(
    generation: u64,
    scope_id: &str,
    legacy_tidb_key: Option<String>,
) -> Result<(), CredentialError> {
    if generation != claimed_generation() {
        return Ok(());
    }
    let prepared = prepare_scope(scope_id, legacy_tidb_key).await?;
    commit_prepared_scope(prepared, generation);
    Ok(())
}

/// Binds later credential updates and clears to `scope_id` without a
/// loaded key, for when activating that scope failed (e.g. its vault
/// entry could not be read). The cached key is cleared so the
/// outgoing profile's secret is never used — or overwritten — under
/// the new identity.
pub fn bind_scope_without_key(scope_id: &str) {
    let generation = begin_scope_activation();
    let _ = bind_scope_without_key_fenced(generation, scope_id);
}

/// Failure-handler form of [`bind_scope_without_key`] under the
/// activation's own generation: a stale failure must not publish
/// its scope over a newer activation either.
#[must_use]
pub fn bind_scope_without_key_fenced(generation: u64, scope_id: &str) -> bool {
    let mut active = ACTIVE_SETTINGS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if generation != claimed_generation() {
        return false;
    }
    let mut replaced_key = std::mem::take(&mut active.key);
    replaced_key.fill(0);
    scope_id.clone_into(&mut active.scope_id);
    active.committed_generation = generation;
    true
}

/// The scope credential updates may write to right now: the bound
/// scope only while no newer activation is still in flight. While a
/// rebind is pending the bound scope is the outgoing profile's, so
/// updates fail instead of landing on the previous profile.
fn current_scope_for_update() -> Result<String, CredentialError> {
    let active = ACTIVE_SETTINGS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if active.committed_generation != claimed_generation() {
        return Err(CredentialError::OperationFailed);
    }
    // The initial state (no activation ever committed) has an empty scope
    // with generation 0 == claimed 0; updates must not land on the orphan
    // `provider//theintrodb` entry before any scope is bound.
    if active.scope_id.is_empty() {
        return Err(CredentialError::OperationFailed);
    }
    Ok(active.scope_id.clone())
}

/// Refreshes the cached key after a credential update, unless the
/// bound scope changed while the update was in flight.
fn update_cached_key(scope_id: &str, mut value: Vec<u8>) {
    let mut active = ACTIVE_SETTINGS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if active.scope_id != scope_id || active.committed_generation != claimed_generation() {
        value.fill(0);
        return;
    }
    let mut replaced_key = std::mem::replace(&mut active.key, value);
    replaced_key.fill(0);
}

/// Deletes one scope's vault credential (used when its cloud profile
/// is deleted, so the deleted profile's provider key is not orphaned
/// in the OS vault forever). If the deleted scope is the currently
/// active one, its cached key is cleared too; other scopes are
/// untouched.
pub async fn delete_scope_credentials(scope_id: &str) -> Result<(), CredentialError> {
    let reference = tidb_reference(scope_id)?;
    let store = STORE.get().ok_or(CredentialError::Unavailable)?;
    store.delete(&reference).await?;
    let mut active = ACTIVE_SETTINGS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if active.scope_id == scope_id {
        active.key.fill(0);
        active.key.clear();
    }
    Ok(())
}

pub async fn set_tidb_api_key(value: &str) -> Result<(), CredentialError> {
    let scope_id = current_scope_for_update()?;
    let reference = tidb_reference(&scope_id)?;
    let store = STORE.get().ok_or(CredentialError::Unavailable)?;
    if value.trim().is_empty() {
        store.delete(&reference).await?;
        update_cached_key(&scope_id, Vec::new());
    } else {
        store
            .put(
                &reference,
                SecretKind::ProviderApiKey,
                SecretValue::new(value.as_bytes().to_vec()),
            )
            .await?;
        update_cached_key(&scope_id, value.as_bytes().to_vec());
    }
    Ok(())
}

pub fn tidb_api_key() -> String {
    String::from_utf8_lossy(
        &ACTIVE_SETTINGS
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .key,
    )
    .into_owned()
}

pub fn has_tidb_api_key() -> bool {
    !ACTIVE_SETTINGS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .key
        .is_empty()
}

fn tidb_reference(scope_id: &str) -> Result<CredentialRef, CredentialError> {
    if scope_id.trim().is_empty() {
        return Err(CredentialError::InvalidReference);
    }
    CredentialRef::new(format!("provider/{scope_id}/theintrodb"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_references_are_scope_scoped() {
        assert_ne!(
            tidb_reference("owner").expect("reference"),
            tidb_reference("kids").expect("reference")
        );
    }

    #[test]
    fn empty_or_whitespace_scope_has_no_tidb_reference() {
        // Before any scope activation the bound scope is empty; credential
        // updates must never land on the orphan `provider//theintrodb`
        // entry that the empty scope would otherwise construct.
        assert_eq!(tidb_reference(""), Err(CredentialError::InvalidReference));
        assert_eq!(
            tidb_reference("   "),
            Err(CredentialError::InvalidReference)
        );
        assert!(tidb_reference("default").is_ok());
        assert!(tidb_reference("5f3d2c1b-user").is_ok());
    }

    #[test]
    fn scope_ids_with_injection_characters_are_rejected() {
        assert_eq!(
            tidb_reference("owner\ninjected"),
            Err(CredentialError::InvalidReference)
        );
        assert_eq!(
            tidb_reference("owner?token=x"),
            Err(CredentialError::InvalidReference)
        );
    }

    #[test]
    fn stale_activation_cannot_publish_over_a_newer_scope() {
        let stale_generation = begin_scope_activation();
        let current_generation = begin_scope_activation();
        assert!(current_generation > stale_generation);

        assert!(commit_prepared_scope(
            PreparedScope {
                scope_id: "scope-new".to_owned(),
                key: b"new-key".to_vec(),
            },
            current_generation,
        ));
        assert!(
            !commit_prepared_scope(
                PreparedScope {
                    scope_id: "scope-old".to_owned(),
                    key: b"old-key".to_vec(),
                },
                stale_generation,
            ),
            "an older activation finishing later must not publish its scope or key"
        );
        assert_eq!(tidb_api_key(), "new-key");
        {
            let active = ACTIVE_SETTINGS
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            assert_eq!(active.scope_id, "scope-new");
        }

        assert!(
            !bind_scope_without_key_fenced(stale_generation, "scope-old"),
            "a stale failure handler must not publish its scope either"
        );
        assert!(bind_scope_without_key_fenced(
            current_generation,
            "scope-failed"
        ));
        assert_eq!(tidb_api_key(), "");
        let active = ACTIVE_SETTINGS
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(active.scope_id, "scope-failed");

        // A claimed-but-uncommitted newer activation blocks updates
        // aimed at the outgoing scope.
        let _pending_generation = begin_scope_activation();
        assert_eq!(
            current_scope_for_update(),
            Err(CredentialError::OperationFailed)
        );
    }
}
