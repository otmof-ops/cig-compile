// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which registers the frame may not have yet.
//!
//! A body keeps a register of known type in a machine register and
//! writes it to its place in the frame where something else reads the
//! frame next: the runtime asked to run an instruction, the interpreter,
//! a way out. Between two such places most registers do not change. A
//! loop's limit and its step, a number read before the loop, a sum this
//! turn left alone: their places still have what the last store or the
//! last load left there, and a store would write the same again, at
//! every question a turn asks.
//!
//! [`Unstored`] says, for each instruction, the registers that may be
//! in a machine register alone when it begins. It is a forward pass
//! over the bytecode's flow, from nothing to a least fixed point: on
//! two ways that meet, a register one of them left unstored is unstored.
//!
//! - **Written by machine code** ([`Step::writes`]): unstored from there
//!   on. One whose result the form leaves in the frame, and one that is
//!   read back from there (a guarded result), is not among them.
//! - **Every held register is stored** ([`Step::stores`]) where the
//!   interpreter runs the instruction and where its form asks the
//!   runtime on every way through it: nothing is unstored after it but
//!   what the store left out ([`Step::skips`]: nobody reads that again
//!   before it is written). A form that asks only where its operands are
//!   not what it covers stores nothing on its own way.
//! - **A register that is not held** is in the frame. Where two ways
//!   meet at an instruction that does not hold it, each way stores it
//!   first, so it leaves the set there.
//! - **Where a body is entered** every held register was just read from
//!   the frame: nothing is unstored.
//!
//! A turn of a loop is one piece of code for its first turn and for
//! every other, so a register the loop only reads and that came to it
//! unstored would be stored by each turn's first question. A loop that
//! asks at every turn ([`Loop`]) has such registers stored on the way
//! into it, once, and its turns store what they change.
//!
//! It leans to the safe side: a register in the set is stored, which
//! costs what it always did. One missing from it would leave an old
//! value in the frame, so a body can be built to look
//! ([`crate::Mode::Audited`]): where a store is left out it compares the
//! place with the machine register.

use std::collections::BTreeMap;

use crate::flow::Flow;

/// One instruction as the pass sees it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    /// Every held register is stored on every way through it.
    pub(crate) stores: bool,
    /// What such a store leaves out, a bit a register.
    pub(crate) skips: Vec<u64>,
    /// By the pc it goes on at: the registers it writes on that way,
    /// each with whether its new value is in a machine register alone.
    pub(crate) writes: Vec<(u32, Vec<(u32, bool)>)>,
}

/// A loop that stores every held register at each of its turns.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Loop {
    /// Its first pc.
    pub(crate) start: u32,
    /// The registers nothing in it writes. Each is stored on the way in,
    /// and so has nothing to store on the way of a turn.
    pub(crate) unwritten: Vec<u32>,
}

/// For each instruction, and for each way from one to the next, the
/// registers whose place in the frame may not have their value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unstored {
    before: BTreeMap<u32, Vec<u64>>,
    on: BTreeMap<(u32, u32), Vec<u64>>,
    /// By a loop's first pc: what is stored on a way to it.
    into: BTreeMap<u32, Vec<u64>>,
}

fn has(row: &[u64], r: u32) -> bool {
    row.get((r / 64) as usize)
        .is_some_and(|w| w & (1 << (r % 64)) != 0)
}

fn put(row: &mut [u64], r: u32, yes: bool) {
    if let Some(w) = row.get_mut((r / 64) as usize) {
        match yes {
            true => *w |= 1 << (r % 64),
            false => *w &= !(1 << (r % 64)),
        }
    }
}

impl Unstored {
    /// The pass over `flow`, whose instruction at each pc `step` tells
    /// and `held` says the registers held as it begins, with `loops`
    /// storing on the way in.
    pub(crate) fn of<H: Fn(u32) -> bool>(
        flow: &Flow,
        step: impl Fn(u32) -> Step,
        held: impl Fn(u32) -> H,
        loops: &[Loop],
    ) -> Unstored {
        let words = (flow.reg_count as usize).div_ceil(64).max(1);
        let steps: BTreeMap<u32, Step> = flow.pcs.iter().map(|pc| (*pc, step(*pc))).collect();
        let hold: BTreeMap<u32, Vec<u64>> = flow
            .pcs
            .iter()
            .map(|pc| {
                let mut row = vec![0; words];
                let held = held(*pc);
                for r in 0..flow.reg_count {
                    put(&mut row, r, held(r));
                }
                (*pc, row)
            })
            .collect();
        let mut into = BTreeMap::new();
        for l in loops {
            let mut row = vec![0; words];
            for r in &l.unwritten {
                put(&mut row, *r, true);
            }
            into.insert(l.start, row);
        }
        let mut this = Unstored {
            before: flow.pcs.iter().map(|pc| (*pc, vec![0; words])).collect(),
            on: BTreeMap::new(),
            into,
        };
        loop {
            let mut changed = false;
            for pc in &flow.pcs {
                let (Some(step), Some(before)) = (steps.get(pc), this.before.get(pc)) else {
                    continue;
                };
                let mut left = before.clone();
                if step.stores {
                    let mut skips = step.skips.iter();
                    for w in &mut left {
                        *w &= skips.next().copied().unwrap_or(0);
                    }
                }
                for to in flow.succs.get(pc).into_iter().flatten() {
                    let mut row = left.clone();
                    let on_way = step.writes.iter().filter(|(at, _)| at == to);
                    for (r, alone) in on_way.flat_map(|(_, regs)| regs) {
                        put(&mut row, *r, *alone);
                    }
                    let mut come = row.clone();
                    if let Some(stored) = this.into.get(to) {
                        for (c, s) in come.iter_mut().zip(stored) {
                            *c &= !s;
                        }
                    }
                    if let (Some(next), Some(hold)) = (this.before.get_mut(to), hold.get(to)) {
                        for ((n, c), h) in next.iter_mut().zip(&come).zip(hold) {
                            changed |= *n | (c & h) != *n;
                            *n |= c & h;
                        }
                    }
                    this.on.insert((*pc, *to), row);
                }
            }
            if !changed {
                return this;
            }
        }
    }

    /// Whether `r` is to be stored on the way from `from` to `to`, a
    /// loop's first pc, for the turns of the loop that only read it. On
    /// the way of a turn it never is: it was stored on the way in, and
    /// nothing in the loop writes it.
    pub(crate) fn on_way_in(&self, from: u32, to: u32, r: u32) -> bool {
        self.into.get(&to).is_some_and(|row| has(row, r)) && self.on(from, to, r)
    }

    /// Whether the place of `r` may not have its value as the
    /// instruction at `pc` begins. A pc the pass does not know: it may
    /// not.
    pub(crate) fn before(&self, pc: u32, r: u32) -> bool {
        self.before.get(&pc).is_none_or(|row| has(row, r))
    }

    /// The same when the instruction at `from` has run and the bytecode
    /// goes on at `to`, before anything is stored for `to`.
    pub(crate) fn on(&self, from: u32, to: u32, r: u32) -> bool {
        self.on.get(&(from, to)).is_none_or(|row| has(row, r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// A flow of `ways`: each pc and where it goes on.
    fn flow(reg_count: u32, ways: &[(u32, &[u32])]) -> Flow {
        Flow {
            leaders: Vec::new(),
            succs: ways.iter().map(|(pc, to)| (*pc, to.to_vec())).collect(),
            loop_heads: BTreeSet::new(),
            cells: BTreeSet::new(),
            ends_a_cell: false,
            shares: BTreeSet::new(),
            begins: BTreeMap::new(),
            handlers: false,
            handler_entries: Vec::new(),
            quiet: None,
            raised_again: BTreeSet::new(),
            raises: BTreeSet::new(),
            resumes: vec![0],
            pcs: ways.iter().map(|(pc, _)| *pc).collect(),
            reg_count,
            small: BTreeMap::new(),
            typed: BTreeMap::new(),
            bare: BTreeMap::new(),
            walks: BTreeMap::new(),
            through: BTreeMap::new(),
            entered: BTreeMap::new(),
            functions: 0,
            own: BTreeSet::new(),
            names: crate::names::Names::default(),
            captured: Vec::new(),
        }
    }

    fn writes(to: u32, regs: &[(u32, bool)]) -> Step {
        Step {
            writes: vec![(to, regs.to_vec())],
            ..Step::default()
        }
    }

    fn stores() -> Step {
        Step {
            stores: true,
            ..Step::default()
        }
    }

    fn rows(u: &Unstored, flow: &Flow) -> Vec<Vec<u32>> {
        let row = |pc: &u32| (0..flow.reg_count).filter(|r| u.before(*pc, *r)).collect();
        flow.pcs.iter().map(row).collect()
    }

    /// A loop that asks the runtime each turn: 0 writes R0 (a limit) and
    /// R1 (a sum); 1 is the loop's first instruction and asks; 2 adds to
    /// R1; 3 turns back to 1 or goes on to 4, which asks again. With
    /// nothing stored on the way in, each turn's question stores the
    /// limit; with it stored there, a turn stores its sum alone.
    #[test]
    fn a_loop_stores_what_a_turn_changed_and_its_limit_on_the_way_in() {
        let f = flow(
            3,
            &[(0, &[1]), (1, &[2]), (2, &[3]), (3, &[1, 4]), (4, &[])],
        );
        let step = |pc: u32| match pc {
            0 => writes(1, &[(0, true), (1, true)]),
            1 | 4 => stores(),
            2 => writes(3, &[(1, true)]),
            _ => Step::default(),
        };
        let u = Unstored::of(&f, step, |_| |_| true, &[]);
        assert_eq!(rows(&u, &f), [vec![], vec![0, 1], vec![], vec![1], vec![1]]);
        assert!(u.on(0, 1, 0) && !u.on(3, 1, 0) && u.on(3, 1, 1));
        assert!(!u.on_way_in(0, 1, 0));
        let turns = Loop {
            start: 1,
            unwritten: vec![0, 2],
        };
        let u = Unstored::of(&f, step, |_| |_| true, &[turns]);
        assert_eq!(rows(&u, &f), [vec![], vec![1], vec![], vec![1], vec![1]]);
        // The limit is what is stored on the way in: the sum is the
        // loop's to change, and R2 was never unstored. A turn stores
        // nothing on its way.
        let stored = |from: u32| (0..3).filter(|r| u.on_way_in(from, 1, *r)).collect();
        let (first, turn): (Vec<u32>, Vec<u32>) = (stored(0), stored(3));
        assert_eq!((first, turn), (vec![0], vec![]));
        assert!(u.on(0, 1, 0), "before anything is stored for the loop");
    }

    /// A question before the loop stores its limit for all its turns.
    #[test]
    fn what_was_stored_before_a_loop_that_does_not_write_it_stays_stored() {
        let f = flow(2, &[(0, &[1]), (1, &[2]), (2, &[3]), (3, &[2])]);
        let step = |pc: u32| match pc {
            0 => writes(1, &[(0, true)]),
            1 | 2 => stores(),
            _ => writes(2, &[(1, true)]),
        };
        let u = Unstored::of(&f, step, |_| |_| true, &[]);
        assert_eq!(rows(&u, &f), [vec![], vec![0], vec![1], vec![]]);
    }

    /// A register one of two ways left unstored is unstored where they
    /// meet, and a write that leaves its value in the frame stores it.
    #[test]
    fn a_meeting_keeps_what_either_way_left_unstored() {
        let f = flow(3, &[(0, &[1, 2]), (1, &[3]), (2, &[3]), (3, &[])]);
        let step = |pc: u32| match pc {
            1 => writes(3, &[(0, true), (2, true)]),
            2 => writes(3, &[(1, true), (2, false)]),
            _ => Step::default(),
        };
        let u = Unstored::of(&f, step, |_| |_| true, &[]);
        assert_eq!(rows(&u, &f)[3], [0, 1, 2]);
        assert!(!u.on(2, 3, 2) && u.on(1, 3, 2));
        // Written again to the frame, on every way: stored.
        let again = |pc: u32| match pc {
            0 => Step {
                writes: vec![(1, vec![(0, true)]), (2, vec![(0, true)])],
                ..Step::default()
            },
            1 | 2 => writes(3, &[(0, false)]),
            _ => Step::default(),
        };
        let u = Unstored::of(&f, again, |_| |_| true, &[]);
        assert_eq!(rows(&u, &f), [vec![], vec![0], vec![0], vec![]]);
    }

    /// A register that is not held where the way leads was stored on
    /// the way; and what a store leaves out stays unstored.
    #[test]
    fn a_register_not_held_leaves_the_set_and_one_not_stored_does_not() {
        let f = flow(2, &[(0, &[1]), (1, &[2]), (2, &[3]), (3, &[])]);
        let step = |pc: u32| match pc {
            0 => writes(1, &[(0, true), (1, true)]),
            1 => Step {
                stores: true,
                skips: vec![0b10],
                ..Step::default()
            },
            _ => Step::default(),
        };
        let u = Unstored::of(&f, step, |pc| move |r| r == 0 || pc < 3, &[]);
        assert_eq!(rows(&u, &f), [vec![], vec![0, 1], vec![1], vec![]]);
        assert!(u.on(2, 3, 1), "on the way to where it is not held");
        // A skip of a register that was stored does not unstore it.
        let step = |pc: u32| match pc {
            1 => Step {
                stores: true,
                skips: vec![0b11],
                ..Step::default()
            },
            _ => Step::default(),
        };
        let u = Unstored::of(&f, step, |_| |_| true, &[]);
        assert_eq!(rows(&u, &f), vec![Vec::<u32>::new(); 4]);
    }

    /// What the pass does not know is stored.
    #[test]
    fn a_pc_or_a_way_it_does_not_know_may_be_unstored() {
        let f = flow(1, &[(0, &[1]), (1, &[])]);
        let u = Unstored::of(&f, |_| Step::default(), |_| |_| true, &[]);
        assert!(!u.before(1, 0) && !u.on(0, 1, 0));
        assert!(u.before(7, 0) && u.on(1, 0, 0));
    }
}
