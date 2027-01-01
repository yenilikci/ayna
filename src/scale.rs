//! Makes the picture smaller, for viewers that cannot do it themselves.

use std::ops::Range;

use crate::areas::join;
use crate::rfb::Size;

/// The size of a picture at `percent` of `size`.
pub(crate) fn scaled(size: Size, percent: u16) -> Size {
    let part = |length: u16| {
        let part = (u32::from(length) * u32::from(percent) + 50) / 100;
        u16::try_from(part).unwrap_or(length).clamp(1, length)
    };
    Size {
        width: part(size.width),
        height: part(size.height),
    }
}

/// Fills `to`, a picture of at least a tenth of the size, from `from`. Each of its
/// pixels is the average of those it stands for, so that thin lines and small
/// letters do not vanish. Only `changed` rows of `from` are new. Returns the new
/// rows of `to`.
pub(crate) fn shrink(
    from: &[u8],
    size: Size,
    to: &mut [u8],
    small: Size,
    changed: &Range<u16>,
) -> Range<u16> {
    let (top, bottom) = (usize::from(changed.start), usize::from(changed.end));
    let mut new_rows = 0..0;
    let columns = edges(size.width, small.width);
    let rows = edges(size.height, small.height);
    let row = usize::from(size.width) * 4;
    // The sums of at most 11 lines, so they fit.
    let mut sums = vec![0_u16; row];
    for ((out, edge), y) in to
        .chunks_exact_mut(usize::from(small.width) * 4)
        .zip(rows.windows(2))
        .zip(0..)
    {
        if edge[1] <= top || edge[0] >= bottom {
            continue;
        }
        new_rows = join(new_rows, y..y + 1);
        let height = edge[1] - edge[0];
        sums.fill(0);
        for line in from.chunks_exact(row).skip(edge[0]).take(height) {
            for (sum, byte) in sums.iter_mut().zip(line) {
                *sum += u16::from(*byte);
            }
        }
        for (pixel, edge) in out.chunks_exact_mut(4).zip(columns.windows(2)) {
            let mut total = [0_u32; 3];
            for sum in sums[edge[0] * 4..edge[1] * 4].chunks_exact(4) {
                total[0] += u32::from(sum[0]);
                total[1] += u32::from(sum[1]);
                total[2] += u32::from(sum[2]);
            }
            // Much faster than a division for each colour.
            let count = u32::try_from(height * (edge[1] - edge[0])).unwrap_or(1);
            let share = 0x1_0000_u32.div_ceil(count);
            for (byte, total) in pixel.iter_mut().zip(total) {
                *byte = u8::try_from((total * share) >> 16).unwrap_or(u8::MAX);
            }
        }
    }
    new_rows
}

/// Where the pixels of the smaller picture start and end in the larger one.
fn edges(length: u16, small: u16) -> Vec<usize> {
    let (length, small) = (usize::from(length), usize::from(small));
    (0..=small).map(|i| i * length / small).collect()
}

/// The place on the screen for a place in the smaller picture. The first and the
/// last pixel stay that, so that the edges of the screen can be reached.
pub(crate) fn enlarge(at: u16, small: u16, length: u16) -> u16 {
    let last = u32::from(small.max(2) - 1);
    let place = (u32::from(at) * u32::from(length.max(1) - 1) + last / 2) / last;
    u16::try_from(place).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::Random;

    #[test]
    fn averages_every_pixel_once() {
        let size = Size {
            width: 5,
            height: 3,
        };
        let small = scaled(size, 50);
        assert_eq!((small.width, small.height), (3, 2));
        let from: Vec<u8> = (0..15).flat_map(|i| [i * 10, 100, 255, 7]).collect();
        let mut to = vec![0; 3 * 2 * 4];
        assert_eq!(shrink(&from, size, &mut to, small, &(0..3)), 0..2);
        // Columns 0, 1-2 and 3-4; rows 0 and 1-2.
        let blue: Vec<u8> = to.iter().copied().step_by(4).collect();
        assert_eq!(blue, [0, 15, 35, 75, 90, 110]);
        assert!(to.chunks(4).all(|pixel| pixel[1] == 100 && pixel[2] == 255));
    }

    #[test]
    fn keeps_one_colour_as_it_is() {
        let size = Size {
            width: 109,
            height: 57,
        };
        for percent in 10..=100 {
            let small = scaled(size, percent);
            let mut to = vec![0; usize::from(small.width) * usize::from(small.height) * 4];
            for colour in [0, 1, 128, 254, 255] {
                let from = vec![colour; 109 * 57 * 4];
                shrink(&from, size, &mut to, small, &(0..57));
                assert!(to.chunks(4).all(|pixel| pixel[..3] == [colour; 3]));
            }
        }
    }

    #[test]
    fn a_part_gives_the_same_as_the_whole() {
        let size = Size {
            width: 7,
            height: 50,
        };
        let mut random = Random::new(3);
        for percent in [10, 33, 50, 75, 99] {
            let small = scaled(size, percent);
            let mut from = vec![9; 7 * 50 * 4];
            let mut part = vec![9; usize::from(small.width) * usize::from(small.height) * 4];
            for (start, end) in [(0, 1), (3, 4), (20, 31), (49, 50), (0, 50)] {
                for byte in &mut from[start * 28..end * 28] {
                    *byte = random.below(256).to_le_bytes()[0];
                }
                let rows = u16::try_from(start).unwrap()..u16::try_from(end).unwrap();
                let new = shrink(&from, size, &mut part, small, &rows);
                assert!(!new.is_empty());
                let mut whole = part.clone();
                shrink(&from, size, &mut whole, small, &(0..50));
                assert_eq!(part, whole, "{percent} percent, {rows:?}");
            }
        }
    }

    #[test]
    fn has_a_size_for_every_percent() {
        for (width, height) in [(1, 1), (1, 1080), (1366, 768), (u16::MAX, 7)] {
            for percent in 10..=100 {
                let small = scaled(Size { width, height }, percent);
                assert!((1..=width).contains(&small.width));
                assert!((1..=height).contains(&small.height));
            }
        }
    }

    #[test]
    fn reaches_every_edge_and_stays_on_the_pixel() {
        for (small, length) in [(1, 1), (1, 9), (960, 1920), (333, 1366), (704, 7040)] {
            assert_eq!(enlarge(0, small, length), 0);
            if small > 1 {
                assert_eq!(enlarge(small - 1, small, length), length - 1);
            }
            let edges = edges(length, small);
            for at in 0..small {
                let place = usize::from(enlarge(at, small, length));
                let (start, end) = (edges[usize::from(at)], edges[usize::from(at) + 1]);
                assert!(place + 1 >= start && place <= end, "{at} of {small}");
            }
        }
    }
}
