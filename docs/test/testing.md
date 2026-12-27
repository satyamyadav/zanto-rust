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

There are two finance backends with invented data until the old pages are gone:

| | Names and shapes | Checked by |
|---|---|---|
| `mock/finance.ts` | what Rust answers today, for `apps/finance/v1` through `ipc.old` | `contract/fixtures/finance_queries.json`: a Rust test proves these are real answers, `finance-shape.spec.ts` that the mock has the same shapes |
| `mock/ledger.ts` | the types in `ipc.ts`, for the new pages | `contract/fixtures/finance/`: one answer per query, also its start data. `ledger.spec.ts` checks them against the types and the mock |

Tests set these with `page.addInitScript`, before the page loads:

- `__mockNew = true`: the new backend. `"empty"`: the same without data, as at a first start.
- `__mockStart = {state: "damaged", message: "…"}`: parts of the answer of `start_state`.
- `__mockFiles = ["/files/june.pdf"]`: what the file dialog gives. The file name picks the
  case; the list is above `FileArgs` in `mock/ledger.ts`.

For the new backend today is always 20 December 2026. Tests of its pages set the browser
to the same day with `page.clock.setFixedTime`.

## Adding a command

1. A `#[tauri::command]` in `src-tauri/src/ipc/`, listed in `lib.rs`. It only passes
   things on; the logic is a normal function with its own test.
2. A line in `ipc.ts` and an answer in `mock/core.ts`. If it changes data, also in
   `CHANGES` there.

## What only a built app shows

The content policy in `tauri.conf.json` has no effect in `pnpm dev`. After changing it,
or after adding a font, picture or frame, try it with `scripts/dev.sh build`.
