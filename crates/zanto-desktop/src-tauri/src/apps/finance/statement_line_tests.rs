//! Every line of a file has one outcome, and one that nobody understands is never "checked".
//! Each case is a small file: a CSV, or a drawing of a PDF page whose columns are where they stand.

use super::tests::{csv, pdf, said};
use super::*;
use crate::apps::finance::cpu_time::CpuTime;

/// The page as it is drawn. Two spaces end a cell, "===" ends a page, "~" is half a line.
fn drawn(text: &str) -> Table {
    let mut pages: Vec<Vec<(f64, f64, String)>> = vec![vec![]];
    let mut y = 40.0;
    for line in text.lines() {
        if line.starts_with("===") {
            pages.push(vec![]);
            y = 40.0;
            continue;
        }
        if line == "~" {
            y += 6.0;
            continue;
        }
        let mut from = 0;
        for part in line.split("  ") {
            let text = part.trim();
            if !text.is_empty() {
                let start = from + part.find(text).unwrap_or(0);
                let is_right = is_amount(text) && !is_date(text)
                    || [
                        "Debit", "Credit", "Amount", "Balance", "Charges", "Payments",
                    ]
                    .contains(&text)
                        && line.contains("Date ");
                let at = |i: usize| 30.0 + 6.0 * i as f64;
                let page = pages.last_mut().unwrap();
                match is_right {
                    true => page.push((at(start + text.len()), y, format!(">{text}"))),
                    false => page.push((at(start), y, text.to_string())),
                }
            }
            from += part.len() + 2;
        }
        y += 12.0;
    }
    let pages: Vec<Vec<(f64, f64, &str)>> = pages
        .iter()
        .map(|p| p.iter().map(|(x, y, t)| (*x, *y, t.as_str())).collect())
        .collect();
    pdf(&pages)
}

/// What zanto says about a file, and behind "|" its notes.
fn told(kind: &str, account: &str, text: &str, choices: &str) -> String {
    let table = match kind {
        "pdf" => drawn(text),
        _ => csv(text),
    };
    let answers: Choices = serde_json::from_str(choices).unwrap();
    let (is_card, currency) = account.split_once(' ').unwrap();
    let notes = read(&table, &answers, is_card == "card", currency).map_or(vec![], |s| s.notes);
    format!("{} | {}", said(&table, account, choices), notes.join(" "))
}

/// `(what it is about, "csv" or "pdf", account, file, how the answer starts, what it contains)`
type Case<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str, &'a str);

fn all_are(cases: &[Case]) {
    let wrong: Vec<String> = cases
        .iter()
        .map(|c| (c, told(c.1, c.2, c.3, "{}")))
        .filter(|(c, found)| !found.starts_with(c.4) || !found.contains(c.5))
        .map(|(c, found)| format!("{}\n  expected {} … {}\n  found    {found}", c.0, c.4, c.5))
        .collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

const TABLE: &str = "\
Date          Description               Debit    Credit    Balance
2026-12-01    Alpha                     10.00              990.00
2026-12-02    Bravo                     10.00              980.00
";
const ENDS: &str = "\
Opening balance   1000.00
Date          Description               Amount
2026-12-01    Alpha                     -10.00
2026-12-02    Bravo                     -10.00
Closing balance   980.00
";
const CSV: &str = "Date,Description,Debit,Credit,Balance\n2026-12-01,Alpha,10.00,,990.00\n2026-12-02,Bravo,10.00,,980.00\n";

#[test]
fn a_dated_line_with_an_unusual_amount_never_vanishes() {
    let below = |more: &str| format!("{TABLE}{more}");
    let ends = |more: &str| format!("{ENDS}{more}");
    let table = |more: &str| format!("{CSV}{more}");
    let refused = "unreadable_rows: ";
    all_are(&[
        ("all in one cell", "csv", "bank USD", &table("2026-12-05 Cash withdrawal 50.00,,,,\n"), refused, "Cash withdrawal"),
        ("in the column for names", "csv", "bank USD", &table(",2026-12-05 Cash withdrawal 50.00,,,\n"), refused, ""),
        ("a footnote", "csv", "bank USD", &table("Reward days,,,,\n2026-12-03,Hotel,50.00*,,\n"), refused, ""),
        ("in a second table", "pdf", "bank USD", &below("\nDay           Shop                      Sum\n2026-12-05    Hotel                     50.00*\n2026-12-06    Taxi                      25.00*\n"), refused, ""),
        ("whole amounts above the table", "pdf", "bank USD", &format!("2026-11-30 Hotel stay      45\n{TABLE}"), refused, "\"2026-11-30 Hotel stay 45\""),
        ("below the end balance", "pdf", "bank USD", &ends("2026-12-07 Hotel      50.00*\n"), "unverified", "50.00*"),
        ("on another page", "pdf", "bank USD", &ends("===\nFees charged after the end of this statement\nDay           Fee for                   Sum\n2026-12-07    Card replacement          15.00 1)\n"), "unverified", "Card replacement"),
        // 20.00 is also all that was paid.
        ("the same as the sum", "pdf", "bank USD", &ends("2026-12-07 Hotel      20.00*\n"), "unverified", "Hotel"),
        ("a date in the middle", "csv", "bank USD", &table("Not yet in the balance: 2026-12-03 Hotel -200.00,,,,\n"), "unverified", "Hotel"),
        ("a number in the header", "pdf", "bank USD", &TABLE.replacen("Balance\n", "Balance    Fee 35.00\n", 1), "unverified", "35.00"),
        // Two dates and no money.
        ("a period", "pdf", "bank USD", &below("2026-12-01 to 2026-12-31\n"), "verified", ""),
    ]);
}

#[test]
fn a_dated_line_never_becomes_a_part_of_the_next_payment() {
    let refused = "unreadable_rows: ";
    all_are(&[
        ("newest first", "pdf", "bank USD", "Date          Description               Amount    Balance\n2026-12-06    Foxtrot                   -71.56*   888.44*\n              Echo                      -10.00    960.00\n2026-12-05    Charlie                   -10.00    970.00\n              Bravo                     -10.00    980.00\n", refused, "Foxtrot"),
        ("oldest first", "pdf", "bank USD", "Date          Description               Amount    Balance\n2026-12-01    Alpha                     -10.00    990.00\n2026-12-02    Hotel                     -50.00*   940.00*\n              Taxi                      -5.00     935.00\n2026-12-03    Bravo                     -10.00    925.00\n", refused, "Hotel"),
    ]);
}

#[test]
fn the_end_of_a_page_is_not_the_end_of_the_file() {
    let two = |next: &str| {
        format!(
            "{}===\n{next}",
            ENDS.replace("Closing balance", "Balance carried forward")
        )
    };
    all_are(&[
        ("another header", "pdf", "bank USD", &two("Day           What happened             Sum\n2026-12-05    Charlie                   -20.00\n2026-12-06    Delta                     -30.00\nThe end\n"), "ask totalRows", ""),
        ("another header, and an end that fits", "pdf", "bank USD", &two("Day           What happened             Sum\n2026-12-05    Charlie                   -20.00\n2026-12-06    Delta                     -30.00\nBalance at close of business 930.00\n"), "verified -10.00 -10.00 -20.00 -30.00", ""),
        ("no footer", "pdf", "bank USD", &two("Date          Shop                      Paid     Got\n2026-12-05    Charlie                   20.00\n"), "ask totalRows", ""),
        ("a balance of the day", "pdf", "bank USD", &format!("{}Later items\n2026-12-05 Charlie    20.00\n", ENDS.replace("Closing balance", "Balance on 2026-12-02")), "un", "Charlie"),
        // The balance goes on from table to table.
        ("the same account", "pdf", "bank USD", &format!("{TABLE}===\nDay           What happened             Debit    Credit    Balance\n2026-12-05    Charlie                   20.00              960.00\n2026-12-06    Delta                     30.00              930.00\n"), "verified -10.00 -10.00 -20.00 -30.00", ""),
        ("a row is missing", "pdf", "bank USD", &format!("{TABLE}===\nDay           What happened             Debit    Credit    Balance\n2026-12-05    Charlie                   20.00              950.00\n2026-12-06    Delta                     30.00              920.00\n"), "ask totalRows", ""),
    ]);
}

#[test]
fn a_missing_page_is_noticed() {
    let page = |n: u32, start: &str, rows: &str, end: &str, foot: &str| {
        let foot = match foot {
            "" => String::new(),
            of => format!("Page {n} of {of}\n"),
        };
        format!("Date          Description               Debit    Credit    Balance\n{start}{rows}{end}{foot}")
    };
    let line =
        |label: &str, value: &str| format!("              {label:26}                   {value}\n");
    let first = "2026-12-01    Alpha                     10.00              990.00\n";
    let next = "2026-12-05    Bravo                     10.00              980.00\n";
    let [open, close] = [
        ("Opening balance", "1000.00"),
        ("Closing balance", "980.00"),
    ]
    .map(|(l, v)| line(l, v));
    let [on, from] =
        ["Balance carried forward", "Balance brought forward"].map(|l| line(l, "990.00"));
    let missing = "Pages of this statement may be missing";
    all_are(&[
        (
            "all of it",
            "pdf",
            "bank USD",
            &format!(
                "{}===\n{}",
                page(1, &open, first, &on, "2"),
                page(2, &from, next, &close, "2")
            ),
            "verified -10.00 -10.00 | ",
            "",
        ),
        (
            "all of it, the last page first",
            "pdf",
            "bank USD",
            &format!(
                "{}===\n{}",
                page(2, "", next, "", "2"),
                page(1, &open, first, "", "2")
            ),
            "verified -10.00 -10.00 | ",
            "",
        ),
        (
            "no last page, by its number",
            "pdf",
            "bank USD",
            &page(1, &open, first, "", "2"),
            "unverified",
            missing,
        ),
        (
            "no first page, by its number",
            "pdf",
            "bank USD",
            &page(2, "", next, &close, "2"),
            "unverified",
            missing,
        ),
        (
            "no last page, by its balance",
            "pdf",
            "bank USD",
            &page(1, &open, first, &on, ""),
            "unverified",
            missing,
        ),
        (
            "no first page, by its balance",
            "pdf",
            "bank USD",
            &page(2, &from, next, &close, ""),
            "unverified",
            missing,
        ),
    ]);
}

#[test]
fn a_blank_date_is_not_that_of_the_line_above_if_the_file_repeats_dates() {
    let rows = |date: &str, next: &str| {
        format!("Date,Description,Debit,Credit,Balance\n2026-12-01,Alpha,10.00,,990.00\n2026-12-01,Bravo,10.00,,980.00\n{date},Charlie,30.00,,950.00\n{next},Delta,50.00,,900.00\n2026-12-15,Echo,5.00,,895.00\n")
    };
    all_are(&[
        (
            "between two days",
            "csv",
            "bank USD",
            &rows("", "2026-12-15"),
            "unreadable_rows: ",
            "no date",
        ),
        (
            "within a day",
            "csv",
            "bank USD",
            &rows("", "2026-12-01"),
            "verified",
            "",
        ),
    ]);
}

#[test]
fn a_period_in_a_sentence_does_not_give_the_year() {
    let rows = "Date          Description               Debit    Credit    Balance\n01 Dec        Alpha                     10.00              990.00\n15 Dec        Bravo                     10.00              980.00\n";
    all_are(&[
        ("above", "pdf", "bank USD", &format!("Printed on 5 January 2027\nYour fees for the period 1 January 2025 to 31 December 2025 are below\n{rows}"), "ask year", ""),
        ("below", "pdf", "bank USD", &format!("Printed on 5 January 2027\n{rows}Contract period 1 January 2025 to 31 December 2025\n"), "ask year", ""),
    ]);
}

#[test]
fn pending_payments_end_where_their_table_ends() {
    let pending = "Pending transactions\nDate          Description               Debit    Credit    Balance\n2026-12-16    Hotel                     40.00\n";
    let booked = "Date          Description               Debit    Credit    Balance\n2026-12-15    Bravo                     10.00              980.00\n2026-12-01    Alpha                     10.00              990.00\n";
    all_are(&[
        ("another table", "pdf", "bank USD", &format!("{pending}December 2026\n{booked}"), "verified -10.00 -10.00, 1 pending", ""),
        ("without a title", "pdf", "bank USD", &format!("{pending}{booked}"), "verified -10.00 -10.00, 1 pending", ""),
        ("another heading", "pdf", "bank USD", &format!("{TABLE}Pending transactions\n2026-12-16    Hotel                     40.00\nCard payments\n2026-12-17    Taxi                      25.00              955.00\n2026-12-18    Bus                       5.00               950.00\n"), "verified -10.00 -10.00 -25.00 -5.00, 1 pending", ""),
    ]);
}

#[test]
fn amounts_that_contradict_the_payments_are_told() {
    let note = "zanto didn't read";
    all_are(&[
        ("beside a balance", "pdf", "bank USD", &format!("{TABLE}Closing balance   980.00     Uncollected charges   12.50\n"), "unverified", "12.50"),
        ("a summary", "pdf", "bank USD", &format!("Previous balance    Total withdrawals    Total deposits\n1000.00             75.00                0.00\n{TABLE}"), "unverified", "75.00"),
        ("one cell", "pdf", "bank USD", &format!("{TABLE}Balance at close of business 31 December 2026: 700.00\n"), "held", ""),
        ("not a sum", "pdf", "bank USD", &format!("{ENDS}Rent    500.00\n"), "un", ""),
        ("a summary that fits", "pdf", "bank USD", &format!("Previous balance    Total withdrawals    Total deposits\n1000.00             20.00                0.00\n{TABLE}"), "verified -10.00 -10.00 | ", ""),
        // Together they are all that was spent.
        ("a summary in parts", "pdf", "card USD", "Previous balance   100.00\nPurchases   20.00\nFees charged   5.00\nNew balance   125.00\nDate          Description               Amount\n2026-12-01    Alpha                     10.00\n2026-12-02    Bravo                     10.00\n2026-12-03    Late fee                  5.00\n", "verified", "| "),
        ("a summary in parts, wrong", "pdf", "card USD", "Previous balance   100.00\nPurchases   20.00\nCash advances   7.00\nNew balance   125.00\nDate          Description               Amount\n2026-12-01    Alpha                     10.00\n2026-12-02    Bravo                     10.00\n2026-12-03    Late fee                  5.00\n", "unverified", note),
    ]);
}

/// The only place that says what may hold an amount and still doesn't matter.
#[test]
fn amounts_that_are_no_payment_are_known_by_a_rule() {
    let fine = [
        "If one of your payments is late, we may ask you for up to 40.00 for each of them.",
        "Overdraft limit   500.00",
        "Interest rate 3.75% above base",
        "Total fees charged in 2026   58.00",
        "Page 1 of 1",
        "Printed at 10:12",
    ];
    for line in fine {
        let found = told("pdf", "bank USD", &format!("{ENDS}{line}\n"), "{}");
        assert_eq!(found, "verified -10.00 -10.00 | ", "{line}");
    }
    let unread = [
        "Monthly account fee    12.50",
        "Refund due to you, not paid yet: 60.00",
        "Hotel 45.00",
    ];
    for line in unread {
        let found = told("pdf", "bank USD", &format!("{ENDS}{line}\n"), "{}");
        assert!(!found.starts_with("verified"), "{line}: {found}");
    }
}

#[test]
fn a_payment_is_no_sum_because_its_amount_is_the_same() {
    let text = "Date,Description,Amount\n2026-12-01,Shop,-25.00\nSecond table,,\n2026-12-02,Service fee,-25.00\n2026-12-03,Shop,-12.00\n";
    assert!(told("csv", "bank USD", text, "{}").starts_with("ask totalRows"));
    let found = told("csv", "bank USD", text, r#"{"totalRows":"import"}"#);
    assert!(
        found.starts_with("unverified -25.00 -25.00 -12.00"),
        "{found}"
    );
}

#[test]
fn an_unknown_heading_ends_the_direction_of_the_one_above() {
    let text = |heading: &str| {
        format!("Deposits\nDate          Description               Amount\n2026-12-01    Salary                    1000.00\n{heading}\n2026-12-05    Rent                      500.00\n")
    };
    all_are(&[
        (
            "in",
            "pdf",
            "bank USD",
            &text("Card payments and subscriptions"),
            "unclear_direction: ",
            "",
        ),
        (
            "known",
            "pdf",
            "bank USD",
            &text("Withdrawals"),
            "unverified +1000.00 -500.00",
            "",
        ),
        (
            "a new page",
            "pdf",
            "bank USD",
            &text("===\nMy Test Bank\nWithdrawals"),
            "unverified +1000.00 -500.00",
            "",
        ),
    ]);
}

#[test]
fn several_accounts_in_one_file_are_noticed() {
    let refused = "several_accounts: ";
    let table = |title: &str, day: &str| {
        format!("{title}\nDate          Description               Debit    Credit\n2026-12-{day}    Alpha                     10.00\n")
    };
    all_are(&[
        ("titles", "pdf", "bank USD", &(table("Everyday account 12345678", "01") + &table("Savings account 99998888", "05")), refused, ""),
        ("the same one", "pdf", "bank USD", &(table("Everyday account 12345678", "01") + "===\n" + &table("Everyday account 12345678", "05")), "unverified -10.00 -10.00", ""),
        ("products", "csv", "bank USD", "Date,Product,Description,Amount\n2026-12-01,Current,Alpha,-30.00\n2026-12-02,Savings,Bravo,25.00\n", refused, ""),
        ("a product", "csv", "bank USD", "Date,Product,Description,Amount\n2026-12-01,Tea,Alpha,-30.00\n2026-12-02,Shoes,Bravo,25.00\n", "unverified -30.00 +25.00", ""),
        ("cards", "csv", "bank USD", "Date,Description,Card No.,Amount\n2026-12-01,Alpha,1111,-30.00\n2026-12-02,Bravo,2222,-25.00\n2026-12-02,Thanks,2222,25.00\n", "", "more than one card"),
    ]);
}

#[test]
fn two_amounts_in_one_place_are_not_one() {
    let text = "Date          Description               Amount\n2026-12-01    Alpha shop                 2  350.00\n2026-12-02    Bravo shop                   -20.00\n";
    all_are(&[(
        "a small number before it",
        "pdf",
        "bank USD",
        text,
        "unreadable_rows: ",
        "",
    )]);
}

#[test]
fn a_name_that_may_be_cut_is_told() {
    let text = "Date          Description               Category      Amount    Balance\n2026-12-01    Alpha shop                Food          -10.00    990.00\n              in Zorbia town            and drink\n2026-12-02    Bravo shop                Food          -10.00    980.00\n";
    let found = told("pdf", "bank USD", text, "{}");
    assert!(
        found.contains(INCOMPLETE_NAMES)
            || found.contains("| ")
                && read(&drawn(text), &Choices::default(), false, "USD")
                    .unwrap()
                    .rows[0]
                    .description
                    == "Alpha shop in Zorbia town",
        "{found}"
    );
}

#[test]
fn a_line_at_the_edge_of_a_page_is_told_as_well() {
    let text = format!("{}2026-12-02    Hotel                     50.00*\n", ENDS);
    all_are(&[("last line", "pdf", "bank USD", &text, "unverified", "Hotel")]);
}

#[test]
fn rows_outside_of_the_balances_are_asked_about() {
    let table = "Opening balance,,,100.00\nDate,Description,Amount,Balance\n2026-03-14,Lark,-20.00,80.00\n2026-03-20,Salary,300.00,380.00\n";
    let end = "Closing balance,,,380.00\n";
    let pair = "2026-04-14,Sofa,-5.00,\n2026-04-15,Sofa refund,5.00,\n";
    let head = "Date,Description,Amount,Balance\n";
    let plain = "Date,Description,Amount\n2026-03-14,Lark,-20.00\n2026-03-20,Salary,300.00\n";
    let ask = "ask totalRows";
    all_are(&[
        ("below the end, together nothing", "csv", "bank GBP", &format!("{table}{end}{pair}"), ask, ""),
        ("below the end", "csv", "bank GBP", &format!("{table}{end}2026-04-14,Sofa,-5.00,\n"), ask, ""),
        ("a second table", "csv", "bank GBP", &format!("{table}{end},,,\nStanding orders,,,\n{head}{pair}"), ask, ""),
        ("without a title", "csv", "bank GBP", &format!("{table}{end},,,\n{head}{pair}"), ask, ""),
        ("no end balance", "csv", "bank GBP", &format!("{table},,,\nStanding orders,,,\n{head}2026-04-14,Sofa,-5.00,\n"), ask, ""),
        ("pending names", "csv", "bank GBP", &format!("{table}2026-04-14,PENDING Sofa,-5.00,\n2026-04-15,PENDING Sofa refund,5.00,\n{end}"), ask, ""),
        ("no balances", "csv", "bank GBP", &format!("{plain},,\nDate,Description,Amount\n2026-04-14,Rent,-500.00\n"), ask, ""),
        ("booked, under the header again", "csv", "bank GBP", &format!("{table}{head}2026-03-21,Rent,-80.00,300.00\n"), "verified -20.00 +300.00 -80.00", ""),
    ]);
    let text = format!("{table}{end}{pair}");
    let found = told("csv", "bank GBP", &text, r#"{"totalRows":"skip"}"#);
    assert_eq!(found, "verified -20.00 +300.00 | You left out 2 lines: 2026-04-14 Sofa -5.00, 2026-04-15 Sofa refund 5.00.");
}

#[test]
fn a_card_statement_in_a_bank_account_is_asked_about() {
    let card = |above: &str, name: &str| {
        format!(
            "{above}\nDate,Description,Amount\n2026-03-03,Lark,20.00\n2026-03-14,{name},-200.00\n"
        )
    };
    let ask = "ask accountType";
    all_are(&[
        (
            "a card number",
            "csv",
            "bank GBP",
            &card("Card number,XXXX 1188\nPrevious balance,200.00", "Transfer"),
            ask,
            "",
        ),
        (
            "its last digits",
            "csv",
            "bank GBP",
            &card("Card ending 5085", "Transfer"),
            ask,
            "",
        ),
        (
            "the title",
            "csv",
            "bank GBP",
            &card("Zorbia Platinum Credit Card", "Transfer"),
            ask,
            "",
        ),
        (
            "the bill was paid",
            "csv",
            "bank GBP",
            &card("Zorbia", "Payment received - thank you"),
            ask,
            "",
        ),
        (
            "a debit card",
            "csv",
            "bank GBP",
            &card("Debit card ending 5085", "Debit card payment"),
            "unverified",
            "",
        ),
        (
            "a payment for a card",
            "csv",
            "bank GBP",
            &card("Zorbia", "Payment to credit card 5085"),
            "unverified",
            "",
        ),
        (
            "in a card account",
            "csv",
            "card GBP",
            &card("Zorbia Platinum Credit Card", "Transfer"),
            "ask unsignedIs",
            "",
        ),
    ]);
}

#[test]
fn common_layouts_are_not_refused() {
    let card = "Previous Balance    642.18\nPayments and Credits    -642.18\nPurchases    +390.00\nFees Charged    +29.00\nNew Balance    419.00\nOpening/Closing Date 12/12/25 - 01/11/26\nPAYMENTS AND OTHER CREDITS\nTrans     Post      Description               $ Amount\n12/27     12/27     PAYMENT THANK YOU           -642.18\nPURCHASE\nTrans     Post      Description               $ Amount\n12/14     12/14     SKI SHOP                     312.50\n01/02     01/02     PARTY BARN                    77.50\nFEES AND INTEREST CHARGED\nTrans     Post      Description               $ Amount\n01/11     01/11     LATE FEE                      29.00\n";
    let yen = "Credit limit    JPY 500,000\nPrevious balance    JPY 48,200\nPayments    -JPY 48,200\nNew balance    JPY 43,932\nDate          Shop                                  Amount (JPY)\n2026/08/10    PAYMENT RECEIVED                           -48,200\n2026/08/15    KAZE DENKI 2,000 POINTS USED                31,080\n2026/08/22    KUMO AIR (USD 85.00 x 151.20)               12,852\n";
    let both =
        "Date,Description,Charge,Credit\n2026-12-19,Market,56.00,\n2026-12-28,Thanks,,410.00\n";
    let sections = "Beginning Balance    100.00\nEnding Balance    130.00\nDeposits and Additions\nDate          Description               Amount\n12/05/2026    Payroll                   50.00\nTotal Deposits and Additions            50.00\nChecks Paid\nDate          Description               Amount\n12/14/2026    Check 2051                20.00\nTotal Checks Paid                       20.00\nDaily Ending Balance\nDate                                    Amount\n12/05/2026                              150.00\n12/14/2026                              130.00\n";
    all_are(&[
        (
            "sections, no years",
            "pdf",
            "card USD",
            card,
            "verified +642.18 -312.50 -77.50 -29.00 | ",
            "",
        ),
        (
            "yen",
            "pdf",
            "card JPY",
            yen,
            "verified +482.00 -310.80 -128.52 | ",
            "",
        ),
        (
            "charge",
            "csv",
            "card USD",
            both,
            "unverified -56.00 +410.00",
            "",
        ),
        (
            "charges and payments",
            "csv",
            "card USD",
            &both.replace("Charge,Credit", "Charges,Payments"),
            "unverified -56.00 +410.00",
            "",
        ),
        (
            "a fee is still a fee",
            "csv",
            "bank USD",
            "Date,Description,Amount,Charges\n2026-12-19,Market,-56.00,1.00\n",
            "ask feeInside",
            "",
        ),
        (
            "daily balances",
            "pdf",
            "bank USD",
            sections,
            "verified +50.00 -20.00 | ",
            "",
        ),
        (
            "daily balances that don't fit",
            "pdf",
            "bank USD",
            &sections.replace("              150.00", "              155.00"),
            "unverified",
            "155.00",
        ),
    ]);
    // Real numbers have no comma that could be a separator between cells.
    let mut table = csv("Date,Merchant,Category,Amount,Owed\n2026-06-04,Tea,Food,12.9,257.9\n2026-06-10,Thanks,Food,-200,57.9\n");
    table.typed_numbers = true;
    assert!(!said(&table, "card GBP", "{}").starts_with("unreadable_rows"));
}

#[test]
fn a_sheet_with_something_else_is_asked_about() {
    let mut table = csv("Opening balance,777,\nMoney out,-524.2,\nBiggest payments,,\n2026-03-19,Orchard School,-520\nDate,Description,Amount,Balance\n2026-03-03,Coffee,-4.2,772.8\n2026-03-19,Orchard School,-520,252.8\nDate,Description,Amount\n2026-03-31,Lakeside Inn,-150\n");
    table.typed_numbers = true;
    for (i, line) in table.lines.iter_mut().enumerate() {
        line.page = if i < 4 { 1 } else { 2 + u32::from(i > 6) };
    }
    assert_eq!(said(&table, "bank GBP", "{}"), "ask totalRows");
    assert_eq!(
        said(&table, "bank GBP", r#"{"totalRows":"skip"}"#),
        "verified -4.20 -520.00"
    );
}

/// 6,000 lines took 33 seconds, 12,000 nearly two minutes.
#[test]
fn many_lines_that_look_like_headings_are_read_in_time() {
    let text = format!(
        "Reference,Date,Description,Amount,Balance\nx,2026-12-01,A,-1.00,99.00\n{}",
        ",,Fees,,\n".repeat(20_000)
    );
    let start = CpuTime::start();
    let answer = read(&csv(&text), &Choices::default(), false, "USD");
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
    // Nor may it have given up, which it does after TIME_LIMIT on the clock.
    assert_ne!(answer.err().map(|p| p.code), Some("too_slow"));
}

#[test]
fn payments_on_a_second_sheet_without_a_header_are_asked() {
    let newest_first = "Date,Description,Debit,Credit,Balance\n2026-12-02,Bravo,10.00,,980.00\n\
                        2026-12-01,Alpha,10.00,,990.00\n2026-12-02,Bravo,10.00,,\n";
    let mut table = csv(newest_first);
    table.lines[3].page = 2;
    let found = said(&table, "bank USD", "{}");
    assert!(found.starts_with("ask totalRows"), "{found}");
}

#[test]
fn a_name_at_the_top_of_a_page_belongs_to_the_payment_before_it_only_when_it_stands_apart() {
    let page = |gap: &str| {
        format!(
            "\
Date          Description               Debit    Credit    Balance
2026-12-01    Alpha                     10.00              990.00
              Street

2026-12-02    Bravo                     10.00              980.00
=== 
              Market
{gap}2026-12-03    Charlie                   10.00              970.00
              Road
"
        )
    };
    let bravo = |gap: &str| {
        let table = drawn(&page(gap));
        let found = read(&table, &Choices::default(), false, "USD")
            .ok()
            .unwrap();
        let is_unsure = found.notes.iter().any(|n| n == INCOMPLETE_NAMES);
        (found.rows[1].description.clone(), is_unsure)
    };
    assert_eq!(bravo(""), ("Bravo".to_string(), true));
    assert_eq!(bravo("~\n"), ("Bravo Market".to_string(), false));
}

#[test]
fn a_last_payment_without_a_date_is_asked_about_if_the_others_have_one_each() {
    let text = "Opening balance,,100.00\nDate,Description,Amount\n2026-12-01,Alpha,-10.00\n\
                2026-12-01,Bravo,-10.00\n,Charlie,-5.00\nClosing balance,,75.00\n";
    let found = told("csv", "bank USD", text, "{}");
    assert!(found.starts_with("ask totalRows"), "{found}");
    let once_a_day = text.replace("2026-12-01,Bravo", ",Bravo");
    let found = told("csv", "bank USD", &once_a_day, "{}");
    assert!(found.starts_with("verified"), "{found}");
}

#[test]
fn a_line_that_repeats_a_payment_on_another_page_is_named() {
    let text = "Opening balance,,100.00\nDate,Description,Amount\n2026-12-01,Alpha,-10.00\n\
                2026-12-02,Bravo Cafe,-3.00\nClosing balance,,87.00\n2026-12-02 Bravo Cafe 3 3.00-\n";
    let mut table = csv(text);
    table.lines[5].page = 2;
    let notes = |table: &Table| {
        let s = read(table, &Choices::default(), false, "USD").ok().unwrap();
        (s.check().status, s.notes.join(" "))
    };
    let (status, found) = notes(&table);
    assert_eq!(status, "verified");
    assert!(
        found.contains("1 line repeats a payment on another page"),
        "{found}"
    );
    table.lines[5].page = 1;
    let (status, found) = notes(&table);
    assert_eq!(status, "unverified");
    assert!(found.contains("didn't read 1 line"), "{found}");
}

#[test]
fn what_is_left_on_a_card_is_seen_also_without_a_balance_at_the_start() {
    let text = "Date,Description,Amount,Balance\n2026-12-01,Alpha,10.00 DR,\n\
                2026-12-01,Bravo,5.00 CR,-105.00\n2026-12-02,Charlie,20.00 DR,-125.00\n";
    let found = told("csv", "card USD", text, "{}");
    assert!(
        found.starts_with("unverified -10.00 +5.00 -20.00"),
        "{found}"
    );
}

#[test]
fn a_name_right_above_a_second_header_is_no_part_of_it() {
    let text = "\
Date          Description               Amount    Balance
2026-12-01    Alpha                     -10.00    90.00
2026-12-02    Bravo                     -10.00    80.00
              Street 42
Pending transactions
Date          Description               Amount    Balance
2026-12-03    Charlie                   -5.00
";
    let found = told("pdf", "bank USD", text, "{}");
    assert!(found.contains(INCOMPLETE_NAMES), "{found}");
}

#[test]
fn a_name_above_the_title_of_a_second_table_is_no_part_of_its_header() {
    let row = |y: f64, name, kind, day, amount| {
        [(30.0, name), (170.0, kind), (317.0, day), (583.0, amount)].map(|(x, t)| (x, y, t))
    };
    let mut page = Vec::new();
    page.extend(row(
        40.0,
        "Details",
        "Type",
        "Posting Date",
        ">Transaction Amount",
    ));
    page.extend(row(52.0, "Alpha", "DR", "07 Jan 2026", ">27.90"));
    page.push((30.0, 63.0, "Street"));
    page.extend(row(75.0, "Bravo", "DR", "08 Jan 2026", ">12.90"));
    page.push((30.0, 86.0, "Road"));
    page.push((30.0, 98.0, "Pending transactions"));
    page.extend(row(
        110.0,
        "Details",
        "Type",
        "Posting Date",
        ">Transaction Amount",
    ));
    page.extend(row(122.0, "Charlie", "DR", "09 Jan 2026", ">5.00"));
    let found = read(&pdf(&[page]), &Choices::default(), false, "USD");
    let found = found.map_err(|p| p.text).unwrap();
    let names: Vec<&str> = found.rows.iter().map(|r| r.description.as_str()).collect();
    assert_eq!(names, ["Alpha Street", "Bravo Road"]);
}

#[test]
fn a_balance_right_above_a_second_header_is_no_part_of_it() {
    let text = "\
Date          Description               Amount    Balance
2026-12-02    Bravo                     -20.00    -110.00
2026-12-01    Alpha                     -100.00    -90.00
              Opening balance                       50.00
Pending transactions
Date          Description               Amount    Balance
2026-12-03    Charlie                   -5.00
";
    let found = told("pdf", "bank USD", text, "{}");
    assert!(found.starts_with("held"), "{found}");
}

#[test]
fn a_name_on_a_page_without_a_header_is_whole_also_above_another_table() {
    let text = "\
Date          Description               Amount    Balance
2026-12-01    Alpha                     -10.00    90.00
              Street

2026-12-01    Bravo                     -10.00    80.00
===
2026-12-02    Charlie                   -10.00    70.00
              Road

2026-12-03    Delta                     -10.00    60.00

Pending
Date          Description               Amount    Balance
2026-12-03    Echo                      -5.00
";
    let found = read(&drawn(text), &Choices::default(), false, "USD");
    let rows = found.ok().unwrap().rows;
    let names: Vec<&str> = rows.iter().map(|r| r.description.as_str()).collect();
    assert_eq!(names, ["Alpha Street", "Bravo", "Charlie Road", "Delta"]);
}

#[test]
fn the_rest_of_a_name_on_a_page_with_only_another_table_is_not_lost_in_silence() {
    let page_one = "\
Date          Description               Amount    Balance
2026-12-01    Alpha                     -10.00    90.00
              Street

2026-12-02    Bravo                     -10.00    80.00
===
";
    let pending = "\
Pending
Date          Description               Amount    Balance
2026-12-03    Echo                      -5.00
";
    for top in [
        "              Road\n\n",
        "              Charlie                   -10.00    70.00\n              Road\n\n",
    ] {
        let table = drawn(&format!("{page_one}{top}{pending}"));
        let found = read(&table, &Choices::default(), false, "USD")
            .ok()
            .unwrap();
        let is_whole = found.rows.iter().any(|r| r.description.ends_with(" Road"));
        let is_told = found.notes.iter().any(|n| n == INCOMPLETE_NAMES);
        assert!(is_whole || is_told, "{top}: {:?}", found.notes);
    }
}

#[test]
fn a_starred_line_below_the_balance_at_the_start_is_not_left_out_in_silence() {
    let text = "\
Statement period 07 Jun 2026 to 11 Jun 2026
New balance                     600.82

Amount       Date      Payee              Balance
-7.30        07 Jun    Alpha              -149.81
-695.81      09 Jun    Bravo              -845.62
1,655.97     09 Jun    Charlie            810.35
-205.46      10 Jun    Delta              604.89
0.04         11 Jun    Echo               604.93
-4.11        11 Jun    Foxtrot            600.82
             Balance as on 07 Jun         -142.51

-7.30*       07 Jun    Alpha              -149.81*
";
    let found = told("pdf", "bank USD", text, "{}");
    assert!(
        !found.starts_with("verified") || !found.ends_with("| "),
        "{found}"
    );
}

#[test]
fn a_date_is_no_amount_when_the_columns_are_lined_up() {
    let title = [
        (46.0, "Credit Amount"),
        (154.0, "Debit"),
        (198.0, "Value Dt"),
    ];
    let title = title
        .into_iter()
        .chain([(268.0, "Posting Date"), (366.0, "Narration")]);
    let title = title.chain([(513.0, "Balance")]);
    let mut page: Vec<(f64, f64, &str)> = title.map(|(x, t)| (x, 40.0, t)).collect();
    let rows = [
        (184.0, ">0.54", "16 May", "Golf", ">10700.93"),
        (184.0, ">4.44", "15 May", "Foxtrot", ">10701.47"),
        (184.0, ">1660.89", "14 May", "Echo", ">10705.91"),
        (184.0, ">2.48", "14 May", "Delta", ">12366.80"),
        (121.0, ">0.35", "12 May", "Charlie", ">12369.28"),
    ];
    for (n, (x, amount, day, name, balance)) in rows.into_iter().enumerate() {
        let y = 60.0 + 20.0 * n as f64;
        page.extend([(x, y, amount), (198.0, y, day), (268.0, y, day)]);
        page.extend([(366.0, y, name), (555.0, y, balance)]);
    }
    page.push((30.0, 200.0, "Statement period 12 May 2026 to 16 May 2026"));
    let found = read(&pdf(&[page]), &Choices::default(), false, "USD");
    let rows = found.map_err(|p| p.text).unwrap().rows;
    assert_eq!(rows[0].direction, Some("in"));
}

#[test]
fn payments_of_one_day_that_fit_both_ways_are_asked_about() {
    let text = "Minimum payment due,25.00\nDescription,Date,Amount,Balance\n\
                Alpha,2026-05-02,-1613.91,-5401.41\nBravo,2026-05-02,-1613.91,-3787.50\n\
                Charlie,2026-05-02,-1613.91,-2173.59\n";
    let found = told("csv", "card USD", text, "{}");
    assert!(found.starts_with("ask"), "{found}");
}

#[test]
fn an_amount_in_front_of_a_date_is_no_part_of_it() {
    let text = "8.19 09 Jun 09 Jun Echo\nStatement period 06 Jun 2026 to 09 Jun 2026\n\
                Amount,Value Dt,Posting Date,Narration,Balance\n\
                -29.41,06 Jun,06 Jun,Alpha,500.00\n8.19,09 Jun,09 Jun,Echo,508.19\n";
    let found = told("csv", "bank USD", text, "{}");
    assert!(!found.starts_with("verified"), "{found}");
}

#[test]
fn the_kind_of_a_payment_does_not_make_it_a_sum() {
    let text = "1.12*,Debit,Foxtrot 43357\nAmount,Type,Narration,Date,Balance\n\
                10.00,Debit,Alpha,2026-07-08,90.00\n1.12,Debit,Foxtrot 43357,2026-07-09,88.88\n";
    let found = told("csv", "bank USD", text, "{}");
    assert!(found.contains("didn't read 1 line"), "{found}");
}

#[test]
fn a_payment_with_its_date_beside_the_amount_in_one_cell_is_never_left_out() {
    let text = "\
Date          Details          Amount
2026-07-08    Alpha            10.00 DR
2026-07-09    Bravo            20.00 DR
===
Details          Amount          Date
Charlie          9.00 DR 2026-07-10
";
    let found = told("pdf", "bank USD", text, "{}");
    assert!(found.starts_with("unreadable_rows"), "{found}");
}

#[test]
fn a_payment_that_another_sheet_repeats_is_not_imported_twice() {
    // 80.00 + 10.00 is 90.00 as well, if nothing says which way it went.
    let mut table = csv(
        "Previous balance,120.00\nDate,Name,Amount,Balance\n2026-05-05,Alpha,20.00,100.00\n\
         2026-05-06,Bravo,10.00,90.00\n2026-05-07,Charlie,10.00,80.00\n\
         2026-05-06,Bravo,10.00,90.00\n",
    );
    table.lines.last_mut().unwrap().page += 1;
    let found = said(&table, "bank USD", "{}");
    assert!(!found.starts_with("verified"), "{found}");
}

#[test]
fn the_balance_of_today_has_to_be_the_last_one() {
    let text = "Opening balance,100.00\nDate,Name,Amount,Balance\n2026-05-05,Alpha,-20.00,80.00\n\
                2026-05-06,Bravo,-1.00,79.00\nCurrent balance,80.00\n";
    let found = told("csv", "bank USD", text, "{}");
    assert!(found.contains("doesn't understand this balance"), "{found}");
}

#[test]
fn a_last_name_above_a_balance_is_not_cut_in_silence() {
    let mut page = Vec::new();
    let mut row = |y: f64, cells: [&'static str; 5]| {
        let x = [156.0, 170.0, 254.0, 338.0, 583.0];
        let cells = x.into_iter().zip(cells).filter(|c| !c.1.is_empty());
        page.extend(cells.map(|(x, t)| (x, y, t)));
    };
    let title = [
        ">Transaction Amount",
        "Cheque No.",
        "Date",
        "Payee",
        ">Running Balance",
    ];
    row(40.0, title);
    row(60.0, [">-10.00", "1000", "28/06/2026", "Alpha", ">90.00"]);
    row(71.0, ["", "", "", "Upcoming payments", ""]);
    row(91.0, [">-10.00", "1037", "29/06/2026", "Bravo", ">80.00"]);
    row(102.0, ["", "", "", "Fees", ""]);
    page.push((30.0, 122.0, "Your balance at the start"));
    page.push((290.0, 122.0, "3.10"));
    let found = read(&pdf(&[page]), &Choices::default(), false, "USD");
    let rows = found.map_err(|p| p.text).unwrap().rows;
    let names: Vec<&str> = rows.iter().map(|r| r.description.as_str()).collect();
    assert_eq!(names, ["Alpha Upcoming payments", "Bravo Fees"]);
}

#[test]
fn an_amount_with_its_direction_is_no_part_of_a_name() {
    let row = |y: f64, date, name, amount| [(30.0, y, date), (115.0, y, name), (335.0, y, amount)];
    let mut first = row(40.0, "Txn Date", "Details", ">Amount").to_vec();
    first.extend(row(60.0, "Jan 6, 2026", "Alpha", ">90.93 DR"));
    first.push((115.0, 71.0, "Alpha street"));
    first.extend(row(91.0, "Jan 7, 2026", "Bravo", ">68.00 DR"));
    first.push((115.0, 102.0, "Bravo street"));
    let notes = |rest: &'static str| {
        let mut page = first.clone();
        page.push((115.0, 113.0, rest));
        let found = read(&pdf(&[page]), &Choices::default(), false, "USD");
        found.map_err(|p| p.text).unwrap().notes.join(" ")
    };
    for lost in [
        "2.99 CR PLONKA ZORBA",
        "PLONKA ZORBA 2.99 CR",
        "-2.99 PLONKA ZORBA",
    ] {
        assert!(notes(lost).contains("didn't read 1 line"), "{lost}");
    }
    assert!(!notes("12.50 EUR abroad").contains("didn't read"));
}

#[test]
fn a_name_that_goes_on_alone_below_another_header_is_not_cut_in_silence() {
    let row = |y: f64, x: [f64; 2], cells: [&'static str; 4]| {
        let x = [x[0], x[1], 291.0, 299.0];
        let cells = x.into_iter().zip(cells).filter(|c| !c.1.is_empty());
        cells.map(move |(x, t)| (x, y, t)).collect::<Vec<_>>()
    };
    let mut first = row(
        40.0,
        [30.0, 108.0],
        ["Txn Date", "Particulars", ">Amount", "Sign"],
    );
    first.extend(row(
        52.0,
        [30.0, 108.0],
        ["01/08/2026", "PLONKA ZORBA", ">8.91", "DR"],
    ));
    first.extend(row(
        64.0,
        [30.0, 108.0],
        ["", "PLONKB GLUGB", ">8.91", "DR"],
    ));
    first.extend(row(
        76.0,
        [30.0, 108.0],
        ["15/08/2026", "PLONKC ZORBC", ">2130.20", "DR"],
    ));
    first.push((30.0, 88.0, "Page 1 of 2"));
    let mut second = row(
        52.0,
        [164.0, 30.0],
        ["Txn Date", "Particulars", ">Amount", "Sign"],
    );
    second.push((30.0, 63.0, "PLONKC BLATC 44347"));
    second.push((30.0, 75.0, "Page 2 of 2"));
    let found = read(&pdf(&[first, second]), &Choices::default(), false, "USD");
    let found = found.map_err(|p| p.text).unwrap();
    let is_whole = found.rows[2].description.ends_with("44347");
    let is_told = found.notes.iter().any(|n| n == INCOMPLETE_NAMES);
    assert!(is_whole || is_told, "{:?}", found.notes);
}

#[test]
fn a_day_the_other_way_round_does_not_prove_a_direction_nobody_printed() {
    // 5.54 is a misprint of 2.77, and 2.77 back in explains it as well.
    let text =
        "Opening balance,535.84\nDate,Name,Amount,Balance\n2026-02-11,Alpha,810.00,-274.16\n\
                2026-02-12,Bravo,2.77,-276.93\n2026-02-12,Charlie,5.54,-279.70\n";
    let found = told("csv", "bank USD", text, "{}");
    assert!(!found.starts_with("verified"), "{found}");
}

#[test]
fn a_title_that_ends_in_card_is_that_of_a_card() {
    let text = |title: &str| {
        format!(
            "{title}\nPrevious balance,50.00\nDate,Shop,Amount\n2026-08-02,Alpha,10.00\n\
                 2026-08-10,Bravo,-50.00\nNew balance,10.00\n"
        )
    };
    for title in [
        "Aoyama Sample Card",
        "Billing month August\nNew purchases,10.00",
    ] {
        let found = told("csv", "bank USD", &text(title), "{}");
        assert!(found.starts_with("ask accountType"), "{title}: {found}");
    }
    for title in [
        "Sample Bank",
        "Your debit card",
        "Debit card purchases,10.00",
    ] {
        let found = told("csv", "bank USD", &text(title), "{}");
        assert!(!found.starts_with("ask accountType"), "{title}: {found}");
    }
}

#[test]
fn a_full_date_in_front_of_a_name_is_not_replaced_by_that_of_the_line_above() {
    let row = |y: f64, a, b, amount| [(30.0, y, a), (230.0, y, b), (500.0, y, amount)];
    let mut first = vec![(30.0, 20.0, "Old balance $100.00")];
    first.extend(row(40.0, "Date of posting", "Particulars", ">Amount"));
    first.extend(row(60.0, "09 Oct 2026", "ALPHA ALPHA", ">-$10.00"));
    first.extend(row(80.0, "17 Oct 2026", "BRAVO BRAVO", ">-$20.00"));
    // The next page has its columns in another order.
    let mut second = row(40.0, "Particulars", "Date of posting", ">Amount").to_vec();
    second.extend(row(60.0, "CHARLIE CHARLIE", "17 Oct 2026", ">$6.58"));
    second.push((30.0, 80.0, "Balance at the end of the period $41.22"));
    second.push((30.0, 120.0, "10 Oct 2026 PLONKB GLUGB -$35.36"));
    let mut table = pdf(&[first, second]);
    // As wide as the table.
    let last = &mut table.lines.last_mut().unwrap().cells[0];
    (last.x0, last.x1) = (30.0, 500.0);
    let found = said(&table, "bank USD", "{}");
    assert!(found.starts_with("unreadable_rows"), "{found}");
}

#[test]
fn a_day_that_is_cut_off_in_its_year_is_noticed() {
    let text = "Amount,Payee,Date\n-10.00,Alpha,15 Aug 2026\n-20.00,Bravo,11 Aug 2026\n\
                -30.00,Charlie,03 Aug 20\n";
    let found = told("csv", "bank USD", text, "{}");
    assert!(found.starts_with("cut_off"), "{found}");
}

#[test]
fn a_last_payment_without_a_date_is_not_left_out_because_it_fits() {
    let text = "Previous balance,100.00\nNew balance,58.00\nDate,Payee,Debit,Credit\n\
                2026-05-07,Alpha,30.00,\n2026-05-20,Bravo,12.00,\n,Charlie,6.00,\n";
    let found = told("csv", "bank USD", text, "{}");
    assert!(found.starts_with("ask"), "{found}");
}

#[test]
fn a_note_below_the_last_payment_of_a_sheet_is_no_name() {
    let mut table = csv("Description,Date,Amount,Status\n\
         Alpha,2026-12-01,-10.00,Completed\nStreet 1,,,\n\
         Bravo,2026-12-02,-20.00,Completed\nStreet 2,,,\n\
         Charlie,2026-12-03,-30.00,Completed\nPlease look at this statement and tell us\n\
         Delta,2026-12-03,-5.00,Declined\n");
    table.lines.last_mut().unwrap().page += 1;
    let found = read(&table, &Choices::default(), false, "USD");
    let rows = found.map_err(|p| p.text).unwrap().rows;
    let names: Vec<&str> = rows.iter().map(|r| r.description.as_str()).collect();
    assert_eq!(names, ["Alpha Street 1", "Bravo Street 2", "Charlie"]);
}

#[test]
fn a_name_that_goes_on_below_another_header_is_not_cut_in_silence() {
    let text = "\
Date          Description               Amount
2026-12-01    Alpha                     -10.00
              Street

2026-12-02    Bravo                     -10.00
===
Amount        Reference   Description               Date
                          Road
";
    let table = drawn(text);
    let found = read(&table, &Choices::default(), false, "USD")
        .ok()
        .unwrap();
    let is_told = found.notes.iter().any(|n| n == INCOMPLETE_NAMES);
    assert!(is_told, "{:?}", found.notes);
}

#[test]
fn a_balance_of_the_only_day_is_the_one_at_the_start_if_it_fits() {
    let text = "New balance,-20.00\nDate,Description,Amount,Type,Balance\n\
                2026-12-01,Bravo,100.00,,-20.00\n2026-12-01,Alpha,10.00,CR,80.00\n\
                2026-12-01,Charlie,30.00,,70.00\n,Balance as on 2026-12-01,,,100.00\n";
    let found = read(&csv(text), &Choices::default(), true, "USD");
    assert_eq!(found.map_err(|p| p.text).unwrap().opening, Some(10000));
}

#[test]
fn a_balance_right_below_a_header_is_no_part_of_it() {
    let text = "\
Pending
Transaction Details         Txn Date      Value Date    Paid out   Credit    Closing Balance
Charlie                     04/15/2026    04/15/2026    5.00
Booked transactions
Transaction Details         Txn Date      Value Date    Paid out   Credit    Closing Balance
Balance as on 04/07/2026                                                              $100.00
Alpha                       04/07/2026    04/07/2026    10.00      0.00                 90.00
Bravo                       04/15/2026    04/15/2026    10.00      0.00                 80.00
";
    let found = read(&drawn(text), &Choices::default(), false, "USD")
        .ok()
        .unwrap();
    assert_eq!(found.opening, Some(10000));
}

#[test]
fn the_day_of_a_pending_payment_is_not_that_of_the_next_one() {
    let text = "Pending transactions\nDate,Description,Amount,Balance\n2026-12-14,Echo,-5.00,\n\
                Booked transactions\nDate,Description,Amount,Balance\n,Alpha,-10.00,90.00\n\
                2026-12-02,Bravo,-10.00,80.00\n";
    let found = told("csv", "bank USD", text, "{}");
    assert!(found.contains("line 6: no date"), "{found}");
}

#[test]
fn an_amount_that_could_be_a_date_is_seen_outside_the_table() {
    let text = "2026-12-01,Alpha,3.21-\nDate,Description,Amount,Balance\n\
                2026-12-01,Bravo,-10.00,90.00\n2026-12-02,Charlie,-10.00,80.00\n";
    let found = told("csv", "bank USD", text, "{}");
    assert!(!found.starts_with("verified"), "{found}");
}

#[test]
fn a_starred_line_above_the_table_is_no_sentence() {
    let text = "1.25*,Alpha Beta,-20.00*,\"Dec 1, 2026\",70.00*\nOpening balance,,,,90.00\n\
                Fee,Description,Amount,Date,Balance\n0.00,Bravo,-10.00,\"Dec 2, 2026\",80.00\n\
                0.00,Charlie,-10.00,\"Dec 3, 2026\",70.00\n";
    let found = told("csv", "bank USD", text, "{}");
    assert!(!found.starts_with("verified"), "{found}");
}

#[test]
fn a_balance_before_its_name_is_understood() {
    let text = "\
1000.00   Opening balance
Date          Description               Amount
2026-12-01    Alpha                     -10.00
980.00   Closing balance
";
    let found = told("pdf", "bank USD", text, "{}");
    assert!(found.starts_with("held"), "{found}");
}

#[test]
fn a_payment_that_looked_like_a_total_counts_for_the_direction() {
    // Money out has a minus in the column for it, and only the balances show that.
    let text = "Opening balance,,100.00\nDate,Description,Debit\n2026-12-01,Alpha,-10.00\n\
                2026-12-02,Total,-30.00\n2026-12-03,Bravo,5.00\nClosing balance,,65.00\n";
    let found = told("csv", "bank USD", text, r#"{"totalRows":"import"}"#);
    assert!(found.starts_with("verified"), "{found}");
}

#[test]
fn a_date_whose_year_may_stand_first_is_not_guessed() {
    let file = |above: &str, days: [&str; 2]| {
        let [a, b] = days;
        format!("{above}Date,Description,Amount,Balance\n{a},Alpha,-1.00,99.00\n{b},Bravo,-1.00,98.00\n")
    };
    let japanese = ["26-01-02", "26-01-03"];
    let first = |text: &str, choices: &str| {
        let answers: Choices = serde_json::from_str(choices).unwrap();
        let s = read(&csv(text), &answers, false, "USD").unwrap();
        (s.asks.join(","), s.rows.first().map(|r| r.date.clone()))
    };
    let is = |day: &str| (String::new(), Some(day.to_string()));
    let asked = ("dayFirst".to_string(), None);
    assert_eq!(first(&file("", japanese), "{}"), asked);
    assert_eq!(
        first(&file("", japanese), r#"{"yearFirst":true}"#),
        is("2026-01-02")
    );
    assert_eq!(
        first(&file("", japanese), r#"{"dayFirst":true}"#),
        is("2002-01-26")
    );
    for above in [
        "Statement period 2026-01-01 to 2026-01-31\n",
        "Statement period 26-01-01 to 26-01-31\n",
        "Printed on 2026-02-01\n",
    ] {
        assert_eq!(
            first(&file(above, japanese), "{}"),
            is("2026-01-02"),
            "{above}"
        );
    }
    // The usual dates need no new question.
    assert_eq!(
        first(&file("", ["13/12/26", "14/12/26"]), "{}"),
        is("2026-12-13")
    );
    let above = "Statement period 01/12/2026 to 31/12/2026\n";
    assert_eq!(
        first(&file(above, ["05/12/26", "05/12/26"]), "{}"),
        is("2026-12-05")
    );
}

/// Without a balance at both ends nothing shows that no payment is missing.
#[test]
fn a_line_is_passed_over_only_if_the_balances_prove_it_or_it_is_named() {
    let table = "Date,Description,Amount,Balance\n2026-12-01,Pay,1000.00,1100.00\n2026-12-02,Service fee,-5.00,1095.00\n2026-12-03,Bravo,-20.00,1075.00\n";
    let list = "Date,Description,Amount\n2026-12-01,Pay,1000.00\n2026-12-02,Service fee,-5.00\n";
    let page = |more: &str| {
        format!("Date          Description               Amount    Balance\n2026-12-01    Pay                       1000.00   1100.00\n2026-12-02    Alpha                     -5.00     1095.00\n2026-12-03    Bravo                     -20.00    1075.00\n~\n~\n{more}\n")
    };
    let csv = |more: &str| format!("{table}{more}\n");
    let proven =
        |more: &str| format!("Opening balance,100.00\nClosing balance,1075.00\n{table}{more}\n");
    let (unread, named) = ("zanto didn't read 1 line", "look like a payment: \"");
    all_are(&[
        // The amount of another payment is no sum.
        (
            "the same fee again",
            "csv",
            "bank USD",
            &csv(",Service fee,-5.00,"),
            "ask totalRows",
            "",
        ),
        (
            "in one cell",
            "csv",
            "bank USD",
            &csv("\"2026-12-31,Service fee,-5.00,\""),
            "unverified",
            unread,
        ),
        (
            "without quotes",
            "csv",
            "bank USD",
            &csv("2026-12-31 Service fee -5.00"),
            "unreadable_rows",
            "Service fee",
        ),
        (
            "without balances",
            "csv",
            "bank USD",
            &format!("{list}\"2026-12-31,Service fee,-5.00\"\n"),
            "unverified",
            unread,
        ),
        (
            "in a PDF",
            "pdf",
            "bank USD",
            &page("              Service fee               -5.00"),
            "ask totalRows",
            "",
        ),
        (
            "a sum in and out",
            "csv",
            "bank USD",
            &csv(",Totals,1000.00,25.00"),
            "verified",
            "| ",
        ),
        // What a rule takes for no payment is named.
        (
            "a rate",
            "pdf",
            "bank USD",
            &page("CASHBACK 1% 25.00"),
            "verified",
            named,
        ),
        (
            "a year",
            "pdf",
            "bank USD",
            &page("FEE FOR THE CARD IN 2026 25.00"),
            "verified",
            named,
        ),
        (
            "a limit",
            "pdf",
            "bank USD",
            &page("AVAILABLE NOW LTD 25.00"),
            "verified",
            named,
        ),
        (
            "a part of a name",
            "csv",
            "bank USD",
            &csv(",ATM 25.00 HIGH STREET,,"),
            "verified",
            named,
        ),
        (
            "a sentence",
            "csv",
            "bank USD",
            &csv("Card payment to the big shop in London GB 45.00 1030.00"),
            "verified",
            named,
        ),
        (
            "a sum of nothing",
            "pdf",
            "bank USD",
            &page("REFUND 1100.00"),
            "unverified",
            unread,
        ),
        // Nothing can be missing.
        (
            "proven",
            "csv",
            "bank USD",
            &proven("Average rate,25.00"),
            "verified",
            "-20.00 | ",
        ),
        (
            "another table",
            "csv",
            "bank USD",
            &proven("Instalment plans\n,Hotel,38.61,"),
            "verified",
            "\"Hotel 38.61",
        ),
    ]);
}

#[test]
fn a_dated_total_is_never_left_out_in_silence() {
    let file = |rows: &str| format!("Date,Description,Amount\n{rows}2026-12-31,Total,-45.00\n");
    all_are(&[
        (
            "one payment",
            "csv",
            "bank USD",
            &file("2026-12-01,Shop,-45.00\n"),
            "ask totalRows",
            "",
        ),
        (
            "two payments",
            "csv",
            "bank USD",
            &file("2026-12-01,Shop,-40.00\n2026-12-02,Bus,-5.00\n"),
            "unverified",
            "Left out as a sum: 2026-12-31 Total -45.00.",
        ),
    ]);
}

#[test]
fn an_undated_payment_beside_a_balance_is_one() {
    all_are(&[
        ("interest", "pdf", "bank USD", "Date          Description               Debit    Credit    Balance\n2026-12-10    Transfer                           100.00    600.00\n2026-12-30    Interest                           3.10      603.10\n              Service fee               2.00               601.10\n", "verified +100.00 +3.10 -2.00", ""),
        ("below rates", "csv", "bank USD", "Date,Description,Amount,Balance\n2026-12-01,Pay,1000.00,1100.00\n2026-12-02,Alpha,-5.00,1095.00\nInterest rates\n2026-12-03,Bravo,-30.00,1065.00\n", "verified +1000.00 -5.00 -30.00", ""),
    ]);
}

#[test]
fn a_page_that_is_there_twice_or_has_other_columns_is_told() {
    let page = "Date          Description               Amount\n2026-12-01    Alpha                     -10.00\n2026-12-02    Bravo                     -10.00\n";
    let other = "Date          Description               Amount    Balance\n2026-12-01    Alpha                     -10.00    990.00\n===\n2026-12-02    Bravo           -10.00    980.00\n";
    all_are(&[
        (
            "twice",
            "pdf",
            "bank USD",
            &format!("{page}===\n{page}"),
            "unverified",
            "Two pages",
        ),
        (
            "elsewhere",
            "pdf",
            "bank USD",
            other,
            "unreadable_rows",
            "more than one amount",
        ),
    ]);
}

#[test]
fn a_missing_page_is_noticed_however_its_number_is_written() {
    let file = |number: &str| format!("{ENDS}~\n~\n~\n{number}\n");
    for number in [
        "Page 1 of 3",
        "Page No. 1 of 3",
        "Page Number 1 of 3",
        "Page : 1/3",
        "Page 1 | 3",
        "P. 1/3",
        "Sheet 1 of 3",
        "Seite 1 von 3",
        "1 of 3",
        "1/3",
        "- 1 / 3 -",
        "Continued on next page",
    ] {
        let found = told("pdf", "bank USD", &file(number), "{}");
        assert!(
            found.starts_with("unverified") && found.contains("Pages"),
            "{number}: {found}"
        );
    }
    for number in ["Page 1 of 1", "1/1", "Sheet Number 88", "Page 1"] {
        let found = told("pdf", "bank USD", &file(number), "{}");
        assert!(found.starts_with("verified"), "{number}: {found}");
    }
    // Not a page number.
    let table = TABLE.replace("2026-12-02", "              Boiler 1 of 2\n~\n2026-12-02");
    let s = read(&drawn(&table), &Choices::default(), false, "USD").unwrap();
    assert_eq!(s.rows[0].description, "Alpha Boiler 1 of 2");
}

/// If both directions fit and nothing printed decides, the user does.
#[test]
fn a_direction_that_only_the_user_knows_is_asked_for() {
    let card = "Previous balance      -150.00\nNew balance           -97.45\nMinimum payment       25.00\nDate          Description               Amount\n2026-12-02    Ski rental                -85.00\n2026-12-10    Payment received          150.00\n2026-12-15    Comics                    -12.45\n";
    let odd = "Previous balance,150.00\nPurchases,97.45\nNew balance,97.45\nDate,Description,Amount\n2026-12-02,Ski rental,85.00 CR\n2026-12-10,Payment,-150.00\n2026-12-15,Comics,12.45\n";
    let behind = "Date,Description,Amount,Balance,Type\n2026-12-01,Alpha,10.00,90.00,DR\n2026-12-02,Bravo,10.00,80.00,DR\n2026-12-03,Charlie,5.00,75.00,DR\n";
    all_are(&[
        (
            "debt as minus",
            "pdf",
            "card USD",
            card,
            "ask unsignedIs",
            "",
        ),
        ("one odd mark", "csv", "card USD", odd, "held", ""),
        (
            "DR behind the balance",
            "csv",
            "bank USD",
            behind,
            "ask unsignedIs",
            "",
        ),
        (
            "two marks",
            "csv",
            "bank USD",
            &behind.replace("5.00,75.00,DR", "5.00,85.00,CR"),
            "verified -10.00 -10.00 +5.00",
            "",
        ),
        (
            "DR in the column for it",
            "csv",
            "bank USD",
            &CSV.replace("10.00,,990.00", "10.00 DR,,990.00"),
            "verified -10.00 -10.00",
            "",
        ),
        (
            "a minus above the first balance",
            "csv",
            "bank USD",
            &CSV.replace("10.00,,990.00", "10.00-,,990.00"),
            "unverified",
            "if a minus is money in or out",
        ),
    ]);
    let answer = |text: &str, side: &str| {
        told(
            "csv",
            "bank USD",
            text,
            &format!("{{\"unsignedIs\":\"{side}\"}}"),
        )
    };
    assert!(answer(behind, "out").starts_with("verified -10.00 -10.00 -5.00"));
    assert!(answer(behind, "in").starts_with("verified +10.00 +10.00 +5.00"));
    let card = |side: &str| {
        told(
            "pdf",
            "card USD",
            card,
            &format!("{{\"unsignedIs\":\"{side}\"}}"),
        )
    };
    assert!(
        card("in").starts_with("verified -85.00 +150.00 -12.45"),
        "{}",
        card("in")
    );
}

#[test]
fn the_booked_balance_is_the_balance() {
    let file = |columns: &str, swap: bool| {
        let row = |name: &str, amount: &str, booked: &str, free: &str| match swap {
            true => format!("2026-12-01,{name},{amount},{free},{booked}\n"),
            false => format!("2026-12-01,{name},{amount},{booked},{free}\n"),
        };
        let rows = row("Alpha", "-20.00", "480.00", "1480.00")
            + &row("Bravo", "-45.00", "435.00", "1435.00");
        format!("Date,Description,Amount,{columns}\n{rows}")
    };
    for (columns, swap) in [
        ("Ledger Balance,Available Balance", false),
        ("Available Balance,Ledger Balance", true),
        ("Booked balance,Available balance", false),
    ] {
        let s = read(
            &csv(&file(columns, swap)),
            &Choices::default(),
            false,
            "USD",
        )
        .unwrap();
        assert_eq!(s.rows[0].balance, Some(48000), "{columns}");
    }
}

#[test]
fn what_a_file_prints_needs_no_question() {
    let dated = "Date          Description               Amount\n12/15         Alpha                     -10.00\n01/02         Bravo                     -10.00\n";
    let pending = "Opening balance   100.00\nClosing balance   90.00\nPending from 1 December 2026 to 31 December 2026\nStart         What                      Sum\n2026-12-30    Hotel                     50.00\nAccount transactions from 1 December 2026 to 31 December 2026\nDate          Description               Amount    Balance\n2026-12-01    Alpha                     -10.00    90.00\n";
    let table = "Date          Description               Debit    Credit    Balance\n";
    let checks = "Date          Check       Amount    Date          Check       Amount\n2026-12-01    101         -10.00    2026-12-03    103         -30.00\n";
    all_are(&[
        ("a period and an account", "pdf", "bank USD", &format!("December 9, 2025 - January 8, 2026 Account number: 00099 ORSON\n{dated}"), "unverified -10.00 -10.00", ""),
        ("a day of the balance", "pdf", "bank USD", &format!("Statement Balance as of 01/20/2026\n{dated}"), "unverified -10.00 -10.00", ""),
        ("pending from … to …", "pdf", "bank USD", pending, "verified -10.00", ""),
        ("carried forward on the first day", "pdf", "bank USD", &format!("Period: 2026-12-01 - 2026-12-31\n{table}2026-12-01    Balance carried forward                      1000.00\n2026-12-01    Alpha                     10.00              990.00\n"), "verified -10.00", ""),
        ("carried forward on another day", "pdf", "bank USD", &format!("Period: 2026-11-01 - 2026-12-31\n{table}2026-12-01    Balance carried forward                      1000.00\n2026-12-01    Alpha                     10.00              990.00\n"), "unverified -10.00", "Pages"),
        ("beside each other", "pdf", "bank USD", checks, "side_by_side", "beside each other"),
        ("a column with statuses", "csv", "bank USD", "Date,Partner Name,Amount,Info\n2026-12-01,Alpha,-10.00,Umsatz gebucht\n2026-12-02,Bravo,-20.00,Umsatz vorgemerkt\n", "unverified -10.00, 1 pending", ""),
    ]);
}

/// A date or a part of a name that zanto had to guess is told, where the file shows it.
#[test]
fn a_guessed_day_and_a_short_name_are_told() {
    let head = "Date          Description               Debit    Credit    Balance\n";
    let pdf = format!("Opening balance   100.00\n{head}2026-12-01    Alpha                     10.00              90.00\n                                        Closing balance\n2026-12-02    Bravo                     10.00              80.00\n");
    let same =
        "2026-12-01    Alpha       10.00     90.00\n2026-12-01    Bravo       10.00     80.00\n";
    let blanks = "              Charlie     10.00     70.00\n              Delta       10.00     60.00\n2026-12-03    Echo        10.00     50.00\n";
    let rows = format!("Date          Description Debit     Balance\n{same}{blanks}");
    let once = format!(
        "Date          Description Debit     Balance\n{}{blanks}",
        same.replace("2026-12-01    Bravo", "              Bravo")
    );
    let table = "Opening balance   100.00\nDate          Description     Amount    Ending daily\n                                        balance\n2026-12-01    Alpha           -10.00    90.00\n2026-12-02    Bravo           -10.00    70.00\n2026-12-03    Charlie         -10.00    70.00\nClosing balance   70.00\n";
    all_are(&[
        (
            "a CSV without a day",
            "csv",
            "bank USD",
            &CSV.replace("2026-12-02,", ","),
            "verified",
            "without a date",
        ),
        (
            "a PDF that prints each day",
            "pdf",
            "bank USD",
            &rows,
            "verified",
            "without a date",
        ),
        (
            "a PDF that prints a day once",
            "pdf",
            "bank USD",
            &once,
            "verified",
            "| ",
        ),
        (
            "a label below a name",
            "pdf",
            "bank USD",
            &pdf,
            "verified",
            "may be incomplete",
        ),
        (
            "a header on two lines",
            "pdf",
            "bank USD",
            table,
            "held",
            "",
        ),
    ]);
    assert!(!told("pdf", "bank USD", &once, "{}").contains("without a date"));
    let odd = "Date,Description,Debit,Credit,Balance\n2026-12-01,Salary,,900.00,1000.00\n2026-12-02,Alpha,10.00,,990.00\n2026-12-03,Bravo,,50.00-,1040.00\n";
    all_are(&[(
        "one odd minus",
        "csv",
        "bank USD",
        odd,
        "unverified +900.00 -10.00 +50.00",
        "if a minus is money in or out",
    )]);
}

/// Names that sound like a balance, a sum or points.
#[test]
fn a_shop_with_the_name_of_a_balance_is_a_shop() {
    let head = "Date          Description               Debit    Credit    Balance\n";
    let shop = format!("Opening balance   100.00\n{head}              New Balance Store 1042\n2026-12-01    Alpha                     10.00              90.00\n              Points Shop\nClosing balance   90.00\n");
    let total = format!("{head}2026-12-01    Total Energies            10.00              90.00\n              Fees\n2026-12-02    Bravo                     10.00              80.00\n");
    let last = "Date,Value date,Description,Amount\n2026-12-02,2026-12-02,Alpha,-10.00\n,2026-12-02,Bravo,-10.00\n,,Charlie,-10.00\n,2026-12-01,Delta,-10.00\n";
    all_are(&[
        (
            "a balance above a payment",
            "pdf",
            "bank USD",
            &shop,
            "verified -10.00",
            "may be incomplete",
        ),
        (
            "a heading below a sum",
            "pdf",
            "bank USD",
            &total,
            "verified -10.00 -10.00",
            "",
        ),
        (
            "a day that isn't that of the line above",
            "csv",
            "bank USD",
            last,
            "unverified",
            "without a date",
        ),
    ]);
    // "Pending" above a header is a title, also in the place of the statuses.
    let later = "Date          Details        State        Amount    Balance\n2026-12-01    Alpha          Completed    -10.00    90.00\n2026-12-03    Bravo          Completed    -20.00    70.00\n                             Pending\nDate          Details        State        Amount    Balance\n2026-12-03    Charlie                     -5.00\n";
    assert_eq!(
        told("pdf", "bank USD", later, "{}"),
        "verified -10.00 -20.00, 1 pending | "
    );
    // Nor is the number of a page. The next one has its columns in another order.
    let order = "Date          Details        Balance     Amount\nPage 1 of 2\n===\nDate          Details        Amount      Balance\n2026-12-01    Alpha          -10.00       90.00\n2026-12-03    Bravo          -20.00       70.00\n";
    assert_eq!(
        told("pdf", "bank USD", order, "{}"),
        "verified -10.00 -20.00 | "
    );
    // The first line of a name below the header is no part of that.
    let above = "Date          Details                            Amount    Balance\n              AVAILABLE NOW LTD\n2026-12-01    Alpha                              -10.00    90.00\n2026-12-03    Bravo                              -20.00    70.00\n";
    let found = told("pdf", "bank USD", above, "{}");
    assert!(found.contains("may be incomplete"), "{found}");
    // "Fees" stands where a name goes on: it begins no section.
    assert!(told("pdf", "bank USD", &total, "{}").contains("may be incomplete"));
}

#[test]
fn a_card_account_in_a_bank_account_is_asked_about() {
    let text = "Example Bank Cash Card,Account ending in 0000\nPrevious Statement Balance,150.00\nNew Balance,97.45\nDate,Description,Amount\n2026-10-29,Alpha,12.45\n2026-11-03,Online payment,-150.00\n2026-11-14,Bravo,85.00\n";
    assert!(told("csv", "bank USD", text, "{}").starts_with("ask accountType"));
    assert!(told("csv", "card USD", text, "{}").starts_with("verified -12.45 +150.00 -85.00"));
}

#[test]
fn a_balance_below_the_table_moves_no_amount() {
    let text = "Date        Description       Credit Amount      Debit\n2026-04-04  Alpha                                 63.69\n2026-04-04  Bravo                                 87.43\n2026-04-04  Charlie                     88.65\n2026-04-04  Delta                                  0.28\n2026-04-02  Echo                                 798.00\nBalance as on 2026-04-04    1567.99\n";
    let found = told("pdf", "card USD", text, "{}");
    assert!(found.contains(" +88.65 "), "{found}");
}

#[test]
fn a_guessed_day_is_told_beside_another_date() {
    let file = "Date,Value Date,Details,Debit,Credit,Balance\n2026-04-01,2026-04-01,Alpha,20.00,,980.00\n,2026-04-03,Bravo,,50.00,1030.00\n2026-04-05,2026-04-04,Charlie,30.00,,1000.00\n";
    let found = told("csv", "bank USD", file, "{}");
    assert!(found.contains("1 payment without a date"), "{found}");
}

/// Rules that nothing else here would miss.
#[test]
fn an_excuse_never_hides_a_payment() {
    let ends = |row: &str| {
        format!("Opening balance,100.00\nDate,Description,Amount\n2026-12-01,Alpha,-10.00\n{row}\n2026-12-03,Bravo,-20.00\nClosing balance,58.00\n")
    };
    let beside = "Opening balance   100.00\nDate          Description                        Amount    Balance\n2026-12-01    Alpha                              -10.00    90.00\n              Bravo  12.00  78.00\n2026-12-03    Charlie                            -20.00    70.00\n";
    let year_only = "Your contract of 5 January 2026\nDate,Description,Amount\n12 Aug,Alpha,-10.00\n13 Aug,Bravo,-10.00\n";
    all_are(&[
        (
            "a fee for a missed minimum payment",
            "csv",
            "bank USD",
            "Date,Description,Amount\n2026-12-01,Alpha,-10.00\nBelow limit fee,12.00,\n",
            "unverified",
            "didn't read",
        ),
        (
            "a rate in the name of an unreadable payment",
            "csv",
            "bank USD",
            &ends("2026-12-02,Cashback 1%,1.2.3"),
            "unreadable_rows",
            "1.2.3",
        ),
        (
            "an amount and a balance in the place of a name",
            "pdf",
            "bank USD",
            beside,
            "unverified",
            "didn't read",
        ),
    ]);
    // Also where the user says what the columns are.
    let german = "Tag;Name;Betrag;Info\n2026-12-01;Alpha;-10,00;Umsatz gebucht\n2026-12-02;Bravo;-20,00;Umsatz vorgemerkt\n";
    let columns = r#"{"columns":{"date":0,"description":1,"amount":2}}"#;
    assert_eq!(
        told("csv", "bank EUR", german, columns),
        "unverified -10.00, 1 pending | "
    );
    // The user types a year, and the file prints another one.
    let asks = |year: i64| {
        told(
            "csv",
            "bank USD",
            year_only,
            &format!("{{\"year\":{year}}}"),
        )
    };
    assert!(asks(2031).starts_with("ask year"), "{}", asks(2031));
    assert!(asks(2026).starts_with("unverified"), "{}", asks(2026));
}

/// The day of each payment, or why there is none.
fn days_of(account: &str, text: &str) -> (String, String) {
    let (is_card, currency) = account.split_once(' ').unwrap();
    match read(
        &drawn(text),
        &Choices::default(),
        is_card == "card",
        currency,
    ) {
        Ok(s) => {
            let days: Vec<&str> = s.rows.iter().map(|r| &r.date[2..]).collect();
            (
                format!("{} {}", s.check().status, days.join(" ")),
                s.notes.join(" "),
            )
        }
        Err(p) => (p.text, String::new()),
    }
}

#[test]
fn a_year_on_a_line_of_its_own_counts_from_there_on() {
    let head = "Statement date: 08 January 2026\nStart balance   200.00\nEnd balance   170.00\nDate          Description               Debit    Credit    Balance\n";
    let december = "12 Dec        Alpha                     10.00              190.00\n29 Dec        Bravo                     10.00              180.00\n";
    let january = "02 Jan        Charlie                   10.00              170.00\n";
    let right = "verified 25-12-12 25-12-29 26-01-02";
    let days = |text: &str| days_of("bank GBP", text);
    let (found, _) = days(&format!("{head}2025\n{december}2026\n{january}"));
    assert_eq!(found, right, "years");
    let period = head.replace(
        "Statement date: 08 January 2026",
        "Statement period 20 Nov 2025 to 19 Jan 2026",
    );
    let (found, _) = days(&format!("{period}2025\n{december}2026\n{january}"));
    assert_eq!(found, right, "years below a period");
    let (found, _) = days(&format!(
        "{head}December 2025\n{december}January 2026\n{january}"
    ));
    assert_eq!(found, right, "months");
    // On each payment it is the second line of the date.
    let two = "28 Dec        Alpha                     10.00              190.00\n2025\n02 Jan        Bravo                     20.00              170.00\n2026\n";
    let (found, _) = days(&format!("{head}{two}"));
    assert_eq!(found, "verified 25-12-28 26-01-02", "dates over two lines");
}

#[test]
fn a_payment_after_the_end_of_the_statement_is_told() {
    let rows = "Opening balance   1000.00\nDate          Description               Debit    Credit    Balance\n01 Dec 2026   Alpha                     10.00              990.00\n29 Dec 2026   Bravo                     10.00              980.00\n";
    let said = "1 payment outside the time of this statement: \"2026-12-29 ";
    all_are(&[
        (
            "after the statement",
            "pdf",
            "bank USD",
            &format!("Statement date: 8 December 2026\n{rows}"),
            "unverified",
            said,
        ),
        (
            "after the period",
            "pdf",
            "bank USD",
            &format!("Statement period 1 December 2026 to 8 December 2026\n{rows}"),
            "unverified",
            said,
        ),
        (
            "in time",
            "pdf",
            "bank USD",
            &format!("Statement date: 31 December 2026\n{rows}"),
            "verified -10.00 -10.00 | ",
            "",
        ),
    ]);
}

#[test]
fn interest_without_a_date_is_of_the_last_day_or_told() {
    let card = |closing: &str, title: &str| {
        format!("{closing}\nPrevious balance   100.00\nPurchases   22.00\nNew balance   127.00\nDate          Description               Amount\nDec 11        Lilac Diner               $22.00\n{title}              Interest charge on purchases   $5.00\n")
    };
    let (days, notes) = days_of(
        "card USD",
        &card("Statement closing date 01/08/2026", "Interest charged\n"),
    );
    assert_eq!(days, "verified 25-12-11 26-01-08");
    assert!(
        notes.contains("got the last day of the statement"),
        "{notes}"
    );
    // Without that heading the file doesn't say it.
    let more = card("Statement closing date 01/08/2026", "").replace(
        "$22.00\n",
        "$12.00\nDec 12        Fern Shop                 $10.00\n",
    );
    let (days, notes) = days_of(
        "card USD",
        &more.replace("     Interest charge", "     Service"),
    );
    assert_eq!(days, "unverified 25-12-11 25-12-12 25-12-12");
    assert!(notes.contains("got the date of the line above"), "{notes}");
}

#[test]
fn days_are_printed_once_by_habit_or_told() {
    let file = |more: &str| {
        format!("Opening balance   100.00\nDate          Description               Debit    Credit    Balance\n1 Dec 2026    Alpha                     10.00              90.00\n              Bravo                     10.00              80.00\n{more}5 Dec 2026    Charlie                   10.00              60.00\n")
    };
    let above = "1 payment without a date got the date of the line above";
    all_are(&[
        ("once", "pdf", "bank USD", &file("").replace("60.00\n", "70.00\n"), "verified", above),
        ("twice", "pdf", "bank USD", &file("              Delta                     10.00              70.00\n"), "verified -10.00 -10.00 -10.00 -10.00 | ", ""),
        ("the day of the start balance", "pdf", "bank USD", "Date          Description               Debit    Credit    Balance\n1 Dec 2026    Start balance                                100.00\n              Alpha                     10.00              90.00\n5 Dec 2026    Bravo                     10.00              80.00\n", "verified -10.00 -10.00", above),
    ]);
    let found = told(
        "pdf",
        "bank USD",
        &file("              Delta                     10.00              70.00\n"),
        "{}",
    );
    assert!(!found.contains(above), "{found}");
}

#[test]
fn a_column_of_kinds_is_no_name() {
    let name = |text: &str| {
        let s = read(&csv(text), &Choices::default(), false, "USD").unwrap();
        s.rows
            .iter()
            .map(|r| r.description.clone())
            .collect::<Vec<_>>()
            .join(", ")
    };
    assert_eq!(name("Date,Transaction,Name,Memo,Amount\n2026-10-13,CREDIT,Payroll,Web,10.10\n2026-10-14,DEBIT,Granite Energy,Web,-2.33\n"), "Payroll, Granite Energy");
    assert_eq!(name("Date,Transaction,Details,Money In,Money Out,Balance\n13/11/2026,DEBIT,Dune Bakery,,12.00,88.00\n17/11/2026,CREDIT,Hessa K,900.00,,988.00\n"), "Dune Bakery, Hessa K");
    // It holds more than kinds.
    assert_eq!(name("Date,Transaction,Memo,Amount\n2026-10-13,CREDIT Payroll,Web,10.10\n2026-10-14,DEBIT,Web,-2.33\n"), "CREDIT Payroll, DEBIT");
}

#[test]
fn c_and_d_behind_each_amount_are_its_direction() {
    let file = |last: &str| {
        format!("Date          Description               Amount\n18 Oct 2026   Payment received          10,000.00   C\n22 Oct 2026   Sweets                    735.00   D\n25 Oct 2026   Kite Mobiles              2,500.00{last}\n")
    };
    for account in ["card INR", "bank INR"] {
        let found = told("pdf", account, &file("   D"), "{}");
        assert!(
            found.starts_with("unverified +10000.00 -735.00 -2500.00 | "),
            "{found}"
        );
    }
    // Without one on each amount it can be a part of the name.
    let found = told("pdf", "card INR", &file(""), "{}");
    assert!(!found.contains("+10000.00 -735.00"), "{found}");
}

#[test]
fn page_numbers_are_found_however_they_are_printed() {
    for text in [
        "Page1of3",
        "Page 1of 3",
        "Page 1 of3",
        "Page1/3",
        "Page No.1 of 3",
        "Page No:1 of 3",
        "Page:1 of 3",
        "1of3",
        "Page 1 out of 3",
        "Page 1 / Page 3",
        "P. 1/3",
        "Page No .: 1 | 3",
    ] {
        let found = page_number(text).map(|f| (f.0, f.1));
        assert_eq!(found, Some((1, Some(3))), "{text}");
    }
    // Not said to be a page: only the place tells.
    for text in [
        "Boiler 1 of 2",
        "Page Boy Hair 1/2",
        "Page 12.50",
        "3.1/2",
        "Offer 1of2",
    ] {
        assert!(page_number(text).is_none(), "{text}");
    }
    assert_eq!(page_number("1 of 2"), Some((1, Some(2), false)));
    assert_eq!(page_number("Page 3 of 2"), None);
    // At the edge of a page it is one, between the payments it isn't.
    let half = "Opening balance   1000.00\nDate          Description               Debit    Credit    Balance\n2026-12-01    Alpha                     10.00              990.00\n";
    let row = "2026-12-05    Bravo                     10.00              980.00\n";
    let missing = "Pages of this statement may be missing";
    all_are(&[
        (
            "at the edge",
            "pdf",
            "bank USD",
            &format!("{half}{row}1/2\n"),
            "unverified",
            missing,
        ),
        (
            "in a name",
            "pdf",
            "bank USD",
            &format!("{half}1/2\n{row}"),
            "verified -10.00 -10.00 | ",
            "",
        ),
        (
            "without a space",
            "pdf",
            "bank USD",
            &format!("{half}{row}Page1of2\n"),
            "unverified",
            missing,
        ),
    ]);
}

#[test]
fn a_file_that_begins_with_the_second_page_is_not_whole() {
    let page = |date: &str, balance: &str, more: &str| {
        format!("{more}Date          Description               Debit    Credit    Balance\n{date}    Alpha {date}          10.00              {balance}\n")
    };
    let missing = "Pages of this statement may be missing";
    let (one, two) = (
        page("2026-12-04", "990.00", ""),
        page("2026-12-05", "980.00", ""),
    );
    all_are(&[
        (
            "by its number",
            "pdf",
            "bank USD",
            &format!("Opening balance   1000.00\n{one}Page 2\n===\n{two}"),
            "unverified",
            missing,
        ),
        (
            "in words",
            "pdf",
            "bank USD",
            &format!("Opening balance   1000.00\nContinued from previous page\n{one}"),
            "unverified",
            missing,
        ),
    ]);
}

#[test]
fn a_balance_carried_over_is_the_end_only_of_the_whole_period() {
    let file = |period: &str, start: &str, end: &str| {
        format!("{period}Date          Description               Debit    Credit    Balance\n{start}                             1000.00\n04 Dec 2026   Alpha                     10.00              990.00\n12 Dec 2026   Bravo                     10.00              980.00\n{end}                             980.00\n")
    };
    let period = "Statement period 1 December 2026 to 31 December 2026\n";
    let (from, on) = (
        "              Brought forward",
        "              Carried forward",
    );
    let missing = "Pages of this statement may be missing";
    all_are(&[
        (
            "both",
            "pdf",
            "bank USD",
            &file(period, from, on),
            "verified -10.00 -10.00 | ",
            "",
        ),
        (
            "no period",
            "pdf",
            "bank USD",
            &file("", from, on),
            "unverified",
            missing,
        ),
        (
            "another word for the start",
            "pdf",
            "bank USD",
            &file(period, "              Opening balance", on),
            "unverified",
            missing,
        ),
        (
            "from the middle of the period",
            "pdf",
            "bank USD",
            &file(period, "04 Dec 2026   Brought forward", on),
            "unverified",
            missing,
        ),
        (
            "until the middle of the period",
            "pdf",
            "bank USD",
            &file(period, from, "12 Dec 2026   Carried forward"),
            "unverified",
            missing,
        ),
        (
            "from the first day to the last",
            "pdf",
            "bank USD",
            &file(
                period,
                "30 Nov 2026   Brought forward",
                "31 Dec 2026   Carried forward",
            ),
            "verified",
            "",
        ),
    ]);
}

#[test]
fn the_sums_of_a_file_that_does_not_add_up_are_named() {
    let file = "Opening balance   1000.00\nTotal withdrawals   55.00\nTotal deposits   0.00\nDate          Description               Amount\n2026-12-01    Alpha                     -10.00\n2026-12-02    Bravo                     -10.00\nClosing balance   945.00\n";
    let named = "The payments don't lead to these sums of the file: \"Total withdrawals 55.00\".";
    all_are(&[
        ("another sum", "pdf", "bank USD", file, "held", named),
        (
            "their sum",
            "pdf",
            "bank USD",
            &file.replace("55.00", "20.00"),
            "held -10.00 -10.00 | ",
            "",
        ),
    ]);
    assert!(!told("pdf", "bank USD", &file.replace("55.00", "20.00"), "{}").contains("don't lead"));
}

#[test]
fn a_summary_counts_only_if_it_leads_from_start_to_end() {
    let file = |interest: &str| {
        format!("Your previous balance   210.50\nPayments towards your account   120.00 CR\nYour card activity   20.00\nYour interest charges   {interest}\nYour new balance   112.62\nDate          Description               Money out    Money in\n20 Oct 2026   Payment by direct debit                120.00\n21 Oct 2026   Interiors                 30.00\n25 Oct 2026   Interiors                              10.00\n08 Nov 2026   Interest                  2.12\n")
    };
    all_are(&[
        (
            "it does",
            "pdf",
            "card GBP",
            &file("2.12"),
            "verified +120.00 -30.00 +10.00 -2.12 | ",
            "",
        ),
        (
            "it doesn't",
            "pdf",
            "card GBP",
            &file("7.12"),
            "unverified",
            "7.12",
        ),
    ]);
    let found = told("pdf", "card GBP", &file("2.12"), "{}");
    assert!(!found.contains("didn't read"), "{found}");
}

#[test]
fn names_over_two_lines_in_a_box_of_balances() {
    let file = "Previous      Payments and    Purchases and    Total\nBalance       Credits         Debits           Outstanding\n100.00        90.00           20.00            30.00\nDate          Description               Amount\n2026-12-01    Payment received          90.00 CR\n2026-12-02    Bravo                     8.00\n2026-12-03    Charlie                   12.00\n";
    all_are(&[
        (
            "they fit",
            "pdf",
            "card INR",
            file,
            "verified +90.00 -8.00 -12.00 | ",
            "",
        ),
        (
            "they don't",
            "pdf",
            "card INR",
            &file.replace("30.00\nDate", "35.00\nDate"),
            "held",
            "",
        ),
    ]);
}

#[test]
fn headings_are_known_by_their_words() {
    let title = |text: &str, is_card: bool| match heading(&drawn(text).lines[0], is_card) {
        Some(Some(Section::Money(way))) => way,
        _ => "none",
    };
    for (text, way) in [
        ("Customer Deposits", "in"),
        ("Deposits and Other Additions   There were 2 Deposits and Other Additions totaling $3.00.", "in"),
        ("Card Withdrawals", "out"),
        ("Online and Electronic Banking Deductions", "out"),
        ("Electronic Payments", "out"),
        ("Deposits and Withdrawals", "none"),
        ("Card payments", "none"),
        ("Deposits Hotel", "none"),
        ("Deposits   2", "none"),
    ] {
        assert_eq!(title(text, false), way, "{text}");
    }
}

#[test]
fn more_words_of_banks() {
    let days = |head: &str, rows: &str| days_of("bank USD", &format!("{head}\n{rows}"));
    // Two days: that of the sale counts.
    let (found, _) = days(
        "Sale Date     Post Date     Description               Amount",
        "2026-12-01    2026-12-03    Alpha                     -10.00\n",
    );
    assert_eq!(found, "unverified 26-12-01");
    let (found, _) = days("Date          Description               Debit     Ledger    Available", "2026-12-01    Alpha                     10.00     990.00    500.00\n2026-12-02    Bravo                     10.00     980.00    490.00\n");
    assert_eq!(
        found,
        "unverified 26-12-01 26-12-02".replace("unverified", "verified")
    );
    let ordinal = "Your account summary for 1st Oct 2026 to 31st Oct 2026\nBalance brought forward from 30th Sep 2026   100.00\nYour balance at close of business 31st Oct 2026   80.00\nDate          Description               Debit    Credit    Balance\n2nd Oct       Alpha                     10.00              90.00\n23rd Oct      Bravo                     10.00              80.00\n";
    assert_eq!(days_of("bank GBP", ordinal).0, "verified 26-10-02 26-10-23");
    all_are(&[
        ("added", "pdf", "bank USD", "Date          Description               Amount subtracted    Amount added    Balance\n2026-12-01    Alpha                     10.00                                90.00\n2026-12-02    Bravo                                          30.00           120.00\n", "verified -10.00 +30.00", ""),
        ("a star behind the day", "pdf", "card USD", "Previous balance   100.00\nPurchases   20.00\nNew balance   20.00\nDate          Description               Amount\n11/02/26*     Payment                   -$100.00\n11/13/26      Lantern                   $20.00\n", "verified +100.00 -20.00", ""),
        ("total with the balance", "pdf", "bank INR", "Date          Description               Debit    Credit    Balance\n21-11-2026    Opening balance                              500.00\n25-11-2026    Tea                       20.00              480.00\n27-11-2026    Salary                             45.00     525.00\n              Grand Total               20.00    45.00     525.00\n", "verified -20.00 +45.00 | ", ""),
        ("made on", "csv", "bank USD", &format!("{CSV}Generated On: 02-NOV-2026,Generated By: 700998.77,,,\n"), "verified -10.00 -10.00", ""),
        ("points in the same columns", "pdf", "card USD", "Previous balance   100.00\nPurchases   20.50\nNew balance   20.50\nDate          Description               Amount\n2026-12-01    Payment                   -100.00\n2026-12-01    Alpha                     20.50\nRewards activity\n2026-12-02    Points earned             1,250\n2026-12-03    Points redeemed           -500\n", "verified +100.00 -20.50", ""),
    ]);
}

#[test]
fn a_line_of_another_sheet_settles_nothing() {
    let mut table = csv("Balance as on 2026-03-08,,,200.00\nDate,Details,Amount,Balance\n2026-03-08,PLONK,-53.00,200.00\n,TOTAL ENERGIES,-50.00,\n,BRAVO,-50.00,\n2026-03-04,FEE,-10.00,353.00\nBalance from your last statement,,,363.00\n");
    let mut other = csv("2026-03-08,OTHER SHEET,-50.00,\n");
    other.lines[0].page = 2;
    table.lines.append(&mut other.lines);
    assert!(
        said(&table, "bank USD", "{}").starts_with("ask totalRows"),
        "{}",
        said(&table, "bank USD", "{}")
    );
}

#[test]
fn an_old_year_does_not_make_the_year_stand_first() {
    let rows = |note: &str| {
        format!("Date,Description,Amount\n13/12/26,Alpha,-1.00\n14/12/26,Bravo,-2.00\n{note}")
    };
    let ask = |note: &str| {
        let s = read(&csv(&rows(note)), &Choices::default(), false, "USD").unwrap();
        (s.asks, s.date_orders)
    };
    assert_eq!(
        ask("Member since 2013-05-01,,\n"),
        (vec!["dayFirst"], vec!["day", "year"])
    );
    assert_eq!(ask(""), (vec![], vec![]));
}

#[test]
fn only_orders_that_fit_are_offered() {
    let s = read(
        &csv("Date,Description,Amount\n13/03/26,Alpha,-1.00\n"),
        &Choices::default(),
        false,
        "USD",
    )
    .unwrap();
    assert_eq!(
        (s.asks, s.date_orders),
        (vec!["dayFirst"], vec!["day", "year"])
    );
}

#[test]
fn a_sum_as_large_as_one_payment_proves_nothing() {
    let file = |last: &str| {
        format!("Date          Description               Debit    Credit    Balance\n2026-12-01    Alpha                     10.00              990.00\n2026-12-02    Bravo                              30.00     1020.00\n{last}")
    };
    all_are(&[
        (
            "both columns",
            "pdf",
            "bank USD",
            &file("              Totals                    10.00    30.00\n"),
            "verified -10.00 +30.00 | ",
            "",
        ),
        // A payment like Alpha can be missing.
        (
            "one",
            "pdf",
            "bank USD",
            &file("Purchases   10.00\n"),
            "unverified",
            "\"Purchases 10.00\"",
        ),
    ]);
}

#[test]
fn an_amount_and_a_balance_are_no_second_line_of_a_name() {
    let file = "Date          Description               Amount\n2026-12-01    Alpha                     -10.00\n              Charlie 15.00    1005.00\n2026-12-02    Bravo                     -10.00\n              More\n";
    let found = told("pdf", "bank USD", file, "{}");
    assert!(found.contains("Charlie"), "{found}");
}

#[test]
fn what_is_pending_above_the_table_is_counted() {
    let file =
        format!("Opening balance   1000.00\nPending transactions\n5 Dec Foxtrot 12.00\n{TABLE}");
    let s = read(&drawn(&file), &Choices::default(), false, "USD").unwrap();
    assert_eq!((s.check().status, s.pending), ("verified", 1));
}

#[test]
fn the_answer_that_the_name_shows_is_suggested() {
    let suggested = |name: &str| {
        let text =
            format!("Date,Description,Amount\n2026-12-13,{name},9.00\n2026-12-14,Bravo,2.00\n");
        let s = read(&csv(&text), &Choices::default(), true, "USD").unwrap();
        assert_eq!(s.asks, ["unsignedIs"]);
        s.used.unsigned_is
    };
    assert_eq!(
        suggested("PAYMENT RECEIVED THANK YOU").as_deref(),
        Some("in")
    );
    assert_eq!(suggested("Purchase at Alpha").as_deref(), Some("out"));
    assert_eq!(suggested("Alpha"), None);
}

#[test]
fn a_short_date_around_the_payments_is_no_year() {
    let file = |around: &str| {
        format!("Created {around},,\nDate,Description,Amount\n26-03-02,Alpha,-1.00\n26-03-03,Bravo,-2.00\n")
    };
    all_are(&[
        (
            "short",
            "csv",
            "bank USD",
            &file("26-03-03"),
            "ask dayFirst",
            "",
        ),
        (
            "long",
            "csv",
            "bank USD",
            &file("2026-03-04"),
            "unverified",
            "",
        ),
    ]);
}

#[test]
fn directions_that_depend_on_the_order_of_a_day_are_asked() {
    // From above +10 -10 -10, from below -10 +10 +10.
    let rows = "2026-12-01,Alpha,10.00,110.00\n2026-12-01,Bravo,10.00,100.00\n2026-12-01,Charlie,10.00,90.00\n";
    let file = format!("Opening balance,100.00,,\nDate,Description,Amount,Balance\n{rows}");
    all_are(&[
        ("one day", "csv", "bank USD", &file, "ask unsignedIs", ""),
        (
            "three days",
            "csv",
            "bank USD",
            &file
                .replace("01,Bravo", "02,Bravo")
                .replace("01,Charlie", "03,Charlie"),
            "verified +10.00 -10.00 -10.00",
            "",
        ),
    ]);
}

#[test]
fn a_guessed_second_line_of_a_name_is_told() {
    let row = |day: u8, name: &str, balance: &str| {
        format!("2026-12-0{day}    {name:<42}10.00     {balance}\n")
    };
    let more = |text: &str| format!("              {text}\n");
    let file = format!(
        "Date          Description                                 Debit     Balance\n{}{}{}{}{}",
        row(1, "Alpha the first of all green grocers in", "990.00"),
        more("Northumberland"),
        row(2, "Bravo the second of all the bookshops in", "980.00"),
        more("Southhampton"),
        row(3, "Charlie", "970.00"),
    );
    let found = told("pdf", "bank USD", &file, "{}");
    assert!(
        found.starts_with("verified") && found.contains(INCOMPLETE_NAMES),
        "{found}"
    );
}

#[test]
fn a_total_with_a_balance_of_its_own_is_a_payment() {
    // Bravo should be 10.00: with 20.00 the balances fit without the payment above it.
    let file = "Date,Description,Amount,Balance\n2026-12-01,Alpha,-10.00,90.00\n,TOTAL ENERGIES,-10.00,80.00\n2026-12-02,Bravo,-20.00,70.00\n2026-12-03,Charlie,-5.00,65.00\n";
    let found = told("csv", "bank USD", file, "{}");
    assert!(found.starts_with("ask totalRows"), "{found}");
}

#[test]
fn another_date_in_the_line_contradicts_the_day_above() {
    let file = "Opening balance   100.00\nDate          Value Date    Description               Amount\n03 Jun 2026   03 Jun 2026   Alpha                     -10.00\n              02 Jun 2026   Bravo                     -10.00\n              02 Jun 2026   Charlie                   -10.00\n04 Jun 2026                 Delta                     -10.00\nClosing balance   60.00\n";
    let found = told("pdf", "bank USD", file, "{}");
    assert!(
        found.contains("2 payments without a date got the date of the line above"),
        "{found}"
    );
    // Bravo has none at all, where the others have one.
    let file = "Date          Value Date    Description               Debit    Credit    Balance\n05 Sep 2026   05 Sep 2026   Alpha                     10.00              90.00\n                            Bravo                     10.00              80.00\n              09 Sep 2026   Bravo two                 10.00              70.00\n11 Sep 2026   11 Sep 2026   Charlie                   10.00              60.00\n13 Sep 2026   13 Sep 2026   Delta                     10.00              50.00\n              13 Sep 2026   Echo                      10.00              40.00\n              13 Sep 2026   Foxtrot                   10.00              30.00\n";
    let found = told("pdf", "bank USD", file, "{}");
    assert!(
        found.contains("line above: \"Bravo 10.00 80.00\", \"09 Sep"),
        "{found}"
    );
}

#[test]
fn sums_without_a_day_are_no_habit() {
    let file = "Previous balance   0.00\nNew balance   40.00\nDate          Description               Amount\n2026-12-01    Alpha                     $10.00\n              Bravo                     $10.00\n2026-12-03    Charlie                   $20.00\n              Total purchases           $40.00\n              Total for A Miller        $40.00\n              Total                     $40.00\n";
    let found = told("pdf", "card USD", file, r#"{"unsignedIs":"out"}"#);
    assert!(
        found.starts_with("verified -10.00 -10.00 -20.00") && found.contains("line above: \"Bravo"),
        "{found}"
    );
}

#[test]
fn a_payment_below_the_table_is_told_wherever_its_date_stands() {
    let file = "Balance as on 2026-10-09   70.00\nDebit         Date          Details\n20.00         2026-10-05    Alpha\n4.15          2026-10-09    CASHBACK 1%\n5.85          2026-10-09    Bravo\nOpening balance   100.00\n";
    let found = told("pdf", "bank USD", file, "{}");
    assert!(found.starts_with("verified"), "{found}");
    let found = told(
        "pdf",
        "bank USD",
        &format!("{file}4.15 2026-10-09 CASHBACK 1%\n"),
        "{}",
    );
    assert!(found.contains("didn't read 1 line"), "{found}");
    // Told, even if "6.01 08" is taken for its date.
    let file = "Old balance   55.37\nBalance at the end of the period   -669.92\nWithdrawals   Date of posting   Credit Amount   Description\n              14 Jun 2026       69.26           Alpha\n1.64          10 Jun 2026                       Bravo\n1.64          10 Jun 2026                       Charlie\n6.01          08 Jun 2026                       Delta\n785.26        08 Jun 2026                       Echo\nPlease look at this statement and tell us within 30 days\n6.01 08 Jun 2026 Delta\n";
    let found = told("pdf", "bank USD", file, "{}");
    assert!(found.contains("left out: Jun 2026 Delta"), "{found}");
}

#[test]
fn a_day_from_above_is_told_also_after_an_answer() {
    let file = "Opening balance,596.12\nAmount,Description,Date\n59.80 CR,Alpha,01/14/2026\n59.80 CR,Bravo,01/14/2026\n2.01 DR,Charlie,\nClosing balance,713.71\n";
    let found = told("csv", "bank USD", file, r#"{"totalRows":"import"}"#);
    assert!(
        found.starts_with("verified +59.80 +59.80 -2.01")
            && found.contains("got the date of the line above"),
        "{found}"
    );
}

#[test]
fn a_payment_as_large_as_the_only_fee_is_told_below_the_balances() {
    let file = "\
Opening balance   100.00
WITHDRAWALS
Date          Description               Amount
2026-12-01    Alpha                     -10.00
2026-12-02    Bravo                     -20.00
FEES
Date          Description               Amount
2026-12-04    Monthly service fee       -12.00
Closing balance   58.00
DAILY BALANCES
2026-12-01                              90.00
2026-12-04                              58.00
";
    let found = told("pdf", "bank USD", file, "{}");
    assert!(
        found.starts_with("verified") && found.ends_with("| "),
        "{found}"
    );
    for (line, name) in [
        ("2026-12-04    Hotel                     12.00\n", "Hotel"),
        ("2026-12-04 Hotel 12.00\n", "Hotel"),
    ] {
        let found = told("pdf", "bank USD", &format!("{file}{line}"), "{}");
        assert!(found.contains(name), "{found}");
    }
}

#[test]
fn the_name_of_the_shop_is_better_than_its_kind_or_a_remark() {
    let card = "Previous balance   100.00\nTotal amount due   470.00\nDATE          TRANSACTION DETAILS       MERCHANT CATEGORY     AMOUNT (Rs.)\n2026-11-02    SWIGGY BANGALORE          RESTAURANTS           450.00 Dr\n2026-11-04    BIG BAZAAR                DEPT STORES           20.00 Dr\n2026-11-06    PAYMENT RECEIVED                                100.00 Cr\n";
    let found = |kind: &str, account: &str, text: &str| {
        let table = match kind {
            "pdf" => drawn(text),
            _ => csv(text),
        };
        let (is_card, currency) = account.split_once(' ').unwrap();
        let s = read(&table, &Choices::default(), is_card == "card", currency).unwrap();
        let names = s.rows.iter().map(|r| r.description.clone());
        names.collect::<Vec<_>>().join(", ")
    };
    assert_eq!(
        found("pdf", "card INR", card),
        "SWIGGY BANGALORE, BIG BAZAAR, PAYMENT RECEIVED"
    );
    for (a, b) in [
        ("Transaction Details", "Remarks"),
        ("Remarks", "Transaction Details"),
        ("Details", "Memo"),
        ("Description", "Details"),
        ("Details", "Merchant Category"),
    ] {
        let (first, second) = match a {
            "Remarks" => ("thanks", "Alpha"),
            _ => ("Alpha", "thanks"),
        };
        let file = format!("Date,{a},{b},Debit,Credit,Balance\n2026-12-01,{first},{second},10.00,,90.00\n2026-12-02,{first},{second},10.00,,80.00\n");
        assert_eq!(found("csv", "bank USD", &file), "Alpha, Alpha", "{a}, {b}");
    }
}

#[test]
fn a_box_about_rewards_has_no_balance_of_the_account() {
    let file = "Previous balance   100.00\nTotal amount due   120.00\nDate          Description               Amount\n2026-12-01    Alpha                     70.00 D\n2026-12-02    Bravo                     50.00 D\n2026-12-03    Payment received          100.00 C\n";
    for title in [
        "REWARD SUMMARY",
        "Cashback Summary",
        "Miles Summary",
        "Membership Rewards Points",
        "Reward Points Summary",
    ] {
        let more = format!("{file}\n{title}\nPrevious Balance     Earned     Redeemed     Closing Balance\n1200                 310        0            1510\n");
        let found = told("pdf", "card USD", &more, "{}");
        assert!(found.starts_with("verified"), "{title}: {found}");
    }
    // The name of a card is no such title.
    let card = "Rewards Card\nPrevious balance   100.00\nTotal amount due   130.00\nDate          Description               Amount\n2026-12-01    Alpha                     70.00 D\n2026-12-02    Bravo                     50.00 D\n2026-12-03    Payment received          100.00 C\n";
    let found = told("pdf", "card USD", card, "{}");
    assert!(found.contains("Total amount due 130.00"), "{found}");
}

#[test]
fn a_quiet_month_is_read_whatever_stands_below_it() {
    let file = "Date          Payment type and details            Paid out    Paid in    Balance\n01 Nov 26          BALANCE BROUGHT FORWARD                                   500.00\n06 Nov 26     DD   VODAFONE LTD                      12.00                  488.00\n24 Nov 26     CR   M OYELARAN DINNER                             40.00      528.00\n                   Ref: 50007\n30 Nov 26          BALANCE CARRIED FORWARD                                  528.00\n\n                      Credit Interest Rates\n                                 balance     AER\n                                 variable    0.00 %\n                      Your branch\n                      12 High Street\n                      Leeds\n                      Information about the scheme\n";
    let file = format!("1 November to 30 November 2026\n{file}");
    let found = told("pdf", "bank GBP", &file, "{}");
    assert!(found.contains("-12.00 +40.00"), "{found}");
}

#[test]
fn a_period_is_found_without_spaces_and_by_its_first_and_last_day() {
    for period in [
        "Statement Period: Dec 12 2025-Jan 11 2026",
        "OPEN TO CLOSE DATE: 12/12/2025 - 01/11/2026",
    ] {
        let file = format!("{period}\nOpening balance   100.00\nDate          Description               Amount\n12/28         Alpha                     -10.00\n01/05         Bravo                     -10.00\nClosing balance   80.00\n");
        let days = days_of("bank USD", &file);
        assert!(days.0 == "verified 25-12-28 26-01-05", "{period}: {days:?}");
    }
}

#[test]
fn a_currency_glued_to_every_amount_is_not_taken_for_a_digit() {
    let text = "Opening balance,R.O.100.000\nDate,Description,Amount,Balance\n\
                2026-05-05,Alpha,-R.O.20.000,R.O.80.000\n2026-05-06,Bravo,R.O.5.500,R.O.85.500\n\
                Closing balance,R.O.85.500\n";
    let found = told("csv", "bank OMR", text, "{}");
    assert!(found.starts_with("verified -200.00 +55.00"), "{found}");
}
