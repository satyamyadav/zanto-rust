# Test data

Everything here is invented: the person "Sam Example", the shops and the amounts.
Except for `public/`, `blind/`, `blind2/`, `blind3/`, `blind4/`, `blind5/` and `cases/`, `scripts/make-testdata.py` writes everything: don't edit it by hand.
`scripts/make-testdata.py --check` tells you if it is out of date.

- `sam/ledger.json`: 3 accounts and 24 months of payments, the source of the statements.
- `sam/statements/`: files as a bank would give them. The two `bank` files with September overlap.
- `edge/`: one small file for each difficult case. They have nothing to do with the ledger.
- `banks/`: files in the styles of banks in the US, the UK, India and the Gulf, typed by hand.
- `public/`: invented statements by other people, see `public/SOURCES.md`. Expected files made by hand.
- `blind/`: files by a tester who had never seen the reader. The expected results are as the tester wrote them
  before the first run; where zanto differs, the test names it and says why. Never fit them to the reader.
- `blind2/`: the same by a second tester. A few invented names were replaced before they were added here.
- `blind3/`: the same by a third tester. Only the form of the answers was changed: `ask` and `refused` without
  their reason, and the answer to a question as zanto takes it.
- `blind4/`: the same by a fourth tester. Only the form was changed: `or` holds what the tester allows as well, a balance
  that no line prints is null, a line of 0.00 is left out where the tester allows both, and payments that a file prints
  in sections are in that order. A file with a mistake (`FAULT`) may have any outcome but `checked`.
- `blind5/`: the same by a fifth tester. Only the form was changed, as in `blind4/`. A PDF's name may go on, since the tester
  took its first line, and the columns are given where a file doesn't name them in English.
- `scan-trial/`: ten statements to print and scan, with the expected result beside each, from `scripts/make-scan-trial.py`.
- `scans/`: the same ten made to look scanned, from `scripts/make-scans.swift`. Score them with
  `cargo test -p zanto-desktop the_ten_scans -- --ignored --nocapture`.
- `cases/`: small files from a review, each for one way in which a file was read wrongly.
- `expected/`: for each file, what a correct reader finds (`<file name>.json`).

Amounts are whole cents (in yen: whole yen). Negative means money out, and on a card money owed.
`transfer` is the id of the other side. `opening_cents` in the ledger is before the first payment.
In `expected/`, rows are oldest first, or as printed if a statement has them in sections. `opening_cents` and `closing_cents` are null if the file has
no English line for them, even if it has a balance in each row. `outcome` is one of:

- `checked`: the balances add up. `held`: they don't. `not_checked`: the file has no balances.
- `refused:<why>`: zanto can't read it. No rows.
- `ask:<what>`: zanto must ask. `answer` is the right answer and `then` the outcome after it.
  The rows are those after the answer. Rows in another currency don't belong in the account.

Outside of `sam/`, `edge/` and `banks/` a file can have more than one good outcome (`or`), `ask` and `refused` stand for any reason,
and `"spaces_count": false` means that only the letters of a name are compared. More fields, each only where it is needed:

- `if_checked`: other `rows`, or a `note` that must be shown, if zanto finds that the balances add up.
- `note`: the user must be told that something wasn't understood.
- `or_dates`: a second date for each row that is as good. `more_name_is_fine`: a name may go on in another script.
- `short_name_needs_note`: a name may be a part of the right one, if the user is told. `any_balance`: the balances aren't compared.

Compare with zanto: `cargo run -p zanto-desktop --example statement_check -- --expect <json> <file>`.
For `ask:` files add `--choices <json>` to give the answer; without it the rows aren't compared and
the result isn't "same".
For speed tests: `scripts/make-testdata.py --large <folder>` writes 20,000 payments.
