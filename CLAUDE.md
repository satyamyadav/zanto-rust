# zanto — Claude Code Guide

## Response style

Answer in as few words as possible. No greetings, filler, or unsolicited explanation.
No affirmations ("Great!", "Sure!", "Of course!"). Be direct and honest; critique when warranted.
Short sentences. Plain language.

## Process

The canonical flow is in [docs/working-flows.md](docs/working-flows.md). Read it.

**Never write implementation code before the spec is approved.**

For non-trivial changes: use `/dev <request>` to spec → review → implement. Present the spec and wait for explicit go-ahead before touching source files.

For small, self-contained edits (typos, one-liner fixes, doc updates): proceed directly.

**Do not use the superpowers or context7 plugins.** One flow only: the native `/dev`, `/spec`, `/execute`. See working-flows.md.

## Build & verify

```bash
scripts/check.sh                    # every check; this must be green before a merge
scripts/check.sh rust               # one part: rust | screens | rules | lint (GitHub runs only this)
scripts/dev.sh                      # the desktop app, with its own data folder
cargo run -p zanto-cli              # command line version, for developers
```

Builds in progress never touch the owner's real data: debug builds and `scripts/dev.sh` use their own folder (`ZANTO_HOME`).
Green checks don't prove behaviour. Try the changed flow in the app.

## Slash commands

| Command | What it does | Model |
|---|---|---|
| `/spec <request>` | Write a spec for the change — no code | opus |
| `/execute <spec-path>` | Implement a spec'd change | sonnet |
| `/dev <request>` | Full loop: spec → review → execute | opus (spec), sonnet (impl) |

Specs live in `docs/specs/YYYY-MM-DD-<slug>.md`. Shipped specs move to `docs/archive/`. Do not use superpowers/context7 (see [docs/working-flows.md](docs/working-flows.md)).

## Architecture

zanto is a personal-finance app for the Mac. The desktop app comes first.

```
crates/
├── zanto-core/               — library: chat, tools, permissions, storage
├── zanto-cli/                — command line version, for developers
└── zanto-desktop/
    ├── src/                  — window (Svelte 5, Tailwind 4)
    └── src-tauri/src/        — Tauri app; finance in apps/finance/
```

**Rules that must hold**
- Money is an integer in the currency's smallest unit. Never a float.
- Every file a tool opens is checked first; the checked path is used, never the text from the model.
- Nothing is changed or deleted without undo or a question.
- No real names, folders, account numbers or statements in the repo. Test data is invented (`testdata/`).

## Key files

| File | Purpose |
|---|---|
| `docs/working-flows.md` | How work is done here |
| `docs/specs/` | Active specs |
| `docs/architecture/` | Technical reference; partly older than the code |
| `docs/test/` | How to test, manual checklist |
| `docs/archive/` | Finished specs, history only |
| `testdata/` | Invented statements with the expected result |

<!-- dev-team:start -->
## Development team

This project is developed by a team: a leader who plans, delegates and approves, a planner, a developer and a tester. Start or resume it with `claude --agent team:leader`.

- **State:** jobs, briefs, reports, decisions and next steps are in the team's journal, outside the repository. The leader reads it first in every session (`dev-team history`) and records decisions in it (`dev-team note`).
- **Roles:** only the leader hands out work. The developer changes code, the planner writes Markdown only, and the tester changes nothing.
- **Approval:** a change is approved only after the tester passed exactly the files as they are. Editing files during a test voids it.
- The rest of this file applies to every member and comes before the team's own instructions.
<!-- dev-team:end -->
