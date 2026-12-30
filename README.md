# zanto: your money, on your own computer

**Personal finance for the Mac.** Your statements and payments are stored on your Mac. If you turn on an online assistant, what you ask and the finance data needed for the answer go to the provider you choose.

[![Release](https://img.shields.io/github/v/release/satyamyadav/zanto-rust?include_prereleases)](https://github.com/satyamyadav/zanto-rust/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

| Overview | Ask about it | Sort by shop |
|---|---|---|
| ![The Overview page](site/public/shots/overview-light.png) | ![A chat with the payments beside it](site/public/shots/chat-light.png) | ![Suggested categories](site/public/shots/sort-light.png) |

The pictures show invented data.

## What it does

- Imports bank and card statements (PDF, CSV, Excel) and checks them against the balances they print.
- Shows what came in, what went out, and your subscriptions and monthly bills.
- Sorts spending by category, and remembers your choice for each shop.
- Keeps budgets, goals and accounts. Saves payments as CSV. Changes can be undone.
- **Offline:** Finance works without the internet and without AI. With Ollama, so does the assistant.

## The assistant

Off until you turn it on. Then you can ask about your money on every finance page, and it can suggest categories.

- **Providers:** Ollama, OpenAI, Anthropic, Gemini.
- **Permission:** The assistant sees files you attach or folders you allow. It asks before it changes a file. It asks before it opens a folder or a website, unless you allowed that one for good.
- **Keys:** Kept in your Mac's keychain.

## Install

Download the newest version from [Releases](https://github.com/satyamyadav/zanto-rust/releases) and open the `.dmg`.
The app isn't notarized yet, so the first launch is blocked. Click **Done**, then go to **System Settings → Privacy & Security** and click **Open Anyway**.

## Build from source

Requires Rust with [rustup](https://rustup.rs) (the version is in `rust-toolchain.toml`), Node.js 24+, and [pnpm](https://pnpm.io). Linux also needs
the WebKitGTK/GTK dev packages (see `.github/workflows/release.yml`).

```bash
# Desktop app (dev)
(cd crates/zanto-desktop && pnpm install)
scripts/dev.sh              # or `scripts/dev.sh build` for an app
# These builds keep their data apart from an installed zanto. For an app that uses
# the normal data folder: ZANTO_RELEASE=1 pnpm run tauri build

# CLI
cargo run -p zanto-cli                  # interactive
cargo run -p zanto-cli -- "question"    # one-shot
cargo run -p zanto-cli -- sessions list

# All checks
scripts/check.sh
```

## Architecture

```
crates/
├── zanto-core/      library: chat, tools, permissions, storage
├── zanto-cli/       command line version, for developers
└── zanto-desktop/   the Mac app (Tauri, Svelte)
```

## License

[MIT](LICENSE) © 2026 Satyam Yadav
