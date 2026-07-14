//! Loads the independently generated vectors under `test-vectors/` and checks this crate's AEAD
//! sealing/opening against them byte-for-byte (`docs/09_TEST_STRATEGY.md` §7,
//! `test-vectors/README.md`).
//!
//! Completes the `aead`-stage half of `frame-vector-003-rejections.json` that
//! `otx-protocol/tests/vectors.rs` explicitly deferred to Goal 4: those mutations have their CRCs
//! repaired so only AEAD authentication can catch them, which requires this crate.

use otx_protocol::{FrameLimits, decode_frame};
use serde_json::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// `key_a_to_b`/`nonce_prefix_a_to_b` from `test-vectors/handshake-vector-001.json`, used to seal
/// every frame in `frame-vector-002-key-confirm.json`/`frame-vector-003-rejections.json`.
const KEY_A_TO_B_HEX: &str = "de49c65c935dba08a0d6b8b2e1b015a789e8bf7b6fafbf87ec5c9130d420b47d";
const NONCE_PREFIX_A_TO_B_HEX: &str = "266ac77d";

fn vector_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test-vectors")
        .join(name)
}

fn read_json(name: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(vector_path(name))?;
    Ok(serde_json::from_str(&text)?)
}

fn hex_decode(text: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    if !text.len().is_multiple_of(2) {
        return Err("odd-length hex string".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| {
            text.get(i..i + 2)
                .and_then(|byte| u8::from_str_radix(byte, 16).ok())
                .ok_or_else(|| "invalid hex".into())
        })
        .collect()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Result<&'a str, Box<dyn std::error::Error>> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string field {key}").into())
}

fn key_a_to_b() -> Result<[u8; 32], Box<dyn std::error::Error>> {
    Ok(hex_decode(KEY_A_TO_B_HEX)?
        .try_into()
        .map_err(|_| "wrong key length")?)
}

fn nonce_prefix_a_to_b() -> Result<[u8; 4], Box<dyn std::error::Error>> {
    Ok(hex_decode(NONCE_PREFIX_A_TO_B_HEX)?
        .try_into()
        .map_err(|_| "wrong nonce prefix length")?)
}

#[test]
fn key_confirm_vector_opens_and_decodes_end_to_end() -> TestResult {
    let bytes = std::fs::read(vector_path("key-confirm-a-to-b-frame.bin"))?;
    let parsed = decode_frame(&bytes, FrameLimits::hard_cap())?;
    assert_eq!(
        parsed.header.frame_type,
        otx_protocol::FrameType::KeyConfirm
    );

    let header_aad = bytes
        .get(0..48)
        .ok_or("frame shorter than the fixed header")?;
    let plaintext = otx_crypto::open(
        &key_a_to_b()?,
        nonce_prefix_a_to_b()?,
        parsed.header.sequence.0,
        header_aad,
        &parsed.payload,
    )?;

    let fields = otx_crypto::KeyConfirmFields::decode(&plaintext)?;
    assert_eq!(fields.sender_role, 0);
    assert_eq!(fields.confirmed_sas, 243_811);
    Ok(())
}

/// `aead`-stage mutations from `frame-vector-003-rejections.json`: CRCs are repaired so
/// structural/CRC checks pass, and only AEAD authentication can reject them.
#[test]
fn aead_stage_mutations_are_rejected_only_by_authentication() -> TestResult {
    let vector = read_json("frame-vector-003-rejections.json")?;
    let mutations = vector
        .get("mutations")
        .and_then(Value::as_array)
        .ok_or("missing mutations array")?;
    let key = key_a_to_b()?;
    let nonce_prefix = nonce_prefix_a_to_b()?;

    let mut checked = 0;
    for mutation in mutations {
        let stage = field_str(mutation, "expected_stage")?;
        if stage != "aead" {
            continue;
        }
        let name = field_str(mutation, "name")?;
        let bytes = hex_decode(field_str(mutation, "mutated_frame_hex")?)?;

        // The mutation's CRCs were repaired, so structural/CRC decoding must succeed here.
        let parsed = decode_frame(&bytes, FrameLimits::hard_cap()).map_err(|err| {
            format!("mutation {name}: expected structural decode to succeed, got {err}")
        })?;

        let header_aad = bytes
            .get(0..48)
            .ok_or("frame shorter than the fixed header")?;
        let result = otx_crypto::open(
            &key,
            nonce_prefix,
            parsed.header.sequence.0,
            header_aad,
            &parsed.payload,
        );
        assert!(
            matches!(result, Err(otx_crypto::ChannelError::AuthenticationFailed)),
            "mutation {name}: expected AEAD authentication to fail, got {result:?}"
        );
        checked += 1;
    }
    assert!(
        checked >= 3,
        "expected at least the three committed aead-stage mutations (aad/ciphertext/tag), found {checked}"
    );
    Ok(())
}
