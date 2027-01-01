// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A question that only chooses what some variables get is no jump.
//!
//! `if heap[child + 1].n < heap[child].n { child += 1 }` goes one way as often as the other. A
//! processor goes on by a guess before it has the answer, and a wrong guess costs it some twenty
//! cycles, for a step or two that the answer stands for. So what either way makes is made, and
//! the answer chooses.
//!
//! **Which questions.** The order of two numbers, or whether one byte is zero, where all of them
//! were read from memory in this turn of a loop. What a loop counts, and what it remembers of the
//! turns before, is guessed well, and so is whether two numbers are equal. A loop also remembers
//! what lies at a place that only the answer changes: `if xs[i] > xs[at] { at = i }`. Either way
//! does nothing but write a few variables with what is there, or with what a few steps make of it.
//!
//! **What is chosen.** Mostly what a variable gets. But where one way adds a number to it, or takes
//! one away, and the other leaves it as it is (`if b { count += 1 }`), the number is chosen: that one
//! or none. A variable that goes round in the loop then waits for one sum a turn, and not for the
//! choice behind it as well. The steps that are left go round in every loop. Where the number is
//! one, the answer is that number.
//!
//! **What a way asks itself** is asked in front of the choice: whether a step is left, or whether a
//! sum has run over. If the answer to that is the seldom one the old question is asked, which lies
//! in a cold block with both of its ways, and all goes on as it did.

use super::fold::Constant;
use super::late::moves;
use super::live::Live;
use super::ways::Ways;
use crate::ir::{
    block, value, Block, CheckedOp, End, FloatCC, Function, IntCC, IntImmOp, IntOp, Op, Said, Step,
    Type, Value, Variable,
};

/// How many variables are chosen for at the most.
const MOST: usize = 5;

/// How many steps are made for one way at the most, those that read a variable not counted.
const SHORT: usize = 6;

/// How many questions of its own a way has at the most.
const ASKS: usize = 2;

/// How many blocks a way goes through at the most until it meets the other one.
const FAR: usize = 6;

/// How many variables are looked at of those that a place in memory is made of.
const DEEP: usize = 24;

struct Chosen<'a> {
    f: &'a mut Function,
    ways: &'a Ways,
    steps: &'a mut Vec<Vec<Said>>,
    types: &'a mut Vec<Type>,
    /// Which values are known. A step that makes one of those makes no code.
    constants: &'a mut Vec<Option<Constant>>,
    /// The blocks in the order they lie in.
    filled: &'a mut Vec<Block>,
    /// For each value the block that makes it, and its step's place there.
    made: Vec<Option<(Block, usize)>>,
    /// What is asked for where, as it was before the first question went.
    live: Option<Live>,
}

/// What a block asks at its end, where that looks at nothing but words of memory.
struct Question {
    asked: Op,
    /// Whether the comparison is a step that is there for the question alone.
    is_its_own: bool,
    /// The words, each with the block that reads it.
    read: Vec<(Block, Value)>,
}

/// What one answer leads to, up to the block that it goes on in then.
#[derive(Clone)]
struct Side {
    /// What it makes in front of its first question, its second one, and so on, and behind the last.
    parts: Vec<Vec<Said>>,
    /// Its own questions, each with whether it's the first block that is the seldom one.
    asks: Vec<(Value, bool)>,
    writes: Vec<(Variable, Value)>,
    /// What it reads of a variable that it wrote, and what that is.
    same: Vec<(Value, Value)>,
    /// How many steps it makes that are more than reading a variable.
    count: usize,
    blocks: Vec<Block>,
    to: Block,
}

/// A sum or a difference that is all one side does to a variable.
struct Adds {
    var: Variable,
    /// What the variable gets there.
    makes: Value,
    /// It's the second one of a sum's two numbers.
    is_second: bool,
}

/// What was there when the question was asked: what a variable had, or a value.
#[derive(Clone, Copy)]
enum Had {
    Of(Variable),
    Is(Value),
}

/// What an answer adds to a variable, or takes from it.
#[derive(Clone, Copy, PartialEq)]
enum Number {
    Int(i64),
    Of(Value),
}

/// The numbers that were chosen, each by the answer that it's for: yes, or no.
type Numbers = Vec<((bool, Number), Value)>;

impl Side {
    /// The step of this side's that makes `v`.
    fn made(&self, v: Value) -> Option<&Step> {
        let mut steps = self.parts.iter().flatten();
        let own = steps.find(|(_, makes)| makes.start as usize == v.index());
        own.map(|(step, _)| step)
    }

    /// What `v` is of what was there at the question, unless this side works it out.
    fn had(&self, v: Value) -> Option<Had> {
        match self.made(v) {
            Some(Step::Read(var)) => Some(Had::Of(*var)),
            Some(_) => None,
            None => Some(Had::Is(v)),
        }
    }

    fn writes(&self, var: Variable) -> Option<Value> {
        let own = self.writes.iter().find(|(x, _)| *x == var);
        own.map(|(_, v)| *v)
    }

    fn name(&self, v: Value) -> Value {
        let own = self.same.iter().find(|(x, _)| *x == v);
        own.map_or(v, |(_, is)| *is)
    }
}

/// Do so wherever it holds, and say how often. The ways are others behind this.
pub(super) fn chosen(
    f: &mut Function,
    ways: &Ways,
    steps: &mut Vec<Vec<Said>>,
    (types, constants): (&mut Vec<Type>, &mut Vec<Option<Constant>>),
    filled: &mut Vec<Block>,
) -> usize {
    #[cfg(test)]
    if super::one::tests::KEEP.get() {
        return 0;
    }
    // Most questions have a cold block for one answer: those that hardly ever get it.
    let asks = |block: &Block| match &steps[block.index()][..] {
        [own @ .., (Step::End(End::Branch(c, then, other)), _)] => {
            [block, then, other].iter().all(|block| !f.is_cold(**block))
                && may_ask_what_was_read(own, *c)
        }
        _ => false,
    };
    let asks: Vec<Block> = ways.order.iter().copied().filter(asks).collect();
    if asks.is_empty() {
        return 0;
    }
    let mut made = vec![None; types.len()];
    for block in &ways.order {
        for (at, (_, makes)) in steps[block.index()].iter().enumerate() {
            makes
                .clone()
                .for_each(|v| made[v as usize] = Some((*block, at)));
        }
    }
    let mut this = Chosen {
        f,
        ways,
        steps,
        types,
        constants,
        filled,
        made,
        live: None,
    };
    asks.into_iter().filter(|block| this.block(*block)).count()
}

/// What holds where `cc` doesn't.
fn otherwise(cc: IntCC) -> IntCC {
    match cc {
        IntCC::Equal => IntCC::NotEqual,
        IntCC::NotEqual => IntCC::Equal,
        IntCC::SignedLessThan => IntCC::SignedGreaterThanOrEqual,
        IntCC::SignedLessThanOrEqual => IntCC::SignedGreaterThan,
        IntCC::SignedGreaterThan => IntCC::SignedLessThanOrEqual,
        IntCC::SignedGreaterThanOrEqual => IntCC::SignedLessThan,
        IntCC::UnsignedLessThan => IntCC::UnsignedGreaterThanOrEqual,
        IntCC::UnsignedLessThanOrEqual => IntCC::UnsignedGreaterThan,
        IntCC::UnsignedGreaterThan => IntCC::UnsignedLessThanOrEqual,
        IntCC::UnsignedGreaterThanOrEqual => IntCC::UnsignedLessThan,
    }
}

fn is_same(cc: IntCC) -> bool {
    matches!(cc, IntCC::Equal | IntCC::NotEqual)
}

/// Whether the answer `c` may be one about words of memory, by the last of the block's steps: no
/// comparison of its own, or one of the right kind ([`Chosen::asks_what_was_read`]).
fn may_ask_what_was_read(steps: &[Said], c: Value) -> bool {
    let own = steps
        .last()
        .filter(|(_, makes)| makes.start as usize == c.index());
    match own.map(|(step, _)| step) {
        Some(Step::Op(Op::IntCmp(cc, ..))) => !is_same(*cc),
        Some(Step::Op(Op::IntCmpImm(cc, _, n))) => is_same(*cc) && *n == 0,
        _ => true,
    }
}

impl Chosen<'_> {
    fn block(&mut self, own: Block) -> bool {
        let last = self.steps[own.index()].last();
        let Some((Step::End(End::Branch(c, then, other)), _)) = last else {
            return false;
        };
        let (c, then, other) = (*c, *then, *other);
        let Some(question) = self.asks_what_was_read(own, c) else {
            return false;
        };
        let (x, y) = (self.ways_on(own, then), self.ways_on(own, other));
        let meet = |x: &&Side| y.iter().any(|y| y.to == x.to);
        let Some(x) = x.iter().find(meet) else {
            return false;
        };
        let Some(y) = y.iter().find(|y| y.to == x.to) else {
            return false;
        };
        if !self.comes_back(own, None) {
            return false;
        }
        let live = self.live.get_or_insert_with(|| {
            let after: Vec<Block> = self.ways.order.iter().rev().copied().collect();
            let each_way = |block: Block, way: &mut dyn FnMut(Block)| {
                if let Some((Step::End(end), _)) = self.steps[block.index()].last() {
                    end.each_way(way);
                }
            };
            Live::of(self.f, &after, each_way, |block, step| {
                self.steps[block.index()]
                    .iter()
                    .rev()
                    .for_each(|s| step(&s.0));
            })
        });
        let mut vars: Vec<Variable> = x.writes.iter().chain(&y.writes).map(|w| w.0).collect();
        vars.sort_unstable_by_key(|var| var.index());
        vars.dedup();
        vars.retain(|var| live.is(x.to, *var));
        let chosen = |var: &&Variable| x.writes(**var) != y.writes(**var);
        let of_floats = |var: &Variable| self.f.variables()[var.index()] == Type::F64;
        let count = vars.iter().filter(chosen).count();
        if count > MOST || vars.iter().filter(chosen).any(of_floats) {
            return false;
        }
        // It's asked again and again, each time of other words.
        let mut circle = self.circle(own);
        // What the two do is asked of each by itself.
        let blocks = x.blocks.iter().chain(&y.blocks);
        blocks.for_each(|block| circle[block.index()] = false);
        let is_older = |(at, v): &(Block, Value)| {
            let stays = |side: &Side| self.stays(*v, side, &circle);
            self.comes_back(own, Some(*at)) || stays(x) || stays(y)
        };
        if question.read.iter().any(is_older) {
            return false;
        }
        // The question goes, and the comparison that was made for it.
        let len = self.steps[own.index()].len();
        self.steps[own.index()].truncate(len - 1 - usize::from(question.is_its_own));
        self.make(own, &question.asked, (then, other), [x, y], &vars);
        true
    }

    /// The comparison that `c` is the answer to, if it looks at nothing but words of memory. A byte
    /// that is asked for being zero is its own answer.
    fn asks_what_was_read(&self, own: Block, c: Value) -> Option<Question> {
        let read = |v: Value| {
            let (block, at) = self.made[v.index()]?;
            let step = &self.steps[block.index()][at].0;
            let is = matches!(step, Step::Op(Op::Load(..) | Op::LoadBy(..)));
            is.then_some((block, v))
        };
        if let Some(at) = read(c).filter(|_| self.types[c.index()] == Type::I8) {
            return Some(Question {
                asked: Op::IntCmpImm(IntCC::NotEqual, c, 0),
                is_its_own: false,
                read: vec![at],
            });
        }
        let steps = &self.steps[own.index()];
        let (Step::Op(asked), makes) = steps.get(steps.len().checked_sub(2)?)? else {
            return None;
        };
        let read = match asked {
            Op::IntCmp(cc, x, y) if !is_same(*cc) => vec![read(*x)?, read(*y)?],
            Op::FloatCmp(FloatCC::Equal | FloatCC::NotEqual | FloatCC::Unordered, ..) => {
                return None;
            }
            Op::FloatCmp(_, x, y) => vec![read(*x)?, read(*y)?],
            Op::IntCmpImm(cc, x, 0) if is_same(*cc) && self.types[x.index()] == Type::I8 => {
                vec![read(*x)?]
            }
            _ => return None,
        };
        let is_its_own = *makes == (c.index() as u32..c.index() as u32 + 1);
        is_its_own.then(|| Question {
            asked: asked.clone(),
            is_its_own,
            read,
        })
    }

    /// Whether the word `v` lies at the same place in the next turn, if this one goes on by `side`:
    /// nothing that the place is made of is worked out of what it was. Where there is more to it than
    /// [`DEEP`] variables it's taken to be.
    fn stays(&self, v: Value, side: &Side, circle: &[bool]) -> bool {
        // The variables, and what each gets in a turn: from which one, and whether that's a copy.
        let mut vars: Vec<Variable> = Vec::new();
        let mut gets: Vec<(usize, usize, bool)> = Vec::new();
        let number = |vars: &mut Vec<Variable>, var: Variable| {
            let known = vars.iter().position(|x| *x == var);
            known.unwrap_or_else(|| {
                vars.push(var);
                vars.len() - 1
            })
        };
        for (var, _) in self.made_of(v) {
            number(&mut vars, var);
        }
        let mut at = 0;
        while let Some(var) = vars.get(at).copied() {
            if vars.len() > DEEP {
                return true;
            }
            let own = self.steps.iter().zip(circle).filter(|(_, is)| **is);
            let steps = own.flat_map(|(steps, _)| steps);
            let written = steps.filter_map(|(step, _)| match step {
                Step::Write(x, v) if *x == var => Some(*v),
                _ => None,
            });
            for v in written.chain(side.writes(var)) {
                for (from, is_copy) in self.made_of(v) {
                    gets.push((at, number(&mut vars, from), is_copy));
                }
            }
            at += 1;
        }
        // Somewhere it goes round, and is worked out on the way.
        let leads = |from: usize, to: usize| {
            let mut seen = vec![false; vars.len()];
            let mut open = vec![from];
            while let Some(at) = open.pop() {
                if at == to {
                    return true;
                }
                if !std::mem::replace(&mut seen[at], true) {
                    open.extend(gets.iter().filter(|(x, ..)| *x == at).map(|(_, y, _)| *y));
                }
            }
            false
        };
        !(gets.iter()).any(|(var, from, is_copy)| !is_copy && leads(*from, *var))
    }

    /// The variables that `v` is made of, and whether it's a copy of the one.
    fn made_of(&self, v: Value) -> Vec<(Variable, bool)> {
        let (mut all, mut vars) = (vec![v], Vec::new());
        let mut at = 0;
        while let Some(v) = all.get(at).copied() {
            if let Some((block, step)) = self.made[v.index()] {
                match &self.steps[block.index()][step].0 {
                    Step::Read(var) => vars.push((*var, at == 0)),
                    step => step.each_use(|v| {
                        if !all.contains(&v) {
                            all.push(v);
                        }
                    }),
                }
            }
            at += 1;
        }
        vars
    }

    /// The blocks that a turn from `own` to `own` may go through, but for cold ones.
    fn circle(&self, own: Block) -> Vec<bool> {
        let blocks = self.steps.len();
        let mut into: Vec<Vec<Block>> = vec![Vec::new(); blocks];
        let mut on: Vec<Vec<Block>> = vec![Vec::new(); blocks];
        for (n, steps) in self.steps.iter().enumerate() {
            let from = block(n as u32);
            if let Some((Step::End(end), _)) = steps.last().filter(|_| !self.f.is_cold(from)) {
                end.each_way(|to| {
                    if !self.f.is_cold(to) {
                        into[to.index()].push(from);
                        on[n].push(to);
                    }
                });
            }
        }
        let from_there = |ways: &[Vec<Block>]| {
            let (mut seen, mut open) = (vec![false; blocks], vec![own]);
            while let Some(at) = open.pop() {
                for to in &ways[at.index()] {
                    if !std::mem::replace(&mut seen[to.index()], true) {
                        open.push(*to);
                    }
                }
            }
            seen
        };
        let (behind, before) = (from_there(&on), from_there(&into));
        behind.iter().zip(before).map(|(x, y)| *x && y).collect()
    }

    /// Whether somebody who has left `own` may come there again, and not by way of `without`.
    fn comes_back(&self, own: Block, without: Option<Block>) -> bool {
        if without == Some(own) {
            return false;
        }
        let mut seen = vec![false; self.steps.len()];
        let mut open = vec![own];
        while let Some(block) = open.pop() {
            if let Some((Step::End(end), _)) = self.steps[block.index()].last() {
                let mut comes = false;
                end.each_way(|to| {
                    comes |= to == own;
                    if Some(to) != without && !std::mem::replace(&mut seen[to.index()], true) {
                        open.push(to);
                    }
                });
                if comes {
                    return true;
                }
            }
        }
        false
    }

    /// What the way from `own` to `first` does up to each block that it comes to, while that is
    /// nothing that anybody could tell from not doing it, but for the variables that it writes.
    fn ways_on(&self, own: Block, first: Block) -> Vec<Side> {
        let mut all = vec![Side {
            parts: vec![Vec::new()],
            asks: Vec::new(),
            writes: Vec::new(),
            same: Vec::new(),
            count: 0,
            blocks: Vec::new(),
            to: first,
        }];
        while all.len() < FAR {
            let last = &all[all.len() - 1];
            // A block that a question before this one has made is none of the ways'.
            let is_new = last.to.index() >= self.ways.into.len();
            let is_again = last.to == own || last.blocks.contains(&last.to);
            if is_new || is_again || self.f.is_cold(last.to) {
                break;
            }
            let Some(side) = self.one_block_on(last.clone()) else {
                break;
            };
            all.push(side);
        }
        all
    }

    fn one_block_on(&self, mut side: Side) -> Option<Side> {
        let at = side.to;
        side.blocks.push(at);
        for (step, makes) in &self.steps[at.index()] {
            let mut step = step.clone();
            step.each_use_mut(|v| *v = side.name(*v));
            match step {
                Step::Read(var) => match side.writes(var) {
                    Some(v) => side.same.push((value(makes.start), v)),
                    None => side.parts.last_mut()?.push((step, makes.clone())),
                },
                Step::Write(var, v) => {
                    side.writes.retain(|(x, _)| *x != var);
                    side.writes.push((var, v));
                }
                Step::Op(_) if moves(&step) => {
                    side.count += 1;
                    side.parts.last_mut()?.push((step, makes.clone()));
                }
                Step::End(End::Jump(to, with)) if with.is_empty() => side.to = to,
                Step::End(End::Branch(c, then, other)) => {
                    let seldom = self.f.is_cold(then);
                    if seldom == self.f.is_cold(other) {
                        return None;
                    }
                    side.asks.push((c, seldom));
                    side.parts.push(Vec::new());
                    side.to = if seldom { other } else { then };
                }
                _ => return None,
            }
        }
        (side.count <= SHORT && side.asks.len() <= ASKS).then_some(side)
    }

    fn make(
        &mut self,
        own: Block,
        asked: &Op,
        (then, other): (Block, Block),
        sides: [&Side; 2],
        vars: &[Variable],
    ) {
        // The old question, for whoever can't go on by a choice.
        let old = self.f.add_block(true);
        self.steps.push(Vec::new());
        self.filled.push(old);
        let c = self.add(old, Step::Op(asked.clone()), Type::I8);
        let end = Step::End(End::Branch(c, then, other));
        self.steps[old.index()].push((end, 0..0));
        // So is a block that nobody else comes to.
        for block in sides.iter().flat_map(|side| &side.blocks) {
            if !self.is_come_to(*block) {
                self.f.make_cold(*block);
            }
        }
        // What either way makes, each value with a number of its own.
        let mut at = own;
        let mut names: Vec<(Value, Value)> = Vec::new();
        let mut numbers = Numbers::new();
        let mut added: Vec<(Variable, Value)> = Vec::new();
        let adds = [[0, 1], [1, 0]].map(|[a, b]| self.adds(own, sides[a], sides[b], vars));
        for ((side, adds), is_yes) in sides.into_iter().zip(adds).zip([true, false]) {
            added.extend(adds.iter().map(|one| (one.var, one.makes)));
            let mut asks = side.asks.iter();
            for part in &side.parts {
                for (step, makes) in part {
                    let mut step = step.clone();
                    let name = |v: &Value| names.iter().find(|(x, _)| x == v).map(|(_, to)| *to);
                    step.each_use_mut(|v| *v = name(v).unwrap_or(*v));
                    let mut adds = adds.iter();
                    if let Some(one) = adds.find(|one| one.makes.index() == makes.start as usize) {
                        if let (true, Step::Op(Op::Checked(_, x, y) | Op::IntOp(_, x, y))) =
                            (one.is_second, &mut step)
                        {
                            std::mem::swap(x, y);
                        }
                        self.adds_by_the_answer(at, &mut step, (asked, is_yes), &mut numbers);
                    }
                    let from = self.types.len() as u32;
                    for v in makes.clone() {
                        let to = self.like(at, value(v));
                        names.push((value(v), to));
                    }
                    let makes = from..from + makes.len() as u32;
                    self.steps[at.index()].push((step, makes));
                }
                if let Some((c, seldom)) = asks.next() {
                    let next = self.block_behind(at);
                    let (then, other) = if *seldom { (old, next) } else { (next, old) };
                    let c = names.iter().find(|(x, _)| x == c).map_or(*c, |(_, to)| *to);
                    let end = Step::End(End::Branch(c, then, other));
                    self.steps[at.index()].push((end, 0..0));
                    at = next;
                }
            }
        }
        // The choice, with a comparison for each variable, which is asked once where they stand
        // one behind the other. All are chosen before any is written.
        let mut writes: Vec<Said> = Vec::new();
        for var in vars {
            if let Some((_, v)) = added.iter().find(|(of, _)| of == var) {
                let v = names.iter().find(|(x, _)| x == v).map_or(*v, |(_, to)| *to);
                writes.push((Step::Write(*var, v), 0..0));
                continue;
            }
            let mut its = [value(0); 2];
            let same = sides[0].writes(*var) == sides[1].writes(*var);
            for (v, side) in its.iter_mut().zip(sides) {
                *v = match side.writes(*var) {
                    Some(v) => names.iter().find(|(x, _)| *x == v).map_or(v, |(_, to)| *to),
                    None => {
                        let ty = self.f.variables()[var.index()];
                        self.add(at, Step::Read(*var), ty)
                    }
                };
            }
            let v = match same {
                true => its[0],
                false => {
                    let c = self.add(at, Step::Op(asked.clone()), Type::I8);
                    let ty = self.types[its[0].index()];
                    self.add(at, Step::Op(Op::Select(c, its[0], its[1])), ty)
                }
            };
            writes.push((Step::Write(*var, v), 0..0));
        }
        let own = &mut self.steps[at.index()];
        own.append(&mut writes);
        own.push((Step::End(End::Jump(sides[0].to, Vec::new())), 0..0));
    }

    /// The sums and differences that are all that sets the two sides apart in one of `vars`: the
    /// `other` side leaves it as it is, or gives it the very number that `side` adds something to.
    /// The two part at the end of `own`. (There are sums of narrower ints with a constant alone.)
    fn adds(&self, own: Block, side: &Side, other: &Side, vars: &[Variable]) -> Vec<Adds> {
        let adds = |var: Variable| {
            let makes = side.writes(var)?;
            if self.types[makes.index()] != Type::I64 {
                return None;
            }
            let had = match other.writes(var) {
                Some(v) => other.had(v)?,
                None => Had::Of(var),
            };
            let Step::Op(op) = side.made(makes)? else {
                return None;
            };
            let (first, second) = match op {
                Op::Checked(CheckedOp::Add, x, y) | Op::IntOp(IntOp::Add, x, y) => (*x, Some(*y)),
                Op::Checked(CheckedOp::Sub | CheckedOp::Take, x, _)
                | Op::IntOp(IntOp::Sub, x, _)
                | Op::IntImmOp(IntImmOp::Add, x, _) => (*x, None),
                _ => return None,
            };
            let is_its = |v: Value| match (side.had(v), had) {
                (Some(Had::Of(x)), Had::Of(y)) => x == y,
                (Some(Had::Is(x)), Had::Is(y)) => x == y,
                (Some(Had::Of(var)), Had::Is(v)) | (Some(Had::Is(v)), Had::Of(var)) => {
                    self.has(own, var, v)
                }
                (None, _) => false,
            };
            let is_second = !is_its(first);
            (!is_second || second.is_some_and(is_its)).then_some(Adds {
                var,
                makes,
                is_second,
            })
        };
        let mut all: Vec<Adds> = Vec::new();
        for one in vars.iter().filter_map(|var| adds(*var)) {
            // `x + y` that both of them get is a sum for one of the two alone.
            let first = all.iter().find(|first| first.makes == one.makes);
            if first.is_none_or(|first| first.is_second == one.is_second) {
                all.push(one);
            }
        }
        all
    }

    /// Whether `v` is what `var` has at the end of `at`: what was written there last, or what was
    /// read there and nothing written since. It's asked back to where several ways meet, or where
    /// the function begins: whoever comes back there isn't the only one who comes.
    fn has(&self, mut at: Block, var: Variable, v: Value) -> bool {
        loop {
            for (step, makes) in self.steps[at.index()].iter().rev() {
                match step {
                    Step::Write(to, last) if *to == var => return *last == v,
                    Step::Read(of) if *of == var && makes.start as usize == v.index() => {
                        return true;
                    }
                    _ => {}
                }
            }
            match self.ways.into[at.index()][..] {
                [before] if at != self.ways.order[0] => at = before,
                _ => return false,
            }
        }
    }

    /// `step` adds a number or takes one away: from here on only where the answer to the question
    /// that `asked` is yes, or no if that's the side which does so, and else none.
    fn adds_by_the_answer(
        &mut self,
        at: Block,
        step: &mut Step,
        (asked, is_yes): (&Op, bool),
        numbers: &mut Numbers,
    ) {
        let (is, to, by) = match step {
            Step::Op(Op::IntImmOp(IntImmOp::Add, to, -1)) => (IntOp::Sub, *to, Number::Int(1)),
            Step::Op(Op::IntImmOp(IntImmOp::Add, to, n)) => (IntOp::Add, *to, Number::Int(*n)),
            Step::Op(Op::IntOp(is, to, v)) => (*is, *to, self.number(*v)),
            Step::Op(Op::Checked(_, to, v)) => (IntOp::Add, *to, self.number(*v)),
            _ => return,
        };
        let known = numbers.iter().find(|(of, _)| *of == (is_yes, by));
        let chosen = match known {
            Some((_, chosen)) => *chosen,
            None => {
                let chosen = self.number_or_none(at, asked, is_yes, by);
                numbers.push(((is_yes, by), chosen));
                chosen
            }
        };
        match step {
            Step::Op(Op::Checked(_, _, v)) => *v = chosen,
            _ => *step = Step::Op(Op::IntOp(is, to, chosen)),
        }
    }

    fn number(&self, v: Value) -> Number {
        let made = self.made[v.index()].map(|(block, at)| &self.steps[block.index()][at].0);
        match made {
            Some(Step::Op(Op::Int(_, n))) => Number::Int(*n),
            _ => Number::Of(v),
        }
    }

    /// The number `by` if the answer is the one that it's for, and else zero.
    fn number_or_none(&mut self, at: Block, asked: &Op, is_yes: bool, by: Number) -> Value {
        if by == Number::Int(1) {
            // The answer is one or zero itself.
            let is = match (is_yes, asked) {
                (true, asked) => asked.clone(),
                (_, Op::IntCmp(cc, x, y)) => Op::IntCmp(otherwise(*cc), *x, *y),
                (_, Op::IntCmpImm(cc, x, n)) => Op::IntCmpImm(otherwise(*cc), *x, *n),
                // Of two floats neither may hold.
                (_, asked) => {
                    let is = self.add(at, Step::Op(asked.clone()), Type::I8);
                    Op::IntCmpImm(IntCC::Equal, is, 0)
                }
            };
            let is = self.add(at, Step::Op(is), Type::I8);
            return self.add(at, Step::Op(Op::Widen(Type::I64, is)), Type::I64);
        }
        let mut int = |n: i64| self.add(at, Step::Op(Op::Int(Type::I64, n)), Type::I64);
        let none = int(0);
        let by = match by {
            Number::Int(n) => int(n),
            Number::Of(v) => v,
        };
        let c = self.add(at, Step::Op(asked.clone()), Type::I8);
        let (yes, no) = if is_yes { (by, none) } else { (none, by) };
        self.add(at, Step::Op(Op::Select(c, yes, no)), Type::I64)
    }

    /// Whether a block that isn't cold leads to `to`.
    fn is_come_to(&self, to: Block) -> bool {
        let leads = |(n, steps): (usize, &Vec<Said>)| {
            let mut leads = false;
            if let Some((Step::End(end), _)) = steps.last() {
                end.each_way(|way| leads |= way == to);
            }
            leads && !self.f.is_cold(block(n as u32))
        };
        self.steps.iter().enumerate().any(leads)
    }

    /// `at` has one step more, which makes this.
    fn add(&mut self, at: Block, step: Step, ty: Type) -> Value {
        let known = match step {
            Step::Op(Op::Int(_, n)) => Some(Constant::Int(n)),
            _ => None,
        };
        let v = self.one_more(at, ty, known);
        let number = v.index() as u32;
        self.steps[at.index()].push((step, number..number + 1));
        v
    }

    /// A value more, of the type that `like` has, which the next step of `at` makes.
    fn like(&mut self, at: Block, like: Value) -> Value {
        let known = self.constants.get(like.index()).copied().flatten();
        self.one_more(at, self.types[like.index()], known)
    }

    fn one_more(&mut self, at: Block, ty: Type, known: Option<Constant>) -> Value {
        self.constants.resize(self.types.len(), None);
        self.types.push(ty);
        self.constants.push(known);
        self.made.push(Some((at, self.steps[at.index()].len())));
        value(self.types.len() as u32 - 1)
    }

    /// A block more, which lies behind `from`.
    fn block_behind(&mut self, from: Block) -> Block {
        let block = self.f.add_block(false);
        self.steps.push(Vec::new());
        let at = self.filled.iter().position(|own| *own == from);
        self.filled
            .insert(at.map_or(self.filled.len(), |at| at + 1), block);
        block
    }
}
