#!/usr/bin/env python3
"""Validate design-bundle structure, schemas, manifests, and deterministic vectors.

This is a bundle-quality validator, not a substitute for Goal 0 compilation or physical camera tests.
"""

from __future__ import annotations

import csv
import hashlib
import json
import re
import subprocess
import sys
import tomllib
import zlib
from pathlib import Path
from typing import Any

from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
from jsonschema import Draft202012Validator

ROOT = Path(__file__).resolve().parents[1]
VECTOR_DIR = ROOT / "test-vectors"


def add_check(checks: list[str], message: str) -> None:
    checks.append(message)


def validate_frame_vector(path: Path, errors: list[str], checks: list[str]) -> None:
    data: dict[str, Any] = json.loads(path.read_text())
    frame = bytes.fromhex(data["frame_hex"])
    if len(frame) < 52:
        errors.append(f"{path.name}: frame is shorter than fixed header plus final CRC")
        return

    header = frame[:48]
    payload_len = int.from_bytes(header[36:38], "big")
    expected_total = 48 + payload_len + 4
    if len(frame) != expected_total:
        errors.append(f"{path.name}: total length {len(frame)} != {expected_total}")
    if header[:4] != b"OTX1":
        errors.append(f"{path.name}: bad magic")
    if int.from_bytes(header[38:40], "big") != 48:
        errors.append(f"{path.name}: header_len field mismatch")
    if header[40:44] != b"\x00\x00\x00\x00":
        errors.append(f"{path.name}: reserved header bytes are not zero")
    if zlib.crc32(header[:44]) & 0xFFFFFFFF != int.from_bytes(header[44:48], "big"):
        errors.append(f"{path.name}: header CRC mismatch")
    if zlib.crc32(frame[:-4]) & 0xFFFFFFFF != int.from_bytes(frame[-4:], "big"):
        errors.append(f"{path.name}: frame CRC mismatch")
    if data.get("header_hex") and bytes.fromhex(data["header_hex"]) != header:
        errors.append(f"{path.name}: header_hex does not match frame")
    if data.get("payload_hex") and bytes.fromhex(data["payload_hex"]) != frame[48:-4]:
        errors.append(f"{path.name}: payload_hex does not match frame")
    if data.get("total_bytes") != len(frame):
        errors.append(f"{path.name}: total_bytes metadata mismatch")

    binary_name = data.get("binary_file")
    if not isinstance(binary_name, str):
        errors.append(f"{path.name}: binary_file is missing")
    else:
        binary_path = VECTOR_DIR / binary_name
        if not binary_path.exists():
            errors.append(f"{path.name}: missing {binary_name}")
        elif binary_path.read_bytes() != frame:
            errors.append(f"{path.name}: {binary_name} does not match frame_hex")

    add_check(checks, f"OTX structure, CRC, metadata, and binary fixture verified: {path.name}")


def classify_pre_auth_rejection(frame: bytes) -> str | None:
    """Return the first structural/CRC rejection stage, or ``None`` if AEAD may run."""
    if len(frame) < 52:
        return "structure"
    header = frame[:48]
    if header[:4] != b"OTX1":
        return "structure"
    if int.from_bytes(header[38:40], "big") != 48:
        return "structure"
    if header[40:44] != b"\x00\x00\x00\x00":
        return "structure"
    payload_len = int.from_bytes(header[36:38], "big")
    if len(frame) != 48 + payload_len + 4:
        return "structure"
    if zlib.crc32(header[:44]) & 0xFFFFFFFF != int.from_bytes(header[44:48], "big"):
        return "header-crc"
    if zlib.crc32(frame[:-4]) & 0xFFFFFFFF != int.from_bytes(frame[-4:], "big"):
        return "frame-crc"
    return None


def decrypt_vector(data: dict[str, Any], key: bytes) -> bytes:
    frame = bytes.fromhex(data["frame_hex"])
    header = frame[:48]
    nonce = bytes.fromhex(data["nonce_hex"])
    return ChaCha20Poly1305(key).decrypt(nonce, frame[48:-4], header)


def validate_crypto_vectors(errors: list[str], checks: list[str]) -> None:
    handshake = json.loads((VECTOR_DIR / "handshake-vector-001.json").read_text())
    key_a_to_b = bytes.fromhex(handshake["key_a_to_b_hex"])

    encrypted_names = [
        "frame-vector-002-key-confirm.json",
        "frame-vector-004-keepalive.json",
        "frame-vector-005-data.json",
        "frame-vector-006-ack.json",
    ]
    for name in encrypted_names:
        data = json.loads((VECTOR_DIR / name).read_text())
        try:
            plaintext = decrypt_vector(data, key_a_to_b)
        except Exception as exc:
            errors.append(f"{name}: AEAD decryption failed: {exc}")
            continue
        if plaintext.hex() != data.get("plaintext_hex"):
            errors.append(f"{name}: decrypted plaintext differs from plaintext_hex")
    add_check(checks, "All encrypted normative vectors authenticated and decrypted")

    rejection_data = json.loads((VECTOR_DIR / "frame-vector-003-rejections.json").read_text())
    base = json.loads((VECTOR_DIR / rejection_data["base"]).read_text())
    nonce = bytes.fromhex(base["nonce_hex"])
    for mutation in rejection_data["mutations"]:
        name = mutation["name"]
        expected_stage = mutation["expected_stage"]
        frame = bytes.fromhex(mutation["mutated_frame_hex"])
        stage = classify_pre_auth_rejection(frame)
        if expected_stage != "aead":
            if stage != expected_stage:
                errors.append(f"{name}: rejected at {stage!r}, expected {expected_stage!r}")
            continue
        if stage is not None:
            errors.append(f"{name}: expected AEAD rejection but stopped at {stage}")
            continue
        try:
            ChaCha20Poly1305(key_a_to_b).decrypt(nonce, frame[48:-4], frame[:48])
        except InvalidTag:
            continue
        except Exception as exc:
            errors.append(f"{name}: unexpected AEAD exception: {exc}")
        else:
            errors.append(f"{name}: CRC-repaired mutation authenticated unexpectedly")
    add_check(checks, "Rejection vectors verified at structure, CRC, and AEAD stages")


def main() -> int:
    errors: list[str] = []
    checks: list[str] = []

    # JSON and JSON Schema syntax.
    for path in sorted(ROOT.rglob("*.json")):
        try:
            value = json.loads(path.read_text())
            add_check(checks, f"JSON parsed: {path.relative_to(ROOT)}")
            if path.parent.name == "schemas":
                Draft202012Validator.check_schema(value)
                add_check(checks, f"JSON Schema valid: {path.relative_to(ROOT)}")
        except Exception as exc:  # report every file error in one run
            errors.append(f"{path.relative_to(ROOT)}: {exc}")

    # TOML and YAML syntax.
    for path in sorted(ROOT.rglob("*.toml")):
        try:
            tomllib.loads(path.read_text())
            add_check(checks, f"TOML parsed: {path.relative_to(ROOT)}")
        except Exception as exc:
            errors.append(f"{path.relative_to(ROOT)}: {exc}")

    try:
        import yaml  # type: ignore[import-not-found]
    except ImportError:
        yaml = None
    if yaml is not None:
        for path in sorted([*ROOT.rglob("*.yml"), *ROOT.rglob("*.yaml")]):
            try:
                yaml.safe_load(path.read_text())
                add_check(checks, f"YAML parsed: {path.relative_to(ROOT)}")
            except Exception as exc:
                errors.append(f"{path.relative_to(ROOT)}: {exc}")

    # Backlog shape and dependency references.
    backlog = ROOT / "backlog" / "implementation-backlog.csv"
    with backlog.open(newline="", encoding="utf-8-sig") as fh:
        rows = list(csv.DictReader(fh))
    required_columns = {
        "id", "goal", "component", "task", "depends_on", "deliverable", "automated_gate", "hardware_required"
    }
    if set(rows[0]) != required_columns:
        errors.append(f"backlog columns differ: {set(rows[0])}")
    ids = [row["id"] for row in rows]
    if len(ids) != len(set(ids)):
        errors.append("backlog contains duplicate IDs")
    known = set(ids)
    goal_by_id = {row["id"]: int(row["goal"]) for row in rows}
    if set(goal_by_id.values()) != set(range(11)):
        errors.append(f"backlog goal coverage differs: {sorted(set(goal_by_id.values()))}")
    for row in rows:
        dependencies = [item.strip() for item in row["depends_on"].split(";") if item.strip()]
        for dependency in dependencies:
            if dependency not in known:
                errors.append(f"{row['id']}: unknown dependency {dependency}")
            elif goal_by_id[dependency] > int(row["goal"]):
                errors.append(f"{row['id']}: depends on future-goal task {dependency}")
    add_check(checks, f"Backlog parsed with unique IDs, full goal coverage, and valid dependencies: {len(rows)} rows")

    # OTX vector structural checks.
    expected_types = {
        "frame-vector-001-hello.json": 0x01,
        "frame-vector-002-key-confirm.json": 0x03,
        "frame-vector-004-keepalive.json": 0x05,
        "frame-vector-005-data.json": 0x20,
        "frame-vector-006-ack.json": 0x22,
    }
    for name, expected_type in expected_types.items():
        path = VECTOR_DIR / name
        if not path.exists():
            errors.append(f"missing normative vector {name}")
            continue
        validate_frame_vector(path, errors, checks)
        frame = bytes.fromhex(json.loads(path.read_text())["frame_hex"])
        if frame[6] != expected_type:
            errors.append(f"{name}: frame type {frame[6]:#04x} != {expected_type:#04x}")
        if name != "frame-vector-001-hello.json" and not frame[7] & 0x01:
            errors.append(f"{name}: post-HELLO vector is not encrypted")

    validate_crypto_vectors(errors, checks)

    # Deterministic generator: outputs must not change on regeneration.
    before = {
        path.name: hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted(VECTOR_DIR.iterdir())
        if path.is_file() and path.name != "generate_vectors.py"
    }
    subprocess.run([sys.executable, str(VECTOR_DIR / "generate_vectors.py")], check=True)
    after = {
        path.name: hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted(VECTOR_DIR.iterdir())
        if path.is_file() and path.name != "generate_vectors.py"
    }
    if before != after:
        changed = sorted(set(before) | set(after))
        errors.append(f"test-vector regeneration changed outputs: {changed}")
    else:
        add_check(checks, "Test vectors regenerate deterministically")

    # Workspace paths.
    cargo = tomllib.loads((ROOT / "starter" / "Cargo.toml").read_text())
    members = cargo["workspace"]["members"]
    for member in members:
        if not (ROOT / "starter" / member / "Cargo.toml").exists():
            errors.append(f"Missing workspace member: starter/{member}/Cargo.toml")
    add_check(checks, f"Workspace paths present: {len(members)} members")

    # Expected bundle inventory.
    expected_documents = [ROOT / "docs" / f"{index:02d}_{name}" for index, name in []]
    del expected_documents  # filenames are checked by explicit references below
    for index in range(20):
        matches = list((ROOT / "docs").glob(f"{index:02d}_*.md"))
        if len(matches) != 1:
            errors.append(f"docs/{index:02d}_*.md expected exactly once, found {len(matches)}")
    prompts = sorted((ROOT / "prompts").glob("GOAL_*.md"))
    if len(prompts) != 11:
        errors.append(f"expected 11 goal prompts, found {len(prompts)}")
    add_check(checks, "Document and GOAL prompt inventory checked")

    # CDDL presence and critical schema fragments. A formal CDDL parser is not available here.
    cddl_path = ROOT / "schemas" / "otx1.cddl"
    cddl = cddl_path.read_text()
    for definition in [
        "hello =", "hello-ack =", "negotiated-capabilities =", "calibrate =", "keepalive =",
        "caps-update =", "batch-offer =", "batch-accept =", "manifest =", "link-report =",
        "active-block-report =", "stream-report =", "ack =", "flow =", "fin =", "fin-ack =",
        "cancel =", "error-payload =", "resume-offer =", "resume-accept ="
    ]:
        if definition not in cddl:
            errors.append(f"schemas/otx1.cddl missing definition: {definition}")
    if "11: zstd-params / {}" not in cddl or "13: raptorq-params / {}" not in cddl:
        errors.append("manifest CDDL does not bind compression/FEC parameter maps")
    add_check(checks, "CDDL critical definitions smoke-checked")

    # Frame-type registry must match the normative docs and starter enum.
    frame_registry = {
        "Hello": ("HELLO", 0x01), "HelloAck": ("HELLO_ACK", 0x02),
        "KeyConfirm": ("KEY_CONFIRM", 0x03), "Calibrate": ("CALIBRATE", 0x04),
        "Keepalive": ("KEEPALIVE", 0x05), "CapsUpdate": ("CAPS_UPDATE", 0x06),
        "BatchOffer": ("BATCH_OFFER", 0x10), "BatchAccept": ("BATCH_ACCEPT", 0x11),
        "Manifest": ("MANIFEST", 0x12), "Data": ("DATA", 0x20),
        "Repair": ("REPAIR", 0x21), "Ack": ("ACK", 0x22), "Flow": ("FLOW", 0x23),
        "Fin": ("FIN", 0x30), "FinAck": ("FIN_ACK", 0x31), "Cancel": ("CANCEL", 0x32),
        "Error": ("ERROR", 0x33), "ResumeOffer": ("RESUME_OFFER", 0x34),
        "ResumeAccept": ("RESUME_ACCEPT", 0x35),
    }
    protocol_rs = (ROOT / "starter/crates/otx-protocol/src/lib.rs").read_text()
    protocol_doc = (ROOT / "docs/03_PROTOCOL_SPECIFICATION.md").read_text()
    payload_doc = (ROOT / "docs/19_PAYLOAD_SCHEMAS.md").read_text()
    parsed_enum = {
        name: int(value, 16)
        for name, value in re.findall(r"^\s{4}([A-Za-z0-9]+) = (0x[0-9A-Fa-f]+),$", protocol_rs, re.MULTILINE)
    }
    expected_enum = {name: value for name, (_, value) in frame_registry.items()}
    if parsed_enum != expected_enum:
        errors.append(f"starter FrameType registry mismatch: {parsed_enum}")
    for _, (wire_name, value) in frame_registry.items():
        token = f"`0x{value:02X}` | `{wire_name}`"
        if token not in protocol_doc:
            errors.append(f"docs/03 missing frame registry token: {token}")
        if wire_name not in payload_doc:
            errors.append(f"docs/19 missing payload registry name: {wire_name}")
    add_check(checks, "Frame-type registry aligned across docs and starter enum")

    # Cross-document consistency scan.
    text_suffixes = {".md", ".rs", ".toml", ".json", ".yaml", ".yml", ".csv", ".ps1", ".cddl"}
    all_text = "\n".join(
        path.read_text(errors="ignore")
        for path in ROOT.rglob("*")
        if path.is_file() and path.suffix in text_suffixes
    )
    forbidden = {
        "FrameSequence(u64)": "32-bit wire sequence conflict",
        "≥ 40 KiB/s": "obsolete performance target",
        "≥ 15 KiB/s in compatibility mode": "obsolete performance target",
        "RaptorQ | `raptorq` 2.0.x planning baseline | official repository/crates.io | MIT": "incorrect RaptorQ license",
        "scripts/bootstrap-tauri.ps1": "stale helper name",
        "ui-bootstrap:": "stale just target",
        '"packageManager": "pnpm@11"': "unresolved non-exact package-manager pin",
        "KEEPALIVE (`0x06`)": "frame-type registry conflict",
        "| Nokhwa | initial camera adapter candidate | official repository/crates.io and Windows backend behavior | Apache-2.0 |": "obsolete Nokhwa license expectation",
        "5. streaming file transfer and atomic storage;\n6. encryption and user verification;": "implementation order bypasses secure session",
    }
    for pattern, reason in forbidden.items():
        if pattern in all_text:
            errors.append(f"{reason}: {pattern}")
    add_check(checks, "Critical consistency patterns scanned")

    # Internal artifact references with explicit bundle paths.
    reference_pattern = re.compile(
        r"`((?:docs|schemas|test-vectors|prompts|backlog)/[A-Za-z0-9_./-]+\.(?:md|json|csv|bin|cddl|py))`"
    )
    for markdown in ROOT.rglob("*.md"):
        for relative in reference_pattern.findall(markdown.read_text()):
            if not (ROOT / relative).exists():
                errors.append(f"{markdown.relative_to(ROOT)} references missing {relative}")
    add_check(checks, "Internal artifact references checked")

    # Python syntax.
    for path in ROOT.rglob("*.py"):
        try:
            compile(path.read_text(), str(path), "exec")
            add_check(checks, f"Python syntax compiled: {path.relative_to(ROOT)}")
        except Exception as exc:
            errors.append(f"{path.relative_to(ROOT)}: Python syntax error: {exc}")

    print(f"checks={len(checks)} errors={len(errors)}")
    for item in checks:
        print(f"CHECK: {item}")
    for error in errors:
        print(f"ERROR: {error}")
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
