//! Per-stream restart-resume credential storage (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §11,
//! `docs/05_SECURITY_THREAT_MODEL.md` §9.1, `docs/03_PROTOCOL_SPECIFICATION.md` §16.1).

use hmac::{Hmac, KeyInit, Mac};
use otx_protocol::StreamUuid;
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

use crate::error::StorageError;

type HmacSha256 = Hmac<Sha256>;

/// A raw 32-byte per-stream resume capability.
///
/// A bearer credential, not a file-encryption key: it cannot decrypt recorded frames or files and
/// only proves continuity of a prior sender journal (`docs/05` §9.1). Bytes are zeroized on drop
/// and `Debug` never prints them.
pub struct ResumeCapability([u8; 32]);

impl ResumeCapability {
    /// Wraps a raw 32-byte capability value.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Borrows the raw capability bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// `SHA-256(resume_capability)`, the only form of this value a journal may persist
    /// (`docs/06` §10).
    #[must_use]
    pub fn sha256_hash(&self) -> [u8; 32] {
        Sha256::digest(self.0).into()
    }
}

impl Drop for ResumeCapability {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl core::fmt::Debug for ResumeCapability {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("ResumeCapability")
            .field(&"<redacted>")
            .finish()
    }
}

/// An opaque reference to a [`ResumeCapability`] held by a [`ResumeSecretStore`].
///
/// Bounded to match `resumeSecretRef.maxLength` in `schemas/resume-journal.schema.json`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SecretRef(pub String);

/// Platform-protected storage for sender-side resume capabilities (`docs/02_SYSTEM_ARCHITECTURE.md`
/// §2.9).
///
/// Missing or unreadable credentials fail closed: implementations return an error from `get`
/// rather than a default or empty capability.
#[async_trait::async_trait]
pub trait ResumeSecretStore: Send + Sync {
    /// Protects `capability` and returns an opaque reference safe to store in a journal's
    /// `resume_secret_ref` field.
    async fn put(&self, capability: &ResumeCapability) -> Result<SecretRef, StorageError>;
    /// Recovers the capability previously stored as `reference`.
    async fn get(&self, reference: &SecretRef) -> Result<ResumeCapability, StorageError>;
    /// Invalidates `reference`. A completed, cancelled, or user-cleaned-up stream must call this
    /// (`docs/03` §16.3).
    async fn delete(&self, reference: &SecretRef) -> Result<(), StorageError>;
}

/// Derives the per-stream resume capability (`docs/03` §16.1):
///
/// ```text
/// resume_capability = HMAC-SHA-256(
///     resume_binding_key,
///     "OTX/1 resume capability" || stream_uuid || manifest_hash
/// )
/// ```
///
/// # Errors
///
/// Returns [`StorageError::JournalInvalid`] only if HMAC-SHA-256 rejects the key length; a
/// 32-byte key is always accepted.
pub fn derive_resume_capability(
    resume_binding_key: &[u8; 32],
    stream_uuid: StreamUuid,
    manifest_hash: [u8; 32],
) -> Result<ResumeCapability, StorageError> {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(resume_binding_key).map_err(|_| {
        StorageError::JournalInvalid {
            reason: "resume binding key has an invalid length",
        }
    })?;
    mac.update(b"OTX/1 resume capability");
    mac.update(stream_uuid.0.as_bytes());
    mac.update(&manifest_hash);
    let tag: [u8; 32] = mac.finalize().into_bytes().into();
    Ok(ResumeCapability(tag))
}

/// Hex-encodes `bytes`. Used only to make an opaque byte blob safe to embed in a CBOR text string
/// (`resume_secret_ref`); not a cryptographic transform.
fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Inverse of [`hex_encode`].
fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(windows)]
pub use windows_dpapi::DpapiSecretStore;

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "docs/14 §2.1: the one audited native-code module wrapping Windows DPAPI"
)]
mod windows_dpapi {
    use windows::Win32::Foundation::HLOCAL;
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use windows::core::PCWSTR;
    use zeroize::Zeroize;

    use super::{ResumeCapability, ResumeSecretStore, SecretRef, hex_decode, hex_encode};
    use crate::error::StorageError;

    /// Current-user DPAPI-backed [`ResumeSecretStore`].
    ///
    /// DPAPI has no server-side lookup table: `put` returns the DPAPI-encrypted blob itself
    /// (hex-encoded), which the caller persists as the journal's `resume_secret_ref`. `delete` is
    /// therefore a no-op here — deleting the caller's own journal field is what removes the
    /// credential.
    ///
    /// # Safety invariants upheld by this module
    ///
    /// - `CryptProtectData`/`CryptUnprotectData` are called with a valid input blob whose
    ///   `cbData` exactly matches the live buffer `pbData` points at, and a zeroed output blob
    ///   slot that is only read after the call reports success.
    /// - Every `pbData` buffer DPAPI allocates (via `LocalAlloc` internally) is copied into a
    ///   Rust-owned `Vec` and then freed with exactly one `LocalFree` call.
    /// - `CRYPTPROTECT_UI_FORBIDDEN` is always set, so DPAPI can never block on a UI prompt.
    /// - Decrypted plaintext bytes are zeroized as soon as they are copied into the caller-owned
    ///   [`ResumeCapability`].
    #[derive(Debug, Default)]
    pub struct DpapiSecretStore;

    impl DpapiSecretStore {
        /// Creates a new current-user DPAPI-backed secret store.
        #[must_use]
        pub const fn new() -> Self {
            Self
        }
    }

    #[async_trait::async_trait]
    impl ResumeSecretStore for DpapiSecretStore {
        async fn put(&self, capability: &ResumeCapability) -> Result<SecretRef, StorageError> {
            let protected = protect(capability.as_bytes())?;
            Ok(SecretRef(hex_encode(&protected)))
        }

        async fn get(&self, reference: &SecretRef) -> Result<ResumeCapability, StorageError> {
            let protected = hex_decode(&reference.0).ok_or(StorageError::SecretNotFound)?;
            let mut plaintext = unprotect(&protected)?;
            if plaintext.len() != 32 {
                plaintext.zeroize();
                return Err(StorageError::SecretStore(
                    "decrypted capability has the wrong length".to_owned(),
                ));
            }
            let mut bytes = [0u8; 32];
            bytes.copy_from_slice(&plaintext);
            plaintext.zeroize();
            Ok(ResumeCapability::from_bytes(bytes))
        }

        async fn delete(&self, _reference: &SecretRef) -> Result<(), StorageError> {
            Ok(())
        }
    }

    fn protect(plaintext: &[u8]) -> Result<Vec<u8>, StorageError> {
        let len = u32::try_from(plaintext.len())
            .map_err(|_| StorageError::SecretStore("capability too large for DPAPI".to_owned()))?;
        let input = CRYPT_INTEGER_BLOB {
            cbData: len,
            pbData: plaintext.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` points at `plaintext`, which outlives this call and whose length
        // exactly matches `cbData`; DPAPI treats the input blob as read-only despite the `*mut`
        // field type. `output` starts zeroed and is only inspected below after a success result.
        unsafe {
            CryptProtectData(
                &raw const input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &raw mut output,
            )
        }
        .map_err(|err| StorageError::SecretStore(format!("CryptProtectData failed: {err}")))?;

        Ok(copy_and_free(output))
    }

    fn unprotect(ciphertext: &[u8]) -> Result<Vec<u8>, StorageError> {
        let len = u32::try_from(ciphertext.len()).map_err(|_| {
            StorageError::SecretStore("stored capability reference is too large".to_owned())
        })?;
        let input = CRYPT_INTEGER_BLOB {
            cbData: len,
            pbData: ciphertext.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: same argument as `protect`; `CryptUnprotectData` treats the input blob as
        // read-only and only writes `output` on success.
        unsafe {
            CryptUnprotectData(
                &raw const input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &raw mut output,
            )
        }
        .map_err(|err| StorageError::SecretStore(format!("CryptUnprotectData failed: {err}")))?;

        Ok(copy_and_free(output))
    }

    /// Copies a DPAPI output blob into an owned `Vec<u8>` and frees the OS allocation exactly
    /// once. Only called with a blob just produced by a successful `CryptProtectData`/
    /// `CryptUnprotectData` call above.
    fn copy_and_free(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if blob.pbData.is_null() {
            return Vec::new();
        }
        let len = blob.cbData as usize;
        // SAFETY: `blob` was just populated by a successful DPAPI call, which guarantees
        // `pbData` is valid for `cbData` bytes.
        let copied = unsafe { std::slice::from_raw_parts(blob.pbData, len) }.to_vec();
        // SAFETY: `blob.pbData` is the single `LocalAlloc`-style allocation DPAPI returned for
        // this call; this is the only `LocalFree` for it.
        unsafe {
            let _ = windows::Win32::Foundation::LocalFree(Some(HLOCAL(blob.pbData.cast())));
        }
        copied
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "panicking on an unexpected index is the correct test-failure behavior"
)]
mod tests {
    use super::{derive_resume_capability, hex_decode, hex_encode};
    use otx_protocol::StreamUuid;

    #[test]
    fn hex_round_trips() {
        let bytes = [0u8, 1, 254, 255, 16, 200];
        let encoded = hex_encode(&bytes);
        assert_eq!(hex_decode(&encoded).as_deref(), Some(bytes.as_slice()));
    }

    #[test]
    fn hex_decode_rejects_odd_length_and_non_hex() {
        assert_eq!(hex_decode("abc"), None);
        assert_eq!(hex_decode("zz"), None);
    }

    #[test]
    fn derive_resume_capability_is_deterministic_and_key_dependent()
    -> Result<(), Box<dyn std::error::Error>> {
        let stream = StreamUuid::new_random();
        let manifest_hash = [9u8; 32];
        let key_a = [1u8; 32];
        let key_b = [2u8; 32];

        let cap_a1 = derive_resume_capability(&key_a, stream, manifest_hash)?;
        let cap_a2 = derive_resume_capability(&key_a, stream, manifest_hash)?;
        let cap_b = derive_resume_capability(&key_b, stream, manifest_hash)?;

        assert_eq!(cap_a1.sha256_hash(), cap_a2.sha256_hash());
        assert_ne!(cap_a1.sha256_hash(), cap_b.sha256_hash());
        Ok(())
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn dpapi_store_round_trips_a_capability() -> Result<(), Box<dyn std::error::Error>> {
        use super::{DpapiSecretStore, ResumeCapability, ResumeSecretStore};

        let store = DpapiSecretStore::new();
        let original = ResumeCapability::from_bytes([42u8; 32]);
        let reference = store.put(&original).await?;

        let recovered = store.get(&reference).await?;
        assert_eq!(recovered.as_bytes(), original.as_bytes());

        store.delete(&reference).await?;
        Ok(())
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn dpapi_store_rejects_corrupted_reference() -> Result<(), Box<dyn std::error::Error>> {
        use super::{DpapiSecretStore, ResumeCapability, ResumeSecretStore};

        let store = DpapiSecretStore::new();
        let mut reference = store.put(&ResumeCapability::from_bytes([7u8; 32])).await?;
        // Flip one hex-encoded byte inside the DPAPI ciphertext (not merely append trailing
        // bytes, which DPAPI's own internal framing can tolerate and still successfully decrypt).
        let mid = reference.0.len() / 2;
        let flipped = match reference.0.as_bytes()[mid] {
            b'0' => b'1',
            _ => b'0',
        };
        // Hex digits are all single-byte ASCII, so byte-index surgery stays on char boundaries.
        let mut bytes = reference.0.into_bytes();
        bytes[mid] = flipped;
        reference.0 = String::from_utf8(bytes)?;

        let result = store.get(&reference).await;
        assert!(result.is_err());
        Ok(())
    }
}
