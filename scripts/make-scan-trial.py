#!/usr/bin/env python3
"""Ten invented statements to print and scan, with what a correct reader finds.

  make-scan-trial.py    write testdata/scan-trial/ (PDFs with text, and their .json)

`testdata/scans/` holds the same ten, made to look scanned by `make-scans.swift`.
"""
import importlib.util
import json
import random
from datetime import date, timedelta
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("testdata", HERE / "make-testdata.py")
testdata = importlib.util.module_from_spec(spec)
spec.loader.exec_module(testdata)
OUT = HERE.parent / "testdata" / "scan-trial"

SHOPS = ["ZORBLAT MARKET", "QUIMBLE GROCER", "PRETENDLY FRESH", "FIZZWOCK CAFE", "NOODLEFROG BISTRO",
         "PICKLEMOOSE DINER", "WAFFLEGNOME BAKERY", "TRUNDLEBUS TICKETS", "GLUGALOT FUEL",
         "SPROCKLE HARDWARE", "BUMBLEPAGE BOOKS", "SOCKWOMBLE CLOTHING", "MOONPIPE MOBILE",
         "CASH WITHDRAWAL ATM", "LANTERN PHARMACY 204", "OTTERLY PET SUPPLIES"]
INCOME = ["SALARY PIPWORTH LTD", "REFUND BUMBLEPAGE BOOKS", "TRANSFER FROM SAVINGS"]

# name, bank, currency, account, date format, columns, payments, decimals, largest payment
STATEMENTS = [
    ("01-us-checking", "Pebblewick Bank", "USD", "checking", "%m/%d/%Y", "signed", 24, 2, 900),
    ("02-uk-current", "Thistledown Building Society", "GBP", "checking", "%d %b %Y", "out-in", 28, 2, 600),
    ("03-in-savings", "Marigold Bank of Testpur", "INR", "savings", "%d/%m/%Y", "out-in", 22, 2, 45000),
    ("04-us-card", "Kettle Card Services", "USD", "credit", "%m/%d/%Y", "card", 26, 2, 400),
    ("05-ie-current", "Puddleford Credit Union", "EUR", "checking", "%d.%m.%Y", "out-in", 20, 2, 700),
    ("06-ae-current", "Sandglass Bank", "AED", "checking", "%d-%m-%Y", "out-in", 30, 2, 3000),
    ("07-us-long", "Pebblewick Bank", "USD", "checking", "%m/%d/%Y", "signed", 58, 2, 500),
    ("08-uk-card", "Kettle Card Services", "GBP", "credit", "%d %b %Y", "card", 18, 2, 300),
    ("09-kw-current", "Dune Harbour Bank", "KWD", "checking", "%d/%m/%Y", "out-in", 21, 3, 120),
    ("10-us-plain", "Fernhill Savings", "USD", "savings", "%Y-%m-%d", "plain", 16, 2, 800),
]


def build(number, name, bank, currency, account, form, style, count, decimals, largest):
    rng = random.Random(number)
    unit = 10 ** decimals
    money = lambda v: f"{abs(v) / unit:,.{decimals}f}"
    start = date(2026, 3 + number % 6, 1)
    card = account == "credit"
    rows = []
    for day in sorted(rng.randrange(28) for _ in range(count)):
        amount = rng.randrange(unit, largest * unit)
        if rng.random() < 0.14:
            text = "PAYMENT RECEIVED THANK YOU" if card else rng.choice(INCOME)
            amount *= 1 if card else 3
        else:
            text, amount = rng.choice(SHOPS), -amount
        rows.append((start + timedelta(day), text, amount))
    # Card balances are money owed, so below zero.
    opening = -rng.randrange(50, 900) * unit if card else rng.randrange(20, 60) * largest * unit
    closing = opening + sum(r[2] for r in rows)
    shown = lambda v: money(v) + ((" CR" if v > 0 else "") if card else ("-" if v < 0 else ""))
    end = start + timedelta(27)

    columns = {
        "signed": [(40, "Date"), (130, "Description"), (">440", "Amount"), (">550", "Balance")],
        "out-in": [(40, "Date"), (130, "Description"), (">380", "Money out"), (">460", "Money in"), (">560", "Balance")],
        "card": [(40, "Date"), (130, "Description"), (">540", "Amount")],
        "plain": [(40, "Date"), (130, "Description"), (">540", "Amount")],
    }[style]
    at = lambda x, y, text: (float(x[1:]), y, ">" + text) if isinstance(x, str) else (x, y, text)
    heading = [(40, 50, bank), (40, 68, "Invented statement for testing. No real person or bank."),
               (40, 92, "Account holder: Sam Example"), (40, 108, f"Currency: {currency}"),
               (40, 124, f"Statement period: {start.strftime(form)} to {end.strftime(form)}")]
    ends = [("Previous balance" if card else "Opening balance", opening),
            ("New balance" if card else "Closing balance", closing)]
    heading += [at(x, 144 + 16 * i, text) for i, (label, value) in enumerate(ends)
                for x, text in ((40, label), (">260", shown(value)))]
    table = lambda y: [at(x, y, text) for x, text in columns]
    pages, page, y, balance = [], heading + table(194), 214, opening
    for day, text, cents in rows:
        if y > 750:
            pages.append(page)
            page, y = [(40, 50, f"{bank}, continued")] + table(80), 100
        balance += cents
        cells = [day.strftime(form), text]
        if style == "signed":
            cells += [("-" if cents < 0 else "") + money(cents), shown(balance)]
        elif style == "out-in":
            cells += [money(cents) if cents < 0 else "", money(cents) if cents > 0 else "", shown(balance)]
        elif style == "card":
            cells += [money(cents) + (" CR" if cents > 0 else "")]
        else:
            cells += [("-" if cents < 0 else "") + money(cents)]
        page += [at(x, y, cell) for (x, _), cell in zip(columns, cells) if cell]
        y += 18
    pages.append(page)
    truth = {"account_currency": currency, "account_type": account, "opening_cents": opening, "closing_cents": closing,
             "rows": [{"date": d.isoformat(), "description": t, "cents": c} for d, t, c in rows]}
    (OUT / f"{name}.pdf").write_bytes(testdata.make_pdf(pages))
    (OUT / f"{name}.json").write_text(json.dumps(truth, indent=1) + "\n")


OUT.mkdir(parents=True, exist_ok=True)
for number, statement in enumerate(STATEMENTS, 1):
    build(number, *statement)
