// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What only one way needs is made on that way.
//!
//! An emitter makes what it may need before it asks which of it that is: two
//! tags are compared for ints and for numbers of any kind, and then the ints
//! are added and nobody wants to know the rest. So an operation that does
//! nothing but make its value, from values alone, is put where it is needed:
//!
//! - in the last block that every way to its uses passes, the uses in cold
//!   blocks aside;
//! - for a cold block where that one is not on the way, in the cold block, as
//!   often as there are such blocks;
//! - never in a loop that it was not in.
//!
//! It is done no more often on any way than it was, but for cold ones, and
//! one that is needed in its own block stays where it is. What nobody uses is
//! left out.
//!
//! **A comparison is asked where it is answered.** Its answer is in the flags
//! there and in no register, so a branch or a choice that goes by one has one
//! of its own, right before it. The comparison costs what it takes to look
//! at an answer that was kept.

use std::ops::Range;

use super::chosen::chosen;
use super::early::early;
use super::fold::{Constant, Folded};
use super::live::Live;
use super::one::one;
use super::turns::at_their_ends;
use super::ways::Ways;
use crate::ir::{value, Block, End, Function, IntOp, Op, Said, Step, Type, Value};

const NONE: u32 = u32::MAX;

struct Late<'a> {
    f: &'a Function,
    ways: Ways,
    /// For each value the step that makes it, and that one's block.
    from: Vec<(u32, Block)>,
    /// For each value that moves, the block the warm ones need it in: the
    /// last that every way to them passes.
    wanted: Vec<Option<Block>>,
    /// The steps that are left out, and the values somebody uses.
    idle: &'a [bool],
    used: Vec<bool>,
    /// For each value the last place in `made` where it was made.
    last: Vec<u32>,
    /// Where values were made, under which number, and the place of the one
    /// before.
    made: Vec<(Block, Value, u32)>,
    /// The types and the constants of all values, those with a new number
    /// behind the others.
    types: Vec<Type>,
    constants: Vec<Option<Constant>>,
    steps: Vec<Vec<Said>>,
    /// What the step in hand needs ([`Late::find_needs`]).
    needs: Vec<Value>,
    /// What is still to be made: a value, the block it's needed in, and whether all that it
    /// needs is made.
    open: Vec<(Value, Block, bool)>,
}

/// Whether the step may be done anywhere behind what it uses.
pub(super) fn moves(step: &Step) -> bool {
    match step {
        Step::Op(op) => {
            let reads = matches!(
                op,
                Op::Load(..)
                    | Op::Load16(..)
                    | Op::Load32(..)
                    | Op::LoadBy(..)
                    | Op::SlotLoad(..)
                    | Op::IntOp(IntOp::Div | IntOp::Rem, ..)
            );
            step.only_makes() && !reads
        }
        _ => false,
    }
}

/// `idle` has the steps that are to be left out.
pub(super) fn late(folded: Folded, idle: &[bool]) -> Folded {
    let Folded {
        mut f,
        constants,
        ways,
        words,
        ..
    } = folded;
    let mut from = vec![(NONE, ways.order[0]); f.values()];
    for block in &ways.order {
        for at in f.steps_of(*block) {
            let makes = f.step(at).1;
            makes.for_each(|v| from[v as usize] = (at as u32, *block));
        }
    }
    let mut this = Late {
        f: &f,
        from,
        wanted: vec![None; f.values()],
        idle,
        used: vec![false; f.values()],
        last: vec![NONE; f.values()],
        made: Vec::new(),
        types: (0..f.values() as u32)
            .map(|v| f.type_of(value(v)))
            .collect(),
        constants,
        steps: vec![Vec::new(); f.blocks()],
        ways,
        needs: Vec::new(),
        open: Vec::new(),
    };
    this.want_all();
    for n in 0..this.ways.order.len() {
        this.block(this.ways.order[n]);
    }
    let Late {
        mut types,
        mut constants,
        mut steps,
        ways,
        ..
    } = this;
    let there =
        |block: &Block| ways.passes(ways.order[0], *block) && !steps[block.index()].is_empty();
    let mut filled: Vec<Block> = f.filled().filter(there).collect();
    // What a block takes is a variable's. The steps are numbered anew by this, so from here on
    // what a block does is asked of `steps` alone.
    let taken = super::taken::taken(&mut f, &ways, &mut steps);
    let first = ways.order[0];
    let anew = |steps: &[Vec<Said>]| {
        Ways::from(steps.len(), first, |block, way| {
            if let Some((Step::End(end), _)) = steps[block.index()].last() {
                end.each_way(way);
            }
        })
    };
    let chosen = chosen(
        &mut f,
        &ways,
        &mut steps,
        (&mut types, &mut constants),
        &mut filled,
    );
    let ways = match chosen {
        0 => ways,
        _ => anew(&steps),
    };
    // Nobody comes to the ways of a question that is none any more, if they ask nothing.
    filled.retain(|block| ways.passes(first, *block));
    let turned = at_their_ends(&mut f, &ways, &mut steps, &mut types, &mut filled);
    let ways = match turned {
        0 => ways,
        _ => anew(&steps),
    };
    let after: Vec<Block> = ways.order.iter().rev().copied().collect();
    // Of the steps that are left: one that is left out asks for nothing, and
    // writes nothing either.
    let live_in = |f: &Function, steps: &[Vec<Said>]| {
        let each_way = |block: Block, way: &mut dyn FnMut(Block)| {
            if let Some((Step::End(end), _)) = steps[block.index()].last() {
                end.each_way(way);
            }
        };
        Live::of(f, &after, each_way, |block, step| {
            steps[block.index()].iter().rev().for_each(|s| step(&s.0));
        })
    };
    let mut live = live_in(&f, &steps);
    let is_cold = |block: Block| f.is_cold(block);
    let copies = one(&ways, is_cold, f.variables(), &live, &mut steps);
    if copies > 0 {
        live = live_in(&f, &steps);
    }
    let had = steps.len();
    let early = early(&f, &ways, &constants, live, &mut steps, &mut types);
    filled.extend((f.blocks()..steps.len()).map(|_| f.add_block(true)));
    constants.resize(types.len(), None);
    for ty in &types[f.values()..] {
        f.add_value(*ty);
    }
    let blocks = filled
        .into_iter()
        .map(|block| (block, std::mem::take(&mut steps[block.index()])));
    f.fill_anew(blocks.collect());
    let ways = match f.blocks() == had {
        true => ways,
        false => Ways::of(&f),
    };
    Folded {
        f,
        constants,
        ways,
        early,
        words,
        taken,
        copies,
        chosen,
        turned,
    }
}

impl Late<'_> {
    fn step(&self, v: Value) -> Option<&Step> {
        match self.from[v.index()].0 {
            NONE => None,
            at => Some(self.f.step(at as usize).0),
        }
    }

    fn moves(&self, v: Value) -> bool {
        self.step(v).is_some_and(moves)
    }

    /// The comparison a step goes by, which is made for it alone.
    fn asked(&self, step: &Step) -> Option<Value> {
        let (Step::End(End::Branch(c, ..)) | Step::Op(Op::Select(c, ..))) = step else {
            return None;
        };
        let compares = matches!(
            self.step(*c),
            Some(Step::Op(
                Op::IntCmp(..) | Op::IntCmpImm(..) | Op::FloatCmp(..)
            ))
        );
        (compares && self.constants[c.index()].is_none()).then_some(*c)
    }

    /// The values a step needs before it: what it uses, and for a comparison
    /// that is made for it what that one does.
    fn each_need(&self, step: &Step, mut need: impl FnMut(Value)) {
        let asked = self.asked(step);
        match (step, asked) {
            (Step::Op(Op::Select(_, x, y)), Some(_)) => [*x, *y].into_iter().for_each(&mut need),
            (_, Some(_)) => {}
            _ => step.each_use(&mut need),
        }
        if let Some(question) = asked.and_then(|c| self.step(c)) {
            question.each_use(need);
        }
    }

    /// The same, one after another in `needs`.
    fn find_needs(&mut self, step: &Step) {
        let mut needs = std::mem::take(&mut self.needs);
        needs.clear();
        self.each_need(step, |v| needs.push(v));
        self.needs = needs;
    }

    // ----- where each is wanted ----------------------------------------------------

    /// From the last step to the first: each comes after all that use it.
    fn want_all(&mut self) {
        let f = self.f;
        for n in (0..self.ways.order.len()).rev() {
            let block = self.ways.order[n];
            for at in f.steps_of(block).rev() {
                let (step, makes) = f.step(at);
                let unused = makes.clone().all(|v| !self.used[v as usize]);
                if self.idle[at] || (unused && step.only_makes()) {
                    continue;
                }
                self.find_needs(step);
                for v in &self.needs {
                    self.used[v.index()] = true;
                }
                let place = match moves(step) {
                    false if self.f.is_cold(block) => None,
                    false => Some(block),
                    true => self.wanted_in(block, makes),
                };
                if let Some(place) = place {
                    (0..self.needs.len()).for_each(|n| self.want(self.needs[n], place));
                }
            }
        }
    }

    /// The block a step that moves is made in for the warm ones, if any wants
    /// what it makes.
    fn wanted_in(&mut self, own: Block, makes: Range<u32>) -> Option<Block> {
        // What a step makes is known all of it or none.
        if self.constants[makes.start as usize].is_some() {
            return None;
        }
        let wanted = makes.clone().filter_map(|v| self.wanted[v as usize]);
        let place = wanted.reduce(|a, b| self.ways.both(a, b))?;
        let place = self.ways.out_of_loops(place, own);
        makes.for_each(|v| self.wanted[v as usize] = Some(place));
        Some(place)
    }

    fn want(&mut self, v: Value, place: Block) {
        if self.moves(v) && !self.known(v) {
            let place = match self.wanted[v.index()] {
                Some(other) => self.ways.both(other, place),
                None => place,
            };
            self.wanted[v.index()] = Some(place);
        }
    }

    // ----- making them ---------------------------------------------------------------

    fn block(&mut self, block: Block) {
        let (f, own) = (self.f, self.f.steps_of(block));
        self.steps[block.index()].reserve(own.len());
        for at in own {
            let (step, makes) = f.step(at);
            if moves(step) {
                if self.wanted[makes.start as usize] == Some(block) {
                    self.need(value(makes.start), block);
                }
                continue;
            }
            let unused = makes.clone().all(|v| !self.used[v as usize]);
            if self.idle[at]
                || (unused && step.only_makes())
                || matches!(step, Step::Params(_) | Step::Param(..) | Step::To(_))
            {
                continue;
            }
            self.find_needs(step);
            for n in 0..self.needs.len() {
                self.need(self.needs[n], block);
            }
            let step = self.over(step, block);
            self.steps[block.index()].push((step, makes));
        }
    }

    /// The number `v` has in a block, if it was made on every way there.
    fn there(&self, v: Value, block: Block) -> Option<Value> {
        let mut at = self.last[v.index()];
        while at != NONE {
            let (place, number, before) = self.made[at as usize];
            if self.ways.passes(place, block) {
                return Some(number);
            }
            at = before;
        }
        None
    }

    fn known(&self, v: Value) -> bool {
        self.constants[v.index()].is_some()
    }

    /// See to it that `v` is made on every way to the end of a block's steps
    /// so far.
    fn need(&mut self, v: Value, block: Block) {
        if !self.moves(v) {
            return;
        }
        let mut open = std::mem::take(&mut self.open);
        open.push((v, block, false));
        while let Some((v, block, ready)) = open.pop() {
            if !self.moves(v) || self.there(v, block).is_some() {
                continue;
            }
            let (at, own) = self.from[v.index()];
            let place = match self.wanted[v.index()] {
                // A constant costs nothing anywhere.
                _ if self.known(v) => self.ways.order[0],
                Some(place) if self.ways.passes(place, block) => place,
                _ => self.ways.out_of_loops(block, own),
            };
            let step = self.f.step(at as usize).0;
            if ready || self.known(v) {
                self.make(v, place);
                continue;
            }
            open.push((v, block, true));
            self.each_need(step, |v| open.push((v, place, false)));
        }
        self.open = open;
    }

    /// Make the step that makes `v`, whose needs are met, in a block. A value
    /// that is known has one of its own.
    fn make(&mut self, v: Value, place: Block) {
        let (step, makes) = self.f.step(self.from[v.index()].0 as usize);
        let own = v.index() as u32..v.index() as u32 + 1;
        let (step, makes) = match self.constants[v.index()] {
            Some(Constant::Int(n)) => (Step::Op(Op::Int(self.f.type_of(v), n)), own),
            Some(Constant::Float(bits)) => (Step::Op(Op::Float(bits)), own),
            None => (self.over(step, place), makes),
        };
        // The first one keeps its number.
        let first = match self.last[makes.start as usize] {
            NONE => makes.start,
            _ => self.numbers(makes.clone()),
        };
        for (n, v) in makes.clone().enumerate() {
            let number = value(first + n as u32);
            self.made.push((place, number, self.last[v as usize]));
            self.last[v as usize] = self.made.len() as u32 - 1;
        }
        self.put(place, step, first..first + makes.len() as u32);
    }

    /// New numbers for the values of a step that is made again.
    fn numbers(&mut self, makes: Range<u32>) -> u32 {
        let first = self.types.len() as u32;
        for v in makes {
            self.types.push(self.types[v as usize]);
            self.constants.push(self.constants[v as usize]);
        }
        first
    }

    /// The step over the values as they are numbered in a block, with a
    /// comparison of its own before it where it goes by one.
    fn over(&mut self, step: &Step, block: Block) -> Step {
        let asked = self.asked(step).map(|c| {
            let at = self.from[c.index()].0;
            let question = self.f.step(at as usize).0.clone();
            let question = self.numbered(question, block);
            let first = self.numbers(c.index() as u32..c.index() as u32 + 1);
            self.put(block, question, first..first + 1);
            value(first)
        });
        let mut step = match asked {
            Some(_) => step.clone(),
            None => self.numbered(step.clone(), block),
        };
        match (&mut step, asked) {
            (Step::End(End::Branch(c, ..)), Some(asked)) => *c = asked,
            (Step::Op(Op::Select(c, x, y)), Some(asked)) => {
                *c = asked;
                for v in [x, y] {
                    *v = self.there(*v, block).unwrap_or(*v);
                }
            }
            _ => {}
        }
        step
    }

    fn numbered(&self, mut step: Step, block: Block) -> Step {
        step.each_use_mut(|v| *v = self.there(*v, block).unwrap_or(*v));
        step
    }

    /// Put a step behind the others of a block. One that has its end already
    /// has it before that, and before what the end goes by, which has to be
    /// the last thing that is done.
    fn put(&mut self, block: Block, step: Step, makes: Range<u32>) {
        let steps = &mut self.steps[block.index()];
        let mut at = steps.len();
        if let Some((Step::End(end), _)) = steps.last() {
            at -= 1;
            if let (End::Branch(c, ..), true) = (end, at > 0) {
                let before = steps[at - 1].1.clone();
                let mut uses = false;
                step.each_use(|v| uses |= before.contains(&(v.index() as u32)));
                if before.contains(&(c.index() as u32)) && !uses {
                    at -= 1;
                }
            }
        }
        steps.insert(at, (step, makes));
    }
}
