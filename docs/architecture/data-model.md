# Architecture — Data Model

Everything persisted: the SQLite schema, the settings layering, and the on-disk
layout. Current state.

## On-disk layout

```
~/.config/zanto/settings.json           — user-level settings (XDG_CONFIG_HOME)
~/.local/share/zanto/zanto.db           — sessions DB (XDG_DATA_HOME, via directories crate)

<workspace>/.zanto/settings.json        — project-level settings (auto-created)
<workspace>/                            — the directory zanto operates in
```

Per OS, the sessions DB resolves via `directories::ProjectDirs::from("", "", "zanto")`:

| OS | sessions DB |
|---|---|
| Linux | `~/.local/share/zanto/zanto.db` |
| macOS | `~/Library/Application Support/zanto/zanto.db` |
| Windows | `%APPDATA%\zanto\zanto.db` |

Override with the `ZANTO_DB` env var (used by e2e tests for isolation) — see
`db_path()` in [store.rs](../../crates/zanto-core/src/store.rs).

## Settings of the desktop app

`settings.json` in the data folder, see
[settings.rs](../../crates/zanto-core/src/settings.rs). One file, kept in memory; changed only
through `SettingsFile::update()`. An unreadable file is never overwritten.

## Settings of the command line version — two layers, merged

In [config.rs](../../crates/zanto-core/src/config.rs), `Settings::load()`:

1. `ensure_project_config()` — if `.zanto/settings.json` is absent, create it with
   defaults.
2. Load user config (`~/.config/zanto/settings.json`) — may be absent.
3. Load project config (`.zanto/settings.json`).
4. `user.merge(project)` — **project overrides user**. For `allowed_paths` the
   lists are concatenated; bool flags OR together; `model`/`endpoint`/
   `max_context_turns` take the project value if set.
5. `resolve_paths()` — canonicalize every `allowed_paths` entry to absolute.

```jsonc
{
  "allowed_paths": ["/home/lazy/dev"],   // canonicalized at load
  "allow_read_outside": false,            // bypass read gate entirely if true
  "allow_write_outside": false,           // bypass write gate entirely if true
  "model": "gemini-flash-latest",         // optional; CLI -m overrides
  "endpoint": "http://192.168.1.66:11434/", // optional; CLI -e overrides; ignored for gemini
  "max_context_turns": 20                 // optional; → ContextPolicy::LastNTurns
}
```

`.zanto/` is gitignored — settings are machine-specific and never committed.
`AllowForever` writes back here via `Settings::persist_allowed_path()`.

## Sessions DB schema

Managed by `rusqlite_migration` in [store.rs](../../crates/zanto-core/src/store.rs).
`open_database()` is the only way in, for chats and finance. It refuses a damaged, newer or
foreign file without changing it, and saves `before-update-<date-time>.db` before the
version goes up. WAL and foreign keys are on.

```sql
-- migration 1
CREATE TABLE IF NOT EXISTS sessions (
    id          TEXT PRIMARY KEY,         -- "20260613T000000-a1b2c3d4"
    title       TEXT NOT NULL DEFAULT '',
    workspace   TEXT NOT NULL DEFAULT '', -- canonicalized CWD at creation
    created_at  INTEGER NOT NULL,         -- unix seconds
    updated_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS messages (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id  TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,         -- 0-based order within the session
    role        TEXT NOT NULL,            -- user|assistant|system|tool
    content     TEXT NOT NULL,            -- serde_json of genai ChatMessage
    UNIQUE(session_id, position)
);
```

Notes:
- **`content` is a full JSON-serialized `genai::chat::ChatMessage`** — not plain
  text. This preserves tool-call and tool-response structure across reload.
- **`position`** is the message index; `UNIQUE(session_id, position)` + the
  `INSERT OR IGNORE` in `append_message` make appends idempotent (re-appending the
  same position is a no-op), which is what makes mid-loop persistence crash-safe.
- **`ON DELETE CASCADE`** — deleting a session drops its messages (FK enforced by
  the `foreign_keys=ON` pragma).
- The **system prompt is never stored** — it's injected fresh each turn in
  `chat()`, so changing the prompt doesn't require migrating history.

## Session id format

`new_id()`: `YYYYMMDDThhmmss` (from `unix_now`, pure stdlib date math) + `-` +
first 8 hex chars of a `uuid::Uuid::new_v4()`. Sortable lexicographically by
time; the uuid suffix avoids collisions within the same second. `find_by_prefix`
resolves a partial id (exact match wins; multiple non-exact matches →
`AmbiguousPrefix`).

## Context window — `effective_messages`

`Session::effective_messages(policy)` decides what actually goes to the model:

- `ContextPolicy::All` — every stored message (minus system).
- `ContextPolicy::LastNTurns { max_turns }` — `trim_to_turns`: filter out system
  messages, split into turns at each `User`-role boundary (a turn = one user
  message + the assistant/tool messages that follow), keep the last `max_turns`,
  flatten. Tool-call/tool-response pairs stay together because they're in the same
  turn. Default policy is 20 turns.

The full history stays in the DB; only what's *sent* is trimmed.

## Finance tables

The Finance app keeps typed tables in the same database, created by
[schema.rs](../../crates/zanto-desktop/src-tauri/src/apps/finance/schema.rs). Amounts are
whole numbers of the smallest unit (cents), and every account has one currency.

| Table | Holds |
|---|---|
| `fin_accounts`, `fin_categories`, `fin_category_rules`, `fin_budgets`, `fin_goals`, `fin_profile` | What the user sets up |
| `fin_transactions`, `fin_transfers` | The ledger; two transactions with one `transfer_id` are a transfer |
| `fin_balances` | The typed balances of a deposit or investment (account type `investment`), one per account and day; such an account has no payments |
| `fin_statements`, `fin_statement_rows` | Each imported file and its rows as printed; a row links to its transaction, and rows of two statements may share one |
| `fin_layouts` | How an account's files are laid out, once confirmed |
| `fin_matches` | Pairs waiting for the user, and pairs the user rejected |
| `fin_rates` | Exchange rates the user typed |
| `fin_operations`, `fin_changes` | The last 50 changes, row by row, for undo |

Tables from v1.0.0-beta.3 and older are replaced once; if they had rows, the database is
first copied to `zanto-before-finance-v2.db` next to it. Older app versions can't read the
new tables.

## What is NOT in the data model (current state)

- No memory/distillation tables.
- No per-message token counts or timestamps (only session-level `created_at` /
  `updated_at`).
