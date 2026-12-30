// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What is looked up of a function before the first byte of it is made:
//! everything that a pass from front to back cannot see yet.

use super::fold::Constant;
use super::live::{each_of, has, put, Live};
use crate::ir::{Block, End, Function, Step, Value, Variable};

/// What a value is wherever it is used, so that it needs no place.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Same {
    /// An int.
    Int(i64),
    /// A float, by its bits.
    Float(u64),
    /// What a variable holds that is written once, before all else.
    Var(Variable),
}

pub(super) struct Known {
    /// The blocks a way leads to, in the order their code lies in: the ones
    /// that run in the order they were filled, and behind them the cold ones.
    /// A block that does nothing but go on in another is not among them.
    pub order: Vec<Block>,
    /// Where a way to each block goes: past those that only go on.
    goes: Vec<Block>,
    /// For each block the one it is entered from, where that one's code lies
    /// before it and what is known at that way's start is known here:
    ///
    /// - there is one way in, or
    /// - all ways come from blocks that the same was known in. The first of
    ///   them that is not cold says where things are, and each other one
    ///   brings there what is needed here ([`Known::rejoined`]).
    pub from: Vec<Option<Block>>,
    /// The blocks of the second kind.
    pub rejoined: Vec<bool>,
    /// For each of those the variables that are written on one of its ways and
    /// not on all, since they parted.
    pub changed: Vec<Vec<Variable>>,
    /// For each of those the last block that all of its ways pass.
    pub parted: Vec<Block>,
    /// For each block that is entered from one, the values made before it
    /// that are used in it, or in what is entered from it.
    pub needs: Vec<Vec<Value>>,
    /// How often each value is used by what is done.
    pub uses: Vec<u32>,
    /// The values that are used where nothing is known any more of the
    /// registers at their making: they have a home.
    pub far: Vec<bool>,
    /// The values that are the same everywhere.
    pub same: Vec<Option<Same>>,
    /// The steps that are not done, because nobody uses what they make or
    /// reads what they write.
    pub idle: Vec<bool>,
    /// The variables that may be read before they are written.
    pub zero: Vec<Variable>,
    /// For each block its place in [`Known::order`].
    pub place: Vec<usize>,
    /// The variables that are written once, before all else.
    pub steady: Vec<bool>,
    /// The variables that are read from the start of each block on, before
    /// they are written.
    live: Live,
}

impl Known {
    /// Of a function, and of its values that are known ([`super::fold`]).
    pub fn of(f: &Function, constants: &[Option<Constant>]) -> Result<Known, String> {
        let first = f.filled().next().ok_or("nothing is filled")?;
        let blocks = f.blocks();
        let goes = goes(f, first);
        let each_way = |block: Block, way: &mut dyn FnMut(Block)| {
            f.each_way(block, |to| way(goes[to.index()]));
        };

        // The blocks a way leads to, each after all that it leads to but for
        // the ways back of loops, and how many ways lead to each.
        let (mut ways_in, mut after) = (vec![0u32; blocks], Vec::new());
        let mut open = vec![(first, false)];
        while let Some((block, left)) = open.pop() {
            if left {
                after.push(block);
                continue;
            }
            if std::mem::replace(&mut ways_in[block.index()], 1) > 0 {
                continue;
            }
            open.push((block, true));
            each_way(block, &mut |to| {
                if ways_in[to.index()] == 0 {
                    open.push((to, false));
                }
            });
        }
        let reached: Vec<bool> = ways_in.iter().map(|n| *n > 0).collect();
        ways_in.fill(0);
        ways_in[first.index()] = 1;
        for block in &after {
            each_way(*block, &mut |to| ways_in[to.index()] += 1);
        }

        // The order the code lies in, and where each block is entered from.
        // Those that were laid apart lie behind the others that run.
        // Those that hardly ever run lie last, each behind all that lead to it but for
        // the ways back: whoever filled them did so in an order of its own.
        let there = |block: &Block| reached[block.index()] && !f.is_cold(*block);
        let warm = f.filled().filter(there);
        let (apart, warm): (Vec<Block>, Vec<Block>) = warm.partition(|block| f.is_apart(*block));
        let cold = after.iter().rev().copied();
        let cold: Vec<Block> = cold.filter(|block| f.is_cold(*block)).collect();
        let order = [warm, apart, cold].concat();
        if order.first() != Some(&first) {
            return Err("the first block is cold".to_string());
        }
        // What each value is, and how often each variable is written.
        let mut same: Vec<Option<Same>> = constants
            .iter()
            .map(|one| match one {
                Some(Constant::Int(n)) => Some(Same::Int(*n)),
                Some(Constant::Float(bits)) => Some(Same::Float(*bits)),
                None => None,
            })
            .collect();
        let mut writes = vec![0u32; f.variables().len()];
        for at in order.iter().flat_map(|block| f.steps_of(*block)) {
            if let Step::Write(var, _) = f.step(at).0 {
                writes[var.index()] += 1;
            }
        }
        let mut early = vec![false; writes.len()];
        for at in f.steps_of(first) {
            match f.step(at).0 {
                Step::Read(var) if !early[var.index()] => writes[var.index()] = 2,
                Step::Write(var, _) => early[var.index()] = true,
                _ => {}
            }
        }
        let steady: Vec<bool> = (0..writes.len())
            .map(|n| early[n] && writes[n] == 1)
            .collect();
        for at in order.iter().flat_map(|block| f.steps_of(*block)) {
            if let (Step::Read(var), makes) = f.step(at) {
                if steady[var.index()] {
                    same[makes.start as usize] = Some(Same::Var(*var));
                }
            }
        }

        let live = Live::of(f, &after, each_way, |block, step| {
            f.steps_of(block).rev().for_each(|at| step(f.step(at).0));
        });
        let mut now = live.none();

        // From the last step to the first: what is used, and what is idle.
        // Each block comes after all that its values are used in.
        let mut uses = vec![0u32; f.values()];
        let mut idle = vec![false; f.len()];
        for block in &after {
            live.at_the_end(*block, each_way, &mut now);
            for at in f.steps_of(*block).rev() {
                let (step, makes) = f.step(at);
                let unused = makes.into_iter().all(|v| uses[v as usize] == 0);
                match step {
                    Step::Write(var, _) => {
                        idle[at] = !has(&now, *var);
                        put(&mut now, *var, false);
                    }
                    Step::Read(var) => {
                        idle[at] = unused;
                        if !unused {
                            put(&mut now, *var, true);
                        }
                    }
                    step => idle[at] = unused && step.only_makes(),
                }
                if idle[at] {
                    continue;
                }
                // A constant is known without the step that makes it.
                step.each_use(|v| {
                    let constant = matches!(same[v.index()], Some(Same::Int(_) | Same::Float(_)));
                    uses[v.index()] += u32::from(!constant);
                });
            }
        }
        let zero = (0..writes.len() as u32).map(crate::ir::variable);
        let zero = zero.filter(|var| live.is(first, *var)).collect();

        Ok(Known {
            goes,
            from: vec![None; blocks],
            rejoined: vec![false; blocks],
            needs: vec![Vec::new(); blocks],
            uses,
            changed: vec![Vec::new(); blocks],
            parted: vec![first; blocks],
            far: vec![false; f.values()],
            same,
            idle,
            zero,
            place: place(&order, blocks),
            steady,
            live,
            order,
        })
    }

    /// The blocks a block may go on in, one after another.
    pub fn each_way(&self, f: &Function, block: Block, mut way: impl FnMut(Block)) {
        f.each_way(block, |to| way(self.goes(to)));
    }

    /// The block a way to `to` ends in.
    pub fn goes(&self, to: Block) -> Block {
        self.goes[to.index()]
    }

    /// Find where each block is entered from, and what that says of the
    /// values. `alike` says of two blocks that their variables are in the
    /// same registers: only such a one is rejoined.
    pub fn connect(&mut self, f: &Function, alike: impl Fn(Block, Block) -> bool) {
        let mut ways_in: Vec<Vec<Block>> = vec![Vec::new(); f.blocks()];
        for block in &self.order {
            self.each_way(f, *block, |to| ways_in[to.index()].push(*block));
        }
        let before = |a: Block, b: Block| self.place[a.index()] < self.place[b.index()];
        // Of several ways in, the first in the order says where things are.
        let first_way = |block: Block| {
            let ways = ways_in[block.index()].iter().copied();
            ways.min_by_key(|way| self.place[way.index()])
        };
        let mut from: Vec<Option<Block>> = vec![None; f.blocks()];
        let mut rejoined = vec![false; f.blocks()];
        // The first block of all those whose registers are known from it.
        let mut root: Vec<Block> = (0..f.blocks() as u32).map(crate::ir::block).collect();
        // The warm blocks first, in their order. A cold block that leads back to one
        // is looked at before that, and after all that lead to it itself. If one of
        // those is a warm block further down, it is a way back of a loop and no way
        // aside: it waits for the end, when all warm ones are done.
        let mut done = vec![false; f.blocks()];
        let mut begun = vec![false; f.blocks()];
        // For which warm block a cold one was looked at last, and had to wait.
        let mut waits: Vec<Option<Block>> = vec![None; f.blocks()];
        let (cold, warm): (Vec<Block>, Vec<Block>) =
            self.order.iter().partition(|block| f.is_cold(**block));
        for block in warm.into_iter().chain(cold) {
            let mut open = vec![block];
            while let Some(next) = open.last().copied() {
                let n = next.index();
                let ways = &ways_in[n];
                if !begun[n] {
                    begun[n] = true;
                    let is_behind = |way: &Block| !f.is_cold(next) || before(*way, next);
                    let cold = ways.iter().copied().filter(|way| f.is_cold(*way));
                    let is_new =
                        |way: &Block| !begun[way.index()] && waits[way.index()] != Some(block);
                    open.extend(cold.filter(is_behind).filter(is_new));
                    continue;
                }
                open.pop();
                if done[n] {
                    continue;
                }
                let is_early = |way: &Block| !done[way.index()] && !f.is_cold(block);
                if next != block && ways.iter().any(is_early) {
                    (begun[n], waits[n]) = (false, Some(block));
                    continue;
                }
                done[n] = true;
                if next == self.order[0] {
                    continue;
                }
                let one = match (&ways[..], f.is_cold(next)) {
                    ([one], _) if before(*one, next) => Some(*one),
                    (_, true) => first_way(next),
                    // Its first way in that runs.
                    _ => {
                        let warm = ways.iter().copied().filter(|way| !f.is_cold(*way));
                        warm.min_by_key(|way| self.place[way.index()])
                    }
                };
                // Everything is where it is at the end of that one, if each other way
                // comes from under the same root and none goes back.
                let is_one = |one: &Block| {
                    ways.len() == 1 && before(*one, next)
                        || alike(*one, next)
                            && ways.iter().all(|way| {
                                let is_before =
                                    f.is_cold(*way) && !f.is_cold(next) || before(*way, next);
                                is_before
                                    && done[way.index()]
                                    && root[way.index()] == root[one.index()]
                            })
                };
                from[n] = one.filter(is_one);
                rejoined[n] = from[n].is_some() && ways.len() > 1;
                let Some(own) = from[n] else { continue };
                root[n] = root[own.index()];
                if rejoined[n] {
                    let up = |block: Block| from[block.index()];
                    let (changed, parted) = self.changed_on(f, ways, up, &rejoined);
                    (self.changed[n], self.parted[n]) = (changed, parted);
                }
            }
        }

        // The values that are used under another root than they are made. What
        // a block takes lies at home, but for the first one's: a way to the
        // block may be made after all the block's own uses are.
        let mut made = vec![self.order[0]; f.values()];
        let mut far = vec![false; f.values()];
        for block in &self.order {
            for at in f.steps_of(*block) {
                f.step(at).1.for_each(|v| made[v as usize] = *block);
            }
            for v in f.takes(*block) {
                made[v.index()] = *block;
                far[v.index()] = *block != self.order[0];
            }
        }
        for block in &self.order {
            for at in f.steps_of(*block).filter(|at| !self.idle[*at]) {
                f.step(at).0.each_use(|v| {
                    far[v.index()] |= root[made[v.index()].index()] != root[block.index()];
                });
            }
        }

        // What each block needs of what was made before it: what it uses,
        // what the blocks entered from it need, and what a block that it
        // rejoins does. So each comes after all it leads to: the warm ones from
        // the last to the first, and a cold one before the last of those that
        // lead to it.
        let mut hang: Vec<Vec<Block>> = vec![Vec::new(); f.blocks()];
        for block in &self.order {
            if let Some(from) = from[block.index()] {
                hang[from.index()].push(*block);
            }
        }
        let mut needs: Vec<Vec<Value>> = vec![Vec::new(); f.blocks()];
        let mut done = vec![false; f.blocks()];
        let mut begun = vec![false; f.blocks()];
        for start in self.order.iter().rev() {
            let mut open = vec![*start];
            while let Some(block) = open.last().copied() {
                let mut leads = hang[block.index()].clone();
                self.each_way(f, block, |to| {
                    if rejoined[to.index()] && from[to.index()] != Some(block) {
                        leads.push(to);
                    }
                });
                if !begun[block.index()] {
                    begun[block.index()] = true;
                    open.extend(leads.iter().filter(|to| !begun[to.index()]));
                    continue;
                }
                open.pop();
                if done[block.index()] {
                    continue;
                }
                done[block.index()] = true;
                let mut own: Vec<Value> = Vec::new();
                let mut add = |v: Value| {
                    let near = self.same[v.index()].is_none() && !far[v.index()];
                    if near && made[v.index()] != block && !own.contains(&v) {
                        own.push(v);
                    }
                };
                for at in f.steps_of(block).filter(|at| !self.idle[*at]) {
                    f.step(at).0.each_use(&mut add);
                }
                for to in &leads {
                    needs[to.index()].iter().copied().for_each(&mut add);
                }
                needs[block.index()] = own;
            }
        }
        self.from = from;
        self.rejoined = rejoined;
        self.far = far;
        self.needs = needs;
    }

    /// Whether `var` is written on a way to `block`, further down than where its ways
    /// parted.
    pub fn is_changed(&self, block: Block, var: Variable) -> bool {
        let changed = &self.changed[block.index()];
        let found = changed.binary_search_by_key(&var.index(), |var| var.index());
        found.is_ok()
    }

    /// The variables that are written by a block that some of the ways pass
    /// and not all of them, in the order of their numbers, and the last block
    /// that all of them do. `up` says what a block on a way is entered from,
    /// and `rejoined` which ones are entered from others too: those bring what
    /// changed there.
    fn changed_on(
        &self,
        f: &Function,
        ways: &[Block],
        up: impl Fn(Block) -> Option<Block>,
        rejoined: &[bool],
    ) -> (Vec<Variable>, Block) {
        let place = |block: Block| self.place[block.index()];
        let mut changed: Vec<Variable> = Vec::new();
        let mut known = self.live.none();
        let mut add = |var: Variable| {
            if !has(&known, var) {
                put(&mut known, var, true);
                changed.push(var);
            }
        };
        let sorted = |mut changed: Vec<Variable>| {
            changed.sort_unstable_by_key(|var| var.index());
            changed
        };
        // Each way from its end up, the one that lies furthest down first,
        // until all of them are in one block. The ways of a block that is
        // rejoined on one of them parted there or further up.
        let mut at = ways.to_vec();
        let mut highest = usize::MAX;
        loop {
            let last = at.iter().copied().max_by_key(|block| place(*block));
            let last = last.expect("a block has a way in");
            if at.iter().all(|block| *block == last) && place(last) <= highest {
                return (sorted(changed), last);
            }
            for var in &self.changed[last.index()] {
                add(*var);
            }
            for step in f.steps_of(last) {
                if let Step::Write(var, _) = f.step(step).0 {
                    add(*var);
                }
            }
            if rejoined[last.index()] {
                highest = highest.min(place(self.parted[last.index()]));
            }
            let Some(above) = up(last) else {
                return (sorted(changed), last);
            };
            at.iter_mut()
                .filter(|block| **block == last)
                .for_each(|block| *block = above);
        }
    }

    /// Whether what the variable holds is asked for from the start of the
    /// block on.
    pub fn is_live(&self, block: Block, var: Variable) -> bool {
        self.steady[var.index()] || self.live.is(block, var)
    }
}

/// Which variables are asked for at one place, anywhere in a function, and
/// which are asked for behind a call that runs ([`Known::lives`]).
pub(super) struct Lives {
    words: usize,
    /// For each variable those it meets, a bit each.
    meet: Vec<u64>,
    over_a_call: Vec<bool>,
}

impl Lives {
    /// Whether somewhere both are asked for: one is written where the other
    /// is still to be read, or both are read before either is written.
    pub fn meet(&self, a: Variable, b: Variable) -> bool {
        a == b || has(&self.meet[a.index() * self.words..][..self.words], b)
    }

    /// Whether the variable is asked for behind a call that may use the
    /// registers, in a block that runs.
    pub fn over_a_call(&self, var: Variable) -> bool {
        self.over_a_call[var.index()]
    }
}

impl Known {
    /// Which variables' lives meet.
    ///
    /// A variable's place is taken wherever the variable is asked for, and
    /// wherever a value is still to be used that lives in its place. The code
    /// that is made has three kinds of those: a value that was read of it
    /// stays where the variable is; so does a value that the step before a
    /// write made, which is made in the variable's own register and is its
    /// word from the write on; and what is narrowed of either is the same
    /// word in the same place (so one value may be in two variables'
    /// places, one after the other). Each is taken to be there from where it is
    /// made to its last use, which is never less than the code does (a write
    /// to the variable moves such a value away), and a step that is not done
    /// counts as one that is.
    ///
    /// What is in a variable's place changes only where the variable is
    /// written. So two variables meet where one is written while the other's
    /// place is taken, and where both are asked for from the function's first
    /// step on; and where two do not meet, nothing of the one is anywhere
    /// when the other is written. The emitters hold themselves to that.
    pub fn lives(&self, f: &Function) -> Lives {
        let count = f.variables().len();
        let words = count.div_ceil(64);
        let mut lives = Lives {
            words,
            meet: vec![0; words * count],
            over_a_call: vec![false; count],
        };
        // The values that live in a variable's place, each with a number of
        // its own for that, and for each number the variable. A value has up
        // to two: one for the variable it is the word of (it was read of it,
        // or narrowed of such a one), and one for the variable it is written
        // to by the step behind the one that makes it.
        const NONE: u32 = u32::MAX;
        const WORD: usize = 0;
        const MADE: usize = 1;
        let mut number = vec![[NONE; 2]; f.values()];
        let mut place_of: Vec<Variable> = Vec::new();
        let lives_in = |places: &mut Vec<Variable>, number: &mut u32, var: Variable| {
            if *number == NONE {
                *number = places.len() as u32;
                places.push(var);
            }
        };
        for block in &self.order {
            let mut before: Option<usize> = None;
            for at in f.steps_of(*block).filter(|at| !self.idle[*at]) {
                match f.step(at) {
                    (Step::Read(var), makes) => {
                        makes.for_each(|v| {
                            lives_in(&mut place_of, &mut number[v as usize][WORD], *var)
                        });
                    }
                    (Step::Write(var, v), _) => {
                        let made = before.map(|at| f.step(at));
                        if matches!(&made, Some((Step::Op(_), makes)) if makes.contains(&(v.index() as u32)))
                        {
                            lives_in(&mut place_of, &mut number[v.index()][MADE], *var);
                        }
                    }
                    _ => {}
                }
                before = Some(at);
            }
        }
        // What is narrowed of such a one is the same word in the same place,
        // whatever order the blocks are in.
        loop {
            let mut more = false;
            for at in self.order.iter().flat_map(|block| f.steps_of(*block)) {
                if let (Step::Op(crate::ir::Op::Narrow(_, x)), makes) = f.step(at) {
                    let v = makes.start as usize;
                    let of = number[x.index()].into_iter().find(|n| *n != NONE);
                    if let (Some(of), NONE) = (of, number[v][WORD]) {
                        let var = place_of[of as usize];
                        lives_in(&mut place_of, &mut number[v][WORD], var);
                        more = true;
                    }
                }
            }
            if !more {
                break;
            }
        }
        let numbered = |v: usize| {
            let both = number[v].into_iter().filter(|n| *n != NONE);
            both.map(crate::ir::variable)
        };
        let each_way = |block: Block, way: &mut dyn FnMut(Block)| {
            f.each_way(block, |to| way(self.goes[to.index()]));
        };
        // Most of them are used in the block that makes them, and nowhere else. The others
        // are the far ones: each has a number of its own among those.
        let mut far = vec![NONE; place_of.len()];
        let mut far_ones: Vec<Variable> = Vec::new();
        let mut made_in: Vec<Option<Block>> = vec![None; place_of.len()];
        for block in &self.order {
            for at in f.steps_of(*block) {
                let (step, makes) = f.step(at);
                step.each_use(|v| {
                    for n in numbered(v.index()) {
                        if made_in[n.index()] != Some(*block) && far[n.index()] == NONE {
                            far[n.index()] = far_ones.len() as u32;
                            far_ones.push(n);
                        }
                    }
                });
                for n in makes.flat_map(|v| numbered(v as usize)) {
                    made_in[n.index()] = Some(*block);
                }
            }
        }
        let is_far = |n: Variable| Some(far[n.index()]).filter(|far| *far != NONE);
        // Where each of the far ones is still to be used.
        let after: Vec<Block> = self.order.iter().rev().copied().collect();
        let used = Live::over(
            far_ones.len(),
            f.blocks(),
            &after,
            each_way,
            |block, each| {
                for at in f.steps_of(block).rev() {
                    let (step, makes) = f.step(at);
                    makes
                        .flat_map(|v| numbered(v as usize))
                        .filter_map(is_far)
                        .for_each(|n| each(crate::ir::variable(n), false));
                    step.each_use(|v| {
                        let far = numbered(v.index()).filter_map(is_far);
                        far.for_each(|n| each(crate::ir::variable(n), true));
                    });
                }
            },
        );
        // Behind an instruction a variable's place is taken where the variable is asked
        // for (`now`), or a value in its place (`held`). `var` meets all of those where
        // it is written; that they meet `var` too is said at the end, once.
        let meets = |lives: &mut Lives, var: Variable, now: &[u64], held: &[u64]| {
            let row = &mut lives.meet[var.index() * words..][..words];
            for ((row, now), held) in row.iter_mut().zip(now).zip(held) {
                *row |= now | held;
            }
            put(row, var, false);
        };
        let (mut now, mut far_still) = (self.live.none(), used.none());
        let (mut held, mut over_a_call) = (self.live.none(), self.live.none());
        // Which values are still to be used, and for each variable how many of those in
        // its place are. At a block's start nothing is left but the far ones that are
        // used from there on, so what they take is given back, and the next block
        // begins with nothing.
        let mut still = vec![0u64; place_of.len().div_ceil(64)];
        let mut values = vec![0u32; count];
        for block in &self.order {
            self.live.at_the_end(*block, each_way, &mut now);
            used.at_the_end(*block, each_way, &mut far_still);
            for n in each_of(&far_still).map(|n| far_ones[n]) {
                let var = place_of[n.index()];
                put(&mut still, n, true);
                values[var.index()] += 1;
                put(&mut held, var, true);
            }
            let warm = !f.is_cold(*block);
            for at in f.steps_of(*block).rev() {
                let (step, makes) = f.step(at);
                match step {
                    Step::Write(var, _) => {
                        meets(&mut lives, *var, &now, &held);
                        put(&mut now, *var, false);
                    }
                    Step::Read(var) => put(&mut now, *var, true),
                    Step::Op(op) if warm && may_use_registers(f, op) => {
                        for ((over, now), held) in over_a_call.iter_mut().zip(&now).zip(&held) {
                            *over |= now | held;
                        }
                    }
                    _ => {}
                }
                for n in makes.flat_map(|v| numbered(v as usize)) {
                    if has(&still, n) {
                        put(&mut still, n, false);
                        let var = place_of[n.index()];
                        values[var.index()] -= 1;
                        put(&mut held, var, values[var.index()] > 0);
                    }
                }
                step.each_use(|v| {
                    for n in numbered(v.index()) {
                        if !has(&still, n) {
                            put(&mut still, n, true);
                            let var = place_of[n.index()];
                            values[var.index()] += 1;
                            put(&mut held, var, true);
                        }
                    }
                });
            }
            for n in each_of(used.of_block(*block)).map(|n| far_ones[n]) {
                let var = place_of[n.index()];
                put(&mut still, n, false);
                values[var.index()] -= 1;
                put(&mut held, var, values[var.index()] > 0);
            }
            debug_assert!(still.iter().chain(&held).all(|word| *word == 0));
        }
        let variables = || (0..count as u32).map(crate::ir::variable);
        // What is read before it is written has what the function began with:
        // all of those are there from its first instruction on.
        if let Some(first) = self.order.first() {
            let first = self.live.of_block(*first).to_vec();
            let none = self.live.none();
            for var in variables().filter(|var| has(&first, *var)) {
                meets(&mut lives, var, &first, &none);
            }
        }
        for var in variables() {
            lives.over_a_call[var.index()] = has(&over_a_call, var);
            let row = lives.meet[var.index() * words..][..words].to_vec();
            for other in each_of(&row) {
                put(&mut lives.meet[other * words..][..words], var, true);
            }
        }
        lives
    }
}

/// Whether the step is a call that leaves few registers as they were.
fn may_use_registers(f: &Function, op: &crate::ir::Op) -> bool {
    use crate::ir::Op;
    let sig = match op {
        Op::CallAt(sig, ..) => *sig,
        Op::Call(func, _) => f.callees()[func.index()].1,
        _ => return false,
    };
    !f.signatures()[sig.index()].keeps_registers
}

fn place(order: &[Block], blocks: usize) -> Vec<usize> {
    let mut place = vec![usize::MAX; blocks];
    for (n, block) in order.iter().enumerate() {
        place[block.index()] = n;
    }
    place
}

/// For each block where a way to it goes: the block itself, or past it and
/// others that do nothing but go on.
fn goes(f: &Function, first: Block) -> Vec<Block> {
    let on = |block: Block| {
        let steps = f.steps_of(block);
        if block == first || !f.takes(block).is_empty() {
            return None;
        }
        match (steps.len(), steps.clone().next().map(|at| f.step(at).0)) {
            (1, Some(Step::End(End::Jump(to, with)))) if with.is_empty() => Some(*to),
            _ => None,
        }
    };
    (0..f.blocks() as u32)
        .map(|n| {
            let mut at = crate::ir::block(n);
            // Blocks that go on in each other for ever stay as they are.
            for _ in 0..f.blocks() {
                match on(at) {
                    Some(to) => at = to,
                    None => return at,
                }
            }
            crate::ir::block(n)
        })
        .collect()
}
