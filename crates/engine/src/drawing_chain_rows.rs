//! Which row each member of a chain dimension stands on. A member whose number fits between its
//! extension lines stands on the chain's line, row 0. One too short for its number stands on a row of
//! its own further out, its number beside it, where no extension line and no other member runs
//! through it. Everything here is measured along the chain's line, in paper millimetres.

use solidcraft_sketch::BesideText;

/// How far two stretches must overlap to be in each other's way: less is contact.
const OVERLAP_MM: f64 = 1e-6;

/// Where a member stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Place {
    /// Its row: 0 is the chain's own line, each next one a row further out.
    pub row: usize,
    /// Its number's middle, from the middle of the member: 0 between its extension lines.
    pub along: f64,
}

/// A stretch along the line, its lesser end first.
#[derive(Clone, Copy)]
struct Stretch(f64, f64);

impl Stretch {
    fn overlaps(self, other: Stretch) -> bool {
        self.0 + OVERLAP_MM < other.1 && other.0 + OVERLAP_MM < self.1
    }

    fn holds(self, x: f64) -> bool {
        self.0 + OVERLAP_MM < x && x + OVERLAP_MM < self.1
    }
}

/// A short member already placed: its row, its line with its arrows and number, and its number.
struct Placed {
    row: usize,
    line: Stretch,
    number: Stretch,
}

/// The place of each member of a chain through `points` (where each is along the line), `texts` being
/// each member's number beside it ([`solidcraft_sketch::text_beside`]).
///
/// The short members nearest the chain's ends are placed first, each with its number on the side of
/// the end it is nearer: the outermost ones stay on the chain's line, with nothing beyond them, and
/// each further in goes out only as many rows as it needs to pass over those. Its extension lines
/// then never meet a number placed before it. The chain's first member always stands on its line,
/// which a drag holds it by; so does its last, but for a chain of short members only whose two ends
/// are too near each other for both arrows' tails. Points that run back and forth (a chain reads none, [`solidcraft_doc::drawing::measure::chain`])
/// get places too, but not always clear ones.
pub(crate) fn places(points: &[f64], texts: &[BesideText]) -> Vec<Place> {
    let members: Vec<Stretch> = points.iter().zip(points.iter().skip(1)).map(|(a, b)| Stretch(a.min(*b), a.max(*b))).collect();
    let mut places = vec![Place::default(); members.len()];
    let ends = points.iter().fold(Stretch(f64::INFINITY, f64::NEG_INFINITY), |s, x| Stretch(s.0.min(*x), s.1.max(*x)));
    let is_short = |m: &Stretch, text: &BesideText| m.1 - m.0 < 2.0 * text.half;
    let (mut short, mut fitting) = (Vec::new(), Vec::new());
    for (i, (m, text)) in members.iter().zip(texts).enumerate() {
        if is_short(m, text) {
            short.push((i, *m, *text));
        } else {
            fitting.push(*m);
        }
    }
    let from_end = |m: &Stretch| (m.0 - ends.0).min(ends.1 - m.1);
    short.sort_by(|(_, a, _), (_, b, _)| from_end(a).total_cmp(&from_end(b)));
    // How far out the extension line from each point runs: every one reaches the chain's line.
    let mut reach = vec![0; points.len()];
    let mut placed: Vec<Placed> = Vec::new();
    for (i, m, text) in short {
        let side = if m.0 - ends.0 < ends.1 - m.1 { -1.0 } else { 1.0 };
        let middle = (m.0 + m.1) * 0.5 + side * text.at;
        let number = Stretch(middle - text.half, middle + text.half);
        let line = if side > 0.0 { Stretch(m.0 - text.tail, number.1) } else { Stretch(number.0, m.1 + text.tail) };
        let clear = |row: usize| {
            (row > 0 || !fitting.iter().any(|f| number.overlaps(*f)))
                && !placed.iter().any(|p| p.row == row && line.overlaps(p.line))
                && !points.iter().zip(&reach).any(|(x, out)| *out >= row && number.holds(*x))
                && !placed.iter().any(|p| p.row <= row && (p.number.holds(m.0) || p.number.holds(m.1)))
        };
        let Some(row) = (0..=members.len()).find(|row| clear(*row)) else { continue };
        if let Some(place) = places.get_mut(i) {
            *place = Place { row, along: side * text.at };
        }
        for out in reach.iter_mut().skip(i).take(2) {
            *out = row.max(*out);
        }
        placed.push(Placed { row, line, number });
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A number 10 long with its gaps, beside an arrow's tail of 5.
    fn texts(points: &[f64]) -> Vec<BesideText> {
        points.windows(2).map(|w| BesideText { at: (w[1] - w[0]).abs() * 0.5 + 10.0, half: 5.0, tail: 5.0 }).collect()
    }

    fn rows(points: &[f64]) -> Vec<(usize, f64)> {
        places(points, &texts(points)).into_iter().map(|p| (p.row, p.along)).collect()
    }

    /// Every number that stands beside its member, with its row, is run through by no extension line
    /// and shares no stretch of its row with another number.
    fn assert_clear(points: &[f64]) {
        let (texts, places) = (texts(points), places(points, &texts(points)));
        let mut reach = vec![0; points.len()];
        for (i, p) in places.iter().enumerate() {
            reach[i] = p.row.max(reach[i]);
            reach[i + 1] = p.row.max(reach[i + 1]);
        }
        let numbers: Vec<(usize, Stretch)> = (points.windows(2).zip(&places).zip(&texts))
            .map(|((w, p), t)| {
                let middle = (w[0] + w[1]) * 0.5 + p.along;
                (p.row, Stretch(middle - t.half, middle + t.half))
            })
            .collect();
        assert_eq!(numbers.first().map(|n| n.0), Some(0), "{points:?}: its first member is on its line");
        for (i, (row, number)) in numbers.iter().enumerate() {
            let through = points.iter().zip(&reach).find(|(x, out)| **out >= *row && number.holds(**x));
            assert!(through.is_none(), "{points:?}: member {i} on row {row} has {through:?} through its number");
            assert!(numbers.iter().skip(i + 1).all(|(r, n)| r != row || !n.overlaps(*number)), "{points:?}: member {i} meets another number");
        }
    }

    #[test]
    fn a_chain_whose_numbers_fit_stands_on_one_line() {
        assert_eq!(rows(&[0.0, 10.0, 30.0, 60.0]), [(0, 0.0); 3]);
    }

    /// 20, 4 and 20 long: the 4 goes one row out, its number past its right end.
    #[test]
    fn a_short_member_between_two_long_ones_goes_a_row_out() {
        assert_eq!(rows(&[0.0, 20.0, 24.0, 44.0]), [(0, 0.0), (1, 12.0), (0, 0.0)]);
    }

    /// Nothing is beyond a chain's ends, so its short end members stay on its line.
    #[test]
    fn short_members_at_the_ends_stay_on_the_line() {
        assert_eq!(rows(&[0.0, 4.0, 24.0, 28.0]), [(0, -12.0), (0, 0.0), (0, 12.0)]);
        assert_eq!(rows(&[28.0, 24.0, 4.0, 0.0]), [(0, 12.0), (0, 0.0), (0, -12.0)], "whichever way it runs");
    }

    /// Too short a chain for both ends' arrow tails (5 each) on one line: the last goes out too.
    #[test]
    fn a_short_chain_of_short_members_keeps_its_first_on_the_line() {
        assert_eq!(rows(&[0.0, 4.0, 8.0]), [(0, -12.0), (1, 12.0)]);
        assert_eq!(rows(&[0.0, 4.0, 8.0, 12.0]), [(0, -12.0), (2, 12.0), (1, 12.0)]);
    }

    #[test]
    fn no_line_runs_through_a_number_however_many_members_are_short() {
        for n in 1..12 {
            assert_clear(&(0..=n).map(|i| f64::from(i) * 4.0).collect::<Vec<_>>());
        }
        assert_clear(&[0.0, 20.0, 24.0, 28.0, 48.0]);
        assert_clear(&[0.0, 20.0, 24.0, 44.0, 48.0, 68.0]);
        assert_clear(&[0.0, 1.0, 2.0, 40.0, 41.0, 42.0, 80.0, 83.0]);
    }

    /// Points that run back over each other still get a place each.
    #[test]
    fn a_chain_that_runs_back_is_placed_too() {
        assert_eq!(rows(&[0.0, 30.0, 27.0, 60.0]).len(), 3);
        assert_eq!(rows(&[0.0]), []);
    }
}
