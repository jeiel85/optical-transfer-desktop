# Building the Project

> Status: bootstrap instructions. Goal 0 must replace verified-version placeholders with the exact commands and lockfile state of the created repository.

## 1. Supported initial environment

- Windows 11 x64 development machine;
- Visual Studio Build Tools with the C++ desktop workload and current Windows SDK;
- Git;
- Rust toolchain from `rust-toolchain.toml`;
- Node.js LTS and pnpm versions verified during Goal 0;
- WebView2 runtime, normally present on supported Windows 11 systems;
- CMake/Ninja only if required by the locked ZXing-C++ build path in Goal 2.

Core crates should also compile in Linux CI. That does not imply Linux desktop product certification.

## 2. Bootstrap

```powershell
Copy-Item -Recurse .\starter\* D:\Project\optical-transfer-desktop\
Copy-Item -Recurse .\docs D:\Project\optical-transfer-desktop\docs
Copy-Item -Recurse .\schemas D:\Project\optical-transfer-desktop\schemas
Copy-Item -Recurse .\test-vectors D:\Project\optical-transfer-desktop\test-vectors
Copy-Item -Recurse .\prompts D:\Project\optical-transfer-desktop\prompts
Copy-Item -Recurse .\backlog D:\Project\optical-transfer-desktop\backlog
Set-Location D:\Project\optical-transfer-desktop
git init
```

Select the project license before publishing. Then verify official current versions and generate the Tauri application according to `starter/scripts/prepare-tauri.ps1`.

## 3. Core checks

```powershell
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo deny check
```

## 4. Frontend checks after Tauri generation

```powershell
pnpm install --frozen-lockfile
pnpm lint
pnpm typecheck
pnpm test
pnpm tauri build --debug
```

Command names may be adjusted to the generated package scripts, but the equivalent gates must remain.

## 5. Native dependency requirements

Goal 2 must document the exact native build path used by the locked `zxing-cpp` wrapper. Record:

- MSVC/Windows SDK versions;
- CMake generator and version if used;
- static versus dynamic linkage;
- generated DLL/runtime requirements;
- license files included in the installer;
- clean-machine build and run result.

Do not assume a developer machine's globally installed DLL exists on a user machine.

## 6. Release build

Release commands and signing are defined in `10_BUILD_RELEASE_OPERATIONS.md`. A local unsigned release build is not an approved public release.

```powershell
cargo test --workspace --release
pnpm tauri build
```

Before release, run the complete Goal 9 gate, generate the SBOM/notices, verify signatures, install in a clean VM, and confirm no unexpected network traffic.

## 7. Reproducibility record

Each release records:

- Git commit and clean/dirty state;
- Rust, Cargo, Node.js, pnpm, Tauri CLI, CMake, compiler, and Windows SDK versions;
- hashes of lockfiles;
- enabled Cargo and Tauri features;
- build command and environment variables;
- artifact SHA-256 values;
- signing step performed after reproducible unsigned artifact creation.

## 8. Current bundle limitation

The design-bundle environment used to assemble these files did not contain a Rust compiler or Node/Tauri toolchain, so the starter workspace was structurally and TOML-validated but not compiled here. Goal 0 explicitly requires compilation and lockfile generation before feature work begins.
