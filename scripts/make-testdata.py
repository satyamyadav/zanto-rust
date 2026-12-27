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
Except for the public files, `scripts/make-testdata.py` writes everything: don't edit it by hand.
`scripts/make-testdata.py --check` tells you if it is out of date.

- `sam/ledger.json`: 3 accounts and 24 months of payments, the source of the statements.
- `sam/statements/`: files as a bank would give them. The two `bank` files with September overlap.
- `edge/`: one small file for each difficult case. They have nothing to do with the ledger.
- `public/`: invented statements by other people, see `public/SOURCES.md`. Expected files made by hand.
- `expected/`: for each file, what a correct reader finds (`<file name>.json`).

Amounts are whole cents (in yen: whole yen). Negative means money out, and on a card money owed.
`transfer` is the id of the other side. `opening_cents` in the ledger is before the first payment.
In `expected/`, rows are oldest first. `opening_cents` and `closing_cents` are null if the file has
no English line for them, even if it has a balance in each row. `outcome` is one of:

- `checked`: the balances add up. `held`: they don't. `not_checked`: the file has no balances.
- `refused:<why>`: zanto can't read it. No rows.
- `ask:<what>`: zanto must ask. `answer` is the right answer and `then` the outcome after it.
  The rows are those after the answer. Rows in another currency don't belong in the account.

Compare with zanto: `cargo run -p zanto-desktop --example statement_check -- --expect <json> <file>`.
For `ask:` files add `--choices <json>` to give the answer; without it the rows aren't compared and
the result isn't "same". That works if `answer` is an object, not a text.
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


def make_pdf(pages, password=None):
    """Pages of (x, y from the top, text). Text that starts with ">" ends at x."""
    widths = {**dict.fromkeys("0123456789", 5.56), ",": 2.78, ".": 2.78, " ": 2.78, "-": 3.33, "C": 7.22, "R": 7.22}
    file_id = hashlib.md5(b"testdata").digest()
    key, lock = pdf_lock(password, file_id) if password else (None, None)
    objects = [b"<</Type/Catalog/Pages 2 0 R>>",
               f"<</Type/Pages/Count {len(pages)}/Kids[{' '.join(f'{4 + 2 * i} 0 R' for i in range(len(pages)))}]>>".encode(),
               b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"]
    for page in pages:
        body = ""
        for x, y, text in page:
            if text.startswith(">"):
                text = text[1:]
                x -= sum(widths[c] for c in text)
            body += f"BT /F1 10 Tf {x:.2f} {800 - y} Td ({text}) Tj ET\n"
        data, number = body.encode("cp1252"), len(objects) + 2
        if key:
            data = rc4(hashlib.md5(key + number.to_bytes(3, "little") + bytes(2)).digest(), data)
        objects.append(b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Resources<</Font<</F1 3 0 R>>>>"
                       b"/Contents %d 0 R>>" % number)
        objects.append(b"<</Length %d>>stream\n%s\nendstream" % (len(data), data))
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
            outcome, ask = "ask:direction", {"answer": {"unsigned_is": "out"}, "then": "not_checked"}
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
        rows, "ask:amount_column", answer="Amount", then="not_checked")

    currencies = ["USD", "USD", "EUR", "USD"]
    edge("currency-column.csv", make_csv([head + ("Currency",)] + [r + (c,) for r, c in zip(plain, currencies)]),
         [r + (c,) for r, c in zip(rows, currencies)], "ask:currency",
         answer="leave out rows that are not in USD", then="not_checked")

    left_out = [("2026-11-18", "NOODLEFROG BISTRO", "-23.40", "Cancelled"), ("2026-11-30", "PLONKVID *1234", "-15.49", "Pending")]
    edge("status-column.csv", make_csv([head + ("Status",)] + sorted([r + ("Completed",) for r in plain] + left_out)),
         rows, "not_checked")

    edge("dated-total-row.csv", make_csv([head] + plain + [("2026-11-30", "Total", money(sum(r[2] for r in rows)))]),
         rows, "ask:total_row", answer="leave it out", then="not_checked")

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

    page = [(50, 40, "Example Bank statement"), (50, 60, "Statement period 01 Nov 2026 to 30 Nov 2026")]
    for i, (d, t, amount, balance) in enumerate(full):
        mark = ">" if i else ""
        page += [(50, 100 + 16 * i, d), (150, 100 + 16 * i, t),
                 (400 if i else 362, 100 + 16 * i, mark + amount), (500 if i else 461, 100 + 16 * i, mark + balance)]
    edge("password.pdf", make_pdf([page], PASSWORD), rows, "ask:password", answer={"password": PASSWORD}, then="checked")
    return files


def build():
    ledger = make_ledger(24)
    return {"README.md": README.encode(), ".gitattributes": b"* -text\n",
            "sam/ledger.json": one_per_line(ledger, "payments"), **sam_statements(ledger), **edge_files()}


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
    below = [p for part in ("sam", "edge", "expected/sam", "expected/edge") for p in (folder / part).rglob("*") if p.is_file()]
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
