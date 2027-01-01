//! Finds what only moved up or down on the screen, as text does that is
//! scrolled. A viewer that has it already can copy it.

use std::collections::HashMap;
use std::ops::Range;

use crate::areas::{Area, TILE};
use crate::rfb::Size;

/// Looking for a move is worth it only if this many tiles changed.
const FEWEST_TILES: usize = 12;
/// How many columns of tiles are asked how far the screen moved.
const ASKED: usize = 8;
/// How many rows must agree on that.
const FEWEST_VOTES: u32 = 24;

/// An area whose pixels were at the row `from` before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Move {
    pub(crate) to: Area,
    pub(crate) from: u16,
}

impl Move {
    /// Moves the pixels in a `frame` that is `width` pixels wide.
    pub(crate) fn apply(self, frame: &mut [u8], width: u16) {
        let row = usize::from(width) * 4;
        let left = usize::from(self.to.x) * 4;
        let length = usize::from(self.to.size.width) * 4;
        let mut copy = |y: u16| {
            let from = usize::from(self.from + y) * row + left;
            let to = usize::from(self.to.y + y) * row + left;
            frame.copy_within(from..from + length, to);
        };
        // No row may be overwritten before it is copied.
        if self.from > self.to.y {
            (0..self.to.size.height).for_each(&mut copy);
        } else {
            (0..self.to.size.height).rev().for_each(&mut copy);
        }
    }
}

/// Finds parts of `new` that are in `old`, higher or lower by one distance.
/// `areas` are the tiles that changed.
///
/// shortcut: finds one distance, and nothing that moved sideways; look for more
/// when someone has to send a lot because of it.
pub(crate) fn find(old: &[u8], new: &[u8], size: Size, areas: &[Area]) -> Vec<Move> {
    let columns = columns(size, areas);
    let tiles = columns.iter().map(|(_, rows)| rows.len());
    if old.len() != new.len() || tiles.sum::<usize>() < FEWEST_TILES * usize::from(TILE) {
        return Vec::new();
    }
    let strip = |frame, x| Strip { frame, size, x };
    let mut votes = HashMap::new();
    for (x, rows) in columns.iter().step_by(columns.len().div_ceil(ASKED)) {
        vote(strip(old, *x), strip(new, *x), rows, &mut votes);
    }
    let Some((distance, count)) = votes.into_iter().max_by_key(|(_, count)| *count) else {
        return Vec::new();
    };
    if count < FEWEST_VOTES {
        return Vec::new();
    }

    let mut moves: Vec<Move> = Vec::new();
    for (x, rows) in columns {
        let run = longest_run(strip(old, x), strip(new, x), &rows, distance);
        let height = run.end - run.start;
        let Some(from) = run.start.checked_add_signed(distance) else {
            continue;
        };
        if height < TILE {
            continue;
        }
        let width = TILE.min(size.width - x);
        match moves.last_mut() {
            Some(last)
                if last.to.x + last.to.size.width == x
                    && last.to.y == run.start
                    && last.to.size.height == height =>
            {
                last.to.size.width += width;
            }
            _ => moves.push(Move {
                to: Area {
                    x,
                    y: run.start,
                    size: Size { width, height },
                },
                from,
            }),
        }
    }
    moves
}

/// The columns of tiles in `areas`, each with the rows from its first changed
/// tile to its last one.
fn columns(size: Size, areas: &[Area]) -> Vec<(u16, Range<u16>)> {
    (0..size.width)
        .step_by(TILE.into())
        .filter_map(|x| {
            let here = areas
                .iter()
                .filter(|area| (area.x..area.x + area.size.width).contains(&x));
            let top = here.clone().map(|area| area.y).min()?;
            let bottom = here.map(|area| area.y + area.size.height).max()?;
            Some((x, top..bottom))
        })
        .collect()
}

/// A column of tiles in a frame.
#[derive(Clone, Copy)]
struct Strip<'a> {
    frame: &'a [u8],
    size: Size,
    x: u16,
}

impl<'a> Strip<'a> {
    fn row(self, y: u16) -> &'a [u8] {
        let width = usize::from(self.size.width);
        let start = (usize::from(y) * width + usize::from(self.x)) * 4;
        let length = usize::from(TILE.min(self.size.width - self.x)) * 4;
        &self.frame[start..start + length]
    }

    /// A number that is almost surely another one for another row. Much faster
    /// than the hash of the standard library, and a wrong one does no harm: what
    /// moved is compared in full later.
    fn digest(self, y: u16) -> u64 {
        self.row(y).chunks_exact(8).fold(0, |digest: u64, pixels| {
            let pixels = pixels.try_into().map_or(0, u64::from_le_bytes);
            (digest.rotate_left(5) ^ pixels).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        })
    }
}

/// For every row that is there only once, counts how far away it was before.
fn vote(old: Strip<'_>, new: Strip<'_>, rows: &Range<u16>, votes: &mut HashMap<i16, u32>) {
    let mut places: HashMap<u64, Option<u16>> = HashMap::new();
    for y in rows.clone() {
        places
            .entry(old.digest(y))
            .and_modify(|place| *place = None)
            .or_insert(Some(y));
    }
    for y in rows.clone() {
        if let Some(Some(before)) = places.get(&new.digest(y)) {
            match i16::try_from(i32::from(*before) - i32::from(y)) {
                Ok(0) | Err(_) => {}
                Ok(distance) => *votes.entry(distance).or_insert(0) += 1,
            }
        }
    }
}

/// The most rows of `new` in one piece that are in `old`, `distance` rows lower.
fn longest_run(old: Strip<'_>, new: Strip<'_>, rows: &Range<u16>, distance: i16) -> Range<u16> {
    let (mut longest, mut start) = (0..0, rows.start);
    for y in rows.clone() {
        let before = y
            .checked_add_signed(distance)
            .filter(|before| *before < old.size.height);
        if before.is_some_and(|before| old.row(before) == new.row(y)) {
            if y + 1 - start > longest.end - longest.start {
                longest = start..y + 1;
            }
        } else {
            start = y + 1;
        }
    }
    longest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas;
    use crate::random::Random;

    const SIZE: Size = Size {
        width: 200,
        height: 400,
    };

    fn noise(random: &mut Random) -> Vec<u8> {
        (0..200 * 400 * 4)
            .map(|_| random.below(256).to_le_bytes()[0])
            .collect()
    }

    /// A window at 64..192 in which everything went up by `distance` rows, or
    /// down. The rest stays as it is.
    fn scroll(old: &[u8], distance: isize, random: &mut Random) -> Vec<u8> {
        let mut new = old.to_vec();
        let fresh = noise(random);
        for y in 50..350_isize {
            let from = y + distance;
            let (source, from) = if (50..350).contains(&from) {
                (old, from)
            } else {
                (&fresh[..], y)
            };
            let [from, to] = [from, y].map(|y| (y.unsigned_abs() * 200 + 64) * 4);
            new[to..to + 128 * 4].copy_from_slice(&source[from..from + 128 * 4]);
        }
        new
    }

    #[test]
    fn finds_scrolled_text_in_both_directions() {
        let mut random = Random::new(5);
        let old = noise(&mut random);
        for (distance, y, from) in [(30, 50, 80), (-30, 80, 50), (1, 50, 51)] {
            let new = scroll(&old, distance, &mut random);
            let areas = areas::changed(&old, &new, SIZE, &(0..400));
            let moves = find(&old, &new, SIZE, &areas);
            let height = 300 - u16::try_from(distance.unsigned_abs()).unwrap();
            let to = Area {
                x: 64,
                y,
                size: Size { width: 128, height },
            };
            assert_eq!(moves, [Move { to, from }]);

            // After the move, only the new rows are left to send.
            let mut shown = old.clone();
            moves[0].apply(&mut shown, 200);
            for y in usize::from(y)..usize::from(y + height) {
                let row = (y * 200 + 64) * 4..(y * 200 + 192) * 4;
                assert!(shown[row.clone()] == new[row], "row {y}");
            }
        }
    }

    #[test]
    fn finds_nothing_in_a_new_picture_or_a_small_change() {
        let mut random = Random::new(6);
        let (old, new) = (noise(&mut random), noise(&mut random));
        let areas = areas::changed(&old, &new, SIZE, &(0..400));
        assert_eq!(find(&old, &new, SIZE, &areas), []);
        assert_eq!(find(&[], &new, SIZE, &areas), []);
        assert_eq!(find(&old, &old, SIZE, &[]), []);

        // Empty rows are everywhere, so they say nothing.
        let old = vec![0; 200 * 400 * 4];
        let new = vec![1; 200 * 400 * 4];
        let areas = areas::changed(&old, &new, SIZE, &(0..400));
        assert_eq!(find(&old, &new, SIZE, &areas), []);
    }
}
