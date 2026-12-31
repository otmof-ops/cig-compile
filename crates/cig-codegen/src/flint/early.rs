// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A variable is written right behind the step that makes what it gets.
//!
//! The generator writes a loop's variables where the turn ends. Up to there what a variable is
//! to get has a register of its own, while the variable's own one has something that mostly
//! nobody asks for any more. Written behind the step that makes it, the value is made in the
//! variable's register, and is moved nowhere.
//!
//! So a write goes up, block by block and past the questions between, if it gets all the way to
//! that step, and nobody asks for what the variable had: not on the way, and not where a
//! question's other answer leads. That one may come back on the way, as a call of the runtime
//! does, if it doesn't write the variable.
//!
//! **But for the question right behind the step.** A loop counts: it takes one from the steps
//! that are left, asks whether any were, and writes the variable where there were. The same with
//! its own counter, and whether that one overflowed. The way aside, which is hardly ever taken,
//! asks for the old number there. That is the new one and what was taken from it, so the way
//! aside begins with counting back.
//!
//! What is written behind a loop stays behind it.

use super::fold::Constant;
use super::lists::Chains;
use super::live::Live;
use super::ways::Ways;
use crate::ir::{
    block, value, Block, CheckedOp, End, Function, IntImmOp, IntOp, Op, Said, Step, Type, Value,
    Variable,
};

/// How many blocks a write goes up at the most, or is looked for above one.
const NEAR: usize = 64;

/// How many variables a way writes at the most that does nothing else.
const SMALL: usize = 4;

pub(super) struct Early<'a> {
    /// The function, but for its steps.
    pub f: &'a Function,
    pub ways: &'a Ways,
    /// For each block its steps.
    pub steps: &'a mut Vec<Vec<Said>>,
    pub types: &'a mut Vec<Type>,
    live: Live,
    /// The values that are known: those are in no register.
    constants: &'a [Option<Constant>],
    /// For each value the block with the operation that makes it.
    made: Vec<Option<Block>>,
    /// For each value a variable holds somewhere the blocks that use it, one
    /// as often as it does.
    uses: Chains<Block>,
    /// For each variable the blocks that write it, one as often as it does.
    writes: Vec<Vec<Block>>,
    /// The blocks that put something back between a question's block and one that others lead to
    /// as well: those two, and its place in `steps`.
    asides: Vec<(Block, Block, usize)>,
    count: usize,
}

/// Do so wherever it helps, and say how often. `live` says what is asked for
/// where, and `constants` which values are known. There may be more of `steps`
/// behind this than there are blocks: each of those is a cold one's, and no
/// way of `ways` knows of it.
pub(super) fn early(
    f: &Function,
    ways: &Ways,
    constants: &[Option<Constant>],
    live: Live,
    steps: &mut Vec<Vec<Said>>,
    types: &mut Vec<Type>,
) -> usize {
    let mut made = vec![None; types.len()];
    let mut held = vec![false; types.len()];
    let mut uses = Chains::new(types.len());
    let mut writes = vec![Vec::new(); f.variables().len()];
    for block in &ways.order {
        for (step, makes) in &steps[block.index()] {
            match step {
                Step::Read(_) => held[makes.start as usize] = true,
                Step::Write(var, v) => {
                    held[v.index()] = true;
                    writes[var.index()].push(*block);
                }
                Step::Op(_) => makes.clone().for_each(|v| made[v as usize] = Some(*block)),
                _ => {}
            }
        }
    }
    for block in &ways.order {
        for (step, _) in &steps[block.index()] {
            step.each_use(|v| {
                if held[v.index()] {
                    uses.put(v.index(), *block);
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
        constants,
        made,
        uses,
        writes,
        asides: Vec::new(),
        count: 0,
    };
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
    fn block(&mut self, own: Block) {
        if self.f.is_cold(own) {
            return;
        }
        let mut at = 0;
        while let Some((step, _)) = self.steps[own.index()].get(at) {
            if let Step::Write(var, v) = *step {
                let word = self.word(own, at, var);
                let went = self.is_there((own, at), var, v, word)
                    || (self.goes_up((own, at), var, v, word)).is_some_and(|to| to != own);
                if went {
                    continue;
                }
            }
            at += 1;
        }
        self.goes_whole(own);
    }

    /// The write that is the step `at` of the block `own` goes, if the variable has that already:
    /// `word` is what it has there, as far as that has a name.
    fn is_there(
        &mut self,
        (own, at): (Block, usize),
        var: Variable,
        v: Value,
        word: Option<(Value, Block)>,
    ) -> bool {
        let word = word.filter(|(has, _)| *has == v);
        let mut passed = Vec::new();
        let is_there = word
            .is_some_and(|(_, from)| from == own || self.passes_between((from, own), &mut passed));
        if is_there {
            self.steps[own.index()].remove(at);
            let writes = &mut self.writes[var.index()];
            let nth = writes.iter().position(|block| *block == own);
            nth.map(|nth| writes.swap_remove(nth));
            passed.into_iter().for_each(|own| self.live.asks(own, var));
        }
        is_there
    }

    /// A way that does nothing but write would be a jump there and one back. It writes in front of
    /// the question that leads to it, if nobody asks for what the variables had behind the other
    /// answer.
    fn goes_whole(&mut self, own: Block) {
        let (Some((last, writes)), [before]) = (
            self.steps[own.index()].split_last(),
            &self.ways.into[own.index()][..],
        ) else {
            return;
        };
        let before = *before;
        let above = &self.steps[before.index()];
        let (Step::End(End::Jump(..)), Some((Step::End(End::Branch(c, then, other)), _))) =
            (&last.0, above.last())
        else {
            return;
        };
        let off = self.behind_aside(if *then == own { *other } else { *then });
        let is_left = self.ways.out_of_loops(before, own) != before;
        if writes.is_empty()
            || writes.len() > SMALL
            || off == own
            || is_left
            || self.f.is_cold(before)
        {
            return;
        }
        // The question stays the last thing in front of the jump: its answer is in the flags.
        let is_answer = |(_, makes): &Said| makes.contains(&(c.index() as u32));
        let to = above.iter().position(is_answer).unwrap_or(above.len() - 1);
        for (step, _) in writes {
            let Step::Write(var, v) = step else {
                return;
            };
            let word = self.word(before, to, *var);
            let old = word.and_then(|(old, _)| self.in_a_register(old));
            let mut is_asked = self.live.is(off, *var);
            for (step, makes) in &above[to..] {
                is_asked |= matches!(step, Step::Read(x) | Step::Write(x, _) if x == var);
                is_asked |= makes.contains(&(v.index() as u32));
                step.each_use(|x| is_asked |= Some(x) == old);
            }
            let behind = |b: Block| ![before, own].contains(&b) && self.ways.passes(before, b);
            if is_asked || self.is_used(old, behind) {
                return;
            }
        }
        let steps = &mut self.steps[own.index()];
        let writes: Vec<Said> = steps.drain(..steps.len() - 1).collect();
        for (step, _) in &writes {
            if let Step::Write(var, _) = step {
                self.live.asks(own, *var);
                if let Some(at) = self.writes[var.index()].iter_mut().find(|at| **at == own) {
                    *at = before;
                }
            }
        }
        self.count += writes.len();
        self.steps[before.index()].splice(to..to, writes);
    }

    /// The write that is the step `at` of the block `on` goes behind the step that makes `v`, if
    /// that is right and saves something: that one's block then. `word` is what the variable has
    /// up to there, as far as that has a name.
    fn goes_up(
        &mut self,
        (on, at): (Block, usize),
        var: Variable,
        v: Value,
        word: Option<(Value, Block)>,
    ) -> Option<Block> {
        let maker = self.made[v.index()]?;
        let old = word.and_then(|(old, _)| self.in_a_register(old));
        let (mut own, mut end) = (on, at);
        // The blocks that the variable has the new value in from here on, and whether ways
        // came together on the way up.
        let (mut passed, mut joins) = (Vec::new(), false);
        // Where the question right behind the step leads, if not here.
        let mut off = None;
        let to = loop {
            let steps = &self.steps[own.index()][..end];
            let makes = |(_, makes): &Said| makes.contains(&(v.index() as u32));
            let from = match own == maker {
                true => steps.iter().rposition(makes)? + 1,
                false => 0,
            };
            let mut is_asked = false;
            for (step, _) in &steps[from..] {
                is_asked |= matches!(step, Step::Read(x) | Step::Write(x, _) if *x == var);
                step.each_use(|x| is_asked |= Some(x) == old);
            }
            if is_asked {
                return None;
            }
            if own == maker {
                break from;
            }
            // Some ways may part and come together again, if none of them writes the variable.
            let before = self.ways.above(own);
            let is_one_way = self.ways.into[own.index()][..] == [before];
            let is_left = self.ways.out_of_loops(before, own) != before;
            if before == own
                || passed.len() >= NEAR
                || self.f.is_cold(before)
                || is_left
                || !self.is_let_alone(var, before, own)
                || !self.passes_between((before, own), &mut passed)
            {
                return None;
            }
            joins |= !is_one_way;
            let Some((Step::End(ends), _)) = self.steps[before.index()].last() else {
                return None;
            };
            let mut asked = false;
            off = None;
            ends.each_way(|to| {
                if to != own {
                    let to = self.behind_aside(to);
                    asked |= self.live.is(to, var);
                    off = Some(to);
                }
            });
            if joins || before != maker || !matches!(ends, End::Branch(..)) {
                if asked {
                    return None;
                }
                off = None;
            }
            (own, end) = (before, self.steps[before.index()].len());
        };
        if (own, to) == (on, at) {
            return None;
        }
        let below = |off: Block, b: Block| self.ways.passes(off, b);
        // Whoever asks for the old one behind the step would have it moved out of the way first.
        let is_behind = |b: Block| b != maker && below(maker, b);
        let is_aside = |b: Block| off.is_some_and(|off| below(off, b));
        if self.is_used(old, |b| is_behind(b) && !is_aside(b)) {
            return None;
        }
        if let Some(off) = off {
            if self.live.is(off, var) || self.is_used(old, |b| below(off, b)) {
                let step = &self.steps[own.index()][to - 1].0;
                let (back, (_, from)) = (back(old?, v, step)?, word?);
                let alone = self.ways.into[off.index()][..] == [maker];
                if !self.f.is_cold(off) || !alone && !self.others_have_it(var, from, (maker, off)) {
                    return None;
                }
                self.count_back((maker, off), var, back, alone);
            }
        }
        let write = self.steps[on.index()].remove(at);
        self.steps[maker.index()].insert(to, write);
        for own in passed {
            self.live.asks(own, var);
        }
        if let Some(own) = self.writes[var.index()].iter_mut().find(|own| **own == on) {
            *own = maker;
        }
        self.count += 1;
        Some(maker)
    }

    /// The value, if whoever asks for it has to find it somewhere.
    fn in_a_register(&self, v: Value) -> Option<Value> {
        let known = self.constants.get(v.index()).is_some_and(Option::is_some);
        (!known).then_some(v)
    }

    /// Where a way leads that may pass a block which puts something back.
    fn behind_aside(&self, to: Block) -> Block {
        let own = self.asides.iter().find(|(.., n)| *n == to.index());
        own.map_or(to, |(_, off, _)| *off)
    }

    /// The value that a variable holds before a step of a block, where it was read or written on
    /// every way there and is there still, and the block that did so.
    fn word(&self, mut own: Block, mut to: usize, var: Variable) -> Option<(Value, Block)> {
        for _ in 0..NEAR {
            for (step, makes) in self.steps[own.index()][..to].iter().rev() {
                match step {
                    Step::Read(x) if *x == var => return Some((value(makes.start), own)),
                    Step::Write(x, v) if *x == var => return Some((*v, own)),
                    _ => {}
                }
            }
            let above = self.ways.above(own);
            if above == own || !self.is_let_alone(var, above, own) {
                return None;
            }
            own = above;
            to = self.steps[own.index()].len();
        }
        None
    }

    /// The blocks on the ways from `from` to `to`, and that one, are in `passed` then, unless those
    /// are too many.
    fn passes_between(&self, (from, to): (Block, Block), passed: &mut Vec<Block>) -> bool {
        let mut open = vec![to];
        while let Some(own) = open.pop() {
            if own == from || passed.contains(&own) {
                continue;
            }
            if passed.len() == NEAR {
                return false;
            }
            passed.push(own);
            open.extend(&self.ways.into[own.index()]);
        }
        true
    }

    /// Whether nobody writes the variable between the end of `from` and the start of `to`. Every
    /// way to `to` passes `from`.
    fn is_let_alone(&self, var: Variable, from: Block, to: Block) -> bool {
        if self.ways.into[to.index()][..] == [from] {
            return true;
        }
        let again = self.ways.comes_again(to, from);
        self.writes[var.index()].iter().all(|own| {
            let is_behind = self.ways.passes(to, *own) && !again;
            *own == from || !self.ways.passes(from, *own) || is_behind
        })
    }

    /// Whether a block that `is` says yes to uses the value, if there is one.
    fn is_used(&self, v: Option<Value>, is: impl Fn(Block) -> bool) -> bool {
        v.is_some_and(|v| self.uses.each(v.index()).any(is))
    }

    /// Whether the variable holds what it had at the end of `from` wherever somebody comes to `off`
    /// who doesn't come from `own`. Then it has to hold that on all those ways from here on.
    fn others_have_it(&mut self, var: Variable, from: Block, (own, off): (Block, Block)) -> bool {
        if from == own {
            return false;
        }
        let ways = &self.ways.into;
        let mut open = ways[off.index()].to_vec();
        open.retain(|way| *way != own);
        let mut seen: Vec<Block> = Vec::new();
        while let Some(way) = open.pop() {
            if way == from || way == off || seen.contains(&way) {
                continue;
            }
            let writes = self.writes[var.index()].contains(&way);
            if way == own || writes || seen.len() == NEAR || ways[way.index()].is_empty() {
                return false;
            }
            seen.push(way);
            open.extend(&ways[way.index()]);
        }
        seen.into_iter().for_each(|way| self.live.asks(way, var));
        true
    }

    /// A value more, of the type that `like` has.
    fn another(&mut self, like: Value) -> Value {
        self.types.push(self.types[like.index()]);
        self.made.push(None);
        self.uses.another();
        value(self.types.len() as u32 - 1)
    }

    /// The way aside begins with making the old value again, and with writing it: in the block that
    /// it leads to, or, where others lead there that never changed the variable, in one of its own.
    fn count_back(&mut self, (own, off): (Block, Block), var: Variable, back: Back, alone: bool) {
        let one = |v: Value| v.index() as u32..v.index() as u32 + 1;
        let again = self.another(back.old);
        let made = (Step::Op(back.how), one(again));
        let written = (Step::Write(var, again), 0..0);
        // What the blocks behind it use in the old one's place.
        let is = match alone {
            true => again,
            false => self.another(back.old),
        };
        let uses = self.uses.take(back.old.index());
        let (below, others): (Vec<Block>, Vec<Block>) =
            (uses.into_iter()).partition(|b| self.ways.passes(off, *b));
        for (v, uses) in [(back.old, &others), (is, &below)] {
            uses.iter().for_each(|b| self.uses.put(v.index(), *b));
        }
        for b in &below {
            for (step, _) in &mut self.steps[b.index()] {
                step.each_use_mut(|v| {
                    if *v == back.old {
                        *v = is;
                    }
                });
            }
        }
        if alone {
            self.steps[off.index()].splice(0..0, [made, written]);
            self.writes[var.index()].push(off);
            return;
        }
        if !below.is_empty() {
            self.steps[off.index()].insert(0, (Step::Read(var), one(is)));
        }
        self.live.asks(off, var);
        // One for all that this question's way aside puts back.
        let is = |aside: &&(Block, Block, usize)| (aside.0, aside.1) == (own, off);
        if let Some((.., n)) = self.asides.iter().find(is).copied() {
            self.steps[n].splice(0..0, [made, written]);
            return;
        }
        let n = self.steps.len();
        let on = (Step::End(End::Jump(off, Vec::new())), 0..0);
        self.steps.push(vec![made, written, on]);
        self.asides.push((own, off, n));
        if let Some((Step::End(End::Branch(_, then, other)), _)) =
            self.steps[own.index()].last_mut()
        {
            let to = if *then == off { then } else { other };
            *to = block(n as u32);
        }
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
        Op::Checked(CheckedOp::Sub | CheckedOp::Take, x, y) | Op::IntOp(IntOp::Sub, x, y)
            if *x == old && x != y =>
        {
            Op::IntOp(IntOp::Add, v, *y)
        }
        _ => return None,
    };
    Some(Back { old, how })
}
