//! X25519 ephemeral key agreement (`docs/03_PROTOCOL_SPECIFICATION.md` §7.4).

use x25519_dalek::{PublicKey, StaticSecret};

/// Errors from key agreement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DhError {
    /// The computed shared secret was the identity point (non-contributory), which `docs/03`
    /// §7.4 requires rejecting outright: "All-zero shared secrets MUST be rejected."
    #[error("X25519 shared secret was non-contributory (all-zero)")]
    NonContributory,
}

/// An ephemeral X25519 key pair for one handshake attempt.
///
/// Named for the wire type `x25519_dalek::StaticSecret` needed for deterministic construction
/// from fixed test-vector bytes (`docs/03` §7.4 calls this key "ephemeral" at the protocol level:
/// generated fresh per session and used for exactly one [`EphemeralKeyPair::diffie_hellman`]
/// call). `Debug` never prints the private scalar.
pub struct EphemeralKeyPair {
    private: StaticSecret,
    public: [u8; 32],
}

impl EphemeralKeyPair {
    /// Generates a new key pair from OS randomness.
    #[must_use]
    pub fn generate() -> Self {
        let mut private_bytes = [0u8; 32];
        rand::fill(&mut private_bytes);
        Self::from_private_bytes(private_bytes)
    }

    /// Constructs a key pair from a fixed 32-byte private scalar. Used to reproduce deterministic
    /// test vectors (`test-vectors/handshake-vector-001.json`); production code should prefer
    /// [`Self::generate`].
    #[must_use]
    pub fn from_private_bytes(private_bytes: [u8; 32]) -> Self {
        let private = StaticSecret::from(private_bytes);
        let public = PublicKey::from(&private).to_bytes();
        Self { private, public }
    }

    /// This key pair's public key, safe to place in a HELLO payload.
    #[must_use]
    pub const fn public_bytes(&self) -> [u8; 32] {
        self.public
    }

    /// Performs X25519 with `peer_public_bytes`, rejecting a non-contributory (all-zero) result.
    ///
    /// # Errors
    /// Returns [`DhError::NonContributory`] if the shared secret is the identity point.
    #[must_use = "the shared secret must be consumed by the key schedule, not discarded"]
    pub fn diffie_hellman(&self, peer_public_bytes: [u8; 32]) -> Result<[u8; 32], DhError> {
        let peer_public = PublicKey::from(peer_public_bytes);
        let shared = self.private.diffie_hellman(&peer_public);
        if !shared.was_contributory() {
            return Err(DhError::NonContributory);
        }
        Ok(shared.to_bytes())
    }
}

impl core::fmt::Debug for EphemeralKeyPair {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("EphemeralKeyPair")
            .field("private", &"<redacted>")
            .field("public", &self.public)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::{DhError, EphemeralKeyPair};

    /// `test-vectors/handshake-vector-001.json`: `private_a`/`private_b` X25519 with each other's
    /// public keys must reproduce the committed `x25519_shared_secret_hex`, and both directions
    /// must agree.
    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn matches_the_committed_handshake_vector() {
        let mut private_a = [0u8; 32];
        for (i, byte) in private_a.iter_mut().enumerate() {
            *byte = u8::try_from(i + 1).expect("fits in u8");
        }
        let mut private_b = [0u8; 32];
        for (i, byte) in private_b.iter_mut().enumerate() {
            *byte = u8::try_from(i + 33).expect("fits in u8");
        }

        let alice = EphemeralKeyPair::from_private_bytes(private_a);
        let bob = EphemeralKeyPair::from_private_bytes(private_b);

        assert_eq!(
            hex_encode(&alice.public_bytes()),
            "07a37cbc142093c8b755dc1b10e86cb426374ad16aa853ed0bdfc0b2b86d1c7c"
        );
        assert_eq!(
            hex_encode(&bob.public_bytes()),
            "5869aff450549732cbaaed5e5df9b30a6da31cb0e5742bad5ad4a1a768f1a67b"
        );

        let shared_a = alice
            .diffie_hellman(bob.public_bytes())
            .expect("contributory");
        let shared_b = bob
            .diffie_hellman(alice.public_bytes())
            .expect("contributory");
        assert_eq!(shared_a, shared_b);
        assert_eq!(
            hex_encode(&shared_a),
            "a84dc7c3c8f058b1b2dc4cd1e9b5dc0a7987f88b6a9564cde3391fc421159e77"
        );
    }

    #[test]
    fn identity_public_key_is_rejected_as_non_contributory() {
        let alice = EphemeralKeyPair::from_private_bytes([7u8; 32]);
        let result = alice.diffie_hellman([0u8; 32]);
        assert_eq!(result, Err(DhError::NonContributory));
    }

    fn hex_encode(bytes: &[u8]) -> String {
        use core::fmt::Write as _;
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(out, "{byte:02x}");
        }
        out
    }
}
