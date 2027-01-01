// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The IR between what knows cig and what makes machine code
//! (decision 0011).
//!
//! An emitter ([`crate::body`] for a function on the VM's own frame,
//! [`crate::lower`] for a typed entry) decides what the machine is to do.
//! It says so through a [`Builder`]. A back end ([`crate::backend`]) turns
//! the [`Function`] that comes out into machine code, and decides nothing
//! about cig.
//!
//! **What a function is made of.**
//!
//! - **Values**: each is made once, by one step, and is used where that
//!   step's block is on every way there.
//! - **Variables**: written as often as an emitter likes, and read as what
//!   was written last on the way that was taken. A variable that may be read
//!   before it was written holds zero there.
//! - **Blocks**: filled one at a time, each from its first step to its end
//!   ([`End`]), which says where the machine goes on. A block may take
//!   values from the ends that name it. One that is hardly ever run is
//!   marked cold ([`Builder::set_cold_block`]), and lies away from the rest.
//! - **Slots**: words in the machine's own frame, a row of them each.
//!
//! **Types.** An `i8` is what a comparison gives: 0 or 1. An address is an
//! `i64`: both machines this is for have 64-bit ones.
//!
//! **What an operation means** is said at each, and nowhere else. None has a
//! result that is not said: an int wraps around where it does not say
//! otherwise, a float is what IEEE 754 rounds to the nearest even. (Which
//! NaN a NaN is, it does not say, and neither is it said here.) The two
//! divisions of ints stop the machine where their result is not said, and
//! an emitter tests for that before it divides.
//!
//! **What it is an operation on** is as narrow as what cig needs, because
//! each back end has to have all of it. Ints are reckoned with as `i64`: a
//! narrower one is put together bit by bit, moved on by a constant,
//! compared, chosen, moved to and from memory, and made wider or narrower.
//! A place in memory is there, and an address that its type's size divides:
//! the runtime gives no other. [`Function::check`] holds a function to that,
//! and a debug build does so before it compiles one.

pub(crate) mod check;
mod dense;
#[cfg(all(
    test,
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub(crate) mod held;
pub mod interpret;
pub mod random;
mod system;

use std::ops::Range;

/// What a value or a variable holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Type {
    /// A truth value, or a byte of memory.
    I8,
    /// Half a word: an argument or a result of the runtime's functions.
    I32,
    /// A word: an int, a float's bits, an address.
    I64,
    /// A float.
    F64,
}

/// The types by the names an emitter writes.
pub mod types {
    pub use super::Type::{F64, I32, I64, I8};
}

/// The type of an address.
pub const ADDRESS: Type = Type::I64;

macro_rules! numbered {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        pub struct $name(u32);

        impl $name {
            /// Its place among the function's own.
            pub fn index(self) -> usize {
                self.0 as usize
            }
        }
    )*};
}

numbered! {
    /// A value of a function.
    Value,
    /// A variable of a function.
    Variable,
    /// A block of a function.
    Block,
    /// A place in the machine's own frame.
    Slot,
    /// A signature a function calls by.
    Sig,
    /// A function that a function calls by its name.
    Func,
}

/// What a call gives and takes.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Signature {
    /// The arguments' types.
    pub params: Vec<Type>,
    /// The results' types: two at most, but of a body.
    pub returns: Vec<Type>,
    /// The function called leaves every machine register as it was, and
    /// returns nothing.
    pub keeps_registers: bool,
    /// The function called is a body, and so is whoever calls it
    /// ([`Signature::of_a_body`]). Any other call is by the system's convention.
    pub is_a_body: bool,
    /// By how much each of the words that bodies have in common is more, while a body is called
    /// by this signature, than what the call is given: its registers lie further on than the
    /// caller's, and so does its record. Behind the call it's as much less again. So the call
    /// gives back of these two what it was given. Zero for a body itself.
    pub further: [i32; COMMON],
}

/// How many words all bodies have in common ([`Signature::of_a_body`]), and which of them is which.
pub const COMMON: usize = 4;
/// The context.
pub const COMMON_CONTEXT: usize = 0;
/// Where the function's registers are.
pub const COMMON_FRAME: usize = 1;
/// The steps that are left.
pub const COMMON_STEPS: usize = 2;
/// The call's record.
pub const COMMON_RECORD: usize = 3;

/// Where the steps are in the context ([`cig_native::Context::steps_left`]).
pub(crate) const CONTEXT_STEPS: i32 = cig_native::layout::CONTEXT_STEPS_LEFT as i32;

impl Signature {
    /// A function by the system's convention.
    pub fn new(params: &[Type], returns: &[Type]) -> Signature {
        Signature {
            params: params.to_vec(),
            returns: returns.to_vec(),
            keeps_registers: false,
            is_a_body: false,
            further: [0; COMMON],
        }
    }

    /// A body, which is given so many `words` of its own, and gives back two.
    ///
    /// **Four words are common to all bodies.** Each has them for as long as it runs, and they
    /// come first of all it is given: the context, where the function's registers are, how many
    /// steps are left, and the call's record. They come back behind the two words of the result,
    /// the steps as they are then, and the other three as they were given. A function says which
    /// of its variables have them ([`Builder::have_in_common`]), and from then on each return
    /// gives them back.
    ///
    /// So a back end may have a register for each in every body, which nobody saves, and nothing
    /// is moved where one body calls another (`flint::emit`). One that calls bodies as it calls
    /// anything else gives back the two words alone. Whoever calls then knows the other three,
    /// and finds the steps in the context, where [`Op::HandBack`] has put them.
    pub fn of_a_body(words: usize) -> Signature {
        const WORD: Type = Type::I64;
        let common = [ADDRESS, ADDRESS, WORD, ADDRESS];
        Signature {
            is_a_body: true,
            ..Signature::new(
                &[&common[..], &vec![WORD; words]].concat(),
                &[&[WORD, WORD], &common[..]].concat(),
            )
        }
    }

    /// The same body as this one, called so much [further](Signature::further) on.
    pub fn called_further_on(self, further: [i32; COMMON]) -> Signature {
        debug_assert!(self.is_a_body);
        Signature { further, ..self }
    }

    /// A function that leaves every machine register as it was.
    pub fn that_keeps_registers(params: &[Type]) -> Signature {
        Signature {
            keeps_registers: true,
            ..Signature::new(params, &[])
        }
    }
}

/// Which function a call by name goes to: one that lies in the same code.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Callee {
    /// The function of the same unit with this number, which its emitter
    /// gave it.
    Unit(u32),
    /// The body's own keeper ([`crate::keeper`]).
    Keeper,
    /// The body's own finder ([`crate::finder`]).
    Finder,
    /// The body's own auditor ([`crate::auditor`]).
    Auditor,
}

/// How two ints are compared.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(missing_docs)]
pub enum IntCC {
    Equal,
    NotEqual,
    SignedLessThan,
    SignedLessThanOrEqual,
    SignedGreaterThan,
    SignedGreaterThanOrEqual,
    UnsignedLessThan,
    UnsignedLessThanOrEqual,
    UnsignedGreaterThan,
    UnsignedGreaterThanOrEqual,
}

/// How two floats are compared. A NaN is not equal to anything, itself
/// included, and neither less nor greater: only `NotEqual` and `Unordered`
/// hold of one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(missing_docs)]
pub enum FloatCC {
    Equal,
    NotEqual,
    LessThan,
    LessThanOrEqual,
    GreaterThan,
    GreaterThanOrEqual,
    /// One of the two is a NaN.
    Unordered,
}

/// An operation on two ints of one type, whose result is one more. `And` and
/// `Or` are of any int, the others of `i64`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IntOp {
    /// The sum, wrapped around.
    Add,
    /// The difference, wrapped around.
    Sub,
    /// The bits both have.
    And,
    /// The bits either has.
    Or,
    /// The quotient, towards zero. The machine stops where the divisor is
    /// zero, and for the least int by -1.
    Div,
    /// The remainder, with the dividend's sign. It stops the machine where
    /// `Div` does, which one machine's division makes both of.
    Rem,
}

/// An operation on an int and a constant of its type. `Mul` and `ShiftDown`
/// are of `i64`, the others of any int.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IntImmOp {
    /// The sum, wrapped around.
    Add,
    /// The product, wrapped around.
    Mul,
    /// The bits either has.
    Or,
    /// The bits one of the two has.
    Xor,
    /// The int's bits moved down by the constant, 0 to 63, zeros behind them.
    ShiftDown,
}

/// An operation on two `i64` that says whether its result is one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(missing_docs)]
pub enum CheckedOp {
    Add,
    Sub,
    Mul,
    /// The difference, whether it's an `i64` or not, and whether the first is less than the
    /// second: so many are taken away, if there are so many.
    Take,
}

/// An operation on two floats.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(missing_docs)]
pub enum FloatOp {
    Add,
    Sub,
    Mul,
    Div,
}

/// Where the floats end that have an `i64` ([`Op::ToInt`]): there is one between
/// this and as much below zero, and at neither of the two.
pub const TWO_TO_63: f64 = 9_223_372_036_854_775_808.0;

/// An operation: what it takes, and what it gives.
#[derive(Clone, PartialEq, Debug)]
pub enum Op {
    /// A constant: the low bits of the number, as many as the type has.
    Int(Type, i64),
    /// A float, by its bits.
    Float(u64),
    /// Of two ints of one type, one of that type.
    IntOp(IntOp, Value, Value),
    /// Of an int and a constant.
    IntImmOp(IntImmOp, Value, i64),
    /// Zero less the `i64`, wrapped around.
    IntNeg(Value),
    /// Of two `i64`: the result, wrapped around, and an `i8` that is 1 where
    /// that is not the result.
    Checked(CheckedOp, Value, Value),
    /// Of two floats.
    FloatOp(FloatOp, Value, Value),
    /// The float with its sign turned round, a NaN's too.
    FloatNeg(Value),
    /// The square root. Of a number below zero, a NaN.
    Sqrt(Value),
    /// Whether it holds of two ints of one type: an `i8`.
    IntCmp(IntCC, Value, Value),
    /// Whether it holds of an int and a constant of its type: an `i8`.
    IntCmpImm(IntCC, Value, i64),
    /// Whether it holds of two floats: an `i8`.
    FloatCmp(FloatCC, Value, Value),
    /// The `i64` as the float nearest to it.
    ToFloat(Value),
    /// The float without what is behind its point, as an `i64`: of one that lies
    /// between -2^63 and 2^63. Whoever asks for it has looked: of any other,
    /// and of a NaN, each machine has an answer of its own.
    ToInt(Value),
    /// The same 64 bits as a value of the other type of that size.
    Bits(Type, Value),
    /// The int in a wider type, with zeros above it.
    Widen(Type, Value),
    /// The low bits of the int.
    Narrow(Type, Value),
    /// The first value where the int is not zero, or else the second.
    Select(Value, Value, Value),
    /// What lies at an address and so many bytes on.
    Load(Type, Value, i32),
    /// Two bytes there, in an `i64` with zeros above them.
    Load16(Value, i32),
    /// Four bytes there, in an `i64` with zeros above them.
    Load32(Value, i32),
    /// What lies at an address, eight times an `i64` and so many bytes on. Only x86-64's back
    /// end says so, of what was a sum before (`flint::places`).
    LoadBy(Type, Value, Value, i32),
    /// The first value is put at the address that is the second, and so many
    /// bytes on.
    Store(Value, Value, i32),
    /// The word at an address and so many bytes on gets a constant added to it, wrapped around.
    /// This and the next are said by x86-64's back end alone, of what was a read, a sum and a
    /// store (`flint::counts`).
    AddTo(Value, i32, i64),
    /// The same, and whether it holds of what lies there then and zero: an `i8`. Only of
    /// whether they are equal, or not.
    AddToCmp(IntCC, Value, i32, i64),
    /// The steps that are left are put into the context, for whoever called this body: the first
    /// value to the address that is the second. A back end that has a register for them leaves it
    /// out ([`Signature::of_a_body`]).
    HandBack(Value, Value),
    /// The word of a slot that starts so many bytes on.
    SlotLoad(Slot, i32),
    /// The `i64` is put there.
    SlotStore(Value, Slot, i32),
    /// A function of the same code.
    Call(Func, Vec<Value>),
    /// The function at an address.
    CallAt(Sig, Value, Vec<Value>),
}

/// How a block ends.
#[derive(Clone, PartialEq, Debug)]
pub enum End {
    /// On in a block, with what it takes.
    Jump(Block, Vec<Value>),
    /// On in the first block where the int is not zero, and in the second
    /// where it is.
    Branch(Value, Block, Block),
    /// On in the block the `i32` counts to, or in the first one where there
    /// are not so many.
    Table(Value, Block, Vec<Block>),
    /// Back to the caller.
    Return(Vec<Value>),
}

/// What a function does, one after another, as its emitter said it.
#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    /// The function's parameters are this block's.
    Params(Block),
    /// This block takes one value more.
    Param(Block, Type),
    /// What follows fills this block.
    To(Block),
    /// The value of a variable here.
    Read(Variable),
    /// The variable holds the value from here on.
    Write(Variable, Value),
    /// An operation.
    Op(Op),
    /// The block's end.
    End(End),
}

impl End {
    /// The blocks it may go on in, one after another.
    pub fn each_way(&self, mut way: impl FnMut(Block)) {
        match self {
            End::Jump(to, _) => way(*to),
            End::Branch(_, then, other) => {
                way(*then);
                way(*other);
            }
            End::Table(_, default, to) => {
                way(*default);
                to.iter().copied().for_each(way);
            }
            End::Return(_) => {}
        }
    }
}

/// What [`Step::each_use`] does, for a step that is looked at and for one that
/// is changed.
macro_rules! each_use {
    ($step:expr, $used:expr, $iter:ident) => {{
        let mut used = $used;
        match $step {
            Step::Params(_) | Step::Param(..) | Step::To(_) | Step::Read(_) => {}
            Step::Write(_, v) => used(v),
            Step::End(end) => match end {
                End::Jump(_, with) | End::Return(with) => with.$iter().for_each(used),
                End::Branch(v, ..) | End::Table(v, ..) => used(v),
            },
            Step::Op(op) => match op {
                Op::Int(..) | Op::Float(_) | Op::SlotLoad(..) => {}
                Op::IntImmOp(_, x, _)
                | Op::IntNeg(x)
                | Op::FloatNeg(x)
                | Op::Sqrt(x)
                | Op::IntCmpImm(_, x, _)
                | Op::ToFloat(x)
                | Op::ToInt(x)
                | Op::Bits(_, x)
                | Op::Widen(_, x)
                | Op::Narrow(_, x)
                | Op::Load(_, x, _)
                | Op::Load16(x, _)
                | Op::Load32(x, _)
                | Op::AddTo(x, ..)
                | Op::AddToCmp(_, x, ..)
                | Op::SlotStore(x, ..) => used(x),
                Op::IntOp(_, x, y)
                | Op::Checked(_, x, y)
                | Op::FloatOp(_, x, y)
                | Op::IntCmp(_, x, y)
                | Op::FloatCmp(_, x, y)
                | Op::Store(x, y, _)
                | Op::HandBack(x, y)
                | Op::LoadBy(_, x, y, _) => {
                    used(x);
                    used(y);
                }
                Op::Select(c, x, y) => {
                    used(c);
                    used(x);
                    used(y);
                }
                Op::Call(_, with) => with.$iter().for_each(used),
                Op::CallAt(_, at, with) => {
                    used(at);
                    with.$iter().for_each(used);
                }
            },
        }
    }};
}

impl Step {
    /// The values it uses, one after another, one as often as it is used.
    pub fn each_use(&self, mut used: impl FnMut(Value)) {
        each_use!(self, |v: &Value| used(*v), iter);
    }

    /// The same, to put another one in a value's place.
    pub(crate) fn each_use_mut(&mut self, mut used: impl FnMut(&mut Value)) {
        each_use!(self, |v: &mut Value| used(v), iter_mut);
    }

    /// Whether it does nothing but make its values, so that it need not be
    /// done where nobody uses them.
    pub fn only_makes(&self) -> bool {
        match self {
            Step::Read(_) => true,
            Step::Op(op) => !matches!(
                op,
                Op::Store(..)
                    | Op::AddTo(..)
                    | Op::AddToCmp(..)
                    | Op::SlotStore(..)
                    | Op::HandBack(..)
                    | Op::Call(..)
                    | Op::CallAt(..)
            ),
            _ => false,
        }
    }
}

/// A function in the IR: what a [`Builder`] made.
#[derive(Clone, Debug, Default)]
pub struct Function {
    /// What it takes and gives.
    pub signature: Signature,
    values: Vec<Type>,
    variables: Vec<Type>,
    blocks: Vec<Filled>,
    slots: Vec<u32>,
    signatures: Vec<Signature>,
    callees: Vec<(Callee, Sig)>,
    steps: Vec<Said>,
    /// Of a body, the variables that have what all bodies have in common.
    common: Option<[Variable; COMMON]>,
}

/// A step, and the numbers of the values it makes.
pub(crate) type Said = (Step, Range<u32>);

/// What is known of a block beside its steps.
#[derive(Clone, Debug, Default)]
struct Filled {
    cold: bool,
    /// It runs when somebody has come there, and lies behind the other code all the same.
    apart: bool,
    params: Vec<Value>,
    /// Its steps, without the one that begins it and with its end.
    steps: Range<usize>,
}

impl Function {
    /// Every step, in the order they were said, with the values each makes.
    pub fn steps(&self) -> impl Iterator<Item = (&Step, Range<u32>)> {
        self.steps.iter().map(|(step, makes)| (step, makes.clone()))
    }

    /// The type of a value.
    pub fn type_of(&self, v: Value) -> Type {
        self.values[v.index()]
    }

    /// The variables' types.
    pub fn variables(&self) -> &[Type] {
        &self.variables
    }

    /// The variables that have what all bodies have in common ([`Signature::of_a_body`]), in a body.
    pub fn common(&self) -> Option<[Variable; COMMON]> {
        self.common
    }

    /// By which signature the step calls something, if it does.
    pub fn calls_by(&self, step: &Step) -> Option<&Signature> {
        let sig = match step {
            Step::Op(Op::CallAt(sig, ..)) => *sig,
            Step::Op(Op::Call(func, _)) => self.callees[func.index()].1,
            _ => return None,
        };
        Some(&self.signatures[sig.index()])
    }

    /// How many blocks it has.
    pub fn blocks(&self) -> usize {
        self.blocks.len()
    }

    /// The blocks in the order they were filled. The function is entered at
    /// the first.
    pub fn filled(&self) -> impl Iterator<Item = Block> + '_ {
        self.steps.iter().filter_map(|(step, _)| match step {
            Step::To(block) => Some(*block),
            _ => None,
        })
    }

    /// The values a block takes from the ends that name it.
    pub fn takes(&self, block: Block) -> &[Value] {
        &self.blocks[block.index()].params
    }

    /// The steps of a block, its end last, by their number.
    pub fn steps_of(&self, block: Block) -> Range<usize> {
        self.blocks[block.index()].steps.clone()
    }

    /// The blocks a block may go on in, one after another.
    pub fn each_way(&self, block: Block, way: impl FnMut(Block)) {
        if let Some(Step::End(end)) = self.steps_of(block).next_back().map(|at| self.step(at).0) {
            end.each_way(way);
        }
    }

    /// The step with a number, and the values it makes.
    pub fn step(&self, number: usize) -> (&Step, Range<u32>) {
        let (step, makes) = &self.steps[number];
        (step, makes.clone())
    }

    /// A block takes nothing any more from the one that goes on in it, which
    /// is the only one.
    pub(crate) fn take_nothing(&mut self, block: Block, from: Block) {
        self.blocks[block.index()].params.clear();
        let last = self.steps_of(from).next_back();
        if let Some((Step::End(End::Jump(_, with)), _)) = last.map(|at| &mut self.steps[at]) {
            with.clear();
        }
    }

    /// One variable more.
    pub(crate) fn add_variable(&mut self, ty: Type) -> Variable {
        self.variables.push(ty);
        Variable(self.variables.len() as u32 - 1)
    }

    /// These blocks take nothing any more: what each took is made by a step
    /// of its own from here on. The steps are numbered anew by this, so the
    /// blocks are filled anew behind it ([`Function::fill_anew`]).
    pub(crate) fn take_by_variables(&mut self, blocks: &[Block]) {
        for block in blocks {
            self.blocks[block.index()].params.clear();
        }
        self.steps
            .retain(|(step, _)| !matches!(step, Step::Param(block, _) if blocks.contains(block)));
    }

    /// The same, to put it somewhere else.
    pub(crate) fn said(&self, number: usize) -> Said {
        self.steps[number].clone()
    }

    /// Another step in the place of the one with that number, which makes the
    /// same values.
    pub(crate) fn put_step(&mut self, number: usize, step: Step) {
        self.steps[number].0 = step;
    }

    /// The step with a number, to change what it uses.
    pub(crate) fn step_mut(&mut self, number: usize) -> &mut Step {
        &mut self.steps[number].0
    }

    /// The step with that number is taken in hand. Whoever does so puts one there again.
    pub(crate) fn take_step(&mut self, number: usize) -> Step {
        std::mem::replace(&mut self.steps[number].0, Step::To(Block(0)))
    }

    /// The steps with the numbers in `gone` go, and those of `more` are put in, each in front of
    /// the one whose number it has. A block may be among them, with its steps behind it. The
    /// steps are numbered anew by this.
    pub(crate) fn edit(&mut self, mut gone: Vec<usize>, mut more: Vec<(usize, Said)>) {
        gone.sort_unstable();
        gone.dedup();
        more.sort_by_key(|(at, _)| *at);
        let room = self.steps.len() + more.len() - gone.len();
        let old = std::mem::replace(&mut self.steps, Vec::with_capacity(room));
        let (mut old, mut at) = (old.into_iter(), 0);
        let (mut gone, mut more) = (gone.into_iter().peekable(), more.into_iter().peekable());
        // From one change to the next all go over as they are.
        loop {
            let next = match (more.peek(), gone.peek()) {
                (Some((to, _)), Some(out)) => *to.min(out),
                (Some((to, _)), None) => *to,
                (None, Some(out)) => *out,
                (None, None) => break,
            };
            self.steps.extend(old.by_ref().take(next - at));
            at = next;
            while let Some((_, said)) = more.next_if(|(to, _)| *to == at) {
                self.steps.push(said);
            }
            if gone.next_if_eq(&at).is_some() {
                old.next();
                at += 1;
            }
        }
        self.steps.extend(old);
        self.blocks.iter_mut().for_each(|block| block.steps = 0..0);
        let mut filling = None;
        for (at, (step, _)) in self.steps.iter().enumerate() {
            match step {
                Step::To(block) => filling = Some((block.index(), at + 1)),
                Step::End(_) => {
                    if let Some((block, from)) = filling.take() {
                        self.blocks[block].steps = from..at + 1;
                    }
                }
                _ => {}
            }
        }
    }

    /// One block more, which nothing fills yet.
    pub(crate) fn add_block(&mut self, cold: bool) -> Block {
        self.blocks.push(Filled {
            cold,
            ..Filled::default()
        });
        Block(self.blocks.len() as u32 - 1)
    }

    /// One value more, for a step that is put in somewhere.
    pub(crate) fn add_value(&mut self, ty: Type) -> Value {
        self.values.push(ty);
        Value(self.values.len() as u32 - 1)
    }

    /// The function begins with this operation, which makes a value of that
    /// type.
    pub(crate) fn begin_with(&mut self, op: Op, ty: Type) -> Value {
        let v = self.add_value(ty);
        let first = self.filled().next().expect("a block is filled");
        let at = self.steps_of(first).start;
        self.steps.insert(at, (Step::Op(op), v.0..v.0 + 1));
        for (n, block) in self.blocks.iter_mut().enumerate() {
            let its = n == first.index();
            block.steps.start += usize::from(!its && block.steps.start >= at);
            block.steps.end += usize::from(its || block.steps.end > at);
        }
        v
    }

    /// A float that is read only to be put somewhere else is a word on the way, and goes through a
    /// register for those. How many there are.
    ///
    /// Whoever reads what was written a moment before has it from the processor and not from memory.
    /// Out of a float's register and into another one that takes some cycles more: where the items
    /// of a list change places from one end to the other, eight for each and not three.
    pub(crate) fn sends_words(&mut self) -> usize {
        let mut goes = vec![false; self.values.len()];
        for (step, makes) in &self.steps {
            if matches!(step, Step::Op(Op::Load(Type::F64, ..))) {
                goes[makes.start as usize] = true;
            }
        }
        for (step, _) in &self.steps {
            match step {
                // (What is an address is no float.)
                Step::Op(Op::Store(..) | Op::Bits(..)) => {}
                step => step.each_use(|v| goes[v.index()] = false),
            }
        }
        // Its bits are itself then.
        let mut bits: Vec<Option<Value>> = vec![None; self.values.len()];
        let mut words = 0;
        for (step, makes) in &mut self.steps {
            let makes = makes.start as usize;
            match step {
                Step::Op(Op::Load(ty, ..)) if goes[makes] => {
                    *ty = Type::I64;
                    self.values[makes] = Type::I64;
                    words += 1;
                }
                Step::Op(Op::Bits(_, v)) if goes[v.index()] => {
                    bits[makes] = Some(*v);
                    *step = Step::Op(Op::Int(Type::I64, 0));
                }
                _ => {}
            }
        }
        if words > 0 {
            for (step, _) in &mut self.steps {
                step.each_use_mut(|v| *v = bits[v.index()].unwrap_or(*v));
            }
        }
        words
    }

    /// Fill the blocks anew: these ones, in the order they lie in, each with
    /// its steps and its end. The others are filled no more, and no way may
    /// lead to one. What a block takes stays as it is.
    pub(crate) fn fill_anew(&mut self, blocks: Vec<(Block, Vec<Said>)>) {
        let takes = |(step, _): &Said| matches!(step, Step::Params(_) | Step::Param(..));
        self.steps.retain(takes);
        let room = blocks.iter().map(|(_, steps)| steps.len() + 1).sum();
        self.steps.reserve_exact(room);
        self.blocks.iter_mut().for_each(|block| block.steps = 0..0);
        for (block, steps) in blocks {
            self.steps.push((Step::To(block), 0..0));
            let from = self.steps.len();
            self.steps.extend(steps);
            self.blocks[block.index()].steps = from..self.steps.len();
        }
    }

    /// How many values it makes.
    pub fn values(&self) -> usize {
        self.values.len()
    }

    /// How many steps it has.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Whether a block is hardly ever run.
    pub fn is_cold(&self, block: Block) -> bool {
        self.blocks[block.index()].cold
    }

    /// The block is hardly ever run from here on.
    pub(crate) fn make_cold(&mut self, block: Block) {
        self.blocks[block.index()].cold = true;
    }

    /// Whether a block lies behind the other code that runs.
    pub fn is_apart(&self, block: Block) -> bool {
        self.blocks[block.index()].apart
    }

    pub(crate) fn set_apart(&mut self, block: Block) {
        self.blocks[block.index()].apart = true;
    }

    /// A block that only cold ones lead to is hardly ever run either, but one that was laid
    /// apart: that runs once somebody is there.
    fn spread_the_cold(&mut self) {
        let mut warm = vec![false; self.blocks.len()];
        let mut open: Vec<Block> = self.filled().take(1).collect();
        open.extend(self.filled().filter(|block| self.is_apart(*block)));
        while let Some(block) = open.pop() {
            if warm[block.index()] || self.is_cold(block) {
                continue;
            }
            warm[block.index()] = true;
            self.each_way(block, |to| open.push(to));
        }
        for (block, warm) in self.blocks.iter_mut().zip(warm) {
            block.cold |= !warm;
        }
    }

    /// The slots' lengths in bytes, each a number of words. A slot lies on an
    /// address that eight divides.
    pub fn slots(&self) -> &[u32] {
        &self.slots
    }

    /// The signatures it calls by.
    pub fn signatures(&self) -> &[Signature] {
        &self.signatures
    }

    /// The functions it calls by name, each with its signature.
    pub fn callees(&self) -> &[(Callee, Sig)] {
        &self.callees
    }
}

/// The value with a number that [`Function::steps`] gave.
pub fn value(number: u32) -> Value {
    Value(number)
}

/// The block with a number below [`Function::blocks`].
pub fn block(number: u32) -> Block {
    Block(number)
}

/// The variable with a number below the count of [`Function::variables`].
pub fn variable(number: u32) -> Variable {
    Variable(number)
}

/// Makes a [`Function`], a step at a time.
#[derive(Debug)]
pub struct Builder {
    f: Function,
    /// The block being filled, until its end was said.
    here: Option<Block>,
    /// New blocks are laid apart.
    apart: bool,
}

impl Builder {
    /// Of a function that takes and gives this.
    pub fn new(signature: Signature) -> Builder {
        let f = Function {
            signature,
            ..Function::default()
        };
        Builder {
            f,
            here: None,
            apart: false,
        }
    }

    /// The function, every block of which was filled.
    pub fn finish(mut self) -> Function {
        debug_assert!(self.here.is_none(), "a block without its end");
        self.f.spread_the_cold();
        self.f
    }

    /// There will be about so many steps. Room that nobody comes to costs nothing.
    pub fn expects(&mut self, steps: usize) {
        self.f.steps.reserve(steps);
        self.f.values.reserve(steps);
    }

    fn say(&mut self, step: Step, makes: &[Type]) -> u32 {
        let first = self.f.values.len() as u32;
        // Most make one or none, for which a copy of a slice is much.
        for ty in makes {
            self.f.values.push(*ty);
        }
        let makes = first..self.f.values.len() as u32;
        self.f.steps.push((step, makes));
        first
    }

    fn made(&mut self, step: Step, makes: Type) -> Value {
        Value(self.say(step, &[makes]))
    }

    /// The type of a value.
    pub fn type_of(&self, v: Value) -> Type {
        self.f.type_of(v)
    }

    // ----- blocks ------------------------------------------------------------

    /// A new block, to be filled later.
    pub fn create_block(&mut self) -> Block {
        self.f.blocks.push(Filled {
            apart: self.apart,
            ..Filled::default()
        });
        Block(self.f.blocks.len() as u32 - 1)
    }

    /// What follows fills `block`, which nothing did before. The block being
    /// filled has its end.
    pub fn switch_to_block(&mut self, block: Block) {
        debug_assert!(self.here.is_none(), "{:?} has no end yet", self.here);
        self.here = Some(block);
        self.say(Step::To(block), &[]);
        let at = self.f.steps.len();
        let filled = &mut self.f.blocks[block.index()];
        debug_assert!(filled.steps.is_empty(), "{block:?} is filled twice");
        filled.steps = at..at;
    }

    /// The block being filled. `None` after its end.
    pub fn current_block(&self) -> Option<Block> {
        self.here
    }

    /// How many steps were said so far.
    pub fn steps_so_far(&self) -> usize {
        self.f.steps.len()
    }

    /// Whether the block being filled seldom runs, as far as was said.
    pub fn is_cold(&self) -> bool {
        self.here
            .is_some_and(|here| self.f.blocks[here.index()].cold)
    }

    /// Whether `block` is hardly ever run.
    pub fn is_cold_block(&self, block: Block) -> bool {
        self.f.is_cold(block)
    }

    /// Whether the blocks that are made from here on are laid apart: they run, once somebody is
    /// there, and their code lies behind the other code that does.
    pub fn lays_apart(&mut self, are: bool) {
        self.apart = are;
    }

    /// `block` is one of those.
    pub fn set_block_apart(&mut self, block: Block) {
        self.f.set_apart(block);
    }

    /// `block` is hardly ever run.
    pub fn set_cold_block(&mut self, block: Block) {
        self.f.blocks[block.index()].cold = true;
    }

    /// The function's parameters, which `block`, its first one, takes.
    pub fn take_params(&mut self, block: Block) -> Vec<Value> {
        let types = self.f.signature.params.clone();
        let first = self.say(Step::Params(block), &types);
        let params: Vec<Value> = (first..).map(Value).take(types.len()).collect();
        self.f.blocks[block.index()].params.clone_from(&params);
        params
    }

    /// One value more that `block` takes, from each end that names it.
    pub fn append_block_param(&mut self, block: Block, ty: Type) -> Value {
        let param = self.made(Step::Param(block, ty), ty);
        self.f.blocks[block.index()].params.push(param);
        param
    }

    fn end(&mut self, end: End) {
        let here = self.here.take();
        debug_assert!(here.is_some(), "an end outside of a block: {end:?}");
        self.say(Step::End(end), &[]);
        if let Some(here) = here {
            self.f.blocks[here.index()].steps.end = self.f.steps.len();
        }
    }

    // ----- variables, slots, functions -----------------------------------------

    /// A new variable.
    pub fn declare_var(&mut self, ty: Type) -> Variable {
        self.f.variables.push(ty);
        Variable(self.f.variables.len() as u32 - 1)
    }

    /// The variable holds `v` from here on.
    pub fn def_var(&mut self, var: Variable, v: Value) {
        debug_assert_eq!(self.f.variables[var.index()], self.type_of(v), "{var:?}");
        self.say(Step::Write(var, v), &[]);
    }

    /// What the variable holds here.
    pub fn use_var(&mut self, var: Variable) -> Value {
        let ty = self.f.variables[var.index()];
        self.made(Step::Read(var), ty)
    }

    /// These variables have what all bodies have in common ([`Signature::of_a_body`]), in its
    /// order. Said in front of the first return, of a body.
    pub fn have_in_common(&mut self, all: [Variable; COMMON]) {
        debug_assert!(self.f.signature.is_a_body && self.f.common.is_none());
        self.f.common = Some(all);
    }

    /// So many bytes of words in the machine's own frame, on an address that
    /// eight divides.
    pub fn create_slot(&mut self, bytes: u32) -> Slot {
        debug_assert_eq!(bytes % 8, 0, "a slot holds words");
        self.f.slots.push(bytes);
        Slot(self.f.slots.len() as u32 - 1)
    }

    /// A signature to call by.
    pub fn import_signature(&mut self, signature: Signature) -> Sig {
        self.f.signatures.push(signature);
        Sig(self.f.signatures.len() as u32 - 1)
    }

    /// A function to call by its name.
    pub fn import_function(&mut self, callee: Callee, signature: Sig) -> Func {
        self.f.callees.push((callee, signature));
        Func(self.f.callees.len() as u32 - 1)
    }

    /// The next step of the block being filled.
    pub fn ins(&mut self) -> Ins<'_> {
        Ins(self)
    }
}

/// The steps by the names an emitter writes. Each is what the [`Op`] or the
/// [`End`] it makes says.
#[derive(Debug)]
pub struct Ins<'a>(&'a mut Builder);

#[allow(missing_docs)]
impl Ins<'_> {
    fn op(self, op: Op, makes: Type) -> Value {
        debug_assert!(self.0.here.is_some(), "outside of a block: {op:?}");
        self.0.made(Step::Op(op), makes)
    }

    fn done(self, op: Op, makes: &[Type]) -> Vec<Value> {
        debug_assert!(self.0.here.is_some(), "outside of a block: {op:?}");
        let first = self.0.say(Step::Op(op), makes);
        (first..).map(Value).take(makes.len()).collect()
    }

    fn of(&self, v: Value) -> Type {
        self.0.type_of(v)
    }

    // ----- constants -----------------------------------------------------------

    pub fn iconst(self, ty: Type, n: i64) -> Value {
        self.op(Op::Int(ty, n), ty)
    }

    pub fn f64const(self, f: f64) -> Value {
        self.op(Op::Float(f.to_bits()), Type::F64)
    }

    // ----- ints ----------------------------------------------------------------

    fn int_op(self, op: IntOp, x: Value, y: Value) -> Value {
        let ty = self.of(x);
        debug_assert_eq!(ty, self.of(y), "{op:?}");
        self.op(Op::IntOp(op, x, y), ty)
    }

    fn int_imm_op(self, op: IntImmOp, x: Value, n: i64) -> Value {
        let ty = self.of(x);
        self.op(Op::IntImmOp(op, x, n), ty)
    }

    /// The result, and what the operation says of it ([`CheckedOp`]).
    pub fn checked(self, op: CheckedOp, x: Value, y: Value) -> (Value, Value) {
        debug_assert_eq!((self.of(x), self.of(y)), (Type::I64, Type::I64));
        let made = self.done(Op::Checked(op, x, y), &[Type::I64, Type::I8]);
        (made[0], made[1])
    }

    pub fn iadd(self, x: Value, y: Value) -> Value {
        self.int_op(IntOp::Add, x, y)
    }

    pub fn isub(self, x: Value, y: Value) -> Value {
        self.int_op(IntOp::Sub, x, y)
    }

    pub fn band(self, x: Value, y: Value) -> Value {
        self.int_op(IntOp::And, x, y)
    }

    pub fn bor(self, x: Value, y: Value) -> Value {
        self.int_op(IntOp::Or, x, y)
    }

    pub fn sdiv(self, x: Value, y: Value) -> Value {
        self.int_op(IntOp::Div, x, y)
    }

    pub fn srem(self, x: Value, y: Value) -> Value {
        self.int_op(IntOp::Rem, x, y)
    }

    pub fn ineg(self, x: Value) -> Value {
        let ty = self.of(x);
        self.op(Op::IntNeg(x), ty)
    }

    pub fn iadd_imm_s(self, x: Value, n: i64) -> Value {
        self.int_imm_op(IntImmOp::Add, x, n)
    }

    pub fn imul_imm_s(self, x: Value, n: i64) -> Value {
        self.int_imm_op(IntImmOp::Mul, x, n)
    }

    pub fn bor_imm_s(self, x: Value, n: i64) -> Value {
        self.int_imm_op(IntImmOp::Or, x, n)
    }

    pub fn bxor_imm_s(self, x: Value, n: i64) -> Value {
        self.int_imm_op(IntImmOp::Xor, x, n)
    }

    pub fn ushr_imm_u(self, x: Value, n: i64) -> Value {
        self.int_imm_op(IntImmOp::ShiftDown, x, n)
    }

    pub fn sadd_overflow(self, x: Value, y: Value) -> (Value, Value) {
        self.checked(CheckedOp::Add, x, y)
    }

    pub fn ssub_overflow(self, x: Value, y: Value) -> (Value, Value) {
        self.checked(CheckedOp::Sub, x, y)
    }

    pub fn smul_overflow(self, x: Value, y: Value) -> (Value, Value) {
        self.checked(CheckedOp::Mul, x, y)
    }

    /// `x - n`, and whether `x` is less than `n`.
    pub fn take_away(self, x: Value, n: i64) -> (Value, Value) {
        let n = self.0.ins().iconst(Type::I64, n);
        self.checked(CheckedOp::Take, x, n)
    }

    // ----- floats --------------------------------------------------------------

    fn float_op(self, op: FloatOp, x: Value, y: Value) -> Value {
        debug_assert_eq!((self.of(x), self.of(y)), (Type::F64, Type::F64));
        self.op(Op::FloatOp(op, x, y), Type::F64)
    }

    pub fn fadd(self, x: Value, y: Value) -> Value {
        self.float_op(FloatOp::Add, x, y)
    }

    pub fn fsub(self, x: Value, y: Value) -> Value {
        self.float_op(FloatOp::Sub, x, y)
    }

    pub fn fmul(self, x: Value, y: Value) -> Value {
        self.float_op(FloatOp::Mul, x, y)
    }

    pub fn fdiv(self, x: Value, y: Value) -> Value {
        self.float_op(FloatOp::Div, x, y)
    }

    pub fn fneg(self, x: Value) -> Value {
        debug_assert_eq!(self.of(x), Type::F64);
        self.op(Op::FloatNeg(x), Type::F64)
    }

    pub fn sqrt(self, x: Value) -> Value {
        debug_assert_eq!(self.of(x), Type::F64);
        self.op(Op::Sqrt(x), Type::F64)
    }

    // ----- what holds, and one of two --------------------------------------------

    pub fn icmp(self, cc: IntCC, x: Value, y: Value) -> Value {
        debug_assert_eq!(self.of(x), self.of(y), "{cc:?}");
        self.op(Op::IntCmp(cc, x, y), Type::I8)
    }

    pub fn icmp_imm_s(self, cc: IntCC, x: Value, n: i64) -> Value {
        debug_assert_ne!(self.of(x), Type::F64, "{cc:?}");
        self.op(Op::IntCmpImm(cc, x, n), Type::I8)
    }

    pub fn fcmp(self, cc: FloatCC, x: Value, y: Value) -> Value {
        debug_assert_eq!((self.of(x), self.of(y)), (Type::F64, Type::F64));
        self.op(Op::FloatCmp(cc, x, y), Type::I8)
    }

    pub fn select(self, c: Value, x: Value, y: Value) -> Value {
        let ty = self.of(x);
        debug_assert_eq!(ty, self.of(y));
        self.op(Op::Select(c, x, y), ty)
    }

    // ----- from one type to another ------------------------------------------------

    pub fn fcvt_from_sint(self, x: Value) -> Value {
        debug_assert_eq!(self.of(x), Type::I64);
        self.op(Op::ToFloat(x), Type::F64)
    }

    /// Of a float between -2^63 and 2^63 ([`Op::ToInt`]).
    pub fn fcvt_to_sint(self, x: Value) -> Value {
        debug_assert_eq!(self.of(x), Type::F64);
        self.op(Op::ToInt(x), Type::I64)
    }

    pub fn bitcast(self, ty: Type, x: Value) -> Value {
        let two = (ty, self.of(x));
        debug_assert!(two == (Type::I64, Type::F64) || two == (Type::F64, Type::I64));
        self.op(Op::Bits(ty, x), ty)
    }

    pub fn uextend(self, ty: Type, x: Value) -> Value {
        self.op(Op::Widen(ty, x), ty)
    }

    pub fn ireduce(self, ty: Type, x: Value) -> Value {
        self.op(Op::Narrow(ty, x), ty)
    }

    // ----- memory ------------------------------------------------------------------

    pub fn load(self, ty: Type, at: Value, offset: i32) -> Value {
        debug_assert_eq!(self.of(at), ADDRESS);
        self.op(Op::Load(ty, at, offset), ty)
    }

    pub fn uload16(self, at: Value, offset: i32) -> Value {
        debug_assert_eq!(self.of(at), ADDRESS);
        self.op(Op::Load16(at, offset), Type::I64)
    }

    pub fn uload32(self, at: Value, offset: i32) -> Value {
        debug_assert_eq!(self.of(at), ADDRESS);
        self.op(Op::Load32(at, offset), Type::I64)
    }

    pub fn store(self, v: Value, at: Value, offset: i32) {
        debug_assert_eq!(self.of(at), ADDRESS);
        self.done(Op::Store(v, at, offset), &[]);
    }

    /// [`Op::HandBack`].
    pub fn hand_back(self, steps: Value, ctx: Value) {
        debug_assert_eq!((self.of(steps), self.of(ctx)), (Type::I64, ADDRESS));
        self.done(Op::HandBack(steps, ctx), &[]);
    }

    pub fn stack_load(self, slot: Slot, offset: i32) -> Value {
        self.op(Op::SlotLoad(slot, offset), Type::I64)
    }

    pub fn stack_store(self, v: Value, slot: Slot, offset: i32) {
        self.done(Op::SlotStore(v, slot, offset), &[]);
    }

    // ----- calls -------------------------------------------------------------------

    pub fn call(self, func: Func, args: &[Value]) -> Vec<Value> {
        let sig = self.0.f.callees[func.index()].1;
        let gives = self.0.f.signatures[sig.index()].returns.clone();
        self.done(Op::Call(func, args.to_vec()), &gives)
    }

    pub fn call_indirect(self, sig: Sig, at: Value, args: &[Value]) -> Vec<Value> {
        debug_assert_eq!(self.of(at), ADDRESS);
        let gives = self.0.f.signatures[sig.index()].returns.clone();
        self.done(Op::CallAt(sig, at, args.to_vec()), &gives)
    }

    // ----- ends --------------------------------------------------------------------

    pub fn jump(self, to: Block, with: &[Value]) {
        self.0.end(End::Jump(to, with.to_vec()));
    }

    pub fn brif(self, c: Value, then: Block, other: Block) {
        self.0.end(End::Branch(c, then, other));
    }

    pub fn br_table(self, n: Value, default: Block, to: &[Block]) {
        self.0.end(End::Table(n, default, to.to_vec()));
    }

    /// Back to the caller. A body gives back what all bodies have in common, behind its own words
    /// ([`Builder::have_in_common`]).
    pub fn return_(self, with: &[Value]) {
        let common = self.0.f.common;
        let common = common.map(|all| all.map(|var| self.0.use_var(var)));
        let with = [with, common.as_ref().map_or(&[][..], |all| all)].concat();
        self.0.end(End::Return(with));
    }
}
