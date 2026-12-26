// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which words of a function's slots are zero where each block begins, on
//! every way there.
//!
//! cig keeps in slots what it knows of lists and maps, and a zero says that
//! it knows nothing. Behind each question to the runtime all of it is
//! forgotten, and mostly nothing was known. A word that is zero is neither
//! cleared nor asked.

use super::ways::Ways;
use crate::ir::{Block, Function, Op, Slot, Step, Value};

pub(super) struct Blank {
    /// For each slot the number of its first word.
    first: Vec<usize>,
    /// How many times 64 words there are.
    long: usize,
    bits: Vec<u64>,
}

impl Blank {
    /// `zero` says of a value whether it is known to be zero.
    pub fn of(f: &Function, ways: &Ways, zero: impl Fn(Value) -> bool) -> Blank {
        let mut words = 0;
        let mut first = Vec::with_capacity(f.slots().len());
        for bytes in f.slots() {
            first.push(words);
            words += *bytes as usize / 8;
        }
        let long = words.div_ceil(64);
        let mut this = Blank {
            first,
            long,
            // Until a way says otherwise all are.
            bits: vec![u64::MAX; long * f.blocks()],
        };
        if long == 0 {
            return this;
        }
        // What each block leaves: the words it cleared last, and the ones it
        // wrote something else to.
        let mut leaves = vec![[0u64; 2]; long * f.blocks()];
        for block in &ways.order {
            for at in f.steps_of(*block) {
                if let Step::Op(Op::SlotStore(v, slot, on)) = f.step(at).0 {
                    let word = this.word(*slot, *on);
                    let bit = 1 << (word % 64);
                    let [clear, other] = &mut leaves[block.index() * long + word / 64];
                    match zero(*v) {
                        true => (*clear, *other) = (*clear | bit, *other & !bit),
                        false => (*clear, *other) = (*clear & !bit, *other | bit),
                    }
                }
            }
        }
        let start = ways.order[0].index() * long;
        this.bits[start..start + long].fill(0);
        loop {
            let mut changed = false;
            for block in &ways.order[1..] {
                for n in 0..long {
                    let mut now = u64::MAX;
                    for from in &ways.into[block.index()] {
                        let [clear, other] = leaves[from.index() * long + n];
                        now &= this.bits[from.index() * long + n] & !other | clear;
                    }
                    let was = &mut this.bits[block.index() * long + n];
                    changed |= *was != now;
                    *was = now;
                }
            }
            if !changed {
                return this;
            }
        }
    }

    fn word(&self, slot: Slot, on: i32) -> usize {
        self.first[slot.index()] + on as usize / 8
    }

    /// A set for [`Blank::has`] and [`Blank::put`]: the words that are zero
    /// where the block begins.
    pub fn at(&self, block: Block) -> Vec<u64> {
        self.bits[block.index() * self.long..][..self.long].to_vec()
    }

    pub fn has(&self, set: &[u64], slot: Slot, on: i32) -> bool {
        let word = self.word(slot, on);
        set[word / 64] >> (word % 64) & 1 != 0
    }

    pub fn put(&self, set: &mut [u64], slot: Slot, on: i32, zero: bool) {
        let word = self.word(slot, on);
        let bit = 1 << (word % 64);
        match zero {
            true => set[word / 64] |= bit,
            false => set[word / 64] &= !bit,
        }
    }
}
