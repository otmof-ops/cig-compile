// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What of a function is known before it runs, said in its place: an
//! operation on constants is one, a choice whose question is answered is what
//! it chooses, and so is a branch.
//!
//! An emitter says what is right for any operand. A remainder has its
//! divisor compared with -1 and another one chosen for that, and where the
//! divisor is `100` in the script all of it is known.
//!
//! **What was made is not made again.** An emitter asks for each of the
//! runtime's instructions what it needs to know, and asks the same more than
//! once: a value's tag for one form of an addition and again for the next. So
//! along blocks that have one way in, the same operation on the same values is
//! the value it was before; a place in memory, a variable or a slot is what was
//! last read or put there, until something may have written to it; and behind
//! a branch its question is answered.
//!
//! The function that comes out does what the one that went in does. A step
//! that nobody uses any more is still in it: whoever makes code of it leaves
//! that out ([`super::known`]).

use crate::ir::check::bytes;
use crate::ir::interpret::{of_two_ints, whether, with_a_constant};
use crate::ir::{
    Block, CheckedOp, End, Function, IntImmOp, IntOp, Op, Slot, Step, Type, Value, Variable,
};

/// A value that is known.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Constant {
    /// An int, as wide as its type, with its sign above it.
    Int(i64),
    /// A float, by its bits.
    Float(u64),
}

/// A function, and what is known of its values.
pub(super) struct Folded {
    pub f: Function,
    pub constants: Vec<Option<Constant>>,
}

/// How many operations are remembered: what is asked again is asked soon.
const MANY: usize = 48;

/// What is known where a step is looked at, of what was made on the way to it.
#[derive(Clone, Default)]
struct Seen {
    /// The answers that the branches on the way had.
    answers: Vec<(Value, i64)>,
    /// What each operation gave.
    made: Vec<(Op, Value)>,
    /// The values that are constants, one for each.
    constants: Vec<(Type, Constant, Value)>,
    /// The value of a variable that was read and not written since.
    variables: Vec<(Variable, Value)>,
    /// What lies in memory: so many bytes on from an address.
    memory: Vec<(Type, Value, i32, Value)>,
    slots: Vec<(Slot, i32, Value)>,
}

struct Folding<'a> {
    f: &'a Function,
    /// What is known at the step in hand, and at the end of each block.
    seen: Seen,
    ends: Vec<Seen>,
    /// For each block the one way in, where there is one.
    one_way: Vec<Option<Block>>,
    constants: Vec<Option<Constant>>,
    /// For each value the one it is: itself, or an older one.
    is: Vec<Value>,
}

/// The int as wide as its type, with its sign above it.
fn narrow(ty: Type, n: i64) -> i64 {
    match ty {
        Type::I8 => i64::from(n as i8),
        Type::I32 => i64::from(n as i32),
        Type::I64 | Type::F64 => n,
    }
}

pub(super) fn folded(f: &Function) -> Folded {
    let mut out = f.clone();
    let mut this = Folding {
        f,
        seen: Seen::default(),
        ends: vec![Seen::default(); f.blocks()],
        one_way: vec![None; f.blocks()],
        constants: vec![None; f.values()],
        is: (0..f.values() as u32).map(crate::ir::value).collect(),
    };
    // Each block after the ones all its ways pass: what makes a value comes
    // before what uses it.
    let Some(first) = f.filled().next() else {
        return Folded {
            constants: this.constants,
            f: out,
        };
    };
    let (mut order, mut seen) = (Vec::new(), vec![false; f.blocks()]);
    let mut open = vec![(first, false)];
    while let Some((block, left)) = open.pop() {
        if left {
            order.push(block);
        } else if !std::mem::replace(&mut seen[block.index()], true) {
            open.push((block, true));
            f.each_way(block, |to| {
                if !seen[to.index()] {
                    open.push((to, false));
                }
            });
        }
    }
    let mut ways = vec![0; f.blocks()];
    for block in &order {
        f.each_way(*block, |to| {
            ways[to.index()] += 1;
            this.one_way[to.index()] = (ways[to.index()] == 1).then_some(*block);
        });
    }
    for block in order.into_iter().rev() {
        this.block(block, &mut out);
    }
    Folded {
        constants: this.constants,
        f: out,
    }
}

impl Folding<'_> {
    fn int(&self, v: Value) -> Option<i64> {
        match self.constants[v.index()] {
            Some(Constant::Int(n)) => Some(n),
            _ => {
                let answer = self.seen.answers.iter().find(|(x, _)| *x == v);
                answer.map(|(_, n)| *n)
            }
        }
    }

    /// What is known at a block's start.
    fn enter(&mut self, block: Block, out: &Function) {
        self.seen = Seen::default();
        let Some(from) = self.one_way[block.index()] else {
            return;
        };
        self.seen = self.ends[from.index()].clone();
        let end = out.steps_of(from).next_back().map(|at| out.step(at).0);
        if let Some(Step::End(End::Branch(c, then, other))) = end {
            // A question is answered with 1 or 0. Of another int it is known
            // that it is not zero, and that is no number.
            let asks = |at: &(Op, Value)| {
                let is = matches!(at.0, Op::IntCmp(..) | Op::IntCmpImm(..) | Op::FloatCmp(..));
                is && at.1 == *c
            };
            match (*then == block, *other == block) {
                (false, true) => self.seen.answers.push((*c, 0)),
                (true, false) if self.seen.made.iter().any(asks) => {
                    self.seen.answers.push((*c, 1));
                }
                _ => {}
            }
        }
    }

    /// The value a step makes that was made before, by what is still so.
    fn again(&mut self, step: &Step, makes: Value) -> Option<Value> {
        let seen = &mut self.seen;
        match step {
            Step::Read(var) => {
                let found = seen.variables.iter().find(|(x, _)| x == var);
                if let Some((_, v)) = found {
                    return Some(*v);
                }
                seen.variables.push((*var, makes));
            }
            Step::Op(Op::Load(ty, at, on)) => {
                let is = |e: &&(Type, Value, i32, Value)| (e.0, e.1, e.2) == (*ty, *at, *on);
                if let Some(found) = seen.memory.iter().find(is) {
                    return Some(found.3);
                }
                if seen.memory.len() == MANY {
                    seen.memory.remove(0);
                }
                seen.memory.push((*ty, *at, *on, makes));
            }
            Step::Op(Op::SlotLoad(slot, on)) => {
                let is = |e: &&(Slot, i32, Value)| (e.0, e.1) == (*slot, *on);
                if let Some(found) = seen.slots.iter().find(is) {
                    return Some(found.2);
                }
                seen.slots.push((*slot, *on, makes));
            }
            Step::Op(Op::Load16(..) | Op::Load32(..) | Op::Checked(..)) => {}
            Step::Op(op) if step.only_makes() => {
                if let Some((_, v)) = seen.made.iter().rev().find(|(x, _)| x == op) {
                    return Some(*v);
                }
                if seen.made.len() == MANY {
                    seen.made.remove(0);
                }
                seen.made.push((op.clone(), makes));
            }
            _ => {}
        }
        None
    }

    /// What is no longer so behind a step, and what it put somewhere.
    fn writes(&mut self, step: &Step) {
        let seen = &mut self.seen;
        match step {
            Step::Write(var, _) => seen.variables.retain(|(x, _)| x != var),
            Step::Op(Op::Store(v, at, on)) => {
                // Another address may be the same place.
                let ty = self.f.type_of(*v);
                let (from, to) = (i64::from(*on), i64::from(*on) + i64::from(bytes(ty)));
                seen.memory.retain(|(ty, base, on, _)| {
                    let own = i64::from(*on);
                    base == at && (own >= to || own + i64::from(bytes(*ty)) <= from)
                });
                if seen.memory.len() == MANY {
                    seen.memory.remove(0);
                }
                seen.memory.push((ty, *at, *on, *v));
            }
            Step::Op(Op::SlotStore(v, slot, on)) => {
                seen.slots.retain(|(x, at, _)| (x, at) != (slot, on));
                seen.slots.push((*slot, *on, *v));
            }
            // A function that is called may write anywhere but to a slot or a
            // variable.
            Step::Op(Op::Call(..) | Op::CallAt(..)) => seen.memory.clear(),
            _ => {}
        }
    }

    fn block(&mut self, block: Block, out: &mut Function) {
        self.enter(block, out);
        for at in self.f.steps_of(block) {
            let (step, makes) = self.f.step(at);
            // The older value where one is known to be the same.
            let mut step = step.clone();
            step.each_use_mut(|v| *v = self.is[v.index()]);
            match &step {
                Step::Op(op) if !makes.is_empty() => {
                    let v = crate::ir::value(makes.start);
                    self.learn(op, v);
                    if let (Some(n), 1) = (self.constants[v.index()], makes.len()) {
                        let is = (self.f.type_of(v), n);
                        let all = &mut self.seen.constants;
                        match all.iter().find(|(ty, n, _)| (*ty, *n) == is) {
                            Some((.., older)) => self.is[v.index()] = *older,
                            None if all.len() < MANY => all.push((is.0, is.1, v)),
                            None => {}
                        }
                    } else if self.constants[v.index()].is_none() {
                        let older = self.same_as(op).or_else(|| self.again(&step, v));
                        if let Some(older) = older {
                            self.is[v.index()] = older;
                            self.constants[v.index()] = self.constants[older.index()];
                        }
                    }
                }
                Step::Read(_) => {
                    let v = crate::ir::value(makes.start);
                    if let Some(older) = self.again(&step, v) {
                        self.is[v.index()] = older;
                    }
                }
                Step::End(End::Branch(c, then, other)) => {
                    if let Some(n) = self.int(*c) {
                        let to = if n != 0 { *then } else { *other };
                        step = Step::End(End::Jump(to, Vec::new()));
                    } else if then == other {
                        step = Step::End(End::Jump(*then, Vec::new()));
                    }
                }
                Step::End(End::Table(n, default, to)) => {
                    if let Some(n) = self.int(*n) {
                        let to = to.get(n as u32 as usize).unwrap_or(default);
                        step = Step::End(End::Jump(*to, Vec::new()));
                    }
                }
                _ => {}
            }
            self.writes(&step);
            out.put_step(at, step);
        }
        self.ends[block.index()] = std::mem::take(&mut self.seen);
    }

    /// The value an operation gives back as it was, if it does.
    fn same_as(&self, op: &Op) -> Option<Value> {
        match op {
            Op::Select(c, x, y) => match self.int(*c) {
                Some(0) => Some(*y),
                Some(_) => Some(*x),
                None => (x == y).then_some(*x),
            },
            Op::IntImmOp(IntImmOp::Mul, x, 1) => Some(*x),
            Op::IntImmOp(op, x, 0) => (*op != IntImmOp::Mul).then_some(*x),
            Op::IntOp(op, x, y) => match (op, self.int(*x), self.int(*y)) {
                (IntOp::Add | IntOp::Or, Some(0), _) => Some(*y),
                (IntOp::Add | IntOp::Or | IntOp::Sub, _, Some(0)) => Some(*x),
                (IntOp::And, Some(-1), _) => Some(*y),
                (IntOp::And, _, Some(-1)) => Some(*x),
                _ => (x == y && matches!(op, IntOp::And | IntOp::Or)).then_some(*x),
            },
            _ => None,
        }
    }

    /// What `op` makes, where all it works on is known.
    fn learn(&mut self, op: &Op, v: Value) {
        let ty = self.f.type_of(v);
        let own = |n: i64| Some(Constant::Int(narrow(ty, n)));
        let made = match op {
            Op::Int(_, n) => own(*n),
            Op::Float(bits) => Some(Constant::Float(*bits)),
            Op::IntOp(op, x, y) => match (self.int(*x), self.int(*y)) {
                (Some(x), Some(y)) => of_two_ints(*op, x, y, ty).ok().and_then(own),
                _ => None,
            },
            Op::IntImmOp(op, x, n) => self
                .int(*x)
                .and_then(|x| own(with_a_constant(*op, x as u64, *n) as i64)),
            Op::IntNeg(x) => self.int(*x).and_then(|x| own(x.wrapping_neg())),
            Op::IntCmp(cc, x, y) => match (self.int(*x), self.int(*y)) {
                (Some(a), Some(b)) => {
                    let ty = self.f.type_of(*x);
                    own(i64::from(whether(*cc, a, b, ty)))
                }
                _ => None,
            },
            Op::IntCmpImm(cc, x, n) => {
                let ty = self.f.type_of(*x);
                let x = self.int(*x);
                x.and_then(|x| own(i64::from(whether(*cc, x, narrow(ty, *n), ty))))
            }
            Op::Widen(_, x) => {
                let n = self.int(*x);
                let from = self.f.type_of(*x);
                n.and_then(|n| match from {
                    Type::I8 => own(i64::from(n as u8)),
                    _ => own(i64::from(n as u32)),
                })
            }
            Op::Narrow(_, x) => self.int(*x).and_then(own),
            Op::ToFloat(x) => {
                let n = self.int(*x);
                n.map(|n| Constant::Float((n as f64).to_bits()))
            }
            Op::Bits(Type::F64, x) => self.int(*x).map(|n| Constant::Float(n as u64)),
            Op::Bits(_, x) => match self.constants[x.index()] {
                Some(Constant::Float(bits)) => own(bits as i64),
                _ => None,
            },
            Op::Checked(op, x, y) => {
                if let (Some(x), Some(y)) = (self.int(*x), self.int(*y)) {
                    let (n, over) = match op {
                        CheckedOp::Add => x.overflowing_add(y),
                        CheckedOp::Sub => x.overflowing_sub(y),
                        CheckedOp::Mul => x.overflowing_mul(y),
                    };
                    self.constants[v.index() + 1] = Some(Constant::Int(i64::from(over)));
                    own(n)
                } else {
                    None
                }
            }
            _ => None,
        };
        if made.is_some() {
            self.constants[v.index()] = made;
        }
    }
}
