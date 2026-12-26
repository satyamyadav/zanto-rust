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
    read(table, &Choices::default(), false, 2).unwrap()
}

fn read_card(table: &Table) -> Statement {
    read(table, &Choices::default(), true, 2).unwrap()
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
    assert_eq!(read_card(&no_balance).asks, ["unsigned_is"]);
    let choices = Choices {
        unsigned_is: Some("in".into()),
        ..Default::default()
    };
    let s = read(&no_balance, &choices, true, 2).unwrap();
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
    assert_eq!(read_bank(&nothing).asks, ["unsigned_is"]);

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
    assert_eq!(read_bank(&csv(table)).asks, ["day_first"]);
    for (day_first, date) in [(true, "2026-12-01"), (false, "2026-01-12")] {
        let choices = Choices {
            day_first: Some(day_first),
            ..Default::default()
        };
        assert_eq!(
            read(&csv(table), &choices, false, 2).unwrap().rows[0].date,
            date
        );
    }
    let s = read_bank(&csv(&format!("From 01/12/2026 to 31/12/2026\n{table}")));
    assert_eq!(s.rows[0].date, "2026-12-01");
    let mixed = read(
        &csv("Date,Description,Amount\n13/12/2026,Tea,-5\n12/13/2026,Tea,-5\n"),
        &Choices::default(),
        false,
        2,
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
        days(&read(&csv(table), &choices, false, 2).unwrap()),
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
        read(&dinar, &Choices::default(), false, 3).unwrap().asks,
        ["decimal"]
    );
    let choices = Choices {
        decimal: Some('.'),
        ..Default::default()
    };
    assert_eq!(
        read(&dinar, &choices, false, 3).unwrap().rows[0].amount,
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
        2,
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
    let refused = |text: &str| read(&csv(text), &Choices::default(), false, 2).unwrap_err();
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
    assert_eq!(
        read(&pdf(&[page(">CR")]), &Choices::default(), true, 2)
            .unwrap_err()
            .code,
        "unreadable_rows"
    );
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
