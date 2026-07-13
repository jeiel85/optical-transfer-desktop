set shell := ["pwsh", "-NoLogo", "-NoProfile", "-Command"]

check:
    cargo fmt --check
    cargo clippy --workspace --all-targets --all-features -- -D warnings
    cargo test --workspace

fmt:
    cargo fmt --all

core-test:
    cargo test --workspace

ui-prepare:
    pwsh -File scripts/prepare-tauri.ps1
