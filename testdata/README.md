# Test data

Everything here is invented: the person "Sam Example", the shops and the amounts.
Do not edit these files by hand. `scripts/make-testdata.py` writes them, and
`scripts/make-testdata.py --check` tells you if they are out of date.

- `sam/ledger.json`: 3 accounts and 24 months of payments, the source of the statements.
- `sam/statements/`: files as a bank would give them. The two `bank` files with September overlap.
- `edge/`: one small file for each difficult case. They have nothing to do with the ledger.
- `expected/`: for each file, what a correct reader finds (`<file name>.json`).

Amounts are whole cents. Negative means money out. A card's balance is negative when money is owed.
`transfer` is the id of the other side. `opening_cents` in the ledger is before the first payment.

In `expected/`, rows are oldest first. `opening_cents` and `closing_cents` are null if the file has
no line for them, even if it has a balance in each row. `outcome` is one of:

- `checked`: the balances add up. `held`: they don't. `not_checked`: the file has no balances.
- `ask:<what>`: zanto must ask. `answer` is the right answer and `then` the outcome after it.
  The rows are those after the answer. Rows in another currency don't belong in the account.

For speed tests: `scripts/make-testdata.py --large <folder>` writes 20,000 payments.
