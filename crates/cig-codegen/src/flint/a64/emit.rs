// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! aarch64's code for a function, in one pass from its first block to its
//! last (decision 0011, section 4).
//!
//! **Where things are** is decided as it is for x86-64 ([`crate::flint::emit`]
//! says it at length), from the same looks at the function. A variable has a
//! home, a word of the frame, and what is written to it is written there at
//! once, which it is not on x86-64. A value lives in a register for as long as
//! what the registers hold is known: from its making on along every block
//! that has one way in ([`Known::from`]), and behind a block that is
//! rejoined, where the first way in says where things are and each other
//! one brings them there ([`Known::rejoined`]). A value that is used where
//! nothing is known has a home too ([`Known::far`]). Each loop has given
//! registers of its own to the variables it uses most
//! ([`crate::flint::loops`]), and on a way from one region to another the
//! variables go to where they are there.
//!
//! **What is other here.** An instruction names the register its result
//! goes to, so a result is made where it is wanted and nothing is moved out
//! of an operand's way. Nothing reads memory but a load. There are sixteen
//! general registers for values, and a call leaves ten more as they were,
//! which loops have for their variables alone. A question is asked where it
//! is answered: by the flags, or by the register itself, which a jump can
//! ask whether it is zero or below it.
//!
//! **The convention** is the system's, AAPCS64. `x0` to `x7` and `d0` to
//! `d7` take arguments, and the rest of them lies on the stack. `x19` to
//! `x28` and `d8` to `d15` are the caller's, and saved here where a loop has
//! one. `x16` and `x17` are for what one instruction needs for itself: the
//! encoder's rules have the first, this pass the second. `x18` is the
//! system's, and nothing here names it.
//!
//! **The frame.** `x29` holds the address of the frame record, the caller's
//! `x29` and the address to return to, and arguments that came on the stack
//! lie above it. Below it are the homes and the slots, and at the stack's
//! top the arguments of the calls made here. All of them are said from the
//! stack's top, which stays where it is from the function's first
//! instructions to its last, on an address that sixteen divides.
//!
//! No value lives over a call in a register, because the registers values
//! have are the ones a call may use too. (A function that keeps every
//! register saves them all first.)
//!
//! **Bodies** call each other by a convention of their own ([`BODIES`]), as they do on x86-64:
//! the context lies in `x19` in each of them, the frame in `x20`, the steps in `x21` and the
//! record in `x22`. The [`door`] in front of a body is the runtime's.

use std::cell::Cell;
use std::ops::Range;

use super::lay::{laid, Loose};
use super::{Alu, Asm, Cc, Fop, Mem, Reg, Shift, Size, D};
use crate::backend::{Call, Fault, Made};
use crate::flint::at_once::in_order;
use crate::flint::emit::{narrow, reciprocal, turned};
use crate::flint::fold::folded;
use crate::flint::known::{Known, Same};
use crate::flint::loops::{together, Any, Bodies, Machine, Regions};
use crate::ir::{
    value, Block, Callee, CheckedOp, End, FloatCC, FloatOp, Function, IntCC, IntImmOp, IntOp, Op,
    Signature, Slot, Step, Type, Value, Variable, COMMON, COMMON_STEPS, CONTEXT_STEPS,
};

/// The general registers values live in, but for those a region gave to
/// variables, which are among the last ones. A call may use each of them.
const GENERAL: [Reg; 16] = [
    Reg(0),
    Reg(1),
    Reg(2),
    Reg(3),
    Reg(4),
    Reg(5),
    Reg(6),
    Reg(7),
    Reg(8),
    Reg(9),
    Reg(10),
    Reg(11),
    Reg(12),
    Reg(13),
    Reg(14),
    Reg(15),
];

/// The float registers values live in. A call may use each of them too.
const FLOATS: [D; 22] = [
    D(0),
    D(1),
    D(2),
    D(3),
    D(4),
    D(5),
    D(6),
    D(7),
    D(16),
    D(17),
    D(18),
    D(19),
    D(20),
    D(21),
    D(22),
    D(23),
    D(24),
    D(25),
    D(26),
    D(27),
    D(28),
    D(29),
];

/// The registers a loop's variables may have ([`crate::flint::loops`]): `x19`
/// to `x28` and `d8` to `d15`, which a call leaves as they were, and the
/// last seven and eight of the ones values live in.
pub(in crate::flint) const MACHINE: Machine = Machine {
    kept: &[19, 20, 21, 22, 23, 24, 25, 26, 27, 28],
    lost: &[15, 14, 13, 12, 11, 10, 9],
    float_kept: &[40, 41, 42, 43, 44, 45, 46, 47],
    float_lost: &[61, 60, 59, 58, 57, 56, 55, 54],
    bodies: Some(&BODIES),
};

/// What one body hands to another. Its own words are where the runtime has them too.
const BODIES: Bodies = Bodies {
    // The context, the frame, the steps and the record.
    common: [19, 20, 21, 22],
    words: &[4, 5, 6, 7],
};

/// How many bytes the [`door`] of a body takes: machine code goes into a body behind it
/// ([`cig_native::layout::DOOR`]).
const DOOR: usize = cig_native::layout::DOOR;

/// How the runtime comes into a body, and out of it again: a function by the system's convention
/// that calls what lies behind it as another body does.
///
/// It is given the context, where the function's registers are (or a resume index), the steps
/// that are left, the call's record, and the body's own words, which stay where they are. The
/// steps that the body leaves go into the context.
fn door() -> Vec<u8> {
    let mut asm = Asm::default();
    let [ctx, frame, steps, record] = BODIES.common.map(Reg);
    asm.push_two(Reg::FP, Reg::LR, 16);
    asm.mov_sp(Reg::FP, Reg::SP);
    asm.push_two(ctx, frame, 16);
    asm.push_two(steps, record, 16);
    for (to, from) in BODIES.common.into_iter().zip(0..) {
        asm.mov(Reg(to), Reg(from));
    }
    asm.bl((DOOR - 4 * asm.words.len()) as i64);
    asm.store(Size::X, Mem::at(ctx, CONTEXT_STEPS), steps);
    asm.pop_two(steps, record, 16);
    asm.pop_two(ctx, frame, 16);
    asm.pop_two(Reg::FP, Reg::LR, 16);
    asm.ret();
    // Nobody comes to what is left.
    while asm.words.len() < DOOR / 4 {
        asm.udf(0);
    }
    asm.words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The least a stack has behind its end that nothing may touch.
const PAGE: i64 = 4096;

/// What one instruction needs for itself, beside the register the encoder's
/// rules have ([`super::SPARE`]).
const SPARE: Reg = Reg(17);
const SPARE_FLOAT: D = D(30);

/// How many arguments come in registers, of each kind, from the first on.
const ARGUMENTS: u8 = 8;

/// Where a function's address is when it is called by it: no argument's
/// register, and no variable's.
const CALLED: Reg = Reg(8);

/// Why the machine stops, as its instruction says it.
const BY_ZERO: u16 = 1;
const LEAST_BY_MINUS_ONE: u16 = 2;

fn any(d: D) -> Any {
    32 + d.0
}

/// Where a value is that has no register.
#[derive(Clone, Copy, PartialEq, Debug)]
enum At {
    Register(Any),
    /// In its own home.
    Home,
    /// It is what the variable holds.
    Variable(Variable),
}

/// A value whose place is known.
#[derive(Clone, Copy, Debug)]
struct Entry {
    v: Value,
    at: At,
    /// The home it was given here because the registers ran out, or zero.
    /// Once it has one, the home has it too. One that is far has its own for
    /// the whole function, and none here.
    home: i32,
    /// The place of the block that gave it that one.
    since: usize,
}

impl Entry {
    fn new(v: Value, at: At) -> Entry {
        let (home, since) = (0, 0);
        Entry { v, at, home, since }
    }
}

/// What is known where code is being made.
#[derive(Clone, Debug)]
struct State {
    values: Vec<Entry>,
    /// The variables whose home a register has the word of.
    variables: Vec<(Variable, Any)>,
    /// How many of the values each register has.
    count: [u8; 64],
    /// The words of the frame that nothing has here. On another way they may
    /// be some value's: the two do not run one after the other but past a
    /// block that knows of neither.
    free: Vec<i32>,
}

impl Default for State {
    fn default() -> State {
        State {
            values: Vec::new(),
            variables: Vec::new(),
            count: [0; 64],
            free: Vec::new(),
        }
    }
}

/// A place as an instruction takes it, or as it is loaded from.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Reg(Reg),
    D(D),
    Mem(Mem),
    Int(i64),
    Float(u64),
}

/// How the machine says yes to a question.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Yes {
    /// By its flags.
    Flags(Cc),
    /// By a register that is not zero in so many of its bytes, or by one
    /// that is where `false`. Only a jump can ask so.
    Word(Size, Reg, bool),
    /// By a bit of a register that is one, or by one that is zero.
    Bit(Reg, u8, bool),
}

impl Yes {
    fn otherwise(self) -> Yes {
        match self {
            Yes::Flags(cc) => Yes::Flags(cc.otherwise()),
            Yes::Word(size, r, not_zero) => Yes::Word(size, r, !not_zero),
            Yes::Bit(r, bit, one) => Yes::Bit(r, bit, !one),
        }
    }

    /// The register it reads when it is asked.
    fn register(self) -> Option<Reg> {
        match self {
            Yes::Flags(_) => None,
            Yes::Word(_, r, _) | Yes::Bit(r, ..) => Some(r),
        }
    }
}

/// A question that is asked where it is answered.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Asked {
    Ints(IntCC, Value, Value),
    IntAndConstant(IntCC, Value, i64),
    Floats(FloatCC, Value, Value),
    /// The flags have it.
    Answered(Cc),
}

/// What is called.
enum Target {
    Function(Callee),
    At(Value),
}

/// Where a jump goes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum To {
    Block(Block),
    /// To the block, from that region, with what lies between the two.
    Across(usize, Block),
    /// By way of [`Making::back`]'s one of that number.
    Back(usize),
    /// Out of the function, by the one way out for all.
    Out,
    /// To where the machine stops, for that reason.
    Stop(u16),
}

/// What cannot be: a function the checker would not pass, or a defect here.
type Defect = String;

/// The code of `f`. With `shared`, variables whose lives never meet have one
/// register in a loop; without, each has its own.
pub(in crate::flint) fn made(f: &Function, shared: bool) -> Result<Made, Defect> {
    let folded = folded(f);
    let f = &folded.f;
    let mut known = Known::of(f, &folded.constants)?;
    let regions = match shared {
        true => Regions::of(f, &known, &MACHINE),
        false => Regions::apart(f, &known, &MACHINE),
    };
    known.connect(f, |a, b| regions.of[a.index()] == regions.of[b.index()]);
    let blocks = f.blocks();
    let mut making = Making {
        f,
        here: vec![0; f.values()],
        beyond: vec![0; f.values()],
        stamp: 0,
        now: 0,
        fixed: vec![None; blocks],
        back: Vec::new(),
        homes: vec![0; f.values()],
        variables: vec![Cell::new(0); f.variables().len()],
        slots: vec![Cell::new(0); f.slots().len()],
        starts: vec![usize::MAX; blocks],
        there: vec![None; blocks],
        #[cfg(test)]
        places: super::super::known::Places::of(f, &known, |var| Some(var.index() as u32)),
        #[cfg(test)]
        lives: known.lives(f, |_| true),
        known,
        regions,
        region: 0,
        wanted: None,
        asm: Asm::default(),
        state: State::default(),
        asked: None,
        kept: None,
        held: 0,
        turn: 0,
        words: Cell::new(0),
        freed: Vec::new(),
        saved: Vec::new(),
        out: out(f),
        jumps: Vec::new(),
        left_at: None,
        tables: Vec::new(),
        calls: Vec::new(),
        faults: Vec::new(),
    };
    let loose = making.function()?;
    let (mut code, mut calls) = laid(&loose)?;
    // The frame record lies above the frame.
    let mut frame_bytes = making.frame() + 16;
    if f.signature.is_a_body {
        let mut all = door();
        if all.len() != DOOR {
            return Err("a door that is too long".to_string());
        }
        all.append(&mut code);
        code = all;
        calls.iter_mut().for_each(|call| call.offset += DOOR as u32);
        frame_bytes += 8 * (2 + COMMON);
    }
    Ok(Made {
        frame_bytes,
        code,
        calls,
        stray: Vec::new(),
        faults: making.faults,
        second: None,
    })
}

/// The most bytes of arguments a call of the function has on the stack, a
/// number of sixteen. It is known before the first home is, because the
/// homes lie above them.
fn out(f: &Function) -> i32 {
    let above = |sig: crate::ir::Sig| {
        let params = &f.signatures()[sig.index()].params;
        let floats = params.iter().filter(|ty| **ty == Type::F64).count();
        let in_registers = usize::from(ARGUMENTS);
        let ints = (params.len() - floats).saturating_sub(in_registers);
        8 * (ints + floats.saturating_sub(in_registers))
    };
    let calls = f.steps().filter_map(|(step, _)| match step {
        Step::Op(Op::Call(func, _)) => Some(above(f.callees()[func.index()].1)),
        Step::Op(Op::CallAt(sig, ..)) => Some(above(*sig)),
        _ => None,
    });
    calls.max().unwrap_or(0).next_multiple_of(16) as i32
}

struct Making<'a> {
    f: &'a Function,
    /// Where the lives have each value, and whose meet ([`Known::lives`]).
    #[cfg(test)]
    places: super::super::known::Places,
    #[cfg(test)]
    lives: super::super::known::Lives,
    known: Known,
    asm: Asm,
    /// How often each value is still used by the block that is being made,
    /// and whether what comes behind it on some way needs it: that is the
    /// block's number, `stamp`. (By how often it is used at all goes
    /// [`Known::uses`]: a block's code may lie before the code that makes what
    /// it uses.)
    here: Vec<u32>,
    beyond: Vec<u32>,
    stamp: u32,
    /// The place of the block that is being made.
    now: usize,
    state: State,
    /// Which variables have which registers, and the region of the block
    /// that is being made.
    regions: Regions,
    region: usize,
    /// The register the next step puts what this one makes in.
    wanted: Option<Any>,
    /// What is known where a block begins that is made later, and the region
    /// it is known in.
    there: Vec<Option<(State, usize)>>,
    /// For each block that is rejoined, where the warm way in has things.
    fixed: Vec<Option<State>>,
    /// Ways back to such a block that a branch takes: from what is known in
    /// that region.
    back: Vec<(State, usize, Block)>,
    /// The question the next step asks, with the value it would be.
    asked: Option<(Value, Asked)>,
    /// The last question that was asked, what the flags say to it, and up to where in the code
    /// they do.
    kept: Option<(Asked, Cc, usize)>,
    /// The registers the instruction in hand has, a bit each.
    held: u64,
    /// Which register is given up next.
    turn: usize,
    /// The homes of the values that are far, and of arguments that came on the
    /// stack; zero for none. A home is a number: so many words above the
    /// arguments of the calls made here, from 1 on, or, below zero, so many
    /// above the frame record ([`Making::home`]).
    homes: Vec<i32>,
    /// The homes of the variables and the slots that were used so far, zero
    /// for the others. The first ones are nearest, where to say so takes the
    /// least, and the code that runs comes first.
    variables: Vec<Cell<i32>>,
    slots: Vec<Cell<i32>>,
    /// The frame's words so far, the arguments of calls aside.
    words: Cell<i32>,
    /// What falls free in a step is free from the next one on: the step may
    /// still read it.
    freed: Vec<i32>,
    /// Where the caller's registers lie.
    saved: Vec<(Any, i32)>,
    /// The most bytes of arguments a call has on the stack.
    out: i32,
    starts: Vec<usize>,
    /// The words that jump, each without its distance, and where to.
    jumps: Vec<(usize, To)>,
    /// Where a table's first word is, and its ways.
    tables: Vec<(usize, Vec<To>)>,
    /// Where the way out of the function lies, once there is one.
    left_at: Option<usize>,
    calls: Vec<Call>,
    faults: Vec<Fault>,
}

/// How much of a register an int of that type is.
fn wide(ty: Type) -> Size {
    match ty {
        Type::I64 | Type::F64 => Size::X,
        _ => Size::W,
    }
}

/// How many bytes of memory a value of that type is.
fn size(ty: Type) -> Size {
    match ty {
        Type::I8 => Size::B,
        Type::I32 => Size::W,
        Type::I64 | Type::F64 => Size::X,
    }
}

fn cc(cc: IntCC) -> Cc {
    match cc {
        IntCC::Equal => Cc::Eq,
        IntCC::NotEqual => Cc::Ne,
        IntCC::SignedLessThan => Cc::Lt,
        IntCC::SignedLessThanOrEqual => Cc::Le,
        IntCC::SignedGreaterThan => Cc::Gt,
        IntCC::SignedGreaterThanOrEqual => Cc::Ge,
        IntCC::UnsignedLessThan => Cc::Lo,
        IntCC::UnsignedLessThanOrEqual => Cc::Ls,
        IntCC::UnsignedGreaterThan => Cc::Hi,
        IntCC::UnsignedGreaterThanOrEqual => Cc::Hs,
    }
}

/// Whether the question looks at the ints' signs.
fn signed(cc: IntCC) -> bool {
    use IntCC::{
        SignedGreaterThan, SignedGreaterThanOrEqual, SignedLessThan, SignedLessThanOrEqual,
    };
    let all = [
        SignedLessThan,
        SignedLessThanOrEqual,
        SignedGreaterThan,
        SignedGreaterThanOrEqual,
    ];
    all.contains(&cc)
}

impl Making<'_> {
    // ----- the frame -------------------------------------------------------------

    /// The bytes below the frame record: a number of sixteen.
    fn frame(&self) -> usize {
        ((self.out + 8 * self.words.get()) as usize).next_multiple_of(16)
    }

    /// So many words of the frame, the first one's number.
    fn room(&self, words: i32) -> i32 {
        let first = self.words.get() + 1;
        self.words.set(self.words.get() + words);
        first
    }

    /// The place of a home. One of the frame is said from the stack's top,
    /// so that it does not depend on how many more there will be.
    fn home(&self, at: i32) -> Mem {
        match at {
            1.. => Mem::at(Reg::SP, self.out + 8 * (at - 1)),
            _ => Mem::at(Reg::FP, 16 - 8 * (at + 1)),
        }
    }

    fn home_of_variable(&self, var: Variable) -> Mem {
        let own = &self.variables[var.index()];
        if own.get() == 0 {
            own.set(self.room(1));
        }
        self.home(own.get())
    }

    /// The word of a slot that begins so many bytes on.
    fn in_slot(&self, slot: Slot, on: i32) -> Mem {
        let own = &self.slots[slot.index()];
        if own.get() == 0 {
            own.set(self.room(self.f.slots()[slot.index()] as i32 / 8));
        }
        let first = self.home(own.get());
        Mem::at(first.base, first.disp + on)
    }

    fn home_of(&mut self, v: Value) -> i32 {
        if self.homes[v.index()] == 0 {
            self.homes[v.index()] = self.room(1);
        }
        self.homes[v.index()]
    }

    fn function(&mut self) -> Result<Loose, Defect> {
        // A value that is used where its making is not known may be used by
        // code that lies before it.
        for v in 0..self.f.values() as u32 {
            let (v, n) = (value(v), v as usize);
            if self.known.far[n] && self.known.same[n].is_none() && self.known.uses[n] > 0 {
                self.home_of(v);
            }
        }
        let mut save = Vec::new();
        if self.f.signature.keeps_registers {
            save.extend(GENERAL.map(|r| r.0));
            save.extend(FLOATS.map(any));
        }
        // What bodies have in common nobody saves.
        let common = MACHINE.common(self.f);
        let kept = MACHINE.kept.iter().chain(MACHINE.float_kept);
        let kept = kept.filter(|r| common.iter().all(|(_, x)| x != *r));
        save.extend(kept.filter(|r| self.regions.all.iter().any(|region| region.has(**r))));
        for r in save {
            let at = self.room(1);
            self.saved.push((r, at));
            self.store_any(self.home(at), r);
        }
        for var in self.known.zero.clone() {
            if common.iter().any(|(x, _)| *x == var) {
                return Err(format!("{var:?} has nothing of what bodies have in common"));
            }
            let at = self.home_of_variable(var);
            self.asm.store(Size::X, at, Reg::ZR);
            // Where the code in no loop has a register for it, it has that from
            // the first instruction on.
            if let Some(r) = self.kept(var) {
                self.load_any(r, at);
            }
        }
        self.count_uses(self.known.order[0]);
        self.arguments();
        for n in 0..self.known.order.len() {
            let block = self.known.order[n];
            let next = self.known.order.get(n + 1).copied();
            self.now = n;
            self.block(block, next)?;
        }
        self.finish()
    }

    /// What a function begins with: the frame record, and the frame below
    /// it. It is made last, when the frame's size is known.
    ///
    /// A frame of more than a page is touched page by page from the top on,
    /// before it is taken: the page behind a stack's end is met and not
    /// stepped over. That writes to no register but the encoder's own: a
    /// function that keeps them all has not saved one yet.
    fn head(&self) -> Result<Vec<u32>, Defect> {
        let bytes = self.frame() as i64;
        if bytes >= 1 << 24 {
            return Err(format!("a frame of {bytes} bytes"));
        }
        let mut asm = Asm::default();
        asm.push_two(Reg::FP, Reg::LR, 16);
        asm.mov_sp(Reg::FP, Reg::SP);
        if bytes > PAGE {
            for n in 1..=bytes / PAGE {
                asm.add_i(super::SPARE, Reg::SP, -PAGE * n);
                asm.load(Size::X, Reg::ZR, Mem::at(super::SPARE, 0));
            }
        }
        if bytes > 0 {
            asm.add_i(Reg::SP, Reg::SP, -bytes);
        }
        Ok(asm.words)
    }

    /// What the function is given, where the caller put it.
    fn arguments(&mut self) {
        let first = self.known.order[0];
        let mut given = self.f.takes(first).to_vec();
        if self.f.signature.is_a_body {
            // What all bodies have in common is what its variables hold already.
            let own = given.split_off(COMMON.min(given.len()));
            for (v, (var, r)) in given.into_iter().zip(MACHINE.common(self.f)) {
                if self.known.far[v.index()] && self.known.uses[v.index()] > 0 {
                    let at = self.home_of(v);
                    self.store_any(self.home(at), r);
                }
                if self.left(v) > 0 {
                    self.state.values.push(Entry::new(v, At::Variable(var)));
                }
            }
            for (v, r) in own.into_iter().zip(BODIES.words) {
                self.make(v, *r);
            }
            return;
        }
        let (mut ints, mut floats, mut above) = (0..ARGUMENTS, 0..ARGUMENTS, 0);
        for v in given {
            let register = match self.f.type_of(v) {
                Type::F64 => floats.next().map(|n| any(D(n))),
                _ => ints.next(),
            };
            match register {
                Some(r) => self.make(v, r),
                None => {
                    above += 1;
                    self.homes[v.index()] = -above;
                }
            }
        }
    }

    /// The ways from one region to another, one for all that lead from the
    /// same to the same block; where the machine stops; and all of the code,
    /// to be laid down.
    fn finish(&mut self) -> Result<Loose, Defect> {
        let mut across: Vec<(To, usize)> = Vec::new();
        let all = self.jumps.iter().map(|(_, to)| *to);
        let all = all.chain(self.tables.iter().flat_map(|(_, to)| to.iter().copied()));
        let all: Vec<To> = all.collect();
        for to in &all {
            let To::Across(region, block) = *to else {
                continue;
            };
            if across.iter().any(|(known, _)| known == to) {
                continue;
            }
            across.push((*to, self.asm.words.len()));
            self.state = State::default();
            self.region = region;
            self.held = 0;
            self.cross(block)?;
            self.jump(To::Block(block));
        }
        for (n, (state, region, block)) in std::mem::take(&mut self.back).into_iter().enumerate() {
            across.push((To::Back(n), self.asm.words.len()));
            (self.state, self.region) = (state, region);
            self.held = 0;
            self.stamp += 1;
            for v in &self.known.needs[block.index()] {
                self.beyond[v.index()] = self.stamp;
            }
            self.cross(block)?;
            self.meet(block)?;
            self.jump(To::Block(block));
        }
        across.extend(self.left_at.map(|at| (To::Out, at)));
        for to in &all {
            if let (To::Stop(why), false) = (*to, across.iter().any(|(known, _)| known == to)) {
                across.push((*to, self.asm.words.len()));
                self.asm.udf(why);
            }
        }
        // Every place has a number: the blocks theirs, and the others behind.
        let blocks = self.starts.len();
        let label = |to: &To| match to {
            To::Block(block) => Ok(block.index()),
            to => {
                let n = across.iter().position(|(known, _)| known == to);
                n.map(|n| blocks + n).ok_or("a way that was not made")
            }
        };
        let mut jumps = Vec::with_capacity(self.jumps.len());
        for (at, to) in &self.jumps {
            jumps.push((*at, label(to)?));
        }
        let mut tables = Vec::with_capacity(self.tables.len());
        for (at, to) in &self.tables {
            tables.push((*at, to.iter().map(label).collect::<Result<_, _>>()?));
        }
        let mut labels = std::mem::take(&mut self.starts);
        labels.extend(across.iter().map(|(_, at)| *at));
        Ok(Loose {
            head: self.head()?,
            words: std::mem::take(&mut self.asm.words),
            labels,
            jumps,
            tables,
            calls: std::mem::take(&mut self.calls),
        })
    }

    // ----- where things are ------------------------------------------------------

    fn entry(&self, v: Value) -> Option<usize> {
        self.state.values.iter().position(|e| e.v == v)
    }

    /// The register a variable has in this region.
    fn kept(&self, var: Variable) -> Option<Any> {
        self.regions.all[self.region].register(var)
    }

    fn variable(&self, var: Variable) -> Place {
        if let Some(r) = self.kept(var) {
            return register(r);
        }
        match self.state.variables.iter().find(|(x, _)| *x == var) {
            Some((_, r)) => register(*r),
            None => Place::Mem(self.home_of_variable(var)),
        }
    }

    fn place(&self, v: Value) -> Result<Place, Defect> {
        match self.known.same[v.index()] {
            Some(Same::Int(n)) => return Ok(Place::Int(narrow(self.f.type_of(v), n))),
            Some(Same::Float(n)) => return Ok(Place::Float(n)),
            Some(Same::Var(var)) => return Ok(self.variable(var)),
            None => {}
        }
        let entry = self.entry(v).map(|n| self.state.values[n]);
        let own = match entry.map(|e| (e.at, e.home)) {
            Some((At::Register(r), _)) => return Ok(register(r)),
            Some((At::Variable(var), _)) => return Ok(self.variable(var)),
            Some((At::Home, at)) if at != 0 => at,
            _ => self.homes[v.index()],
        };
        match own {
            0 => Err(format!("{v:?} is nowhere")),
            at => Ok(Place::Mem(self.home(at))),
        }
    }

    /// How often `v` is still used from here on, all that lies behind this
    /// block counted as once.
    fn left(&self, v: Value) -> u32 {
        let beyond = self.beyond[v.index()] == self.stamp;
        self.here[v.index()] + u32::from(beyond)
    }

    /// The variable that a value is the word of, here.
    fn variable_of(&self, v: Value) -> Option<Variable> {
        if let Some(Same::Var(var)) = self.known.same[v.index()] {
            return Some(var);
        }
        match self.state.values[self.entry(v)?].at {
            At::Variable(var) => Some(var),
            _ => None,
        }
    }

    fn holds_variable(&self, r: Any) -> bool {
        self.state.variables.iter().any(|(_, x)| *x == r) || self.is_kept(r)
    }

    /// Whether the register is a variable's for the whole region.
    fn is_kept(&self, r: Any) -> bool {
        self.regions.all[self.region].has(r)
    }

    fn hold(&mut self, r: Any) {
        self.held |= 1 << r;
    }

    fn held(&self, r: Any) -> bool {
        self.held >> r & 1 != 0
    }

    /// One use of `v` is done.
    fn used(&mut self, v: Value) {
        self.here[v.index()] -= 1;
        if self.left(v) > 0 {
            return;
        }
        if let Some(n) = self.entry(v) {
            let entry = self.state.values.swap_remove(n);
            if let At::Register(r) = entry.at {
                self.state.count[r as usize] -= 1;
            }
            if entry.home != 0 {
                self.freed.push(entry.home);
            }
        }
    }

    /// Nothing is known any more to be in the register. A value that is
    /// still needed goes home.
    fn give_up(&mut self, r: Any) {
        self.state.variables.retain(|(_, x)| *x != r);
        for n in 0..self.state.values.len() {
            let entry = self.state.values[n];
            if entry.at != At::Register(r) {
                continue;
            }
            let v = entry.v;
            if entry.home == 0 && self.homes[v.index()] == 0 && self.left(v) > 0 {
                let at = self.state.free.pop().unwrap_or_else(|| self.room(1));
                self.store_any(self.home(at), r);
                self.state.values[n].home = at;
                self.state.values[n].since = self.now;
            }
            self.state.values[n].at = At::Home;
        }
        self.state.count[r as usize] = 0;
    }

    /// A register to write to, that the instruction in hand has not.
    fn free(&mut self, float: bool) -> Result<Any, Defect> {
        let own = |n: usize| match float {
            true => any(FLOATS[n]),
            false => GENERAL[n].0,
        };
        let many = if float { FLOATS.len() } else { GENERAL.len() };
        let may = |this: &Self, r: Any| !this.held(r) && !this.is_kept(r);
        let open = |this: &Self, r: Any| may(this, r) && this.state.count[r as usize] == 0;
        let found = (0..many)
            .map(own)
            .find(|r| open(self, *r) && !self.holds_variable(*r));
        let found = found.or_else(|| (0..many).map(own).find(|r| open(self, *r)));
        let r = match found {
            Some(r) => r,
            None => {
                let mut turns = (0..many).map(|n| own((self.turn + n) % many));
                let r = turns.find(|r| may(self, *r));
                let r = r.ok_or("an instruction has every register")?;
                self.turn += 1;
                r
            }
        };
        self.give_up(r);
        self.hold(r);
        Ok(r)
    }

    fn free_reg(&mut self) -> Result<Reg, Defect> {
        self.free(false).map(Reg)
    }

    fn free_d(&mut self) -> Result<D, Defect> {
        self.free(true).map(|r| D(r - 32))
    }

    /// The register for what the one instruction that is left makes: it reads
    /// all it reads before it writes, so the register may be one it reads.
    fn target(&mut self) -> Result<Reg, Defect> {
        match self.wanted.take_if(|r| *r < 32) {
            Some(r) => {
                self.hold(r);
                Ok(Reg(r))
            }
            None => self.free_reg(),
        }
    }

    fn target_d(&mut self) -> Result<D, Defect> {
        match self.wanted.take_if(|r| *r >= 32) {
            Some(r) => {
                self.hold(r);
                Ok(D(r - 32))
            }
            None => self.free_d(),
        }
    }

    /// `v` was just loaded to a register.
    fn learn(&mut self, v: Value, r: Any) {
        if let Some(var) = self.variable_of(v) {
            return self.state.variables.push((var, r));
        }
        self.state.count[r as usize] += 1;
        let at = At::Register(r);
        match self.entry(v) {
            Some(n) => self.state.values[n].at = at,
            None => self.state.values.push(Entry::new(v, at)),
        }
    }

    /// The register `v` is in, or is loaded to. It is not written to.
    fn reg(&mut self, v: Value) -> Result<Reg, Defect> {
        let r = match self.place(v)? {
            Place::Reg(r) => r,
            Place::Mem(at) => {
                let r = self.free_reg()?;
                self.asm.load(Size::X, r, at);
                self.learn(v, r.0);
                r
            }
            Place::Int(n) => {
                let r = self.free_reg()?;
                self.asm.constant(r, n as u64);
                r
            }
            place => return Err(format!("{v:?} is no int: {place:?}")),
        };
        self.hold(r.0);
        Ok(r)
    }

    fn d(&mut self, v: Value) -> Result<D, Defect> {
        let d = match self.place(v)? {
            Place::D(d) => d,
            Place::Mem(at) => {
                let d = self.free_d()?;
                self.asm.fload(d, at);
                self.learn(v, any(d));
                d
            }
            Place::Float(bits) => {
                let d = self.free_d()?;
                self.asm.float(d, bits);
                d
            }
            place => return Err(format!("{v:?} is no float: {place:?}")),
        };
        self.hold(any(d));
        Ok(d)
    }

    /// `v` as the second of two: a constant where it is one, which an
    /// instruction may hold, and else the register it is in.
    fn operand(&mut self, v: Value) -> Result<Place, Defect> {
        match self.place(v)? {
            Place::Int(n) => Ok(Place::Int(n)),
            _ => self.reg(v).map(Place::Reg),
        }
    }

    /// Where a value is that is read once, by an instruction that can take
    /// it from its home: there, where it has no register, or a constant.
    fn anywhere(&mut self, v: Value) -> Result<Place, Defect> {
        match self.place(v)? {
            Place::Reg(_) => self.reg(v).map(Place::Reg),
            Place::D(_) => self.d(v).map(Place::D),
            place => Ok(place),
        }
    }

    fn move_to(&mut self, to: Reg, from: Place) -> Result<(), Defect> {
        match from {
            Place::Reg(r) if r == to => {}
            Place::Reg(r) => self.asm.mov(to, r),
            Place::Mem(at) => self.asm.load(Size::X, to, at),
            Place::Int(n) => self.asm.constant(to, n as u64),
            Place::D(_) | Place::Float(_) => return Err("a float for an int".to_string()),
        }
        Ok(())
    }

    fn move_to_float(&mut self, to: D, from: Place) -> Result<(), Defect> {
        match from {
            Place::D(d) if d == to => {}
            Place::D(d) => self.asm.fmov(to, d),
            Place::Mem(at) => self.asm.fload(to, at),
            Place::Float(bits) => self.asm.float(to, bits),
            Place::Reg(_) | Place::Int(_) => return Err("an int for a float".to_string()),
        }
        Ok(())
    }

    fn move_any(&mut self, to: Any, from: Place) -> Result<(), Defect> {
        match register(to) {
            Place::D(d) => self.move_to_float(d, from),
            _ => self.move_to(Reg(to), from),
        }
    }

    fn store_any(&mut self, to: Mem, r: Any) {
        match register(r) {
            Place::D(d) => self.asm.fstore(to, d),
            _ => self.asm.store(Size::X, to, Reg(r)),
        }
    }

    fn load_any(&mut self, r: Any, from: Mem) {
        match register(r) {
            Place::D(d) => self.asm.fload(d, from),
            _ => self.asm.load(Size::X, Reg(r), from),
        }
    }

    /// Write to memory what is in a register or a constant.
    fn put(&mut self, to: Mem, size: Size, from: Place) -> Result<(), Defect> {
        let r = match from {
            Place::Reg(r) => r,
            Place::D(d) => {
                self.asm.fstore(to, d);
                return Ok(());
            }
            Place::Int(0) | Place::Float(0) => Reg::ZR,
            Place::Int(n) => {
                self.asm.constant(SPARE, n as u64);
                SPARE
            }
            Place::Float(bits) => {
                self.asm.constant(SPARE, bits);
                SPARE
            }
            Place::Mem(_) => return Err("from memory to memory".to_string()),
        };
        self.asm.store(size, to, r);
        Ok(())
    }

    /// A value was made, in a register.
    fn make(&mut self, v: Value, r: Any) {
        let far = self.known.far[v.index()] && self.known.uses[v.index()] > 0;
        if far {
            let at = self.home_of(v);
            self.store_any(self.home(at), r);
        }
        // Where it is used may be behind a block that knows nothing.
        if self.left(v) == 0 {
            return;
        }
        self.state.count[r as usize] += 1;
        self.state.values.push(Entry::new(v, At::Register(r)));
    }

    // ----- blocks ----------------------------------------------------------------

    fn block(&mut self, block: Block, next: Option<Block>) -> Result<(), Defect> {
        self.starts[block.index()] = self.asm.words.len();
        self.kept = None;
        self.held = 0;
        // What the last step of another block freed was free there. Here the
        // word may be some value's.
        self.freed.clear();
        if block != self.known.order[0] {
            let own = self.regions.of[block.index()];
            let there = self.there[block.index()].take();
            (self.state, self.region) = there.unwrap_or_else(|| (State::default(), own));
            // What was needed on another way than this.
            for n in (0..self.state.values.len()).rev() {
                let entry = self.state.values[n];
                if !self.known.needs[block.index()].contains(&entry.v) {
                    self.state.values.swap_remove(n);
                    if let At::Register(r) = entry.at {
                        self.state.count[r as usize] -= 1;
                    }
                    if entry.home != 0 {
                        self.state.free.push(entry.home);
                    }
                }
            }
            self.count_uses(block);
            self.cross(block)?;
        }
        let steps = self.f.steps_of(block);
        for at in steps.clone() {
            if self.known.idle[at] {
                continue;
            }
            self.held = 0;
            self.state.free.append(&mut self.freed);
            let (step, makes) = self.f.step(at);
            let after = (at + 1..steps.end).find(|at| !self.known.idle[*at]);
            self.wanted = self.wanted_by(step, &makes, after);
            let done = match step {
                Step::Read(var) => self.read(*var, value(makes.start)),
                Step::Write(var, v) => self.write(*var, *v),
                Step::Op(op) => self.op(op, makes, (block, after)),
                Step::End(end) => self.end(block, end, next),
                Step::Params(_) | Step::Param(..) | Step::To(_) => Ok(()),
            };
            done.map_err(|what| format!("step {at}, {step:?}: {what}"))?;
            #[cfg(test)]
            self.books_are_right()
                .and_then(|()| self.lives_are_right(step, after, block))
                .map_err(|what| format!("behind step {at}, {step:?}: {what}"))?;
        }
        #[cfg(test)]
        self.all_uses_done(block)?;
        Ok(())
    }

    /// What the state says of itself is so, behind each step: how many values
    /// a register has, which words of the frame nothing has, that a value is
    /// there once and only for as long as it is used, that no two variables'
    /// words are in one register, and that no value is in the place of a
    /// variable whose life doesn't have it there ([`Known::lives`]). A count
    /// that is wrong by one is no wrong code yet. It is found here at the first
    /// function that has it, and by what comes of it at one in millions.
    #[cfg(test)]
    fn books_are_right(&self) -> Result<(), Defect> {
        let values = &self.state.values;
        for (r, count) in self.state.count.iter().enumerate() {
            let is = |e: &&Entry| e.at == At::Register(r as Any);
            let there = values.iter().filter(is).count();
            if there != usize::from(*count) {
                return Err(format!("register {r} has {there} values and not {count}"));
            }
        }
        let free: Vec<i32> = [&self.state.free[..], &self.freed[..]].concat();
        for (n, word) in free.iter().enumerate() {
            if free[..n].contains(word) {
                return Err(format!("the word {word} of the frame is free twice"));
            }
            if let Some(e) = values.iter().find(|e| e.home == *word) {
                return Err(format!("the word {word} is free and the home of {:?}", e.v));
            }
        }
        for (n, e) in values.iter().enumerate() {
            if values[..n].iter().any(|x| x.v == e.v) {
                return Err(format!("{:?} is there twice", e.v));
            }
            if self.left(e.v) == 0 {
                return Err(format!("{:?} is kept, and nobody uses it", e.v));
            }
            let At::Variable(var) = e.at else {
                continue;
            };
            if !self.may_be_there(e.v, var) {
                return Err(format!(
                    "{:?} is in the place of {var:?}, whose life doesn't have it there",
                    e.v
                ));
            }
            let together = |x: &&Entry| {
                matches!(x.at, At::Variable(other) if other != var
                    && self.kept(var).is_some()
                    && self.kept(other) == self.kept(var))
            };
            if let Some(x) = values[..n].iter().find(together) {
                return Err(format!("{:?} and {:?} are in one register", x.v, e.v));
            }
        }
        Ok(())
    }

    /// Whether the variable's life has the value in its place, or the variable shares no register
    /// in any loop and nobody asks for its life.
    #[cfg(test)]
    fn may_be_there(&self, v: Value, var: Variable) -> bool {
        self.places.has(v, var) || self.known.steady[var.index()]
    }

    /// What `step` did to a variable is so in the lives as well ([`Lives::have`](super::super::known::Lives::have)).
    #[cfg(test)]
    fn lives_are_right(
        &self,
        step: &Step,
        after: Option<usize>,
        block: Block,
    ) -> Result<(), Defect> {
        self.lives.have(self.f, step, |var| {
            let is = |e: &Entry| e.at == At::Variable(var) && self.left(e.v) > 0;
            let is_there = self.state.values.iter().any(is);
            !self.known.steady[var.index()] && (is_there || self.is_read_after(after, block, var))
        })
    }

    /// Each use the block counted ([`Making::count_uses`]) is done at its end.
    /// One that is not would have a block made later take the value for one
    /// that is still needed. Nothing is wrong with the code then, but that
    /// block keeps it, and may refuse to write over it ([`together`]).
    #[cfg(test)]
    fn all_uses_done(&self, block: Block) -> Result<(), Defect> {
        for at in self.f.steps_of(block).filter(|at| !self.known.idle[*at]) {
            let step = self.f.step(at).0;
            let mut left = None;
            step.each_use(|v| left = left.or((self.here[v.index()] > 0).then_some(v)));
            if let Some(v) = left {
                return Err(format!("step {at}, {step:?}: a use of {v:?} is never done"));
            }
        }
        Ok(())
    }

    /// How often the block uses each value, and which ones what comes behind
    /// it needs.
    fn count_uses(&mut self, block: Block) {
        self.stamp += 1;
        for at in self.f.steps_of(block).filter(|at| !self.known.idle[*at]) {
            self.f.step(at).0.each_use(|v| self.here[v.index()] += 1);
        }
        let (known, beyond, stamp) = (&self.known, &mut self.beyond, self.stamp);
        known.each_way(self.f, block, |to| {
            if known.from[to.index()] == Some(block) || known.rejoined[to.index()] {
                for v in &known.needs[to.index()] {
                    beyond[v.index()] = stamp;
                }
            }
        });
    }

    /// The register of the variable the next step writes what `step` makes
    /// to, where nobody needs what the variable was once `step` is done.
    fn wanted_by(&self, step: &Step, makes: &Range<u32>, after: Option<usize>) -> Option<Any> {
        let (Step::Op(_), Some(Step::Write(var, v))) = (step, after.map(|at| self.f.step(at).0))
        else {
            return None;
        };
        if v.index() != makes.start as usize {
            return None;
        }
        let r = self.kept(*var)?;
        let mut here = Vec::new();
        step.each_use(|v| here.push(v));
        let needed = |e: &Entry| {
            let own = here.iter().filter(|v| **v == e.v).count();
            e.at == At::Variable(*var) && self.left(e.v) as usize > own
        };
        (!self.state.values.iter().any(needed)).then_some(r)
    }

    /// From here on the registers are those of `to`'s region, and what is
    /// asked for from there on is where it is there.
    fn cross(&mut self, to: Block) -> Result<(), Defect> {
        let (old, new) = (self.region, self.regions.of[to.index()]);
        if old == new {
            return Ok(());
        }
        let (old, new) = (self.regions.all[old].clone(), self.regions.all[new].clone());
        let needed = |this: &Self, var: Variable| {
            let is = |e: &Entry| e.at == At::Variable(var) && this.left(e.v) > 0;
            this.known.is_live(to, var) || this.state.values.iter().any(is)
        };
        for (var, r) in &old.kept {
            if new.register(*var).is_none() && old.stale.contains(var) && needed(self, *var) {
                self.store_any(self.home_of_variable(*var), *r);
            }
        }
        let mut moves = Vec::new();
        let mut asked = 0u64;
        for (var, r) in &new.kept {
            if needed(self, *var) {
                // Of the variables that have one register there, one is
                // asked for at the most.
                if asked >> r & 1 != 0 {
                    let what = format!("{var:?} and another are asked for there");
                    return Err(together(what));
                }
                asked |= 1 << r;
                moves.push((*r, self.variable(*var)));
            }
        }
        // A value in a register that is a variable's from here on goes home.
        for (_, r) in &new.kept {
            self.give_up(*r);
        }
        self.moves(moves)?;
        self.state
            .variables
            .retain(|(var, _)| new.register(*var).is_none());
        self.region = self.regions.of[to.index()];
        Ok(())
    }

    fn jump(&mut self, to: To) {
        self.jumps.push((self.asm.words.len(), to));
        self.asm.b(0);
    }

    fn jump_if(&mut self, yes: Yes, to: To) {
        self.jumps.push((self.asm.words.len(), to));
        match yes {
            Yes::Flags(cc) => self.asm.b_if(cc, 0),
            Yes::Word(size, r, not_zero) => self.asm.cb(!not_zero, size, r, 0),
            Yes::Bit(r, bit, one) => self.asm.tb(!one, r, bit, 0),
        }
    }

    /// Where a jump from here, the end of `block`, to a block goes: past what
    /// lies between the two, where that block cannot do it itself.
    fn way(&mut self, block: Block, to: Block) -> To {
        if self.known.from[to.index()] == Some(block) {
            return To::Block(to);
        }
        if self.known.rejoined[to.index()] {
            if self.is_met(to) {
                return To::Block(to);
            }
            self.back.push((self.state.clone(), self.region, to));
            return To::Back(self.back.len() - 1);
        }
        match self.regions.of[to.index()] == self.region {
            true => To::Block(to),
            false => To::Across(self.region, to),
        }
    }

    /// Say where a block that is rejoined finds what it needs: where it is
    /// now, at the end of the first way in, if each other one can have it
    /// there. A home it was given before the ways parted is the same on all of
    /// them. Another one would be some other value's there, so what is in such
    /// a one comes to a register, or, where there is none left, to a home that
    /// nothing else has.
    fn settle(&mut self, to: Block) -> Result<State, Defect> {
        let needs = self.known.needs[to.index()].to_vec();
        let mut state = State {
            free: self.state.free.clone(),
            ..State::default()
        };
        for entry in &self.state.values {
            match entry.at {
                _ if !needs.contains(&entry.v) => {
                    if entry.home != 0 {
                        state.free.push(entry.home);
                    }
                }
                At::Register(r) => self.held |= 1 << r,
                _ => {}
            }
        }
        let parted = self.known.place[self.known.parted[to.index()].index()];
        for v in needs {
            let Some(n) = self.entry(v) else {
                // An argument that came on the stack lies there all along.
                match self.homes[v.index()] {
                    0 => return Err(format!("{v:?} is not known")),
                    _ => continue,
                }
            };
            let entry = self.state.values[n];
            let everywhere = entry.home != 0 && entry.since <= parted;
            let mut new = Entry::new(v, entry.at);
            if everywhere {
                (new.home, new.since) = (entry.home, entry.since);
            }
            match entry.at {
                At::Register(_) => {}
                At::Variable(var) if !self.known.is_changed(to, var) => {
                    // Nor was a variable written that has its register here.
                    let region = &self.regions.all[self.region];
                    let kept = region.register(var).filter(|r| region.shares(*r));
                    let shares = |x: &Variable| kept.is_some() && self.kept(*x) == kept;
                    if self.known.changed[to.index()].iter().any(shares) {
                        return Err(together(format!(
                            "{var:?} has it with a variable that one way wrote"
                        )));
                    }
                }
                // Its own home has it all along.
                At::Home if self.homes[v.index()] != 0 => continue,
                At::Home if everywhere => {}
                _ => {
                    let from = self.place(v)?;
                    let float = self.f.type_of(v) == Type::F64;
                    if self.has_one_left(float) {
                        let r = self.free(float)?;
                        self.move_any(r, from)?;
                        let n = self.entry(v).ok_or("a value that got lost")?;
                        self.state.values[n].at = At::Register(r);
                        self.state.count[r as usize] += 1;
                        new.at = At::Register(r);
                    } else {
                        new.home = self.room(1);
                        new.since = self.known.place[to.index()];
                        self.bring_home(new.home, from)?;
                        new.at = At::Home;
                    }
                }
            }
            if let At::Register(r) = new.at {
                state.count[r as usize] += 1;
            }
            state.values.push(new);
        }
        // A register that has a variable's word has it there too. A way aside
        // that had another use for the register loads it again.
        for (var, r) in &self.state.variables {
            let is_taken = state.variables.iter().any(|(_, x)| x == r);
            let is_free = state.count[*r as usize] == 0 && !is_taken;
            if is_free && self.known.is_live(to, *var) {
                state.variables.push((*var, *r));
                // The next block that this end leads to may ask for a register.
                self.held |= 1 << r;
            }
        }
        Ok(state)
    }

    /// Whether there is a register to write to that nothing holds on to.
    fn has_one_left(&self, float: bool) -> bool {
        let is = |r: Any| !self.held(r) && !self.is_kept(r);
        match float {
            true => FLOATS.iter().any(|d| is(any(*d))),
            false => GENERAL.iter().any(|r| is(r.0)),
        }
    }

    /// Write to a word of the frame what is there or elsewhere.
    fn bring_home(&mut self, at: i32, from: Place) -> Result<(), Defect> {
        let from = match from {
            Place::Mem(from) if from == self.home(at) => return Ok(()),
            Place::Mem(from) => {
                self.asm.load(Size::X, SPARE, from);
                Place::Reg(SPARE)
            }
            from => from,
        };
        self.put(self.home(at), Size::X, from)
    }

    /// Whether a block that is rejoined finds what it needs where it is now.
    fn is_met(&self, to: Block) -> bool {
        let fixed = self.fixed[to.index()].as_ref();
        self.region == self.regions.of[to.index()]
            && fixed.is_some_and(|fixed| {
                fixed.values.iter().all(|entry| match entry.at {
                    At::Register(r) => self.place(entry.v) == Ok(register(r)),
                    At::Home => self.is_home(entry),
                    At::Variable(_) => true,
                }) && fixed
                    .variables
                    .iter()
                    .all(|(var, r)| self.variable(*var) == register(*r))
            })
    }

    /// Bring what a block that is rejoined needs to where it finds it.
    fn meet(&mut self, to: Block) -> Result<(), Defect> {
        let fixed = self.fixed[to.index()].clone();
        let fixed = fixed.ok_or("a way back to a block that was not made")?;
        // First what is written home: its register may be another one's next.
        for entry in &fixed.values {
            if entry.at == At::Home && !self.is_home(entry) {
                let from = self.place(entry.v)?;
                self.bring_home(entry.home, from)?;
            }
        }
        let mut moves = Vec::new();
        for entry in &fixed.values {
            if let At::Register(r) = entry.at {
                moves.push((r, self.place(entry.v)?));
            }
        }
        for (var, r) in &fixed.variables {
            moves.push((*r, self.variable(*var)));
        }
        self.moves(moves)
    }

    /// Whether a value has the same home here.
    fn is_home(&self, there: &Entry) -> bool {
        let here = self.entry(there.v).map(|n| self.state.values[n].home);
        here == Some(there.home)
    }

    fn end(&mut self, block: Block, end: &End, next: Option<Block>) -> Result<(), Defect> {
        let end = self.going(end);
        let (mut yes, mut by) = (None, None);
        match &end {
            End::Jump(to, with) => self.pass(*to, with)?,
            End::Branch(c, ..) => yes = Some(self.yes(*c, true)?),
            End::Return(with) => return self.leave(block, with),
            End::Table(n, ..) => {
                by = Some(self.reg(*n)?);
                self.used(*n);
            }
        }
        // Moves from here on touch no flags, and what a jump asks of a
        // register it asks behind them: that one stays as it is.
        self.held = 0;
        if let Some(r) = by.or(yes.and_then(Yes::register)) {
            self.hold(r.0);
        }
        self.state.free.append(&mut self.freed);
        let mut on = Vec::new();
        end.each_way(|to| {
            if self.known.from[to.index()] == Some(block) && !on.contains(&to) {
                on.push(to);
            }
        });
        for to in &on {
            if self.known.rejoined[to.index()] {
                let state = self.settle(*to)?;
                self.fixed[to.index()] = Some(state.clone());
                self.there[to.index()] = Some((state, self.region));
            }
        }
        for to in on {
            if !self.known.rejoined[to.index()] {
                self.there[to.index()] = Some((self.state.clone(), self.region));
            }
        }
        let last = match (&end, yes, by) {
            (End::Jump(to, _), ..) => Some(*to),
            (End::Branch(_, then, other), Some(yes), _) => {
                Some(self.branch(yes, block, *then, *other, next))
            }
            (End::Table(_, default, to), _, Some(by)) => {
                self.by_table(by, block, *default, to);
                None
            }
            _ => None,
        };
        if let Some(to) = last {
            if self.known.from[to.index()] != Some(block) {
                self.held = 0;
                self.cross(to)?;
                if self.known.rejoined[to.index()] {
                    self.meet(to)?;
                }
            }
            if Some(to) != next {
                self.jump(To::Block(to));
            }
        }
        Ok(())
    }

    /// An end whose ways go past the blocks that only go on.
    fn going(&self, end: &End) -> End {
        let on = |to: &Block| self.known.goes(*to);
        match end {
            End::Jump(to, with) => End::Jump(on(to), with.clone()),
            End::Branch(c, then, other) => End::Branch(*c, on(then), on(other)),
            End::Table(n, default, to) => End::Table(*n, on(default), to.iter().map(on).collect()),
            End::Return(with) => End::Return(with.clone()),
        }
    }

    /// Jumps where the answer is yes, or where it is no; the block that is
    /// left, which is gone on in from here.
    ///
    /// Where neither lies next, the way back of a loop is the one that the question jumps, if
    /// there is nothing to be done on it: a jump less for each turn.
    fn branch(
        &mut self,
        yes: Yes,
        block: Block,
        then: Block,
        other: Block,
        next: Option<Block>,
    ) -> Block {
        let turns = |to: Block| {
            let is_one = self.known.goes_back(self.f, block, to);
            let is_there = !self.known.rejoined[to.index()] || self.is_met(to);
            is_one && self.regions.of[to.index()] == self.region && is_there
        };
        if Some(then) == next || Some(other) != next && turns(other) && !turns(then) {
            let to = self.way(block, other);
            self.jump_if(yes.otherwise(), to);
            return then;
        }
        let to = self.way(block, then);
        self.jump_if(yes, to);
        other
    }

    /// What a block takes goes to the homes of its parameters.
    fn pass(&mut self, to: Block, with: &[Value]) -> Result<(), Defect> {
        let takes = self.f.takes(to).to_vec();
        let mut moves = Vec::new();
        for (param, v) in takes.into_iter().zip(with) {
            if self.known.uses[param.index()] == 0 {
                self.used(*v);
                continue;
            }
            // Each is in hand before any is written: it may be one of them.
            let from = match self.place(*v)? {
                Place::Mem(_) if self.f.type_of(*v) == Type::F64 => Place::D(self.d(*v)?),
                Place::Mem(_) => Place::Reg(self.reg(*v)?),
                Place::Reg(r) => {
                    self.hold(r.0);
                    Place::Reg(r)
                }
                Place::D(d) => {
                    self.hold(any(d));
                    Place::D(d)
                }
                constant => constant,
            };
            moves.push((param, from, *v));
        }
        for (param, from, _) in &moves {
            let at = self.home_of(*param);
            self.put(self.home(at), Size::X, *from)?;
        }
        for (.., v) in moves {
            self.used(v);
        }
        Ok(())
    }

    /// The way of a table that the `i32` in `by` counts to: its distance
    /// from the table, which lies right behind the jump.
    fn by_table(&mut self, by: Reg, block: Block, default: Block, to: &[Block]) {
        self.asm.mov_w(SPARE, by);
        self.asm.cmp_i(Size::W, SPARE, to.len() as i64);
        let default = self.way(block, default);
        self.jump_if(Yes::Flags(Cc::Hs), default);
        let ways: Vec<To> = to.iter().map(|to| self.way(block, *to)).collect();
        self.asm.adr(super::SPARE, 16);
        self.asm.load_signed_by(SPARE, super::SPARE, SPARE);
        self.asm
            .alu(Alu::Add, Size::X, super::SPARE, super::SPARE, SPARE);
        self.asm.br(super::SPARE);
        self.tables.push((self.asm.words.len(), ways));
        self.asm.words.resize(self.asm.words.len() + to.len(), 0);
    }

    fn leave(&mut self, block: Block, with: &[Value]) -> Result<(), Defect> {
        let mut moves = Vec::new();
        let common = match self.f.signature.is_a_body {
            true => &BODIES.common[..],
            false => &[],
        };
        let (mut ints, mut floats) = ([0, 1].iter().chain(common), 0..2);
        for v in with {
            let to = match self.f.type_of(*v) {
                Type::F64 => floats.next().map(|n| any(D(n))),
                _ => ints.next().copied(),
            };
            moves.push((to.ok_or("more results than two")?, self.place(*v)?));
        }
        self.moves(moves)?;
        for v in with {
            self.used(*v);
        }
        // One way out for all, where it is long, and for whatever hardly
        // ever runs: a jump is one word of the three.
        let long = self.saved.len() > 1 || self.f.is_cold(block);
        if self.left_at.is_some() && long {
            self.jump(To::Out);
            return Ok(());
        }
        self.left_at.get_or_insert(self.asm.words.len());
        for (r, at) in self.saved.clone() {
            self.load_any(r, self.home(at));
        }
        self.asm.mov_sp(Reg::SP, Reg::FP);
        self.asm.pop_two(Reg::FP, Reg::LR, 16);
        self.asm.ret();
        Ok(())
    }

    /// All of these at once: what one is moved from may be what another is
    /// moved to.
    fn moves(&mut self, moves: Vec<(Any, Place)>) -> Result<(), Defect> {
        let from = |place: &Place| match place {
            Place::Reg(r) => Some(r.0),
            Place::D(d) => Some(any(*d)),
            _ => None,
        };
        let aside = |to: Any| if to >= 32 { any(SPARE_FLOAT) } else { SPARE.0 };
        for (to, place) in in_order(moves, from, register, aside) {
            self.move_any(to, place)?;
        }
        Ok(())
    }

    // ----- variables -------------------------------------------------------------

    fn read(&mut self, var: Variable, v: Value) -> Result<(), Defect> {
        if self.known.same[v.index()].is_some() {
            return Ok(());
        }
        let far = self.known.far[v.index()];
        self.state.values.push(Entry::new(v, At::Variable(var)));
        if far {
            let r = match self.f.type_of(v) {
                Type::F64 => any(self.d(v)?),
                _ => self.reg(v)?.0,
            };
            let at = self.home_of(v);
            self.store_any(self.home(at), r);
        }
        if self.left(v) == 0 {
            self.state.values.pop();
        }
        Ok(())
    }

    fn write(&mut self, var: Variable, v: Value) -> Result<(), Defect> {
        if self.variable_of(v) == Some(var) {
            self.used(v);
            return Ok(());
        }
        // What was read of it before and is still needed.
        let is = At::Variable(var);
        let older = |e: &Entry| e.at == is && self.left(e.v) > 0;
        let kept = self.kept(var);
        if self.state.values.iter().any(older) {
            let r = match self.variable(var) {
                Place::Reg(r) if kept.is_none() => r.0,
                Place::D(d) if kept.is_none() => any(d),
                from => {
                    // Not over what is written.
                    match self.place(v)? {
                        Place::Reg(r) => self.hold(r.0),
                        Place::D(d) => self.hold(any(d)),
                        _ => {}
                    }
                    let r = self.free(self.f.variables()[var.index()] == Type::F64)?;
                    self.move_any(r, from)?;
                    r
                }
            };
            self.hold(r);
            for entry in &mut self.state.values {
                if entry.at == is {
                    entry.at = At::Register(r);
                    self.state.count[r as usize] += 1;
                }
            }
        }
        if let Some(r) = kept {
            // Variables whose lives never meet may have this register
            // together (`flint::loops`). Then nothing of another one is in it
            // any more, but what is written now, where this is its last use.
            let last = self.left(v) == 1;
            let another = |e: &Entry| {
                let its = matches!(e.at, At::Variable(x) if x != var && self.kept(x) == Some(r));
                its && self.left(e.v) > 0 && !(e.v == v && last)
            };
            let shared = self.regions.all[self.region].shares(r);
            if shared && self.state.values.iter().any(another) {
                return Err(together(format!(
                    "{var:?} is written where a value of another variable is"
                )));
            }
            let from = self.place(v)?;
            if from != register(r) {
                self.move_any(r, from)?;
            } else if let Some(n) = self.entry(v).filter(|_| self.left(v) > 1) {
                // It was made there, and is the variable's word from here on.
                self.state.values[n].at = At::Variable(var);
                self.state.count[r as usize] -= 1;
            }
            self.used(v);
            return Ok(());
        }
        self.state.variables.retain(|(x, _)| *x != var);
        let from = match self.place(v)? {
            Place::Mem(_) if self.f.type_of(v) == Type::F64 => Place::D(self.d(v)?),
            Place::Mem(_) => Place::Reg(self.reg(v)?),
            from => from,
        };
        self.put(self.home_of_variable(var), Size::X, from)?;
        // The register has it too, for as long as that is not another
        // variable's own, which may be written to.
        match from {
            Place::Reg(r) if !self.is_kept(r.0) => self.state.variables.push((var, r.0)),
            Place::D(d) if !self.is_kept(any(d)) => self.state.variables.push((var, any(d))),
            _ => {}
        }
        self.used(v);
        Ok(())
    }

    // ----- questions ---------------------------------------------------------------

    /// How the machine says that `c` is not zero. A jump can ask a register
    /// (`jumps`), anything else asks the flags.
    fn yes(&mut self, c: Value, jumps: bool) -> Result<Yes, Defect> {
        match self.asked.take() {
            Some((v, asked)) if v == c => {
                self.used(c);
                self.ask(asked, jumps)
            }
            _ => {
                let ty = self.f.type_of(c);
                let r = self.reg(c)?;
                self.used(c);
                match (ty, jumps) {
                    (Type::F64, _) => Err("a float asked whether it is zero".to_string()),
                    // What lies above a byte says nothing.
                    (Type::I8, _) => {
                        self.asm.logic_i(Alu::Ands, Size::W, Reg::ZR, r, 0xff);
                        Ok(Yes::Flags(Cc::Ne))
                    }
                    (ty, true) => Ok(Yes::Word(wide(ty), r, true)),
                    (ty, false) => {
                        self.asm.cmp_i(wide(ty), r, 0);
                        Ok(Yes::Flags(Cc::Ne))
                    }
                }
            }
        }
    }

    /// The same of the flags alone.
    fn flags(&mut self, c: Value) -> Result<Cc, Defect> {
        match self.yes(c, false)? {
            Yes::Flags(cc) => Ok(cc),
            yes => Err(format!("{yes:?} where the flags are asked")),
        }
    }

    /// The machine says whether `asked` holds. The flags do still if it was asked just before, with
    /// nothing but choices since.
    fn ask(&mut self, asked: Asked, jumps: bool) -> Result<Yes, Defect> {
        let kept = self.kept.filter(|(was, ..)| *was == asked);
        if let Some((_, cc, _)) = kept.filter(|_| self.has_its_flags()) {
            match asked {
                Asked::Ints(_, x, y) | Asked::Floats(_, x, y) => {
                    self.used(x);
                    self.used(y);
                }
                Asked::IntAndConstant(_, x, _) => self.used(x),
                Asked::Answered(_) => {}
            }
            return Ok(Yes::Flags(cc));
        }
        let yes = self.ask_anew(asked, jumps)?;
        self.kept = match yes {
            Yes::Flags(cc) => Some((asked, cc, self.asm.words.len())),
            _ => None,
        };
        Ok(yes)
    }

    /// Whether the flags are those of the last question still.
    fn has_its_flags(&self) -> bool {
        self.kept
            .is_some_and(|(.., end)| end == self.asm.words.len())
    }

    /// Whatever was put into the code since `had` said so moves something, and no flag.
    fn keep_flags(&mut self, had: bool) {
        if let Some((.., end)) = self.kept.as_mut().filter(|_| had) {
            *end = self.asm.words.len();
        }
    }

    fn ask_anew(&mut self, asked: Asked, jumps: bool) -> Result<Yes, Defect> {
        match asked {
            Asked::Answered(cc) => Ok(Yes::Flags(cc)),
            Asked::IntAndConstant(how, x, n) => self.compare(how, x, n, jumps),
            Asked::Ints(how, x, y) => {
                if let Place::Int(n) = self.place(y)? {
                    self.used(y);
                    return self.compare(how, x, n, jumps);
                }
                if let Place::Int(n) = self.place(x)? {
                    self.used(x);
                    return self.compare(turned(how), y, n, jumps);
                }
                let ty = self.f.type_of(x);
                let (a, b) = (self.reg(x)?, self.reg(y)?);
                match ty {
                    // Both as wide as a comparison is, with what the question
                    // looks at above them.
                    Type::I8 => {
                        self.byte(SPARE, a, signed(how));
                        self.byte(super::SPARE, b, signed(how));
                        self.asm.cmp(Size::W, SPARE, super::SPARE);
                    }
                    ty => self.asm.cmp(wide(ty), a, b),
                }
                self.used(x);
                self.used(y);
                Ok(Yes::Flags(cc(how)))
            }
            Asked::Floats(how, x, y) => {
                let (a, b) = (self.d(x)?, self.d(y)?);
                self.asm.fcmp(a, b);
                self.used(x);
                self.used(y);
                // Each is no where one of the two is a NaN, but the two that
                // are yes there.
                Ok(Yes::Flags(match how {
                    FloatCC::Equal => Cc::Eq,
                    FloatCC::NotEqual => Cc::Ne,
                    FloatCC::LessThan => Cc::Mi,
                    FloatCC::LessThanOrEqual => Cc::Ls,
                    FloatCC::GreaterThan => Cc::Gt,
                    FloatCC::GreaterThanOrEqual => Cc::Ge,
                    FloatCC::Unordered => Cc::Vs,
                }))
            }
        }
    }

    /// `to` is the low byte of `from` in four bytes, with its sign above it
    /// or with zeros.
    fn byte(&mut self, to: Reg, from: Reg, signed: bool) {
        match signed {
            true => self.asm.sxtb(to, from),
            false => self.asm.uxtb(to, from),
        }
    }

    /// The answer of an int and a constant.
    fn compare(&mut self, how: IntCC, x: Value, n: i64, jumps: bool) -> Result<Yes, Defect> {
        let ty = self.f.type_of(x);
        let n = narrow(ty, n);
        let a = self.reg(x)?;
        self.used(x);
        if ty == Type::I8 {
            self.byte(SPARE, a, signed(how));
            let n = if signed(how) { n } else { n & 0xff };
            self.asm.cmp_i(Size::W, SPARE, n);
            return Ok(Yes::Flags(cc(how)));
        }
        let size = wide(ty);
        let top = if size == Size::X { 63 } else { 31 };
        // A jump asks the register itself whether it is zero, or below it.
        match (how, n == 0 && jumps) {
            (IntCC::Equal, true) => Ok(Yes::Word(size, a, false)),
            (IntCC::NotEqual, true) => Ok(Yes::Word(size, a, true)),
            (IntCC::SignedLessThan, true) => Ok(Yes::Bit(a, top, true)),
            (IntCC::SignedGreaterThanOrEqual, true) => Ok(Yes::Bit(a, top, false)),
            _ => {
                self.asm.cmp_i(size, a, n);
                Ok(Yes::Flags(cc(how)))
            }
        }
    }

    /// A question: left for the step that asks it, where that is the next
    /// one, or a value of its own.
    fn question(&mut self, v: Value, asked: Asked, after: Option<usize>) -> Result<(), Defect> {
        let next = after.map(|at| self.f.step(at).0);
        let is_next = match next {
            Some(Step::End(End::Branch(c, ..))) => *c == v,
            Some(Step::Op(Op::Select(c, ..))) => *c == v,
            _ => false,
        };
        if is_next && self.known.uses[v.index()] == 1 {
            self.asked = Some((v, asked));
            return Ok(());
        }
        let Yes::Flags(cc) = self.ask(asked, false)? else {
            return Err("a question whose answer is no flag".to_string());
        };
        // Nothing from here on touches the flags.
        let to = self.target()?;
        self.asm.cset(to, cc);
        self.make(v, to.0);
        Ok(())
    }

    // ----- operations ----------------------------------------------------------------

    /// Whether a value is a constant.
    fn is_constant(&self, v: Value) -> bool {
        matches!(self.known.same[v.index()], Some(Same::Int(_)))
    }

    fn op(
        &mut self,
        op: &Op,
        makes: Range<u32>,
        (block, after): (Block, Option<usize>),
    ) -> Result<(), Defect> {
        let v = value(makes.start);
        match op {
            Op::Int(..) | Op::Float(_) => {}
            Op::IntOp(IntOp::Div | IntOp::Rem, x, y) => {
                let to = self.divide(*x, *y, matches!(op, Op::IntOp(IntOp::Div, ..)))?;
                self.make(v, to.0);
            }
            Op::IntOp(op, x, y) => {
                // A constant goes last, where it does not matter to the
                // result which of the two does.
                let (x, y) = match *op != IntOp::Sub && self.is_constant(*x) {
                    true => (*y, *x),
                    false => (*x, *y),
                };
                let a = self.reg(x)?;
                let with = self.operand(y)?;
                self.used(x);
                self.used(y);
                let to = self.target()?;
                match (op, with) {
                    (IntOp::Add, Place::Int(n)) => self.asm.add_i(to, a, n),
                    (IntOp::Sub, Place::Int(n)) => self.asm.add_i(to, a, n.wrapping_neg()),
                    (IntOp::And, Place::Int(n)) => {
                        self.asm.logic_i(Alu::And, Size::X, to, a, n as u64);
                    }
                    (_, Place::Int(n)) => self.asm.logic_i(Alu::Orr, Size::X, to, a, n as u64),
                    (op, Place::Reg(b)) => {
                        let op = match op {
                            IntOp::Add => Alu::Add,
                            IntOp::Sub => Alu::Sub,
                            IntOp::And => Alu::And,
                            _ => Alu::Orr,
                        };
                        self.asm.alu(op, Size::X, to, a, b);
                    }
                    _ => return Err("an int put together with a float".to_string()),
                }
                self.make(v, to.0);
            }
            Op::IntImmOp(op, x, n) => {
                let to = self.with_constant(*op, *x, *n)?;
                self.make(v, to.0);
            }
            Op::IntNeg(x) => {
                let from = self.reg(*x)?;
                self.used(*x);
                let to = self.target()?;
                self.asm.neg(to, from);
                self.make(v, to.0);
            }
            Op::Checked(op, x, y) => {
                let turns = matches!(op, CheckedOp::Add | CheckedOp::Mul);
                let (x, y) = match turns && self.is_constant(*x) {
                    true => (*y, *x),
                    false => (*x, *y),
                };
                let a = self.reg(x)?;
                let with = self.operand(y)?;
                self.used(x);
                self.used(y);
                let to = self.target()?;
                let over = self.checked(*op, to, a, with)?;
                self.make(v, to.0);
                let is_over = value(makes.start + 1);
                if self.known.uses[is_over.index()] > 0 {
                    // To write a variable touches no flags.
                    let end = self.f.steps_of(block).end;
                    let next = after.and_then(|at| {
                        let mut left = (at..end).filter(|at| !self.known.idle[*at]);
                        left.find(|at| !matches!(self.f.step(*at).0, Step::Write(..)))
                    });
                    self.question(is_over, Asked::Answered(over), next)?;
                }
            }
            Op::FloatOp(op, x, y) => {
                let (a, b) = (self.d(*x)?, self.d(*y)?);
                self.used(*x);
                self.used(*y);
                let to = self.target_d()?;
                let op = match op {
                    FloatOp::Add => Fop::Add,
                    FloatOp::Sub => Fop::Sub,
                    FloatOp::Mul => Fop::Mul,
                    FloatOp::Div => Fop::Div,
                };
                self.asm.fop(op, to, a, b);
                self.make(v, any(to));
            }
            Op::Sqrt(x) | Op::FloatNeg(x) => {
                let from = self.d(*x)?;
                self.used(*x);
                let to = self.target_d()?;
                match op {
                    Op::Sqrt(_) => self.asm.fsqrt(to, from),
                    _ => self.asm.fneg(to, from),
                }
                self.make(v, any(to));
            }
            Op::IntCmp(how, x, y) => self.question(v, Asked::Ints(*how, *x, *y), after)?,
            Op::IntCmpImm(how, x, n) => {
                self.question(v, Asked::IntAndConstant(*how, *x, *n), after)?;
            }
            Op::FloatCmp(how, x, y) => self.question(v, Asked::Floats(*how, *x, *y), after)?,
            Op::ToInt(x) => {
                let from = self.d(*x)?;
                self.used(*x);
                let to = self.target()?;
                self.asm.int_of(to, from);
                self.make(v, to.0);
            }
            Op::ToFloat(x) => {
                let from = self.reg(*x)?;
                self.used(*x);
                let to = self.target_d()?;
                self.asm.float_of(to, from);
                self.make(v, any(to));
            }
            Op::Bits(Type::F64, x) => {
                let from = self.anywhere(*x)?;
                self.used(*x);
                let to = self.target_d()?;
                match from {
                    Place::Mem(at) => self.asm.fload(to, at),
                    Place::Reg(r) => self.asm.fbits(to, r),
                    Place::Int(n) => self.asm.float(to, n as u64),
                    _ => return Err("the bits of a float as a float".to_string()),
                }
                self.make(v, any(to));
            }
            Op::Bits(_, x) => {
                let from = self.anywhere(*x)?;
                self.used(*x);
                let to = self.target()?;
                match from {
                    Place::D(d) => self.asm.bits(to, d),
                    Place::Mem(at) => self.asm.load(Size::X, to, at),
                    Place::Float(bits) => self.asm.constant(to, bits),
                    _ => return Err("the bits of an int as an int".to_string()),
                }
                self.make(v, to.0);
            }
            Op::Widen(_, x) => {
                let narrow = self.f.type_of(*x);
                let from = self.anywhere(*x)?;
                self.used(*x);
                let to = self.target()?;
                match (from, narrow) {
                    (Place::Reg(r), Type::I8) => self.asm.uxtb(to, r),
                    (Place::Reg(r), _) => self.asm.mov_w(to, r),
                    (Place::Mem(at), Type::I8) => self.asm.load(Size::B, to, at),
                    (Place::Mem(at), _) => self.asm.load(Size::W, to, at),
                    (Place::Int(n), Type::I8) => self.asm.constant(to, u64::from(n as u8)),
                    (Place::Int(n), _) => self.asm.constant(to, u64::from(n as u32)),
                    _ => return Err("a float made wider".to_string()),
                }
                self.make(v, to.0);
            }
            Op::Narrow(_, x) => {
                // The same word: what lies above a narrow int says nothing.
                match self.variable_of(*x) {
                    Some(var) => self.read(var, v)?,
                    None => {
                        let from = self.reg(*x)?;
                        self.make(v, from.0);
                    }
                }
                self.used(*x);
            }
            Op::Select(c, x, y) => self.select(v, *c, *x, *y)?,
            Op::LoadBy(..) | Op::AddTo(..) | Op::AddToCmp(..) => {
                return Err("what only x86-64 says".to_string());
            }
            Op::Load(ty, at, on) => {
                let from = Mem::at(self.reg(*at)?, *on);
                self.used(*at);
                if *ty == Type::F64 {
                    let to = self.target_d()?;
                    self.asm.fload(to, from);
                    self.make(v, any(to));
                    return Ok(());
                }
                let to = self.target()?;
                self.asm.load(size(*ty), to, from);
                self.make(v, to.0);
            }
            Op::Load16(at, on) | Op::Load32(at, on) => {
                let from = Mem::at(self.reg(*at)?, *on);
                self.used(*at);
                let to = self.target()?;
                match op {
                    Op::Load16(..) => self.asm.load(Size::H, to, from),
                    _ => self.asm.load(Size::W, to, from),
                }
                self.make(v, to.0);
            }
            Op::Store(x, at, on) => {
                let to = Mem::at(self.reg(*at)?, *on);
                let from = self.in_hand(*x)?;
                self.put(to, size(self.f.type_of(*x)), from)?;
                self.used(*x);
                self.used(*at);
            }
            Op::HandBack(steps, ctx) => {
                // They are in their register, and stay there.
                self.used(*steps);
                self.used(*ctx);
            }
            Op::SlotLoad(slot, on) => {
                let to = self.target()?;
                self.asm.load(Size::X, to, self.in_slot(*slot, *on));
                self.make(v, to.0);
            }
            Op::SlotStore(x, slot, on) => {
                let from = self.in_hand(*x)?;
                self.put(self.in_slot(*slot, *on), Size::X, from)?;
                self.used(*x);
            }
            Op::Call(func, with) => {
                let (callee, sig) = self.f.callees()[func.index()];
                let sig = self.f.signatures()[sig.index()].clone();
                self.call(Target::Function(callee), &sig, with, makes, (block, after))?;
            }
            Op::CallAt(sig, at, with) => {
                let sig = self.f.signatures()[sig.index()].clone();
                self.call(Target::At(*at), &sig, with, makes, (block, after))?;
            }
        }
        Ok(())
    }

    /// Where a value is that is written to memory: a register or a constant.
    fn in_hand(&mut self, v: Value) -> Result<Place, Defect> {
        match self.place(v)? {
            Place::Int(n) => Ok(Place::Int(n)),
            Place::Float(n) => Ok(Place::Float(n)),
            _ if self.f.type_of(v) == Type::F64 => self.d(v).map(Place::D),
            _ => self.reg(v).map(Place::Reg),
        }
    }

    /// `to = a op with`, and which flag says that this is not the result.
    /// `to` may be one of the two.
    fn checked(&mut self, op: CheckedOp, to: Reg, a: Reg, with: Place) -> Result<Cc, Defect> {
        // What is added, where an instruction can hold it.
        let added = match (op, with) {
            (CheckedOp::Add, Place::Int(n)) => Some(n),
            (CheckedOp::Sub | CheckedOp::Take, Place::Int(n)) => n.checked_neg(),
            _ => None,
        };
        // The sign and an overflow say together what a comparison would.
        let over = match op {
            CheckedOp::Take => Cc::Lt,
            CheckedOp::Add | CheckedOp::Sub | CheckedOp::Mul => Cc::Vs,
        };
        if let Some(n) = added.filter(|n| n.unsigned_abs() < 4096) {
            // To take away what it is below zero overflows where adding it
            // does.
            let op = if n < 0 { Alu::Subs } else { Alu::Adds };
            self.asm
                .alu_i(op, Size::X, to, a, n.unsigned_abs() as u32, false);
            return Ok(over);
        }
        let b = match with {
            Place::Reg(b) => b,
            Place::Int(n) => {
                self.asm.constant(super::SPARE, n as u64);
                super::SPARE
            }
            _ => return Err("an int put together with a float".to_string()),
        };
        match op {
            CheckedOp::Add => self.asm.alu(Alu::Adds, Size::X, to, a, b),
            CheckedOp::Sub | CheckedOp::Take => self.asm.alu(Alu::Subs, Size::X, to, a, b),
            // The product's upper half is its sign all over where it is one
            // word's.
            CheckedOp::Mul => {
                self.asm.smulh(SPARE, a, b);
                self.asm.madd(to, a, b, Reg::ZR);
                let sign = (Shift::Asr, 63);
                self.asm
                    .alu_moved(Alu::Subs, Size::X, Reg::ZR, SPARE, to, sign);
                return Ok(Cc::Ne);
            }
        }
        Ok(over)
    }

    /// An int and a constant: the register the result is in.
    fn with_constant(&mut self, op: IntImmOp, x: Value, n: i64) -> Result<Reg, Defect> {
        let n = narrow(self.f.type_of(x), n);
        let a = self.reg(x)?;
        self.used(x);
        let to = self.target()?;
        match op {
            IntImmOp::Add => self.asm.add_i(to, a, n),
            IntImmOp::Mul if n > 0 && n.count_ones() == 1 => {
                self.asm.lsl_i(to, a, n.trailing_zeros() as u8);
            }
            // One more than a power of two: the int, and the int moved up.
            IntImmOp::Mul if n > 2 && (n - 1).count_ones() == 1 => {
                let up = (Shift::Lsl, (n - 1).trailing_zeros() as u8);
                self.asm.alu_moved(Alu::Add, Size::X, to, a, a, up);
            }
            IntImmOp::Mul => {
                self.asm.constant(SPARE, n as u64);
                self.asm.madd(to, a, SPARE, Reg::ZR);
            }
            IntImmOp::Or => self.asm.logic_i(Alu::Orr, Size::X, to, a, n as u64),
            IntImmOp::Xor => self.asm.logic_i(Alu::Eor, Size::X, to, a, n as u64),
            IntImmOp::ShiftDown => self.asm.lsr_i(to, a, (n & 63) as u8),
        }
        Ok(to)
    }

    /// The quotient or what is left of it. The machine's division stops for
    /// nothing, so what the IR stops for is asked first: a divisor of zero,
    /// and the least int by -1. A divisor that is known is not asked what it
    /// is not.
    fn divide(&mut self, x: Value, y: Value, whole: bool) -> Result<Reg, Defect> {
        let known = match self.place(y)? {
            Place::Int(by) => Some(by),
            _ => None,
        };
        if let Some(by) = known.filter(|by| *by != 0 && *by != -1) {
            self.used(y);
            return self.divide_by(x, by, whole);
        }
        let (a, b) = (self.reg(x)?, self.reg(y)?);
        self.used(x);
        self.used(y);
        if known.is_none_or(|by| by == 0) {
            self.jump_if(Yes::Word(Size::X, b, false), To::Stop(BY_ZERO));
            self.faults.push(Fault::DivisionByZero);
        }
        if known.is_none_or(|by| by == -1) {
            // One less than the least int is none, and that alone
            // overflows.
            self.asm.cmp_i(Size::X, b, -1);
            self.asm.ccmp_i(Size::X, a, 1, 0, Cc::Eq);
            self.jump_if(Yes::Flags(Cc::Vs), To::Stop(LEAST_BY_MINUS_ONE));
            self.faults.push(Fault::DivisionOverflow);
        }
        let to = self.target()?;
        match whole {
            true => self.asm.sdiv(to, a, b),
            false => {
                self.asm.sdiv(SPARE, a, b);
                self.asm.msub(to, SPARE, b, a);
            }
        }
        Ok(to)
    }

    /// By a constant that is neither 0 nor -1, for which nothing stops the
    /// machine: a power of two by moving bits, and any other by a product,
    /// whose upper half says how often it goes (Granlund and Montgomery; the
    /// number is found as Warren does, [`reciprocal`]). A division takes
    /// several times as long.
    fn divide_by(&mut self, x: Value, by: i64, whole: bool) -> Result<Reg, Defect> {
        let a = self.reg(x)?;
        self.used(x);
        // It may be `a`: it is written last.
        let to = self.target()?;
        let size = by.unsigned_abs();
        if size.is_power_of_two() {
            let power = size.trailing_zeros() as u8;
            if power == 0 {
                match whole {
                    true => self.asm.mov(to, a),
                    false => self.asm.constant(to, 0),
                }
                return Ok(to);
            }
            // One below zero is moved up first, so that what is cut off is
            // towards zero.
            self.asm.asr_i(SPARE, a, 63);
            let up = (Shift::Lsr, 64 - power);
            self.asm.alu_moved(Alu::Add, Size::X, SPARE, a, SPARE, up);
            match (whole, by < 0) {
                (true, false) => self.asm.asr_i(to, SPARE, power),
                (true, true) => {
                    let down = (Shift::Asr, power);
                    self.asm
                        .alu_moved(Alu::Sub, Size::X, to, Reg::ZR, SPARE, down);
                }
                (false, _) => {
                    let whole = (size as i64).wrapping_neg() as u64;
                    self.asm.logic_i(Alu::And, Size::X, SPARE, SPARE, whole);
                    self.asm.alu(Alu::Sub, Size::X, to, a, SPARE);
                }
            }
            return Ok(to);
        }
        let (times, shift) = reciprocal(by);
        self.asm.constant(super::SPARE, times as u64);
        self.asm.smulh(SPARE, a, super::SPARE);
        if by > 0 && times < 0 {
            self.asm.alu(Alu::Add, Size::X, SPARE, SPARE, a);
        } else if by < 0 && times > 0 {
            self.asm.alu(Alu::Sub, Size::X, SPARE, SPARE, a);
        }
        if shift > 0 {
            self.asm.asr_i(SPARE, SPARE, shift);
        }
        // Towards zero: one more where it is below.
        let sign = (Shift::Lsr, 63);
        if whole {
            self.asm
                .alu_moved(Alu::Add, Size::X, to, SPARE, SPARE, sign);
            return Ok(to);
        }
        self.asm
            .alu_moved(Alu::Add, Size::X, SPARE, SPARE, SPARE, sign);
        self.asm.constant(super::SPARE, by as u64);
        self.asm.msub(to, SPARE, super::SPARE, a);
        Ok(to)
    }

    /// One of two, by what the flags say.
    fn select(&mut self, v: Value, c: Value, x: Value, y: Value) -> Result<(), Defect> {
        let had = self.has_its_flags();
        if self.f.type_of(v) == Type::F64 {
            let (a, b) = (self.d(x)?, self.d(y)?);
            self.keep_flags(had);
            let cc = self.flags(c)?;
            let had = self.has_its_flags();
            self.used(x);
            self.used(y);
            let to = self.target_d()?;
            self.asm.fcsel(cc, to, a, b);
            self.keep_flags(had);
            self.make(v, any(to));
            return Ok(());
        }
        let (a, b) = (self.reg(x)?, self.reg(y)?);
        self.keep_flags(had);
        let cc = self.flags(c)?;
        let had = self.has_its_flags();
        self.used(x);
        self.used(y);
        // Nothing from here on touches the flags.
        let to = self.target()?;
        self.asm.csel(Size::X, cc, to, a, b);
        self.keep_flags(had);
        self.make(v, to.0);
        Ok(())
    }

    // ----- calls ---------------------------------------------------------------------

    /// Whether what the variable holds is asked for by the block's steps from
    /// `after` on, or behind the block.
    fn needed_after(&self, after: Option<usize>, block: Block, var: Variable) -> bool {
        let is = |e: &Entry| e.at == At::Variable(var) && self.left(e.v) > 0;
        self.state.values.iter().any(is) || self.is_read_after(after, block, var)
    }

    /// The same without the values that are its word already.
    fn is_read_after(&self, after: Option<usize>, block: Block, var: Variable) -> bool {
        if self.known.steady[var.index()] {
            return true;
        }
        let rest = after.map_or(0..0, |at| at..self.f.steps_of(block).end);
        for at in rest.filter(|at| !self.known.idle[*at]) {
            match self.f.step(at).0 {
                Step::Read(x) if *x == var => return true,
                Step::Write(x, _) if *x == var => return false,
                _ => {}
            }
        }
        let mut behind = false;
        self.known
            .each_way(self.f, block, |to| behind |= self.known.is_live(to, var));
        behind
    }

    fn call(
        &mut self,
        target: Target,
        sig: &Signature,
        with: &[Value],
        makes: Range<u32>,
        (block, after): (Block, Option<usize>),
    ) -> Result<(), Defect> {
        // Where each argument goes: a register, or a word at the stack's top.
        let ints: Vec<Any> = match sig.is_a_body {
            true => [&BODIES.common[..], BODIES.words].concat(),
            false => (0..ARGUMENTS).collect(),
        };
        let (mut ints, mut floats, mut above) = (ints.into_iter(), 0..ARGUMENTS, 0);
        let (mut moves, mut pushed) = (Vec::new(), Vec::new());
        // Of the registers of what bodies have in common, those that another word is in behind the
        // call than now: the steps' always is, and one of the others where the call is given
        // something else than what lies there.
        let mut others = 0u64;
        if sig.is_a_body {
            for (n, r) in BODIES.common.into_iter().enumerate() {
                if n == COMMON_STEPS || self.place(with[n])? != register(r) {
                    others |= 1 << r;
                }
            }
        }
        for v in with {
            let register = match self.f.type_of(*v) {
                Type::F64 => floats.next().map(|n| any(D(n))),
                _ => ints.next(),
            };
            let from = self.place(*v)?;
            match register {
                Some(r) => moves.push((r, from)),
                None => {
                    pushed.push((Mem::at(Reg::SP, above), from));
                    above += 8;
                }
            }
        }
        if above > self.out {
            return Err("more arguments than its signature has".to_string());
        }
        if let Target::At(at) = target {
            moves.push((CALLED.0, self.place(at)?));
        }
        for (to, from) in pushed {
            let from = match from {
                Place::Mem(at) => {
                    self.asm.load(Size::X, SPARE, at);
                    Place::Reg(SPARE)
                }
                from => from,
            };
            self.put(to, Size::X, from)?;
        }

        // What is needed after it goes home before anything is moved.
        with.iter().for_each(|v| self.used(*v));
        if let Target::At(at) = target {
            self.used(at);
        }
        match sig.keeps_registers {
            true => moves.iter().for_each(|(to, _)| self.give_up(*to)),
            false => {
                let all = GENERAL.map(|r| r.0).into_iter().chain(FLOATS.map(any));
                all.for_each(|r| self.give_up(r));
            }
        }
        if sig.is_a_body {
            self.older_steps_go_home();
        }
        // A variable whose register the call may use goes home for it.
        let mut back = Vec::new();
        if !sig.keeps_registers {
            let region = &self.regions.all[self.region];
            for (var, r) in region.kept.clone() {
                let kept = MACHINE.kept.contains(&r) || MACHINE.float_kept.contains(&r);
                if kept && others >> r & 1 == 0 || !self.needed_after(after, block, var) {
                    continue;
                }
                let at = self.home_of_variable(var);
                if self.regions.all[self.region].stale.contains(&var) {
                    self.store_any(at, r);
                }
                back.push((r, at));
            }
        }
        self.moves(moves)?;
        if sig.is_a_body {
            self.further_on(sig.further);
        }
        match target {
            Target::At(_) => self.asm.blr(CALLED),
            Target::Function(to) => {
                // A body is gone into behind its door. That's the address that a function's row
                // has, too.
                let on = if sig.is_a_body { DOOR as i64 } else { 0 };
                let offset = self.asm.words.len() as u32;
                self.asm.bl(on);
                self.calls.push(Call { offset, to });
            }
        }
        if sig.is_a_body {
            // Not where another variable's word comes back to the register, and nobody asks for
            // what is there.
            let first = makes.end - COMMON as u32;
            let mut less = sig.further.map(|n| -n);
            for (n, r) in BODIES.common.into_iter().enumerate() {
                let is_wanted = self.is_wanted(value(first + n as u32));
                if n != COMMON_STEPS && others >> r & 1 != 0 && !is_wanted {
                    less[n] = 0;
                }
            }
            self.further_on(less);
            self.common_words(makes.clone(), after)?;
        }
        for (r, from) in back {
            self.load_any(r, from);
        }
        let (mut ints, mut floats) = (0..2, 0..2);
        for (n, ty) in makes.zip(&sig.returns).take(2) {
            let r = match ty {
                Type::F64 => floats.next().map(|n| any(D(n))),
                _ => ints.next(),
            };
            self.make(value(n), r.ok_or("more results than two")?);
        }
        Ok(())
    }

    /// What bodies have in common is so much more from here on, each in its register.
    fn further_on(&mut self, more: [i32; COMMON]) {
        for (r, more) in BODIES.common.into_iter().zip(more) {
            if more != 0 {
                self.asm.add_i(Reg(r), Reg(r), more.into());
            }
        }
    }

    /// What was read of the steps' variable goes home where somebody still asks for it behind the
    /// call of a body: other steps are in the register then.
    fn older_steps_go_home(&mut self) {
        let steps = BODIES.common[COMMON_STEPS];
        for n in 0..self.state.values.len() {
            let entry = self.state.values[n];
            let its = matches!(entry.at, At::Variable(var) if self.kept(var) == Some(steps));
            if !its || self.left(entry.v) == 0 {
                continue;
            }
            self.state.values[n].at = At::Home;
            if entry.home == 0 && self.homes[entry.v.index()] == 0 {
                let at = self.room(1);
                self.store_any(self.home(at), steps);
                self.state.values[n].home = at;
                self.state.values[n].since = self.now;
            }
        }
    }

    /// Whether anybody asks for the value from here on, in this block or in another.
    fn is_wanted(&self, v: Value) -> bool {
        self.left(v) > 0 || self.known.far[v.index()] && self.known.uses[v.index()] > 0
    }

    /// What a body that was called gives back of what all of them have in common: those of the
    /// values that somebody asks for. The variables' own registers are needed for the variables, so
    /// each goes home, but the steps if they are written to theirs next.
    fn common_words(&mut self, makes: Range<u32>, after: Option<usize>) -> Result<(), Defect> {
        let first = makes.end - COMMON as u32;
        for (n, r) in BODIES.common.into_iter().enumerate() {
            let v = value(first + n as u32);
            let is_next = |at: usize| match self.f.step(at).0 {
                Step::Write(var, x) => *x == v && self.kept(*var) == Some(r),
                _ => false,
            };
            if !self.is_wanted(v) {
                continue;
            }
            if n == COMMON_STEPS && after.is_some_and(is_next) {
                self.make(v, r);
                continue;
            }
            let at = self.home_of(v);
            self.store_any(self.home(at), r);
            if self.left(v) > 0 {
                self.state.values.push(Entry::new(v, At::Home));
            }
        }
        Ok(())
    }
}

fn register(r: Any) -> Place {
    match r {
        0..=31 => Place::Reg(Reg(r)),
        _ => Place::D(D(r - 32)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::random;

    #[test]
    fn each_register_has_one_use_and_the_systems_has_none() {
        let general: Vec<Any> = GENERAL.iter().map(|r| r.0).collect();
        let floats: Vec<Any> = FLOATS.iter().map(|d| any(*d)).collect();
        // A variable's register that a call may use is one of the values',
        // and one that it leaves is not.
        assert!(MACHINE.lost.iter().all(|r| general.contains(r)));
        assert!(MACHINE.float_lost.iter().all(|r| floats.contains(r)));
        assert!(MACHINE.kept.iter().all(|r| !general.contains(r)));
        assert!(MACHINE.float_kept.iter().all(|r| !floats.contains(r)));
        // The convention: `x19` to `x28` and `d8` to `d15` are the caller's.
        assert!(MACHINE.kept.iter().all(|r| (19..=28).contains(r)));
        assert!(MACHINE.float_kept.iter().all(|r| (40..=47).contains(r)));
        assert!(general.iter().all(|r| *r < 16));
        assert!(floats.iter().all(|r| !(40..=47).contains(r) && *r < 64));
        // Nothing lives where one instruction has its own, in the frame
        // record's registers, or in the system's `x18`.
        let own = [SPARE.0, super::super::SPARE.0, any(SPARE_FLOAT)];
        let none = [18, Reg::FP.0, Reg::LR.0, 31];
        let all = [&general[..], &floats, MACHINE.kept, MACHINE.float_kept].concat();
        assert!(all.iter().all(|r| !own.contains(r) && !none.contains(r)));
        assert!(own.iter().all(|r| !none.contains(r)));
        assert_ne!(SPARE, super::super::SPARE);
        // Each once.
        let mut once = all.clone();
        once.sort_unstable();
        once.dedup();
        assert_eq!(once.len(), all.len());
        // A function's address is in no argument's register, and in no
        // variable's.
        assert!(CALLED.0 >= ARGUMENTS && general.contains(&CALLED.0));
        assert!(!MACHINE.lost.contains(&CALLED.0));
    }

    /// Whatever machine the tests run on, a random function has code here:
    /// nothing in it is nowhere, every jump reaches, every call waits to be
    /// told its function, and the stack stays sixteen bytes round. What the
    /// code does is held to the interpreter where it can run
    /// ([`crate::ir`]'s tests).
    #[test]
    fn random_functions_have_code() {
        let (mut bytes, mut calls, mut stops) = (0, 0, 0);
        for seed in 0..1500 {
            for (n, f) in random::unit(seed).iter().enumerate() {
                let made = made(f, true);
                let made = made.unwrap_or_else(|what| panic!("unit {seed}, {n}: {what}"));
                assert_eq!(made.code.len() % 4, 0);
                assert_eq!(made.frame_bytes % 16, 0);
                assert!(made.stray.is_empty());
                let word = |at: usize| u32::from_le_bytes(*made.code[at..].first_chunk().unwrap());
                // The frame record first.
                assert_eq!((word(0), word(4)), (0xa9bf_7bfd, 0x9100_03fd));
                for call in &made.calls {
                    // Of a function at its beginning, and of a body behind its door.
                    let on = word(call.offset as usize) ^ 0x9400_0000;
                    assert!(on == 0 || on == DOOR as u32 / 4, "{on:#x}");
                }
                bytes += made.code.len();
                calls += made.calls.len();
                stops += made.faults.len();
            }
        }
        println!("{bytes} bytes, {calls} calls by name, {stops} ways to stop");
        assert!(calls > 100 && stops > 100, "{calls}, {stops}");
    }
}
