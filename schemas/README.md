# Schemas

These JSON Schemas are compatibility and review artifacts for settings, frontend snapshots,
support bundles, and the logical resume journal. The production protocol uses the normative
binary/CBOR layouts in `docs/03_PROTOCOL_SPECIFICATION.md`; these schemas do not redefine OTX/1.

Validate with a Draft 2020-12 implementation. Unknown fields are rejected for persisted/security-
sensitive objects unless the schema explicitly permits extension.

`otx1.cddl` is the machine-readable deterministic-CBOR companion to `docs/19_PAYLOAD_SCHEMAS.md`. Binary payloads remain described by offset tables in the documents.
