//! The pixel formats a client can ask for.

use crate::rfb::Error;

/// How a client wants each pixel written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PixelFormat {
    bits: u8,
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
        big_endian: false,
        max: [255; 3],
        shift: [16, 8, 0],
    };

    /// Reads the 16 bytes of a `PIXEL_FORMAT`.
    pub(crate) fn from_bytes(bytes: &[u8; 16]) -> Result<Self, Error> {
        let [
            bits,
            _depth,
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
            big_endian: big_endian != 0,
            max: [[r1, r0], [g1, g0], [b1, b0]].map(u16::from_be_bytes),
            shift,
        })
    }

    /// Writes the 16 bytes of a `PIXEL_FORMAT`.
    pub(crate) fn to_bytes(self) -> [u8; 16] {
        let [[r1, r0], [g1, g0], [b1, b0]] = self.max.map(u16::to_be_bytes);
        let [r, g, b] = self.shift;
        let depth = if self.bits == 32 { 24 } else { self.bits };
        let big_endian = u8::from(self.big_endian);
        [
            self.bits, depth, big_endian, 1, r1, r0, g1, g0, b1, b0, r, g, b, 0, 0, 0,
        ]
    }

    /// Adds `pixels`, which are in the native format, to `out` in this format.
    pub(crate) fn write(self, pixels: &[u8], out: &mut Vec<u8>) {
        if self == Self::NATIVE {
            out.extend_from_slice(pixels);
            return;
        }
        for pixel in pixels.chunks_exact(4) {
            let (blue, green, red) = (pixel[0], pixel[1], pixel[2]);
            let mut value = 0_u32;
            for ((colour, max), shift) in
                [red, green, blue].into_iter().zip(self.max).zip(self.shift)
            {
                value |= ((u32::from(colour) * u32::from(max) + 127) / 255) << shift;
            }
            let little = value.to_le_bytes();
            let big = value.to_be_bytes();
            let size = usize::from(self.bits / 8);
            out.extend_from_slice(if self.big_endian {
                &big[4 - size..]
            } else {
                &little[..size]
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
