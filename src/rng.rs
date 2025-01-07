use rand_xoshiro::Xoshiro128Plus;
use rand_core::{RngCore, SeedableRng};

pub struct Rng {
    rng: Xoshiro128Plus,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        let rng = Xoshiro128Plus::seed_from_u64(seed);
        Self { rng }
    }

    pub fn next(&mut self, max: u8) -> u8 {
        (self.rng.next_u32() % max as u32) as u8
    }
}