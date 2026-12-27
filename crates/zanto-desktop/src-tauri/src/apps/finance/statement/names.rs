//! Which payment a line of text belongs to. A wrong name is worse than a short one: text that
//! isn't surely part of a payment stays out of its name.

use super::{is_amount, Kind, Line, Raw};

/// Lines of text next to a payment, without anything else between them.
struct Run {
    lines: std::ops::Range<usize>,
    /// The payments that it touches, above and below it.
    above: Option<usize>,
    below: Option<usize>,
}

/// For each line, the payment (index in `raws`) whose name it is a part of.
pub(super) fn owners(
    lines: &[(&Line, Vec<String>)],
    kinds: &[Kind],
    raws: &[Raw],
    is_pdf: bool,
) -> Vec<Option<usize>> {
    let mut owner: Vec<Option<usize>> = vec![None; lines.len()];
    let is_text = |i: &usize| matches!(kinds[*i], Kind::Text);
    let line = |i: usize| lines[i].0;
    let gap = |i: usize| line(i).y - line(i - 1).y;
    // Two distances are the same if nobody could see the difference.
    let same = |i: usize| if is_pdf { 0.15 * line(i).size } else { 0.0 };
    let near = |i: usize| gap(i) <= if is_pdf { 2.2 * line(i).size } else { 1.0 };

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
        let on_page = |i: usize| line(i).page == line(i - 1).page;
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
    let count = |k: usize, is_below: bool| -> usize {
        let of = parts.iter().filter(|p| p.0 == k && p.2 == is_below);
        of.map(|p| p.1.len()).sum()
    };
    let [has_above, has_below] = [false, true].map(|b| parts.iter().any(|p| p.2 == b));
    let between = |k: usize| {
        let has_run = |r: &Run| r.above.is_none() || r.below.is_none();
        !runs
            .iter()
            .any(|r| has_run(r) && (r.above == Some(k) || r.below == Some(k)))
    };
    let is_centred = (1..raws.len().saturating_sub(1))
        .filter(|k| between(*k))
        .all(|k| count(k, true).abs_diff(count(k, false)) <= 1);
    if has_above && has_below && !is_centred {
        return owner;
    }

    // The same gap everywhere: only the layout as a whole can tell.
    let amount_last = raws.iter().any(|r| r.first != r.at);
    let starts_new_date = |r: &&Run| r.below.is_some_and(|k| raws[k].dated);
    let has_text_above = runs.iter().any(|r| r.above.is_none());
    let all_named = raws.iter().all(|r| !r.row.description.is_empty());
    for run in &unclear {
        if !(run.lines.start..=run.lines.end).all(near) {
            continue;
        }
        if amount_last && !has_below && !unclear.iter().any(starts_new_date) {
            parts.push((run.below.unwrap_or(0), run.lines.clone(), false));
        } else if !amount_last && !has_above && !has_text_above && all_named {
            parts.push((run.above.unwrap_or(0), run.lines.clone(), true));
        }
    }

    // Beside a heading, a sum or the end of the page it can also be a note. It has to look like
    // the text of the other payments.
    let left = |i: usize| line(i).cells.first().map_or(0.0, |c| c.x0);
    let mut more = Vec::new();
    for run in &runs {
        let (k, is_below) = match (run.above, run.below) {
            (Some(k), None) if is_pdf || k + 1 < raws.len() => (k, true),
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
            let same_left = |j: usize| (left(i) - left(j)).abs() <= 0.5 * line(i).size;
            to_payment((i, is_below)) <= widest + same(i)
                && known.iter().any(|(j, _)| same_left(*j))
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
    for (k, part, _) in parts {
        part.for_each(|i| owner[i] = Some(k));
    }
    more.into_iter().for_each(|(k, i)| owner[i] = Some(k));
    owner
}
