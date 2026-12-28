#!/usr/bin/env python3
"""Make the invented test data in testdata/. Same bytes on every run.

  make-testdata.py                  write testdata/
  make-testdata.py --check          compare testdata/ with a fresh copy
  make-testdata.py --large FOLDER   write a ledger with 20,000 payments to FOLDER
"""
import csv
import hashlib
import io
import json
import random
import re
import sys
import tempfile
import zipfile
from calendar import monthrange
from datetime import date, datetime
from pathlib import Path
from xml.etree import ElementTree
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent.parent / "testdata"
LAST_YEAR, LAST_MONTH = 2026, 11
LARGE = 20_000
RNG = random.Random()

GROCERIES = ["ZORBLAT MARKET", "QUIMBLE GROCER", "PRETENDLY FRESH"]
DINING = ["FIZZWOCK CAFE", "NOODLEFROG BISTRO", "PICKLEMOOSE DINER", "WAFFLEGNOME BAKERY"]
TRANSPORT = ["TRUNDLEBUS TICKETS", "GLUGALOT FUEL"]
SHOPPING = ["SPROCKLE HARDWARE", "BUMBLEPAGE BOOKS", "SOCKWOMBLE CLOTHING"]
UNKNOWN = ["QX7 MERCH SVC", "ZBT ONLINE", "CASH WITHDRAWAL ATM"]

ACCOUNTS = [
    {"id": "bank", "name": "Everyday Account", "type": "checking", "opening_cents": 320000},
    {"id": "savings", "name": "Savings Account", "type": "savings", "opening_cents": 150000},
    {"id": "card", "name": "Credit Card", "type": "credit", "opening_cents": -41235},
]
LARGE_ACCOUNTS = [
    {"id": "second", "name": "Second Account", "type": "checking", "opening_cents": 9000000},
    {"id": "cash", "name": "Cash", "type": "cash", "opening_cents": 9000000},
]

# File: account, first month, last month.
STATEMENTS = {
    "bank-2026-07-to-09.csv": ("bank", "2026-07", "2026-09"),
    "bank-2026-09.csv": ("bank", "2026-09", "2026-09"),
    "bank-2026-10.csv": ("bank", "2026-10", "2026-10"),
    "bank-2026-11.csv": ("bank", "2026-11", "2026-11"),
    "savings-2026-06-to-11.xlsx": ("savings", "2026-06", "2026-11"),
    "card-2026-10.csv": ("card", "2026-10", "2026-10"),
    "card-2026-11.pdf": ("card", "2026-11", "2026-11"),
}
PASSWORD = "testville"

README = """\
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
"""


# ---- ledger ----

# Only random() is promised to give the same numbers in every Python version.
def between(low, high):
    return low + int(RNG.random() * (high - low + 1))


def pick(items):
    return items[between(0, len(items) - 1)]


def make_ledger(month_count, total=None):
    RNG.seed(20261130)
    accounts = [dict(a, currency="USD") for a in ACCOUNTS + (LARGE_ACCOUNTS if total else [])]
    last = LAST_YEAR * 12 + LAST_MONTH - 1
    months = [(n // 12, n % 12 + 1) for n in range(last - month_count + 1, last + 1)]
    payments = []
    balance = {a["id"]: a["opening_cents"] for a in accounts}
    month_ends = {a["id"]: {} for a in accounts}

    def add(account, day, description, cents, category=None):
        payments.append({"id": "", "account": account, "date": f"{year}-{month:02}-{day:02}",
                         "description": description, "cents": cents, "category": category, "transfer": None})
        balance[account] += cents
        return payments[-1]

    def transfer(source, day, text, target, target_day, target_text, cents):
        out, into = add(source, day, text, -cents), add(target, target_day, target_text, cents)
        out["transfer"], into["transfer"] = into, out

    def buy(shops, low, high, category, on_card):
        shop, day, cents = pick(shops), between(1, days), -between(low, high)
        if RNG.random() < on_card:
            return add("card", day, f"{shop} TESTVILLE", cents, category)
        return add("bank", day, f"POS {shop} #{between(1, 40):04} TESTVILLE", cents, category)

    for index, (year, month) in enumerate(months):
        days = monthrange(year, month)[1]
        key, owed = f"{year}-{month:02}", -balance["card"]
        add("bank", 1, "DIRECT DEBIT MOCKINGTON HOMES RENT", -145000, "rent")
        add("bank", 25, "ZIBBLE WORKS PAYROLL", 335000, "salary")
        add("bank", 12, "DIRECT DEBIT VOLTWICK ENERGY", -between(6000, 11500), "utilities")
        if month % 3 == 1:
            add("bank", 15, "DIRECT DEBIT UMBRELLAPHANT INSURANCE", -18600, "insurance")
        if key <= "2026-05":
            add("bank", 5, "DIRECT DEBIT GRIBBET GYM", -3400, "subscriptions")
        add("card", 8, f"PLONKVID *{between(1000, 9999)}", -1299 if key < "2026-03" else -1549, "subscriptions")
        add("card", 17, "WUMBLESONG MUSIC", -999, "subscriptions")
        transfer("bank", 26, "TRANSFER TO SAVINGS", "savings", 26, "TRANSFER FROM EVERYDAY ACCOUNT", 40000)
        transfer("bank", 20, "CARD PAYMENT", "card", 21, "PAYMENT RECEIVED THANK YOU", owed)
        if key == "2026-07":
            transfer("savings", 3, "TRANSFER TO EVERYDAY ACCOUNT", "bank", 3, "TRANSFER FROM SAVINGS", 90000)
        for _ in range(between(8, 11)):
            buy(GROCERIES, 1200, 8500, "groceries", 0.5)
        for _ in range(between(9, 13)):
            buy(DINING, 450, 4200, "dining", 0.7)
        for _ in range(between(5, 9)):
            buy(TRANSPORT, 275, 4800, "transport", 0.4)
        for _ in range(between(2, 4)):
            bought = buy(SHOPPING, 1500, 9000, "shopping", 0.8)
        if index % 3 == 1:
            refund = -bought["cents"] // 2
            add(bought["account"], days, "REFUND " + bought["description"], refund, "shopping")
        for _ in range(between(2, 4)):
            buy(UNKNOWN, 1000, 6000, None, 0.3)
        if key == "2026-09":  # two real purchases that look the same
            for _ in range(2):
                add("bank", 14, "POS FIZZWOCK CAFE #0007 TESTVILLE", -475, "dining")
        add("savings", days, "INTEREST", balance["savings"] // 400, "interest")
        if total:
            left = total - len(payments)
            for _ in range(left // (month_count - index) if index < month_count - 1 else left):
                add(pick(["second", "cash"]), between(1, days), f"POS {pick(DINING)} #{between(1, 40):04}",
                    -between(50, 900), "dining")
        for account, cents in balance.items():
            month_ends[account][key] = cents

    payments.sort(key=lambda p: p["date"])
    for number, p in enumerate(payments, 1):
        p["id"] = f"p{number:05}"
    for p in payments:
        p["transfer"] = p["transfer"] and p["transfer"]["id"]
    return {
        "person": "Sam Example",
        "first_month": "%d-%02d" % months[0],
        "last_month": "%d-%02d" % months[-1],
        "accounts": accounts,
        "budgets": [{"category": c, "cents": n} for c, n in
                    [("groceries", 45000), ("dining", 25000), ("transport", 16000), ("shopping", 15000)]],
        "goals": [
            {"name": "Rainy day", "kind": "savings", "account": "savings", "target_cents": 1500000, "date": "2027-12-31"},
            {"name": "Clear the card", "kind": "debt", "account": "card", "target_cents": 0, "date": "2027-06-30"},
        ],
        "month_end_balances": month_ends,
        "payments": payments,
    }


# ---- file formats ----

def one_per_line(data, key):
    """JSON with each item of data[key] on its own line."""
    text = json.dumps(dict(data, **{key: []}), indent=1, ensure_ascii=False)
    lines = ",\n".join("  " + json.dumps(item, ensure_ascii=False) for item in data[key])
    return (text.replace(f'"{key}": []', f'"{key}": [\n{lines}\n ]') + "\n").encode()


def money(cents, group="", point="."):
    whole = f"{abs(cents) // 100:,}".replace(",", group)
    return f"{'-' if cents < 0 else ''}{whole}{point}{abs(cents) % 100:02}"


def make_csv(rows, delimiter=","):
    out = io.StringIO()
    csv.writer(out, delimiter=delimiter, lineterminator="\n").writerows(rows)
    return out.getvalue()


def make_xlsx(rows):
    """Text cells, `date` cells and amounts in cents (int)."""
    def cell(value):
        if isinstance(value, date):
            return f'<c s="1"><v>{(value - date(1899, 12, 30)).days}</v></c>'
        if isinstance(value, int):
            return f"<c><v>{money(value)}</v></c>"
        return f'<c t="inlineStr"><is><t>{escape(value)}</t></is></c>'

    head = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
    main = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    package = "http://schemas.openxmlformats.org/package/2006"
    kind = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    parts = {
        "[Content_Types].xml": f'<Types xmlns="{package}/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        f'<Override PartName="/xl/workbook.xml" ContentType="{kind}.sheet.main+xml"/>'
        f'<Override PartName="/xl/worksheets/sheet1.xml" ContentType="{kind}.worksheet+xml"/>'
        f'<Override PartName="/xl/styles.xml" ContentType="{kind}.styles+xml"/></Types>',
        "_rels/.rels": f'<Relationships xmlns="{package}/relationships">'
        f'<Relationship Id="r1" Type="{office}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'<workbook {main} xmlns:r="{office}"><sheets>'
        '<sheet name="Statement" sheetId="1" r:id="r1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'<Relationships xmlns="{package}/relationships">'
        f'<Relationship Id="r1" Type="{office}/worksheet" Target="worksheets/sheet1.xml"/>'
        f'<Relationship Id="r2" Type="{office}/styles" Target="styles.xml"/></Relationships>',
        "xl/styles.xml": f'<styleSheet {main}><fonts count="1"><font/></fonts><fills count="1"><fill/></fills>'
        '<borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs>'
        '<cellXfs count="2"><xf/><xf numFmtId="14" applyNumberFormat="1"/></cellXfs></styleSheet>',
        "xl/worksheets/sheet1.xml": f"<worksheet {main}><sheetData>"
        + "".join(f"<row>{''.join(map(cell, row))}</row>" for row in rows) + "</sheetData></worksheet>",
    }
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as archive:
        for name, text in parts.items():
            info = zipfile.ZipInfo(name, (2026, 12, 1, 0, 0, 0))
            info.create_system = 3  # else it depends on the computer
            archive.writestr(info, head + text)
    return out.getvalue()


def rc4(key, data):
    s, j, out = list(range(256)), 0, bytearray()
    for i in range(256):
        j = (j + s[i] + key[i % len(key)]) % 256
        s[i], s[j] = s[j], s[i]
    i = j = 0
    for byte in data:
        i = (i + 1) % 256
        j = (j + s[i]) % 256
        s[i], s[j] = s[j], s[i]
        out.append(byte ^ s[(s[i] + s[j]) % 256])
    return bytes(out)


def pdf_lock(password, file_id):
    """Key and /Encrypt entry of the PDF standard security handler, revision 3 (RC4, 128 bit)."""
    fill = bytes.fromhex("28BF4E5E4E758A4164004E56FFFA01082E2E00B6D0683E802F0CA9FE6453697A")
    padded = (password.encode() + fill)[:32]

    def md5_51(data):
        for _ in range(51):
            data = hashlib.md5(data).digest()
        return data

    def rc4_20(key, data):
        for i in range(20):
            data = rc4(bytes(k ^ i for k in key), data)
        return data

    owner = rc4_20(md5_51(padded), padded)
    key = md5_51(padded + owner + (-4).to_bytes(4, "little", signed=True) + file_id)
    user = rc4_20(key, hashlib.md5(fill + file_id).digest()) + bytes(16)
    return key, f"<</Filter/Standard/V 2/R 3/Length 128/P -4/O<{owner.hex()}>/U<{user.hex()}>>>"


def make_pdf(pages, password=None, scanned=False):
    """Pages of (x, y from the top, text). Text that starts with ">" ends at x.
    `scanned`: each page is a picture, with the text invisible on top of it."""
    widths = {**dict.fromkeys("0123456789", 5.56), ",": 2.78, ".": 2.78, " ": 2.78, "-": 3.33, "C": 7.22, "R": 7.22, "D": 7.22, "r": 3.33,
              "A": 6.67, "B": 6.67, "M": 8.33, "N": 7.22, "O": 7.78, "P": 6.67, "a": 5.56, "c": 5.0, "e": 5.56, "i": 2.22, "l": 2.22, "m": 8.33, "n": 5.56, "o": 5.56, "t": 2.78, "u": 5.56, "y": 5.0}
    file_id = hashlib.md5(b"testdata").digest()
    key, lock = pdf_lock(password, file_id) if password else (None, None)
    objects = [b"<</Type/Catalog/Pages 2 0 R>>",
               f"<</Type/Pages/Count {len(pages)}/Kids[{' '.join(f'{4 + 2 * i} 0 R' for i in range(len(pages)))}]>>".encode(),
               b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"]
    if scanned:
        first = 4 + 2 * len(pages)
        picture = b"<</Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8/Length 1>>stream\n\xf0\nendstream"
    for page in pages:
        body = "q 600 0 0 800 0 0 cm /P Do Q 3 Tr\n" if scanned else ""
        for x, y, text in page:
            if text.startswith(">"):
                text = text[1:]
                x -= sum(widths[c] for c in text)
            body += f"BT /F1 10 Tf {x:.2f} {800 - y} Td ({text}) Tj ET\n"
        data, number = body.encode("cp1252"), len(objects) + 2
        if key:
            data = rc4(hashlib.md5(key + number.to_bytes(3, "little") + bytes(2)).digest(), data)
        objects.append(b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Resources<</Font<</F1 3 0 R>>%s>>"
                       b"/Contents %d 0 R>>" % (b"/XObject<</P %d 0 R>>" % first if scanned else b"", number))
        objects.append(b"<</Length %d>>stream\n%s\nendstream" % (len(data), data))
    if scanned:
        objects.append(picture)
    if lock:
        objects.append(lock.encode())
    out, offsets = b"%PDF-1.5\n", b""
    for number, body in enumerate(objects, 1):
        offsets += b"%010d 00000 n \n" % len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    size = len(objects) + 1
    encrypt = b"/Encrypt %d 0 R" % len(objects) if lock else b""
    return out + b"xref\n0 %d\n0000000000 65535 f \n%strailer\n<</Size %d/Root 1 0 R%s/ID[<%s><%s>]>>\nstartxref\n%d\n%%%%EOF\n" % (
        size, offsets, size, encrypt, file_id.hex().encode(), file_id.hex().encode(), len(out))


# ---- the files ----

def expected(rows, outcome, opening=None, closing=None, account="checking", currency="USD", **ask):
    """`rows`: (date, description, cents) and, if it isn't the account's, the currency."""
    return one_per_line({
        "account_type": account, "account_currency": currency, "outcome": outcome, **ask,
        "opening_cents": opening, "closing_cents": closing,
        "rows": [{"date": r[0], "description": r[1], "cents": r[2], "currency": r[3] if len(r) > 3 else currency}
                 for r in rows],
    }, "rows")


def with_balance(rows, balance):
    out = []
    for day, text, cents in rows:
        balance += cents
        out.append((day, text, cents, balance))
    return out


def month_before(month):
    year, number = map(int, month.split("-"))
    return f"{year - 1}-12" if number == 1 else f"{year}-{number - 1:02}"


def sam_statements(ledger):
    files = {}
    for name, (account, first, last) in STATEMENTS.items():
        kind = next(a["type"] for a in ledger["accounts"] if a["id"] == account)
        opening = ledger["month_end_balances"][account][month_before(first)]
        rows = [(p["date"], p["description"], p["cents"]) for p in ledger["payments"]
                if p["account"] == account and first <= p["date"][:7] <= last]
        full = with_balance(rows, opening)
        closing, printed, outcome, ask = full[-1][3], (None, None), "checked", {}

        def day(iso, style):
            return date.fromisoformat(iso).strftime(style)

        if name in ("bank-2026-07-to-09.csv", "bank-2026-09.csv"):
            body = [(day(d, "%m/%d/%Y"), t, money(c), money(b)) for d, t, c, b in full]
            if first != last:
                body.reverse()  # newest first
            data = make_csv([("Date", "Description", "Amount", "Balance")] + body).encode()
        elif name == "bank-2026-10.csv":
            printed = (opening, closing)
            data = make_csv(
                [("Example Bank",), ("Account", "Everyday Account"), ("Period", "01 Oct 2026 to 31 Oct 2026"),
                 ("Opening balance", money(opening, ",")), (), ("Date", "Description", "Debit", "Credit", "Balance")]
                + [(day(d, "%d %b %Y"), t, money(-c, ",") if c < 0 else "", money(c, ",") if c > 0 else "", money(b, ","))
                   for d, t, c, b in full]
                + [(), ("Closing balance", money(closing, ","))]).encode()
        elif name == "bank-2026-11.csv":
            data = make_csv([("Date", "Description", "Amount", "Balance")] + [
                (day(d, "%d.%m.%Y"), t, money(c, ".", ","), money(b, ".", ",")) for d, t, c, b in full], ";").encode()
        elif name.endswith(".xlsx"):
            data = make_xlsx([("Date", "Description", "Amount", "Balance")] + [
                (date.fromisoformat(d), t, c, b) for d, t, c, b in full])
        elif name == "card-2026-10.csv":
            # Purchases are positive here, but other banks do the opposite, and no balance settles it.
            outcome, ask = "ask:direction", {"answer": {"unsignedIs": "out"}, "then": "not_checked"}
            data = make_csv([("Date", "Description", "Amount")] + [(d, t, money(-c)) for d, t, c in rows]).encode()
        else:
            printed = (opening, closing)
            lines = [(day(d, "%d %b"), t, ">" + money(abs(c), ",") + (" CR" if c > 0 else "")) for d, t, c in rows]
            half = len(lines) // 2 + 1
            pages = []
            for number, part in enumerate((lines[:half], lines[half:]), 1):
                page = [(50, 40, "Example Bank credit card statement"), (500, 40, f"Page {number} of 2")]
                if number == 1:
                    page += [(50, 60, "Sam Example"), (50, 80, "Statement period 01 Nov 2026 to 30 Nov 2026"),
                             (50, 100, "Previous balance"), (550, 100, ">" + money(-opening, ","))]
                page += [(50, 130, "Date"), (120, 130, "Description"), (512, 130, "Amount")]
                for i, (when, text, amount) in enumerate(part):
                    page += [(50, 150 + 16 * i, when), (120, 150 + 16 * i, text), (550, 150 + 16 * i, amount)]
                pages.append(page)
            pages[1] += [(50, 170 + 16 * len(part), "New balance"), (550, 170 + 16 * len(part), ">" + money(-closing, ","))]
            data = make_pdf(pages)
        files[f"sam/statements/{name}"] = data
        files[f"expected/sam/statements/{name}.json"] = expected(rows, outcome, *printed, account=kind, **ask)
    return files


def edge_files():
    files = {}

    def edge(name, data, rows, outcome, **more):
        files[f"edge/{name}"] = data if isinstance(data, bytes) else data.encode()
        files[f"expected/edge/{name}.json"] = expected(rows, outcome, **more)

    rows = [("2026-11-03", "ZORBLAT MARKET", -4250), ("2026-11-05", "ZIBBLE WORKS PAYROLL", 150000),
            ("2026-11-17", "FIZZWOCK CAFE", -875), ("2026-11-30", "GLUGALOT FUEL", -3600)]
    head = ("Date", "Description", "Amount")
    plain = [(d, t, money(c)) for d, t, c in rows]
    full = [head + ("Balance",)] + [(d, t, money(c), money(b)) for d, t, c, b in with_balance(rows, 100000)]

    edge("two-amount-columns.csv", make_csv([head + ("Amount (AED)",)] + [
        (d, t, money(c), money(c * 367 // 100)) for d, t, c in rows]),
        rows, "ask:amount_column", answer={"columns": {"amount": 2}}, then="not_checked")

    currencies = ["USD", "USD", "EUR", "USD"]
    edge("currency-column.csv", make_csv([head + ("Currency",)] + [r + (c,) for r, c in zip(plain, currencies)]),
         [r + (c,) for r, c in zip(rows, currencies)], "ask:currency",
         answer={"otherCurrency": "skip"}, then="not_checked")

    left_out = [("2026-11-18", "NOODLEFROG BISTRO", "-23.40", "Cancelled"), ("2026-11-30", "PLONKVID *1234", "-15.49", "Pending")]
    edge("status-column.csv", make_csv([head + ("Status",)] + sorted([r + ("Completed",) for r in plain] + left_out)),
         rows, "not_checked")

    # The sum of all payments above it, so nobody has to be asked.
    edge("dated-total-row.csv", make_csv([head] + plain + [("2026-11-30", "Total", money(sum(r[2] for r in rows)))]),
         rows, "not_checked")

    accents = [("2026-11-03", "CAFÉ MÜSLI – TESTVILLE", -4250)] + rows[1:]
    text = make_csv([full[0], ("2026-11-03", accents[0][1]) + full[1][2:]] + full[2:])
    edge("windows-1252.csv", text.encode("cp1252"), accents, "checked")
    edge("utf-16.csv", b"\xff\xfe" + text.encode("utf-16-le"), accents, "checked")

    edge("date-without-separators.csv", make_csv([full[0]] + [(r[0].replace("-", ""),) + r[1:] for r in full[1:-1]] + [
        ("20261231",) + full[-1][1:]]), rows[:-1] + [("2026-12-31",) + rows[-1][1:]], "checked")

    edge("csv-text.xls", make_csv(full), rows, "checked")
    edge("html-table.xls", '<html><head><meta charset="utf-8"></head><body><table>\n' + "".join(
        "<tr>" + "".join(f"<td>{escape(cell)}</td>" for cell in r) + "</tr>\n" for r in full) + "</table></body></html>\n",
        rows, "checked")

    # The balance falls by the amount and the fee, and the fee is a payment of its own.
    fees = [rows[0], rows[1], rows[2], ("2026-11-17", "FIZZWOCK CAFE", -150), rows[3]]
    after = with_balance(fees, 100000)
    edge("fee-column.csv", make_csv([head + ("Fee", "Balance")] + [
        plain[0] + ("0.00", money(after[0][3])), plain[1] + ("0.00", money(after[1][3])),
        plain[2] + ("1.50", money(after[3][3])), plain[3] + ("0.00", money(after[4][3]))]), fees, "checked")

    edge("german-headers.csv", make_csv([("Buchungstag", "Verwendungszweck", "Betrag")] + [
        (f"{d[8:]}.{d[5:7]}.{d[:4]}", t, money(c, ".", ",")) for d, t, c in rows], ";"), rows, "ask:columns",
        currency="EUR", answer={"columns": {"date": 0, "description": 1, "amount": 2}},
        then="not_checked")

    edge("description-and-details.csv", make_csv([("Date", "Details", "Description", "Amount", "Balance")] + [
        (r[0], f"Card terminal {n}") + r[1:] for n, r in enumerate(full[1:], 1)]), rows, "checked")

    wrong = rows[:2] + [("2026-11-17", "FIZZWOCK CAFE", -785)] + rows[3:]
    edge("balance-does-not-add-up.csv", make_csv(full[:3] + [full[3][:2] + ("-7.85", full[3][3])] + full[4:]), wrong, "held")

    slashed = [f"{d[8:]}/{d[5:7]}/{d[:4]}" for d, _, _ in rows]
    american = [f"{d[5:7]}/{d[8:]}/{d[:4]}" for d, _, _ in rows]
    after = [b for *_, b in with_balance(rows, 100000)]
    edge("us-parentheses.csv", make_csv([head + ("Balance",)] + [
        (d, r[1], f"(${money(-r[2], ',')})" if r[2] < 0 else "$" + money(r[2], ","), "$" + money(b, ","))
        for d, r, b in zip(american, rows, after)]), rows, "checked")
    edge("trailing-minus.csv", make_csv([head + ("Balance",)] + [
        (d, r[1], money(abs(r[2]), ",") + ("-" if r[2] < 0 else ""), money(b, ",")) for d, r, b in zip(american, rows, after)]),
        rows, "checked")
    edge("debit-or-credit-column.csv", make_csv([("Date", "Description", "Type", "Amount", "Balance")] + [
        (d, r[1], "Debit" if r[2] < 0 else "Credit", money(abs(r[2])), money(b)) for d, r, b in zip(slashed, rows, after)]),
        rows, "checked", currency="GBP")
    edge("overdrawn.csv", make_csv([("Opening balance", "-500.00"), head + ("Balance",)] + [
        r[:2] + (money(r[2]), money(b)) for r, (*_, b) in zip(rows, with_balance(rows, -50000))]), rows, "checked", opening=-50000)

    def lakh(cents):
        """1234567.89 as 12,34,567.89"""
        whole, small = f"{abs(cents) / 100:.2f}".split(".")
        return re.sub(r"(?<=\d)(?=(\d\d)*\d{3}$)", ",", whole) + "." + small

    rupees = [("2026-11-03", "UPI ZORBLAT MARKET", -425050), ("2026-11-05", "NEFT ZIBBLE WORKS PAYROLL", 12345670),
              ("2026-11-17", "ATM TESTVILLE", -1000000), ("2026-11-30", "RENT NOVEMBER", -2500000)]
    after = with_balance(rupees, 1234567800)
    edge("india-withdrawal-deposit.csv", make_csv(
        [("Date", "Narration", "Chq./Ref.No.", "Value Dt", "Withdrawal Amt.", "Deposit Amt.", "Closing Balance")] + [
            (f"{d[8:]}/{d[5:7]}/26", t, f"00000{n}", f"{d[8:]}/{d[5:7]}/26", lakh(c) if c < 0 else "", lakh(c) if c > 0 else "", lakh(b))
            for n, (d, t, c, b) in enumerate(after, 1)]), rupees, "checked", currency="INR")
    page = [(50, 40, "Example Bank, account statement from 01/11/2026 to 30/11/2026"),
            (50, 70, "Opening Balance"), (550, 70, ">" + lakh(1234567800) + " Cr"),
            (50, 100, "Date"), (130, 100, "Particulars"), (383, 100, "Amount"), (512, 100, "Balance")]
    for i, (d, t, c, b) in enumerate(after):
        page += [(50, 120 + 16 * i, f"{d[8:]}/{d[5:7]}/{d[:4]}"), (130, 120 + 16 * i, t),
                 (420, 120 + 16 * i, f">{lakh(c)} {'Dr' if c < 0 else 'Cr'}"), (550, 120 + 16 * i, f">{lakh(b)} Cr")]
    edge("india-cr-dr.pdf", make_pdf([page]), rupees, "checked", opening=1234567800, currency="INR")

    # Three decimals: the minor unit is a thousandth.
    fils = [("2026-11-03", "ZORBLAT MARKET", -4250), ("2026-11-05", "ZIBBLE WORKS PAYROLL", 1150000),
            ("2026-11-17", "FIZZWOCK CAFE", -875), ("2026-11-30", "GLUGALOT FUEL", -3600)]
    edge("gulf-three-decimals.csv", make_csv([head + ("Balance",)] + [
        (day, r[1], f"{r[2] / 1000:,.3f}", f"{b / 1000:,.3f}") for day, r, (*_, b) in zip(slashed, fils, with_balance(fils, 1000000))]),
        fils, "checked", currency="KWD")

    # The day only once, long text over two lines, and the headings again on the next page.
    pounds = [("2026-11-03", "CARD PAYMENT TO ZORBLAT MARKET TESTVILLE", -4250), ("2026-11-03", "FIZZWOCK CAFE", -875),
              ("2026-11-05", "ZIBBLE WORKS PAYROLL", 150000), ("2026-11-17", "FIZZWOCK CAFE", -875),
              ("2026-11-17", "STANDING ORDER RENT FLAT 2", -60000), ("2026-11-30", "GLUGALOT FUEL", -3600)]
    after, pages, before = with_balance(pounds, 100000), [], None
    for number, part in enumerate((after[:3], after[3:]), 1):
        start = part[0][3] - part[0][2]
        page = [(50, 40, "Example Bank"), (50, 60, "Statement 01 November 2026 to 30 November 2026"), (500, 40, f"Page {number} of 2"),
                (50, 100, "Date"), (120, 100, "Details"), (342, 100, "Paid out"), (433, 100, "Paid in"), (512, 100, "Balance"),
                (120, 120, "Balance brought forward"), (550, 120, ">" + money(start, ","))]
        y = 140
        for d, t, c, b in part:
            words = t.split(" ")
            page += [(120, y, " ".join(words[:4])), (380 if c < 0 else 465, y, ">" + money(abs(c), ",")), (550, y, ">" + money(b, ","))]
            if d != before:
                page.append((50, y, date.fromisoformat(d).strftime("%d %b %y")))
            if words[4:]:
                y += 12
                page.append((120, y, " ".join(words[4:])))
            y, before = y + 18, d
        page.append((120, y, "Balance carried forward"))
        page.append((550, y, ">" + money(part[-1][3], ",")))
        pages.append(page)
    edge("uk-two-pages.pdf", make_pdf(pages), pounds, "checked", opening=100000, closing=after[-1][3], currency="GBP")

    pages = [[(50, 40, "Example Bank"), (50, 60, f"Account number: 0000 {number}"), (50, 100, "Date"), (150, 100, "Description"), (362, 100, "Amount")]
             + [(x, 120 + 16 * i, text) for i, (d, t, c) in enumerate(plain) for x, text in ((50, d), (150, t), (400, ">" + c))]
             for number in (1111, 2222)]
    edge("two-accounts.pdf", make_pdf(pages), [], "refused:several_accounts")
    edge("scan-with-hidden-text.pdf", make_pdf(pages[:1], scanned=True), [], "refused:scan")

    page = [(50, 40, "Example Bank statement"), (50, 60, "Statement period 01 Nov 2026 to 30 Nov 2026")]
    for i, (d, t, amount, balance) in enumerate(full):
        mark = ">" if i else ""
        page += [(50, 100 + 16 * i, d), (150, 100 + 16 * i, t),
                 (400 if i else 362, 100 + 16 * i, mark + amount), (500 if i else 461, 100 + 16 * i, mark + balance)]
    edge("password.pdf", make_pdf([page], PASSWORD), rows, "ask:password", answer={"password": PASSWORD}, then="checked")
    return files


# ---- one file per style of bank, typed by hand: first what is in it, then the file ----

# File: account, currency, outcome, opening, closing, rows.
BANKS = {
    "us-check-number.csv": ("checking", "USD", "checked", None, None, [
        ("2026-11-02", "CHECK", -12500), ("2026-11-05", "ZIBBLE WORKS PAYROLL", 184022),
        ("2026-11-05", "CHECK", -6000), ("2026-11-19", "ZORBLAT MARKET", -8419)]),
    "us-credit-union.csv": ("checking", "USD", "checked", None, None, [
        ("2026-11-03", "ZORBLAT MARKET", -4250), ("2026-11-05", "ZIBBLE WORKS PAYROLL", 150000),
        ("2026-11-17", "FIZZWOCK CAFE", -875)]),
    "us-card-sections.pdf": ("credit", "USD", "checked", -61240, -17825, [
        ("2026-11-02", "ONLINE PAYMENT THANK YOU", 61240), ("2026-10-22", "ZORBLAT MARKET", -8450),
        ("2026-11-05", "FIZZWOCK CAFE", -875), ("2026-11-16", "BUMBLEPAGE BOOKS", -5000), ("2026-11-19", "LATE FEE", -3500)]),
    # Several checks in one line of the page: only refused.
    "us-checks-side-by-side.pdf": ("checking", "USD", "refused:side_by_side", None, None, []),
    "us-additions-subtractions.pdf": ("checking", "USD", "checked", 120411, 247081, [
        ("2026-11-05", "ZIBBLE WORKS PAYROLL", 150000), ("2026-11-20", "TRANSFER FROM SAVINGS", 15000),
        ("2026-11-03", "ZORBLAT MARKET", -20000), ("2026-11-17", "GLUGALOT FUEL", -4630), ("2026-11-09", "CHECK 1042", -12500),
        ("2026-11-30", "MONTHLY MAINTENANCE FEE", -1200)]),
    "us-savings.xlsx": ("savings", "USD", "checked", None, None, [
        ("2026-11-01", "INTEREST PAID", 125), ("2026-11-05", "TRANSFER FROM CHECKING", 150000),
        ("2026-11-20", "TRANSFER TO CHECKING", -30000)]),
    "uk-type-codes.csv": ("checking", "GBP", "checked", None, None, [
        ("2026-11-03", "ZORBLAT MARKET , 02NOV", -4250), ("2026-11-05", "ZIBBLE WORKS , SALARY", 150000),
        ("2026-11-17", "GLUGALOT FUEL", -3600), ("2026-11-30", "30NOV GRS 0000", 35)]),
    "uk-app-bank.csv": ("checking", "GBP", "checked", 100000, None, [
        ("2026-11-03", "Zorblat Market", -4250), ("2026-11-05", "Zibble Works", 150000), ("2026-11-17", "Fizzwock Cafe", -875)]),
    "uk-card.csv": ("credit", "GBP", "ask:direction", None, None, [
        ("2026-11-03", "ZORBLAT MARKET TESTVILLE", -4250), ("2026-11-17", "FIZZWOCK CAFE", -875),
        ("2026-11-20", "PAYMENT RECEIVED - THANK YOU", 61240)], {"answer": {"unsignedIs": "out"}, "then": "not_checked"}),
    "uk-payment-types.pdf": ("checking", "GBP", "checked", 12000, 80775, [
        ("2026-11-03", "VIS ZORBLAT MARKET TESTVILLE", -4250), ("2026-11-03", "DD GLUGALOT FUEL", -16000),
        ("2026-11-05", "CR ZIBBLE WORKS SALARY", 150000), ("2026-11-17", "SO RENT FLAT 2", -60000),
        ("2026-11-17", "OBP FIZZWOCK CAFE", -975)]),
    "uk-building-society.xlsx": ("checking", "GBP", "checked", None, None, [
        ("2026-11-03", "ZORBLAT MARKET", -4250), ("2026-11-05", "ZIBBLE WORKS", 150000), ("2026-11-17", "GLUGALOT FUEL", -3600)]),
    "in-short-headers.csv": ("checking", "INR", "checked", None, None, [
        ("2026-11-03", "UPI/P2M/ZORBLAT MARKET", -425050), ("2026-11-05", "NEFT/ZIBBLE WORKS/SALARY", 8500000),
        ("2026-11-17", "ATM-CASH/TESTVILLE", -1000000), ("2026-11-30", "TO CLG/RENT", -2500000)]),
    "in-history.xlsx": ("checking", "INR", "checked", None, None, [
        ("2026-11-03", "UPI/ZORBLAT MARKET", -125000), ("2026-11-05", "NEFT-ZIBBLE WORKS", 7500000),
        ("2026-11-17", "BIL/ELECTRICITY", -234075)]),
    "in-two-line-headings.pdf": ("checking", "INR", "checked", 10000000, None, [
        ("2026-11-03", "TO TRANSFER-UPI/DR/ 633000000001/ZORBLAT/ EXBK/0000-", -425050),
        ("2026-11-05", "BY TRANSFER-NEFT*ZIBBLE WORKS*SALARY", 8500000), ("2026-11-17", "ATM WDL-ATM CASH 9999 TESTVILLE", -1000000)]),
    "in-card-points.pdf": ("credit", "INR", "checked", -600000, -641250, [
        ("2026-10-25", "ZORBLAT MARKET TESTVILLE", -425000), ("2026-11-02", "ONLINE PAYMENT RECEIVED", 600000),
        ("2026-11-09", "FIZZWOCK CAFE", -87500), ("2026-11-12", "PLONKVID USD 15.49", -128750)]),
    "gulf-credit-first.xlsx": ("checking", "AED", "checked", 1000000, 2233100, [
        ("2026-11-03", "CARD-PURCHASE ZORBLAT MARKET", -14275), ("2026-11-05", "SALARY ZIBBLE WORKS", 1250000),
        ("2026-11-30", "ACCOUNT FEE", -2625)]),
    "gulf-bilingual.csv": ("checking", "SAR", "checked", None, None, [
        ("2026-11-03", "ZORBLAT MARKET", -8850), ("2026-11-05", "راتب ZIBBLE WORKS", 900000), ("2026-11-17", "ATM TESTVILLE", -50000)]),
    "gulf-foreign-spend.csv": ("checking", "AED", "checked", None, None, [
        ("2026-11-03", "ZORBLAT MARKET", -14275), ("2026-11-05", "SALARY ZIBBLE WORKS", 1250000), ("2026-11-17", "PLONKVID", -5795)]),
    "gulf-trailing-minus.pdf": ("checking", "BHD", "checked", 1250500, 2084250, [
        ("2026-11-03", "POS ZORBLAT MARKET", -12750), ("2026-11-05", "SALARY ZIBBLE WORKS", 850000),
        ("2026-11-17", "BENEFIT FIZZWOCK CAFE", -3500)]),
    "gulf-card-instalments.pdf": ("credit", "AED", "checked", -100000, -138400, [
        ("2026-10-25", "ZORBLAT MARKET", -14275), ("2026-11-02", "PAYMENT RECEIVED - THANK YOU", 100000),
        ("2026-11-09", "SPROCKLE HARDWARE INSTALMENT 1 OF 6", -124125)]),
}
BANK_TEXTS = {
    "us-check-number.csv": """\
Date,Check Number,Description,Debit,Credit,Balance
11/19/2026,,ZORBLAT MARKET,84.19,,3881.58
11/05/2026,1043,CHECK,60.00,,3965.77
11/05/2026,,ZIBBLE WORKS PAYROLL,,1840.22,4025.77
11/02/2026,1042,CHECK,125.00,,2185.55
""",
    "us-credit-union.csv": """\
"Transaction ID","Posting Date","Effective Date","Transaction Type","Amount","Check Number","Reference Number","Description","Transaction Category","Type","Balance","Memo"
"20261117 000000 875 1","11/17/2026","11/17/2026","Debit","-8.75000","","000000003","FIZZWOCK CAFE","Restaurants","Debit Card","2448.75000",""
"20261105 000000 150000 1","11/5/2026","11/5/2026","Credit","1500.00000","","000000002","ZIBBLE WORKS PAYROLL","Paychecks","ACH","2457.50000",""
"20261103 000000 4250 1","11/3/2026","11/2/2026","Debit","-42.50000","","000000001","ZORBLAT MARKET","Groceries","Debit Card","957.50000",""
""",
    "uk-type-codes.csv": """\

Date, Type, Description, Value, Balance, Account Name, Account Number
30/11/2026,INT,"'30NOV GRS 0000",0.35,2421.85,"'EXAMPLE S","'000000-00001111",
17/11/2026,D/D,"'GLUGALOT FUEL",-36.00,2421.50,"'EXAMPLE S","'000000-00001111",
05/11/2026,BAC,"'ZIBBLE WORKS , SALARY",1500.00,2457.50,"'EXAMPLE S","'000000-00001111",
03/11/2026,POS,"'ZORBLAT MARKET , 02NOV",-42.50,957.50,"'EXAMPLE S","'000000-00001111",
""",
    "uk-app-bank.csv": """\
Date,Counter Party,Reference,Type,Amount (GBP),Balance (GBP),Spending Category,Notes
01/11/2026,Opening Balance,,,,1000.00,,
03/11/2026,Zorblat Market,ZORBLAT MARKET TESTVILLE GBR,CONTACTLESS,-42.50,957.50,GROCERIES,
05/11/2026,Zibble Works,SALARY NOV,FASTER PAYMENT,1500.00,2457.50,INCOME,
17/11/2026,Fizzwock Cafe,FIZZWOCK CAFE,APPLE PAY,-8.75,2448.75,EATING_OUT,with Kim
""",
    "uk-card.csv": """\
Date,Description,Card Member,Account #,Amount
20/11/2026,PAYMENT RECEIVED - THANK YOU,S EXAMPLE,-01001,-612.40
17/11/2026,FIZZWOCK CAFE,S EXAMPLE,-01001,8.75
03/11/2026,ZORBLAT MARKET TESTVILLE,S EXAMPLE,-01001,42.50
""",
    "in-short-headers.csv": """\
Name :- SAM EXAMPLE
Joint Holder :- -
Statement of Account No - 000000001111 for the period (From : 01-11-2026 To : 30-11-2026)

Tran Date,CHQNO,PARTICULARS,DR,CR,BAL,SOL
03-11-2026,-,UPI/P2M/ZORBLAT MARKET,4250.50, ,95749.50,000
05-11-2026,-,NEFT/ZIBBLE WORKS/SALARY, ,85000.00,180749.50,000
17-11-2026,-,ATM-CASH/TESTVILLE,10000.00, ,170749.50,000
30-11-2026,000123,TO CLG/RENT,25000.00, ,145749.50,000

"Unless you tell the bank of a mistake at once, this statement is taken as right."
Legends :
ICONN - Transaction through Internet Banking
CLG - Cheque Clearing Transaction
""",
    "gulf-bilingual.csv": """\
Date التاريخ,Description الوصف,Debit مدين,Credit دائن,Balance الرصيد
03/11/2026,ZORBLAT MARKET,88.50,,"4,911.50"
05/11/2026,راتب ZIBBLE WORKS,,"9,000.00","13,911.50"
17/11/2026,ATM TESTVILLE,500.00,,"13,411.50"
""",
    "gulf-foreign-spend.csv": """\
Transaction Date,Description,Original Amount,Original Currency,Amount (AED),Balance (AED)
03-11-2026,ZORBLAT MARKET,-142.75,AED,-142.75,"9,857.25"
05-11-2026,SALARY ZIBBLE WORKS,"12,500.00",AED,"12,500.00","22,357.25"
17-11-2026,PLONKVID,-15.49,USD,-57.95,"22,299.30"
""",
}
BANK_SHEETS = {
    "us-savings.xlsx": [
        ("Example Savings Bank",), ("Account Activity",), (),
        ("Posted Date", "Description", "Deposits", "Withdrawals", "Balance"),
        (date(2026, 11, 1), "INTEREST PAID", 125, "", 500125),
        (date(2026, 11, 5), "TRANSFER FROM CHECKING", 150000, "", 650125),
        (date(2026, 11, 20), "TRANSFER TO CHECKING", "", 30000, 620125),
        ("", "Totals", 150125, 30000, "")],
    "uk-building-society.xlsx": [
        ("Account Name:", "Example Flex ****1111"), ("Account Balance:", "£2,421.50"), ("Available Balance:", "£2,921.50"), (),
        ("Date", "Transaction type", "Description", "Paid out", "Paid in", "Balance"),
        ("03 Nov 2026", "Visa purchase", "ZORBLAT MARKET", "£42.50", "", "£957.50"),
        ("05 Nov 2026", "Bank credit", "ZIBBLE WORKS", "", "£1,500.00", "£2,457.50"),
        ("17 Nov 2026", "Direct debit", "GLUGALOT FUEL", "£36.00", "", "£2,421.50")],
    "in-history.xlsx": [
        ("DETAILED STATEMENT",), ("Account Number", "000000001111 ( INR ) - SAM EXAMPLE"),
        ("Transaction Date from", "01/11/2026", "to", "30/11/2026"),
        ("S No.", "Value Date", "Transaction Date", "Cheque Number", "Transaction Remarks", "Withdrawal Amount (INR )",
         "Deposit Amount (INR )", "Balance (INR )"),
        ("1", "03/11/2026", "03/11/2026", "-", "UPI/ZORBLAT MARKET", 125000, 0, 4875000),
        ("2", "05/11/2026", "05/11/2026", "-", "NEFT-ZIBBLE WORKS", 0, 7500000, 12375000),
        ("3", "18/11/2026", "17/11/2026", "-", "BIL/ELECTRICITY", 234075, 0, 12140925),
        ("Legends Used in Account Statement",), ("BIL - Internet Bill payment",), ("UPI - Unified Payment Interface",)],
    "gulf-credit-first.xlsx": [
        ("Account Statement",), ("Account Number", "0000 1111"), ("Currency", "AED"), ("Opening Balance", "10,000.00"),
        ("Closing Balance", "22,331.00"), (),
        ("Date", "Value Date", "Reference Number", "Description", "Credit", "Debit", "Balance"),
        ("30-Nov-2026", "30-Nov-2026", "FT0000003", "ACCOUNT FEE", "", "26.25", "22,331.00"),
        ("05-Nov-2026", "05-Nov-2026", "FT0000002", "SALARY ZIBBLE WORKS", "12,500.00", "", "22,357.25"),
        ("03-Nov-2026", "04-Nov-2026", "FT0000001", "CARD-PURCHASE ZORBLAT MARKET", "", "142.75", "9,857.25")],
}


def lines(top, columns, rows, step=16):
    """Text cells in columns, for a page of a PDF. A negative column ends there."""
    def at(x, text):
        if x >= 0:
            return x, text
        return (-x, ">" + text) if re.fullmatch("[0-9,.CRD -]+", text) else (-x - 5.6 * len(text), text)

    return [(at(x, text)[0], top + step * i, at(x, text)[1])
            for i, row in enumerate(rows) for x, text in zip(columns, row) if text]


BANK_PAGES = {
    "us-card-sections.pdf": [
        lines(40, (50, 300), [
            ("Example Card Services",), ("Opening/Closing Date", "10/20/26 - 11/19/26"), ("Previous Balance", "$612.40"),
            ("Payment, Credits", "-$612.40"), ("Purchases", "+$143.25"), ("Fees Charged", "+$35.00"), ("Interest Charged", "$0.00"),
            ("New Balance", "$178.25")])
        + lines(174, (50, 150, -550), [
            ("ACCOUNT ACTIVITY",), ("Date of",)])
        + lines(202, (50, 150, -550), [
            ("Transaction", "Merchant Name or Transaction Description", "$ Amount"),
            ("PAYMENTS AND OTHER CREDITS",), ("11/02", "ONLINE PAYMENT THANK YOU", "-612.40"),
            ("PURCHASE",), ("10/22", "ZORBLAT MARKET", "84.50"), ("11/05", "FIZZWOCK CAFE", "8.75"), ("11/16", "BUMBLEPAGE BOOKS", "50.00"),
            ("FEES CHARGED",), ("11/19", "LATE FEE", "35.00"), ("", "TOTAL FEES FOR THIS PERIOD", "35.00")])
        + lines(400, (150, -550), [
            ("2026 Totals Year-to-Date",), ("Total fees charged in 2026", "70.00"), ("Total interest charged in 2026", "0.00")]),
        lines(40, (50, 250, 350, 450), [
            ("INTEREST CHARGES",), ("Balance Type", "Annual Rate", "Balance", "Charges"), ("Purchases", "21.49%", "0.00", "0.00"),
            ("Cash Advances", "29.99%", "0.00", "0.00")])],
    "us-checks-side-by-side.pdf": [
        lines(40, (50, -550), [
            ("Example Bank",), ("Statement Period 11/01/2026 through 11/30/2026",), ("Beginning Balance", "3,000.00"),
            ("Ending Balance", "2,519.50")])
        + lines(130, (50, 150, -550), [
            ("DEPOSITS AND ADDITIONS",), ("DATE", "DESCRIPTION", "AMOUNT"), ("11/05", "ZIBBLE WORKS PAYROLL", "1,500.00")])
        + lines(200, (50, 120, -250, 320, 390, -520), [
            ("CHECKS PAID",), ("CHECK NO.", "DATE", "AMOUNT", "CHECK NO.", "DATE", "AMOUNT"),
            ("1042", "11/02", "125.00", "1043", "11/05", "60.00"), ("1044", "11/09", "900.00")])
        + lines(290, (50, 150, -550), [
            ("ELECTRONIC WITHDRAWALS",), ("DATE", "DESCRIPTION", "AMOUNT"), ("11/19", "ZORBLAT MARKET", "895.50")])],
    "us-additions-subtractions.pdf": [
        lines(40, (50, 450), [
            ("Your checking account",), ("for November 1, 2026 to November 30, 2026",), ("Beginning balance on November 1, 2026", "$1,204.11"),
            ("Deposits and other additions", "1,650.00"), ("Withdrawals and other subtractions", "-246.30"), ("Checks", "-125.00"),
            ("Service fees", "-12.00"), ("Ending balance on November 30, 2026", "$2,470.81")])
        + lines(190, (50, 150, 480), [
            ("Deposits and other additions",), ("Date", "Description", "Amount"), ("11/05/26", "ZIBBLE WORKS PAYROLL", "1,500.00"),
            ("11/20/26", "TRANSFER FROM SAVINGS", "150.00"), ("Total deposits and other additions", "", "$1,650.00")]),
        lines(40, (50, 150, 480), [
            ("Withdrawals and other subtractions",), ("Date", "Description", "Amount"), ("11/03/26", "ZORBLAT MARKET", "-200.00"),
            ("11/17/26", "GLUGALOT FUEL", "-46.30"), ("Total withdrawals and other subtractions", "", "-$246.30")])
        + lines(150, (50, 150, 480), [
            ("Checks",), ("Date", "Check #", "Amount"), ("11/09/26", "1042", "-125.00"), ("Total checks", "", "-$125.00")])
        + lines(240, (50, 150, 480), [
            ("Service fees",), ("Date", "Transaction description", "Amount"), ("11/30/26", "MONTHLY MAINTENANCE FEE", "-12.00"),
            ("Total service fees", "", "-$12.00")])],
    "uk-payment-types.pdf": [
        lines(40, (50, -550), [
            ("Your Statement",), ("1 November to 30 November 2026",), ("Opening Balance", "120.00"), ("Payments In", "1,500.00"),
            ("Payments Out", "812.25"), ("Closing Balance", "807.75")])
        + lines(160, (50, 110, 140, -400, -475, -550), [
            ("Date", "Payment type and details", "", "Paid out", "Paid in", "Balance"),
            ("01 Nov 26", "BALANCE BROUGHT FORWARD", "", "", "", "120.00"),
            ("03 Nov 26", "VIS", "ZORBLAT MARKET"), ("", "", "TESTVILLE", "42.50"),
            ("", "DD", "GLUGALOT FUEL", "160.00", "", "82.50 D"),
            ("05 Nov 26", "CR", "ZIBBLE WORKS"), ("", "", "SALARY", "", "1,500.00", "1,417.50"),
            ("17 Nov 26", "SO", "RENT FLAT 2", "600.00"), ("", "OBP", "FIZZWOCK CAFE", "9.75", "", "807.75"),
            ("30 Nov 26", "BALANCE CARRIED FORWARD", "", "", "", "807.75")])],
    "in-two-line-headings.pdf": [
        lines(40, (50, 200), [
            ("Account Number", ": 00000001111"), ("Branch", ": TESTVILLE"), ("Balance as on 1 Nov 2026", ": 1,00,000.00")])
        + lines(120, (30, 95, 160, 320, -455, -520, -590), [
            ("Txn Date", "Value", "Description", "Ref No./Cheque", "Debit", "Credit", "Balance"), ("", "Date", "", "No."),
            ("3 Nov 2026", "3 Nov 2026", "TO TRANSFER-UPI/DR/", "TRANSFER TO", "4,250.50", "", "95,749.50"),
            ("", "", "633000000001/ZORBLAT/", "0000000001111"), ("", "", "EXBK/0000-"),
            ("5 Nov 2026", "5 Nov 2026", "BY TRANSFER-NEFT*ZIBBLE", "TRANSFER FROM", "", "85,000.00", "1,80,749.50"),
            ("", "", "WORKS*SALARY", "0000000002222"),
            ("17 Nov 2026", "17 Nov 2026", "ATM WDL-ATM CASH 9999", "", "10,000.00", "", "1,70,749.50"), ("", "", "TESTVILLE")], 12)
        + [(30, 260, "**This is a computer generated statement and does not require a signature.")]],
    "in-card-points.pdf": [
        lines(40, (50, 300), [("Example Card Statement",), ("Statement Date:20/11/2026",), ("Payment Due Date", "10/12/2026")])
        + lines(100, (50, 160, 270, 380, 480), [
            ("Opening Balance", "Payment/Credits", "Purchase/Debits", "Finance Charges", "Total Dues"),
            ("6,000.00", "6,000.00", "6,412.50", "0.00", "6,412.50")])
        + lines(160, (50, 170, -430, -550), [
            ("Domestic Transactions",), ("Date", "Transaction Description", "Reward Points", "Amount (in Rs.)"),
            ("25/10/2026 14:32:10", "ZORBLAT MARKET TESTVILLE", "42", "4,250.00"), ("02/11/2026", "ONLINE PAYMENT RECEIVED", "", "6,000.00 Cr"),
            ("09/11/2026 09:12:45", "FIZZWOCK CAFE", "8", "875.00"), ("International Transactions",),
            ("12/11/2026 20:01:33", "PLONKVID USD 15.49", "12", "1,287.50")])],
    "gulf-trailing-minus.pdf": [
        lines(40, (50, 300), [("Example Bank of Testville",), ("Statement From 01-Nov-2026 To 30-Nov-2026", "Currency : BHD")])
        + lines(100, (50, 130, 330, -470, -560), [
            ("Date", "Description", "Chq/Ref", "Amount", "Balance"), ("", "Balance B/F", "", "", "1,250.500"),
            ("03-NOV-26", "POS ZORBLAT MARKET", "000001", "12.750-", "1,237.750"), ("05-NOV-26", "SALARY ZIBBLE WORKS", "000002", "850.000", "2,087.750"),
            ("17-NOV-26", "BENEFIT FIZZWOCK CAFE", "000003", "3.500-", "2,084.250"), ("", "Balance C/F", "", "", "2,084.250")])],
    "gulf-card-instalments.pdf": [
        lines(40, (50, 300), [
            ("Example Card",), ("Statement Date", "20 Nov 2026"), ("Previous Balance", "1,000.00"), ("New Balance", "1,384.00")])
        + lines(120, (50, 150, 250, -560), [
            ("Transaction Date", "Posting Date", "Description", "Amount (AED)"), ("25/10/2026", "26/10/2026", "ZORBLAT MARKET", "142.75"),
            ("02/11/2026", "03/11/2026", "PAYMENT RECEIVED - THANK YOU", "1,000.00CR"),
            ("09/11/2026", "10/11/2026", "SPROCKLE HARDWARE INSTALMENT 1 OF 6", "1,241.25")])
        + lines(220, (50, 150, -430, -560), [
            ("INSTALMENT PLANS",), ("Start Date", "Plan", "Monthly Amount", "Remaining"),
            ("09/11/2026", "SPROCKLE HARDWARE", "1,241.25", "6,206.25")])
        + lines(290, (50, 150, -560), [("UPCOMING INSTALMENTS",), ("09/12/2026", "SPROCKLE HARDWARE", "1,241.25")])],
}


def bank_files():
    files = {}
    for name, (account, currency, outcome, opening, closing, rows, *more) in BANKS.items():
        if name in BANK_TEXTS:
            data = BANK_TEXTS[name].encode()
        elif name in BANK_SHEETS:
            data = make_xlsx(BANK_SHEETS[name])
        else:
            data = make_pdf(BANK_PAGES[name])
        files[f"banks/{name}"] = data
        files[f"expected/banks/{name}.json"] = expected(rows, outcome, opening, closing, account, currency, **(more[0] if more else {}))
    return files


def build():
    ledger = make_ledger(24)
    return {"README.md": README.encode(), ".gitattributes": b"* -text\n",
            "sam/ledger.json": one_per_line(ledger, "payments"), **sam_statements(ledger), **edge_files(), **bank_files()}


def write(folder, files):
    for name, data in files.items():
        path = Path(folder, name)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)


# ---- self-check: reads the written files, not the values they were made from ----

def check_ledger(path):
    ledger = json.loads(path.read_text("utf-8"))
    by_id = {p["id"]: p for p in ledger["payments"]}
    assert len(by_id) == len(ledger["payments"]), "ids repeat"
    per_month = {}
    for p in by_id.values():
        assert type(p["cents"]) is int and p["cents"], p
        per_month[p["date"][:7]] = per_month.get(p["date"][:7], 0) + 1
        if p["transfer"]:
            other = by_id[p["transfer"]]
            assert other["transfer"] == p["id"] and other["cents"] == -p["cents"], p
            assert other["account"] != p["account"], p
    for account in ledger["accounts"]:
        ends = ledger["month_end_balances"][account["id"]]
        assert list(ends) == sorted(per_month)
        for month, end in ends.items():
            total = sum(p["cents"] for p in by_id.values() if p["account"] == account["id"] and p["date"][:7] <= month)
            assert account["opening_cents"] + total == end, (account["id"], month)
            assert end > 0 or account["type"] == "credit", (account["id"], month)
    return ledger, per_month


def printed_cells(path):
    data = path.read_bytes()
    if path.suffix == ".csv":
        text = data.decode()
        return list(csv.reader(io.StringIO(text), delimiter=";" if ";" in text else ","))
    if path.suffix == ".xlsx":
        sheet = ElementTree.fromstring(zipfile.ZipFile(io.BytesIO(data)).read("xl/worksheets/sheet1.xml"))
        return [["".join(cell.itertext()) for cell in row] for row in sheet.iter() if row.tag.endswith("}row")]
    lines = []
    for page in data.split(b"stream\n")[1::2]:
        found = {}
        for y, text in re.findall(r"Tf \S+ (\S+) Td \((.*)\) Tj", page.decode("cp1252")):
            found.setdefault(y, []).append(text)
        lines += found.values()
    return lines


def printed_rows(path, is_card):
    def cents(text):
        if re.search(r",\d\d$", text):
            text = text.replace(".", "").replace(",", ".")
        sign = -1 if text.endswith("CR") else 1
        return sign * int(re.sub(r"[,. CR]", "", text) or 0)

    def iso(text):
        if text.isdigit():
            return date.fromordinal(date(1899, 12, 30).toordinal() + int(text)).isoformat()
        for style in ("%m/%d/%Y", "%d %b %Y", "%d.%m.%Y", "%Y-%m-%d"):
            for candidate in (text, text + " 2026"):
                try:
                    return datetime.strptime(candidate, style).date().isoformat()
                except ValueError:
                    pass
        return None

    header, rows = None, []
    for line in printed_cells(path):
        if line[:2] == ["Date", "Description"]:
            header = line
        elif header and line and iso(line[0]):
            row = dict(zip(header, line))
            amount = cents(row["Amount"]) if "Amount" in row else cents(row["Credit"]) - cents(row["Debit"])
            rows.append((iso(line[0]), row["Description"], -amount if is_card else amount))
    return sorted(rows)


def check_folder(folder):
    ledger, per_month = check_ledger(folder / "sam/ledger.json")
    assert len(per_month) == 24 and all(40 <= n <= 70 for n in per_month.values()), per_month
    for name, (account, first, last) in STATEMENTS.items():
        truth = sorted((p["date"], p["description"], p["cents"]) for p in ledger["payments"]
                       if p["account"] == account and first <= p["date"][:7] <= last)
        want = json.loads((folder / f"expected/sam/statements/{name}.json").read_text("utf-8"))
        assert printed_rows(folder / "sam/statements" / name, account == "card") == truth, name
        assert sorted((r["date"], r["description"], r["cents"]) for r in want["rows"]) == truth, name
        ends = ledger["month_end_balances"][account]
        assert want["opening_cents"] in (None, ends[month_before(first)]), name
        assert want["closing_cents"] in (None, ends[last]), name
    for path in files_in(folder).values():
        assert not re.search(rb"/Users/|/home/|[\w.]+@\w+\.\w", path.read_bytes()), path
    return f"{len(ledger['payments'])} payments, {len(STATEMENTS)} statements"


def files_in(folder):
    """The files this script owns."""
    top = [p for p in (folder / "README.md", folder / ".gitattributes") if p.exists()]
    below = [p for part in ("sam", "edge", "banks", "expected/sam", "expected/edge", "expected/banks") for p in (folder / part).rglob("*") if p.is_file()]
    return {p.relative_to(folder).as_posix(): p for p in top + below if p.name != ".DS_Store"}


def main(args):
    if len(args) == 2 and args[0] == "--large":
        path = Path(args[1], "ledger.json")
        write(args[1], {path.name: one_per_line(make_ledger(60, LARGE), "payments")})
        ledger, _ = check_ledger(path)
        assert len(ledger["payments"]) == LARGE
        print(f"ok: {LARGE} payments")
    elif args == ["--check"]:
        with tempfile.TemporaryDirectory() as folder:
            write(folder, build())
            fresh, here = files_in(Path(folder)), files_in(ROOT)
            wrong = [n for n in sorted({**fresh, **here})
                     if n not in fresh or n not in here or fresh[n].read_bytes() != here[n].read_bytes()]
        if wrong:
            sys.exit("out of date, run scripts/make-testdata.py:\n" + "\n".join(wrong))
        print("ok:", check_folder(ROOT))
    elif not args:
        write(ROOT, build())
        print("ok:", check_folder(ROOT))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
