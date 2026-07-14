# OTX desktop UI

React + TypeScript + Vite frontend for the OTX desktop app, implementing the
screens and settings described in `docs/07_UI_UX_SPECIFICATION.md`.

There is no live Tauri IPC bridge yet (`apps/desktop/src-tauri` is a separate,
still-empty placeholder). Screens render against typed mock/stub snapshots
(see `src/mock/mockData.ts`) so every screen state is reviewable today; wiring
real `otx.*` commands/events is future work and should not require changing
component code, only the bodies of the action functions in
`src/store/appStore.ts`.

## Commands

This is a member of the repo-root `pnpm-workspace.yaml`. Run from the repo root:

```sh
pnpm install
pnpm --filter otx-desktop-ui run dev      # local dev server
pnpm --filter otx-desktop-ui run build    # tsc -b && vite build
pnpm --filter otx-desktop-ui exec vitest run   # unit tests (lib/ pure functions, i18n catalogs)
pnpm --filter otx-desktop-ui exec eslint .     # lint, including eslint-plugin-jsx-a11y
```

Or, from this directory, the equivalent `pnpm run dev` / `pnpm run build` / `pnpm test` / `pnpm run lint`.

## Layout

- `src/screens/` — one component per docs/07 §3.1-3.9 screen state, plus
  `src/screens/settings/` for the §4 settings sub-panels.
- `src/components/` — shared layout, QR canvas, camera preview, transfer row
  and progress bar, verification code display, and the ARIA live region.
- `src/lib/qrCanvasSizing.ts` — pure DPI/scaling arithmetic (docs/07 §6),
  unit-tested independently of any canvas/DOM.
- `src/i18n/` + `src/locales/{en,ko}.json` — hand-rolled key-lookup i18n (see
  the rationale comment in `src/i18n/messages.ts`).
- `src/store/appStore.ts` — the state store "fed by backend snapshots"
  (docs/14_CODING_STANDARDS.md §3), currently self-contained since there is
  no backend.
- `src/types/domain.ts` — `SessionSnapshot`/`TransferSnapshot`/`PublicError`/
  etc.; shaped after docs/07 but not tied to any Rust crate's exact fields.

## Package manager

This app uses `pnpm` (11.7.0 in this sandbox), matching the repo root's
`pnpm-workspace.yaml` and `scripts/prepare-tauri.ps1` (which expects
`pnpm-lock.yaml`). `pnpm-lock.yaml` lives at the repo root; there is no
per-package lockfile here.
