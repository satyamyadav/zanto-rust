# Testing

`scripts/check.sh` runs everything. This page says how the parts fit together.
`qa-checklist.csv` is the list for trying things by hand; its rows about the chat
belong to the version before the assistant was taken out.

## The window without Rust

- `crates/zanto-desktop/src/lib/ipc.ts` is the only file that talks to Tauri.
  `tests/ui/seam.spec.ts` fails if another one does.
- `pnpm dev:mock` starts the window in a normal browser (port 1430). `vite.config.js`
  then replaces the Tauri modules with `src/lib/mock/core.ts` (commands) and
  `src/lib/mock/webviewWindow.ts` (dropped files). A command without an answer there
  is an error.
- `src/lib/mock/finance.ts` is a small finance backend with invented data.
- `contract/fixtures/finance_queries.json` holds real answers. A Rust test proves that
  they are what Rust gives, and `tests/ui/finance-shape.spec.ts` that the mock has the
  same shapes.

## Adding a command

1. A `#[tauri::command]` in `src-tauri/src/ipc/`, listed in `lib.rs`. It only passes
   things on; the logic is a normal function with its own test.
2. A line in `ipc.ts` and an answer in `mock/core.ts`.

## What only a built app shows

The content policy in `tauri.conf.json` has no effect in `pnpm dev`. After changing it,
or after adding a font, picture or frame, try it with `scripts/dev.sh build`.
