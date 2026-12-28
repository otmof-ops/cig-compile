// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! When each value and each variable is asked for on the way that runs.
//!
//! Where registers run out one is given up, and it matters which: what is
//! asked for by the next instruction would be loaded again by that one. The
//! code that runs is made from its first step to its last, so what lies ahead
//! can be looked up: for each value and each variable the steps that ask for
//! it, by their places in that order. The blocks lie in the order they were
//! filled, which is nearly the order they run in. Code that hardly ever runs
//! asks for nothing here.

use super::known::Known;
use crate::ir::{Function, Step, Value, Variable};

/// What asks for something, by its place among the steps that run.
#[derive(Default)]
pub(super) struct Later {
    /// How many values there are: the variables come behind them.
    values: usize,
    /// For each of them where its places begin in `at`, those that were passed
    /// left out, and where they end.
    from: Vec<(u32, u32)>,
    /// The places, each times two, and one more where it is a write.
    at: Vec<u32>,
}

/// When nothing that runs asks for it.
pub(super) const NEVER: u32 = u32::MAX;

impl Later {
    pub fn of(f: &Function, known: &Known) -> Later {
        let values = f.values();
        let mut from = vec![(0u32, 0u32); values + f.variables().len()];
        let each = |found: &mut dyn FnMut(usize, u32)| {
            let mut place = 0;
            let runs = known.order.iter().filter(|block| !f.is_cold(**block));
            for at in runs.flat_map(|block| f.steps_of(*block)) {
                if known.idle[at] {
                    continue;
                }
                place += 1;
                match f.step(at).0 {
                    Step::Read(var) => found(values + var.index(), 2 * place),
                    Step::Write(var, v) => {
                        found(v.index(), 2 * place);
                        found(values + var.index(), 2 * place + 1);
                    }
                    step => step.each_use(|v| found(v.index(), 2 * place)),
                }
            }
        };
        each(&mut |what, _| from[what].1 += 1);
        let mut all = 0;
        for (start, end) in &mut from {
            *start = all;
            all += *end;
            *end = *start;
        }
        let mut at = vec![0; all as usize];
        each(&mut |what, place| {
            let end = &mut from[what].1;
            at[*end as usize] = place;
            *end += 1;
        });
        Later { values, from, at }
    }

    /// The next one of `what` behind the step with that place.
    fn next(&mut self, what: usize, behind: u32) -> u32 {
        let (from, end) = &mut self.from[what];
        while from < end && self.at[*from as usize] / 2 <= behind {
            *from += 1;
        }
        match from < end {
            true => self.at[*from as usize],
            false => NEVER,
        }
    }

    /// The first step behind `behind` that uses the value.
    pub fn of_value(&mut self, v: Value, behind: u32) -> u32 {
        match self.next(v.index(), behind) {
            NEVER => NEVER,
            next => next / 2,
        }
    }

    /// The first step behind `behind` that reads the variable, if none writes
    /// it before that.
    pub fn of_variable(&mut self, var: Variable, behind: u32) -> u32 {
        match self.next(self.values + var.index(), behind) {
            next if next % 2 == 1 => NEVER,
            next => next / 2,
        }
    }
}
