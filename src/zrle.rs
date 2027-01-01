//! The ZRLE encoding: tiles with few colours become small, and zlib packs the
//! result.

use std::io;

use flate2::{Compress, Compression, FlushCompress};

use crate::areas::{Area, TILE};
use crate::pixels::PixelFormat;
use crate::rfb::Size;

/// A tile with more colours than this is written pixel by pixel.
const MOST_COLOURS: usize = 127;
/// With more colours than this, the palette is followed by runs.
const MOST_PACKED: usize = 16;

/// The encoder of one viewer. The viewer unpacks everything as one stream, so
/// this has to live as long as the connection.
#[derive(Debug)]
pub(crate) struct Zrle {
    zlib: Compress,
    /// The tile before zlib.
    tile: Vec<u8>,
    /// For each pixel of the tile, the place of its colour in the palette.
    places: Vec<u8>,
}

impl Zrle {
    pub(crate) fn new() -> Self {
        Self {
            // The fastest level: most of the gain is there already.
            zlib: Compress::new(Compression::fast(), true),
            tile: Vec::new(),
            places: Vec::new(),
        }
    }

    /// Adds the pixels of `area` in a `frame` that is `width` pixels wide.
    pub(crate) fn write(
        &mut self,
        area: Area,
        frame: &[u8],
        width: u16,
        format: PixelFormat,
        out: &mut Vec<u8>,
    ) -> io::Result<()> {
        let start = out.len();
        out.extend([0; 4]);
        for y in (0..area.size.height).step_by(TILE.into()) {
            for x in (0..area.size.width).step_by(TILE.into()) {
                let tile = Area {
                    x: area.x + x,
                    y: area.y + y,
                    size: Size {
                        width: TILE.min(area.size.width - x),
                        height: TILE.min(area.size.height - y),
                    },
                };
                self.fill_tile(tile, frame, width, format);
                self.pack(FlushCompress::None, out)?;
            }
        }
        self.tile.clear();
        self.pack(FlushCompress::Sync, out)?;
        let length = u32::try_from(out.len() - start - 4).map_err(io::Error::other)?;
        out[start..start + 4].copy_from_slice(&length.to_be_bytes());
        Ok(())
    }

    fn fill_tile(&mut self, tile: Area, frame: &[u8], width: u16, format: PixelFormat) {
        self.tile.clear();
        let Some(palette) = self.find_colours(tile, frame, width) else {
            self.tile.push(0);
            for row in tile.rows(frame, width) {
                format.write_compact(row, &mut self.tile);
            }
            return;
        };
        // A palette of one colour is a tile of that colour, and nothing follows.
        let runs = palette.len() > MOST_PACKED;
        let count = palette.len().to_le_bytes()[0];
        self.tile.push(if runs { count | 0x80 } else { count });
        for colour in &palette {
            format.write_compact(colour, &mut self.tile);
        }
        if runs {
            self.write_runs();
            return;
        }
        let bits = match palette.len() {
            1 => return,
            2 => 1,
            3..=4 => 2,
            _ => 4,
        };
        for row in self.places.chunks(tile.size.width.into()) {
            for places in row.chunks(8 / bits) {
                let used = places.iter().fold(0, |byte, place| byte << bits | place);
                // The first pixel has the highest bits, in a last byte too.
                self.tile.push(used << (8 - bits * places.len()));
            }
        }
    }

    /// Writes the places as runs, for a palette that is too large for less than a
    /// byte for each pixel.
    fn write_runs(&mut self) {
        for run in self.places.chunk_by(|a, b| a == b) {
            if let [place] = run {
                self.tile.push(*place);
                continue;
            }
            self.tile.push(run[0] | 0x80);
            let rest = run.len() - 1;
            self.tile.resize(self.tile.len() + rest / 255, 255);
            self.tile.push((rest % 255).to_le_bytes()[0]);
        }
    }

    /// Lists the colours of a tile and fills `places`, or gives up.
    fn find_colours(&mut self, tile: Area, frame: &[u8], width: u16) -> Option<Vec<[u8; 4]>> {
        self.places.clear();
        let mut palette: Vec<[u8; 4]> = Vec::with_capacity(MOST_COLOURS);
        let mut last = 0;
        for pixel in tile.rows(frame, width).flat_map(|row| row.chunks_exact(4)) {
            // The fourth byte is not a colour and can be anything.
            let colour = [pixel[0], pixel[1], pixel[2], 0];
            if palette.get(last) != Some(&colour) {
                last = match palette.iter().position(|known| *known == colour) {
                    Some(place) => place,
                    None if palette.len() == MOST_COLOURS => return None,
                    None => {
                        palette.push(colour);
                        palette.len() - 1
                    }
                };
            }
            self.places.push(last.to_le_bytes()[0]);
        }
        Some(palette)
    }

    /// Packs `tile` into `out`.
    fn pack(&mut self, flush: FlushCompress, out: &mut Vec<u8>) -> io::Result<()> {
        let mut rest = &self.tile[..];
        let mut was_full = false;
        loop {
            out.reserve(4096);
            let before = self.zlib.total_in();
            self.zlib
                .compress_vec(rest, out, flush)
                .map_err(io::Error::other)?;
            let used = usize::try_from(self.zlib.total_in() - before).map_err(io::Error::other)?;
            rest = &rest[used..];
            // After a full buffer, the next call only writes what did not fit,
            // and can still keep the last bytes of the tile back.
            let is_full = out.len() == out.capacity();
            if rest.is_empty() && !is_full && !was_full {
                return Ok(());
            }
            was_full = is_full;
        }
    }
}

#[cfg(test)]
mod tests {
    use flate2::{Decompress, FlushDecompress};

    use super::*;
    use crate::random::Random;

    const WIDTH: u16 = 150;
    const HEIGHT: u16 = 70;
    const ALL: Area = Area {
        x: 0,
        y: 0,
        size: Size {
            width: WIDTH,
            height: HEIGHT,
        },
    };

    /// A picture with `colours` colours.
    fn picture(colours: u32) -> Vec<u8> {
        (0..u32::from(WIDTH) * u32::from(HEIGHT))
            .flat_map(|i| {
                let [a, b, ..] = (i.wrapping_mul(2_654_435_761) >> 7)
                    .rem_euclid(colours)
                    .to_le_bytes();
                [a, b, a ^ 0x5a, 0]
            })
            .collect()
    }

    /// Unpacks what `Zrle` wrote for `area`, whose pixels take `size` bytes, and
    /// returns the pixels from left to right and top to bottom.
    fn unpack(zlib: &mut Decompress, data: &[u8], area: Area, size: usize) -> Vec<Vec<u8>> {
        let (length, packed) = data.split_first_chunk().unwrap();
        assert_eq!(u32::from_be_bytes(*length) as usize, packed.len());
        let mut plain = Vec::with_capacity(1 << 20);
        zlib.decompress_vec(packed, &mut plain, FlushDecompress::Sync)
            .unwrap();
        let mut plain = plain.into_iter();
        let (width, height) = (usize::from(area.size.width), usize::from(area.size.height));
        let mut pixels = vec![Vec::new(); width * height];
        for top in (0..height).step_by(64) {
            for left in (0..width).step_by(64) {
                let kind = usize::from(plain.next().unwrap());
                let mut pixel = || plain.by_ref().take(size).collect::<Vec<_>>();
                let palette: Vec<_> = (0..kind % 128).map(|_| pixel()).collect();
                // The place of the colour of a run, and how many pixels are left.
                let (mut run, mut run_left) = (0, 0);
                let bits = [8, 0, 1, 2, 2].get(kind).copied().unwrap_or(4);
                for y in top..height.min(top + 64) {
                    let (mut byte, mut left_bits) = (0, 0);
                    for x in left..width.min(left + 64) {
                        pixels[y * width + x] = match kind {
                            0 => plain.by_ref().take(size).collect(),
                            1 => palette[0].clone(),
                            130.. => {
                                if run_left == 0 {
                                    let place = usize::from(plain.next().unwrap());
                                    (run, run_left) = (place % 128, 1);
                                    let mut more = if place < 128 { 0 } else { 255 };
                                    while more == 255 {
                                        more = usize::from(plain.next().unwrap());
                                        run_left += more;
                                    }
                                }
                                run_left -= 1;
                                palette[run].clone()
                            }
                            _ => {
                                if left_bits == 0 {
                                    (byte, left_bits) = (plain.next().unwrap(), 8);
                                }
                                left_bits -= bits;
                                palette[usize::from(byte >> left_bits) & ((1 << bits) - 1)].clone()
                            }
                        };
                    }
                }
            }
        }
        assert_eq!(plain.next(), None, "nothing is left over");
        pixels
    }

    #[test]
    fn a_viewer_gets_the_same_pixels() {
        let mut zrle = Zrle::new();
        let mut zlib = Decompress::new(true);
        // One stream for all of them, as in a real session.
        for colours in [1, 2, 3, 4, 5, 16, 17, 127, 128, 60_000] {
            let frame = picture(colours);
            let mut out = Vec::new();
            zrle.write(ALL, &frame, WIDTH, PixelFormat::NATIVE, &mut out)
                .unwrap();
            let expected: Vec<_> = frame.chunks(4).map(|pixel| pixel[..3].to_vec()).collect();
            assert!(
                unpack(&mut zlib, &out, ALL, 3) == expected,
                "{colours} colours"
            );
        }
    }

    #[test]
    fn writes_runs_of_every_length() {
        // 20 colours in the first row, and runs that end in every possible way.
        let mut frame = picture(20);
        let mut at = 20;
        for (colour, length) in [1, 2, 3, 254, 255, 256, 257, 510, 511, 512]
            .iter()
            .enumerate()
        {
            let colour = frame[colour * 4..][..4].to_vec();
            for pixel in frame[at * 4..].chunks_exact_mut(4).take(*length) {
                pixel.copy_from_slice(&colour);
            }
            at += length;
        }
        let area = Area {
            size: Size {
                width: 64,
                height: 64,
            },
            ..ALL
        };
        let mut out = Vec::new();
        Zrle::new()
            .write(
                area,
                &frame[..64 * 64 * 4],
                64,
                PixelFormat::NATIVE,
                &mut out,
            )
            .unwrap();
        let expected: Vec<_> = frame[..64 * 64 * 4]
            .chunks(4)
            .map(|pixel| pixel[..3].to_vec())
            .collect();
        assert_eq!(unpack(&mut Decompress::new(true), &out, area, 3), expected);
    }

    #[test]
    fn keeps_no_byte_back() {
        let mut random = Random::new(1);
        // zlib starts a new block after about this many bytes that do not get
        // smaller. It must not matter which of the last bytes that is.
        for length in 58_100..58_400 {
            let tile: Vec<_> = (0..length)
                .map(|_| random.below(256).to_le_bytes()[0])
                .collect();
            let (mut zrle, mut out) = (Zrle::new(), Vec::new());
            zrle.tile.clone_from(&tile);
            zrle.pack(FlushCompress::None, &mut out).unwrap();
            zrle.tile.clear();
            zrle.pack(FlushCompress::Sync, &mut out).unwrap();

            let mut plain = Vec::with_capacity(length + 1);
            Decompress::new(true)
                .decompress_vec(&out, &mut plain, FlushDecompress::Sync)
                .unwrap();
            assert!(plain == tile, "{} of {length} bytes", plain.len());
        }
    }

    #[test]
    fn writes_a_part_in_the_format_of_the_viewer() {
        let format = [16, 16, 0, 1, 0, 31, 0, 63, 0, 31, 11, 5, 0, 0, 0, 0];
        let format = PixelFormat::from_bytes(&format).unwrap();
        let area = Area {
            x: 30,
            y: 3,
            size: Size {
                width: 65,
                height: 66,
            },
        };
        for colours in [7, 60_000] {
            let frame = picture(colours);
            let mut out = Vec::new();
            Zrle::new()
                .write(area, &frame, WIDTH, format, &mut out)
                .unwrap();
            let mut expected = Vec::new();
            for row in area.rows(&frame, WIDTH) {
                format.write(row, &mut expected);
            }
            let expected: Vec<_> = expected.chunks(2).map(<[u8]>::to_vec).collect();
            assert_eq!(unpack(&mut Decompress::new(true), &out, area, 2), expected);
        }
    }

    #[test]
    fn ignores_the_unused_byte_of_a_pixel() {
        let mut frame = picture(1);
        frame[3] = 255;
        let mut out = Vec::new();
        Zrle::new()
            .write(ALL, &frame, WIDTH, PixelFormat::NATIVE, &mut out)
            .unwrap();
        assert!(out.len() < 60, "{} bytes for one colour", out.len());
    }
}
