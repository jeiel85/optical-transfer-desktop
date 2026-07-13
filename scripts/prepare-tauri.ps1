$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$UiPath = Join-Path $RepoRoot "apps/desktop-ui"
$TauriPath = Join-Path $RepoRoot "apps/desktop/src-tauri"

Write-Host "Optical Transfer Desktop - Goal 0 Tauri preparation" -ForegroundColor Cyan

if ((Test-Path (Join-Path $UiPath "vite.config.ts")) -or (Test-Path (Join-Path $TauriPath "tauri.conf.json"))) {
    Write-Host "A generated Tauri application already appears to exist. Do not regenerate over it." -ForegroundColor Yellow
    exit 0
}

Write-Host @"
No generated Tauri application is present yet.

Required Goal 0 procedure:
1. Verify current Node.js LTS, pnpm, Tauri 2, and Rust versions from official sources.
2. Record the verified versions and source URLs in docs/17_SOURCE_VERIFICATION.md.
3. Move or remove the placeholder apps/desktop-ui and apps/desktop/src-tauri directories if present.
4. Use the current official Tauri 2 project generator with React + TypeScript.
5. Arrange the generated UI and src-tauri files into the documented workspace paths.
6. Add src-tauri to the Cargo workspace only after its standalone build succeeds.
7. Restrict Tauri capabilities, commands, file-dialog access, and CSP before feature work.
8. Commit Cargo.lock and pnpm-lock.yaml and update the dependency/license matrix.

This helper prints the required procedure instead of embedding a generator command that may become
stale. Follow prompts/GOAL_00.md and the current official Tauri documentation.
"@
