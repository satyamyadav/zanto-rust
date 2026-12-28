//! Which payment a line of text belongs to. A wrong name is worse than a short one: text that
//! isn't surely part of a payment stays out of its name.

use super::*;

/// Lines of text next to a payment, without anything else between them.
struct Run {
    lines: std::ops::Range<usize>,
    /// The payments that it touches, above and below it.
    above: Option<usize>,
    below: Option<usize>,
}

/// "Page 1 of 2". In another language, or without a word, only at the edge of just that page:
/// "Boiler 1 of 2" is a name.
fn is_page_number(lines: &[(&Line, Vec<String>)], i: usize) -> bool {
    let line = lines[i].0;
    let text = text_of(line);
    let other = || page_number(text.split_once(' ')?.1);
    let is_edge = |j: usize| lines.get(j).is_none_or(|l| l.0.page != line.page);
    let is_this = |(n, all, _): (u32, Option<u32>, bool)| {
        (n, all) == (line.page, lines.last().map(|l| l.0.page))
            && (i == 0 || is_edge(i - 1) || is_edge(i + 1))
    };
    let found = page_number(&text);
    found.is_some_and(|f| f.2) || found.or_else(other).is_some_and(is_this)
}

/// For each line, the payment (index in `raws`) whose name it is a part of. True: there is text
/// between the payments that can be a part of a name, and nothing shows of which one.
pub(super) fn owners(
    lines: &[(&Line, Vec<String>)],
    kinds: &[Kind],
    raws: &[Raw],
    is_pdf: bool,
    name: Option<&usize>,
) -> (Vec<Option<usize>>, bool) {
    let mut owner: Vec<Option<usize>> = vec![None; lines.len()];
    let line = |i: usize| lines[i].0;
    let left = |i: usize| {
        let mut cells = line(i).cells.iter();
        cells.find(|c| !c.text.is_empty()).map_or(0.0, |c| c.x0)
    };
    // A sentence below the table runs through the columns beside the name.
    let next_column = raws
        .iter()
        .map(|r| {
            let size = line(r.at).size;
            let cells = &line(r.at).cells;
            let next = move |x: f64| {
                // Some files print each word of a name on its own.
                let mut end = f64::MAX;
                for c in cells.iter().filter(|c| c.x1 > x) {
                    if c.x0 > end + size && c.x0 > x + 1.0 {
                        return c.x0;
                    }
                    end = c.x1;
                }
                f64::MAX
            };
            (line(r.at).page, next)
        })
        .collect::<Vec<_>>();
    let is_note = |i: usize| {
        let cells = &line(i).cells;
        let is_across = |c: &Cell| {
            // Another page can have its columns elsewhere.
            let here = |n: &&(u32, _)| n.0 == line(i).page;
            let is_alone = !next_column.iter().any(|n| here(&n));
            let rows = || next_column.iter().filter(|n| is_alone || here(n));
            2 * rows().filter(|n| n.1(c.x0) < c.x1).count() > rows().count()
        };
        is_pdf && !raws.is_empty() && cells.iter().any(is_across)
            || cells.len() == 1 && is_page_number(lines, i)
    };
    let is_text = |i: &usize| matches!(kinds[*i], Kind::Text) && !is_note(*i);
    let gap = |i: usize| line(i).y - line(i - 1).y;
    // Two distances are the same if nobody could see the difference.
    let same = |i: usize| if is_pdf { 0.15 * line(i).size } else { 0.0 };
    let near = |i: usize| gap(i) <= if is_pdf { 2.2 * line(i).size } else { 1.0 };

    let on_page = |i: usize| line(i).page == line(i - 1).page;

    let mut runs: Vec<Run> = Vec::new();
    for k in 0..=raws.len() {
        let from = if k > 0 { raws[k - 1].at + 1 } else { 0 };
        let to = raws.get(k).map_or(lines.len(), |r| r.first);
        if let Some(raw) = raws.get(k) {
            // The date on the first line and the amount on the last: all of it is one payment.
            (raw.first + 1..raw.at)
                .filter(is_text)
                .for_each(|i| owner[i] = Some(k));
        }
        if from >= to {
            continue;
        }
        let joins = |i: usize| is_text(&i) && near(i) && on_page(i);
        let above = (k > 0).then(|| k - 1);
        if k > 0 && k < raws.len() && (from..to).all(|i| is_text(&i) && on_page(i)) && on_page(to) {
            runs.push(Run {
                lines: from..to,
                above,
                below: Some(k),
            });
            continue;
        }
        // Another line in between, or a new page: two separate runs.
        let down = match k {
            0 => from,
            _ => (from..to).find(|i| !joins(*i)).unwrap_or(to),
        };
        if down > from {
            runs.push(Run {
                lines: from..down,
                above,
                below: None,
            });
        }
        if k < raws.len() && near(to) && on_page(to) {
            let up = (down..to)
                .rev()
                .take_while(|i| is_text(i) && (i + 1 == to || joins(i + 1)));
            if let Some(start) = up.last() {
                runs.push(Run {
                    lines: start..to,
                    above: None,
                    below: Some(k),
                });
            }
        }
    }

    // Between two payments, the largest gap shows where one ends and the next begins.
    let mut parts: Vec<(usize, std::ops::Range<usize>, bool)> = Vec::new();
    let mut is_guess = false;
    let mut unclear: Vec<&Run> = Vec::new();
    for run in &runs {
        let (Some(above), Some(below)) = (run.above, run.below) else {
            continue;
        };
        let (from, to) = (run.lines.start, run.lines.end);
        let largest = (from..=to).max_by(|a, b| gap(*a).total_cmp(&gap(*b)));
        let largest = largest.unwrap_or(from);
        if (from..=to).all(|i| i == largest || gap(i) + same(i) < gap(largest)) {
            let down = (from..largest).take_while(|i| near(*i)).count();
            let up = (largest..to).rev().take_while(|i| near(i + 1)).count();
            parts.push((above, from..from + down, true));
            parts.push((below, to - up..to, false));
        } else {
            unclear.push(run);
        }
    }
    parts.retain(|p| !p.1.is_empty());
    // Text stands below the payments, or above them, or around their middle.
    let [has_above, has_below] = [false, true].map(|b| parts.iter().any(|p| p.2 == b));

    // The same gap everywhere: only the layout as a whole can tell.
    let amount_last = raws.iter().any(|r| r.first != r.at);
    let starts_new_date = |r: &&Run| r.below.is_some_and(|k| raws[k].dated);
    let has_text_above = runs.iter().any(|r| r.above.is_none());
    let all_named = raws.iter().all(|r| !r.row.description.is_empty());
    let same_left = |i: usize, j: usize| (left(i) - left(j)).abs() <= 0.5 * line(i).size;
    // Text below the last payment of a page shows it, or lines that were full: their next word
    // didn't fit any more.
    let column = |i: usize, x: f64| {
        let same = |c: &&Cell| (c.x0 - x).abs() <= 0.5 * line(i).size;
        line(i).cells.iter().find(same)
    };
    let is_full = |u: &&Run| {
        let x = left(u.lines.start);
        let cells = (0..lines.len()).filter_map(|i| column(i, x));
        let edge = cells.map(|c| c.x1).fold(0.0, f64::max);
        let next = &line(u.lines.start).cells[0];
        let word = next.text.split(' ').next().map_or(0, |w| w.chars().count());
        let letter = (next.x1 - next.x0) / next.text.chars().count().max(1) as f64;
        let own = u.above.and_then(|k| column(raws[k].at, x));
        // Short lines are all about as long.
        let is_long = |c: &&Cell| c.text.chars().count() >= 20;
        own.filter(is_long)
            .is_some_and(|c| c.x1 + letter * (word + 1) as f64 >= edge)
    };
    let ends = |r: &Run| {
        let u = unclear.first().map(|u| u.lines.start);
        r.below.is_none() && u.is_some_and(|u| same_left(r.lines.start, u))
    };
    // "Please tell us within 30 days" below the last payment is a note.
    let is_sentence_at = |i: usize| {
        let words = line(i).cells[0].text.split_whitespace();
        words.filter(|w| w.starts_with(char::is_lowercase)).count() > 1
    };
    let is_sentence = |r: &Run| is_sentence_at(r.lines.start);
    let is_shown = !is_pdf || runs.iter().any(|r| ends(r) && !is_sentence(r));
    let text_below = is_shown || unclear.iter().all(is_full);
    for run in &unclear {
        if !(run.lines.start..=run.lines.end).all(near) {
            continue;
        }
        if amount_last && !has_below && !unclear.iter().any(starts_new_date) {
            parts.push((run.below.unwrap_or(0), run.lines.clone(), false));
        } else if !amount_last && !has_above && !has_text_above && all_named && text_below {
            parts.push((run.above.unwrap_or(0), run.lines.clone(), true));
            // A single long name can be long by chance.
            is_guess |= !is_shown && unclear.len() == 1;
        }
    }

    // Beside a heading, a sum or the end of the page it can also be a note. It has to look like
    // the text of the other payments.
    let mut more = Vec::new();
    let page_of = |k: usize| line(raws[k].at).page;
    let is_last = |k: usize| k + 1 == raws.len() || page_of(k + 1) != page_of(k);
    for run in &runs {
        let (k, is_below) = match (run.above, run.below) {
            // Below the last payment of a sheet, the first column can hold a note.
            (Some(k), None) if is_pdf || !is_last(k) || left(run.lines.start) > 0.0 => (k, true),
            (None, Some(k)) => (k, false),
            _ => continue,
        };
        // Text around the middle of a payment has as much below it as above.
        let known = parts.iter().filter(|p| p.2 == is_below || p.0 == k);
        let known: Vec<(usize, bool)> = known.flat_map(|p| p.1.clone().map(|i| (i, p.2))).collect();
        let most = parts.iter().filter(|p| p.2 == is_below || p.0 == k);
        let most = most.map(|p| p.1.len()).max().unwrap_or(0);
        let to_payment = |(i, is_below): (usize, bool)| gap(if is_below { i } else { i + 1 });
        let widest = known.iter().copied().map(to_payment).fold(0.0, f64::max);
        let alike = |i: usize| {
            !(is_below
                && is_last(k)
                && is_sentence_at(i)
                && !known.iter().any(|k| is_sentence_at(k.0)))
                && to_payment((i, is_below)) <= widest + same(i)
                && known.iter().any(|(j, _)| same_left(i, *j))
        };
        let lines: Vec<usize> = if is_below {
            run.lines.clone().take_while(|i| alike(*i)).collect()
        } else {
            run.lines.clone().rev().take_while(|i| alike(*i)).collect()
        };
        // Followed by a line of the table and not by a note, it ends there for sure.
        let end = run.lines.end;
        let is_bounded = is_below
            && lines.len() == run.lines.len()
            && end < kinds.len()
            && line(end).page == line(end - 1).page
            && gap(end) > widest + same(end)
            && line(end).cells.iter().any(|c| is_amount(&c.text));
        if lines.len() <= most || is_bounded {
            more.extend(lines.into_iter().map(|i| (k, i)));
        }
    }
    // At the top of a page, a name goes on that stands below its payment. As near to the next
    // payment as a name is to its own, it can be a part of that one as well.
    let below = parts.iter().filter(|p| p.2);
    let widest = below.flat_map(|p| p.1.clone()).map(gap).fold(0.0, f64::max);
    if has_below && !has_above {
        let is_apart = |r: &&Run| gap(r.lines.end) > widest + same(r.lines.end);
        for run in runs.iter().filter(|r| r.above.is_none()).filter(is_apart) {
            let (start, page) = (run.lines.start, line(run.lines.start).page);
            let mut before = (0..start).rev().take_while(|i| line(*i).page == page);
            if let Some(k) = run
                .below
                .filter(|k| *k > 0 && line(raws[*k - 1].at).page != page)
            {
                if before.all(|i| matches!(kinds[i], Kind::Other)) {
                    more.extend(run.lines.clone().map(|i| (k - 1, i)));
                }
            }
        }
    }
    for (k, part, _) in parts {
        part.for_each(|i| owner[i] = Some(k));
    }
    more.into_iter().for_each(|(k, i)| owner[i] = Some(k));
    let last = raws.last().map_or(0, |r| r.at);
    let first = raws.first().map_or(0, |r| r.first);
    let is_open = |i: &usize| is_text(i) && owner[*i].is_none();
    // Right beside a payment and in line with its name, it can be the rest of that.
    let is_rest = |r: &Run| {
        let i = r.lines.start;
        let width = |i: usize| line(i).cells.len();
        let is_beside = |k: usize| {
            let at = raws[k].at;
            column(at, left(i)).is_some() && (left(i) > 0.0 || !is_pdf && width(i) == width(at))
        };
        r.above.or(r.below).is_some_and(is_beside)
            && !is_sentence(r)
            && r.lines.clone().any(|i| is_open(&i))
    };
    // The last name can go on at the top of a page.
    let is_known = |i: &usize| matches!(kinds[*i], Kind::Other) || is_note(*i);
    let next = (last + 1..lines.len()).find(|i| !is_known(i));
    let goes_on = next.filter(is_open).is_some_and(|i| {
        // That page can have its columns elsewhere.
        let is_named = !cell(&lines[i].1, name).is_empty();
        !raws.is_empty()
            && line(i).page != line(last).page
            && (is_named || column(last, left(i)).is_some())
    });
    // "Closing balance" or "New Balance Store" beside a payment, in line with its name and without
    // an amount.
    let is_label = |k: usize| {
        let is_text = |i: &usize| matches!(kinds[*i], Kind::Text);
        let below = (raws[k].at + 1..lines.len()).find(|i| !is_text(i));
        let above = (0..raws[k].first).rev().find(|i| !is_text(i));
        let is_it = |i: usize| {
            let filled = line(i).cells.iter().filter(|c| !c.text.is_empty());
            matches!(kinds[i], Kind::Other)
                && filled.count() == 1
                && balances::role(&text_of(line(i))).is_some()
                && column(raws[k].at, left(i)).is_some()
                && left(i) > 0.0
        };
        below.is_some_and(|i| near(i) && on_page(i) && is_it(i))
            || above.is_some_and(|i| near(i + 1) && on_page(i + 1) && is_it(i))
    };
    let is_unsure = goes_on
        || is_guess
        || (0..raws.len()).any(is_label)
        || (first..last).any(|i| is_open(&i))
        || runs.iter().any(is_rest);
    (owner, is_unsure)
}

/// Puts the wrapped names together. For each line the payment it is a part of, and whether some
/// names may be incomplete.
pub(super) fn join(r: &Reader, kinds: &[Kind], raws: &mut [Raw]) -> (Vec<Option<usize>>, bool) {
    let (table, grid, fields) = (r.table, &r.grid, &r.fields);
    // Wrapped descriptions, in the order they are printed.
    let (mut owners, mut is_name_unsure) = owners(
        &grid.lines,
        kinds,
        raws,
        table.is_pdf,
        fields.get(&Description),
    );
    // Right above the header of the next table it can be the title of that one.
    for (owner, at) in owners.iter_mut().zip(&grid.at) {
        let is_above = table
            .lines
            .get(at + 1)
            .is_some_and(|next| grid.is_header[at + 1] && next.page == table.lines[*at].page);
        if owner.is_some() && is_above {
            *owner = None;
            is_name_unsure = true;
        }
    }
    // Below the header of another page, whose columns may stand elsewhere, a name can go on.
    let last = raws.last().map_or(0, |r| r.at);
    is_name_unsure |= (last + 1..grid.at.len()).any(|i| {
        let is_below = grid.at[i] > 0 && grid.is_header[grid.at[i] - 1];
        let name = cell(&grid.lines[i].1, fields.get(&Description));
        !raws.is_empty()
            && is_below
            && matches!(kinds[i], Kind::Text)
            && owners[i].is_none()
            && !name.is_empty()
            && !is_page_number(&grid.lines, i)
    });
    let text_column = |i: usize| {
        // Some files leave the name empty and say only what kind of payment it is.
        let used = [
            Date,
            Debit,
            Credit,
            Amount,
            Balance,
            Fee,
            Currency,
            Status,
            BalanceMark,
            Reference,
        ];
        let is_text = |c: &&String| {
            c.contains(char::is_alphabetic) && c.contains(' ') && !is_date(c) && !is_amount(c)
        };
        let cells = grid.lines[i].1.iter().enumerate();
        let mut cells = cells.filter(|(c, _)| !used.iter().any(|f| fields.get(f) == Some(c)));
        cells
            .find(|(_, c)| is_text(c))
            .map_or("", |(_, c)| c.trim())
    };
    let mut lines_of: Vec<Vec<usize>> = raws.iter().map(|r| (r.first..=r.at).collect()).collect();
    for (i, owner) in owners.iter().enumerate() {
        if let Some(k) = *owner {
            lines_of[k].push(i);
        }
    }
    for (raw, mut own_lines) in raws.iter_mut().zip(lines_of) {
        own_lines.sort_unstable();
        own_lines.dedup();
        let own = std::mem::take(&mut raw.row.description);
        let parts = own_lines.into_iter().map(|i| match i == raw.at {
            true => own.as_str(),
            false => cell(&grid.lines[i].1, fields.get(&Description)),
        });
        let mut name = parts
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if name.is_empty() && !table.is_pdf {
            name = text_column(raw.at).to_string();
        }
        // Excel files mark a text with a leading "'".
        raw.row.description = cut(name.trim_start_matches('\''), 500);
    }
    // Without a name, or with an amount in its place, it may belong to another table.
    if table.is_pdf && raws.iter().any(|r| !r.row.description.is_empty()) {
        for raw in raws.iter_mut() {
            raw.is_total |= raw.row.description.is_empty() || is_amount(&raw.row.description);
        }
    }

    (owners, is_name_unsure)
}
