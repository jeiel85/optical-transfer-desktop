#![forbid(unsafe_code)]

//! Cryptographic boundary for OTX/1.
//!
//! Primitives are integrated using approved RustCrypto dependencies.

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand::{CryptoRng, RngCore};
use sha2::Sha256;
pub use x25519_dalek::{PublicKey, StaticSecret};

/// Direction used for independent traffic keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDirection {
    AtoB,
    BtoA,
}

/// Errors returned by cryptographic operations.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum CryptoError {
    #[error("AEAD encryption/decryption failed")]
    AeadError,
    #[error("Invalid key size or shape")]
    InvalidKey,
}

/// Generates an ephemeral X25519 secret and public keypair.
pub fn generate_ephemeral_keypair<R: RngCore + CryptoRng>(
    rng: &mut R,
) -> (StaticSecret, PublicKey) {
    let secret = StaticSecret::random_from_rng(rng);
    let public = PublicKey::from(&secret);
    (secret, public)
}

/// Computes the X25519 shared Diffie-Hellman secret, rejecting all-zero shared secrets.
pub fn compute_shared_secret(
    my_secret: &StaticSecret,
    peer_public_bytes: &[u8; 32],
) -> Result<[u8; 32], CryptoError> {
    let peer_public = PublicKey::from(*peer_public_bytes);
    let shared = my_secret.diffie_hellman(&peer_public);
    let bytes = shared.to_bytes();

    // Spec: Reject all-zero shared secret (weak key protection)
    if bytes == [0u8; 32] {
        return Err(CryptoError::InvalidKey);
    }
    Ok(bytes)
}

/// A structured container for keys derived from the handshake transcript.
pub struct DerivedKeys {
    pub key_a_to_b: [u8; 32],
    pub key_b_to_a: [u8; 32],
    pub nonce_prefix_a_to_b: [u8; 4],
    pub nonce_prefix_b_to_a: [u8; 4],
    pub confirm_key: [u8; 32],
    pub resume_binding_key: [u8; 32],
}

/// Expands the Diffie-Hellman secret and transcript hash into operational keys using HKDF-SHA256.
pub fn derive_keys(shared_secret: &[u8; 32], transcript_hash: &[u8; 32]) -> DerivedKeys {
    let hk = Hkdf::<Sha256>::new(Some(transcript_hash), shared_secret);

    let mut okm = [0u8; 32 + 32 + 4 + 4 + 32 + 32];
    hk.expand(b"OTX/1 key schedule", &mut okm)
        .expect("HKDF expansion length check");

    let mut key_a_to_b = [0u8; 32];
    let mut key_b_to_a = [0u8; 32];
    let mut nonce_prefix_a_to_b = [0u8; 4];
    let mut nonce_prefix_b_to_a = [0u8; 4];
    let mut confirm_key = [0u8; 32];
    let mut resume_binding_key = [0u8; 32];

    let mut offset = 0;
    key_a_to_b.copy_from_slice(&okm[offset..offset + 32]);
    offset += 32;
    key_b_to_a.copy_from_slice(&okm[offset..offset + 32]);
    offset += 32;
    nonce_prefix_a_to_b.copy_from_slice(&okm[offset..offset + 4]);
    offset += 4;
    nonce_prefix_b_to_a.copy_from_slice(&okm[offset..offset + 4]);
    offset += 4;
    confirm_key.copy_from_slice(&okm[offset..offset + 32]);
    offset += 32;
    resume_binding_key.copy_from_slice(&okm[offset..offset + 32]);

    DerivedKeys {
        key_a_to_b,
        key_b_to_a,
        nonce_prefix_a_to_b,
        nonce_prefix_b_to_a,
        confirm_key,
        resume_binding_key,
    }
}

/// A per-stream restart-resume bearer credential derived from `resume_binding_key` (docs/03 §16.1).
///
/// It is not a file-encryption key and cannot decrypt prior traffic, but it is still a secret:
/// the wrapped bytes are zeroized on drop and excluded from `Debug` output so ordinary logging
/// (`{:?}`) cannot leak it. Compare instances only with [`ResumeCapability::ct_eq`].
#[derive(Clone, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct ResumeCapability([u8; 32]);

impl ResumeCapability {
    /// Wraps 32 raw bytes (for example, freshly retrieved from a `ResumeSecretStore`).
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Returns the wrapped bytes. Callers must not log or persist the result; it exists only to
    /// cross into wire encoding (`ResumeOfferPayload`) or storage adapters.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Constant-time equality, matching the docs/03 §16.2 requirement that the receiver "hashes
    /// the presented capability and compares it in constant time."
    #[must_use]
    pub fn ct_eq(&self, other: &Self) -> bool {
        constant_time_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for ResumeCapability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ResumeCapability")
            .field(&"REDACTED")
            .finish()
    }
}

/// Derives the per-stream resume capability (docs/03 §16.1).
///
/// `HMAC-SHA-256(resume_binding_key, "OTX/1 resume capability" || stream_uuid || manifest_hash)`.
/// The result is a bearer credential, not a file-encryption key. Callers must persist it only
/// through an OS-protected `ResumeSecretStore` adapter and must never write it into a journal.
///
/// # Panics
///
/// Never panics: HMAC-SHA-256 accepts a key of any length, so the fixed 32-byte
/// `resume_binding_key` is always accepted.
#[must_use]
pub fn derive_resume_capability(
    resume_binding_key: &[u8; 32],
    stream_uuid: &[u8; 16],
    manifest_hash: &[u8; 32],
) -> ResumeCapability {
    type HmacSha256 = Hmac<Sha256>;
    // HMAC-SHA-256 accepts a key of any length, so a fixed 32-byte key can never fail here.
    let mut mac = <HmacSha256 as Mac>::new_from_slice(resume_binding_key)
        .expect("HMAC accepts a 32-byte key");
    mac.update(b"OTX/1 resume capability");
    mac.update(stream_uuid);
    mac.update(manifest_hash);
    let result = mac.finalize().into_bytes();
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&result);
    ResumeCapability(bytes)
}

/// Computes `SHA-256(resume_capability)` for storage in a transfer journal.
///
/// The journal must never hold the raw capability; only this hash and (sender-side) an opaque
/// `ResumeSecretStore` reference (docs/03 §16.1, docs/06 §11).
#[must_use]
pub fn resume_capability_hash(capability: &ResumeCapability) -> [u8; 32] {
    use sha2::Digest;
    let mut hasher = Sha256::new();
    hasher.update(capability.as_bytes());
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Constant-time byte comparison for secret or authentication values (coding standard 14 §6).
/// Different-length inputs are unequal without a data-dependent branch on shared content.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    use subtle::ConstantTimeEq;
    a.len() == b.len() && a.ct_eq(b).into()
}

/// Computes the Short Authentication String (SAS) numeric value.
pub fn calculate_sas(confirm_key: &[u8; 32], transcript_hash: &[u8; 32]) -> u32 {
    type HmacSha256 = Hmac<Sha256>;
    let mut mac = <HmacSha256 as Mac>::new_from_slice(confirm_key).expect("HMAC static key size");
    mac.update(b"OTX/1 SAS");
    mac.update(transcript_hash);
    let result = mac.finalize();
    let code_bytes = result.into_bytes();

    let raw_val = u32::from_be_bytes([code_bytes[0], code_bytes[1], code_bytes[2], code_bytes[3]]);
    raw_val % 1_000_000
}

/// Encrypts frame payload using ChaCha20-Poly1305.
pub fn encrypt_frame_payload(
    key: &[u8; 32],
    nonce_prefix: &[u8; 4],
    sequence: u32,
    associated_data: &[u8; 48],
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = ChaCha20Poly1305::new(key.into());

    let mut nonce = [0u8; 12];
    nonce[0..4].copy_from_slice(nonce_prefix);
    nonce[4..12].copy_from_slice(&(sequence as u64).to_be_bytes());

    let payload = Payload {
        msg: plaintext,
        aad: associated_data,
    };

    cipher
        .encrypt(&nonce.into(), payload)
        .map_err(|_| CryptoError::AeadError)
}

/// Decrypts frame payload using ChaCha20-Poly1305.
pub fn decrypt_frame_payload(
    key: &[u8; 32],
    nonce_prefix: &[u8; 4],
    sequence: u32,
    associated_data: &[u8; 48],
    ciphertext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = ChaCha20Poly1305::new(key.into());

    let mut nonce = [0u8; 12];
    nonce[0..4].copy_from_slice(nonce_prefix);
    nonce[4..12].copy_from_slice(&(sequence as u64).to_be_bytes());

    let payload = Payload {
        msg: ciphertext,
        aad: associated_data,
    };

    cipher
        .decrypt(&nonce.into(), payload)
        .map_err(|_| CryptoError::AeadError)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand_chacha::ChaCha8Rng;

    #[test]
    fn test_ephemeral_dh_and_key_schedule_roundtrip() {
        let mut rng = ChaCha8Rng::seed_from_u64(999);

        // Generate Keypair A
        let (sec_a, pub_a) = generate_ephemeral_keypair(&mut rng);
        let pub_a_bytes = pub_a.to_bytes();

        // Generate Keypair B
        let (sec_b, pub_b) = generate_ephemeral_keypair(&mut rng);
        let pub_b_bytes = pub_b.to_bytes();

        // Compute shared secret
        let shared_a = compute_shared_secret(&sec_a, &pub_b_bytes).unwrap();
        let shared_b = compute_shared_secret(&sec_b, &pub_a_bytes).unwrap();
        assert_eq!(shared_a, shared_b);

        // Derive keys
        let transcript = [0x55u8; 32];
        let keys_a = derive_keys(&shared_a, &transcript);
        let keys_b = derive_keys(&shared_b, &transcript);
        assert_eq!(keys_a.key_a_to_b, keys_b.key_a_to_b);
        assert_eq!(keys_a.key_b_to_a, keys_b.key_b_to_a);
        assert_eq!(keys_a.confirm_key, keys_b.confirm_key);

        // Calculate SAS
        let sas_a = calculate_sas(&keys_a.confirm_key, &transcript);
        let sas_b = calculate_sas(&keys_b.confirm_key, &transcript);
        assert_eq!(sas_a, sas_b);
        assert!(sas_a < 1_000_000);

        // Encrypt and Decrypt Roundtrip
        let plaintext = b"Hello, secure OTX/1 channel!";
        let mut ad = [0u8; 48];
        ad[0..4].copy_from_slice(b"AD48");

        let ciphertext = encrypt_frame_payload(
            &keys_a.key_a_to_b,
            &keys_a.nonce_prefix_a_to_b,
            1,
            &ad,
            plaintext,
        )
        .unwrap();

        let decrypted = decrypt_frame_payload(
            &keys_b.key_a_to_b,
            &keys_b.nonce_prefix_a_to_b,
            1,
            &ad,
            &ciphertext,
        )
        .unwrap();

        assert_eq!(decrypted, plaintext);
    }

    #[test]
    fn test_resume_capability_deterministic() {
        let binding_key = [0x77u8; 32];
        let stream_uuid = [0x88u8; 16];
        let manifest_hash = [0x99u8; 32];

        let cap_1 = derive_resume_capability(&binding_key, &stream_uuid, &manifest_hash);
        let cap_2 = derive_resume_capability(&binding_key, &stream_uuid, &manifest_hash);
        assert!(cap_1.ct_eq(&cap_2));
        assert_eq!(
            resume_capability_hash(&cap_1),
            resume_capability_hash(&cap_2)
        );
    }

    #[test]
    fn test_resume_capability_differs_by_stream_and_manifest() {
        let binding_key = [0x77u8; 32];
        let base = derive_resume_capability(&binding_key, &[0x01; 16], &[0x02; 32]);

        let different_stream = derive_resume_capability(&binding_key, &[0x03; 16], &[0x02; 32]);
        assert!(!base.ct_eq(&different_stream));

        let different_manifest = derive_resume_capability(&binding_key, &[0x01; 16], &[0x04; 32]);
        assert!(!base.ct_eq(&different_manifest));

        let different_key = derive_resume_capability(&[0x05; 32], &[0x01; 16], &[0x02; 32]);
        assert!(!base.ct_eq(&different_key));
    }

    #[test]
    fn test_resume_capability_vector_001() {
        // Committed vector: HMAC-SHA-256(binding_key, "OTX/1 resume capability" || stream_uuid || manifest_hash).
        let binding_key = [0x11u8; 32];
        let stream_uuid = [0x22u8; 16];
        let manifest_hash = [0x33u8; 32];

        let capability = derive_resume_capability(&binding_key, &stream_uuid, &manifest_hash);
        let expected_hex = "cf1714415367c37dd00d39313b984228ae315b7ca0c32842fc23d3ef48bd5c53";
        let actual_hex = capability
            .as_bytes()
            .iter()
            .fold(String::new(), |mut acc, b| {
                use std::fmt::Write;
                let _ = write!(acc, "{b:02x}");
                acc
            });
        assert_eq!(actual_hex, expected_hex);
    }

    #[test]
    fn test_resume_capability_debug_redacts() {
        let capability = derive_resume_capability(&[0x01; 32], &[0x02; 16], &[0x03; 32]);
        assert_eq!(format!("{capability:?}"), "ResumeCapability(\"REDACTED\")");
    }

    #[test]
    fn test_constant_time_eq_basic() {
        assert!(constant_time_eq(b"abcdef", b"abcdef"));
        assert!(!constant_time_eq(b"abcdef", b"abcdeg"));
        assert!(!constant_time_eq(b"short", b"longer_value"));
        assert!(constant_time_eq(b"", b""));
    }
}
