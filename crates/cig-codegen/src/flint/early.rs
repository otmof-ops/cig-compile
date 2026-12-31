// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A variable is written before the question, and put back on the way aside.
//!
//! A loop counts: it takes one from the steps that are left, asks whether
//! any were, and writes the variable where there were. The same with its own
//! counter, and whether that one overflowed. Written behind the question, the
//! new number needs a register beside the variable's, only because the way
//! aside, which is hardly ever taken, asks for the old one.
//!
//! The old one is the new one and what was taken from it. So the write goes
//! before the question, where the machine counts in the variable's own
//! register, and the way aside begins with counting back. Where nobody
//! asks for the old one there, it has nothing to do.
//!
//! What is written behind a loop stays behind it.

use super::live::Live;
use super::ways::Ways;
use crate::ir::{
    value, Block, CheckedOp, End, Function, IntImmOp, IntOp, Op, Said, Step, Type, Value, Variable,
};

/// How far into a block a write is looked for.
const NEAR: usize = 24;

pub(super) struct Early<'a> {
    /// The function, but for its steps.
    pub f: &'a Function,
    pub ways: &'a Ways,
    /// For each block its steps.
    pub steps: &'a mut Vec<Vec<Said>>,
    pub types: &'a mut Vec<Type>,
    live: Live,
    /// For each value the block that makes it.
    made: Vec<Option<Block>>,
    /// For each value a variable holds somewhere the blocks that use it, one
    /// as often as it does.
    uses: Vec<Vec<Block>>,
    count: usize,
}

/// Do so wherever it helps, and say how often. `live` says what is asked for
/// where.
pub(super) fn early(
    f: &Function,
    ways: &Ways,
    live: Live,
    steps: &mut Vec<Vec<Said>>,
    types: &mut Vec<Type>,
) -> usize {
    let mut made = vec![None; types.len()];
    let mut held = vec![false; types.len()];
    let mut uses = vec![Vec::new(); types.len()];
    for block in &ways.order {
        for (step, makes) in &steps[block.index()] {
            for v in makes.clone() {
                made[v as usize] = Some(*block);
                held[v as usize] = matches!(step, Step::Read(_));
            }
        }
    }
    for (step, _) in ways.order.iter().flat_map(|block| &steps[block.index()]) {
        if let Step::Write(_, v) = step {
            held[v.index()] = true;
        }
    }
    for block in &ways.order {
        for (step, _) in &steps[block.index()] {
            step.each_use(|v| {
                if held[v.index()] {
                    uses[v.index()].push(*block);
                }
            });
        }
    }
    let mut this = Early {
        f,
        ways,
        steps,
        types,
        live,
        made,
        uses,
        count: 0,
    };
    // The last ones first: a write may go before more questions than one.
    for block in ways.order.iter().rev() {
        this.block(*block);
    }
    this.count
}

/// How the older of two values is made of the newer one.
struct Back {
    old: Value,
    how: Op,
}

impl Early<'_> {
    fn block(&mut self, block: Block) {
        let Some((Step::End(End::Branch(_, then, other)), _)) = self.steps[block.index()].last()
        else {
            return;
        };
        let (then, other) = (*then, *other);
        for (on, off) in [(then, other), (other, then)] {
            let (on, from) = self.end_of_a_turn(on, block);
            if on == off || self.ways.into[on.index()][..] != [from] || self.f.is_cold(on) {
                continue;
            }
            // What is written behind a loop is not written in each of its turns.
            if self.ways.out_of_loops(block, on) != block {
                continue;
            }
            let mut at = 0;
            while at < NEAR {
                let Some((step, _)) = self.steps[on.index()].get(at) else {
                    break;
                };
                if let Step::Write(var, v) = *step {
                    if self.goes_before(block, (on, at), off, var, v) {
                        continue;
                    }
                }
                at += 1;
            }
        }
    }

    /// Where a turn ends that goes on in `on` behind the question of `before`: the block that
    /// leads back to the loop's first one, and the one in front of it. The blocks between do
    /// nothing but go on. If that's no turn's end, these are the two.
    fn end_of_a_turn(&self, on: Block, before: Block) -> (Block, Block) {
        let alone = |of: Block, from: Block| self.ways.into[of.index()][..] == [from];
        let (mut at, mut from) = (on, before);
        for _ in 0..NEAR {
            let steps = &self.steps[at.index()];
            let Some((Step::End(End::Jump(next, with)), _)) = steps.last() else {
                break;
            };
            if self.ways.passes(*next, before) {
                return (at, from);
            }
            if steps.len() > 1 || !with.is_empty() || !alone(at, from) || !alone(*next, at) {
                break;
            }
            (from, at) = (at, *next);
        }
        (on, before)
    }

    /// Whether a step of the block, among the first so many, has to do with
    /// the variable.
    fn touches(&self, block: Block, steps: usize, var: Variable) -> bool {
        self.steps[block.index()][..steps]
            .iter()
            .any(|(step, _)| matches!(step, Step::Read(x) | Step::Write(x, _) if *x == var))
    }

    /// Move the write that is the step `at` of the block `on` before the
    /// question that `block` ends with, if that is right and saves something.
    fn goes_before(
        &mut self,
        block: Block,
        (on, at): (Block, usize),
        off: Block,
        var: Variable,
        v: Value,
    ) -> bool {
        if self.touches(on, at, var) {
            return false;
        }
        // Where to: right behind the step that makes it, and behind what has
        // to do with the variable.
        let own = &self.steps[block.index()];
        let makes = |(_, makes): &Said| makes.contains(&(v.index() as u32));
        let (from, step) = match self.made[v.index()] {
            Some(made) if made == on => return false,
            Some(made) if made == block => match own.iter().rposition(makes) {
                Some(n) => (n + 1, Some(own[n].0.clone())),
                None => return false,
            },
            Some(_) => (0, None),
            None => return false,
        };
        let about =
            |(step, _): &Said| matches!(step, Step::Read(x) | Step::Write(x, _) if *x == var);
        let to = own
            .iter()
            .rposition(about)
            .map_or(from, |n| from.max(n + 1));
        // What the variable holds there, if that has a name.
        let old = self.word(block, to, var);
        let after = &own[to..];
        if let Some(old) = old {
            let mut used = false;
            after
                .iter()
                .for_each(|(step, _)| step.each_use(|v| used |= v == old));
            let behind = |b: &Block| *b != block && self.ways.passes(on, *b);
            if used || self.uses[old.index()].iter().any(behind) {
                return false;
            }
        }
        // Whether the way aside asks for it.
        let below = |b: &Block| self.ways.passes(off, *b);
        let alone = self.ways.into[off.index()][..] == [block];
        let names = old.is_some_and(|old| self.uses[old.index()].iter().any(below));
        if names || self.live.is(off, var) {
            if !alone || !self.f.is_cold(off) {
                return false;
            }
            let back = old.and_then(|old| back(old, v, step.as_ref()?));
            let Some(back) = back else {
                return false;
            };
            self.count_back(off, var, back);
        }
        let write = self.steps[on.index()].remove(at);
        self.steps[block.index()].insert(to, write);
        self.live.asks(on, var);
        self.count += 1;
        true
    }

    /// The value that a variable holds before a step of a block, where it was
    /// read or written on the one way there.
    fn word(&self, mut block: Block, mut to: usize, var: Variable) -> Option<Value> {
        for _ in 0..NEAR {
            for (step, makes) in self.steps[block.index()][..to].iter().rev() {
                match step {
                    Step::Read(x) if *x == var => return Some(value(makes.start)),
                    Step::Write(x, v) if *x == var => return Some(*v),
                    _ => {}
                }
            }
            let [from] = self.ways.into[block.index()][..] else {
                return None;
            };
            block = from;
            to = self.steps[block.index()].len();
        }
        None
    }

    /// The way aside begins with making the old value again, and with writing
    /// it.
    fn count_back(&mut self, off: Block, var: Variable, back: Back) {
        let again = self.types.len() as u32;
        self.types.push(self.types[back.old.index()]);
        self.made.push(Some(off));
        self.uses.push(Vec::new());
        let uses = std::mem::take(&mut self.uses[back.old.index()]);
        let (below, others): (Vec<Block>, Vec<Block>) =
            uses.into_iter().partition(|b| self.ways.passes(off, *b));
        self.uses[back.old.index()] = others;
        for block in &below {
            for (step, _) in &mut self.steps[block.index()] {
                step.each_use_mut(|v| {
                    if *v == back.old {
                        *v = value(again);
                    }
                });
            }
        }
        self.uses[again as usize] = below;
        let made = (Step::Op(back.how), again..again + 1);
        let written = (Step::Write(var, value(again)), 0..0);
        self.steps[off.index()].splice(0..0, [made, written]);
    }
}

/// How `old` is made of `v`, which `step` made of it.
fn back(old: Value, v: Value, step: &Step) -> Option<Back> {
    let Step::Op(op) = step else {
        return None;
    };
    let how = match op {
        Op::IntImmOp(IntImmOp::Add, x, n) if *x == old => {
            Op::IntImmOp(IntImmOp::Add, v, n.checked_neg()?)
        }
        Op::Checked(CheckedOp::Add, x, y) | Op::IntOp(IntOp::Add, x, y) if x != y => {
            match (*x == old, *y == old) {
                (true, _) => Op::IntOp(IntOp::Sub, v, *y),
                (_, true) => Op::IntOp(IntOp::Sub, v, *x),
                _ => return None,
            }
        }
        Op::Checked(CheckedOp::Sub, x, y) | Op::IntOp(IntOp::Sub, x, y) if *x == old && x != y => {
            Op::IntOp(IntOp::Add, v, *y)
        }
        _ => return None,
    };
    Some(Back { old, how })
}
