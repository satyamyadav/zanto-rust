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
query. `ledger.spec.ts` checks both. A Rust test (`tests/shapes.rs`)
compares the real answers with the same files.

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

## The real app, end to end

A trial, on macOS only, and not part of `scripts/check.sh`.

```bash
scripts/e2e.sh                       # the scripted model of the test
scripts/e2e.sh --model qwen3.5:9b    # a model of the local Ollama; records, judges nothing
```

It builds a debug `zanto e2e.app` with the cargo feature `e2e` (a WebDriver server inside
the app, `tauri-plugin-wdio-webdriver`), starts it with an empty data folder and drives the
window with WebdriverIO. The test is in `crates/zanto-desktop/tests/e2e/`: it reads the
database and never writes it, and `fake-ollama.js` stands in for the model. Screenshots and
logs go to `.zanto/e2e/<date-time>/`. A window opens while it runs; it may be covered or
minimized (the test draws without animation frames and transitions, see `wdio.conf.js`).

The feature is never on by default, and the server starts only with `TAURI_WEBDRIVER_PORT`
set; `scripts/check-rules.sh` checks the first. While a test runs, any program on the Mac can
drive that app.

What it can't do:
- Clicks and keys are events made inside the page, not the Mac's mouse and keyboard. A
  button that something else covers can still be clicked, and native behaviour may differ.
- Lists can't be opened: `choose()` sets the entry in the page. A click on an entry does
  nothing and reports success.
- File dialogs, the menu bar, notifications and the title bar are out of reach. A picture
  shows only what is in the window.
- No video.
- The window's own stored settings (side columns, folded menu) stay between runs; the data
  doesn't.
