// SPDX-License-Identifier: GPL-3.0-only
//! Deterministic Mulberry32 PRNG strictly isolated outside `BotView`.

use serde::{Deserialize, Serialize};

/// Deterministic 32-bit PRNG used for shuffles, coin flips, and random effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Mulberry32 {
    state: u32,
}

impl Mulberry32 {
    #[must_use]
    pub const fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    #[must_use]
    pub const fn state(self) -> u32 {
        self.state
    }

    pub fn next_u32(&mut self) -> u32 {
        let mut z = self.state.wrapping_add(0x6D2B_79F5);
        self.state = z;
        z = (z ^ (z >> 15)).wrapping_mul(z | 1);
        z ^= z.wrapping_add((z ^ (z >> 7)).wrapping_mul(z | 61));
        z ^ (z >> 14)
    }

    /// Rejection-sampled uniform integer in `[0, bound)`.
    ///
    /// # Panics
    /// Panics if `bound == 0`.
    pub fn next_u32_bound(&mut self, bound: u32) -> u32 {
        assert!(bound > 0, "bound must be non-zero");
        let zone = u32::MAX - u32::MAX % bound;
        loop {
            let value = self.next_u32();
            if value < zone {
                return value % bound;
            }
        }
    }

    pub fn next_usize_bound(&mut self, bound: usize) -> usize {
        assert!(bound > 0, "bound must be non-zero");
        let bound_u32 = u32::try_from(bound).expect("bound fits in u32");
        self.next_u32_bound(bound_u32) as usize
    }

    pub fn next_bool(&mut self) -> bool {
        self.next_u32() & 1 == 1
    }

    /// In-place Fisher-Yates shuffle.
    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        if slice.len() <= 1 {
            return;
        }
        for i in (1..slice.len()).rev() {
            let j = self.next_usize_bound(i + 1);
            slice.swap(i, j);
        }
    }
}
