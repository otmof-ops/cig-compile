// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! One variable for two that hold the same.
//!
//! The generator has a variable for each thing that ways bring another value of, and each loop
//! has its own. What a loop never touches goes from a variable of the loop around to one of this
//! loop's all the same, and back behind it. Each is a move, or a load and a store, and each of
//! the two wants a register.
//!
//! Such a write is a *copy*: what it puts there is what the other variable holds just then. Two
//! variables with a copy between them are one from here on, if neither is ever written while
//! what the other one holds is still asked for, but by another copy. Then the copies have
//! nothing to do and go.
//!
//! **What a variable holds is asked of the ways.** A value that was read of it is still that where
//! nothing wrote it in between, on any way there ([`One::is_still`]).
//!
//! A variable that is written once, before all else, is worth more than another one: a value
//! that was read of it is wherever that is. So it takes in only what is a copy of it everywhere.

use super::live::Live;
use super::ways::Ways;
use crate::ir::{Block, Said, Step, Type, Value, Variable};

/// How many writes two variables may have, or two sets of them, to be looked at: each is held
/// against what the other one holds there.
const MANY: usize = 96;

const NONE: u32 = u32::MAX;

/// A step that reads a variable or writes it, by its number.
#[derive(Clone, Copy)]
struct Touch {
    at: u32,
    /// What it writes, if it does.
    writes: Option<Value>,
}

struct One<'a> {
    all: &'a [Vec<Said>],
    ways: &'a Ways,
    live: &'a Live,
    /// For each block the number of its first step, and of the one behind its last.
    steps: Vec<(u32, u32)>,
    /// For each step its block.
    owner: Vec<Block>,
    /// What touches each variable, in the order of the steps: where a variable's begin, and all.
    begins: Vec<u32>,
    touches: Vec<Touch>,
    /// For each value that is read of a variable that one, and the step that reads it.
    read: Vec<Option<(Variable, u32)>>,
    /// The variables that are written once, before all else.
    steady: Vec<bool>,
    /// The one that stands for each variable, and the next one of those it stands for.
    is: Vec<u32>,
    next: Vec<u32>,
    /// The writes that put there what lies there.
    idle: Vec<bool>,
}

/// Make one variable of two wherever there's a copy between them and that is right. `steps` has
/// each block's steps, `types` the variables' types, and `live` says what is asked for where. It
/// gives how many copies went. If none did, nothing is changed.
pub(super) fn one(
    ways: &Ways,
    is_cold: impl Fn(Block) -> bool,
    types: &[Type],
    live: &Live,
    steps: &mut [Vec<Said>],
) -> usize {
    #[cfg(test)]
    if tests::KEEP.get() {
        return 0;
    }
    let mut this = One::of(ways, types.len(), live, steps);
    let mut copies: Vec<(u32, u32, Variable, Variable)> = Vec::new();
    for block in &ways.order {
        let from = this.steps[block.index()].0;
        for (at, (step, _)) in (from..).zip(&steps[block.index()]) {
            let Step::Write(to, v) = step else { continue };
            let Some((of, _)) = this.read[v.index()] else {
                continue;
            };
            if of != *to && types[of.index()] == types[to.index()] {
                // The innermost loops first, and what hardly ever runs last.
                let often = match is_cold(*block) {
                    true => 0,
                    false => 1 + ways.depth(*block),
                };
                copies.push((often, at, of, *to));
            }
        }
    }
    if copies.is_empty() {
        return 0;
    }
    copies.sort_by_key(|(often, at, ..)| (std::cmp::Reverse(*often), *at));
    for (_, _, a, b) in copies {
        this.come_together(a, b);
    }
    this.find_idle();
    this.part_the_others();
    let One {
        is,
        idle,
        steps: of,
        ..
    } = this;
    let mut went = 0;
    for block in &ways.order {
        let from = of[block.index()].0 as usize;
        let own = &mut steps[block.index()];
        let mut at = from;
        own.retain_mut(|(step, _)| {
            at += 1;
            if let Step::Read(var) | Step::Write(var, _) = step {
                *var = crate::ir::variable(is[var.index()]);
            }
            went += usize::from(idle[at - 1]);
            !idle[at - 1]
        });
    }
    went
}

impl One<'_> {
    fn of<'a>(ways: &'a Ways, count: usize, live: &'a Live, all: &'a [Vec<Said>]) -> One<'a> {
        let mut steps = vec![(0, 0); all.len()];
        let (mut owner, mut begins) = (Vec::new(), vec![0u32; count + 1]);
        let mut values = 0;
        for block in &ways.order {
            let own = &all[block.index()];
            let from = owner.len() as u32;
            owner.resize(owner.len() + own.len(), *block);
            steps[block.index()] = (from, owner.len() as u32);
            for (step, makes) in own {
                values = values.max(makes.end as usize);
                if let Step::Read(var) | Step::Write(var, _) = step {
                    begins[var.index() + 1] += 1;
                }
            }
        }
        for n in 0..count {
            begins[n + 1] += begins[n];
        }
        let mut next = begins.clone();
        let none = Touch {
            at: 0,
            writes: None,
        };
        let mut touches = vec![none; begins[count] as usize];
        let mut read = vec![None; values];
        let first = ways.order[0];
        let (mut writes, mut early) = (vec![0u32; count], vec![false; count]);
        for block in &ways.order {
            let from = steps[block.index()].0;
            for (at, (step, makes)) in (from..).zip(&all[block.index()]) {
                let (var, what) = match step {
                    Step::Read(var) => {
                        read[makes.start as usize] = Some((*var, at));
                        (var, None)
                    }
                    Step::Write(var, v) => {
                        // Before all else is in the first block, with no read in front of it.
                        early[var.index()] |=
                            *block == first && next[var.index()] == begins[var.index()];
                        writes[var.index()] += 1;
                        (var, Some(*v))
                    }
                    _ => continue,
                };
                touches[next[var.index()] as usize] = Touch { at, writes: what };
                next[var.index()] += 1;
            }
        }
        One {
            all,
            ways,
            live,
            idle: vec![false; owner.len()],
            steps,
            owner,
            begins,
            touches,
            read,
            steady: (0..count).map(|n| early[n] && writes[n] == 1).collect(),
            is: (0..count as u32).collect(),
            next: vec![NONE; count],
        }
    }

    /// The variables that this one stands for, itself the first.
    fn all(&self, var: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::successors(Some(var), |var| {
            Some(self.next[*var as usize]).filter(|next| *next != NONE)
        })
    }

    fn own(&self, var: u32) -> &[Touch] {
        let (from, to) = (self.begins[var as usize], self.begins[var as usize + 1]);
        &self.touches[from as usize..to as usize]
    }

    /// The writes of all that `var` stands for, but for those that change nothing.
    fn writes(&self, var: u32) -> impl Iterator<Item = (u32, Value)> + '_ {
        let all = self.all(var).flat_map(|var| self.own(var));
        let writes = all.filter_map(|touch| Some((touch.at, touch.writes?)));
        writes.filter(|(at, _)| !self.idle[*at as usize])
    }

    /// Whether what one of those holds behind the step `at` is read before it's written again.
    fn is_asked(&self, var: u32, at: u32) -> bool {
        let block = self.owner[at as usize];
        let end = self.steps[block.index()].1;
        self.all(var).any(|var| {
            let own = self.own(var);
            let next = own.partition_point(|touch| touch.at <= at);
            match own.get(next).filter(|touch| touch.at < end) {
                Some(touch) => touch.writes.is_none(),
                None => {
                    let mut asked = false;
                    let var = crate::ir::variable(var);
                    if let Some((Step::End(end), _)) = self.all[block.index()].last() {
                        end.each_way(|to| asked |= self.live.is(to, var));
                    }
                    asked
                }
            }
        })
    }

    /// Whether what `var` had behind the step `was` it still has in front of `at`, on every way
    /// from there to there. Every way to `at` passes that step.
    fn is_still(&self, var: u32, was: u32, at: u32) -> bool {
        let (from, to) = (self.owner[was as usize], self.owner[at as usize]);
        // Whether somebody may come from `to` back to it, and past the step that `was` is not.
        let again = self.ways.comes_again(to, from);
        self.writes(var).all(|(write, _)| {
            let block = self.owner[write as usize];
            if write == was || write == at && !again {
                return true;
            }
            if from == to {
                return block != from || write < was || write > at;
            }
            match block {
                block if block == from => write < was,
                block if block == to => write > at && !again,
                block => !self.ways.passes(from, block) || self.ways.passes(to, block) && !again,
            }
        })
    }

    /// Whether `v` is what `var` holds in front of the step `at`: it was read of it, or written
    /// to it, and is there still.
    fn holds(&self, var: u32, v: Value, at: u32) -> bool {
        if let Some((of, was)) = self.read[v.index()] {
            if self.is[of.index()] == var {
                return self.is_still(var, was, at);
            }
        }
        let to = self.owner[at as usize];
        let begins = self.steps[to.index()].0;
        // Of the writes that put it there one in the same block does: they stand side by side.
        let mut own = self.writes(var);
        own.any(|(write, what)| {
            what == v && (begins..at).contains(&write) && self.is_still(var, write, at)
        })
    }

    /// The two are one if that is right.
    fn come_together(&mut self, a: Variable, b: Variable) {
        let (a, b) = (self.is[a.index()], self.is[b.index()]);
        if a == b {
            return;
        }
        // The one that is steady takes in the other one, if any is.
        let (a, b) = match self.steady[b as usize] {
            true => (b, a),
            false => (a, b),
        };
        let many = self.writes(a).chain(self.writes(b)).take(MANY + 1).count() > MANY;
        if many || !self.may_be_one(a, b) || !self.may_be_one(b, a) {
            return;
        }
        let of: Vec<u32> = self.all(b).collect();
        for var in &of {
            self.is[*var as usize] = a;
        }
        let last = *of.last().expect("itself");
        self.next[last as usize] = std::mem::replace(&mut self.next[a as usize], b);
    }

    /// Whether nothing that `b` gets anywhere takes something from whoever asks `a`.
    fn may_be_one(&self, a: u32, b: u32) -> bool {
        let is_copied = self.steady[a as usize];
        self.writes(b).all(|(at, v)| {
            let is_free = !is_copied && !self.is_asked(a, at);
            is_free || self.holds(a, v, at)
        })
    }

    /// Those that are one, and no copy goes for it, are each its own again. One that does the work
    /// of two is asked for in more places, and has that to pay for.
    fn part_the_others(&mut self) {
        let mut helps = vec![false; self.is.len()];
        for var in 0..self.is.len() {
            let goes = |touch: &Touch| self.idle[touch.at as usize];
            helps[self.is[var] as usize] |= self.own(var as u32).iter().any(goes);
        }
        for var in 0..self.is.len() {
            if !helps[self.is[var] as usize] {
                self.is[var] = var as u32;
            }
        }
    }

    /// The writes that put there what lies there: copies of what the variable itself has. Each is
    /// taken for one until something is found to be written between the read and it.
    fn find_idle(&mut self) {
        let mut copies: Vec<(u32, u32, u32)> = Vec::new();
        for var in 0..self.is.len() as u32 {
            if self.is[var as usize] != var || self.next[var as usize] == NONE {
                continue;
            }
            for (at, v) in self.writes(var) {
                let read = self.read[v.index()].filter(|(of, _)| self.is[of.index()] == var);
                copies.extend(read.map(|(_, was)| (var, was, at)));
            }
        }
        copies
            .iter()
            .for_each(|(.., at)| self.idle[*at as usize] = true);
        loop {
            let left = copies.len();
            copies.retain(|(var, was, at)| {
                let is_still = self.is_still(*var, *was, *at);
                self.idle[*at as usize] = is_still;
                is_still
            });
            if copies.len() == left {
                return;
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::Cell;

    thread_local! {
        /// Whether every copy stays, for what a test wants to see of two variables.
        pub static KEEP: Cell<bool> = const { Cell::new(false) };
    }
}
