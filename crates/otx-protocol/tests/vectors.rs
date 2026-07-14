//! Loads the independently generated vectors under `test-vectors/` and checks this crate's frame
//! codec against them byte-for-byte (`docs/09_TEST_STRATEGY.md` §7, `test-vectors/README.md`).
//!
//! These vectors are produced by `test-vectors/generate_vectors.py`, a Python script deliberately
//! independent of this Rust implementation, "so that an implementation cannot accidentally
//! validate itself with the same bug."

use otx_protocol::{FrameError, FrameLimits, HelloPayload, decode_frame, encode_frame};
use serde_json::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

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

#[test]
fn hello_frame_vector_round_trips_byte_for_byte() -> TestResult {
    let vector = read_json("frame-vector-001-hello.json")?;
    let frame_hex = field_str(&vector, "frame_hex")?;
    let payload_hex = field_str(&vector, "payload_hex")?;
    let expected_frame = hex_decode(frame_hex)?;
    let expected_payload = hex_decode(payload_hex)?;

    let parsed = decode_frame(&expected_frame, FrameLimits::hard_cap())?;
    assert_eq!(parsed.header.frame_type, otx_protocol::FrameType::Hello);
    assert_eq!(parsed.header.sequence.0, 0);
    assert_eq!(parsed.header.stream_id, 0);
    assert_eq!(parsed.payload, expected_payload);

    let hello = HelloPayload::decode(&parsed.payload)?;
    assert_eq!(hello.device_label.as_deref(), Some("Vector A"));
    assert_eq!(hello.max_frame_bytes, 512);
    assert_eq!(hello.supported_profiles, vec![0x0101, 0x0102]);

    // Round trip: re-encoding the decoded HELLO payload must reproduce the exact vector bytes.
    let re_encoded_payload = hello.encode()?;
    assert_eq!(re_encoded_payload, expected_payload);

    // Round trip: re-encoding the whole frame must reproduce the exact committed vector.
    let outbound = otx_protocol::OutboundFrame {
        frame_type: parsed.header.frame_type,
        flags: parsed.header.flags,
        session_id: parsed.header.session_id,
        stream_id: parsed.header.stream_id,
        sequence: parsed.header.sequence,
        ack_sequence: parsed.header.ack_sequence,
        payload: re_encoded_payload,
    };
    let re_encoded_frame = encode_frame(&outbound, FrameLimits::hard_cap())?;
    assert_eq!(re_encoded_frame, expected_frame);

    Ok(())
}

#[test]
fn every_committed_binary_frame_decodes_structurally() -> TestResult {
    for binary_name in [
        "hello-a-frame.bin",
        "keepalive-a-to-b-frame.bin",
        "key-confirm-a-to-b-frame.bin",
        "ack-a-to-b-frame.bin",
        "data-a-to-b-frame.bin",
    ] {
        let bytes = std::fs::read(vector_path(binary_name))?;
        let parsed = decode_frame(&bytes, FrameLimits::hard_cap())
            .map_err(|err| format!("{binary_name} failed to decode: {err}"))?;
        assert_eq!(parsed.integrity, otx_protocol::IntegrityStatus::CrcValid);
    }
    Ok(())
}

/// Structural/CRC-stage mutation rejections from `frame-vector-003-rejections.json`.
///
/// `aead`-stage mutations (CRC-repaired so only AEAD authentication can catch them) are skipped
/// here: this crate does not perform AEAD authentication (`docs/15_API_CONTRACTS.md` §3), and
/// those mutations are exactly the ones structural/CRC checks alone must NOT reject. They are
/// exercised in `otx-crypto/tests/vectors.rs` (Goal 4), which authenticates them and confirms
/// AEAD is what rejects each one.
#[test]
fn one_bit_mutations_are_rejected_at_the_expected_structural_stage() -> TestResult {
    let vector = read_json("frame-vector-003-rejections.json")?;
    let mutations = vector
        .get("mutations")
        .and_then(Value::as_array)
        .ok_or("missing mutations array")?;

    let mut checked = 0;
    for mutation in mutations {
        let stage = field_str(mutation, "expected_stage")?;
        if stage == "aead" {
            continue;
        }
        let name = field_str(mutation, "name")?;
        let bytes = hex_decode(field_str(mutation, "mutated_frame_hex")?)?;
        let result = decode_frame(&bytes, FrameLimits::hard_cap());
        match stage {
            "structure" => {
                assert!(
                    matches!(
                        result,
                        Err(FrameError::BadMagic | FrameError::InvalidFrameType(_))
                    ),
                    "mutation {name}: expected a structural rejection, got {result:?}"
                );
            }
            "header-crc" => {
                assert!(
                    matches!(result, Err(FrameError::HeaderCrcMismatch)),
                    "mutation {name}: expected HeaderCrcMismatch, got {result:?}"
                );
            }
            "frame-crc" => {
                assert!(
                    matches!(result, Err(FrameError::FrameCrcMismatch)),
                    "mutation {name}: expected FrameCrcMismatch, got {result:?}"
                );
            }
            other => return Err(format!("unhandled expected_stage {other}").into()),
        }
        checked += 1;
    }
    assert!(
        checked > 0,
        "expected at least one non-aead mutation to check"
    );
    Ok(())
}
