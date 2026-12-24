// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What is looked up of a function before the first byte of it is made:
//! everything that a pass from front to back cannot see yet.

use super::fold::Constant;
use super::live::{has, put, Live};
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
    /// How often each variable is read and written where it is not cold.
    pub touched: Vec<u32>,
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
        let there = |block: &Block| reached[block.index()];
        let (cold, warm): (Vec<Block>, Vec<Block>) = f
            .filled()
            .filter(there)
            .partition(|block| f.is_cold(*block));
        let order = [warm, cold].concat();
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
        let mut touched = vec![0u32; writes.len()];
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
                if let (Step::Read(var) | Step::Write(var, _), false) = (step, f.is_cold(*block)) {
                    touched[var.index()] += 1;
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
            touched,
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
        // The warm block that a cold one and those before it hang from, by
        // one way each.
        let hangs_from = |block: Block| {
            let mut at = block;
            for _ in 0..self.order.len() {
                let [one] = ways_in[at.index()][..] else {
                    return None;
                };
                if !f.is_cold(one) {
                    return Some(one);
                }
                if !before(one, at) {
                    return None;
                }
                at = one;
            }
            None
        };
        let mut from: Vec<Option<Block>> = vec![None; f.blocks()];
        let mut rejoined = vec![false; f.blocks()];
        // The first block of all those whose registers are known from it.
        let mut root: Vec<Block> = (0..f.blocks() as u32).map(crate::ir::block).collect();
        for block in self.order.iter().skip(1) {
            let n = block.index();
            let ways = &ways_in[n];
            from[n] = match ways[..] {
                [one] if before(one, *block) => Some(one),
                _ if f.is_cold(*block) => None,
                _ => {
                    let warm = ways.iter().copied().filter(|way| !f.is_cold(*way));
                    let one = warm.min_by_key(|way| self.place[way.index()]);
                    one.filter(|one| alike(*one, *block)).filter(|one| {
                        ways.iter().all(|way| {
                            let warm = match f.is_cold(*way) {
                                true => hangs_from(*way),
                                false => Some(*way),
                            };
                            warm.is_some_and(|x| {
                                before(x, *block) && root[x.index()] == root[one.index()]
                            })
                        })
                    })
                }
            };
            rejoined[n] = from[n].is_some() && ways.len() > 1;
            if let Some(from) = from[n] {
                root[n] = root[from.index()];
            }
            if rejoined[n] {
                let up = |block: Block| {
                    // A cold one's own way in is found further on.
                    let alone = || match ways_in[block.index()][..] {
                        [one] if f.is_cold(block) => Some(one),
                        _ => None,
                    };
                    from[block.index()].or_else(alone)
                };
                let (changed, parted) = self.changed_on(f, ways, up, &rejoined);
                (self.changed[n], self.parted[n]) = (changed, parted);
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
        // rejoins does. That one lies behind the warm block it hangs from, so
        // the warm blocks go from the last to the first, each after the cold
        // ones that hang from it.
        let mut hang: Vec<Vec<Block>> = vec![Vec::new(); f.blocks()];
        for block in &self.order {
            if let Some(from) = from[block.index()] {
                hang[from.index()].push(*block);
            }
        }
        let mut needs: Vec<Vec<Value>> = vec![Vec::new(); f.blocks()];
        let (cold, warm): (Vec<Block>, Vec<Block>) =
            self.order.iter().partition(|block| f.is_cold(**block));
        let roots = cold
            .into_iter()
            .filter(|block| from[block.index()].is_none());
        for start in warm.into_iter().chain(roots).rev() {
            // The cold blocks that hang from it, each before its own.
            let mut all = vec![start];
            let mut n = 0;
            while n < all.len() {
                let own = hang[all[n].index()].iter();
                all.extend(own.filter(|block| f.is_cold(**block)));
                n += 1;
            }
            for block in all.into_iter().rev() {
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
                for next in &hang[block.index()] {
                    needs[next.index()].iter().copied().for_each(&mut add);
                }
                self.each_way(f, block, |to| {
                    if rejoined[to.index()] && from[to.index()] != Some(block) {
                        needs[to.index()].iter().copied().for_each(&mut add);
                    }
                });
                needs[block.index()] = own;
            }
        }
        self.from = from;
        self.rejoined = rejoined;
        self.far = far;
        self.needs = needs;
    }

    /// The variables that are written by a block that some of the ways pass
    /// and not all of them, and the last block that all of them do. `up` says
    /// what a block on a way is entered from, and `rejoined` which ones are
    /// entered from others too: those bring what changed there.
    fn changed_on(
        &self,
        f: &Function,
        ways: &[Block],
        up: impl Fn(Block) -> Option<Block>,
        rejoined: &[bool],
    ) -> (Vec<Variable>, Block) {
        let place = |block: Block| self.place[block.index()];
        let mut changed: Vec<Variable> = Vec::new();
        let mut add = |var: Variable| {
            if !changed.contains(&var) {
                changed.push(var);
            }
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
                return (changed, last);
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
                return (changed, last);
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
