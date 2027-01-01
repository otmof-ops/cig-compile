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
//! a branch its question is answered. To put there what lies there is nothing
//! to do. Of the slots' words it is known over every way whether they are zero
//! ([`super::blank`]).
//!
//! **A place that is so many bytes on** from an address is said so in the
//! instruction that reads or writes there, and not made by a sum first
//! ([`Folding::by_its_base`]). And of two places that lie so and so far from one
//! address it is known that they are two.
//!
//! The function that comes out does what the one that went in does. A step
//! that nobody uses any more is still in it: whoever makes code of it leaves
//! that out ([`super::known`]).

use super::blank::Blank;
use super::late::late;
use super::parts::parted;
use super::places::by_index;
use super::ways::Ways;
use crate::ir::check::bytes;
use crate::ir::interpret::{of_two_ints, whether, with_a_constant};
use crate::ir::{
    Block, CheckedOp, End, FloatOp, Function, IntCC, IntImmOp, IntOp, Op, Slot, Step, Type, Value,
    Variable,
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
    /// The ways through it, for whoever changes what its blocks do and not where they lead.
    pub ways: Ways,
    /// How many writes went before a question.
    #[allow(dead_code)] // asked by a test
    pub early: usize,
    /// How many values that a block took are a variable's.
    #[allow(dead_code)] // asked by a test
    pub taken: usize,
    /// How many floats go through a register for words.
    #[allow(dead_code)] // asked by a test
    pub words: usize,
    /// How many copies of a variable went.
    #[allow(dead_code)] // asked by a test
    pub copies: usize,
    /// How many questions choose and are no jump.
    #[allow(dead_code)] // asked by a test
    pub chosen: usize,
    /// How many loops ask at the end of a turn.
    #[allow(dead_code)] // asked by a test
    pub turned: usize,
}

/// How many operations are remembered: what is asked again is asked soon.
const MANY: usize = 48;

/// Whether each of the machines reads or writes a word or a byte so many bytes on from a
/// register in one instruction.
fn is_near(on: i64) -> bool {
    (-256..4096).contains(&on)
}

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

struct Folding {
    /// Its steps up to the one in hand are as they will be.
    f: Function,
    zero: Option<Value>,
    /// Which words of the slots are zero, and which ones at the step in hand.
    slots: Blank,
    blank: Vec<u64>,
    /// What is known at the step in hand, and at the end of each block, for
    /// as many blocks as ask for it.
    seen: Seen,
    ends: Vec<Seen>,
    heirs: Vec<u32>,
    ways: Ways,
    /// For each value the step that makes it.
    from: Vec<u32>,
    constants: Vec<Option<Constant>>,
    /// The steps that change nothing.
    idle: Vec<bool>,
    /// Whether a block goes on elsewhere than it did.
    turned: bool,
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

/// `f` with what is known of it said in its place, its questions asked part by
/// part, and each value made where it is needed.
pub(super) fn folded(f: &Function) -> Folded {
    made(f, false)
}

/// The same for a machine that takes an index in an address ([`super::places`]).
pub(super) fn folded_by_index(f: &Function) -> Folded {
    made(f, true)
}

fn made(f: &Function, by_places: bool) -> Folded {
    let mut f = parted(f.clone());
    let words = f.sends_words();
    let zero = match f.slots() {
        [] => None,
        _ => Some(f.begin_with(Op::Int(Type::I64, 0), Type::I64)),
    };
    let (mut folded, mut idle, turned) = known(f, zero);
    folded.words = words;
    if by_places {
        by_index(&mut folded, &mut idle);
    }
    if turned {
        folded.ways = Ways::of(&folded.f);
    }
    late(folded, &idle)
}

/// The function with what is known said in it, the steps of it that put
/// somewhere what lies there, and whether a block goes on elsewhere than it
/// did. `zero` is a zero that is made before all else, where there are slots.
fn known(f: Function, zero: Option<Value>) -> (Folded, Vec<bool>, bool) {
    let mut from = vec![0; f.values()];
    for (at, (_, makes)) in f.steps().enumerate() {
        makes.for_each(|v| from[v as usize] = at as u32);
    }
    let ways = Ways::of(&f);
    let is_zero = |v: Value| {
        let op = f.step(from[v.index()] as usize);
        matches!(op, (Step::Op(Op::Int(_, 0)), _))
    };
    let mut this = Folding {
        zero,
        slots: Blank::of(&f, &ways, is_zero),
        blank: Vec::new(),
        seen: Seen::default(),
        ends: vec![Seen::default(); f.blocks()],
        heirs: vec![0; f.blocks()],
        ways,
        from,
        constants: vec![None; f.values()],
        idle: vec![false; f.len()],
        is: (0..f.values() as u32).map(crate::ir::value).collect(),
        turned: false,
        f,
    };
    for ways in &this.ways.into {
        if let [from] = ways[..] {
            this.heirs[from.index()] += 1;
        }
    }
    for n in 0..this.ways.order.len() {
        this.block(this.ways.order[n]);
    }
    for block in &this.ways.order[1..] {
        if let [from] = this.ways.into[block.index()][..] {
            this.f.take_nothing(*block, from);
        }
    }
    let folded = Folded {
        constants: this.constants,
        f: this.f,
        ways: this.ways,
        early: 0,
        words: 0,
        taken: 0,
        copies: 0,
        chosen: 0,
        turned: 0,
    };
    (folded, this.idle, this.turned)
}

impl Folding {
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
    fn enter(&mut self, block: Block) {
        self.blank = self.slots.at(block);
        self.seen = Seen::default();
        let [from] = self.ways.into[block.index()][..] else {
            return;
        };
        self.heirs[from.index()] -= 1;
        self.seen = match self.heirs[from.index()] {
            0 => std::mem::take(&mut self.ends[from.index()]),
            _ => self.ends[from.index()].clone(),
        };
        let f = &self.f;
        let end = f.steps_of(from).next_back().map(|at| f.step(at).0);
        // What the one way brings is what the block takes.
        if let Some(Step::End(End::Jump(_, with))) = end {
            for (param, v) in f.takes(block).iter().zip(with) {
                self.is[param.index()] = *v;
                self.constants[param.index()] = self.constants[v.index()];
            }
        }
        let Some(Step::End(End::Branch(c, then, other))) = end else {
            return;
        };
        let yes = match (*then == block, *other == block) {
            (true, false) => true,
            (false, true) => false,
            _ => return,
        };
        // A question is answered with 1 or 0. Of another int it is known that
        // it is not zero, and that is no number.
        let answers = &mut self.seen.answers;
        if !yes {
            answers.push((*c, 0));
        }
        let Step::Op(op) = f.step(self.from[c.index()] as usize).0 else {
            return;
        };
        match op {
            Op::IntCmp(..) | Op::FloatCmp(..) if yes => answers.push((*c, 1)),
            Op::IntCmpImm(how, x, n) => {
                if yes {
                    answers.push((*c, 1));
                }
                // What is the same as a number is that number.
                if matches!((how, yes), (IntCC::Equal, true) | (IntCC::NotEqual, false)) {
                    answers.push((*x, narrow(f.type_of(*x), *n)));
                }
            }
            _ => {}
        }
    }

    /// `op` reads or writes a place whose address is a sum with a constant: then it says how
    /// far that lies from what the sum began with. Mostly nobody else needs the sum, and it is
    /// left out.
    fn by_its_base(&self, op: &mut Op) {
        let (Op::Load(_, at, on) | Op::Load16(at, on) | Op::Load32(at, on) | Op::Store(_, at, on)) =
            op
        else {
            return;
        };
        loop {
            let (step, makes) = self.f.step(self.from[at.index()] as usize);
            // What a block takes is made by no step.
            if !makes.contains(&(at.index() as u32)) {
                return;
            }
            let Step::Op(Op::IntImmOp(IntImmOp::Add, x, n)) = step else {
                return;
            };
            let far = i64::from(*on).checked_add(*n);
            let Some(far) = far.filter(|far| is_near(*far)) else {
                return;
            };
            (*at, *on) = (*x, far as i32);
        }
    }

    fn float(&self, v: Value) -> Option<u64> {
        match self.constants[v.index()] {
            Some(Constant::Float(bits)) => Some(bits),
            _ => None,
        }
    }

    /// Twice a number is the number and itself. Two ints run over for the same ones, and a
    /// processor takes one cycle for the sum and three for the product. A float and itself is
    /// exactly twice the float, whichever it is: the infinities, both zeros and what isn't a
    /// number too. There it's three cycles or two for four.
    fn by_a_sum(&self, op: &mut Op) {
        let (x, y, is_two): (Value, Value, [Option<bool>; 2]) = match op {
            Op::Checked(CheckedOp::Mul, x, y) => {
                (*x, *y, [*x, *y].map(|v| self.int(v).map(|n| n == 2)))
            }
            Op::FloatOp(FloatOp::Mul, x, y) => {
                let two = 2.0_f64.to_bits();
                (*x, *y, [*x, *y].map(|v| self.float(v).map(|f| f == two)))
            }
            _ => return,
        };
        let once = match is_two {
            [None, Some(true)] => x,
            [Some(true), None] => y,
            _ => return,
        };
        *op = match op {
            Op::Checked(..) => Op::Checked(CheckedOp::Add, once, once),
            _ => Op::FloatOp(FloatOp::Add, once, once),
        };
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
                if self.slots.has(&self.blank, *slot, *on) {
                    return self.zero;
                }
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

    /// What `v` is the same word as: where a word was taken for a float and `v` is that float's
    /// bits again it's that word, and otherwise `v` itself.
    ///
    /// A variable is given that one. Who compares two numbers that lie in words takes them for
    /// floats, and where one of them stays what it was it would go back from there, for nothing:
    /// through both kinds of registers, and the next turn waits for it.
    fn word_of(&self, v: Value) -> Value {
        let bits_of = |v: Value| match self.f.step(self.from[v.index()] as usize) {
            (Step::Op(Op::Bits(_, x)), makes) if makes.contains(&(v.index() as u32)) => Some(*x),
            _ => None,
        };
        let word = bits_of(v).and_then(bits_of);
        let word = word.filter(|x| self.f.type_of(*x) == self.f.type_of(v));
        word.unwrap_or(v)
    }

    /// Whether the step puts somewhere what is known to lie there.
    fn is_there(&self, step: &Step) -> bool {
        let same = |a: Value, b: Value| {
            let (x, y) = (self.constants[a.index()], self.constants[b.index()]);
            a == b || (x.is_some() && x == y)
        };
        let seen = &self.seen;
        match step {
            Step::Write(var, v) => {
                let n = self.int(*v);
                let is = |y: Value| y == *v || n.is_some() && self.int(y) == n;
                seen.variables.iter().any(|(x, y)| x == var && is(*y))
            }
            Step::Op(Op::Store(v, at, on)) => {
                let ty = self.f.type_of(*v);
                let is = |e: &(Type, Value, i32, Value)| {
                    (e.0, e.1, e.2) == (ty, *at, *on) && same(e.3, *v)
                };
                seen.memory.iter().any(is)
            }
            Step::Op(Op::SlotStore(v, slot, on)) => {
                let is = |e: &(Slot, i32, Value)| (e.0, e.1) == (*slot, *on) && same(e.2, *v);
                let zero = self.int(*v) == Some(0) && self.slots.has(&self.blank, *slot, *on);
                zero || seen.slots.iter().any(is)
            }
            _ => false,
        }
    }

    /// What is no longer so behind a step, and what it put somewhere.
    fn writes(&mut self, step: &Step) {
        if let Step::Op(Op::SlotStore(v, slot, on)) = step {
            let zero = self.int(*v) == Some(0);
            self.slots.put(&mut self.blank, *slot, *on, zero);
        }
        let seen = &mut self.seen;
        match step {
            Step::Write(var, v) => {
                seen.variables.retain(|(x, _)| x != var);
                seen.variables.push((*var, *v));
            }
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

    fn block(&mut self, block: Block) {
        self.enter(block);
        for at in self.f.steps_of(block) {
            let makes = self.f.step(at).1;
            let mut step = self.f.take_step(at);
            // The older value where one is known to be the same.
            step.each_use_mut(|v| *v = self.is[v.index()]);
            match &mut step {
                Step::Op(op) => {
                    self.by_its_base(op);
                    self.by_a_sum(op);
                }
                Step::Write(_, v) => *v = self.word_of(*v),
                _ => {}
            }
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
                        self.turned = true;
                    } else if then == other {
                        step = Step::End(End::Jump(*then, Vec::new()));
                        self.turned = true;
                    }
                }
                Step::End(End::Table(n, default, to)) => {
                    if let Some(n) = self.int(*n) {
                        let to = to.get(n as u32 as usize).unwrap_or(default);
                        step = Step::End(End::Jump(*to, Vec::new()));
                        self.turned = true;
                    }
                }
                _ => {}
            }
            match self.is_there(&step) {
                true => self.idle[at] = true,
                false => self.writes(&step),
            }
            self.f.put_step(at, step);
        }
        if self.heirs[block.index()] > 0 {
            self.ends[block.index()] = std::mem::take(&mut self.seen);
        }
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
            Op::ToInt(x) => match self.constants[x.index()] {
                Some(Constant::Float(bits)) => own(f64::from_bits(bits) as i64),
                _ => None,
            },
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
                        CheckedOp::Take => (x.wrapping_sub(y), x < y),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::types::{F64, I64};
    use crate::ir::{random, Builder, FloatCC, Signature};

    /// A number times two is a sum, whichever of the two is which, and times three it is none.
    #[test]
    fn twice_a_number_is_a_sum() {
        let made = |by: i64, first: bool| {
            let mut b = Builder::new(Signature::new(&[I64], &[I64, I64]));
            let block = b.create_block();
            let x = b.take_params(block)[0];
            b.switch_to_block(block);
            let by = b.ins().iconst(I64, by);
            let (twice, over) = match first {
                true => b.ins().smul_overflow(x, by),
                false => b.ins().smul_overflow(by, x),
            };
            let over = b.ins().uextend(I64, over);
            b.ins().return_(&[twice, over]);
            let f = folded(&b.finish()).f;
            assert_eq!(f.check(), Ok(()));
            let checked = |at| match f.step(at).0 {
                Step::Op(Op::Checked(op, a, b)) => Some((*op, *a == x, *b == x)),
                _ => None,
            };
            (0..f.len()).find_map(checked)
        };
        for first in [true, false] {
            assert_eq!(made(2, first), Some((CheckedOp::Add, true, true)));
            assert_eq!(made(3, first), Some((CheckedOp::Mul, first, !first)));
            assert_eq!(made(-2, first), Some((CheckedOp::Mul, first, !first)));
        }
    }

    /// Twice a float as well, and what comes out has the very bits of the product.
    #[test]
    fn twice_a_float_is_a_sum() {
        let made = |by: f64, first: bool| {
            let mut b = Builder::new(Signature::new(&[F64], &[F64]));
            let block = b.create_block();
            let x = b.take_params(block)[0];
            b.switch_to_block(block);
            let by = b.ins().f64const(by);
            let twice = match first {
                true => b.ins().fmul(x, by),
                false => b.ins().fmul(by, x),
            };
            b.ins().return_(&[twice]);
            let f = folded(&b.finish()).f;
            assert_eq!(f.check(), Ok(()));
            let op = |at| match f.step(at).0 {
                Step::Op(Op::FloatOp(op, a, b)) => Some((*op, *a == x, *b == x)),
                _ => None,
            };
            (0..f.len()).find_map(op)
        };
        for first in [true, false] {
            assert_eq!(made(2.0, first), Some((FloatOp::Add, true, true)));
            for by in [-2.0, 0.5, 4.0, 2.000_000_000_000_000_4] {
                assert_eq!(made(by, first), Some((FloatOp::Mul, first, !first)), "{by}");
            }
        }
        let ends = [0.0, f64::MIN_POSITIVE, 5e-324, 1.7, f64::MAX, f64::INFINITY];
        let odd = [f64::NAN, f64::from_bits(0x7ff8_0000_0000_beef)];
        for x in ends.into_iter().chain(odd).flat_map(|x| [x, -x]) {
            let (x, two) = std::hint::black_box((x, 2.0));
            assert_eq!((x + x).to_bits(), (x * two).to_bits(), "{x}");
        }
    }

    /// A number that lies in two words, its kind and its bits, is compared as a float. Where it
    /// stays what it was nobody writes it: its bits went through a float and back, and its kind is
    /// what the question in front of it told. Other bits are written, and so is another kind.
    #[test]
    fn what_stays_is_not_written() {
        type Back = fn(&mut Builder, [Value; 2]) -> Value;
        let written = |is: i64, back: Back| {
            let mut b = Builder::new(Signature::new(&[I64; 3], &[I64]));
            let [first, turn, floats, out] = [(); 4].map(|()| b.create_block());
            let params = b.take_params(first);
            b.switch_to_block(first);
            let [kind, bits] = [(); 2].map(|()| b.declare_var(I64));
            b.def_var(kind, params[0]);
            b.def_var(bits, params[1]);
            b.ins().jump(turn, &[]);
            b.switch_to_block(turn);
            let (k, word) = (b.use_var(kind), b.use_var(bits));
            let c = b.ins().icmp_imm_s(IntCC::Equal, k, 3);
            b.ins().brif(c, floats, out);
            b.switch_to_block(floats);
            let two = [word, params[2]].map(|v| b.ins().bitcast(F64, v));
            let c = b.ins().fcmp(FloatCC::LessThan, two[0], two[1]);
            let stays = b.create_block();
            b.ins().brif(c, out, stays);
            b.switch_to_block(stays);
            let is = b.ins().iconst(I64, is);
            b.def_var(kind, is);
            let v = back(&mut b, two);
            b.def_var(bits, v);
            b.ins().jump(turn, &[]);
            b.switch_to_block(out);
            let word = b.use_var(bits);
            b.ins().return_(&[word]);
            let (folded, idle, _) = known(b.finish(), None);
            let f = &folded.f;
            let writes = |var: Variable| {
                let mut all = f.steps_of(stays).filter(|at| !idle[*at]);
                all.any(|at| matches!(f.step(at).0, Step::Write(x, _) if *x == var))
            };
            (writes(kind), writes(bits))
        };
        // And a variable that gets a word by way of a float gets the word.
        let mut b = Builder::new(Signature::new(&[I64], &[I64]));
        let [first, out] = [(); 2].map(|()| b.create_block());
        let param = b.take_params(first)[0];
        b.switch_to_block(first);
        let var = b.declare_var(I64);
        let float = b.ins().bitcast(F64, param);
        let word = b.ins().bitcast(I64, float);
        b.def_var(var, word);
        b.ins().jump(out, &[]);
        b.switch_to_block(out);
        let word = b.use_var(var);
        b.ins().return_(&[word]);
        let f = known(b.finish(), None).0.f;
        let gets = f.steps().find_map(|(step, _)| match step {
            Step::Write(_, v) => Some(*v),
            _ => None,
        });
        assert_eq!(gets, Some(param));
        let same: Back = |b, two| b.ins().bitcast(I64, two[0]);
        assert_eq!(written(3, same), (false, false));
        assert_eq!(written(2, same), (true, false));
        let others: [Back; 3] = [
            |b, two| b.ins().bitcast(I64, two[1]),
            |b, two| {
                let less = b.ins().fneg(two[0]);
                b.ins().bitcast(I64, less)
            },
            |b, two| b.ins().fcvt_to_sint(two[0]),
        ];
        for (n, other) in others.into_iter().enumerate() {
            assert_eq!(written(3, other), (false, true), "{n}");
        }
    }

    /// A place is said by the address that its sums began with. So a store to one word of a
    /// block leaves what is known of another, and nobody makes the sums.
    #[test]
    fn a_place_is_said_by_what_its_sum_began_with() {
        let made = |first: i64, second: i64| {
            let mut b = Builder::new(Signature::new(&[I64], &[I64]));
            let block = b.create_block();
            let at = b.take_params(block)[0];
            b.switch_to_block(block);
            let values = b.ins().iadd_imm_s(at, first);
            let field = b.ins().iadd_imm_s(values, second);
            let x = b.ins().load(I64, field, 8);
            b.ins().store(x, values, 8);
            // It is what was read there before: the store went to another word.
            let y = b.ins().load(I64, field, 8);
            let z = b.ins().iadd(x, y);
            b.ins().return_(&[z]);
            let f = folded(&b.finish()).f;
            assert_eq!(f.check(), Ok(()));
            let ops = (0..f.len()).filter_map(|at| match f.step(at).0 {
                Step::Op(op) => Some(op.clone()),
                _ => None,
            });
            (at, ops.collect::<Vec<Op>>())
        };
        let (at, ops) = made(48, 32);
        let places: Vec<(Value, i32)> = ops.iter().filter_map(place).collect();
        assert_eq!(places, [(at, 88), (at, 56)], "{ops:?}");
        let sums = |ops: &[Op]| {
            let is = |op: &&Op| matches!(op, Op::IntImmOp(..));
            ops.iter().filter(is).count()
        };
        assert_eq!(sums(&ops), 0, "{ops:?}");
        // One that lies further away than an instruction says is made as before.
        let (_, ops) = made(48, 1 << 20);
        assert_eq!(sums(&ops), 2, "{ops:?}");

        fn place(op: &Op) -> Option<(Value, i32)> {
            match op {
                Op::Load(_, at, on) | Op::Store(_, at, on) => Some((*at, *on)),
                _ => None,
            }
        }
    }

    /// The random functions that hold these passes to the interpreter have
    /// what each of them looks for.
    #[test]
    fn random_functions_have_something_for_each_pass() {
        let (mut early, mut copies, mut turned, mut parts) = (0, 0, 0, 0);
        let (mut chosen, mut words) = (0, 0);
        let (mut before, mut after) = (0, 0);
        let (mut taken, mut takes) = (0, 0);
        let (mut slots, mut left) = (0, 0);
        let stores = |f: &Function| {
            let is = |at: &usize| matches!(f.step(*at).0, Step::Op(Op::SlotStore(..)));
            (0..f.len()).filter(is).count()
        };
        for f in (0..400).flat_map(random::unit) {
            let folded = folded(&f);
            early += folded.early;
            copies += folded.copies;
            turned += folded.turned;
            chosen += folded.chosen;
            words += folded.words;
            taken += folded.taken;
            // But for the first block's, nothing is taken behind them.
            let first = folded.f.filled().next();
            let still = folded.f.filled().filter(|block| Some(*block) != first);
            takes += still
                .map(|block| folded.f.takes(block).len())
                .sum::<usize>();
            parts += parted(f.clone()).blocks() - f.blocks();
            before += f.len();
            after += folded.f.len();
            slots += stores(&f);
            left += stores(&folded.f);
        }
        println!("{early} writes early, {copies} copies less, {parts} parts more");
        println!("{before} steps are {after}, {turned} loops ask at their end");
        println!("{chosen} questions choose, {words} floats go as words");
        println!("{slots} stores to slots are {left}");
        println!("{taken} values that a block took are variables, {takes} are not");
        assert!(taken > 200, "{taken}");
        assert_eq!(takes, 0);
        assert!(4 * left < 3 * slots, "{left} of {slots}");
        assert!(early > 120, "{early}");
        assert!(copies > 100, "{copies}");
        assert!(turned > 40, "{turned}");
        assert!(chosen > 15, "{chosen}");
        assert!(words > 100, "{words}");
        assert!(parts > 400, "{parts}");
        assert!(after < before);
    }
}
