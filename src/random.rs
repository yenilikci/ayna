//! Random data for the tests that try to break what reads the network.

/// Gives the same data for the same seed, so that a failure comes back.
pub(crate) struct Random(u64);

impl Random {
    pub(crate) fn new(seed: u64) -> Self {
        // The state must not be 0.
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    /// A number below `end`.
    pub(crate) fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 33).unwrap() % end
    }

    /// Any byte, but often one from the edge, where mistakes are.
    pub(crate) fn byte(&mut self) -> u8 {
        match self.below(8) {
            0..=2 => 0,
            3 => 1,
            4 => 0xff,
            5 => 0x80,
            _ => u8::try_from(self.below(256)).unwrap(),
        }
    }

    pub(crate) fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| self.byte()).collect()
    }

    /// Changes, removes or adds a few bytes.
    pub(crate) fn damage(&mut self, data: &mut Vec<u8>) {
        for _ in 0..=self.below(4) {
            let place = self.below(data.len() + 1);
            match self.below(4) {
                0 => data.truncate(place),
                1 => data.insert(place, self.byte()),
                _ if place < data.len() => data[place] = self.byte(),
                _ => {}
            }
        }
    }
}
