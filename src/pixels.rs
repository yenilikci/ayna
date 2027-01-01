//! The pixel formats a client can ask for.

use crate::rfb::Error;

/// How a client wants each pixel written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PixelFormat {
    bits: u8,
    depth: u8,
    big_endian: bool,
    /// The largest value of red, green and blue.
    max: [u16; 3],
    /// How far left red, green and blue are moved.
    shift: [u8; 3],
}

impl PixelFormat {
    /// What Windows captures: blue, green, red and an unused byte.
    pub(crate) const NATIVE: Self = Self {
        bits: 32,
        depth: 24,
        big_endian: false,
        max: [255; 3],
        shift: [16, 8, 0],
    };

    /// Reads the 16 bytes of a `PIXEL_FORMAT`.
    pub(crate) fn from_bytes(bytes: &[u8; 16]) -> Result<Self, Error> {
        let [
            bits,
            depth,
            big_endian,
            true_colour,
            r1,
            r0,
            g1,
            g0,
            b1,
            b0,
            r,
            g,
            b,
            ..,
        ] = *bytes;
        let shift = [r, g, b];
        if !matches!(bits, 8 | 16 | 32) || true_colour == 0 || shift.iter().any(|s| *s >= bits) {
            return Err(Error::PixelFormat);
        }
        Ok(Self {
            bits,
            depth,
            big_endian: big_endian != 0,
            max: [[r1, r0], [g1, g0], [b1, b0]].map(u16::from_be_bytes),
            shift,
        })
    }

    /// Writes the 16 bytes of a `PIXEL_FORMAT`.
    pub(crate) fn to_bytes(self) -> [u8; 16] {
        let [[r1, r0], [g1, g0], [b1, b0]] = self.max.map(u16::to_be_bytes);
        let [r, g, b] = self.shift;
        let big_endian = u8::from(self.big_endian);
        [
            self.bits, self.depth, big_endian, 1, r1, r0, g1, g0, b1, b0, r, g, b, 0, 0, 0,
        ]
    }

    /// Adds `pixels`, which are in the native format, to `out` in this format.
    pub(crate) fn write(self, pixels: &[u8], out: &mut Vec<u8>) {
        if self == Self::NATIVE {
            out.extend_from_slice(pixels);
            return;
        }
        let size = usize::from(self.bits / 8);
        for pixel in pixels.chunks_exact(4) {
            out.extend_from_slice(&self.convert(pixel)[..size]);
        }
    }

    /// Like `write`, but leaves out the byte of a 32-bit pixel that has no
    /// colour in it. ZRLE calls this a `CPIXEL`.
    pub(crate) fn write_compact(self, pixels: &[u8], out: &mut Vec<u8>) {
        if self == Self::NATIVE {
            out.extend(pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
            return;
        }
        let size = usize::from(self.bits / 8);
        let colours = (0..3).fold(0, |all, i| all | u32::from(self.max[i]) << self.shift[i]);
        let low = colours < 1 << 24;
        let used = if size < 4 || self.depth > 24 || !low && colours & 0xff != 0 {
            0..size
        } else if low == self.big_endian {
            1..4
        } else {
            0..3
        };
        for pixel in pixels.chunks_exact(4) {
            out.extend_from_slice(&self.convert(pixel)[used.clone()]);
        }
    }

    /// Converts one pixel. A format with fewer than 32 bits uses the first bytes.
    fn convert(self, pixel: &[u8]) -> [u8; 4] {
        let mut value = 0_u32;
        for (i, colour) in [pixel[2], pixel[1], pixel[0]].into_iter().enumerate() {
            let scaled = (u32::from(colour) * u32::from(self.max[i]) + 127) / 255;
            value |= scaled << self.shift[i];
        }
        if self.big_endian {
            (value << (32 - self.bits)).to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::Random;

    /// One orange pixel: red 255, green 128, blue 0.
    const ORANGE: [u8; 4] = [0, 128, 255, 0];

    fn written(format: PixelFormat) -> Vec<u8> {
        let mut out = Vec::new();
        format.write(&ORANGE, &mut out);
        out
    }

    #[test]
    fn native_format_survives_a_round_trip() {
        let bytes = PixelFormat::NATIVE.to_bytes();
        assert_eq!(
            PixelFormat::from_bytes(&bytes).unwrap(),
            PixelFormat::NATIVE
        );
        assert_eq!(written(PixelFormat::NATIVE), ORANGE);
    }

    #[test]
    fn writes_16_bit_pixels_in_both_byte_orders() {
        let mut bytes = [16, 16, 0, 1, 0, 31, 0, 63, 0, 31, 11, 5, 0, 0, 0, 0];
        let little = written(PixelFormat::from_bytes(&bytes).unwrap());
        assert_eq!(little, 0xfc00_u16.to_le_bytes());
        bytes[2] = 1;
        let big = written(PixelFormat::from_bytes(&bytes).unwrap());
        assert_eq!(big, 0xfc00_u16.to_be_bytes());
    }

    #[test]
    fn writes_8_bit_pixels() {
        let bytes = [8, 8, 0, 1, 0, 7, 0, 7, 0, 3, 0, 3, 6, 0, 0, 0];
        let format = PixelFormat::from_bytes(&bytes).unwrap();
        assert_eq!(written(format), [0b00_100_111]);
    }

    #[test]
    fn leaves_out_the_byte_without_a_colour() {
        let compact = |big_endian, shift: [u8; 3], depth| {
            let [r, g, b] = shift;
            let bytes = [
                32, depth, big_endian, 1, 0, 255, 0, 255, 0, 255, r, g, b, 0, 0, 0,
            ];
            let mut out = Vec::new();
            let format = PixelFormat::from_bytes(&bytes).unwrap();
            format.write_compact(&[3, 2, 1, 9], &mut out);
            out
        };
        assert_eq!(compact(0, [16, 8, 0], 24), [3, 2, 1]);
        assert_eq!(compact(1, [16, 8, 0], 24), [1, 2, 3]);
        assert_eq!(compact(0, [24, 16, 8], 24), [3, 2, 1]);
        assert_eq!(compact(1, [24, 16, 8], 24), [1, 2, 3]);
        assert_eq!(compact(0, [0, 8, 16], 24), [1, 2, 3]);
        assert_eq!(compact(0, [16, 8, 0], 32), [3, 2, 1, 0]);
        assert_eq!(compact(0, [24, 8, 0], 24), [3, 2, 0, 1]);
    }

    #[test]
    fn rejects_formats_it_cannot_write() {
        let native = PixelFormat::NATIVE.to_bytes();
        // Bits per pixel, the colour map flag and a shift past the pixel.
        for (at, value) in [(0, 24), (0, 0), (3, 0), (10, 32), (12, 255)] {
            let mut bytes = native;
            bytes[at] = value;
            assert!(
                PixelFormat::from_bytes(&bytes).is_err(),
                "byte {at} = {value}"
            );
        }
    }

    #[test]
    fn survives_random_formats() {
        let mut random = Random::new(3);
        let mut read = 0;
        for _ in 0..200_000 {
            let mut bytes = [0; 16];
            bytes.fill_with(|| random.byte());
            bytes[0] = [8, 16, 32, bytes[0]][random.below(4)];
            let Ok(format) = PixelFormat::from_bytes(&bytes) else {
                continue;
            };
            read += 1;
            let size = written(format).len();
            assert_eq!(size, usize::from(bytes[0] / 8), "{format:?}");
            let mut compact = Vec::new();
            format.write_compact(&ORANGE, &mut compact);
            assert!(compact.len() == size || size == 4 && compact.len() == 3);
        }
        assert!(read > 1000);
    }
}
