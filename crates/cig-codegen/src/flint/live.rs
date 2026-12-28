// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which variables are asked for from the start of each block on, before
//! they are written.

use crate::ir::{Block, Function, Step, Variable};

/// A set of variables, a bit each.
pub(super) fn has(set: &[u64], var: Variable) -> bool {
    set[var.index() / 64] >> (var.index() % 64) & 1 != 0
}

pub(super) fn put(set: &mut [u64], var: Variable, is: bool) {
    let bit = 1 << (var.index() % 64);
    match is {
        true => set[var.index() / 64] |= bit,
        false => set[var.index() / 64] &= !bit,
    }
}

/// The numbers in a set, from the least on.
pub(super) fn each_of(set: &[u64]) -> impl Iterator<Item = usize> + '_ {
    set.iter().enumerate().flat_map(|(word, bits)| {
        let next = |bits: &u64| Some(bits & (bits - 1)).filter(|bits| *bits != 0);
        let left = std::iter::successors(Some(*bits).filter(|bits| *bits != 0), next);
        left.map(move |bits| word * 64 + bits.trailing_zeros() as usize)
    })
}

/// One such set for each block.
pub(super) struct Live {
    words: usize,
    bits: Vec<u64>,
}

impl Live {
    /// `after` has the blocks a way leads to, each after all that it leads to
    /// but for the ways back of loops. `ways` says where one leads to, and
    /// `steps` what it does, from its last step to its first.
    pub fn of<W, S>(f: &Function, after: &[Block], ways: W, steps: S) -> Live
    where
        W: Fn(Block, &mut dyn FnMut(Block)),
        S: Fn(Block, &mut dyn FnMut(&Step)),
    {
        Live::over(
            f.variables().len(),
            f.blocks(),
            after,
            ways,
            |block, each| {
                steps(block, &mut |step| match step {
                    Step::Write(var, _) => each(*var, false),
                    Step::Read(var) => each(*var, true),
                    _ => {}
                })
            },
        )
    }

    /// The same of `count` things of any kind that have the numbers of
    /// variables: `steps` says of each, from a block's last step to its
    /// first, where it is asked for (true) and where it is made anew.
    pub fn over<W, S>(count: usize, blocks: usize, after: &[Block], ways: W, steps: S) -> Live
    where
        W: Fn(Block, &mut dyn FnMut(Block)),
        S: Fn(Block, &mut dyn FnMut(Variable, bool)),
    {
        let words = count.div_ceil(64);
        let mut live = Live {
            words,
            bits: vec![0; words * blocks],
        };
        let mut now = live.none();
        loop {
            let mut changed = false;
            for block in after {
                live.at_the_end(*block, &ways, &mut now);
                steps(*block, &mut |one, asked| put(&mut now, one, asked));
                let start = block.index() * live.words;
                let was = &mut live.bits[start..start + live.words];
                if *was != now[..] {
                    was.copy_from_slice(&now);
                    changed = true;
                }
            }
            if !changed {
                return live;
            }
        }
    }

    /// A set with nothing in it.
    pub fn none(&self) -> Vec<u64> {
        vec![0; self.words]
    }

    /// What is asked for behind a block's last step.
    pub fn at_the_end<W>(&self, block: Block, ways: W, now: &mut [u64])
    where
        W: Fn(Block, &mut dyn FnMut(Block)),
    {
        now.fill(0);
        ways(block, &mut |to| {
            let there = self.of_block(to);
            now.iter_mut().zip(there).for_each(|(now, to)| *now |= to);
        });
    }

    pub fn of_block(&self, block: Block) -> &[u64] {
        &self.bits[block.index() * self.words..][..self.words]
    }

    pub fn is(&self, block: Block, var: Variable) -> bool {
        has(self.of_block(block), var)
    }

    /// A step was moved: from here on the variable is asked for there.
    pub fn asks(&mut self, block: Block, var: Variable) {
        let start = block.index() * self.words;
        put(&mut self.bits[start..start + self.words], var, true);
    }
}
