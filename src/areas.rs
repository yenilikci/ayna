//! Finds the parts of the screen that changed.

use std::ops::Range;

use crate::rfb::Size;

/// The width and height of the squares that are compared. ZRLE uses the same.
pub(crate) const TILE: u16 = 64;

/// A rectangle on the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Area {
    pub(crate) x: u16,
    pub(crate) y: u16,
    pub(crate) size: Size,
}

impl Area {
    /// The rows of pixels of this area in a `frame` that is `width` pixels wide.
    pub(crate) fn rows(self, frame: &[u8], width: u16) -> impl Iterator<Item = &[u8]> {
        let start = usize::from(self.x) * 4;
        let end = start + usize::from(self.size.width) * 4;
        frame
            .chunks_exact(usize::from(width) * 4)
            .skip(self.y.into())
            .take(self.size.height.into())
            .map(move |row| &row[start..end])
    }

    /// Copies this area from one frame to another. Both are `width` pixels wide.
    pub(crate) fn copy(self, from: &[u8], to: &mut [u8], width: u16) {
        let row = usize::from(width) * 4;
        let first = usize::from(self.y) * row + usize::from(self.x) * 4;
        for (start, pixels) in (first..).step_by(row).zip(self.rows(from, width)) {
            to[start..start + pixels.len()].copy_from_slice(pixels);
        }
    }
}

/// The rows from the first to the last one in `a` or `b`.
pub(crate) fn join(a: Range<u16>, b: Range<u16>) -> Range<u16> {
    if a.is_empty() {
        b
    } else if b.is_empty() {
        a
    } else {
        a.start.min(b.start)..a.end.max(b.end)
    }
}

/// Finds where `new` differs from `old`: whole tiles, joined from left to right.
/// Looks only at tiles in `rows`. If `old` is empty, everything differs.
pub(crate) fn changed(old: &[u8], new: &[u8], size: Size, rows: &Range<u16>) -> Vec<Area> {
    if old.len() != new.len() {
        return vec![Area { x: 0, y: 0, size }];
    }
    let row = usize::from(size.width) * 4;
    let band = row * usize::from(TILE);
    let tile = usize::from(TILE) * 4;
    let mut areas = Vec::new();
    let mut differs = vec![false; usize::from(size.width.div_ceil(TILE))];
    let bands = old.chunks(band).zip(new.chunks(band));
    for ((old, new), y) in bands.zip((0..size.height).step_by(TILE.into())) {
        if rows.end <= y || rows.start >= y.saturating_add(TILE) {
            continue;
        }
        differs.fill(false);
        for (old, new) in old.chunks_exact(row).zip(new.chunks_exact(row)) {
            if old == new {
                continue;
            }
            for ((old, new), differs) in old.chunks(tile).zip(new.chunks(tile)).zip(&mut differs) {
                *differs |= old != new;
            }
        }
        let height = TILE.min(size.height - y);
        let mut joined: Option<Area> = None;
        for (differs, x) in differs.iter().zip((0..size.width).step_by(TILE.into())) {
            if !differs {
                areas.extend(joined.take());
                continue;
            }
            let width = TILE.min(size.width - x);
            let area = joined.get_or_insert(Area {
                x,
                y,
                size: Size { width: 0, height },
            });
            area.size.width += width;
        }
        areas.extend(joined);
    }
    areas
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 200,
        height: 100,
    };

    fn area(x: u16, y: u16, width: u16, height: u16) -> Area {
        let size = Size { width, height };
        Area { x, y, size }
    }

    fn changed_at(places: &[(usize, usize)]) -> Vec<Area> {
        let old = vec![0; 200 * 100 * 4];
        let mut new = old.clone();
        for (x, y) in places {
            new[(y * 200 + x) * 4] = 1;
        }
        changed(&old, &new, SIZE, &(0..100))
    }

    #[test]
    fn finds_nothing_in_equal_frames() {
        assert_eq!(changed_at(&[]), []);
    }

    #[test]
    fn a_new_viewer_gets_everything() {
        let new = vec![0; 200 * 100 * 4];
        assert_eq!(changed(&[], &new, SIZE, &(0..0)), [area(0, 0, 200, 100)]);
    }

    #[test]
    fn joins_tiles_side_by_side_and_cuts_them_at_the_edges() {
        assert_eq!(changed_at(&[(63, 0), (64, 63)]), [area(0, 0, 128, 64)]);
        assert_eq!(
            changed_at(&[(0, 5), (199, 5), (199, 99)]),
            [
                area(0, 0, 64, 64),
                area(192, 0, 8, 64),
                area(192, 64, 8, 36)
            ]
        );
    }

    #[test]
    fn looks_only_at_tiles_in_the_rows() {
        let old = vec![0; 200 * 100 * 4];
        let new = vec![1; 200 * 100 * 4];
        let (top, bottom) = (area(0, 0, 200, 64), area(0, 64, 200, 36));
        for (rows, expected) in [
            (0..0, vec![]),
            (63..64, vec![top]),
            (64..65, vec![bottom]),
            (63..65, vec![top, bottom]),
        ] {
            assert_eq!(changed(&old, &new, SIZE, &rows), expected);
        }
        assert_eq!(join(0..0, 5..7), 5..7);
        assert_eq!(join(5..7, 0..0), 5..7);
        assert_eq!(join(5..7, 1..2), 1..7);
    }

    #[test]
    fn gives_the_rows_of_an_area() {
        let frame: Vec<u8> = (0..3 * 2).flat_map(|pixel| [pixel; 4]).collect();
        let rows: Vec<_> = area(1, 1, 2, 1).rows(&frame, 3).collect();
        assert_eq!(rows, [[4, 4, 4, 4, 5, 5, 5, 5]]);
    }

    #[test]
    fn copies_what_changed() {
        let old = vec![0; 200 * 100 * 4];
        let mut new = old.clone();
        for (x, y) in [(70, 3), (199, 99)] {
            new[(y * 200 + x) * 4] = 1;
        }
        let mut copy = old.clone();
        for area in changed(&old, &new, SIZE, &(0..100)) {
            area.copy(&new, &mut copy, 200);
        }
        assert!(copy == new);
    }
}
