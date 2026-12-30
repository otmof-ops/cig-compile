// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A branch on two questions put together is two branches.
//!
//! An emitter asks whether two values are ints, or whether a loop goes on and
//! its counter did not overflow, and puts the answers together to branch
//! once. Each answer is a register then, and what they are together another
//! one. A machine that asks and jumps, and asks and jumps, needs none of
//! them, and nearly every such jump goes the way it went before.
//!
//! What was put together is still made where it was. Whoever makes code of
//! the function leaves it out where nobody uses it any more.

use crate::ir::{value, Block, End, Function, IntCC, IntImmOp, IntOp, Op, Step, Value};

/// How deep a question is taken apart.
const DEEP: u32 = 8;

/// `f` with every such branch taken apart.
pub(super) fn parted(f: Function) -> Function {
    let mut from = vec![u32::MAX; f.values()];
    let mut uses = vec![0u32; f.values()];
    for (at, (step, makes)) in f.steps().enumerate() {
        makes.for_each(|v| from[v as usize] = at as u32);
        step.each_use(|v| uses[v.index()] += 1);
    }
    let mut parting = Parting { f, from, uses };
    let mut filled = Vec::new();
    let mut parts = false;
    for block in parting.f.filled().collect::<Vec<_>>() {
        let mut steps: Vec<_> = parting.f.steps_of(block).collect();
        let last = steps.pop().map(|at| parting.f.step(at).0.clone());
        let mut own: Vec<_> = steps.into_iter().map(|at| parting.f.said(at)).collect();
        let Some(Step::End(end)) = last else {
            continue;
        };
        let mut more = Vec::new();
        let end = match end {
            End::Branch(c, then, other) if then != other => {
                let cold = parting.f.is_cold(block);
                let asked = parting.ask(c, then, other, cold, DEEP, &mut more);
                parts |= asked != End::Branch(c, then, other);
                asked
            }
            end => end,
        };
        own.push((Step::End(end), 0..0));
        filled.push((block, own));
        for (block, end) in more {
            filled.push((block, vec![(Step::End(end), 0..0)]));
        }
    }
    if parts {
        parting.f.fill_anew(filled);
    }
    parting.f
}

/// What a question is made of.
enum Made {
    /// Both, or one of the two.
    Both(Value, Value),
    Either(Value, Value),
    /// Another one, or its opposite.
    Same(Value),
    Not(Value),
    Itself,
}

struct Parting {
    f: Function,
    /// For each value the step that makes it.
    from: Vec<u32>,
    uses: Vec<u32>,
}

impl Parting {
    fn op(&self, v: Value) -> Option<&Op> {
        match self.f.step(self.from[v.index()] as usize).0 {
            Step::Op(op) => Some(op),
            _ => None,
        }
    }

    /// Whether the value is 1 or 0.
    fn is_answer(&self, v: Value, deep: u32) -> bool {
        let is = |v: &Value| deep > 0 && self.is_answer(*v, deep - 1);
        match self.op(v) {
            Some(Op::IntCmp(..) | Op::IntCmpImm(..) | Op::FloatCmp(..)) => true,
            Some(Op::Int(_, n)) => matches!(n, 0 | 1),
            Some(Op::Checked(..)) => self.is_overflow(v),
            Some(Op::IntOp(IntOp::And | IntOp::Or, x, y) | Op::Select(_, x, y)) => is(x) && is(y),
            Some(Op::IntImmOp(IntImmOp::Xor, x, 1) | Op::Narrow(_, x) | Op::Widen(_, x)) => is(x),
            _ => false,
        }
    }

    /// Whether it says that a sum, a difference or a product is none.
    fn is_overflow(&self, v: Value) -> bool {
        let at = self.from[v.index()] as usize;
        matches!(self.f.step(at), (Step::Op(Op::Checked(..)), makes) if value(makes.start) != v)
    }

    fn made(&self, c: Value) -> Made {
        let answer = |v: Value| self.is_answer(v, DEEP);
        let alone = self.uses[c.index()] == 1;
        match self.op(c) {
            Some(Op::IntOp(IntOp::And, x, y)) if alone && answer(*x) && answer(*y) => {
                Made::Both(*x, *y)
            }
            Some(Op::IntOp(IntOp::Or, x, y)) if alone => Made::Either(*x, *y),
            Some(Op::IntImmOp(IntImmOp::Xor, x, 1)) if answer(*x) => Made::Not(*x),
            Some(Op::IntCmpImm(IntCC::Equal, x, 0)) => Made::Not(*x),
            Some(Op::IntCmpImm(IntCC::NotEqual, x, 0)) => Made::Same(*x),
            Some(Op::Widen(_, x)) => Made::Same(*x),
            Some(Op::Narrow(_, x)) if answer(*x) => Made::Same(*x),
            _ => Made::Itself,
        }
    }

    /// Whether the question, or its opposite, is an overflow.
    fn on_overflow(&self, mut c: Value) -> bool {
        for _ in 0..DEEP {
            match self.made(c) {
                Made::Not(x) | Made::Same(x) => c = x,
                _ => break,
            }
        }
        self.is_overflow(c)
    }

    /// An end that goes on in `then` where `c` is not zero and in `other`
    /// where it is, and the blocks it goes by, in the order they are asked.
    fn ask(
        &mut self,
        c: Value,
        then: Block,
        other: Block,
        cold: bool,
        deep: u32,
        more: &mut Vec<(Block, End)>,
    ) -> End {
        let made = match deep {
            0 => Made::Itself,
            _ => self.made(c),
        };
        let deep = deep.saturating_sub(1);
        // An overflow is in the flags as long as nothing else was asked.
        let first = |this: &Self, x, y| match this.on_overflow(y) && !this.on_overflow(x) {
            true => (y, x),
            false => (x, y),
        };
        match made {
            Made::Itself => End::Branch(c, then, other),
            Made::Same(x) => self.ask(x, then, other, cold, deep, more),
            Made::Not(x) => self.ask(x, other, then, cold, deep, more),
            Made::Both(x, y) | Made::Either(x, y) => {
                let (x, y) = first(self, x, y);
                let next = self.f.add_block(cold);
                if self.f.is_apart(then) && self.f.is_apart(other) {
                    self.f.set_apart(next);
                }
                let own = match made {
                    Made::Both(..) => self.ask(x, next, other, cold, deep, more),
                    _ => self.ask(x, then, next, cold, deep, more),
                };
                let at = more.len();
                let end = self.ask(y, then, other, cold, deep, more);
                more.insert(at, (next, end));
                own
            }
        }
    }
}
