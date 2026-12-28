//! The lines of the file with their cells in the columns of the header.

use super::*;

/// Where each column is on the page: left and right edge.
pub(super) type Spans = Vec<(f64, f64)>;

pub(super) fn spans(header: &Line) -> Spans {
    header.cells.iter().map(|c| (c.x0, c.x1)).collect()
}

/// Columns of a table without a header, from the gaps that all its rows share.
pub(super) fn guess_spans(table: &Table) -> Spans {
    let rows = table
        .lines
        .iter()
        .filter(|l| l.cells.len() >= 3 && l.cells.iter().any(|c| is_date(&c.text)));
    let mut cells: Spans = rows
        .flat_map(|l| l.cells.iter().map(|c| (c.x0, c.x1)))
        .collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Spans = Vec::new();
    for (x0, x1) in cells {
        match out.last_mut() {
            Some(last) if x0 <= last.1 => last.1 = last.1.max(x1),
            _ => out.push((x0, x1)),
        }
    }
    out
}

#[derive(Clone, Copy)]
pub(super) enum Edge {
    Right,
    Left,
    Middle,
}

pub(super) fn edge((x0, x1): (f64, f64), edge: Edge) -> f64 {
    match edge {
        Edge::Right => x1,
        Edge::Left => x0,
        Edge::Middle => (x0 + x1) / 2.0,
    }
}

pub(super) fn money_distance(
    cell: &Cell,
    spans: &Spans,
    fields: &BTreeMap<Field, usize>,
    by: Edge,
) -> Option<(f64, usize)> {
    MONEY
        .iter()
        .filter_map(|f| fields.get(f))
        .filter_map(|&i| {
            Some((
                (edge((cell.x0, cell.x1), by) - edge(*spans.get(i)?, by)).abs(),
                i,
            ))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// How a table's cells line up with its header.
#[derive(Clone, Copy)]
pub(super) struct Align {
    /// The side on which amounts do.
    pub(super) by: Edge,
    /// Text starts where its header starts. If not, the header is centred.
    pub(super) text_left: bool,
    /// "C" or "D" stands behind each amount.
    pub(super) letters: bool,
}

impl Align {
    pub(super) fn of(lines: &[&Line], spans: &Spans, fields: &BTreeMap<Field, usize>) -> Self {
        let cells = || {
            lines
                .iter()
                .flat_map(|l| l.cells.iter().map(|c| (c, l.size)))
        };
        // The balances above and below the table stand elsewhere.
        let is_dated = |l: &&&Line| l.cells.iter().any(|c| dates_begin(&c.text));
        let rows: Vec<&&Line> = lines.iter().filter(is_dated).collect();
        let rows = || rows.iter().flat_map(|l| &l.cells);
        let is_table = rows().any(|c| is_amount(&c.text) && !is_date(&c.text));
        let cost = |by: Edge| -> f64 {
            // "16.05" in the column for dates is none.
            let is_near = |c: &Cell| {
                let mut money = MONEY.iter().filter_map(|f| spans.get(*fields.get(f)?));
                money.any(|s| c.x0 < s.1 && s.0 < c.x1)
            };
            let is_own = |c: &Cell| is_amount(&c.text) && (!is_date(&c.text) || is_near(c));
            let all = cells().map(|(c, _)| c).filter(|_| !is_table);
            let amounts = all.chain(rows().filter(|_| is_table)).filter(|c| is_own(c));
            let distances = amounts.filter_map(|c| money_distance(c, spans, fields, by));
            distances.map(|(d, _)| d.min(50.0)).sum()
        };
        let by = [Edge::Right, Edge::Left, Edge::Middle]
            .into_iter()
            .map(|by| (cost(by), by))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(Edge::Right, |(_, by)| by);
        // Below a table with few payments, more text can stand elsewhere than in it.
        let starts_left = |lines: &[&Line]| {
            let cells = lines
                .iter()
                .flat_map(|l| l.cells.iter().map(|c| (c, l.size)));
            let mut starts: Vec<f64> = cells
                .filter(|(c, _)| !is_amount(&c.text))
                .map(|(c, size)| {
                    let distances = spans.iter().map(|s| (s.0 - c.x0).abs());
                    distances.fold(f64::MAX, f64::min) / size
                })
                .collect();
            starts.sort_by(f64::total_cmp);
            let middle = starts.get(starts.len() / 2);
            middle.is_none_or(|middle| *middle < 1.0)
        };
        let dated: Vec<&Line> = lines.iter().filter(is_dated).copied().collect();
        let text_left = starts_left(lines) || is_table && starts_left(&dated);
        let is_paid = |c: &Cell| c.text.contains(['.', ',']) && is_amount(&c.text);
        let mut letters = lines.iter().filter(is_dated);
        let mut letters = letters.by_ref().filter(|l| l.cells.iter().any(is_paid));
        let has_letter = |l: &&Line| {
            let last = l.cells.last().map_or("", |c| c.text.as_str());
            ["C", "D"].contains(&last)
        };
        Align {
            letters: letters.next().is_some_and(has_letter) && letters.all(has_letter),
            by,
            text_left,
        }
    }
}

/// Put a PDF line's cells into columns. Amounts go to the money column whose header
/// they line up with; anything else to the column it is printed under.
pub(super) fn place(
    line: &Line,
    spans: &Spans,
    fields: &BTreeMap<Field, usize>,
    has_header: bool,
    align: &Align,
) -> Vec<String> {
    let mut out = vec![String::new(); spans.len()];
    let mut put = |i: usize, text: &str| {
        let cell: &mut String = &mut out[i];
        // "2" and "350.00" in one place are not 2,350.00.
        if is_amount(cell) && is_amount(text) {
            cell.push_str(" /");
        }
        if !cell.is_empty() {
            cell.push(' ');
        }
        cell.push_str(text);
    };
    let mut last_amount = None;
    for cell in &line.cells {
        if !has_header {
            let overlap = |s: &(f64, f64)| cell.x1.min(s.1) - cell.x0.max(s.0);
            if let Some(i) =
                (0..spans.len()).max_by(|a, b| overlap(&spans[*a]).total_cmp(&overlap(&spans[*b])))
            {
                put(i, &cell.text);
            }
            continue;
        }
        // "CR" printed apart from its amount. Without an amount on this line it makes the
        // line unreadable, so it is never lost.
        // Where text starts it is a kind of payment, "CR" next to "DD" and "SO".
        let is_letter = align.letters && ["C", "D"].contains(&cell.text.as_str());
        if is_letter || ["CR", "DR"].contains(&cell.text.to_uppercase().as_str()) {
            let is_text = (0..spans.len()).any(|i| {
                (spans[i].0 - cell.x0).abs() < 0.5 * line.size
                    && !MONEY.iter().any(|f| fields.get(f) == Some(&i))
            });
            let nearest = || {
                let near = money_distance(cell, spans, fields, align.by).filter(|_| !is_text);
                near.map(|(_, i)| i)
            };
            if let Some(i) = last_amount.filter(|_| !is_text).or_else(nearest) {
                put(i, &cell.text);
                continue;
            }
        }
        // Any other column reaches to the next one: up to its header, or half way to a
        // centred one.
        let under = (0..spans.len())
            .filter(|i| !MONEY.iter().any(|f| fields.get(f) == Some(i)))
            .map(|i| {
                let half = |i: usize| (spans[i].1 + spans[i + 1].0) / 2.0;
                let (left, right) = match (align.text_left, i + 1 < spans.len()) {
                    (true, true) => (spans[i].0, spans[i + 1].0.max(spans[i].1)),
                    (true, false) => (spans[i].0, f64::MAX),
                    (false, more) => (
                        if i > 0 { half(i - 1) } else { 0.0 },
                        if more { half(i) } else { f64::MAX },
                    ),
                };
                (
                    (left - cell.x1).max(cell.x0 - right).max(0.0) + 0.01 * (cell.x0 - left).abs(),
                    i,
                )
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        // The currency can stand below its amount.
        let is_currency = CURRENCIES.has(cell.text.trim());
        let money = money_distance(cell, spans, fields, align.by)
            .filter(|_| is_amount(&cell.text) || is_currency);
        let is_below = |i: usize| cell.x0 < spans[i].1 && spans[i].0 < cell.x1;
        let column = match (money, under) {
            (Some((m, i)), Some((u, text)))
                if m <= u + 0.5 * line.size || (is_below(i) && !is_below(text)) =>
            {
                last_amount = Some(i);
                i
            }
            (Some((_, i)), None) => i,
            (_, Some((_, i))) => i,
            (None, None) => continue,
        };
        // A narrow gap can glue the date to the description.
        if let (Some(&date), Some(&description)) = (fields.get(&Date), fields.get(&Description)) {
            if column == date && !is_date(&cell.text) {
                let words: Vec<&str> = cell.text.split(' ').collect();
                let split = (1..words.len().min(4))
                    .rev()
                    .find(|n| is_date(&words[..*n].join(" ")));
                if let Some(n) = split {
                    put(date, &words[..n].join(" "));
                    put(description, &words[n..].join(" "));
                    continue;
                }
            }
        }
        // "SAMPLE MART62.578": a long name that runs into its amount.
        let glued = cell.text.rfind(char::is_alphabetic).and_then(|at| {
            let at = at + cell.text[at..].chars().next()?.len_utf8();
            let (name, amount) = cell.text.split_at(at);
            let (d, i) = money_distance(cell, spans, fields, align.by)?;
            let is_next = fields.get(&Description) == Some(&column) && d < 0.8 * line.size;
            (is_next && amount.contains(['.', ',']) && is_amount(amount))
                .then_some((name, amount, i))
        });
        if let Some((name, amount, i)) = glued {
            put(column, name);
            put(i, amount);
            continue;
        }
        put(column, &cell.text);
    }
    out
}

/// The table's lines, each with its cells in the columns of the first header.
pub(super) struct Grid<'a> {
    pub(super) columns: Vec<String>,
    pub(super) fields: BTreeMap<Field, usize>,
    pub(super) fingerprint: String,
    pub(super) lines: Vec<(&'a Line, Vec<String>)>,
    /// Index in `Table::lines` of each of `lines`.
    pub(super) at: Vec<usize>,
    /// Which of `Table::lines` belong to a header.
    pub(super) is_header: Vec<bool>,
    pub(super) header: Option<Line>,
    /// Of each of `lines`: it stands above the header of its page.
    pub(super) above_header: Vec<bool>,
    /// Of each of `lines`: its table isn't the first one of its page or sheet.
    pub(super) is_again: Vec<bool>,
    /// Of each of `lines`: it belongs to another table, whose columns zanto doesn't know.
    pub(super) is_other: Vec<bool>,
}

/// The columns below one header, and which column of the first header each of them is.
pub(super) struct Part {
    pub(super) from: usize,
    pub(super) spans: Spans,
    pub(super) fields: BTreeMap<Field, usize>,
    /// `None`: the same columns.
    pub(super) to: Option<Vec<Option<usize>>>,
    /// Its columns aren't those of the first header.
    pub(super) is_other: bool,
    /// Not the first table of its page or sheet.
    pub(super) is_again: bool,
    /// The column for the number of a check, which is its only name.
    pub(super) check: Option<usize>,
}

/// "Travel" right above a header, and nowhere on the first page.
fn has_new_title(table: &Table, header: usize) -> bool {
    let Some(above) = header.checked_sub(1).map(|i| &table.lines[i]) else {
        return false;
    };
    let text = text_of(above).to_lowercase();
    let text = text.replace("continued", "");
    let text = text.trim_matches(|c: char| !c.is_alphanumeric());
    let first = table.lines[0].page;
    let mut start = table.lines.iter().take_while(|l| l.page == first);
    above.page == table.lines[header].page
        && above.cells.len() == 1
        && text.contains(char::is_alphabetic)
        && !text.contains(|c: char| c.is_ascii_digit())
        && !start.any(|l| text_of(l).to_lowercase().contains(text))
}

/// Where the amounts really stand, if the header doesn't show it: "Debit" on the left of its
/// column and the amounts on the right. `Err`: nobody can tell which column an amount is in.
pub(super) fn settle_spans(
    spans: &mut Spans,
    fields: &BTreeMap<Field, usize>,
    lines: &[&Line],
) -> Result<(), ()> {
    let mut money: Vec<usize> = MONEY
        .iter()
        .filter_map(|f| fields.get(f).copied())
        .collect();
    money.sort_unstable();
    money.dedup();
    let Some(first) = money.first().map(|i| spans[*i].0) else {
        return Ok(());
    };
    let amounts = lines
        .iter()
        .flat_map(|l| l.cells.iter().map(move |c| (c, l.size)));
    let mut amounts: Vec<(f64, f64, f64)> = amounts
        .filter(|(c, _)| c.x1 >= first && c.text.contains(['.', ',']) && is_amount(&c.text))
        .map(|(c, size)| (c.x1, c.x0, size))
        .collect();
    amounts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let is_below = |a: &(f64, f64, f64)| {
        money
            .iter()
            .any(|i| a.1 <= spans[*i].1 && spans[*i].0 <= a.0)
    };
    let outside = amounts.iter().filter(|a| !is_below(a)).count();
    if 2 * outside <= amounts.len() {
        return Ok(());
    }
    let mut groups: Spans = Vec::new();
    for (x1, x0, size) in amounts {
        match groups.last_mut() {
            Some(last) if x1 - last.1 <= size => *last = (last.0.min(x0), x1),
            _ => groups.push((x0, x1)),
        }
    }
    if groups.len() != money.len() {
        return Err(());
    }
    money
        .iter()
        .zip(groups)
        .for_each(|(i, group)| spans[*i] = group);
    Ok(())
}

/// "Date  Check  Amount  Date  Check  Amount"
fn side_by_side(table: &Table, header: &Line) -> Result<(), Problem> {
    let twice = |field: Field| {
        let own = header.cells.iter().map(|c| c.text.as_str());
        let mut own = own.filter(|t| header_field(t) == Some(field));
        own.next().is_some_and(|first| own.any(|t| t == first))
    };
    if !table.is_pdf || !twice(Date) || !twice(Amount) {
        return Ok(());
    }
    problem(
        "side_by_side",
        format!("Page {} prints payments beside each other, and zanto can't read that yet. Try the CSV or Excel file.", header.page),
    )
}

pub(super) fn grid<'a>(
    table: &'a Table,
    chosen: &BTreeMap<Field, usize>,
    started: Option<Instant>,
) -> Result<Grid<'a>, Problem> {
    let kind = if table.is_pdf { "pdf" } else { "table" };
    let header = (0..table.lines.len()).find_map(|i| {
        let (n, line, fields) = header_at(table, i)?;
        // Skip a summary box that only looks like a header.
        let followed = table.lines[i + n..].iter().take(20).any(|l| {
            l.cells
                .iter()
                .any(|c| is_date(&c.text) || c.text.split(' ').next().is_some_and(is_date))
        });
        // "Currency: INR" above the header is no part of it.
        let is_better =
            |next: &(usize, Line, BTreeMap<Field, usize>)| n > 1 && next.2.len() > fields.len();
        if header_at(table, i + 1).is_some_and(|next| is_better(&next)) {
            return None;
        }
        followed.then_some((i, n, line, fields))
    });

    let (start, columns, found, fingerprint, first_spans) = match &header {
        Some((i, n, line, fields)) => {
            side_by_side(table, line)?;
            let columns: Vec<String> = line.cells.iter().map(|c| c.text.clone()).collect();
            let fingerprint = format!("{kind}|{}", columns.join("|").to_lowercase());
            (i + n, columns, fields.clone(), fingerprint, spans(line))
        }
        None => {
            let spans = if table.is_pdf {
                guess_spans(table)
            } else {
                let width = table.lines.iter().map(|l| l.cells.len()).max().unwrap_or(0);
                (0..width).map(|i| (i as f64, i as f64)).collect()
            };
            if spans.len() < 2 {
                return no_table();
            }
            let columns = (1..=spans.len()).map(|n| format!("Column {n}")).collect();
            (
                0,
                columns,
                BTreeMap::new(),
                format!("{kind}|#{}", spans.len()),
                spans,
            )
        }
    };
    let mut fields = found.clone();
    if chosen.contains_key(&Date) {
        fields.retain(|field, _| !is_choice(field));
    }
    // A column has one use.
    fields.retain(|_, column| !chosen.values().any(|c| c == column));
    fields.extend(chosen);
    if fields.values().any(|i| *i >= columns.len()) {
        return problem(
            "bad_choice",
            "This file doesn't have one of the columns you chose.",
        );
    }

    // Every later header: the first one again, or that of another table.
    let mut is_header = vec![false; table.lines.len()];
    let mut parts = vec![Part {
        from: start,
        spans: first_spans.clone(),
        fields: fields.clone(),
        to: None,
        is_other: false,
        is_again: false,
        check: None,
    }];
    let mut above = vec![false; table.lines.len()];
    if let Some((at, n, first, _)) = &header {
        is_header[*at..at + n].fill(true);
        let mut page = table.lines[*at].page;
        let mut i = start;
        while i < table.lines.len() {
            in_time(started)?;
            let here = |spans: &Spans, fields: &BTreeMap<Field, usize>| -> Spans {
                let money = MONEY.iter().filter_map(|f| fields.get(f));
                money.filter_map(|c| spans.get(*c).copied()).collect()
            };
            let again = header_line(table, i, *n).filter(|line| same_header(line, first));
            let other = || header_at(table, i).map(|(n, line, _)| (n, line));
            let found = match again {
                Some(line) => Some((*n, line)),
                None => other(),
            };
            let is_new_sheet = !table.is_pdf && table.lines[i].page != page;
            let Some((height, line)) = found else {
                let last = &parts[parts.len() - 1];
                let money = match table.is_pdf {
                    true => here(&last.spans, &last.fields),
                    false => here(&first_spans, &fields),
                };
                let is_unknown = is_unknown_header(&table.lines[i], &money)
                    || !table.is_pdf && is_title(&table.lines[i], fields.get(&Date));
                if is_new_sheet {
                    page = table.lines[i].page;
                }
                // It holds no number, so nothing gets lost with it.
                let mut cells = table.lines[i].cells.iter();
                is_header[i] = is_unknown && cells.any(|c| header_field(&c.text) == Some(Date));
                if is_unknown || is_new_sheet {
                    let last = &parts[parts.len() - 1];
                    parts.push(Part {
                        from: if is_new_sheet { i } else { i + 1 },
                        spans: last.spans.clone(),
                        fields: last.fields.clone(),
                        to: last.to.clone(),
                        is_other: true,
                        is_again: false,
                        check: None,
                    });
                }
                i += 1;
                continue;
            };
            side_by_side(table, &line)?;
            is_header[i..i + height].fill(true);
            let is_same = same_header(&line, first);
            let to = if is_same {
                None
            } else {
                same_uses(&line, first, &fields)
            };
            let moved = |(a, b): (&(f64, f64), &Cell)| (a.0 - b.x0).abs() > 0.5 * line.size;
            // Sections of one account can be shifted. With balances it can be another account.
            let is_moved = is_same && first_spans.iter().zip(&line.cells).any(moved);
            let is_moved = is_moved && fields.contains_key(&Balance);
            parts.push(Part {
                from: i + height,
                spans: spans(&line),
                fields: match &to {
                    Some(to) => (fields.iter())
                        .filter_map(|(f, c)| Some((*f, to.iter().position(|t| *t == Some(*c))?)))
                        .collect(),
                    None => fields.clone(),
                },
                is_other: is_moved || is_new_sheet || !is_same && to.is_none(),
                // On a later page it goes on, unless a title says that it is something new.
                is_again: line.page == page || has_new_title(table, i),
                check: line.cells.iter().position(|c| {
                    let text = c.text.to_lowercase();
                    !is_same && (text.starts_with("check") || text.starts_with("cheque"))
                }),
                to,
            });
            // Whatever a later page prints above its own header. If payments go on there, or a
            // heading says that the header is that of another table, it is still the table of the
            // page before.
            if line.page != page {
                page = line.page;
                let is_payment = |l: &Line| {
                    let is_paid = |c: &Cell| c.text.contains(['.', ',']) && is_amount(&c.text);
                    l.cells.iter().any(|c| dates_begin(&c.text)) && l.cells.iter().any(is_paid)
                };
                let top = (0..i).rev().take_while(|j| table.lines[*j].page == page);
                let top = top.last().unwrap_or(i);
                let is_other = |l: &Line| {
                    use Section::*;
                    matches!(heading(l, false), Some(Some(NotBooked | Daily | Other)))
                };
                let goes_on = table.lines[top..i]
                    .iter()
                    .any(|l| is_payment(l) || is_other(l));
                above[top..i].fill(!goes_on);
            }
            i += height;
        }
    }

    let body = |p: usize| {
        let until = parts.get(p + 1).map_or(table.lines.len(), |next| next.from);
        let is_header = &is_header;
        (parts[p].from..until).filter(move |i| !is_header[*i])
    };
    // The header of every page is at the same place: all its pages show what stands below it.
    let own: Vec<&Line> = (0..parts.len())
        .filter(|p| parts[*p].to.is_none() && !parts[*p].is_other)
        .flat_map(body)
        .filter(|i| table.is_pdf && !above[*i])
        .map(|i| &table.lines[i])
        .collect();
    let mut own_spans = first_spans.clone();
    if table.is_pdf && header.is_some() && settle_spans(&mut own_spans, &fields, &own).is_err() {
        return problem("unknown_layout", cant_read(table));
    }
    let own_align = Align::of(&own, &own_spans, &fields);

    let mut lines = Vec::new();
    let mut at = Vec::new();
    let mut is_other = Vec::new();
    let mut is_again = Vec::new();
    for (p, part) in parts.iter().enumerate() {
        // A table that has other columns in fact is read by those of the first header, so that
        // its payments are seen. They are doubtful.
        let is_own = part.to.is_none() && (!part.is_other || part.spans.len() != columns.len());
        let mut spans = if is_own {
            own_spans.clone()
        } else {
            part.spans.clone()
        };
        let below = body(p).filter(|_| table.is_pdf);
        let below: Vec<&Line> = below.map(|i| &table.lines[i]).collect();
        if table.is_pdf && !is_own {
            // If nobody can tell, these lines stay unread, and the user hears about them.
            let _ = settle_spans(&mut spans, &part.fields, &below);
        }
        let align = match is_own {
            true => own_align,
            false => Align::of(&below, &spans, &part.fields),
        };
        for i in body(p) {
            let line = &table.lines[i];
            let mut cells = match table.is_pdf {
                true => place(line, &spans, &part.fields, header.is_some(), &align),
                false => line.cells.iter().map(|c| c.text.clone()).collect(),
            };
            if let Some(number) = part.check.and_then(|c| cells.get_mut(c)) {
                if number.starts_with(|c: char| c.is_ascii_digit()) {
                    number.insert_str(0, "CHECK ");
                }
            }
            if let Some(to) = &part.to {
                let mut own = vec![String::new(); columns.len()];
                let names = to.iter().zip(cells.iter().zip(&parts[p].spans));
                for (column, (text, _)) in names {
                    let Some(cell) = column.and_then(|c| own.get_mut(c)) else {
                        continue;
                    };
                    if cell.is_empty() {
                        *cell = text.clone();
                    }
                }
                cells = own;
            }
            lines.push((line, cells));
            at.push(i);
            is_other.push(part.is_other);
            is_again.push(part.is_again);
        }
    }
    Ok(Grid {
        columns,
        fields,
        fingerprint,
        lines,
        above_header: at.iter().map(|i| above[*i]).collect(),
        at,
        is_header,
        header: header.map(|h| h.2),
        is_other,
        is_again,
    })
}

/// "2026" or "January 2026" on a line of its own: the year of the dates below it, up to the next
/// one.
fn years_above(lines: &mut [(&Line, Vec<String>)], date: usize) {
    const MONTHS: List = List(
        "january|february|march|april|may|june|july|august|september|october|november|december|\
         jan|feb|mar|apr|jun|jul|aug|sep|sept|oct|nov|dec",
    );
    // The first three letters of its month, and the year.
    let title = |text: &str| -> Option<(String, String)> {
        let text = text.trim().to_lowercase();
        let (month, year) = text.rsplit_once(' ').unwrap_or(("", &text));
        let is_year = year.len() == 4 && year.starts_with("20") && year.parse::<u32>().is_ok();
        let is_month = month.is_empty() || MONTHS.has(month);
        (is_year && is_month).then(|| (month.chars().take(3).collect(), year.to_string()))
    };
    let is_open = |text: &str| date_with_year(text, true).is_some_and(|d| !d.1);
    let is_open = |text: &str| is_open(text) || date_with_year(text, false).is_some_and(|d| !d.1);
    let mut found: Vec<(usize, (String, String))> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (i, (_, cells)) in lines.iter().enumerate() {
        let text = cell(cells, Some(&date));
        found.extend(title(text).map(|t| (i, t)));
        open.extend(is_open(text).then_some(i));
    }
    // "28 Jun" with "2026" below it, on each payment, is a date over two lines.
    let is_first = |first: usize| open.first().is_none_or(|open| first < *open);
    let is_title = found.first().is_some_and(|(i, _)| is_first(*i))
        || 2 * found.len() < open.len()
        || found.iter().any(|(_, t)| !t.0.is_empty());
    if !is_title {
        return;
    }
    for i in open {
        let above = found.iter().rfind(|(at, _)| *at < i);
        if let Some((_, (month, year))) = above {
            let text = &mut lines[i].1[date];
            if text.to_lowercase().contains(month.as_str()) {
                *text = format!("{} {year}", text.trim());
            }
        }
    }
}

/// A date printed over two lines: "10" and "Feb", "01-08-" and "2025", "28 Jun" and "2026". Or
/// with the time below it, which isn't needed.
pub(super) fn join_dates(lines: &mut [(&Line, Vec<String>)], fields: &BTreeMap<Field, usize>) {
    let Some(&date) = fields.get(&Date) else {
        return;
    };
    years_above(lines, date);
    let is_time = |s: &str| {
        s.contains(':') && s.chars().all(|c| c.is_ascii_digit() || c == ':') && s.len() <= 8
    };
    let has_amount = |cells: &[String]| MONEY.iter().any(|f| is_amount(cell(cells, fields.get(f))));
    let is_full = |s: &str| {
        [true, false]
            .iter()
            .any(|d| date_with_year(s, *d).is_some_and(|d| d.1))
    };
    // The amount can stand between them.
    for (i, gap) in (1..lines.len()).flat_map(|i| [(i, 1), (i, 2)]) {
        if gap > i {
            continue;
        }
        let (above, below) = lines.split_at_mut(i);
        let (first, next) = (&mut above[i - gap], &mut below[0]);
        if first.0.page != next.0.page || has_amount(&next.1) {
            continue;
        }
        for c in 0..first.1.len().min(next.1.len()) {
            let (a, b) = (first.1[c].trim(), next.1[c].trim());
            // "28 Jun" in the column for the other date.
            if a.is_empty() || b.is_empty() || c != date && !(is_date(a) && b.len() == 4) {
                continue;
            }
            if is_full(a) {
                if is_time(b) {
                    next.1[c].clear();
                }
                continue;
            }
            let joined = [format!("{a} {b}"), format!("{a}{b}")];
            let better = |s: &&String| if is_date(a) { is_full(s) } else { is_date(s) };
            if let Some(joined) = joined.iter().find(better).filter(|_| !is_date(b)) {
                first.1[c] = joined.clone();
                next.1[c].clear();
            }
        }
    }
}
