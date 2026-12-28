//! Made-up statements in layouts chosen by dice, whole and broken, with the truth known: whatever
//! the layout, a file that is read wrong is never "checked".
//! More of them: `ZANTO_FILES=20000 ZANTO_SEED=7 cargo test -p zanto-desktop random_`.

use super::tests::{csv, pdf};
use super::*;

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
    fn percent(&mut self, n: usize) -> bool {
        self.below(100) < n
    }
}

type Day = (i64, i64, i64);

#[derive(Clone, Debug)]
struct Payment {
    at: usize,
    day: Day,
    /// Each printed line of its name. The words belong to no other payment.
    name: Vec<String>,
    /// So many lines of it are no words of a heading.
    lines: usize,
    /// With its fee.
    net: i64,
    fee: i64,
    balance: i64,
    shows_balance: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Harm {
    None,
    Lost(usize),
    Twice(usize),
    Amount(usize),
    Turned(usize),
    Balance(usize),
    Start,
    End,
    Cut,
    /// The first or last page of a PDF is missing.
    Page(bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Style {
    TwoColumns,
    Signed,
    Marked,
    Suffix,
    Brackets,
    MinusBehind,
    OnlyBalance,
}

struct File {
    text: String,
    table: Table,
    truth: Vec<Payment>,
    start: Option<i64>,
    end: Option<i64>,
    has_balances: bool,
    is_card: bool,
    /// Without a sign it is this: "in" or "out".
    plain: &'static str,
    /// The amounts contain the fees.
    fee_inside: bool,
    harm: Harm,
    /// The year of the newest payment.
    year: i64,
    comma: bool,
    day_first: bool,
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Names that sound like something else: a sum, a balance, points, a rate.
const REAL_NAMES: [&str; 16] = [
    "SERVICE FEE",
    "INTEREST",
    "INTEREST PAID",
    "CASH WITHDRAWAL",
    "CARD PAYMENT",
    "CASHBACK 1%",
    "REWARDS CLUB",
    "TOTAL ENERGIES",
    "POINTS SHOP",
    "BALANCE YOGA",
    "NEW BALANCE STORE 1042",
    "AVAILABLE NOW LTD",
    "PURCHASE POINT PETROL",
    "LIMIT BREAK GYM",
    "MEMBERSHIP FEE FOR THE CARD IN 2026",
    "CARD PAYMENT TO THE BIG STORE IN LONDON GB",
];

/// Two files with the same layout dice look the same, and hold other payments.
fn make(seed: u64) -> File {
    make_with(&mut Dice(seed), &mut Dice(seed.rotate_left(17)))
}

fn make_with(dice: &mut Dice, layout: &mut Dice) -> File {
    // ---- the truth ----
    let count = 3 + dice.below(10);
    let start = dice.one(&[100_000, 52_317, 0, 1_234_567, -20_000]) + dice.below(9_999) as i64;
    let mut day: Day = (2026, 1 + dice.below(12) as i64, 1 + dice.below(8) as i64);
    let mut balance = start;
    let mut truth: Vec<Payment> = Vec::new();
    // Words that are headings elsewhere. In the first column nobody could tell.
    let has_headings = layout.percent(15);
    let has_real_names = layout.percent(25);
    let most_lines = layout.one(&[1, 1, 2, 3]);
    for i in 0..count {
        day.2 += dice.one(&[0, 0, 1, 2, 4]);
        if day.2 > 28 {
            day = (day.0 + i64::from(day.1 == 12), day.1 % 12 + 1, 1);
        }
        let size = dice.one(&[900, 9_900, 90_000, 400_000]);
        let mut net = 1 + dice.below(size) as i64;
        if dice.percent(10) {
            net = (net / 100 + 1) * 100;
        }
        if dice.percent(65) {
            net = -net;
        }
        // The same payment twice.
        if let Some(last) = truth.last().filter(|_| dice.percent(12)) {
            (day, net) = (last.day, last.net);
        }
        balance += net;
        let id = char::from(b'A' + i as u8);
        let lines = 1 + dice.below(most_lines);
        let word = ["ZORB", "FIZZ", "GLUG", "PLONK", "BLAT"];
        let name = (0..lines).map(|_| {
            let more = if dice.percent(30) {
                format!(" 4{}7", dice.below(900))
            } else {
                String::new()
            };
            format!("{}{id} {}{id}{more}", dice.one(&word), dice.one(&word))
        });
        let mut name: Vec<String> = name.collect();
        if has_real_names && dice.percent(60) {
            name[0] = dice.one(&REAL_NAMES).to_string();
        }
        if has_headings && dice.percent(40) {
            let words = [
                "Interest rates",
                "Fees",
                "Purchases",
                "Upcoming payments",
                "Credits",
            ];
            name.push(dice.one(&words).to_string());
        }
        truth.push(Payment {
            at: i,
            day,
            name,
            lines,
            net,
            fee: 0,
            balance,
            shows_balance: true,
        });
    }

    // ---- what goes wrong ----
    let which = dice.below(count);
    let harm = dice.below(21);
    let wrong = dice.one(&[1, 9, 100, 990, -90]);

    // ---- the layout ----
    let dice = layout;
    let is_pdf = dice.percent(50);
    let style = dice.one(&[
        Style::TwoColumns,
        Style::TwoColumns,
        Style::Signed,
        Style::Signed,
        Style::Marked,
        Style::Suffix,
        Style::Brackets,
        Style::MinusBehind,
        Style::OnlyBalance,
    ]);
    let is_card = dice.percent(25);
    // Without words for it nobody can tell, and zanto asks.
    let says_card = is_card && dice.percent(70);
    // A card prints what is owed, or what the user has. Its amounts are changes of one of them.
    let owed = if says_card || is_card && dice.percent(60) {
        -1
    } else {
        1
    };
    let turned = if is_card && style == Style::Signed && dice.percent(60) {
        -1
    } else {
        1
    };
    let balances = dice.below(10); // 0-1: none, 2-3: once a day, else all
    let has_balances = balances > 1 || style == Style::OnlyBalance;
    if (2..4).contains(&balances) {
        for i in 0..count - 1 {
            truth[i].shows_balance = truth[i].day != truth[i + 1].day;
        }
    }
    let newest_first = dice.percent(40);
    let date_style = dice.below(6);
    let has_year = date_style != 5;
    let comma = dice.percent(15);
    let sign = dice.one(&["", "", "", "$"]);
    let group = dice.one(&[true, true, false]);
    let number = move |v: i64| {
        let whole = (v.abs() / 100).to_string();
        let mut out = String::new();
        for (i, c) in whole.chars().enumerate() {
            if group && i > 0 && (whole.len() - i).is_multiple_of(3) {
                out.push(if comma { '.' } else { ',' });
            }
            out.push(c);
        }
        format!("{out}{}{:02}", if comma { ',' } else { '.' }, v.abs() % 100)
    };
    let signed = move |v: i64| format!("{}{sign}{}", if v < 0 { "-" } else { "" }, number(v));
    let date = move |(y, m, d): Day| {
        let month = MONTHS[m as usize - 1];
        match date_style {
            0 => format!("{d:02}/{m:02}/{y}"),
            1 => format!("{m:02}/{d:02}/{y}"),
            2 => format!("{y}-{m:02}-{d:02}"),
            3 => format!("{d:02} {month} {y}"),
            4 => format!("{month} {d}, {y}"),
            _ => format!("{d:02} {month}"),
        }
    };
    let marks = dice.one(&[
        ("DR", "CR"),
        ("D", "C"),
        ("-", "+"),
        ("Debit", "Credit"),
        ("", "CR"),
    ]);
    // With an empty column for the marks of the payments, the only marks are those of the balance.
    let is_silent = marks.0.is_empty() && truth.iter().all(|p| p.net < 0);
    let balance_mark = dice.percent(12) && !is_card && style != Style::OnlyBalance && !is_silent;
    let zeros = dice.percent(20);

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Col {
        Date,
        ValueDate,
        Name,
        Number,
        Points,
        Status,
        Fee,
        Out,
        In,
        Amount,
        Mark,
        Balance,
        BalanceMark,
    }
    let mut columns = vec![Col::Date];
    if dice.percent(25) {
        columns.push(Col::ValueDate);
    }
    columns.push(Col::Name);
    let has_status = dice.percent(12);
    if has_status {
        columns.push(Col::Status);
    }
    if dice.percent(25) {
        columns.push(Col::Number);
    }
    if dice.percent(12) {
        columns.push(Col::Points);
    }
    match style {
        Style::TwoColumns if dice.percent(50) => columns.extend([Col::Out, Col::In]),
        Style::TwoColumns => columns.extend([Col::In, Col::Out]),
        Style::Marked => columns.extend([Col::Amount, Col::Mark]),
        Style::Signed if !is_card && dice.percent(15) => columns.extend([Col::Amount, Col::Fee]),
        _ => columns.push(Col::Amount),
    }
    if dice.percent(20) {
        for i in (1..columns.len()).rev() {
            columns.swap(i, dice.below(i + 1));
        }
        if has_headings && columns[0] == Col::Name {
            columns.reverse();
        }
    }
    if has_balances {
        columns.push(Col::Balance);
        if balance_mark {
            columns.push(Col::BalanceMark);
        }
    }
    let mut head = |c: Col| {
        let names = match c {
            Col::Date => "Date|Transaction Date|Posting Date|Txn Date|Date of posting",
            Col::ValueDate => "Value Date|Value Dt",
            Col::Name => "Description|Details|Narration|Particulars|Payee|Transaction Details",
            Col::Number => "Ref No.|Cheque No.|Reference|Sr.No.|Seq",
            Col::Points => "Reward Points|Points|Units",
            Col::Status => "Status|State",
            Col::Fee => "Fee",
            Col::Out => "Debit|Withdrawals|Money out|Paid out|Debit Amount",
            Col::In => "Credit|Deposits|Money in|Paid in|Credit Amount",
            Col::Amount => "Amount|Transaction Amount|Amount(in Rs)|Amount (USD)",
            Col::Mark => "Dr/Cr|Type|Sign|BillingAmountSign|Debit / Credit|Direction|Flag",
            Col::Balance => "Balance|Running Balance|Closing Balance|Balance (USD)",
            Col::BalanceMark => "Dr/Cr|Cr/Dr|Sign|",
        };
        dice.one(&names.split('|').collect::<Vec<_>>()).to_string()
    };
    let header: Vec<String> = columns.iter().map(|c| head(*c)).collect();

    let harm = match harm {
        0..=8 => Harm::None,
        9 | 10 => Harm::Lost(which),
        11 | 12 => Harm::Twice(which),
        13 | 14 => Harm::Amount(which),
        15 => Harm::Turned(which),
        16 => Harm::Balance(which),
        17 => Harm::Start,
        18 => Harm::End,
        19 if is_pdf => Harm::Page(which.is_multiple_of(2)),
        _ if is_pdf => Harm::None,
        _ => Harm::Cut,
    };
    let fee_inside = dice.percent(50);
    let has_fee = columns.contains(&Col::Fee) && harm == Harm::None;
    for p in truth.iter_mut().filter(|p| has_fee && p.net < -300) {
        p.fee = [0, 125][dice.below(2)];
    }
    let mut printed = truth.clone();
    match harm {
        Harm::Lost(i) => drop(printed.remove(i)),
        Harm::Twice(i) => printed.insert(i, printed[i].clone()),
        Harm::Amount(i) => {
            printed[i].net += if printed[i].net.abs() > 990 {
                wrong
            } else {
                printed[i].net
            }
        }
        Harm::Turned(i) => printed[i].net = -printed[i].net,
        Harm::Balance(i) => printed[i].balance += wrong,
        _ => {}
    }
    // After the harm, which counts the payments. Never paid: it stands in the file, and its balance is the one before.
    if has_status && !has_balances {
        let mut never = truth[0].clone();
        (never.name, never.lines, never.net) = (vec!["NEVER PAID".to_string()], 1, -777);
        printed.insert(dice.below(count).min(printed.len()), never);
    }

    // ---- the lines: cells of the table, or text of its own ----
    let mut lines: Vec<(Vec<String>, bool)> = Vec::new(); // (cells, belongs to the line above)
    let (first, last) = (truth[0].day, truth[count - 1].day);
    let free = |cells: &[&str]| -> (Vec<String>, bool) {
        (cells.iter().map(|c| c.to_string()).collect(), false)
    };
    let in_table = |label: &str, value: &str| -> (Vec<String>, bool) {
        let place = |c: &Col| match c {
            Col::Name => label.to_string(),
            Col::Balance => value.to_string(),
            Col::Amount if !has_balances => value.to_string(),
            _ => String::new(),
        };
        (columns.iter().map(place).collect(), false)
    };
    let can_hold = has_balances || columns.contains(&Col::Amount);
    let mut label = |labels: &str, day: Day| {
        let label = dice.one(&labels.split('|').collect::<Vec<_>>());
        label.replace('@', &date(day))
    };
    let start_label = label("Opening balance|Balance brought forward|Previous balance|Beginning balance as of @|Balance as on @|Balance B/F|Start balance|Your balance at the start|Balance at the beginning of the period|Balance from your last statement|Old balance|Opening Bal.", first);
    let end_label = label("Closing balance|Balance carried forward|New balance|Ending balance as of @|Balance as on @|Balance C/F|End balance|Your balance at the end|Balance at the end of the period|Current balance", last);
    let start_place = dice.below(4); // 0: none, 1: above, 2: a line of the table, 3: below
    let end_place = dice.below(4);
    let start_value = signed(owed * start + if harm == Harm::Start { wrong } else { 0 });
    let end_value = signed(owed * balance + if harm == Harm::End { wrong } else { 0 });
    let own = |place: usize| place == 1 || place == 3 || (place == 2 && !can_hold);
    if dice.percent(60) {
        lines.push(free(&["Bank of Zorbia"]));
    }
    if !has_year || dice.percent(30) {
        let with_year = |(y, m, d): Day| format!("{d:02} {} {y}", MONTHS[m as usize - 1]);
        lines.push(free(&[&format!(
            "Statement period {} to {}",
            with_year(first),
            with_year(last)
        )]));
    }
    if own(start_place) && start_place != 3 {
        lines.push(free(&[&start_label, &start_value]));
    }
    if own(end_place) && end_place != 3 {
        lines.push(free(&[&end_label, &end_value]));
    }
    if says_card {
        lines.push(free(&["Minimum payment due", "25.00"]));
    }
    lines.push(free(&[]));
    // Not booked yet, in a section of its own above or below the payments.
    let pending = dice.below(12); // 0: above, 1: below
    let later_title = dice.one(&["Pending transactions", "Pending"]);
    let later = |lines: &mut Vec<(Vec<String>, bool)>| {
        lines.push(free(&[later_title]));
        lines.push((header.clone(), false));
        for value in [-1_250, -333] {
            let place = |c: &Col| match c {
                Col::Date | Col::ValueDate => date(last),
                Col::Name => "WRONGLATER".to_string(),
                Col::Out => number(value),
                Col::Amount => signed(turned * value),
                Col::Mark => marks.0.to_string(),
                _ => String::new(),
            };
            lines.push((columns.iter().map(place).collect(), false));
        }
    };
    if pending == 0 {
        later(&mut lines);
        lines.push(free(&["Booked transactions"]));
    }
    lines.push((header.clone(), false));
    // Lines of the payments, and the balance after them.
    let mut rows: Vec<Vec<(Vec<String>, bool)>> = Vec::new();
    let mut after: Vec<i64> = Vec::new();
    if start_place == 2 && can_hold {
        rows.push(vec![in_table(&start_label, &start_value)]);
        after.push(start);
    }
    let above = if is_pdf { dice.below(3) } else { 0 }; // lines of the name above its payment
    let once_a_day = dice.percent(20);
    let mut last_day = None;
    let shown: Vec<&Payment> = printed.iter().collect();
    for (i, p) in shown.iter().enumerate() {
        let at = above.min(p.lines - 1);
        let value = |c: &Col| match c {
            Col::Date => {
                let again = if newest_first {
                    shown.get(i + 1).is_some_and(|n| n.day == p.day)
                } else {
                    last_day == Some(p.day)
                };
                if once_a_day && again {
                    String::new()
                } else {
                    date(p.day)
                }
            }
            Col::ValueDate => date(p.day),
            Col::Name => p.name[at].clone(),
            Col::Number => format!("{}", 1000 + 37 * i),
            Col::Points => format!("{}", i * 3 % 7),
            Col::Status if p.name[0] == "NEVER PAID" => "Declined".to_string(),
            Col::Status => "Completed".to_string(),
            Col::Fee => number(p.fee),
            Col::Out if p.net < 0 => signed(-p.net),
            Col::In if p.net > 0 => signed(p.net),
            Col::Out | Col::In => {
                if zeros {
                    number(0)
                } else {
                    String::new()
                }
            }
            Col::Amount => match style {
                Style::Signed if fee_inside => signed(turned * p.net),
                Style::Signed => signed(turned * (p.net + p.fee)),
                Style::Suffix => {
                    format!("{} {}", number(p.net), if p.net < 0 { "DR" } else { "CR" })
                }
                Style::Brackets if p.net < 0 => format!("({})", number(p.net)),
                Style::MinusBehind if p.net < 0 => format!("{}-", number(p.net)),
                _ => number(p.net),
            },
            Col::Mark => if p.net < 0 { marks.0 } else { marks.1 }.to_string(),
            Col::Balance if !p.shows_balance => String::new(),
            Col::Balance if balance_mark => number(p.balance),
            Col::Balance => signed(owed * p.balance),
            Col::BalanceMark if !p.shows_balance => String::new(),
            Col::BalanceMark => if p.balance < 0 { "DR" } else { "CR" }.to_string(),
        };
        let own_line: Vec<String> = columns.iter().map(value).collect();
        last_day = Some(p.day);
        let part = |(k, text): (usize, &String)| {
            let cells = columns.iter().map(|c| {
                if *c == Col::Name {
                    text.clone()
                } else {
                    String::new()
                }
            });
            if k == at {
                (own_line.clone(), k > 0)
            } else {
                (cells.collect(), k > 0)
            }
        };
        rows.push(p.name.iter().enumerate().map(part).collect());
        after.push(p.balance);
    }
    if end_place == 2 && can_hold {
        rows.push(vec![in_table(&end_label, &end_value)]);
        after.push(balance);
    }
    if newest_first {
        rows.reverse();
    }
    let has_pages = is_pdf && (dice.percent(35) || matches!(harm, Harm::Page(_)));
    let page_break = has_pages.then(|| dice.below(rows.len()));
    // The balance at the end of a page, and once more on the next one.
    let is_carried = has_balances && !newest_first && dice.percent(30);
    // The second page has its columns in another order. One without a heading nobody could find.
    let is_mixed = dice.percent(12) && header.iter().all(|h| !h.is_empty());
    let mut breaks = Vec::new();
    for (i, mut row) in rows.into_iter().enumerate() {
        if page_break == Some(i) {
            // Some names go on at the top of the next page.
            if above == 0 && !has_headings && dice.percent(50) {
                lines.push(row.remove(0));
            }
            let carried = i.checked_sub(1).filter(|_| is_carried).map(|i| after[i]);
            let carried = carried.map(|b| signed(owed * b));
            if let Some(b) = &carried {
                lines.push(in_table("Balance carried forward", b));
            }
            lines.push(free(&["Page 1 of 2"]));
            breaks.push(lines.len());
            if dice.percent(70) || is_mixed {
                lines.push((header.clone(), false));
            }
            if let Some(b) = &carried {
                lines.push(in_table("Balance brought forward", b));
            }
        }
        lines.extend(row);
    }
    let rows_end = lines.len();
    if dice.percent(20) && style == Style::TwoColumns {
        let sum = |out: bool| {
            printed
                .iter()
                .filter(|p| (p.net < 0) == out)
                .map(|p| p.net.abs())
                .sum::<i64>()
        };
        let place = |c: &Col| match c {
            Col::Name => "Total".to_string(),
            Col::Out => number(sum(true)),
            Col::In => number(sum(false)),
            _ => String::new(),
        };
        lines.push((columns.iter().map(place).collect(), false));
    }
    if pending == 1 && harm != Harm::Cut {
        later(&mut lines);
    }
    if own(start_place) && start_place == 3 {
        lines.push(free(&[&start_label, &start_value]));
    }
    if own(end_place) && end_place == 3 {
        lines.push(free(&[&end_label, &end_value]));
    }
    // A table of its own below the payments.
    if dice.percent(15) && harm != Harm::Cut {
        let mut row = |cells: [&str; 3]| {
            let place = |(c, col): (usize, &Col)| match (c, col) {
                (0, _) => cells[0].to_string(),
                (_, Col::Name) => cells[1].to_string(),
                (_, Col::Amount | Col::Out) => cells[2].to_string(),
                _ => String::new(),
            };
            lines.push((columns.iter().enumerate().map(place).collect(), false));
        };
        row(["Reward points earned", "", ""]);
        row(["Date", "Shop", "Points"]);
        row([&date(first), "WRONGSHOP", "45"]);
        row([&date(last), "WRONGSHOP", "12"]);
    }
    if dice.percent(50) {
        lines.push(free(&[
            "WRONGNOTE Please look at this statement and tell us within 30 days",
        ]));
    }

    if page_break.is_some() && (dice.percent(50) || matches!(harm, Harm::Page(_))) {
        lines.push(free(&["Page 2 of 2"]));
    }

    // ---- the file ----
    let quote = |c: &String| match c.contains([',', '"']) {
        true => format!("\"{c}\""),
        false => c.clone(),
    };
    let mut text: String = lines
        .iter()
        .map(|(cells, _)| cells.iter().map(quote).collect::<Vec<_>>().join(",") + "\n")
        .collect();
    if harm == Harm::Cut {
        let whole: Vec<&str> = text.lines().take(rows_end).collect();
        let whole = whole.join("\n");
        let from = whole.trim_end().rfind('\n').unwrap() + 1;
        text = whole[..from + dice.below(whole.len() - from)].to_string();
    }
    let table = if is_pdf {
        let is_right = |c: Col| [Col::Out, Col::In, Col::Amount, Col::Balance].contains(&c);
        let column_gap = dice.one(&[8.0, 14.0, 30.0]);
        let mut order: Vec<usize> = (0..columns.len()).collect();
        let place = |order: &[usize]| {
            let mut x = 30.0;
            let mut places = vec![0.0; columns.len()];
            for k in order.iter().copied() {
                let c = &columns[k];
                let cells = lines.iter().filter(|(l, _)| l.len() == columns.len());
                let widest = cells.map(|(l, _)| l[k].chars().count()).max().unwrap_or(0);
                let width = 7.0 * widest as f64 + column_gap;
                places[k] = if is_right(*c) {
                    x + width - column_gap
                } else {
                    x
                };
                x += width;
            }
            places
        };
        let mut places = place(&order);
        // Names around their payment and the same distance everywhere: nobody could tell.
        let gap = if above == 1 || has_headings {
            20.0
        } else {
            dice.one(&[12.0, 12.0, 20.0])
        };
        let mut y = 40.0;
        let mut pages: Vec<Vec<(f64, f64, String)>> = vec![Vec::new()];
        for (i, (cells, joined)) in lines.iter().enumerate() {
            if breaks.contains(&i) {
                pages.push(Vec::new());
                y = 40.0;
                if is_mixed {
                    let k = dice.below(order.len() - 1);
                    order.swap(k, k + 1);
                    places = place(&order);
                }
            }
            y += if *joined { 11.0 } else { gap };
            let in_columns = cells.len() == columns.len();
            for (k, cell) in cells.iter().enumerate().filter(|(_, c)| !c.is_empty()) {
                let right = in_columns && is_right(columns[k]);
                let x = if in_columns {
                    places[k]
                } else {
                    30.0 + 260.0 * k as f64
                };
                let cell = if right {
                    format!(">{cell}")
                } else {
                    cell.clone()
                };
                pages.last_mut().unwrap().push((x, y, cell));
            }
        }
        match harm {
            Harm::Page(true) => drop(pages.remove(0)),
            Harm::Page(false) => pages.truncate(1),
            _ => {}
        }
        let pages: Vec<Vec<(f64, f64, &str)>> = pages
            .iter()
            .map(|p| p.iter().map(|(x, y, t)| (*x, *y, t.as_str())).collect())
            .collect();
        pdf(&pages)
    } else if harm == Harm::None && dice.percent(10) {
        // A second sheet without a header, with the payments of something else.
        let rows = lines.iter().filter(|(l, _)| l.len() == columns.len());
        let rows = rows.filter(|(l, _)| *l != header && !l.contains(&"WRONGLATER".to_string()));
        let mut row = rows.map(|(l, _)| l.clone()).nth(1 + dice.below(2)).unwrap();
        for (cell, c) in row.iter_mut().zip(&columns) {
            if [Col::Name, Col::Date].contains(c) {
                *cell = if *c == Col::Name {
                    "WRONGSHEET".into()
                } else {
                    date(last)
                };
            }
        }
        let row = row.iter().map(quote).collect::<Vec<_>>().join(",");
        text += &format!("{row}\n");
        let mut table = csv(&text);
        table.lines.last_mut().unwrap().page += 1;
        table
    } else {
        csv(&text)
    };
    // A cut can take the lines below the table with it.
    let has = |place: usize| place > 0 && (harm != Harm::Cut || place != 3);
    File {
        text: format!(
            "{} card={is_card} {style:?} {harm:?} newest_first={newest_first} above={above} mixed={}\n{text}",
            if is_pdf { "pdf" } else { "csv" },
            is_mixed && page_break.is_some(),
        ),
        table,
        start: has(start_place).then_some(start),
        end: has(end_place).then_some(balance),
        is_card,
        plain: match style {
            Style::OnlyBalance => "",
            _ if turned < 0 => "out",
            _ => "in",
        },
        fee_inside,
        has_balances: has_balances || has(start_place) && has(end_place),
        harm,
        year: last.0,
        comma,
        day_first: date_style != 1,
        truth,
    }
}

/// What is wrong with how a file was read, and what zanto said about it.
/// `known` is what an earlier file with this layout left behind.
fn judge(file: &File, known: &mut Option<Choices>) -> (Option<String>, String) {
    let mut choices = Choices::default();
    if let Some(known) = known.clone() {
        choices = choices.or(known, "this file");
    }
    let mut s = None;
    for _ in 0..5 {
        match read(&file.table, &choices, file.is_card, "USD") {
            Err(p) => return (None, format!("refused {}", p.code)),
            Ok(found) => {
                let Some(ask) = found.asks.first().copied() else {
                    s = Some(found);
                    break;
                };
                match ask {
                    "dayFirst" => choices.day_first = Some(file.day_first),
                    "decimal" => choices.decimal = Some(if file.comma { ',' } else { '.' }),
                    "year" => choices.year = Some(file.year),
                    "unsignedIs" if choices.unsigned_is.is_none() => {
                        let asked = found.unsigned_row.as_ref();
                        let is_it = |p: &&Payment| {
                            let net = if file.fee_inside {
                                p.net
                            } else {
                                p.net + p.fee
                            };
                            asked.is_none_or(|r| {
                                r.amount == net.abs()
                                    && p.name.iter().any(|n| r.description.contains(n))
                            })
                        };
                        let Some(p) = file.truth.iter().find(is_it) else {
                            return (None, "ask about a wrong row".into());
                        };
                        if file.harm == Harm::Turned(p.at) {
                            return (None, "ask about a wrong row".into());
                        }
                        let side = if p.net < 0 { "out" } else { "in" };
                        choices.unsigned_is =
                            Some(if asked.is_none() { file.plain } else { side }.into());
                    }
                    "feeInside" => choices.fee_inside = Some(file.fee_inside),
                    "totalRows" => {
                        let names = || file.truth.iter().flat_map(|p| &p.name);
                        let is_payment = |r: &Row| names().any(|n| r.description.contains(n));
                        // One answer for all of them: with both kinds, none is right.
                        let rows = &found.total_rows;
                        if rows.iter().any(is_payment) && !rows.iter().all(is_payment) {
                            return (None, "ask about payments and others at once".into());
                        }
                        let answer = if rows.iter().any(is_payment) {
                            "import"
                        } else {
                            "skip"
                        };
                        choices.total_rows = Some(answer.into());
                    }
                    other => return (None, format!("ask {other}")),
                }
            }
        }
    }
    let Some(s) = s else {
        return (None, "ask again".into());
    };
    let check = s.check();
    *known = Some(s.learned(known.take(), &choices, "an earlier file"));
    let mut got: Vec<(String, i64)> = s
        .rows
        .iter()
        .map(|r| {
            (
                r.date.clone(),
                if r.direction == Some("out") {
                    -r.amount
                } else {
                    r.amount
                },
            )
        })
        .collect();
    let day = |(y, m, d): Day| format!("{y}-{m:02}-{d:02}");
    let parts = |p: &Payment| match p.fee {
        _ if file.fee_inside => vec![(day(p.day), p.net)],
        0 => vec![(day(p.day), p.net)],
        fee => vec![(day(p.day), p.net + fee), (day(p.day), -fee)],
    };
    let mut wanted: Vec<(String, i64)> = file.truth.iter().flat_map(parts).collect();
    let has_fees = wanted.len() > file.truth.len();
    let mut problems: Vec<String> = Vec::new();
    let is_checked = check.status == "verified";
    // Nothing in the file can show that its first or last payment is missing or wrong, if it has
    // no start or end balance.
    let n = file.truth.len();
    let first = file.truth.iter().position(|p| p.shows_balance).unwrap_or(0);
    let last = file.truth.iter().rposition(|p| p.shows_balance);
    let last = last.unwrap_or(n - 1);
    match file.harm {
        Harm::Lost(0) if file.start.is_none() => drop(wanted.remove(0)),
        Harm::Lost(i) if i == n - 1 && file.end.is_none() => drop(wanted.pop()),
        // Nor what is wrong above the first printed balance.
        Harm::Amount(i) | Harm::Turned(i)
            if file.start.is_none() && got.len() == n && i <= first =>
        {
            wanted[..=first].clone_from_slice(&got[..=first]);
        }
        // With all on one day, the last can be read as the first.
        Harm::Amount(i) | Harm::Turned(i)
            if (&file.start, &file.end) == (&None, &None)
                && got.len() == n
                && file.truth[0].day == file.truth[n - 1].day
                && i >= last =>
        {
            wanted[last..].clone_from_slice(&got[..n - last]);
        }
        Harm::Cut if got.len() + 1 == n => {
            let is_last = file.end.is_none() && got[..] == wanted[..n - 1];
            let is_first = file.start.is_none() && got[..] == wanted[1..];
            if is_last || is_first {
                wanted = got.clone();
            }
        }
        _ => {}
    }
    // Without balances nothing tells the order within a day.
    let same_order = got == wanted;
    if !same_order {
        got.sort();
        wanted.sort();
    }
    let same_days = got == wanted;
    // Without any sign one answer can't be right for all of them, and nothing shows it.
    let is_told = file.harm == Harm::None && check.status == "unverified" && !file.plain.is_empty();
    if (is_checked || is_told) && !same_days {
        problems.push(format!(
            "{} but\n read {got:?}\n true {wanted:?}",
            check.status
        ));
    }
    // The direction of the first amount can't be known without a start balance.
    let is_unknown = file.start.is_none() && check.row == Some(0) && s.rows[0].direction.is_none()
        // Nor the order or the start of a single day.
        || file.truth[0].day == file.truth[n - 1].day;
    if file.harm == Harm::None && check.status == "held" && !is_unknown {
        problems.push(format!("held without a reason: {check:?}"));
    }
    let is_against = match file.harm {
        Harm::Start => file.start.is_some(),
        Harm::End => file.end.is_some(),
        _ => false,
    };
    if is_checked && is_against {
        problems.push("checked against a balance that doesn't fit".into());
    }
    if is_checked && matches!(file.harm, Harm::Page(_)) {
        problems.push("checked with a page missing".into());
        return (Some(problems.join("\n")), check.status.to_string());
    }
    if is_checked && !file.has_balances {
        problems.push("checked without a balance".into());
    }
    if is_checked && file.harm != Harm::Cut && file.start.is_some() && !check.opening_confirmed {
        problems.push("says that the file has no balance at its start".into());
    }
    let is_said = s.notes.iter().any(|n| n == INCOMPLETE_NAMES);
    if file.harm == Harm::None && same_order && !has_fees && !is_said {
        for (p, r) in file.truth.iter().zip(&s.rows) {
            // Two payments of one amount on one day can change places.
            let twins = file
                .truth
                .iter()
                .filter(|t| (t.day, t.net) == (p.day, p.net));
            let lines = twins.clone().flat_map(|t| &t.name);
            let own: Vec<&str> = lines.flat_map(|l| l.split(' ')).collect();
            let words: Vec<&str> = r.description.split_whitespace().collect();
            let has = |t: &Payment| {
                t.name
                    .iter()
                    .all(|l| l.split(' ').all(|w| words.contains(&w)))
            };
            if words.iter().any(|w| !own.contains(w)) || !twins.clone().any(has) {
                problems.push(format!("name {:?} of {:?}", r.description, p.name));
            }
        }
    }
    (
        (!problems.is_empty()).then(|| format!("{}\n{:?}", problems.join("\n"), s.notes)),
        check.status.to_string(),
    )
}

fn seed_of(seed: u64, n: u64) -> u64 {
    ((seed << 32) | (n + 1)).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

fn number(name: &str, or: u64) -> u64 {
    let given = std::env::var(name).ok().and_then(|v| v.parse().ok());
    given.unwrap_or(or)
}

#[test]
fn random_layouts_are_never_read_wrong_and_checked() {
    let (files, seed) = (number("ZANTO_FILES", 1500), number("ZANTO_SEED", 1));
    let mut said: BTreeMap<String, usize> = BTreeMap::new();
    let mut wrong = Vec::new();
    for n in number("ZANTO_FROM", 0)..files {
        let layout = seed_of(seed, n);
        let mut known = None;
        // The second one has the same layout, and is read with what the first one taught.
        for (time, truth) in [("first", layout), ("second", seed_of(!seed, n))] {
            let file = make_with(&mut Dice(truth), &mut Dice(layout.rotate_left(17)));
            let (problem, outcome) = judge(&file, &mut known);
            let whole = if file.harm == Harm::None {
                "whole"
            } else {
                "broken"
            };
            let what = format!("{time} {whole}: {outcome}");
            *said.entry(what).or_default() += 1;
            if let Some(problem) = problem {
                wrong.push(format!("==== file {n} {time}\n{}\n{problem}", file.text));
            }
        }
    }
    println!("{said:#?}");
    assert!(
        wrong.is_empty(),
        "{} of {files}\n{}",
        wrong.len(),
        wrong[..wrong.len().min(number("ZANTO_SHOW", 5) as usize)].join("\n")
    );
}

/// What can happen to the line of a payment, or stand beside it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Hurt {
    /// All of it in one cell.
    Glued,
    /// A mark behind each amount: "12.50*".
    Starred,
    NoDate,
    /// It stands below everything else, glued or starred.
    MovedGlued,
    MovedStarred,
    /// The same once more, below or above everything else, or on a page of its own.
    MoreBelow,
    MoreBelowStarred,
    MoreAbove,
    MoreAboveStarred,
    MoreAboveAsItIs,
    MoreOnNextPage,
}
use Hurt::*;

const HURTS: [Hurt; 11] = [
    Glued,
    Starred,
    NoDate,
    MovedGlued,
    MovedStarred,
    MoreBelow,
    MoreBelowStarred,
    MoreAbove,
    MoreAboveStarred,
    MoreAboveAsItIs,
    MoreOnNextPage,
];

/// "11.06" and "10.10-" are amounts here.
fn is_day(text: &str) -> bool {
    text.len() > 5 && is_date(text) && !is_amount(text)
}

fn hurt(table: &Table, at: usize, how: Hurt) -> Table {
    let mut t = table.clone();
    let mut line = t.lines[at].clone();
    let (x0, x1) = (line.cells[0].x0, line.cells.last().unwrap().x1);
    match how {
        Glued | MovedGlued | MoreBelow | MoreAbove | MoreOnNextPage => {
            let text = line.cells.iter().map(|c| c.text.as_str());
            let text = text.filter(|c| !c.is_empty()).collect::<Vec<_>>();
            let text = text.join(" ");
            line.cells = vec![Cell { text, x0, x1 }];
        }
        NoDate => {
            let dates = line.cells.iter_mut().filter(|c| is_day(&c.text));
            dates.for_each(|c| c.text.clear());
        }
        MoreAboveAsItIs => {}
        _ => {
            let is = |c: &&mut Cell| c.text.contains(['.', ',']) && is_amount(&c.text);
            let amounts = line.cells.iter_mut().filter(is);
            amounts.for_each(|c| c.text.push('*'));
        }
    }
    let (first, last) = (t.lines[0].clone(), t.lines[t.lines.len() - 1].clone());
    match how {
        Glued | Starred | NoDate => t.lines[at] = line,
        MoreAbove | MoreAboveStarred | MoreAboveAsItIs => {
            for l in t.lines.iter_mut().filter(|l| l.page == first.page) {
                l.y += 24.0;
                l.number += 1;
            }
            (line.page, line.number, line.y) = (first.page, 1, first.y);
            t.lines.insert(0, line);
        }
        _ => {
            if [MovedGlued, MovedStarred].contains(&how) {
                t.lines.remove(at);
            }
            let below = last.y + 24.0 * last.size.max(1.0);
            (line.page, line.number, line.y) = match how {
                MoreOnNextPage => (last.page + 1, 1, 60.0),
                _ => (last.page, last.number + 1, below),
            };
            t.lines.push(line);
        }
    }
    if t.is_pdf {
        let lines = t.lines.iter_mut();
        lines.for_each(|l| l.cells.retain(|c| !c.text.is_empty()));
    }
    t.lines.retain(|l| !l.cells.is_empty());
    t
}

/// The balances of these files fit. One line of a payment is hurt, or stands there once more: then
/// the file isn't "checked", or a note says so.
#[test]
fn a_hurt_line_is_never_passed_over_in_silence() {
    let (files, seed) = (number("ZANTO_FILES", 1500) / 2, number("ZANTO_SEED", 1));
    let mut said: BTreeMap<String, usize> = BTreeMap::new();
    let mut wrong = Vec::new();
    for n in 0..files {
        let mut dice = Dice(seed_of(seed, n) ^ 1);
        let file = make(seed_of(seed, n));
        let choices = Choices {
            day_first: Some(file.day_first),
            decimal: Some(if file.comma { ',' } else { '.' }),
            year: Some(file.year),
            ..Choices::default()
        };
        let checked = |table: &Table| {
            let s = read(table, &choices, file.is_card, "USD").ok()?;
            (s.asks.is_empty() && s.check().status == "verified").then_some(s)
        };
        if file.harm != Harm::None || !file.has_balances {
            continue;
        }
        let Some(whole) = checked(&file.table) else {
            continue;
        };
        let rows = |s: &Statement| {
            let row = |r: &Row| (r.date.clone(), r.amount, r.direction);
            let mut rows: Vec<_> = s.rows.iter().map(row).collect();
            rows.sort();
            rows
        };
        let row = &whole.rows[dice.below(whole.rows.len())];
        let is_it = |l: &Line| (l.page, l.number) == (row.page, row.line);
        let Some(at) = file.table.lines.iter().position(is_it) else {
            continue;
        };
        if !dates_begin(&file.table.lines[at].cells[0].text) {
            continue;
        }
        // Only a note about this line counts.
        let cells = file.table.lines[at].cells.iter().map(|c| &c.text);
        let amounts = cells.filter(|c| is_amount(c) && !is_day(c)).cloned();
        let amounts: Vec<String> = amounts.chain([plain_amount(row.amount, 2)]).collect();
        // Notes that name no line: it can be one of those behind the first three.
        let is_about = |n: &str| {
            amounts.iter().any(|a| n.contains(a))
                || row
                    .description
                    .split(' ')
                    .next()
                    .is_some_and(|name| n.contains(name))
                || n.contains("a payment on another page")
                || n.contains(", …")
        };
        for how in HURTS {
            let table = hurt(&file.table, at, how);
            // A file that prints no day twice may leave the second one out.
            let is_twin = |w: &[Row]| {
                let dates = |r: &Row| r.cells.iter().filter(|c| is_day(c)).count();
                let is_other = |r: &Row| r.line != row.line && dates(r) == dates(row);
                // Below a declined payment of another day, a date is printed again.
                let between = w[0].line.min(w[1].line) + 1..w[0].line.max(w[1].line);
                let has_day = |l: &Line| l.cells.iter().any(|c| is_day(&c.text));
                let is_between = |l: &&Line| l.page == w[0].page && between.contains(&l.number);
                w[0].date == w[1].date
                    && !file.table.lines.iter().filter(is_between).any(has_day)
                    && w[0].page == w[1].page
                    && w[0].line != w[1].line
                    && w.iter().all(is_other)
            };
            // No bank prints a declined payment of another day between them.
            let is_later = at > 0 && text_of(&file.table.lines[at - 1]).contains("NEVER PAID");
            if how == NoDate && is_later {
                continue;
            }
            if how == NoDate && table.is_pdf && !whole.rows.windows(2).any(is_twin) {
                continue;
            }
            let found = checked(&table);
            let is_silent = |s: &Statement| {
                let is_more = [
                    MoreBelow,
                    MoreBelowStarred,
                    MoreAbove,
                    MoreAboveStarred,
                    MoreAboveAsItIs,
                    MoreOnNextPage,
                ];
                (is_more.contains(&how) || rows(s) != rows(&whole))
                    && !s.notes.iter().any(|n| is_about(n))
                    // Below "Pending" it is one of those, and the window counts them.
                    && s.pending == whole.pending
            };
            let found = found.filter(is_silent);
            let what = if found.is_some() { "silent" } else { "said" };
            *said.entry(format!("{how:?}: {what}")).or_default() += 1;
            if let Some(s) = found {
                let lines = table
                    .lines
                    .iter()
                    .map(|l| format!("p{} {}", l.page, text_of(l)));
                let lines = lines.collect::<Vec<_>>().join("\n");
                wrong.push(format!("==== file {n} {how:?}\n{lines}\n{:?}", rows(&s)));
            }
        }
    }
    println!("{said:#?}");
    let shown = wrong.len().min(number("ZANTO_SHOW", 5) as usize);
    assert!(
        wrong.is_empty(),
        "{} silent\n{}",
        wrong.len(),
        wrong[..shown].join("\n")
    );
}
