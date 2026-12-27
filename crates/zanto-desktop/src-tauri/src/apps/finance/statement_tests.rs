//! Made-up statements only: no real bank, name or number.

use super::*;
use zanto_core::tools::docs::parse_table::read_table;

include!("../../../../../zanto-core/src/tools/docs/testdata/make_pdf.rs");

type Got = (String, String, i64, Option<&'static str>);

fn csv(text: &str) -> Table {
    read_table("s.csv", text.as_bytes(), None).unwrap()
}

fn pdf(pages: &[Vec<(f64, f64, &str)>]) -> Table {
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
    check_rows(s.opening, s.closing, &s.rows)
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
        (40.0, 75.0, "Opening balance: AED 45,000.00"),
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
    let s = read_card(&csv(minus_is_payment));
    assert_eq!(
        (s.used.unsigned_is.as_deref(), status(&s).status),
        (Some("out"), "verified")
    );

    // Here purchases are negative, and so is the balance.
    let minus_is_purchase = "Date,Details,Amount,Balance\n02 Dec 2026,Shop,-80.00,-180.00\n05 Dec 2026,Payment,100.00,-80.00\n";
    let s = read_card(&csv(minus_is_purchase));
    assert_eq!(rows(&s)[0], row("2026-12-02", "Shop", 8_000, "out"));
    assert_eq!(
        (status(&s).status, status(&s).end),
        ("verified", Some(-8_000))
    );

    let no_balance =
        csv("Date,Details,Amount\n02 Dec 2026,Shop,-80.00\n05 Dec 2026,Payment,100.00\n");
    assert_eq!(read_card(&no_balance).asks, ["unsignedIs"]);
    let choices = Choices {
        unsigned_is: Some("in".into()),
        ..Default::default()
    };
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

    // Dinar have three decimals: 1.234 could be 1234.
    let dinar = csv("Date,Description,Amount\n13/12/2026,Tea,-1.234\n");
    assert_eq!(
        read(&dinar, &Choices::default(), false, "KWD")
            .unwrap()
            .asks,
        ["decimal"]
    );
    let choices = Choices {
        decimal: Some('.'),
        ..Default::default()
    };
    assert_eq!(
        read(&dinar, &choices, false, "KWD").unwrap().rows[0].amount,
        1_234
    );
}

#[test]
fn a_table_without_a_header_is_mapped_by_hand() {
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
    let s = read_bank(&table);
    assert_eq!(
        (s.asks.as_slice(), s.columns.len()),
        (["columns"].as_slice(), 5)
    );
    assert_eq!(
        s.sample[1],
        ["14/12/2026", "Pay", "", "1,000.00", "1,094.75"]
    );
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
    let s = read_bank(&csv("Statement date,Credit limit,Minimum amount\n31/12/2026,\"5,000.00\",50.00\nDate,Description,Amount\n13/12/2026,Tea,-5\n"));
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
    assert_eq!(rows(&read_card(&pdf(&[page(">shop")]))).len(), 1);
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
    let s = read_bank(&csv(text));
    assert_eq!(signed(&s), [-5_000, -150, -500]);
    let positions: Vec<usize> = s.rows.iter().map(|r| r.position).collect();
    assert_eq!(positions, [0, 1, 2], "each can be named on its own");
}

#[test]
fn only_booked_payments_count() {
    let text = "Date,Description,Amount,Status\n2026-11-13,Tea,-5.00,Completed\n2026-11-14,Bus,-2.00,Pending\n2026-11-15,Film,-9.00,Cancelled\n2026-11-16,Gas,-30.00,COMPLETED\n";
    let s = read_bank(&csv(text));
    assert_eq!((signed(&s), s.pending), (vec![-500, -3_000], 2));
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
            (vec!["otherCurrency"], vec!["EUR".to_string()])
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
    assert_eq!(read_bank(&csv(header)).asks, ["otherCurrency"]);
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
    let unclear = text("Total", ["", "", ""]);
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
    // Nothing proves the first row.
    let first = "Date,Description,Amount,Balance\n2026-11-12,Total Energies,-7.00,95.00\n2026-11-13,Tea,-5.00,90.00\n2026-11-14,Bus,-2.00,88.00\n";
    assert_eq!(read_bank(&csv(first)).asks, ["totalRows"]);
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
            after_balance: None,
        };
        let currency = ["", "USD", "KWD", "JPY"][next(4)];
        if let Ok(s) = read(&table, &choices, next(2) == 0, currency) {
            check_rows(s.opening, s.closing, &s.rows);
        }
    }
}

#[test]
fn a_huge_table_is_refused_quickly() {
    let start = std::time::Instant::now();
    let refused = |text: &str| {
        read(&csv(text), &Choices::default(), false, "USD")
            .map(|_| ())
            .unwrap_err()
            .code
    };
    let text = format!(
        "Date,Description,Amount\n2026-11-13,Tea,-5.00\n{}",
        ",more,\n".repeat(MAX_LINES)
    );
    assert_eq!(refused(&text), "too_many_rows");
    let largest = "2026-11-13,Tea,-9999999999999.99,9999999999999.99\n";
    let text = |n: usize| format!("Date,Description,Amount,Fee\n{}", largest.repeat(n));
    let s = read_bank(&csv(&text(MAX_ROWS / 2)));
    assert_eq!((s.rows.len(), status(&s).status), (MAX_ROWS, "unverified"));
    assert_eq!(refused(&text(MAX_ROWS / 2 + 1)), "too_many_rows");
    // As many columns that could be the amount as fit in a line.
    let wide = |cell: &str, columns: usize| format!(",{cell}").repeat(columns);
    let text = format!(
        "Date,Description{}\n{}",
        wide("Amount", 900),
        format!("2026-11-13,Tea{}\n", wide("-5.00", 900)).repeat(100)
    );
    let s = read_bank(&csv(&text));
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
    assert_eq!(read_bank(&table).rows.len(), 1);
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}
