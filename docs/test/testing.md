# Testing

`scripts/check.sh` runs everything. This page says how the parts fit together.
`qa-checklist.csv` is the list for trying things by hand; its rows about the chat
belong to the version before the assistant was taken out.

## The window without Rust

- `crates/zanto-desktop/src/lib/ipc.ts` is the only file that talks to Tauri.
  `tests/ui/seam.spec.ts` fails if another one does.
- `pnpm dev:mock` starts the window in a normal browser (port 1430). `vite.config.js`
  then replaces the Tauri modules with `src/lib/mock/core.ts` (commands), `event.ts`
  (`data_changed`) and `webviewWindow.ts` (dropped files). A command without an answer
  there is an error.
- `tests/ui/commands.spec.ts` compares the commands of `lib.rs`, `ipc.ts` and the mock.

`mock/ledger.ts` is the finance backend, with invented data. Its names and shapes are the
types in `ipc.ts`; it starts with the answers in `contract/fixtures/finance/`, one per
query. `ledger.spec.ts` checks both. `contract/fixtures/finance_queries.json` holds what
Rust answers today, proved by a Rust test.

Tests set these with `page.addInitScript`, before the page loads:

- `__mockEmpty = true`: no data, as at a first start.
- `__mockStart = {state: "damaged", message: "…"}`: parts of the answer of `start_state`.
- `__mockFiles = ["/files/june.pdf"]`: what the file dialog gives. The file name picks the
  case; the list is above `FileArgs` in `mock/ledger.ts`.

In the mock, today is always 20 December 2026. Tests of pages that show dates set the
browser to the same day with `page.clock.setFixedTime`.

`tests/ui/parts/Parts.svelte` shows the shared parts (sheet, question, toast, drafts, data
that loads again) without the app, for `parts.spec.ts`. `window.spec.ts` checks menu, keys,
back and forward, and the start.

## Adding a command

1. A `#[tauri::command]` in `src-tauri/src/ipc/`, listed in `lib.rs`. It only passes
   things on; the logic is a normal function with its own test.
2. A line in `ipc.ts` and an answer in `mock/core.ts`. If it changes data, also in
   `CHANGES` there.

## What only a built app shows

The content policy in `tauri.conf.json` has no effect in `pnpm dev`. After changing it,
or after adding a font, picture or frame, try it with `scripts/dev.sh build`.
