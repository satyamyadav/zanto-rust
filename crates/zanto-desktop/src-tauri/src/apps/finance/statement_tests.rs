//! Made-up statements only: no real bank, name or number.

use super::*;
use crate::apps::finance::cpu_time::CpuTime;
use zanto_core::tools::docs::parse_table::read_table;

include!("../../../../../zanto-core/src/tools/docs/testdata/make_pdf.rs");

type Got = (String, String, i64, Option<&'static str>);

pub(super) fn csv(text: &str) -> Table {
    read_table("s.csv", text.as_bytes(), None).unwrap()
}

pub(super) fn pdf(pages: &[Vec<(f64, f64, &str)>]) -> Table {
    read_table("s.pdf", &make_pdf(pages), None).unwrap()
}

fn read_bank(table: &Table) -> Statement {
    read(table, &Choices::default(), false, "USD").unwrap()
}

fn read_card(table: &Table) -> Statement {
    read(table, &Choices::default(), true, "USD").unwrap()
}

fn status(s: &Statement) -> Check {
    assert_eq!(s.asks, Vec::<&str>::new());
    s.check()
}

fn rows(s: &Statement) -> Vec<Got> {
    s.rows
        .iter()
        .map(|r| (r.date.clone(), r.description.clone(), r.amount, r.direction))
        .collect()
}

fn row(date: &str, description: &str, amount: i64, direction: &'static str) -> Got {
    (date.into(), description.into(), amount, Some(direction))
}

fn december() -> Vec<Got> {
    vec![
        row("2026-12-01", "Salary", 4_300_000, "in"),
        row(
            "2026-12-03",
            "Car EMI auto loan REF 99812 instalment",
            321_300,
            "out",
        ),
        row("2026-12-04", "Coffee", 450, "out"),
        row("2026-12-04", "Coffee", 450, "out"),
        row("2026-12-05", "Transfer in", 500_000, "in"),
    ]
}

const DECEMBER_CSV: &str = "\
My Test Bank,,,,
Statement period 01/12/2026 to 31/12/2026,,,,
Opening balance,\"45,000.00\",,,
,,,,
Date,Description,Debit,Credit,Balance
01/12/2026,Salary,,\"43,000.00\",\"88,000.00\"
03/12/2026,Car EMI auto loan,\"3,213.00\",,\"84,787.00\"
,REF 99812 instalment,,,
04/12/2026,Coffee,4.50,,\"84,782.50\"
04/12/2026,Coffee,4.50,,\"84,778.00\"
05/12/2026,Transfer in,,\"5,000.00\",\"89,778.00\"
,Total,\"3,222.00\",\"48,000.00\",
";

/// The same statement over two pages, with wrapped text around its row, blank repeated
/// dates, a repeated header under a bank name, and page numbers.
fn december_pdf() -> Table {
    let header = |y| {
        vec![
            (40.0, y, "Date"),
            (120.0, y, "Description"),
            (360.0, y, ">Debit"),
            (450.0, y, ">Credit"),
            (550.0, y, ">Balance"),
        ]
    };
    let mut one = vec![
        (40.0, 40.0, "My Test Bank"),
        (40.0, 60.0, "Statement period 01/12/2026 - 31/12/2026"),
        (40.0, 75.0, "Opening balance: USD 45,000.00"),
    ];
    one.extend(header(100.0));
    one.extend([
        (40.0, 120.0, "01/12/2026"),
        (120.0, 120.0, "Salary"),
        (450.0, 120.0, ">43,000.00"),
        (550.0, 120.0, ">88,000.00"),
        (120.0, 140.0, "Car EMI auto loan"),
        (40.0, 146.0, "03/12/2026"),
        (360.0, 146.0, ">3,213.00"),
        (550.0, 146.0, ">84,787.00"),
        (120.0, 152.0, "REF 99812 instalment"),
        (280.0, 780.0, "Page 1 of 2"),
    ]);
    let mut two = vec![(40.0, 40.0, "My Test Bank"), (40.0, 55.0, "Account 1234")];
    two.extend(header(80.0));
    two.extend([
        (40.0, 100.0, "04/12/2026"),
        (120.0, 100.0, "Coffee"),
        (360.0, 100.0, ">4.50"),
        (550.0, 100.0, ">84,782.50"),
        (120.0, 120.0, "Coffee"),
        (360.0, 120.0, ">4.50"),
        (550.0, 120.0, ">84,778.00"),
        (40.0, 140.0, "05/12/2026"),
        (120.0, 140.0, "Transfer in"),
        (450.0, 140.0, ">5,000.00"),
        (550.0, 140.0, ">89,778.00"),
        (40.0, 170.0, "Closing balance"),
        (550.0, 170.0, ">89,778.00"),
        (280.0, 780.0, "Page 2 of 2"),
    ]);
    pdf(&[one, two])
}

#[test]
fn pdf_csv_and_excel_give_the_same_rows() {
    let excel = read_table("s.xlsx", include_bytes!("testdata/statement.xlsx"), None).unwrap();
    for (name, table) in [
        ("csv", csv(DECEMBER_CSV)),
        ("pdf", december_pdf()),
        ("excel", excel),
    ] {
        let s = read_bank(&table);
        assert_eq!(rows(&s), december(), "{name}");
        assert_eq!(s.opening, Some(4_500_000), "{name}");
        assert_eq!(
            s.period,
            Some(("2026-12-01".into(), "2026-12-31".into())),
            "{name}"
        );
        let c = status(&s);
        assert_eq!(
            (c.status, c.end),
            ("verified", Some(8_977_800)),
            "{name}: {c:?}"
        );
    }
}

#[test]
fn changing_any_single_amount_is_caught() {
    for (table, card) in [
        (csv(DECEMBER_CSV), false),
        (december_pdf(), false),
        (csv(CARD_CSV), true),
    ] {
        let s = if card {
            read_card(&table)
        } else {
            read_bank(&table)
        };
        assert_eq!(status(&s).status, "verified");
        for i in 0..s.rows.len() {
            for change in [1, -1, 900] {
                let mut rows = s.rows.clone();
                rows[i].amount += change;
                let c = check_rows(s.opening, s.closing, &rows);
                assert_eq!(
                    (c.status, c.row.unwrap_or(i)),
                    ("held", i),
                    "row {i} by {change}"
                );
            }
            let mut rows = s.rows.clone();
            rows[i].direction = if rows[i].direction == Some("in") {
                Some("out")
            } else {
                Some("in")
            };
            assert_eq!(
                check_rows(s.opening, s.closing, &rows).status,
                "held",
                "row {i} turned around"
            );
            // Without a closing balance, nothing shows that the last row is missing.
            if i == s.rows.len() - 1 && s.closing.is_none() {
                continue;
            }
            let mut rows = s.rows.clone();
            rows.remove(i);
            assert_eq!(
                check_rows(s.opening, s.closing, &rows).status,
                "held",
                "row {i} missing"
            );
        }
    }
}

/// Money owed: a purchase raises it; a payment or refund lowers it.
const CARD_CSV: &str = "\
Previous balance,\"1,200.00\"
Date,Details,Amount
02 Dec 2026,Bookshop,80.00
05 Dec 2026,Payment received - thank you,\"1,200.00 CR\"
09 Dec 2026,Bookshop refund,30.00 CR
New balance,50.00
";

#[test]
fn a_card_statement_counts_money_owed() {
    let s = read_card(&csv(CARD_CSV));
    assert_eq!(
        rows(&s),
        [
            row("2026-12-02", "Bookshop", 8_000, "out"),
            row("2026-12-05", "Payment received - thank you", 120_000, "in"),
            row("2026-12-09", "Bookshop refund", 3_000, "in"),
        ]
    );
    assert_eq!((s.opening, s.closing), (Some(-120_000), Some(-5_000)));
    assert_eq!(status(&s).status, "verified");
}

#[test]
fn the_minus_sign_on_a_card_is_settled_by_the_balances_or_the_user() {
    let minus_is_payment = "Previous balance,100.00\nDate,Details,Amount\n02 Dec 2026,Shop,80.00\n05 Dec 2026,Payment,-100.00\nNew balance,80.00\n";
    // Turned round it adds up as well: a card in credit. Its other words settle it.
    assert_eq!(read_card(&csv(minus_is_payment)).asks, ["unsignedIs"]);
    let s = read_card(&csv(&format!("Credit limit,500.00\n{minus_is_payment}")));
    assert_eq!(
        (s.used.unsigned_is.as_deref(), status(&s).status),
        (Some("out"), "verified")
    );

    // Here purchases are negative, and so is the balance.
    let minus_is_purchase = "Date,Details,Amount,Balance\n02 Dec 2026,Shop,-80.00,-180.00\n05 Dec 2026,Payment,100.00,-80.00\n";
    assert_eq!(read_card(&csv(minus_is_purchase)).asks, ["unsignedIs"]);
    let choices = Choices {
        unsigned_is: Some("in".into()),
        ..Default::default()
    };
    let s = read(&csv(minus_is_purchase), &choices, true, "USD").unwrap();
    assert_eq!(rows(&s)[0], row("2026-12-02", "Shop", 8_000, "out"));
    assert_eq!(
        (status(&s).status, status(&s).end),
        ("verified", Some(-8_000))
    );

    let no_balance =
        csv("Date,Details,Amount\n02 Dec 2026,Shop,-80.00\n05 Dec 2026,Payment,100.00\n");
    assert_eq!(read_card(&no_balance).asks, ["unsignedIs"]);
    let s = read(&no_balance, &choices, true, "USD").unwrap();
    assert_eq!(rows(&s)[0], row("2026-12-02", "Shop", 8_000, "out"));
    assert_eq!(status(&s).status, "unverified");
}

#[test]
fn one_amount_column_with_signs_marks_or_balances() {
    let signed = "Date,Description,Amount\n2026-12-01,Pay,100\n2026-12-02,Tea,-5.25\n";
    let words = "Date,Description,Amount,Dr/Cr\n2026-12-01,Pay,100,Cr\n2026-12-02,Tea,5.25,Dr\n";
    let glued = "Date,Description,Amount\n2026-12-01,Pay,100 CR\n2026-12-02,Tea,5.25 DR\n";
    let one_mark = "Date,Description,Amount\n2026-12-01,Pay,100 CR\n2026-12-02,Tea,5.25\n";
    let balances = "Opening balance,10.00\nDate,Description,Amount,Balance\n2026-12-01,Pay,100,110.00\n2026-12-02,Tea,5.25,104.75\n";
    for text in [signed, words, glued, one_mark, balances] {
        let s = read_bank(&csv(text));
        assert_eq!(
            rows(&s),
            [
                row("2026-12-01", "Pay", 10_000, "in"),
                row("2026-12-02", "Tea", 525, "out")
            ],
            "{text}"
        );
    }
    let nothing = csv("Date,Description,Amount\n2026-12-01,Pay,100\n2026-12-02,Tea,5.25\n");
    assert_eq!(read_bank(&nothing).asks, ["unsignedIs"]);

    // The first direction can't be known without an opening balance, and isn't guessed.
    let s = read_bank(&csv(
        "Date,Description,Amount,Balance\n2026-12-01,Pay,100,110.00\n2026-12-02,Tea,5.25,104.75\n",
    ));
    assert_eq!(
        (s.rows[0].direction, s.rows[1].direction),
        (None, Some("out"))
    );
    assert_eq!((status(&s).status, status(&s).row), ("held", Some(0)));
}

#[test]
fn newest_first_files_are_turned_around() {
    let s = read_bank(&csv("Date,Description,Debit,Credit,Balance\n05/12/2026,C,1.00,,8.00\n04/12/2026,B,1.00,,9.00\n13/11/2026,A,,10.00,10.00\n"));
    assert_eq!(
        rows(&s).iter().map(|r| r.1.as_str()).collect::<Vec<_>>(),
        ["A", "B", "C"]
    );
    assert_eq!(status(&s).status, "verified");
    // All on one day: only the balances can tell.
    let s = read_bank(&csv("Date,Description,Debit,Credit,Balance\n13/12/2026,B,1.00,,9.00\n13/12/2026,A,,10.00,10.00\n"));
    assert_eq!(
        (s.rows[0].description.as_str(), status(&s).status),
        ("A", "verified")
    );
}

#[test]
fn unclear_dates_ask_and_the_period_settles_them() {
    let table = "Date,Description,Amount\n01/12/2026,Tea,-5.25\n02/12/2026,Tea,-5.25\n";
    assert_eq!(read_bank(&csv(table)).asks, ["dayFirst"]);
    for (day_first, date) in [(true, "2026-12-01"), (false, "2026-01-12")] {
        let choices = Choices {
            day_first: Some(day_first),
            ..Default::default()
        };
        assert_eq!(
            read(&csv(table), &choices, false, "USD").unwrap().rows[0].date,
            date
        );
    }
    let s = read_bank(&csv(&format!("From 01/12/2026 to 31/12/2026\n{table}")));
    assert_eq!(s.rows[0].date, "2026-12-01");
    let mixed = read(
        &csv("Date,Description,Amount\n13/12/2026,Tea,-5\n12/13/2026,Tea,-5\n"),
        &Choices::default(),
        false,
        "USD",
    );
    assert_eq!(mixed.unwrap_err().code, "mixed_dates");
}

#[test]
fn dates_without_a_year() {
    let table = "Date,Description,Amount\n28 DEC,Tea,-5\n03 JAN,Tea,-5\n";
    let days = |s: &Statement| s.rows.iter().map(|r| r.date.clone()).collect::<Vec<_>>();
    let s = read_bank(&csv(&format!(
        "Statement period: 15 Dec 2026 - 14 Jan 2027\n{table}"
    )));
    assert_eq!(days(&s), ["2026-12-28", "2027-01-03"]);
    assert_eq!(read_bank(&csv(table)).asks, ["year"]);
    let choices = Choices {
        year: Some(2027),
        ..Default::default()
    };
    assert_eq!(
        days(&read(&csv(table), &choices, false, "USD").unwrap()),
        ["2026-12-28", "2027-01-03"]
    );
}

#[test]
fn number_styles() {
    let s = read_bank(&csv("Date;Text;Description;Debit;Credit;Balance\n13.12.2026;;Miete;1.200,50;;3.799,50\n14.12.2026;;Lohn;;2.000,00;5.799,50\n"));
    assert_eq!((s.rows[0].amount, status(&s).status), (120_050, "verified"));
    let s = read_bank(&csv("Date,Narration,Withdrawal Amt.,Deposit Amt.,Closing Balance\n13/12/2026,UPI,\"12,34,567.00\",,\"1,00,000.00\"\n14/12/2026,Pay,,\"1,00,000.00\",\"2,00,000.00\"\n"));
    assert_eq!(
        (s.rows[0].amount, status(&s).status),
        (123_456_700, "verified")
    );

    // Dinar have three decimals: 1.234 is one dinar. Only 1,234 can be two things.
    let dinar = csv("Date,Description,Amount\n13/12/2026,Tea,-1.234\n");
    assert_eq!(
        read(&dinar, &Choices::default(), false, "KWD")
            .unwrap()
            .rows[0]
            .amount,
        1_234
    );
    let dinar =
        csv("Date,Description,Amount\n13/12/2026,Tea,\"-1,234\"\n14/12/2026,Rent,\"-640,000\"\n");
    let s = read(&dinar, &Choices::default(), false, "KWD").unwrap();
    assert_eq!(
        (s.asks, s.unclear_amount.as_deref()),
        (vec!["decimal"], Some("-640,000"))
    );
    let choices = Choices {
        decimal: Some(','),
        ..Default::default()
    };
    assert_eq!(
        read(&dinar, &choices, false, "KWD").unwrap().rows[0].amount,
        1_234
    );
}

#[test]
fn a_pdf_without_a_known_header_is_refused() {
    let page = vec![
        (40.0, 100.0, "13/12/2026"),
        (120.0, 100.0, "Tea"),
        (360.0, 100.0, ">5.25"),
        (550.0, 100.0, ">94.75"),
        (40.0, 120.0, "14/12/2026"),
        (120.0, 120.0, "Pay"),
        (450.0, 120.0, ">1,000.00"),
        (550.0, 120.0, ">1,094.75"),
    ];
    // Three columns: no line has all four amounts apart from each other.
    let table = pdf(&[page]);
    let refused = said(&table, "bank USD", "{}");
    assert_eq!(
        refused,
        "unknown_layout: zanto can't read this bank's file yet. Try the CSV or Excel file."
    );
    // An answer from before still works.
    let columns = [
        (Date, 0),
        (Description, 1),
        (Debit, 2),
        (Credit, 3),
        (Balance, 4),
    ]
    .into();
    let s = read(
        &table,
        &Choices {
            columns,
            ..Default::default()
        },
        false,
        "USD",
    )
    .unwrap();
    assert_eq!(
        rows(&s),
        [
            row("2026-12-13", "Tea", 525, "out"),
            row("2026-12-14", "Pay", 100_000, "in")
        ]
    );
    assert_eq!(status(&s).status, "verified");
}

#[test]
fn rows_that_cannot_be_read_refuse_the_file() {
    let refused = |text: &str| read(&csv(text), &Choices::default(), false, "USD").unwrap_err();
    for bad in [
        "14/12/2026,Tea,abc",
        "someday,Tea,-5",
        "14/12/2026,Tea,",
        "14/12/2026,Tea,-5.2555",
    ] {
        let p = refused(&format!(
            "Date,Description,Amount\n13/12/2026,Tea,-5\n{bad}\n"
        ));
        assert_eq!(p.code, "unreadable_rows", "{bad}");
        assert!(p.text.contains("line 3"), "{}", p.text);
    }
    assert_eq!(
        refused("Date,Description,Amount\n13/12/2026,Opening balance,\n").code,
        "no_rows"
    );
    assert_eq!(refused("hello\nworld\n").code, "no_table");
    let many = format!(
        "Date,Description,Amount\n{}",
        "13/12/2026,Tea,-5\n".repeat(MAX_ROWS + 1)
    );
    assert_eq!(refused(&many).code, "too_many_rows");
}

#[test]
fn a_summary_box_is_not_the_header() {
    let card = "Statement date,Credit limit,Minimum amount\n31/12/2026,\"5,000.00\",50.00\nDate,Description,Amount\n13/12/2026,Tea,-5\n";
    let s = read_bank(&csv(card));
    assert_eq!((s.asks, s.looks_like), (vec!["accountType"], Some("card")));
    let s = answered(card, r#"{"statementIs":"bank"}"#);
    assert_eq!(rows(&s), [row("2026-12-13", "Tea", 500, "out")]);
    // Labels with the amounts below them.
    let s = read_bank(&csv("Opening balance,Total debits,Closing balance\n100.00,5.00,95.00\nDate,Description,Amount\n13/12/2026,Tea,-5\n"));
    assert_eq!(
        (s.opening, s.closing, status(&s).status),
        (Some(10_000), Some(9_500), "verified")
    );
}

#[test]
fn balances_carried_between_pages_are_not_transactions() {
    let s = read_bank(&csv("Date,Description,Debit,Credit,Balance\n,Balance brought forward,,,10.00\n13/12/2026,Tea,1.00,,9.00\n,Balance carried forward,,,9.00\n,Balance brought forward,,,9.00\n14/12/2026,Tea,1.00,,8.00\n"));
    assert_eq!((s.rows.len(), s.opening, s.closing), (2, Some(1_000), None));
    assert_eq!(status(&s).status, "verified");
}

#[test]
fn what_the_check_can_and_cannot_say() {
    // No balances at all.
    assert_eq!(check(None, None, &[(Some(5), None)]).status, "unverified");
    // One printed balance only gives the opening balance; nothing is compared.
    let c = check(None, None, &[(Some(5), Some(15))]);
    assert_eq!(
        (c.status, c.opening, c.opening_confirmed),
        ("unverified", Some(10), false)
    );
    // The last row has no balance, so it isn't covered.
    assert_eq!(
        check(Some(10), None, &[(Some(5), Some(15)), (Some(1), None)]).status,
        "unverified"
    );
    assert_eq!(
        check(Some(10), Some(16), &[(Some(5), Some(15)), (Some(1), None)]).status,
        "verified"
    );
    let c = check(Some(10), Some(17), &[(Some(5), Some(15)), (Some(1), None)]);
    assert_eq!(
        (c.status, c.row, c.expected, c.printed),
        ("held", None, Some(16), Some(17))
    );
    // Balances on some rows only.
    let c = check(Some(10), None, &[(Some(5), None), (Some(1), Some(17))]);
    assert_eq!(
        (c.status, c.row, c.expected, c.printed),
        ("held", Some(1), Some(16), Some(17))
    );
}
#[test]
fn a_cr_printed_below_its_amount_is_not_lost() {
    let page = |mark: &'static str| {
        vec![
            (40.0, 100.0, "Date"),
            (120.0, 100.0, "Description"),
            (450.0, 100.0, ">Amount"),
            (40.0, 120.0, "13/12/2026"),
            (120.0, 120.0, "Refund"),
            (450.0, 120.0, ">5.25"),
            (450.0, 132.0, mark),
        ]
    };
    let s = read_card(&pdf(&[page(">CR")]));
    assert_eq!(rows(&s), [row("2026-12-13", "Refund", 525, "in")]);
    // Without it nothing says that this is a purchase.
    assert_eq!(read_card(&pdf(&[page(">shop")])).asks, ["unsignedIs"]);
}

#[test]
fn headers_over_two_lines_and_centred_headers() {
    let stacked = vec![
        (40.0, 100.0, "Txn"),
        (110.0, 100.0, "Value"),
        (360.0, 100.0, ">Withdrawal"),
        (450.0, 100.0, ">Deposit"),
        (550.0, 100.0, ">Closing"),
        (180.0, 106.0, "Narration"),
        (40.0, 112.0, "Date"),
        (110.0, 112.0, "Date"),
        (360.0, 112.0, ">Amt."),
        (450.0, 112.0, ">Amt."),
        (550.0, 112.0, ">Balance"),
        (40.0, 130.0, "13/12/26"),
        (110.0, 130.0, "14/12/26"),
        (180.0, 130.0, "Tea"),
        (360.0, 130.0, ">5.25"),
        (550.0, 130.0, ">94.75"),
        (40.0, 150.0, "14/12/26"),
        (110.0, 150.0, "14/12/26"),
        (180.0, 150.0, "Pay"),
        (450.0, 150.0, ">1,000.00"),
        (550.0, 150.0, ">1,094.75"),
    ];
    let centred = vec![
        (75.0, 100.0, "Date"),
        (210.0, 100.0, "Description"),
        (350.0, 100.0, "Debit"),
        (440.0, 100.0, "Credit"),
        (530.0, 100.0, "Balance"),
        (40.0, 130.0, "13/12/2026"),
        (150.0, 130.0, "Tea"),
        (400.0, 130.0, ">5.25"),
        (590.0, 130.0, ">94.75"),
        (40.0, 150.0, "14/12/2026"),
        (150.0, 150.0, "Pay"),
        (490.0, 150.0, ">1,000.00"),
        (590.0, 150.0, ">1,094.75"),
    ];
    for page in [stacked, centred] {
        let s = read_bank(&pdf(&[page]));
        assert_eq!(
            rows(&s),
            [
                row("2026-12-13", "Tea", 525, "out"),
                row("2026-12-14", "Pay", 100_000, "in")
            ]
        );
        assert_eq!(status(&s).status, "verified");
    }
}

// ---- what a file leaves open is asked, not guessed ----

fn answered(text: &str, answer: &str) -> Statement {
    let choices: Choices = serde_json::from_str(answer).unwrap();
    read(&csv(text), &choices, false, "USD").unwrap()
}

fn signed(s: &Statement) -> Vec<i64> {
    let one = |r: &Row| net(r.amount, r.direction).unwrap();
    s.rows.iter().map(one).collect()
}

#[test]
fn amounts_in_every_common_style() {
    let one = |amount: &str, currency: &str| {
        let text = format!(
            "Date,Description,Amount\n2026-11-13,Tea,\"{amount}\"\n2026-11-14,Pay,\"9,999.00\"\n2026-11-15,Bus,-1.00\n"
        );
        let s = read(&csv(&text), &Choices::default(), false, currency).unwrap();
        assert_eq!(s.asks, Vec::<&str>::new(), "{amount}");
        signed(&s)[0]
    };
    for amount in [
        "-1234.50",
        "1,234.50-",
        "(1,234.50)",
        "1,234.50 DR",
        "1,234.50Dr",
        "-$1,234.50",
        "$ -1,234.50",
        "\u{2212}1,234.50",
    ] {
        assert_eq!(one(amount, "USD"), -123_450, "{amount}");
    }
    for amount in ["1234.50", "+1,234.50", "1,234.50 CR", "$1,234.50"] {
        assert_eq!(one(amount, "USD"), 123_450, "{amount}");
    }
    assert_eq!(one("-1,23,456.70", "INR"), -12_345_670);
    assert_eq!(one("-₹1,23,456.70", "INR"), -12_345_670);
    // The dot in 0.250 can't be one between thousands.
    let gulf = "Date,Description,Amount\n2026-11-13,Tea,-0.250\n2026-11-14,Pay,1.250\n";
    let s = read(&csv(gulf), &Choices::default(), false, "KWD").unwrap();
    assert_eq!((s.asks.len(), signed(&s)), (0, vec![-250, 1_250]));
}

#[test]
fn a_sign_against_its_mark_is_asked_about() {
    let text = |balances: [&str; 2]| {
        format!(
            "Date,Description,Amount,Type,Balance\n2026-11-13,Tea,-5.00,CREDIT,{}\n2026-11-14,Pay,20.00,CREDIT,{}\n",
            balances[0], balances[1]
        )
    };
    let unclear = text(["", ""]);
    assert_eq!(read_bank(&csv(&unclear)).asks, ["unsignedIs"]);
    assert_eq!(
        signed(&answered(&unclear, r#"{"unsignedIs":"in"}"#)),
        [-500, 2_000]
    );
    // The balances know it, but not about the first row without an opening balance.
    assert_eq!(
        read_bank(&csv(&text(["105.00", "125.00"]))).asks,
        ["unsignedIs"]
    );
    let text = |balances: [&str; 2]| format!("Opening balance,100.00\n{}", text(balances));
    let s = read_bank(&csv(&text(["105.00", "125.00"])));
    assert_eq!(
        (status(&s).status, signed(&s)),
        ("verified", vec![500, 2_000])
    );
    let s = read_bank(&csv(&text(["95.00", "115.00"])));
    assert_eq!(
        (status(&s).status, signed(&s)),
        ("verified", vec![-500, 2_000])
    );
}

#[test]
fn a_fee_is_a_payment_of_its_own() {
    let text =
        "Date,Description,Amount,Fee\n2026-11-13,Cash,-50.00,1.50\n2026-11-14,Tea,-5.00,0.00\n";
    // Nothing says if the amount contains it.
    assert_eq!(read_bank(&csv(text)).asks, ["feeInside"]);
    let inside = answered(text, r#"{"feeInside":true}"#);
    assert_eq!(signed(&inside).iter().sum::<i64>(), -5_500);
    let s = answered(text, r#"{"feeInside":false}"#);
    assert_eq!(signed(&s), [-5_000, -150, -500]);
    let positions: Vec<usize> = s.rows.iter().map(|r| r.position).collect();
    assert_eq!(positions, [0, 1, 2], "each can be named on its own");
}

#[test]
fn only_booked_payments_count() {
    let text = "Date,Description,Amount,Status\n2026-11-13,Tea,-5.00,Completed\n2026-11-14,Bus,-2.00,Pending\n2026-11-15,Film,-9.00,Cancelled\n2026-11-16,Gas,-30.00,COMPLETED\n";
    let s = read_bank(&csv(text));
    assert_eq!((signed(&s), s.pending), (vec![-500, -3_000], 1));
    assert_eq!(s.notes, ["1 cancelled payment left out."]);
    assert_eq!(s.unused_columns, Vec::<usize>::new());
    // Words that zanto doesn't know: nothing is left out, and the column is named.
    let s = read_bank(&csv(&text.replace("Pending", "Waiting")));
    assert_eq!((s.rows.len(), s.unused_columns), (3, vec![3]));
    let none = "Date,Description,Amount,Status\n2026-11-13,Tea,-5.00,Pending\n";
    let p = read(&csv(none), &Choices::default(), false, "USD").unwrap_err();
    assert_eq!(p.code, "no_rows");
}

#[test]
fn another_currency_is_asked_about() {
    let column =
        "Date,Description,Amount,Currency\n2026-11-13,Tea,-5.00,USD\n2026-11-14,Bahn,-3.00,EUR\n";
    let sign = "Date,Description,Amount\n2026-11-13,Tea,-$5.00\n2026-11-14,Bahn,-€3.00\n";
    for text in [column, sign] {
        let s = read_bank(&csv(text));
        assert_eq!(
            (s.asks, s.other_currencies),
            (vec!["otherCurrency"], vec!["EUR (1 payment)".to_string()])
        );
        assert_eq!(
            signed(&answered(text, r#"{"otherCurrency":"skip"}"#)),
            [-500]
        );
        assert_eq!(
            signed(&answered(text, r#"{"otherCurrency":"same"}"#)),
            [-500, -300]
        );
    }
    // The whole file.
    let header = "Date,Description,Amount (AED)\n2026-11-13,Tea,-5.00\n";
    let p = read(&csv(header), &Choices::default(), false, "USD").unwrap_err();
    assert_eq!(p.code, "wrong_currency");
    assert_eq!(
        read(&csv(header), &Choices::default(), false, "AED")
            .unwrap()
            .asks,
        Vec::<&str>::new()
    );
}

#[test]
fn two_amounts_in_a_row_are_asked_about() {
    let text = |balances: [&str; 2]| {
        format!(
            "Date,Description,Amount,Amount (AED),Balance\n2026-11-13,Tea,-5.00,-18.35,{}\n2026-11-14,Bus,-2.00,-7.34,{}\n",
            balances[0], balances[1]
        )
    };
    let unclear = text(["", ""]);
    let s = read_bank(&csv(&unclear));
    assert_eq!(
        (s.asks, s.amount_columns),
        (vec!["amountColumn"], vec![2, 3])
    );
    assert_eq!(
        signed(&answered(&unclear, r#"{"columns":{"amount":2}}"#)),
        [-500, -200]
    );
    let s = read_bank(&csv(&text(["95.00", "93.00"])));
    assert_eq!(
        (status(&s).status, signed(&s)),
        ("verified", vec![-500, -200])
    );
    let billed = "Date,Description,Transaction Amount,Billing Amount (AED)\n2026-11-13,Tea,USD 5.00,-18.35\n";
    assert_eq!(said(&csv(billed), "bank AED", "{}"), "unverified -18.35");
    // The account's own currency is in the header.
    let s = read(&csv(&unclear), &Choices::default(), false, "AED").unwrap();
    assert_eq!((s.asks.len(), signed(&s)), (0, vec![-1_835, -734]));
}

#[test]
fn a_sum_is_never_taken_as_a_payment_without_asking() {
    let text = |name: &str, balances: [&str; 3]| {
        format!(
            "Date,Description,Amount,Balance\n2026-11-13,Tea,-5.00,{}\n2026-11-14,Bus,-2.00,{}\n2026-11-14,{name},-7.00,{}\n",
            balances[0], balances[1], balances[2]
        )
    };
    // The sum of what stands above it is no payment. Any other number is asked about.
    assert_eq!(read_bank(&csv(&text("Total", ["", "", ""]))).rows.len(), 2);
    let unclear = text("Total", ["", "", ""]).replace("-7.00", "-8.00");
    let s = read_bank(&csv(&unclear));
    assert_eq!((s.asks, s.total_rows.len()), (vec!["totalRows"], 1));
    let count = |answer: &str| answered(&unclear, answer).rows.len();
    assert_eq!(
        (
            count(r#"{"totalRows":"skip"}"#),
            count(r#"{"totalRows":"import"}"#)
        ),
        (2, 3)
    );
    // The balances know if it is a shop with that name.
    let shop = read_bank(&csv(&text("Total Energies", ["95.00", "93.00", "86.00"])));
    assert_eq!((status(&shop).status, shop.rows.len()), ("verified", 3));
    let sum = read_bank(&csv(&text("Total", ["95.00", "93.00", "93.00"])));
    assert_eq!((status(&sum).status, sum.rows.len()), ("verified", 2));
    // It has a date and more words than a sum.
    let first = "Date,Description,Amount,Balance\n2026-11-12,Total Energies,-7.00,95.00\n2026-11-13,Tea,-5.00,90.00\n2026-11-14,Bus,-2.00,88.00\n";
    assert_eq!(read_bank(&csv(first)).rows.len(), 3);
    // Without a date, in words zanto doesn't know.
    let below =
        "Date,Description,Amount\n2026-11-13,Tee,-5.00\n2026-11-14,Bus,-2.00\n,Summe,-7.00\n";
    assert_eq!(read_bank(&csv(below)).asks, ["totalRows"]);
}

#[test]
fn several_accounts_or_sheets_are_refused() {
    let refused = |table: &Table| {
        read(table, &Choices::default(), false, "USD")
            .unwrap_err()
            .code
    };
    let column =
        "Date,Account,Description,Amount\n2026-11-13,111,Tea,-5.00\n2026-11-14,222,Bus,-2.00\n";
    assert_eq!(refused(&csv(column)), "several_accounts");
    assert_eq!(read_bank(&csv(&column.replace("222", "111"))).rows.len(), 2);

    let page = |number: &'static str| {
        vec![
            (40.0, 60.0, number),
            (40.0, 100.0, "Date"),
            (120.0, 100.0, "Description"),
            (450.0, 100.0, ">Amount"),
            (40.0, 120.0, "13/11/2026"),
            (120.0, 120.0, "Tea"),
            (450.0, 120.0, ">-5.25"),
        ]
    };
    let [one, two] = ["Account number: 1111 2222", "Account number: 1111 3333"].map(page);
    assert_eq!(refused(&pdf(&[one.clone(), two])), "several_accounts");
    assert_eq!(read_bank(&pdf(&[one.clone(), one])).rows.len(), 2);

    let sheets = |second: &str| {
        let mut table = csv("Date,Description,Amount\n2026-11-13,Tea,-5.00\n");
        let more = csv(second).lines.into_iter();
        table.lines.extend(more.map(|l| Line { page: 2, ..l }));
        table
    };
    assert_eq!(
        refused(&sheets("Date,Description,Amount\n2026-12-13,Bus,-2.00\n")),
        "several_sheets"
    );
    assert_eq!(read_bank(&sheets("Notes\nThank you\n")).rows.len(), 1);
}

#[test]
fn an_overdrawn_account_keeps_its_minus() {
    let text = "Opening balance,-20.00\nClosing balance,-13.00\nDate,Description,Amount\n2026-11-13,Tea,-5.00\n2026-11-14,Gift,12.00\n";
    let s = read_bank(&csv(text));
    assert_eq!(
        (s.opening, s.closing, status(&s).status),
        (Some(-2_000), Some(-1_300), "verified")
    );
    let marked = text
        .replace("-20.00", "20.00 DR")
        .replace("-13.00", "13.00 DR");
    assert_eq!(read_bank(&csv(&marked)).opening, Some(-2_000));
}

#[test]
fn small_marks_under_a_balance_lose_no_text() {
    let page = vec![
        (40.0, 100.0, "Date"),
        (120.0, 100.0, "Description"),
        (450.0, 100.0, ">Amount"),
        (550.0, 100.0, ">Balance"),
        (40.0, 120.0, "13/11/2026"),
        (120.0, 120.0, "Tea"),
        (450.0, 120.0, ">-5.00"),
        (550.0, 120.0, ">95.00"),
        (120.0, 132.0, "at the station"),
        (550.0, 132.0, ">CR"),
        (40.0, 150.0, "14/11/2026"),
        (120.0, 150.0, "Rent"),
        (450.0, 150.0, ">-100.00"),
        (550.0, 150.0, ">5.00"),
        (550.0, 162.0, ">DR"),
    ];
    let s = read_bank(&pdf(&[page]));
    assert_eq!(s.rows[0].description, "Tea at the station");
    assert_eq!(s.rows[1].balance, Some(-500));
    assert_eq!(status(&s).status, "verified");
}

#[test]
fn a_date_without_separators() {
    let text = "Date,Description,Amount\n20261113,Tea,-5.00\n20261231,Bus,-2.00\n";
    let days: Vec<String> = read_bank(&csv(text))
        .rows
        .into_iter()
        .map(|r| r.date)
        .collect();
    assert_eq!(days, ["2026-11-13", "2026-12-31"]);
}

#[test]
fn the_balances_decide_the_order_within_a_day() {
    // Days from old to new, but the newest first within a day.
    let text = "Date,Description,Amount,Balance\n2026-11-13,Bus,-2.00,93.00\n2026-11-13,Tea,-5.00,95.00\n2026-11-14,Gas,-30.00,65.00\n2026-11-14,Gift,2.00,95.00\n";
    let s = read_bank(&csv(text));
    assert_eq!(status(&s).status, "verified");
    let names: Vec<&str> = s.rows.iter().map(|r| r.description.as_str()).collect();
    assert_eq!(names, ["Tea", "Bus", "Gift", "Gas"]);
    // The place in the file stays.
    let places: Vec<usize> = s.rows.iter().map(|r| r.position).collect();
    assert_eq!(places, [1, 0, 3, 2]);
}

#[test]
fn a_line_with_only_a_balance_is_no_lost_payment() {
    let text = "Date,Description,Amount,Balance\n2026-11-13,Tea,-5.00,\n2026-11-13,Balance of the day,,95.00\n2026-11-14,Bus,-2.00,\n2026-11-14,Balance of the day,,93.00\n";
    let s = read_bank(&csv(text));
    assert_eq!((s.rows.len(), status(&s).status), (2, "verified"));
    // One that fits nothing may be a payment whose amount is missing.
    let lost =
        "Date,Description,Amount,Balance\n2026-11-13,Tea,-5.00,95.00\n2026-11-14,Bus,,93.00\n";
    let p = read(&csv(lost), &Choices::default(), false, "USD").unwrap_err();
    assert_eq!(p.code, "unreadable_rows");
}

/// Made-up lines of parts that mean something here, in every wrong order.
#[test]
fn nonsense_never_crashes_or_hangs() {
    const PARTS: &[&str] = &[
        "Date",
        "Description",
        "Amount",
        "Debit",
        "Credit",
        "Balance",
        "Fee",
        "Status",
        "Currency",
        "Type",
        "Amount (AED)",
        "13/11/2026",
        "2026-11-13",
        "20261113",
        "13 NOV",
        "31/02/2026",
        "99/99/9999",
        "-5.00",
        "5.00",
        "1.234",
        "1,234.50",
        "1.234,50",
        "9223372036854775807",
        "-92233720368547758.08",
        "0.00",
        "(5)",
        "5-",
        "CR",
        "DR",
        "Total",
        "Opening balance",
        "Closing balance 5.00",
        "Balance brought forward",
        "Pending",
        "EUR",
        "USD",
        "Tea",
        "",
        "-",
        "é",
        "\u{202e}",
        "İ",
        "ß₹",
        "Account number 1234",
        "Statement period 01/11/2026 to 30/11/2026",
    ];
    let mut seed = 7u64;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for round in 0..6000 {
        let columns = 1 + next(7);
        // Half of them have a real header, so that the reader gets further.
        let mut text = if round % 2 == 0 {
            "Date,Description,Amount,Balance,Fee,Status,Currency\n".to_string()
        } else {
            String::new()
        };
        for _ in 0..1 + next(12) {
            let cells: Vec<String> = (0..columns)
                .map(|_| format!("\"{}\"", PARTS[next(PARTS.len())]))
                .collect();
            text += &format!("{}\n", cells.join(","));
        }
        let Ok(mut table) = read_table("s.csv", text.as_bytes(), None) else {
            continue;
        };
        if round % 3 == 0 {
            // As if from a PDF, with cells in any place.
            table.is_pdf = true;
            for line in &mut table.lines {
                line.y = next(900) as f64;
                for cell in &mut line.cells {
                    cell.x0 = next(500) as f64;
                    cell.x1 = cell.x0 + next(90) as f64;
                }
            }
        }
        let known = next(5);
        let choices = Choices {
            columns: [Date, Description, Amount, Balance]
                .into_iter()
                .map(|f| (f, next(12)))
                .take(known)
                .collect(),
            day_first: [None, Some(true)][next(2)],
            decimal: [None, Some(','), Some('x')][next(3)],
            unsigned_is: [None, Some("in".into()), Some("x".into())][next(3)].clone(),
            year: [None, Some(2026), Some(i64::MAX)][next(3)],
            other_currency: [None, Some("skip".into())][next(2)].clone(),
            total_rows: [None, Some("skip".into())][next(2)].clone(),
            taken_back: [None, Some("skip".into())][next(2)].clone(),
            ..Default::default()
        };
        let currency = ["", "USD", "KWD", "JPY"][next(4)];
        if let Ok(s) = read(&table, &choices, next(2) == 0, currency) {
            check_rows(s.opening, s.closing, &s.rows);
        }
    }
}

#[test]
fn a_reading_ends_by_itself() {
    let long_ago = std::time::Instant::now().checked_sub(TIME_LIMIT * 2);
    let choices = Choices {
        started: long_ago,
        ..Default::default()
    };
    let p = read(
        &csv("Date,Description,Amount\n2026-11-13,Tea,-5.00\n"),
        &choices,
        false,
        "USD",
    );
    assert_eq!(p.unwrap_err().code, "too_slow");
}

#[test]
fn a_huge_table_is_refused_quickly() {
    let start = CpuTime::start();
    // Without the limit of a reading on the clock, which a busy computer reaches with correct code:
    // each reading gets as much processor time instead.
    let timed = |table: &Table, answer: &str| {
        let mut choices: Choices = serde_json::from_str(answer).unwrap();
        choices.started = std::time::Instant::now().checked_add(TIME_LIMIT * 100);
        let one = CpuTime::start();
        let read = read(table, &choices, false, "USD");
        assert!(one.elapsed() < TIME_LIMIT, "{:?}", one.elapsed());
        read
    };
    let refused = |text: &str| timed(&csv(text), "{}").map(|_| ()).unwrap_err().code;
    let text = format!(
        "Date,Description,Amount\n2026-11-13,Tea,-5.00\n{}",
        ",more,\n".repeat(MAX_LINES)
    );
    assert_eq!(refused(&text), "too_many_rows");
    let largest = "2026-11-13,Tea,-9999999999999.99,9999999999999.99\n";
    let text = |n: usize| format!("Date,Description,Amount,Fee\n{}", largest.repeat(n));
    let s = timed(&csv(&text(MAX_ROWS / 2)), r#"{"feeInside":false}"#).unwrap();
    assert_eq!((s.rows.len(), status(&s).status), (MAX_ROWS, "unverified"));
    assert_eq!(refused(&text(MAX_ROWS / 2 + 1)), "too_many_rows");
    // As many columns that could be the amount as fit in a line.
    let wide = |cell: &str, columns: usize| format!(",{cell}").repeat(columns);
    let text = format!(
        "Date,Description{}\n{}",
        wide("Amount", 900),
        format!("2026-11-13,Tea{}\n", wide("-5.00", 900)).repeat(100)
    );
    let s = timed(&csv(&text), "{}").unwrap();
    assert_eq!(s.asks, ["amountColumn"]);
    let text = format!("Date,Description{}\n", wide("Amount", MAX_COLUMNS));
    assert_eq!(refused(&text), "no_table");
    // The text lines below one payment, with gaps in the worst order.
    let mut table = csv(&format!(
        "Date,Description,Amount\n2026-11-13,Tea,-5.00\n{}",
        ",more,\n".repeat(MAX_LINES / 2)
    ));
    table.is_pdf = true;
    let mut y = 0.0;
    for (i, line) in table.lines.iter_mut().enumerate() {
        y += 2.0 - i as f64 / MAX_LINES as f64;
        (line.y, line.size) = (y, 10.0);
        for (column, cell) in line.cells.iter_mut().enumerate() {
            (cell.x0, cell.x1) = (column as f64 * 100.0, column as f64 * 100.0 + 50.0);
        }
    }
    assert_eq!(timed(&table, "{}").unwrap().rows.len(), 1);
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

/// All that matters of an answer in one line: "ask year", "unreadable_rows: …", or
/// "verified -5.00 +20.00, 1 pending".
pub(super) fn said(table: &Table, kind: &str, choices: &str) -> String {
    let (kind, currency) = kind.split_once(' ').unwrap();
    let choices: Choices = serde_json::from_str(choices).unwrap();
    let s = match read(table, &choices, kind == "card", currency) {
        Ok(s) => s,
        Err(p) => return format!("{}: {}", p.code, p.text),
    };
    if !s.asks.is_empty() {
        return format!("ask {}", s.asks.join(" "));
    }
    let mut out = s.check().status.to_string();
    for r in &s.rows {
        let sign = r
            .direction
            .map_or("?", |d| if d == "in" { "+" } else { "-" });
        out += &format!(" {sign}{}.{:02}", r.amount / 100, r.amount % 100);
    }
    if s.pending > 0 {
        out += &format!(", {} pending", s.pending);
    }
    out
}

/// `(what it is about, account, file, what zanto says)`. The last one may be only the start.
fn all_say(cases: &[(&str, &str, &str, &str)]) {
    let wrong: Vec<String> = cases
        .iter()
        .map(|(why, account, text, expected)| (why, said(&csv(text), account, "{}"), expected))
        .filter(|(_, found, expected)| !found.starts_with(**expected))
        .map(|(why, found, expected)| format!("{why}\n  expected {expected}\n  found    {found}"))
        .collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

const BANK: &str = "Date,Description,Debit,Credit,Balance\n";
const PLAIN: &str = "Date,Description,Amount\n";

#[test]
fn a_row_that_cannot_be_read_never_vanishes() {
    let bank = |rows: &str| format!("{BANK}{rows}");
    let line = |n: u32| {
        format!("unreadable_rows: zanto can't read this bank's file yet. Try the PDF or Excel file. Not readable: line {n}: ")
    };
    let good = "01/12/2026,Tea,10.00,,90.00\n13/12/2026,Rent,20.00,,70.00\n";
    all_say(&[
        ("last amount", "bank USD", &bank(&format!("{good}14/12/2026,Car,\"5,0.00\",,65.00\n")), &line(4)),
        ("letter in it", "bank USD", &bank(&format!("{good}14/12/2026,Car,5O0.00,,65.00\n")), &line(4)),
        ("no amount", "bank USD", &bank(&format!("{good}14/12/2026,Car,,,65.00\n")), &line(4)),
        ("last date", "bank USD", &bank(&format!("{good}14-12,Car,5.00,,65.00\n")), &line(4)),
        ("date and amount", "bank USD", &bank(&format!("{good}14-12,Car,,,65.00\n")), &line(4)),
        ("first amount", "bank USD", &bank(&format!("01/12/2026,Car,5..00,,100.00\n{}", good.replace("01/", "02/"))), &line(2)),
        // Newest first: the opening balance is below the last row.
        ("below, but only the closing balance is known", "bank USD", &format!("Closing balance,70.00\n{BANK}13/12/2026,Rent,20.00,,70.00\n01/12/2026,Tea,10.00,,90.00\n30/11/2026,Car,5..00,,\n"), &line(5)),
        // Nothing is missing between 90 and 70, and one row alone can't hide anything there.
        ("proved empty", "bank USD", &bank("01/12/2026,Tea,10.00,,90.00\n05/12/2026,Note,see below,,\n13/12/2026,Rent,20.00,,70.00\n"), "verified -10.00 -20.00"),
        // Only a balance: the opening one if it says so, or a payment whose amount can't be seen.
        ("first row without its amount", "bank USD", &format!("{BANK}01/12/2026,Tea,,,90.00\n13/12/2026,Rent,20.00,,70.00\n15/12/2026,Bus,5.00,,65.00\n"), &line(2)),
        ("not the balance of the row above", "bank USD", &format!("{BANK}01/12/2026,Tea,10.00,,\n13/12/2026,Rent,,,70.00\n15/12/2026,Bus,5.00,,65.00\n"), &line(3)),
        ("two can cancel each other", "bank USD", &bank("01/12/2026,Tea,10.00,,90.00\n05/12/2026,A,5O.00,,\n05/12/2026,B,,5O.00,\n13/12/2026,Rent,20.00,,70.00\n"), &line(3)),
        ("before any question", "bank USD", "Date,Description,Amount\n01/02/2026,Tea,10.00\n01/03/2026,Bus,1O.00\n", &line(3)),
    ]);
}

#[test]
fn a_row_with_too_many_cells_cannot_be_read() {
    let refused = |n: u32| {
        format!("unreadable_rows: zanto can't read this bank's file yet. Try the PDF or Excel file. Not readable: line {n}: it has more or fewer")
    };
    all_say(&[
        ("comma in the amount", "bank USD", &format!("{PLAIN}13/12/2026,ACME,-1,234.00\n14/12/2026,B,2.00\n"), &refused(2)),
        ("comma in the text", "bank USD", &format!("{PLAIN}13/12/2026,ACME, INC,-1.00\n14/12/2026,B,2.00\n"), &refused(2)),
        ("into an empty column", "bank USD", "Date,Description,Amount,Note\n13/12/2026,ACME,-1,234.00\n14/12/2026,B,2.00,\n", &refused(2)),
        ("empty cells at the end", "bank USD", &format!("{PLAIN}13/12/2026,ACME,-1.00,,\n14/12/2026,B,2.00,\n"), "unverified -1.00 +2.00"),
        ("whole amounts", "bank USD", "Date,Description,Amount,Balance\n2026-12-01,Pay,100,110.00\n2026-12-02,Tea,-5,105.00\n", "verified +100.00 -5.00"),
    ]);
}

#[test]
fn every_word_for_not_booked_is_known() {
    for word in NOT_BOOKED.all().chain(CANCELLED.all()) {
        let text = format!("Date,Description,Amount,Status\n13/12/2026,A,-1.00,Completed\n14/12/2026,B,-2.00,{word}\n");
        let found = said(&csv(&text), "bank USD", "{}");
        let pending = NOT_BOOKED.has(word);
        let pending = if pending { ", 1 pending" } else { "" };
        assert_eq!(found, format!("unverified -1.00{pending}"), "{word}");
    }
    let words = "processing authorised authorized cancelled canceled declined failed rejected reverted voided pending refused expired";
    assert!(words
        .split(' ')
        .all(|w| NOT_BOOKED.has(w) || CANCELLED.has(w)));
}

#[test]
fn pending_and_taken_back_payments_are_never_silent() {
    let status = |rows: &str| {
        format!("Date,Description,Amount,Status\n13/12/2026,A,-1.00,Completed\n{rows}")
    };
    let balance = "Date,Description,Amount,Balance\n01/12/2026,Tea,-10.00,90.00\n13/12/2026,Rent,-20.00,70.00\n";
    all_say(&[
        ("in the place of the date", "bank USD", &format!("{balance}Pending,Car,-5.00,\n"), "verified -10.00 -20.00, 1 pending"),
        ("without a header", "bank USD", "Processing,Car,-5.00\n13/12/2026,Tea,-1.00\n", "ask columns"),
        ("no date, and first", "bank USD", "Date,Description,Amount,Status\n,Car,-5.00,Pending\n13/12/2026,Tea,-1.00,Completed\n", "unverified -1.00, 1 pending"),
        ("not yet, or never", "bank USD", &status("14/12/2026,B,-2.00,Scheduled\n15/12/2026,C,-3.00,Declined\n16/12/2026,D,-3.00,On hold\n"), "unverified -1.00, 2 pending"),
        ("maybe paid back", "bank USD", &status("14/12/2026,B,-2.00,Reversed\n"), "ask takenBack"),
        ("maybe paid back 2", "bank USD", &status("14/12/2026,B,-2.00,Refunded\n"), "ask takenBack"),
        ("in the text", "bank USD", &format!("{PLAIN}14/12/2026,B,2.00\n15/12/2026,PENDING - SHELL,-9.00\n"), "ask totalRows"),
        ("a heading above", "bank USD", "Pending transactions\nDate,Description,Amount\n15/12/2026,P,-9.00\nPosted transactions\nDate,Description,Amount\n14/12/2026,B,2.00\n13/12/2026,A,-1.00\n", "unverified -1.00 +2.00, 1 pending"),
        ("a heading below", "bank USD", &format!("{PLAIN}13/12/2026,A,-1.00\nUpcoming payments\n01/01/2027,Rent,-500.00\n"), "unverified -1.00, 1 pending"),
        ("a note is no heading", "bank USD", &format!("Pending transactions are not shown.\n{PLAIN}13/12/2026,A,-1.00\n"), "unverified -1.00"),
    ]);
}

#[test]
fn overdrawn_and_canadian() {
    all_say(&[
        ("C$ on a card", "card CAD", &format!("{PLAIN}2026-12-01,Tea,C$45.00\n2026-12-13,Rent,C$20.00\n"), "ask unsignedIs"),
        ("C$ in a bank", "bank CAD", &format!("{PLAIN}2026-12-01,Tea,C$45.00\n2026-12-13,Pay,C$20.00\n"), "ask unsignedIs"),
        ("OD", "bank GBP", "Date,Description,Paid out,Paid in,Balance\n2026-12-01,Tea,45.00,,500.00 OD\n2026-12-13,Rent,20.00,,520.00 OD\n2026-12-14,Pay in,,600.00,80.00\n", "verified -45.00 -20.00 +600.00"),
        ("D", "bank GBP", "Date,Description,Paid out,Paid in,Bal\n2026-12-01,Tea,45.00,,500.00 D\n2026-12-13,Rent,20.00,,520.00 D\n2026-12-14,Pay in,,600.00,80.00 C\n", "verified -45.00 -20.00 +600.00"),
        ("only marks at the balance", "bank GBP", "Date,Description,Amount,Balance\n2026-12-01,Tea,45.00,500.00 OD\n2026-12-13,Rent,20.00,520.00 OD\n2026-12-14,Pay in,100.00,420.00 OD\n", "held ?45.00 -20.00 +100.00"),
    ]);
}

#[test]
fn a_payment_named_like_a_balance_does_not_set_it() {
    let text = format!("{PLAIN}14/12/2026,NEW BALANCE DUBAI,120.00\n15/12/2026,CAFE,5.00\n");
    assert_eq!(said(&csv(&text), "card AED", "{}"), "ask unsignedIs");
    let choices: Choices = serde_json::from_str(r#"{"unsignedIs":"out"}"#).unwrap();
    let s = read(&csv(&text), &choices, true, "AED").unwrap();
    assert_eq!((s.closing, signed(&s)), (None, vec![-12_000, -500]));
}

#[test]
fn an_id_is_a_reference_and_no_name() {
    for header in ["Transaction ID", "Tran Id", "Txn No", "Transaction Number"] {
        let text = format!("{header},Date,Name,Amount\nX71,2026-12-01,Shop,-45.00\n");
        let s = read_bank(&csv(&text));
        let r = &s.rows[0];
        assert_eq!(
            (&r.reference[..], &r.description[..]),
            ("X71", "Shop"),
            "{header}"
        );
    }
}

#[test]
fn another_currency_is_asked_about_each_time_and_counted() {
    let text = "Date,Description,Amount,Currency\n2026-11-13,Tea,-5.00,USD\n2026-11-14,Pub,-3.00,GBP\n2026-11-15,Pub,-4.00,GBP\n2026-11-16,Bahn,-3.00,EUR\n";
    let s = answered(text, r#"{"otherCurrency":"skip"}"#);
    assert_eq!(s.other_currencies, ["EUR (1 payment)", "GBP (2 payments)"]);
    assert_eq!(s.left_out, s.other_currencies);
    // An answer about pounds says nothing about the euros of the next file.
    let known: Choices =
        serde_json::from_str(r#"{"otherCurrency":"skip","unsignedIs":"in"}"#).unwrap();
    let next = Choices::default().or(known, "");
    assert_eq!(
        (next.other_currency, next.unsigned_is.as_deref()),
        (None, None)
    );

    let rows = "13/12/2026,A,-1.00\n14/12/2026,B,2.00\n";
    all_say(&[
        ("dollars", "bank EUR", &format!("{PLAIN}2026-12-01,Tea,-$45.00\n"), "wrong_currency"),
        ("own dollars", "bank USD", &format!("{PLAIN}2026-12-01,Tea,-$45.00\n"), "unverified -45.00"),
        ("Canadian dollars", "bank USD", &format!("{PLAIN}2026-12-01,Tea,-C$45.00\n"), "wrong_currency"),
        ("a line above", "bank USD", &format!("Account,12345\nCurrency,EUR\n{PLAIN}{rows}"), "wrong_currency"),
        ("the same line", "bank EUR", &format!("Account,12345\nCurrency,EUR\n{PLAIN}{rows}"), "unverified -1.00 +2.00"),
        ("in words", "bank AED", &format!("Account currency: USD\n{PLAIN}{rows}"), "wrong_currency"),
        ("above its value", "bank AED", &format!("Name,Currency\nSam,USD\n{PLAIN}{rows}"), "wrong_currency"),
        ("amounts in", "bank AED", &format!("All amounts are in USD\n{PLAIN}{rows}"), "wrong_currency"),
        ("the balance", "bank AED", "Opening balance: USD 100.00\nDate,Description,Amount,Balance\n13/12/2026,A,-1.00,99.00\n14/12/2026,B,2.00,101.00\n", "wrong_currency"),
        // Balances add up in any currency.
        ("the whole file", "bank AED", "Date,Description,Amount (USD),Balance (USD)\n13/12/2026,A,-1.00,99.00\n14/12/2026,B,2.00,101.00\n", "wrong_currency"),
        ("a sentence", "bank AED", &format!("Payments in a foreign currency cost 2% more than USD\n{PLAIN}{rows}"), "unverified -1.00 +2.00"),
    ]);
}

#[test]
fn the_year_comes_only_from_the_statement_itself() {
    let days = |above: &str, rows: &str| {
        let table = csv(&format!("{above}\n{PLAIN}{rows}"));
        let s = read_bank(&table);
        match s.asks.is_empty() {
            true => s
                .rows
                .iter()
                .map(|r| r.date.clone())
                .collect::<Vec<_>>()
                .join(" "),
            false => format!("ask {}", s.asks.join(" ")),
        }
    };
    let rows = "03 DEC,Tea,-5.00\n14 DEC,Bus,-2.00\n";
    let year = "2026-12-03 2026-12-14";
    for (above, expected) in [
        (
            "\"Effective January 1, 2025 your account statement fees change\"",
            "ask year",
        ),
        ("This statement was printed on 02 January 2027", "ask year"),
        (
            "Offers from 1 March 2025 and 2 May 2025 for your statement",
            "ask year",
        ),
        // A notice, even if its dates would fit the payments.
        (
            "Fees change on 1 January 2025 and we write again on 31 December 2025",
            "ask year",
        ),
        (
            "Earn 5% back from 1 December 2025 to 31 December 2025",
            "ask year",
        ),
        (
            "Last statement 1 December 2025, next statement 31 December 2025",
            "ask year",
        ),
        (
            "Your current account 1 December 2026 to 31 December 2026",
            year,
        ),
        ("From 1 December 2026 to 31 December 2026", year),
        ("Statement date: 31 December 2026", year),
        ("Statement date,31 December 2026", year),
        (
            "Statement period 01 December 2026 to 31 December 2026",
            year,
        ),
        ("Your statement - 31 December 2026", year),
        ("Closing date 02 January 2027", year),
        // It can't be from before these payments, and hardly from half a year later.
        ("Statement date: 10 December 2026", "ask year"),
        ("Statement date: 30 June 2027", "ask year"),
        (
            "Statement period 01 November 2026 to 30 November 2026",
            "ask year",
        ),
    ] {
        assert_eq!(days(above, rows), expected, "{above}");
    }
    let below = "Account,Statement date\n123,31 December 2026";
    assert_eq!(days(below, rows), year);

    // The user's year is that of the newest row, first or last.
    let answer = r#"{"year":2027}"#;
    for rows in [
        "03 JAN,Tea,-5.00\n30 DEC,Bus,-2.00\n14 DEC,Pay,9.00\n",
        "14 DEC,Pay,9.00\n30 DEC,Bus,-2.00\n03 JAN,Tea,-5.00\n",
    ] {
        for above in ["", "Statement date: 10 December 2026\n"] {
            let s = answered(&format!("{above}{PLAIN}{rows}"), answer);
            let days: Vec<&str> = s.rows.iter().map(|r| r.date.as_str()).collect();
            assert_eq!(
                days,
                ["2026-12-14", "2026-12-30", "2027-01-03"],
                "{above}{rows}"
            );
        }
    }
    all_say(&[
        (
            "one without a year",
            "bank USD",
            &format!("{PLAIN}13/12/2026,Tea,-5.00\n14-12,Bus,-2.00\n"),
            "unreadable_rows: zanto can't read this bank's file yet. Try the PDF or Excel file. Not readable: line 3: the date has no year",
        ),
        (
            "weekdays",
            "bank USD",
            &format!("{PLAIN}Mon 14 Dec 2026,Tea,-5.00\n\"Tuesday, 15 December 2026\",Bus,-2.00\n"),
            "unverified -5.00 -2.00",
        ),
    ]);
}

#[test]
fn sums_and_balances_are_no_payments() {
    let rows = "01/12/2026,Tea,-45.00\n13/12/2026,Rent,-20.00\n";
    for name in [
        "Balance as of 31/12/2026",
        "Ledger balance",
        "Available balance",
        "Page total",
        "Monthly total",
    ] {
        let text = format!("{PLAIN}{rows}31/12/2026,{name},1234.00\n");
        assert_eq!(
            said(&csv(&text), "bank USD", "{}"),
            "ask totalRows",
            "{name}"
        );
        // Between payments whose date is printed only once a day.
        let text = format!(
            "{PLAIN}01/12/2026,Tea,-45.00\n,Bun,-5.00\n,{name},-50.00\n13/12/2026,Rent,-20.00\n"
        );
        assert_eq!(
            said(&csv(&text), "bank USD", "{}"),
            "unverified -45.00 -5.00 -20.00",
            "{name}"
        );
    }
    let day = "01/12/2026,Tea,-45.00\n,Bun,-5.00\n13/12/2026,Rent,-20.00\n,Gas,-7.00\n";
    all_say(&[
        (
            "rates",
            "bank USD",
            &format!("{PLAIN}{day}Interest rates,,\n,Loans,3.50\n"),
            "unverified -45.00 -5.00 -20.00 -7.00",
        ),
        (
            "after a gap",
            "bank USD",
            &format!("{PLAIN}{day}\n,Loans,3.50\n"),
            "ask totalRows",
        ),
        (
            "after another line",
            "bank USD",
            &format!("{PLAIN}{day}Our prices,,\n,Loans,3.50\n"),
            "ask totalRows",
        ),
        (
            "daily balances",
            "bank USD",
            &format!("{PLAIN}{rows}Daily ending balance\n01/12/2026,,955.00\n13/12/2026,,935.00\n"),
            "unverified -45.00 -20.00",
        ),
        (
            "another table",
            "bank USD",
            &format!("{PLAIN}{rows}Date,Payee,Debit\n01/01/2027,Landlord,500.00\n"),
            "ask totalRows",
        ),
    ]);
}

#[test]
fn a_type_that_says_neither_in_nor_out_is_asked_about() {
    let text = |rows: &str| format!("Date,Description,Type,Amount\n{rows}");
    all_say(&[
        ("interest", "bank USD", &text("2026-12-01,Pay,Deposit,1000.00\n2026-12-13,Interest,Interest,20.00\n"), "ask kinds"),
        ("card", "card USD", &text("2026-12-01,Shop,Sale,10.00\n2026-12-13,Thanks,Payment,20.00\n"), "ask kinds"),
        ("clear words", "bank USD", &text("2026-12-01,Pay,Deposit,1000.00\n2026-12-13,Bob,Transfer in,20.00\n2026-12-14,Shop,Direct debit,5.00\n"), "unverified +1000.00 +20.00 -5.00"),
        ("only one side is marked", "bank USD", &text("2026-12-01,Pay,CR,1000.00\n2026-12-13,Bob,,20.00\n"), "unverified +1000.00 -20.00"),
        ("signs", "card USD", &text("2026-12-01,Shop,Sale,-10.00\n2026-12-13,Thanks,Payment,20.00\n2026-12-14,Fee,Fee,-3.00\n"), "unverified -10.00 +20.00 -3.00"),
    ]);
    // The balances know it.
    let known = "Opening balance,100.00\nDate,Description,Type,Amount,Balance\n2026-12-01,Pay,Deposit,10.00,110.00\n2026-12-13,Interest,Interest,20.00,130.00\n";
    assert_eq!(
        said(&csv(known), "bank USD", "{}"),
        "verified +10.00 +20.00"
    );
}

#[test]
fn a_payment_that_came_back_in_its_own_column() {
    let text = "Date,Description,Debit,Credit\n13/12/2026,A,10.00,\n14/12/2026,Refund,-3.00,\n15/12/2026,B,,2.00\n16/12/2026,Taken back,,-1.00\n";
    // One with a minus and one without: nobody knows which is the usual one.
    assert!(said(&csv(text), "bank USD", "{}").starts_with("unclear_direction"));
    let text = format!("{text}17/12/2026,C,4.00,\n18/12/2026,D,,5.00\n");
    assert_eq!(
        said(&csv(&text), "bank USD", "{}"),
        "unverified -10.00 +3.00 +2.00 -1.00 -4.00 +5.00"
    );
}

#[test]
fn an_amount_can_already_contain_its_fee() {
    let text = |last: &str| {
        format!("Date,Description,Amount,Fee,Balance\n2026-12-01,Tea,-5.00,0.00,95.00\n2026-12-05,Cash,-51.00,1.00,{last}\n")
    };
    assert_eq!(
        said(&csv(&text("44.00")), "bank USD", "{}"),
        "verified -5.00 -51.00"
    );
    assert_eq!(
        said(&csv(&text("43.00")), "bank USD", "{}"),
        "verified -5.00 -51.00 -1.00"
    );
}

#[test]
fn a_first_line_with_only_a_balance_has_to_fit() {
    let text = |first: &str| {
        format!("Date,Description,Amount,Balance\n2026-12-01,Saldo,,{first}\n2026-12-02,Tea,-5.00,95.00\n2026-12-03,Bus,-2.00,93.00\n")
    };
    assert_eq!(
        said(&csv(&text("100.00")), "bank USD", "{}"),
        "verified -5.00 -2.00"
    );
    let lost = said(&csv(&text("120.00")), "bank USD", "{}");
    assert_eq!(lost, "held -5.00 -2.00");
}

#[test]
fn styles_of_well_known_apps() {
    let revolut = "Type,Product,Started Date,Completed Date,Description,Amount,Fee,Currency,State,Balance\nCARD_PAYMENT,Current,2026-11-30 10:00:00,2026-12-02 11:00:00,Shop,-45.00,0.00,GBP,COMPLETED,455.00\nTOPUP,Current,2026-12-03 10:00:00,2026-12-03 11:00:00,Top up,100.00,0.00,GBP,COMPLETED,555.00\nCARD_PAYMENT,Current,2026-12-04 10:00:00,,Pub,-5.00,0.00,GBP,PENDING,\nATM,Current,2026-12-05 10:00:00,2026-12-05 11:00:00,Cash,-50.00,1.00,GBP,COMPLETED,504.00\n";
    let table = csv(revolut);
    assert_eq!(
        said(&table, "bank GBP", "{}"),
        "verified -45.00 +100.00 -50.00 -1.00, 1 pending"
    );
    let s = read(&table, &Choices::default(), false, "GBP").unwrap();
    assert_eq!(s.rows[0].date, "2026-12-02");
    all_say(&[
        ("a card with sale and payment", "card USD", "Transaction Date,Post Date,Description,Category,Type,Amount,Memo\n12/14/2026,12/15/2026,SHOP,Shopping,Sale,-45.00,\n12/12/2026,12/13/2026,Payment Thank You,,Payment,500.00,\n", "unverified +500.00 -45.00"),
        ("running bal.", "bank USD", "Date,Description,Amount,Running Bal.\n12/01/2026,Beginning balance as of 12/01/2026,,\"1,000.00\"\n12/14/2026,PAYROLL,\"500.00\",\"1,500.00\"\n12/16/2026,SHOP,\"-45.00\",\"1,455.00\"\n", "verified +500.00 -45.00"),
    ]);
}

/// Lines of a page, 12 points apart: date, text, amount and, further right, a balance.
fn page(lines: &[[&'static str; 4]]) -> Vec<(f64, f64, &'static str)> {
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let y = 100.0 + 12.0 * i as f64;
        for (x, text) in [40.0, 120.0, 450.0, 550.0].into_iter().zip(line) {
            if !text.is_empty() {
                out.push((x, y, *text));
            }
        }
    }
    out
}

const HEAD: [&str; 4] = ["Date", "Description", ">Amount", ""];

#[test]
fn sections_of_a_pdf_say_what_their_payments_are() {
    let one = page(&[
        ["Beginning balance", "", ">1,000.00", ""],
        ["Deposits and Additions", "", "", ""],
        HEAD,
        ["12/14/2026", "PAYROLL", ">500.00", ""],
        ["Total Deposits and Additions", "", ">500.00", ""],
        ["Withdrawals", "", "", ""],
        HEAD,
        ["12/15/2026", "SHOP", ">45.00", ""],
    ]);
    // Goes on at the top of the next page, above the next header.
    let two = page(&[
        ["My Test Bank", "", "", ""],
        ["12/16/2026", "RENT", ">200.00", ""],
        ["Fees", "", "", ""],
        HEAD,
        ["12/17/2026", "MONTHLY FEE", ">12.00", ""],
        ["Ending balance", "", ">1,243.00", ""],
        ["Daily ending balance", "", "", ""],
        ["12/14/2026", "", ">1,500.00", ""],
        ["12/16/2026", "", ">1,255.00", ""],
    ]);
    let read = |pages: &[Vec<(f64, f64, &str)>]| said(&pdf(pages), "bank USD", "{}");
    assert_eq!(
        read(&[one.clone(), two.clone()]),
        "verified +500.00 -45.00 -200.00 -12.00"
    );
    let without: Vec<_> = one
        .into_iter()
        .filter(|i| i.2 != "Withdrawals" && !i.2.starts_with("Beginning"))
        .collect();
    let mut plain = page(&[HEAD, ["12/13/2026", "SHOP", ">45.00", ""]]);
    plain.extend(without.into_iter().map(|(x, y, t)| (x, y + 40.0, t)));
    let unclear = read(&[plain]);
    assert!(
        unclear.starts_with(
            "unclear_direction: This file doesn't say if the payment on page 1 line 2 "
        ),
        "{unclear}"
    );

    // Pending payments and interest rates below the payments.
    let table = [
        HEAD,
        ["14/12/2026", "A", ">-10.00", ""],
        ["15/12/2026", "B", ">5.00", ""],
    ];
    let below = |lines: &[[&'static str; 4]]| read(&[page(&[&table[..], lines].concat())]);
    let pending = [
        ["Pending transactions", "", "", ""],
        ["16/12/2026", "PUB", ">-50.00", ""],
    ];
    assert_eq!(below(&pending), "unverified -10.00 +5.00, 1 pending");
    let upcoming = [
        ["Upcoming installments", "", "", ""],
        ["16/12/2026", "PHONE", ">-50.00", ""],
    ];
    assert_eq!(below(&upcoming), "unverified -10.00 +5.00, 1 pending");
    let rates = [
        ["", "Interest rates", "", ""],
        ["01/12/2026", "", ">3.50", ""],
    ];
    assert_eq!(below(&rates), "unverified -10.00 +5.00");
    // A table that says nothing about itself: an amount, or nothing, where the name should be.
    let plans = [["16/12/2026", "620.00", ">103.00", ""]];
    assert_eq!(below(&plans), "ask totalRows");
    let nameless = [["16/12/2026", "", ">103.00", ""]];
    assert_eq!(below(&nameless), "ask totalRows");
}

#[test]
fn a_file_without_names_is_asked_for_its_columns() {
    let text = "Date,Shop or person,Amount\n13/12/2026,Tea,-5.00\n14/12/2026,Bus,2.00\n";
    let reference = text.replace("Shop or person", "Check #");
    for text in [text, reference.as_str()] {
        assert_eq!(said(&csv(text), "bank USD", "{}"), "ask columns");
        let answer = r#"{"columns":{"date":0,"description":1,"amount":2}}"#;
        assert_eq!(
            said(&csv(text), "bank USD", answer),
            "unverified -5.00 +2.00"
        );
    }
}

#[test]
fn an_amount_can_reach_into_the_column_beside_it() {
    // Centred headings, and a long amount that starts below none of them.
    let table = pdf(&[vec![
        (40.0, 100.0, "Date"),
        (120.0, 100.0, "Description"),
        (320.0, 100.0, "Reference"),
        (427.0, 100.0, "Debit"),
        (550.0, 100.0, "Balance"),
        (40.0, 112.0, "14/12/2026"),
        (120.0, 112.0, "Shop"),
        (455.0, 112.0, ">50.00"),
        (590.0, 112.0, ">950.00"),
        (40.0, 124.0, "15/12/2026"),
        (120.0, 124.0, "Cash"),
        (456.0, 124.0, ">1,910,000.00"),
        (590.0, 124.0, ">-1,909,050.00"),
    ]]);
    assert_eq!(
        said(&table, "bank USD", "{}"),
        "verified -50.00 -1910000.00"
    );
}

#[test]
fn a_page_total_in_two_columns_is_no_payment() {
    let head = [
        (40.0, 100.0, "Date"),
        (120.0, 100.0, "Description"),
        (360.0, 100.0, ">Debit"),
        (450.0, 100.0, ">Credit"),
    ];
    let mut items = head.to_vec();
    items.extend([
        (40.0, 112.0, "14/12/2026"),
        (120.0, 112.0, "Shop"),
        (360.0, 112.0, ">100.00"),
        (120.0, 124.0, "Page total"),
        (360.0, 124.0, ">100.00"),
        (450.0, 124.0, ">0.00"),
        (120.0, 136.0, "Total"),
        (360.0, 136.0, ">100.00"),
        (450.0, 136.0, ">3.00"),
    ]);
    assert_eq!(said(&pdf(&[items]), "bank USD", "{}"), "unverified -100.00");
}

#[test]
fn real_dates_and_text_dates_in_one_sheet_are_refused() {
    // 12/01 became 12 January; 13/12 can't be one in that order and stayed text.
    let text = |real: &str| format!("{PLAIN}{real},A,-1.00\n13/12/2026,B,5.00\n");
    let found = said(&csv(&text("2026-01-12")), "bank USD", "{}");
    assert!(
        found.starts_with("mixed_dates: ") && found.contains("line 3"),
        "{found}"
    );
    // The 14th can't have been turned round.
    assert_eq!(
        said(&csv(&text("2026-12-14")), "bank USD", "{}"),
        "unverified +5.00 -1.00"
    );
}

#[test]
fn long_cells_are_cut_in_messages_and_names() {
    let long = "x".repeat(5000);
    let found = said(
        &csv(&format!("{PLAIN}13/12/2026,A,{long}\n")),
        "bank USD",
        "{}",
    );
    assert!(found.len() < 200, "{found}");
    let s = read_bank(&csv(&format!("{PLAIN}13/12/2026,{long},-1.00\n")));
    assert_eq!(s.rows[0].description.chars().count(), 501);
    assert_eq!(s.rows[0].cells[1].len(), 5000);
}

#[test]
fn a_date_above_its_amount_belongs_to_it() {
    let text =
        format!("{PLAIN}13/12/2026,Tea,\n,at the station,-5.00\n14/12/2026,Bus,\n,home,-2.00\n");
    assert_eq!(
        said(&csv(&text), "bank USD", "{}"),
        "unverified -5.00 -2.00"
    );
}

#[test]
fn the_start_balance_is_found_wherever_it_stands() {
    let rows = "13/12/2026,Tea,-5.00,95.00\n14/12/2026,Bus,-2.00,93.00\n";
    let turned = "14/12/2026,Bus,-2.00,93.00\n13/12/2026,Tea,-5.00,95.00\n";
    let head = "Date,Description,Amount,Balance\n";
    for text in [
        format!("Opening balance,100.00\n{head}{rows}"),
        format!("Balance as on 13/12/2026,100.00\n{head}{rows}"),
        format!("{head},Balance B/F,,100.00\n{rows}"),
        format!("{head}{rows}Balance from your last statement,100.00\n"),
        format!("{head}{turned},Balance brought forward,,100.00\n"),
        format!("{head}{turned}\"Beginning balance as of Dec 13, 2026\",100.00\n"),
    ] {
        let check = status(&read_bank(&csv(&text)));
        assert_eq!(
            (check.status, check.opening_confirmed),
            ("verified", true),
            "{text}"
        );
        // And it counts: with another one the first payment is wrong.
        let wrong = status(&read_bank(&csv(&text.replace("100.00", "105.00"))));
        assert_eq!(wrong.status, "held", "{text}");
    }
    // Something like a balance that zanto can't place: said, and not "checked".
    let s = read_bank(&csv(&format!(
        "Opening closing balance,77.00\n{head}{rows}"
    )));
    assert_eq!(s.check().status, "unverified");
    assert_eq!(
        s.notes,
        ["zanto doesn't understand this balance in the file: \"Opening closing balance 77.00\"."]
    );
}

#[test]
fn a_file_that_stops_in_the_middle_is_refused() {
    let head = "Date,Description,Debit,Credit,Balance\n";
    let good = "11/12/2026,Pay,,50.00,150.00\n12/12/2026,Tea,10.00,,140.00\n13/12/2026,Rent,20.00,,120.00\n14/12/2026,Car,5.00,,115.00\n";
    for cut in [
        "1",
        "15/1",
        "15/12/2026",
        "15/12/2026,Bu",
        "15/12/2026,Bus,1.0",
        "15/12/2026,Bus,1.00,",
        ",",
    ] {
        let found = said(&csv(&format!("{head}{good}{cut}")), "bank USD", "{}");
        assert_eq!(found, "cut_off: This file is not complete: line 6 stops in the middle. Download the file again.", "{cut}");
    }
    // Only the balance is missing: that is a whole payment, and the file isn't "checked".
    let found = said(
        &csv(&format!("{head}{good}15/12/2026,Bus,1.00,,")),
        "bank USD",
        "{}",
    );
    assert_eq!(found, "unverified +50.00 -10.00 -20.00 -5.00 -1.00");
    // The name first.
    let names = "Description,Date,Amount\nTea,13/12/2026,-5.00\nBus,14/12/2026,-2.00\n";
    for (cut, expected) in [
        ("Corner sh", "cut_off"),
        ("Corner shop,15", "cut_off"),
        ("End of statement", "unverified"),
    ] {
        let found = said(&csv(&format!("{names}{cut}")), "bank USD", "{}");
        assert!(found.starts_with(expected), "{cut}: {found}");
    }
    // A line below the table is no payment.
    for note in [
        "",
        "End of statement",
        "Closing balance,115.00",
        "Please check this statement within 30 days",
    ] {
        let found = said(&csv(&format!("{head}{good}{note}\n")), "bank USD", "{}");
        assert!(found.starts_with("verified"), "{note}: {found}");
    }
}

#[test]
fn a_column_that_nobody_understands_is_a_question() {
    all_say(&[
        (
            "another amount",
            "bank USD",
            "Date,Description,Amount,Gizmo\n13/12/2026,A,-1.00,4.50\n14/12/2026,B,2.00,3.20\n",
            "ask columns",
        ),
        (
            "only plus and minus",
            "bank USD",
            "Date,Description,Amount,Gizmo\n13/12/2026,A,1.00,-\n14/12/2026,B,2.00,+\n",
            "unverified -1.00 +2.00",
        ),
        (
            "points",
            "bank USD",
            "Date,Description,Amount,Reward Points\n13/12/2026,A,-1.00,4\n14/12/2026,B,2.00,3\n",
            "unverified -1.00 +2.00",
        ),
        (
            "nothing in it",
            "bank USD",
            "Date,Description,Amount,Gizmo\n13/12/2026,A,-1.00,0.00\n14/12/2026,B,2.00,\n",
            "unverified -1.00 +2.00",
        ),
    ]);
}

#[test]
fn an_answer_against_the_file_is_not_taken() {
    let year = "Statement period 01 Dec 2026 to 31 Dec 2026\nDate,Description,Amount\n13 Dec,A,-1.00\n14 Dec,B,-2.00\n";
    let s = answered(year, r#"{"year":2024}"#);
    assert!(
        s.rows.iter().all(|r| r.date.starts_with("2026")),
        "{:?}",
        s.rows
    );
    let style =
        "Date,Description,Amount,Balance\n13/12/2026,A,-1.250,8.750\n14/12/2026,B,-2.500,6.250\n";
    let read = |answer: &str| {
        let choices: Choices = serde_json::from_str(answer).unwrap();
        read(&csv(style), &choices, false, "KWD").unwrap()
    };
    assert_eq!(signed(&read("{}")), [-1250, -2500]);
}

#[test]
fn an_undated_amount_is_left_out_only_if_balances_say_so() {
    // All of one day, newest first, with its balance once: they are payments.
    let day = "Closing balance,70.00\nDate,Description,Amount,Balance\n14/12/2026,Tea,-5.00,70.00\n,Bus,-2.00,\n,Car,-9.00,\n";
    assert_eq!(read_bank(&csv(day)).asks, ["totalRows"]);
    let paid_back = "Date,Description,Amount,Status\n13/12/2026,A,-1.00,Completed\n14/12/2026,B,-2.00,Refunded\n";
    let count = |answer: &str| answered(paid_back, answer).rows.len();
    assert_eq!(
        (
            count(r#"{"takenBack":"skip"}"#),
            count(r#"{"takenBack":"import"}"#)
        ),
        (1, 2)
    );
    assert_eq!(read_bank(&csv(paid_back)).taken_back[0].description, "B");
}

#[test]
fn text_that_could_belong_to_two_payments_joins_none() {
    // The same distance everywhere, and a sentence below the table.
    let line = |y: f64, cells: [&'static str; 3]| {
        let places = [30.0, 100.0, 300.0];
        places
            .into_iter()
            .zip(cells)
            .filter(|(_, c)| !c.is_empty())
            .map(move |(x, c)| (x, y, c))
            .collect::<Vec<_>>()
    };
    let names = |note: &'static str| -> Vec<String> {
        let page = [
            line(40.0, ["Date", "Description", "Amount"]),
            line(52.0, ["13/12/2026", "Tea", "-5.00"]),
            line(64.0, ["", "Fern", ""]),
            line(76.0, ["14/12/2026", "Bus", "-2.00"]),
            line(88.0, ["", note, ""]),
        ];
        let s = read_bank(&pdf(&[page.concat()]));
        s.rows.into_iter().map(|r| r.description).collect()
    };
    assert_eq!(
        names("Please check this statement and tell us within 30 days"),
        ["Tea", "Bus"]
    );
    assert_eq!(names("Page 1 of 2"), ["Tea", "Bus"]);
    // Text below the last payment shows that it goes below.
    assert_eq!(names("Line 7"), ["Tea Fern", "Bus Line 7"]);
}

/// The balances show that the first one is a sum, but say nothing about the last one.
#[test]
fn a_line_below_the_last_balance_is_not_left_out_with_another() {
    let s = read_bank(&csv("Date,Description,Amount,Balance\n\
        01/12/2026,Shop A,-10.00,90.00\n\
        ,Total Fuel Shop,-10.00,\n\
        13/12/2026,Shop B,-5.00,85.00\n\
        ,Total Books Shop,-3.00,\n"));
    assert_eq!(s.asks, ["totalRows"]);
    assert_eq!(s.total_rows.len(), 2);
}

/// Under a title that says nothing about points, whole amounts can be payments.
#[test]
fn payments_below_a_title_are_asked_about() {
    let below = |title: &str| {
        read_bank(&csv(&format!(
            "Date,Description,Amount\n01/09/2026,Shop,-45.10\n14/09/2026,Diner,-12.90\n\
             {title}\n13/11/2026,Shop,-120\n"
        )))
    };
    let s = below("Zorbia");
    assert_eq!((s.asks, s.total_rows.len()), (vec!["totalRows"], 1));
    let s = below("Reward points");
    assert_eq!((s.asks, s.rows.len()), (vec![], 2));
}

/// Its own title says that a line is about the table below it.
#[test]
fn the_title_of_the_next_table_is_no_name() {
    let s = read_bank(&csv("Date,Description,Amount\n\
        01/12/2026,Shop,-45.10\n,Second line,\n\
        14/12/2026,Diner,-12.90\n,Zorbia plan,\n\
        Date,Shop,Reward points\n14/12/2026,Diner,12\n"));
    let names: Vec<&str> = s.rows.iter().map(|r| r.description.as_str()).collect();
    assert_eq!(names, ["Shop Second line", "Diner"]);
    assert!(s.notes.iter().any(|n| n == INCOMPLETE_NAMES));
}

/// The balance beside the first payment follows from nothing, so it proves no fee.
#[test]
fn a_fee_on_the_first_payment_is_asked_about() {
    let read = |start: &str| {
        read_bank(&csv(&format!(
            "{start}Date,Description,Amount,Fee,Balance\n\
             01/12/2026,Shop,-10.00,1.00,89.00\n13/12/2026,Diner,-5.00,0.00,84.00\n"
        )))
    };
    assert_eq!(read("").asks, ["feeInside"]);
    assert_eq!(read("Opening balance,100.00\n").asks, Vec::<&str>::new());
}

/// A browser prints the day and the title of the page above it.
#[test]
fn the_header_of_a_browser_is_not_reported() {
    let page = |top: [&'static str; 2]| {
        let mut cells = vec![(20.0, 20.0, top[0]), (240.0, 20.0, top[1])];
        cells.extend([
            (40.0, 60.0, "Date"),
            (140.0, 60.0, "Description"),
            (400.0, 60.0, "Amount"),
            (40.0, 80.0, "13/12/2026"),
            (140.0, 80.0, "Shop"),
            (400.0, 80.0, "-45.10"),
        ]);
        cells
    };
    let header = ["21/12/2026, 10:12", "My test bank"];
    let s = read_bank(&pdf(&[page(header), page(header)]));
    assert_eq!((s.rows.len(), s.notes), (2, vec![]));
}

/// "Purchases" at the top of a page is a heading, or the end of the name on the page before.
#[test]
fn a_heading_at_the_top_of_a_page_may_be_a_name() {
    let row = |y: f64, name: &'static str, amount: &'static str| {
        vec![
            (40.0, y, "13/12/2026"),
            (140.0, y, name),
            (400.0, y, amount),
        ]
    };
    let head = vec![
        (40.0, 60.0, "Date"),
        (140.0, 60.0, "Description"),
        (400.0, 60.0, "Amount"),
    ];
    let first = [head, row(80.0, "Shop", "-45.10")].concat();
    let next = [
        vec![(140.0, 40.0, "Purchases")],
        row(60.0, "Diner", "-12.90"),
    ]
    .concat();
    let s = read_bank(&pdf(&[first, next]));
    assert_eq!(s.notes, [INCOMPLETE_NAMES]);
}

/// The balances fit without it, but it stands between payments: the other one can be wrong.
#[test]
fn an_undated_amount_between_payments_is_asked_about() {
    let s = read_bank(&csv("Opening balance,100.00\nClosing balance,90.00\n\
        Date,Description,Amount,Balance\n\
        13/12/2026,Tea,-9.40,\n\
        ,Kiosk,-0.30,\n\
        ,Diner,-0.60,90.00\n"));
    assert_eq!(s.asks, ["totalRows"]);
    assert_eq!(s.total_rows[0].description, "Kiosk");
}

/// "7.08" of an amount looks like a day, and its balance is one that nothing explains.
#[test]
fn an_amount_printed_into_the_date_is_not_lost() {
    type Cells = &'static [(f64, f64, &'static str)];
    let lines: [(f64, Cells); 10] = [
        (
            64.0,
            &[(30.0, 236.0, "Statement period 08 Nov 2026 to 12 Nov 2026")],
        ),
        (
            88.0,
            &[
                (107.0, 172.0, "Amount (USD)"),
                (178.0, 245.0, "Date of posting"),
                (291.0, 322.0, "Details"),
                (436.0, 512.0, "Running Balance"),
            ],
        ),
        (
            100.0,
            &[
                (136.0, 228.0, "7.08 DR 11/12/2026"),
                (291.0, 370.0, "Fern Diner"),
                (484.0, 523.0, "1,683.63"),
            ],
        ),
        (111.0, &[(291.0, 389.0, "Harbour Street")]),
        (122.0, &[(291.0, 358.0, "Zorbia")]),
        (
            134.0,
            &[
                (125.0, 228.0, "123.30 DR 11/08/2026"),
                (291.0, 394.0, "Book Shop"),
                (484.0, 523.0, "1,690.71"),
            ],
        ),
        (145.0, &[(291.0, 360.0, "Old Town")]),
        (
            157.0,
            &[
                (125.0, 172.0, "787.02 CR"),
                (291.0, 366.0, "Salary"),
                (484.0, 523.0, "1,814.01"),
            ],
        ),
        (
            169.0,
            &[(30.0, 89.0, "Start balance"), (290.0, 329.0, "1,026.99")],
        ),
        (181.0, &[(56.0, 154.0, "Thank you")]),
    ];
    let line = |(i, (y, cells)): (usize, &(f64, Cells))| Line {
        page: 1,
        number: i as u32 + 1,
        y: *y,
        size: 9.0,
        cells: cells
            .iter()
            .map(|(x0, x1, text)| Cell {
                text: text.to_string(),
                x0: *x0,
                x1: *x1,
            })
            .collect(),
    };
    let table = Table {
        lines: lines.iter().enumerate().map(line).collect(),
        is_pdf: true,
        typed_numbers: false,
    };
    let answers = r#"{"dayFirst":false,"year":2026}"#;
    assert_eq!(
        said(&table, "bank USD", answers).split(':').next(),
        Some("unreadable_rows")
    );
}

/// Its balance says that money went out, but the file doesn't say how much.
#[test]
fn a_payment_of_nothing_with_another_balance_is_not_lost() {
    let text =
        "Opening balance,100.00\nDate,Description,Amount,Balance\n12/13/2026,Tea,-5.00,95.00\n12/14/2026,Bus,0.00,95.00\n";
    assert_eq!(said(&csv(text), "bank USD", "{}"), "verified -5.00");
    let text = text.replace("Bus,0.00,95.00", "Bus,0.00,88.00");
    let found = said(&csv(&text), "bank USD", "{}");
    assert_eq!(found.split(':').next(), Some("unreadable_rows"));
}
