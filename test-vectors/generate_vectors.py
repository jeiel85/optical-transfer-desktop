#!/usr/bin/env python3
"""Generate deterministic OTX/1 design vectors.

This script is independent of the Rust implementation. It requires the Python ``cryptography``
package only for X25519, HKDF, and ChaCha20-Poly1305. All CBOR maps use RFC 8949 deterministic
ordering and the numeric registries defined in ``docs/19_PAYLOAD_SCHEMAS.md``.
"""

from __future__ import annotations

import hashlib
import hmac
import json
import struct
import zlib
from pathlib import Path
from typing import Any

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
from cryptography.hazmat.primitives.kdf.hkdf import HKDF

ROOT = Path(__file__).resolve().parent


# --- Minimal deterministic CBOR encoder for vector generation -----------------

def cbor_uint(value: int) -> bytes:
    if value < 0:
        raise ValueError("unsigned integer cannot be negative")
    if value < 24:
        return bytes([value])
    if value <= 0xFF:
        return b"\x18" + bytes([value])
    if value <= 0xFFFF:
        return b"\x19" + struct.pack(">H", value)
    if value <= 0xFFFFFFFF:
        return b"\x1a" + struct.pack(">I", value)
    return b"\x1b" + struct.pack(">Q", value)


def cbor_len(major: int, length: int) -> bytes:
    initial = major << 5
    if length < 24:
        return bytes([initial | length])
    if length <= 0xFF:
        return bytes([initial | 24, length])
    if length <= 0xFFFF:
        return bytes([initial | 25]) + struct.pack(">H", length)
    if length <= 0xFFFFFFFF:
        return bytes([initial | 26]) + struct.pack(">I", length)
    return bytes([initial | 27]) + struct.pack(">Q", length)


def cbor(value: Any) -> bytes:
    if isinstance(value, bool):
        return b"\xf5" if value else b"\xf4"
    if isinstance(value, int):
        if value >= 0:
            return cbor_uint(value)
        # CBOR negative integer N is encoded as -1-N.
        encoded = cbor_uint(-1 - value)
        return bytes([(encoded[0] & 0x1F) | 0x20]) + encoded[1:]
    if isinstance(value, bytes):
        return cbor_len(2, len(value)) + value
    if isinstance(value, str):
        raw = value.encode("utf-8")
        return cbor_len(3, len(raw)) + raw
    if isinstance(value, list):
        return cbor_len(4, len(value)) + b"".join(cbor(item) for item in value)
    if isinstance(value, dict):
        encoded = [(cbor(key), cbor(item)) for key, item in value.items()]
        # RFC 8949 deterministic order: encoded-key length, then bytewise lexical order.
        encoded.sort(key=lambda pair: (len(pair[0]), pair[0]))
        return cbor_len(5, len(encoded)) + b"".join(k + v for k, v in encoded)
    raise TypeError(type(value))


# --- OTX/1 frame helpers -------------------------------------------------------

def crc32(data: bytes) -> int:
    return zlib.crc32(data) & 0xFFFFFFFF


def make_header(
    *,
    frame_type: int,
    flags: int,
    session_id: bytes,
    stream_id: int,
    sequence: int,
    ack_sequence: int,
    payload_len: int,
) -> bytes:
    if len(session_id) != 16:
        raise ValueError("session_id must be 16 bytes")
    if not 0 <= sequence <= 0xFFFFFFFF:
        raise ValueError("sequence must fit u32")
    prefix = b"".join(
        [
            b"OTX1",
            bytes([1, 0, frame_type, flags]),
            session_id,
            struct.pack(">I", stream_id),
            struct.pack(">I", sequence),
            struct.pack(">I", ack_sequence),
            struct.pack(">H", payload_len),
            struct.pack(">H", 48),
            struct.pack(">I", 0),
        ]
    )
    assert len(prefix) == 44
    return prefix + struct.pack(">I", crc32(prefix))


def make_frame(header: bytes, payload: bytes) -> bytes:
    body = header + payload
    return body + struct.pack(">I", crc32(body))


def seal_frame(
    *,
    frame_type: int,
    flags: int,
    session_id: bytes,
    stream_id: int,
    sequence: int,
    ack_sequence: int,
    plaintext: bytes,
    key: bytes,
    nonce_prefix: bytes,
) -> tuple[bytes, bytes, bytes, bytes]:
    """Return ``(header, nonce, ciphertext_and_tag, frame)``."""
    payload_len = len(plaintext) + 16
    header = make_header(
        frame_type=frame_type,
        flags=flags | 0x01,
        session_id=session_id,
        stream_id=stream_id,
        sequence=sequence,
        ack_sequence=ack_sequence,
        payload_len=payload_len,
    )
    # OTX/1 nonce: 4-byte direction prefix || zero-extended sequence as BE u64.
    nonce = nonce_prefix + struct.pack(">Q", sequence)
    sealed = ChaCha20Poly1305(key).encrypt(nonce, plaintext, header)
    frame = make_frame(header, sealed)
    return header, nonce, sealed, frame


def raw_public(private: X25519PrivateKey) -> bytes:
    return private.public_key().public_bytes(
        encoding=serialization.Encoding.Raw,
        format=serialization.PublicFormat.Raw,
    )


def write_json(name: str, value: Any) -> None:
    (ROOT / name).write_text(json.dumps(value, indent=2, sort_keys=True) + "\n")


def write_frame_vector(
    *,
    json_name: str,
    binary_name: str,
    description: str,
    frame_type: str,
    header: bytes,
    payload: bytes,
    frame: bytes,
    plaintext: bytes | None = None,
    nonce: bytes | None = None,
) -> None:
    (ROOT / binary_name).write_bytes(frame)
    record: dict[str, Any] = {
        "binary_file": binary_name,
        "description": description,
        "frame_type": frame_type,
        "header_hex": header.hex(),
        "payload_hex": payload.hex(),
        "frame_hex": frame.hex(),
        "header_crc32_hex": f"{int.from_bytes(header[44:48], 'big'):08x}",
        "frame_crc32_hex": f"{int.from_bytes(frame[-4:], 'big'):08x}",
        "sequence": int.from_bytes(header[28:32], "big"),
        "stream_id": int.from_bytes(header[24:28], "big"),
        "total_bytes": len(frame),
    }
    if plaintext is not None:
        record["plaintext_hex"] = plaintext.hex()
        record["ciphertext_and_tag_hex"] = payload.hex()
        record["aad_header_hex"] = header.hex()
    if nonce is not None:
        record["nonce_hex"] = nonce.hex()
    write_json(json_name, record)


def main() -> None:
    private_a_bytes = bytes(range(1, 33))
    private_b_bytes = bytes(range(33, 65))
    private_a = X25519PrivateKey.from_private_bytes(private_a_bytes)
    private_b = X25519PrivateKey.from_private_bytes(private_b_bytes)
    public_a = raw_public(private_a)
    public_b = raw_public(private_b)

    # Profile registry: 0x0101=QR_SAFE, 0x0102=QR_BALANCED.
    hello_a = cbor(
        {
            1: bytes(range(0x00, 0x10)),
            2: public_a,
            3: [[1, 0]],
            4: [0x0101, 0x0102],
            5: [0, 1],
            6: [0, 1],
            7: 512,
            8: "Vector A",
            9: bytes(range(0xA0, 0xB0)),
            10: 0,
        }
    )
    hello_b = cbor(
        {
            1: bytes(range(0x10, 0x20)),
            2: public_b,
            3: [[1, 0]],
            4: [0x0101, 0x0102],
            5: [0, 1],
            6: [0, 1],
            7: 512,
            8: "Vector B",
            9: bytes(range(0xB0, 0xC0)),
            10: 0,
        }
    )

    # The endpoint nonce tuple places A before B. See docs/03 and docs/19.
    session_id = hashlib.sha256(b"OTX/1 session" + hello_a + hello_b).digest()[:16]
    negotiated = cbor(
        {
            1: [1, 0],       # protocol version
            2: 0x0101,       # QR_SAFE
            3: 1,            # zstd compression
            4: 1,            # RaptorQ FEC
            5: 512,          # max wire payload
            6: 0,            # capability flags
        }
    )
    transcript_hash = hashlib.sha256(
        b"OTX/1 transcript" + hello_a + hello_b + negotiated
    ).digest()

    shared_a = private_a.exchange(private_b.public_key())
    shared_b = private_b.exchange(private_a.public_key())
    assert shared_a == shared_b

    key_material = HKDF(
        algorithm=hashes.SHA256(),
        length=136,
        salt=transcript_hash,
        info=b"OTX/1 key schedule",
    ).derive(shared_a)
    key_a_to_b = key_material[0:32]
    key_b_to_a = key_material[32:64]
    prefix_a_to_b = key_material[64:68]
    prefix_b_to_a = key_material[68:72]
    confirm_key = key_material[72:104]
    resume_binding_key = key_material[104:136]
    sas_raw = hmac.new(
        confirm_key, b"OTX/1 SAS" + transcript_hash, hashlib.sha256
    ).digest()[:4]
    sas = int.from_bytes(sas_raw, "big") % 1_000_000

    hello_header = make_header(
        frame_type=0x01,
        flags=0,
        session_id=b"\x00" * 16,
        stream_id=0,
        sequence=0,
        ack_sequence=0,
        payload_len=len(hello_a),
    )
    hello_frame = make_frame(hello_header, hello_a)
    write_frame_vector(
        json_name="frame-vector-001-hello.json",
        binary_name="hello-a-frame.bin",
        description="Plain HELLO frame with deterministic CBOR payload.",
        frame_type="HELLO",
        header=hello_header,
        payload=hello_a,
        frame=hello_frame,
    )

    key_confirm_plaintext = (
        transcript_hash
        + b"\x00"  # Role A
        + struct.pack(">I", sas)
        + struct.pack(">I", 0)
    )
    confirm_header, confirm_nonce, confirm_sealed, confirm_frame = seal_frame(
        frame_type=0x03,
        flags=0,
        session_id=session_id,
        stream_id=0,
        sequence=1,
        ack_sequence=0,
        plaintext=key_confirm_plaintext,
        key=key_a_to_b,
        nonce_prefix=prefix_a_to_b,
    )
    write_frame_vector(
        json_name="frame-vector-002-key-confirm.json",
        binary_name="key-confirm-a-to-b-frame.bin",
        description="Encrypted Role A KEY_CONFIRM using the exact header as AEAD associated data.",
        frame_type="KEY_CONFIRM",
        header=confirm_header,
        payload=confirm_sealed,
        frame=confirm_frame,
        plaintext=key_confirm_plaintext,
        nonce=confirm_nonce,
    )

    keepalive_plaintext = cbor({1: 7, 2: 12_345, 5: 1})
    keepalive_header, keepalive_nonce, keepalive_sealed, keepalive_frame = seal_frame(
        frame_type=0x05,
        flags=0x40,  # priority control
        session_id=session_id,
        stream_id=0,
        sequence=2,
        ack_sequence=1,
        plaintext=keepalive_plaintext,
        key=key_a_to_b,
        nonce_prefix=prefix_a_to_b,
    )
    write_frame_vector(
        json_name="frame-vector-004-keepalive.json",
        binary_name="keepalive-a-to-b-frame.bin",
        description="Encrypted priority KEEPALIVE with canonical CBOR payload.",
        frame_type="KEEPALIVE",
        header=keepalive_header,
        payload=keepalive_sealed,
        frame=keepalive_frame,
        plaintext=keepalive_plaintext,
        nonce=keepalive_nonce,
    )

    data_bytes = bytes(range(16))
    data_plaintext = b"".join(
        [
            struct.pack(">I", 0),      # block_index
            struct.pack(">I", 0),      # encoding_symbol_id
            struct.pack(">H", len(data_bytes)),
            struct.pack(">H", 1),      # fec_scheme=RaptorQ
            struct.pack(">I", len(data_bytes)),
            data_bytes,
        ]
    )
    data_header, data_nonce, data_sealed, data_frame = seal_frame(
        frame_type=0x20,
        flags=0x04,  # FEC symbol; seal_frame adds encrypted bit
        session_id=session_id,
        stream_id=0x10203040,
        sequence=3,
        ack_sequence=1,
        plaintext=data_plaintext,
        key=key_a_to_b,
        nonce_prefix=prefix_a_to_b,
    )
    write_frame_vector(
        json_name="frame-vector-005-data.json",
        binary_name="data-a-to-b-frame.bin",
        description="Encrypted DATA source symbol using the fixed binary DATA payload layout.",
        frame_type="DATA",
        header=data_header,
        payload=data_sealed,
        frame=data_frame,
        plaintext=data_plaintext,
        nonce=data_nonce,
    )

    ack_plaintext = cbor(
        {
            1: 1,
            2: 3,
            3: {
                1: 3000,
                2: 1400,
                3: 950,
                4: 2500,
                5: 120,
                6: 0x0101,
                7: 10,
                8: 0,
            },
            4: [
                {
                    1: 0x10203040,
                    2: 0xFFFFFFFF,
                    3: [{1: 0, 2: 16, 3: 2, 4: 0}],
                    4: 16,
                    5: 0,
                }
            ],
        }
    )
    ack_header, ack_nonce, ack_sealed, ack_frame = seal_frame(
        frame_type=0x22,
        flags=0x40,
        session_id=session_id,
        stream_id=0,
        sequence=4,
        ack_sequence=3,
        plaintext=ack_plaintext,
        key=key_a_to_b,
        nonce_prefix=prefix_a_to_b,
    )
    write_frame_vector(
        json_name="frame-vector-006-ack.json",
        binary_name="ack-a-to-b-frame.bin",
        description="Encrypted priority ACK carrying link and active-block reports.",
        frame_type="ACK",
        header=ack_header,
        payload=ack_sealed,
        frame=ack_frame,
        plaintext=ack_plaintext,
        nonce=ack_nonce,
    )

    write_json(
        "handshake-vector-001.json",
        {
            "description": "Deterministic OTX/1 role, key schedule, and SAS vector. Private keys are test-only.",
            "private_a_hex": private_a_bytes.hex(),
            "private_b_hex": private_b_bytes.hex(),
            "public_a_hex": public_a.hex(),
            "public_b_hex": public_b.hex(),
            "hello_a_cbor_hex": hello_a.hex(),
            "hello_b_cbor_hex": hello_b.hex(),
            "role_a": "endpoint-a",
            "session_id_hex": session_id.hex(),
            "negotiated_capabilities_cbor_hex": negotiated.hex(),
            "transcript_hash_hex": transcript_hash.hex(),
            "x25519_shared_secret_hex": shared_a.hex(),
            "key_a_to_b_hex": key_a_to_b.hex(),
            "key_b_to_a_hex": key_b_to_a.hex(),
            "nonce_prefix_a_to_b_hex": prefix_a_to_b.hex(),
            "nonce_prefix_b_to_a_hex": prefix_b_to_a.hex(),
            "confirm_key_hex": confirm_key.hex(),
            "resume_binding_key_hex": resume_binding_key.hex(),
            "sas_decimal": f"{sas:06d}",
        },
    )

    def repaired_frame_crc(frame: bytearray) -> None:
        frame[-4:] = struct.pack(">I", crc32(bytes(frame[:-4])))

    def repaired_header_and_frame_crc(frame: bytearray) -> None:
        frame[44:48] = struct.pack(">I", crc32(bytes(frame[:44])))
        repaired_frame_crc(frame)

    mutations = []

    # Fast structural/CRC rejection cases.
    for name, offset, expected_stage in [
        ("magic-bit-flip", 0, "structure"),
        ("header-field-bit-flip", 28, "header-crc"),
        ("header-crc-bit-flip", 44, "header-crc"),
        ("ciphertext-bit-flip", 48, "frame-crc"),
        ("tag-bit-flip", len(confirm_frame) - 5, "frame-crc"),
        ("frame-crc-bit-flip", len(confirm_frame) - 1, "frame-crc"),
    ]:
        changed = bytearray(confirm_frame)
        changed[offset] ^= 0x01
        mutations.append(
            {
                "name": name,
                "offset": offset,
                "mutated_frame_hex": bytes(changed).hex(),
                "expected": "reject",
                "expected_stage": expected_stage,
            }
        )

    # CRC-repaired mutations prove that associated-data, ciphertext, and tag changes reach AEAD
    # validation and are rejected there rather than being hidden by an earlier checksum failure.
    aad_changed = bytearray(confirm_frame)
    aad_changed[32] ^= 0x01  # ack_sequence is authenticated as part of the 48-byte header.
    repaired_header_and_frame_crc(aad_changed)
    mutations.append(
        {
            "name": "aad-header-bit-flip-crc-repaired",
            "offset": 32,
            "mutated_frame_hex": bytes(aad_changed).hex(),
            "expected": "reject",
            "expected_stage": "aead",
        }
    )

    ciphertext_changed = bytearray(confirm_frame)
    ciphertext_changed[48] ^= 0x01
    repaired_frame_crc(ciphertext_changed)
    mutations.append(
        {
            "name": "ciphertext-bit-flip-crc-repaired",
            "offset": 48,
            "mutated_frame_hex": bytes(ciphertext_changed).hex(),
            "expected": "reject",
            "expected_stage": "aead",
        }
    )

    tag_changed = bytearray(confirm_frame)
    tag_changed[-5] ^= 0x01
    repaired_frame_crc(tag_changed)
    mutations.append(
        {
            "name": "tag-bit-flip-crc-repaired",
            "offset": len(confirm_frame) - 5,
            "mutated_frame_hex": bytes(tag_changed).hex(),
            "expected": "reject",
            "expected_stage": "aead",
        }
    )
    write_json(
        "frame-vector-003-rejections.json",
        {
            "base": "frame-vector-002-key-confirm.json",
            "description": "One-bit mutations that must be rejected by structural, CRC, or AEAD validation.",
            "mutations": mutations,
        },
    )


if __name__ == "__main__":
    main()
