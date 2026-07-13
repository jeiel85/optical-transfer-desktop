//! Deterministic, cross-platform `ResumeSecretStore` test double.

use std::collections::HashMap;
use std::sync::Mutex;

use otx_storage::{ResumeCapability, ResumeSecretStore, SecretRef, StorageError};
use uuid::Uuid;

/// In-memory stand-in for the Windows-only DPAPI-backed `ResumeSecretStore`.
///
/// `docs/08_IMPLEMENTATION_GOALS.md` Goal 0 runs CI on both Windows and Linux; this lets resume
/// tests exercise the full `FileReceiver`/journal/reconcile flow on either platform. It is not
/// OS-protected and must never be used outside tests.
#[derive(Debug, Default)]
pub struct InMemorySecretStore {
    entries: Mutex<HashMap<String, [u8; 32]>>,
}

impl InMemorySecretStore {
    /// Creates a new, empty in-memory secret store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait::async_trait]
impl ResumeSecretStore for InMemorySecretStore {
    async fn put(&self, capability: &ResumeCapability) -> Result<SecretRef, StorageError> {
        let reference = SecretRef(Uuid::new_v4().to_string());
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(reference.0.clone(), *capability.as_bytes());
        Ok(reference)
    }

    async fn get(&self, reference: &SecretRef) -> Result<ResumeCapability, StorageError> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        entries
            .get(&reference.0)
            .map(|bytes| ResumeCapability::from_bytes(*bytes))
            .ok_or(StorageError::SecretNotFound)
    }

    async fn delete(&self, reference: &SecretRef) -> Result<(), StorageError> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&reference.0);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::InMemorySecretStore;
    use otx_storage::{ResumeCapability, ResumeSecretStore};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[tokio::test]
    async fn round_trips_and_forgets_after_delete() -> TestResult {
        let store = InMemorySecretStore::new();
        let reference = store.put(&ResumeCapability::from_bytes([3u8; 32])).await?;

        let recovered = store.get(&reference).await?;
        assert_eq!(recovered.as_bytes(), &[3u8; 32]);

        store.delete(&reference).await?;
        assert!(store.get(&reference).await.is_err());
        Ok(())
    }
}
