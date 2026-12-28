# Finance: trusted statement import and matching (release 1)

- **Date:** 2026-12-26
- **Status:** Approved 2026-12-26, including both open decisions. Finding 33 is fixed. All four phases are done. Not yet tried in the real app or with a real statement.

## Summary

Turn bank and card statements into one ledger the user can trust: every row kept, balances checked, overlaps and own-account transfers matched, with AI as an optional shortcut.

## Motivation

- PDFs are read as plain text, so debit and credit columns are lost. The Import tab does not accept PDFs at all.
- Import drops real repeat purchases as duplicates, and misreads some amounts and dates (audit findings 7-9).
- Money is stored as `REAL` (floating point), and totals ignore currency. The current screens have no way to set a currency.
- The app's AI instructions tell the model to type statement rows in one by one, so the AI copies the numbers.

## Decisions already made by the owner

| Topic | Decision |
|---|---|
| Scope | Bank accounts and credit cards. Loans and investments later |
| Files | Selectable-text PDF, CSV, TSV, Excel, ODS. OCR for scans in release 2 |
| AI | Import, matching and reports fully work with no model |
| Owner | One person per installation |
| Failed balance check | Hold for review; nothing enters totals |
| Currencies | Totals per currency; a combined figure only from a rate the user typed |
| Unsure matches | Both rows count; reports show how many wait for review |
| AI rights | Undoable changes run at once. Deletes, bulk changes, opening balances and match confirmations ask first |
| Test files | Made-up statements only |

## Extra decisions (both approved)

1. **Old finance data.** You chose to drop it. This spec adds one safety step: if old finance tables contain rows, copy the database once to `zanto-before-finance-v2.db`, then drop them. The copy also contains chats. *Without this step, any v1.0.0-beta.3 user loses finance records for good.*
2. **Private checker (step 8).** A small command you run on your real statements. It prints only pass or fail, reason codes and counts. *Without it, made-up files cannot show that your failing PDFs now work.*

## Scope

**In scope**
- Exact money, account currency, dates checked on entry.
- Reading PDF tables by position; header detection for every file type; remembered layouts.
- Balance check, held statements, a screen to correct them.
- Row matching across statements of one account; transfer and card-payment matching between accounts.
- Undo; confirmation for risky AI changes; AI tools to import, review and open a view.

**Out of scope**
- OCR, loans, investments, family view, online exchange rates, database encryption.
- Right-to-left tables, rotated pages, file encodings other than UTF-8.
- Separate transaction currency: a card purchase abroad is stored in the card's own currency, as billed.
- Deleting the unused old finance screens (audit finding 19), and permission findings 1-4.

## Rules

These are the behaviour contract. Tests are written against them.

### R1. Money
- Stored as `i64` in the currency's smallest unit. Decimals per currency: 0 for JPY, KRW, VND and similar; 3 for BHD, KWD, OMR, JOD, TND, IQD, LYD; otherwise 2.
- All sums use `i64`. Conversion to a normal number happens only when sending to the screen or the AI. Forecast averages round once, at the end.
- An unreadable amount is an **error**, never 0. More decimals than the currency allows is an error.
- Accepted: `1,234,567.00`, `12,34,567.00`, `1.234,50`, `(12.50)`, `12.50-`, `$-12.50`, `12.50 CR`, `12.50 Dr`. The decimal separator is decided once per column. If the column does not settle it, the user chooses.

### R2. Dates
- Stored as valid `YYYY-MM-DD`. Every path rejects anything else, including manual and AI entry.
- For a file, keep only the date formats that parse **every** date and fit the statement period. If more than one remains (`01/12/2026`), the user chooses, and the layout remembers it.
- Dates without a year (`03 DEC`) take it from the period. Without a period, the user enters the year.

### R3. Reading a table
- The header is the first line with at least three known column words (date; description, details, narration; debit, withdrawal; credit, deposit; amount; balance). It need not be the first line of the file.
- If no header is found, columns come from the gaps between text and are shown as "Column 1..n" for the user to map. No AI needed.
- A PDF number belongs to the column whose header it lines up with, by right edge.
- A line with an amount but no date starts a new row and takes the previous date.
- A line with neither date nor amount is part of the **nearest** row's description, above or below. (In the prototype a wrapped description printed above its own row.)
- Headers repeated on later pages are skipped. Newest-first files are reversed.
- A page with images but no text is a scan: the file is refused with the page numbers and "scans are not supported yet".
- A file over 5,000 rows, or with malformed rows, is refused. It is never imported in part.

### R4. Direction (money in or out)
Use the first that applies: separate debit/credit columns; a sign or CR/DR mark; the change in running balance; a choice by the user. That choice counts for its own file only: the next file is asked about again unless it shows the direction itself.
On cards, an unmarked amount is a purchase, and the balance is money owed.

### R5. Balance check
`closing = opening + money in - money out`. For cards, `owed = previous owed + money out - money in`.

| Result | Condition | Enters totals |
|---|---|---|
| `verified` | Every printed running balance agrees, or opening and closing agree | Yes |
| `unverified` | The file has no balances to check | Yes, marked |
| `held` | Any check fails | **No** |
| `accepted` | The user accepted a failed check | Yes, marked |

- If only some rows print a balance, check at each printed one.
- If there is no opening balance, derive it from the first row and say "opening balance not confirmed". An error in that first row then cannot be caught, unless the previous statement's closing balance is known; compare with it when it is.
- `held` shows the **first** row where the balance breaks, with expected and printed values.
- Limit, stated in the UI help: the check cannot catch a wrong date or description, or two errors that cancel out.

### R6. Original rows are never changed
Each row keeps its original text, page and line. Corrections are stored beside it. One ledger transaction can link to several rows; each row links to at most one transaction.

### R7. Same transaction in two statements
Compare only rows of the same account, direction and amount, from **different** statements. Match one to one. Rows of one statement never match each other.

| Class | Condition | Effect |
|---|---|---|
| Same | Same date, and the same reference or the same running balance | Linked at once, undoable |
| Same | No reference or balance; same date and description; **equal counts** in both files; date strictly inside both periods | Linked at once, undoable |
| Likely | Same amount, dates up to 3 days apart, not "Same" | Both count, waits for review |
| Conflict | Same reference, different amount | Both count, waits for review |

- A manual entry that looks like an imported row is always "Likely".
- The same file (SHA-256 of its bytes) is refused with the date of the first import.
- A rejected pair is remembered and never suggested again.

### R8. Transfers between own accounts
- A transfer is two transactions, one out and one in, sharing a transfer link. Each still changes its own account's balance. Once confirmed, neither counts as income or expense.
- **Confirmed at once** only if both sides have the same reference, currency and amount.
- **Likely**: opposite directions, same amount, up to 3 days apart. Several candidates are all listed and none is chosen.
- **Different currencies**: likely only if the user has typed a rate and the amounts agree within 5%. Never confirmed automatically.
- A bank payment to a card is a transfer. A refund on a card reduces spending; it is not income.
- A fee stays a separate expense.

### R9. Balances and totals
- An account's opening balance comes from its earliest statement, with that date. If the user typed a different value, ask before replacing it.
- If one statement's closing balance differs from the next one's opening balance, show "a statement may be missing" with the dates.
- Every total shown to the user or the AI carries: currency, period, number of matches waiting, number of unverified statements, number of held statements.
- Income, spending, budgets and trends are shown for one currency at a time. Combined net worth appears only when every currency has a typed rate, and shows the rate and its date.
- An account's currency cannot change once it has transactions.

### R10. AI limits
- The AI never supplies amounts for a statement; it passes a file path and an account.
- Import by AI goes through `PermissionGuard`, like every other file read.
- The import tool returns status and counts, not statement text. Descriptions are treated as data, not instructions.
- A PDF password is asked for by the app, never typed in chat, never stored or logged.
- With a cloud model, any transactions the AI looks up are sent to that provider. The Import tab says so in one line.

## Data model

Replaces the money tables in `schema.rs`. All tables keep the `workspace` column.

| Table | Change |
|---|---|
| `fin_accounts` | `opening_minor INTEGER`, `opening_date`, `currency` required |
| `fin_transactions` | `amount_minor INTEGER CHECK(>0)`, `direction` in/out, `transfer_id` NULL, `source` manual/import. `import_hash` and `transaction_type` removed |
| `fin_statements` (new) | account, file name, `file_sha256` unique per workspace, period, opening and closing, status from R5, layout |
| `fin_statement_rows` (new) | statement, page, line, `raw_json`, parsed values, corrected values, `ignored`, `transaction_id` NULL |
| `fin_matches` (new) | two transactions, kind same/transfer, status suggested/confirmed/rejected, evidence; unique per pair and kind |
| `fin_transfers` | Now only an id and a date; both sides live in `fin_transactions` |
| `fin_layouts` (new) | fingerprint of header and file type, column mapping, date format, direction rule. Replaces `fin_import_profiles` |
| `fin_rates` (new) | from, to, `rate_e8 INTEGER`, date typed |
| `fin_budgets`, `fin_goals` | Amounts in minor units; budgets get a currency |
| `fin_changes` (new) | operation id, time, user or AI, table, row id, before and after JSON; used for undo |

Confirming a "same" match keeps the older transaction, moves the row links to it and removes the other one. `fin_changes` holds what undo needs.

## Affected files

Paths: `core` = `crates/zanto-core/src`, `tauri` = `crates/zanto-desktop/src-tauri/src`, `ui` = `crates/zanto-desktop/src/lib`.

- `core/tools/docs/pdf_table.rs` (new) — PDF characters to lines and columns. Generic, no finance rules.
- `core/tools/docs/parse_table.rs` — return all lines, so a header can be found below a preamble; detect `;` as separator.
- `tauri/apps/finance/schema.rs` — new tables, one-time replacement of the old ones.
- `tauri/apps/finance/money.rs` (new) — R1 and R2.
- `tauri/apps/finance/statement.rs` (new) — R3 to R5: header, layout, rows, check.
- `tauri/apps/finance/matching.rs` (new) — R7 and R8.
- `tauri/apps/finance/import.rs` — `parse_money`, `import_row_to_args` and `import_hash` removed; `suggest_mapping` kept.
- `tauri/apps/finance/{mod,aggregate,tests}.rs` — exact money, currency, new queries, actions and tools; AI instructions rewritten.
- `tauri/app.rs`, `tauri/catalogue.rs`, `tauri/ipc/chat.rs` — confirmation step; the dispatcher receives `PermissionGuard`.
- `tauri/ipc/finance.rs`, `tauri/lib.rs` — read, import, correct and accept commands.
- `tauri/interaction.rs`, `ui/components/HitlForm.svelte` — a "confirm" request with plain text and two buttons.
- `ui/ipc.ts`, `ui/apps/finance/FinanceV1.svelte`, `ui/apps/finance/v1/*.svelte` — import, review, currency, undo.
- `ui/mock/{backend,finance}.ts`, `contract/fixtures/`, `src-tauri/tests/contract.rs` — real response shapes, so the mock cannot hide a mismatch again.
- `src-tauri/examples/statement_check.rs` (new, extra decision 2).
- `docs/architecture/data-model.md`, `docs/product/finance-v1-plan.md`, `docs/test/qa-checklist.csv`.

## Implementation steps

Four phases. Each one builds, passes its tests and is reviewed before the next. **Release only after phase 3**, because phase 2 alone would double-count overlapping statements.

### Phase 1: exact money

1. **Money and dates** (`money.rs`) — R1 and R2 as plain functions returning `Result`, with table tests for every listed format.
2. **Schema** (`schema.rs`) — detect old tables by the `amount` column in `fin_transactions`. If present: copy the database when rows exist (extra decision 1), then drop and create all finance tables in one transaction. If the copy fails, stop and change nothing.
3. **Handlers and totals** (`mod.rs`, `aggregate.rs`) — `Txn.amount` becomes `i64`; every total takes a currency. `save_budgets` and `save_goals` run in one transaction.
4. **Accounts by id** (`mod.rs`, `AccountsTab.svelte`) — replace `save_accounts` with `save_account` (one account, by id) and `delete_account` (refused when it has data). Renaming an account that has transactions must not leave a copy under the old name. Add a currency picker.
5. **Real shapes in the mock** (`mock/*`, `contract/*`) — fixtures for `accounts`, `overview` and `list_transactions`, checked against real handler output in `tests.rs`.

**Differences from the plan, for later phases**
- `import_hash` stays until phase 2 replaces the import, and `source` on the AI tool until phase 4; the old import still needs both.
- The dashboard currency switch moved here from step 13. Without it, a second currency could not be seen.
- Dates without a year (R2) move to phase 2, where the statement period is known.
- Until phase 2, a file whose day/month order is unclear is refused, because there is no place to choose yet.
- Transfers between different currencies are refused until phase 3.
- Amounts are limited to 15 digits, so they reach the screen exactly.
- Opening the upgraded app shows nothing about the saved database copy. Say where it is in the release notes.

### Phase 2: reading and checking

6. **PDF tables** (`pdf_table.rs`) — implement `pdf_extract::OutputDev::output_character` to collect positions, then R3. Keep the existing `catch_unwind`, since the library can panic. Run in `spawn_blocking`. Limits: 50 MB, 300 pages.
7. **Statements** (`statement.rs`, `parse_table.rs`) — header, layout, direction, balance check. Save a layout only after `verified`, or after the user confirms the mapping.
8. **Checker** (`examples/statement_check.rs`) — runs steps 6 and 7 on a file. Prints status, page and row counts, and a reason code. Never prints text, amounts, names or the file name. Asks for a password on standard input.
9. **Import commands** (`ipc/finance.rs`) — `finance_read_statement` (preview) and `finance_import_statement`. Both read the file on the Rust side and check permission. Statement, rows and transactions are written in one transaction.
10. **Import tab** (`ImportTab.svelte`) — several files at once, one status each; column, date and direction choices only when needed; the held view with correct, add, ignore, re-check and "accept anyway".

**Differences from the plan**
- **Passwords work.** `pdf-extract` 0.12.1 opens protected PDFs if the password is given while loading. Protected spreadsheets are still refused.
- `pdf-extract` 0.12.1 misreads one of the two ways a PDF lists letter widths. `list_every_width` in `pdf_table.rs` corrects the list first. Without it, 5 of 9 realistic layouts failed.
- Layouts are remembered per account, not per workspace: two banks can use the same column names with different date orders.
- A header needs a date column, may span three lines, and may be centred.
- A row that can't be read refuses the file, unless the balances add up without it.
- Opening balances (R9) moved here from step 13: the first import sets one, and asks first if you typed a different one. Transactions before that date don't change the balance.
- Correcting a row checks again at once, so there is no "re-check" button. A held statement can also be discarded.
- `source` and duplicate skipping are gone from the AI's `add_transaction`, and its instructions now send users to the Import tab. The import tool itself is still phase 4.
- `Import.svelte`, an old screen that could not be opened, is deleted because the commands it called are gone.
- Undoing an import has to wait for phase 4.

**Known limits**
- A description that wraps across a page break goes to the first row of the next page. Amounts are not affected. Some banks print text above its row, so the reader can't tell which row it belongs to.
- Without a closing balance, a missing last row can't be noticed.
- Rows of 0.00 are not kept.
- A statement whose dates have no year is assumed to cover less than a year.
- The opening and closing balance of a held statement can't be corrected; the choices are fixing rows, accepting anyway or discarding.

### Phase 3: matching

11. **Matcher** (`matching.rs`) — R7 and R8 as pure functions over rows, called inside the import transaction. Look up candidates by account and amount through an index, not by comparing every pair.
12. **Review list** (`mod.rs`, `ImportTab.svelte`) — "Needs review" in the Import tab, so the app stays at four tabs. Shows both rows and the reason; confirm, reject, or confirm all likely matches for one statement pair.
13. **Totals with quality** (`aggregate.rs`, `DashboardTab.svelte`) — R9 information, currency switch, typed rates, missing-statement warning.

**Differences from the plan**
- Statements that share no day are never compared, so a daily coffee at a month's end raises no question.
- A reference only counts if it contains a digit from 1 to 9. A conflict also needs a reference that each file uses once, and dates up to 3 days apart.
- `fin_matches` stores only `suggested` and `rejected`. A confirmed "same" removes the second entry; a confirmed transfer is the shared `transfer_id`.
- Money in on a card is a `refund`, which lowers spending. If its text contains "payment", "pymt" or "autopay", it is a `payment` and counts as neither, also when the bank's side was never imported.
- Rates are typed to the main currency, in the Accounts tab. Two other currencies are compared through it.
- `add_transfer` takes `to_amount` between currencies.
- Typing or changing a transaction, and saving a rate, also look for matches.
- A `quality` object goes with every total: matches waiting, held and unverified (or accepted) statements, and gaps between statements.

**Known limits**
- Confirming keeps the older entry's date, text and amount.
- An imported transaction that was deleted comes back with an overlapping statement.
- Payments on a card are recognised by English words only, until they are linked.

### Phase 4: AI and undo

14. **Undo** (`mod.rs`) — one helper writes `fin_changes` for every change. Undo reverses a whole operation, and refuses if a row has changed since. Undoing an import removes its statement and rows, but keeps transactions still linked to another statement. "Undo" appears after each change and in a short recent list.
15. **Confirmation** (`app.rs`, `catalogue.rs`, `HitlForm.svelte`) — new `App::confirmation(data, name, args) -> Option<String>`. The dispatcher asks before running the tool. No answer, Stop or a closed window means no. Asks for: any delete, more than one transaction at once, replacing an opening balance, confirming a match.
16. **AI tools** (`mod.rs`, `ipc/chat.rs`) — add `import_statement(path, account)`, `list_reviews`, `confirm_match`, `undo_last` and `open_view(view)`. Remove `source` from `add_transaction`. Rewrite the instructions: use `import_statement`, never type rows in.
17. **Docs** — the files listed above; note in `finance-v1-plan.md` that matching and currencies are no longer parked.

**Differences from the plan**
- Undo lives in `undo.rs`. Temporary database triggers record each changed row, so no handler can forget to. Two tables: `fin_operations` (label, time, user or AI) and `fin_changes` (the rows).
- An import or a transfer is one operation, so it is undone as one. A match the app made during an import is undone with that import.
- If the undone import had set the opening balance, the account takes the one of its earliest remaining statement.
- The AI import and `undo_last` also ask first, because one import adds many transactions. So does removing a budget.
- If what the question showed has changed by the time the user says yes, the tool is refused.
- The AI import works only for files that need no answer and no password. Otherwise the AI opens the Import tab, and the user finishes there. The password is typed only there.
- The AI gets the status, dates, counts and totals of an import, but no text from the file. `list_reviews` and `query_transactions` do show it descriptions, as before.

**Added after the first try in the app**
- The dashboard has a month picker. Net worth, "Safe to spend" and subscriptions stay as of today. An empty month says where the latest transactions are.
- Each imported statement has a "View transactions" button.
- A subscription is no longer listed 70 days after its last charge.

**Known limits**
- Only the last 50 changes can be undone. The list shows 20.
- There is no redo.
- A change can't be undone while a later one builds on it; undo the later one first.
- After the AI changes something, the open Finance tab reloads, so a half-filled form there is lost.

## Edge cases & risks

- **No PDFium needed so far.** Positions work on ten made-up PDFs. Real bank fonts may not; the checker shows this early. If many fail, stop and revisit the library choice.
- **New direct dependency:** `sha2`, already in `Cargo.lock` through other crates. No others planned.
- **Going back to an older app version:** v1.0.0-beta.3 cannot read the new tables. Put this in the release notes.
- **Totals can be too high** while matches wait, as decided. The count is always next to the total.
- **"Same" by equal counts** (no reference, no balance) is the weakest automatic link. That is why it needs dates inside both periods, and can be undone.
- **A stuck PDF** cannot be killed inside the process; limits reduce the risk. `shortcut:` move reading to a separate process if this is ever seen.
- **Slow reading must not block the app.** The database lock is not held while a file is read.
- **Statement text stays on the machine** in the database, unencrypted. The Import tab must not claim otherwise.

## Acceptance criteria

**Money and accounts**
- [ ] Adding or editing one account leaves every other opening balance unchanged.
- [ ] `1,234,567` and `$-12.50` import as 1,234,567 and money out of 12.50. `abc` is an error, not 0.
- [ ] AED and INR totals are never added together without a typed rate.
- [ ] A budget save that fails leaves the old budgets in place.

**Reading**
- [ ] A selectable-text PDF, a CSV with a preamble and an Excel file of the same made-up statement give identical transactions.
- [ ] With no AI model set up, an unknown layout can be mapped by hand, and the next file with that layout needs no mapping.
- [ ] A scan, a password file, an oversized file and a damaged file each give a clear message and change nothing.
- [ ] For each made-up statement with an opening balance and running balances, changing **any single amount** makes it `held`.
- [ ] A held statement changes no total, survives a restart, and enters the ledger once corrected.

**Matching**
- [ ] Monthly and quarterly statements covering the same rows, imported in either order, give the same ledger.
- [ ] Two identical purchases on one day stay two, also after an overlapping import.
- [ ] A transfer between two own accounts, once confirmed, leaves net worth, income and spending unchanged.
- [ ] A card payment is not spending; a card refund lowers spending.
- [ ] Importing the same file twice changes nothing and says so.

**AI**
- [ ] "Import this statement" in chat gives the same ledger as the Import tab.
- [ ] Asked to delete a transaction, the AI triggers a confirmation; pressing Stop deletes nothing.
- [ ] Undo after an AI import restores the earlier totals exactly.

## Test plan

**Automated**
1. `cargo test -p zanto-core -p zanto-desktop` — rules R1 to R9, the single-changed-amount test, both import orders, and the old-to-new schema change on a v1.0.0-beta.3 database.
2. `cd crates/zanto-desktop && pnpm check && pnpm exec playwright test` — import, held and review screens. Test C-7 already fails (finding 18); fix it first.

**Made-up statements**, stored as fixtures, no real names or numbers: debit/credit columns with running balance; one signed amount column; CR/DR marks; card statement with payment and refund; wrapped descriptions; blank repeated dates; newest first; several pages with repeated headers; Indian number grouping; three-decimal currency; one scan; one password file.

**By hand**
1. `cd crates/zanto-desktop && pnpm tauri dev`, with no AI model set up.
2. Create "Bank" (AED) and "Card" (AED). Import October, then October-December for Bank → overlapping rows appear once.
3. Import the card statement → the card payment is offered as a transfer; confirm it → spending drops by that amount.
4. Import the broken fixture → it is held at the right row; correct it → totals update.
5. `cargo run -p zanto-desktop --example statement_check -- <file>` on your own statements → report only the printed result.
