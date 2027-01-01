// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! x86-64's code for a function, in one pass from its first block to its
//! last (decision 0011, section 4).
//!
//! **Where things are.** A value lives in a register for as long as what the
//! registers hold is known: from its making on along every block that has one
//! way in ([`Known::from`]). Behind a block that two ways lead to nothing is
//! known, and a value used there has a home as well, a word of the frame
//! ([`Known::far`]). A variable always has one. What is loaded of it stays in
//! its register for as long as that is known, so that it is not loaded twice.
//!
//! **A variable's home may be behind.** What is written to a variable stays in
//! the register it is in ([`Word`]). It goes home where that register is
//! needed for something else or a call may use it, and on a way to a block
//! where nothing is known: there every variable that is asked for is at home.
//! What is written over before that, or asked for no more, is never stored.
//!
//! **A way aside costs the way that runs nothing.** Most of what cig does is
//! a question and a cold block for the answer that hardly ever comes, which
//! goes on behind it. There the warm way says where the values are, and the
//! cold one, before it goes on, brings them there ([`Known::rejoined`]). The
//! same goes for every block whose ways all come from where the same was
//! known: the first says it, and the others follow.
//!
//! **A loop's variables.** Before all that, each loop has given registers of
//! its own to the variables it uses most ([`super::loops`]). There a variable
//! is its register, and its home may be behind. On a way from one region to
//! another the variables that are still asked for go to where they are
//! there: at the end of the block it leaves, at the start of the one it leads
//! to, or, where neither is that way's alone, in a few instructions of its
//! own that lie aside.
//!
//! **The caller's registers.** A call leaves five registers as they were, so
//! they are the caller's. Each is borrowed where it is needed: what the caller
//! had in it goes home there, and is brought back where the function returns.
//! A loop needs those that its variables have, from before its first turn on.
//! Code that runs in no loop borrows one where the other eight run out, if
//! what would be given up for it costs as much, a store and a load
//! ([`Making::given_up`]). How many are borrowed is part of what is known, so
//! a way that needs none saves none, and a way out brings back those alone
//! that were borrowed on the way to it. A block where nothing is known has a
//! number of its own ([`Lent::levels`]).
//!
//! **What is given up** where registers run out is what the way that runs asks
//! for last ([`super::later`]).
//!
//! **What is not done.** A constant is part of the instruction that uses it.
//! A comparison is made where it is asked about, when that is the next thing
//! that is done, so that its answer stays in the flags. What nobody uses is
//! not made.
//!
//! **The frame.** `RBP` holds the address between what the caller left and
//! what is this function's own: homes and slots below it, arguments that
//! came on the stack above. A call finds `RSP` on an address that sixteen
//! divides, with its arguments from there on up.
//!
//! Over a call things live in borrowed registers and at home. The others are
//! ones a call may use too. (A function that keeps every register saves them
//! all first, and borrows none but for its loops.)
//!
//! **Bodies** call each other by a convention of their own ([`BODIES`]). What all of them have in
//! common lies in the same four registers in each: the context in `R15`, the frame in `R14`, the
//! steps in `RBX` and the record in `R13`. So nobody saves those or brings them back, and where
//! one body calls another it adds to them what the function has further on
//! ([`Signature::further`]), and takes that away again behind the call. The
//! runtime knows nothing of it. It comes in by a [`door`] that lies in front of the body, and is by
//! the system's convention.

use std::cell::Cell;
use std::ops::Range;

use super::at_once::in_order;
use super::counts::in_memory;
use super::fold::folded_by_index;
use super::known::{Known, Same};
use super::later::{Later, NEVER};
use super::loops::{together, Any, Bodies, Machine, Region, Regions};
use super::reads::{beside, is_read_by};
use super::tight::{laid, Loose, May};
use super::x64::{Alu, Asm, Cc, Mem, Reg, Size, Sse, Xmm};
use crate::backend::{Call, Fault, Made};
use crate::ir::{
    value, Block, Callee, CheckedOp, End, FloatCC, FloatOp, Function, IntCC, IntImmOp, IntOp, Op,
    Signature, Slot, Step, Type, Value, Variable, COMMON, COMMON_STEPS, CONTEXT_STEPS,
};

/// The general registers values live in, but for those a region gave to
/// variables, which are among the last ones. A call may use each of them.
/// Behind them come those that are borrowed ([`Lent`]).
const GENERAL: [Reg; 8] = [
    Reg::RAX,
    Reg::RCX,
    Reg::RDX,
    Reg::RSI,
    Reg::RDI,
    Reg::R8,
    Reg::R9,
    Reg::R10,
];

/// How many float registers values live in, from the first on.
const FLOATS: u8 = 15;

/// Both kinds as sets of registers, a bit each.
const GENERAL_SET: u32 = {
    let (mut set, mut n) = (0, 0);
    while n < GENERAL.len() {
        set |= 1 << GENERAL[n].0;
        n += 1;
    }
    set
};
const FLOAT_SET: u32 = ((1 << FLOATS) - 1) << 16;

/// The registers a loop's variables may have ([`super::loops`]): `RBX` and
/// `R12` to `R15`, which a call leaves as they were, so that they have to be
/// borrowed; the last three of the ones values live in; and of the float
/// registers, of which a call leaves none, the last ten.
pub(super) const MACHINE: Machine = Machine {
    kept: &[3, 12, 13, 14, 15],
    lost: &[10, 9, 8],
    float_kept: &[],
    float_lost: &[21, 22, 23, 24, 25, 26, 27, 28, 29, 30],
    bodies: Some(&BODIES),
};

/// What one body hands to another.
const BODIES: Bodies = Bodies {
    // The context, the frame, the steps and the record.
    common: [15, 14, 3, 13],
    words: &[7, 6, 2, 1],
};

/// How many bytes the [`door`] of a body takes: machine code goes into a body behind it
/// ([`cig_native::layout::DOOR`]).
const DOOR: usize = cig_native::layout::DOOR;

/// How the runtime comes into a body, and out of it again: a function by the system's convention
/// that calls what lies behind it as another body does.
///
/// It is given the context, where the function's registers are (or a resume index), the steps
/// that are left, the call's record, and four words, of which two lie on the stack. The steps
/// that the body leaves go into the context.
fn door() -> Vec<u8> {
    let mut asm = Asm::default();
    asm.push(Reg::RBP);
    asm.mov(Reg::RBP, Reg::RSP);
    for r in BODIES.common {
        asm.push(Reg(r));
    }
    for (to, from) in BODIES
        .common
        .into_iter()
        .chain(BODIES.words.iter().copied())
        .zip(ARGUMENTS)
    {
        asm.mov(Reg(to), from);
    }
    // The return address and `RBP` lie below what came on the stack.
    for (n, to) in (0..).zip(&BODIES.words[ARGUMENTS.len() - COMMON..]) {
        asm.load(Size::Q, Reg(*to), Mem::at(Reg::RBP, 16 + 8 * n));
    }
    let call = asm.call(0);
    let context = Mem::at(Reg(BODIES.common[0]), CONTEXT_STEPS);
    asm.store(Size::Q, context, Reg(BODIES.common[COMMON_STEPS]));
    for r in BODIES.common.into_iter().rev() {
        asm.pop(Reg(r));
    }
    asm.pop(Reg::RBP);
    asm.ret();
    let mut code = asm.code;
    let away = (DOOR - call - 4) as i32;
    code[call..call + 4].copy_from_slice(&away.to_le_bytes());
    // Nobody comes to what is left.
    code.resize(DOOR.max(code.len()), 0xcc);
    code
}

/// The least a stack has behind its end that nothing may touch.
const PAGE: i32 = 4096;

/// Within how many steps the way that runs asks for something soon.
const SOON: u32 = 16;

/// What one instruction needs for itself.
const SPARE: Reg = Reg::R11;
const SPARE_FLOAT: Xmm = Xmm(15);

/// Where arguments come in registers.
const ARGUMENTS: [Reg; 6] = [Reg::RDI, Reg::RSI, Reg::RDX, Reg::RCX, Reg::R8, Reg::R9];
const FLOAT_ARGUMENTS: u8 = 8;

fn any(x: Xmm) -> Any {
    16 + x.0
}

/// The first register of a set. One that a call may use comes before one that
/// it leaves as it was.
fn first_of(set: u32) -> Option<Any> {
    let own = match set & GENERAL_SET {
        0 => set,
        own => own,
    };
    (own != 0).then(|| own.trailing_zeros() as Any)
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
    /// That home was nobody's before.
    fresh: bool,
    /// The place of the block since when it has that home, or is what a
    /// variable holds that it was not read of.
    since: usize,
}

impl Entry {
    fn new(v: Value, at: At) -> Entry {
        let (home, fresh, since) = (0, false, 0);
        Entry {
            v,
            at,
            home,
            fresh,
            since,
        }
    }
}

/// A variable's word that a register has.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Word {
    var: Variable,
    r: Any,
    /// The variable's home does not have it.
    behind: bool,
}

/// What is known where code is being made.
#[derive(Clone, Default, Debug)]
struct State {
    values: Vec<Entry>,
    /// The variables that have no register of their own here, and that some
    /// register has the word of. Any other's is at home.
    words: Vec<Word>,
    /// How many of the values each register has.
    count: [u8; 32],
    /// The words of the frame that nothing has here. On another way they may
    /// be some value's: the two do not run one after the other but past a
    /// block that knows of neither.
    free: Vec<i32>,
    /// How many of [`Making::lent`] are borrowed here: what the caller had in
    /// them lies at home.
    borrowed: usize,
    /// The variables whose word may not be where [`Making::variable`] says: it
    /// was let go of, or a call or another variable got the variable's
    /// register, or nobody asked for it where the block began. A write ends
    /// that, wherever the word goes. For the tests' books alone.
    #[cfg(test)]
    lost: Vec<Variable>,
}

/// What lies ahead of the code that is being made, for whoever asks what is
/// still asked for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ahead {
    /// The block from the step with that number on, or nothing of it any more,
    /// and all that it leads to.
    Rest(Block, Option<usize>),
    /// The block that a way leads to, from its first step on.
    Start(Block),
}

/// A place as an instruction takes it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Reg(Reg),
    Xmm(Xmm),
    Mem(Mem),
    Int(i64),
    Float(u64),
}

/// What the flags say of a question.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Flags {
    One(Cc),
    /// Two floats are equal: `E`, and not `P`.
    Equal,
    /// They are not: `Ne`, or `P`.
    NotEqual,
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

/// What was left in memory for the next step to read, which alone uses it.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Unread {
    v: Value,
    at: Mem,
}

impl Unread {
    /// The registers its address takes.
    fn holds(&self) -> u32 {
        let index = self.at.index.map_or(0, |(r, _)| 1 << r.0);
        1 << self.at.base.0 | index
    }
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
    /// Out of the function, by the one way out for all that have so many
    /// registers to give back.
    Out(usize),
}

/// What cannot be: a function the checker would not pass, or a defect here.
type Defect = String;

/// The code of `f`. With `shared`, variables whose lives never meet have one
/// register in a loop; without, each has its own.
pub(super) fn made(f: &Function, shared: bool) -> Result<Made, Defect> {
    let folded = beside(in_memory(folded_by_index(f)));
    let f = &folded.f;
    let mut known = Known::of(f, &folded.constants)?;
    let regions = match shared {
        true => Regions::of(f, &known, &MACHINE),
        false => Regions::apart(f, &known, &MACHINE),
    };
    known.connect(f, |a, b| regions.of[a.index()] == regions.of[b.index()]);
    let own = |region: &Region| region.kept.iter().fold(0, |set, (_, r)| set | 1 << r);
    let own_of: Vec<u32> = regions.all.iter().map(own).collect();
    let lent = Lent::of(f, &known, &regions.of, &own_of);
    let first = known.order[0];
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
        places: super::known::Places::of(f, &known, |var| Some(var.index() as u32)),
        #[cfg(test)]
        lives: known.lives(f, |_| true),
        #[cfg(test)]
        beside: Vec::new(),
        known,
        regions,
        region: 0,
        wanted: None,
        asm: Asm::default(),
        state: State::default(),
        asked: None,
        kept: None,
        unread: None,
        told: None,
        held: 0,
        copied: 0,
        turn: 0,
        words: Cell::new(0),
        freed: Vec::new(),
        saved: Vec::new(),
        homes_of_lent: [0; MACHINE.kept.len()],
        lent,
        borrows: false,
        ahead: Ahead::Start(first),
        made: 0,
        later: None,
        own_of,
        aside: 0,
        out: 0,
        jumps: Vec::new(),
        left_at: [None; MACHINE.kept.len() + 1],
        cold: None,
        cuts: Vec::new(),
        may: May::Run,
        turns: false,
        stops: Vec::new(),
        below: 0,
        tables: Vec::new(),
        calls: Vec::new(),
        faults: Vec::new(),
        #[cfg(test)]
        wrong: Default::default(),
    };
    making.function()?;
    #[cfg(test)]
    if let Some(what) = making.wrong.take() {
        return Err(what);
    }
    #[cfg(test)]
    tests::BELOW.set(making.below);
    // The return address and `RBP` lie above the frame, and what a run
    // goes back to below it.
    let frame = making.frame() + 16 + making.below;
    let (mut code, mut calls) = (making.asm.code, making.calls);
    let mut frame_bytes = frame;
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

/// The registers that are borrowed, and how many of them where.
struct Lent {
    /// In the order they are borrowed in: first those that the code in no loop
    /// has for its variables, from the function's beginning on, then those that
    /// a loop has.
    order: [Any; MACHINE.kept.len()],
    /// How many there are of them: the last ones are nobody's, in a body, where all have
    /// what they have in common.
    count: usize,
    /// The first so many of them for each number, a bit each.
    sets: [u32; MACHINE.kept.len() + 1],
    /// For each region how many have to be for what its variables have.
    needs: Vec<usize>,
    /// For each block how many are where it begins and nothing is known: what
    /// its own region needs, or the most that one needs which can be reached
    /// from it. So no way gives one back that a loop further on needs, and one
    /// that comes to no loop borrows none for it.
    levels: Vec<usize>,
}

impl Lent {
    /// `of` says of each block its region, and `own_of` of each region the
    /// registers its variables have.
    fn of(f: &Function, known: &Known, of: &[usize], own_of: &[u32]) -> Lent {
        let some = own_of.iter().fold(0, |all, own| all | own);
        let common = MACHINE.common(f);
        let is_common = |r: &Any| common.iter().any(|(_, x)| x == r);
        let count = MACHINE.kept.len() - common.len();
        let mut order = [0; MACHINE.kept.len()];
        order.copy_from_slice(MACHINE.kept);
        order.sort_by_key(|r| {
            let (first, any) = (own_of[0] >> r & 1 == 0, some >> r & 1 == 0);
            (is_common(r), first, any)
        });
        let mut sets = [0; MACHINE.kept.len() + 1];
        for (n, r) in order.iter().enumerate() {
            sets[n + 1] = sets[n] | 1 << r;
        }
        let need = |own: &u32| {
            let last = order[..count].iter().rposition(|r| own >> r & 1 != 0);
            last.map_or(0, |n| n + 1)
        };
        let needs: Vec<usize> = own_of.iter().map(need).collect();
        let mut levels: Vec<usize> = of.iter().map(|region| needs[*region]).collect();
        let mut changed = needs.iter().any(|n| *n != needs[0]);
        while std::mem::take(&mut changed) {
            for block in known.order.iter().rev() {
                let own = levels[block.index()];
                let mut most = own;
                known.each_way(f, *block, |to| most = most.max(levels[to.index()]));
                levels[block.index()] = most;
                changed |= most > own;
            }
        }
        Lent {
            order,
            count,
            sets,
            needs,
            levels,
        }
    }
}

struct Making<'a> {
    f: &'a Function,
    /// Where the lives have each value, and whose meet ([`Known::lives`]).
    #[cfg(test)]
    places: super::known::Places,
    #[cfg(test)]
    lives: super::known::Lives,
    /// Which values went on in the place of a variable that was given them, where its life
    /// doesn't say so.
    #[cfg(test)]
    beside: Vec<(Value, Variable)>,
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
    /// For each region the registers its variables have, a bit each.
    own_of: Vec<u32>,
    /// The register the next step puts what this one makes in, if it may be
    /// written to at once.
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
    kept: Option<(Asked, Flags, usize)>,
    /// What the next step reads by itself. The registers of its address are held until then.
    unread: Option<Unread>,
    /// The register whose word the flags tell of, all eight bytes, and how
    /// long the code was when they did. In this block: one that comes by
    /// another way has other flags.
    told: Option<(Reg, usize)>,
    /// The registers the instruction in hand has, a bit each.
    held: u32,
    /// Those of them that are held for nothing but what they have, which was copied into another one:
    /// it's asked for again later. They go where the instruction has all others ([`Making::free`]).
    copied: u32,
    /// Which register is given up next.
    turn: usize,
    /// The homes of the values that are far, and of arguments that came on the
    /// stack, from `RBP`; zero for none.
    homes: Vec<i32>,
    /// The homes of the variables and the slots that were used so far, zero
    /// for the others. The first ones are nearest, where to say so takes the
    /// least, and the code that runs comes first.
    variables: Vec<Cell<i32>>,
    slots: Vec<Cell<i32>>,
    /// The frame's words so far.
    words: Cell<i32>,
    /// What falls free in a step is free from the next one on: the step may
    /// still read it.
    freed: Vec<i32>,
    /// A word for one instruction's own use.
    aside: i32,
    /// Where the caller's registers lie, in a function that keeps them.
    saved: Vec<(Any, i32)>,
    /// The registers that are borrowed, and the homes of what the caller had in
    /// them: zero until somebody asks.
    lent: Lent,
    homes_of_lent: [i32; MACHINE.kept.len()],
    /// Whether one may be borrowed here because the others ran out.
    borrows: bool,
    ahead: Ahead,
    /// How many steps of the code that runs were made, and when the others ask
    /// for what, once somebody wanted to know.
    made: u32,
    later: Option<Later>,
    /// The most bytes of arguments a call has on the stack.
    out: i32,
    starts: Vec<usize>,
    /// Where four bytes lie that say how far away a block is.
    jumps: Vec<(usize, To)>,
    tables: Vec<(usize, Vec<To>)>,
    /// Where the way out of the function lies, once there is one, for each
    /// number of registers that are still to be given back.
    left_at: [Option<usize>; MACHINE.kept.len() + 1],
    /// Where the code begins that hardly ever runs. For [`super::tight`]:
    /// where in it something begins, whether that may be in a run that is
    /// called, and where it does not go on.
    cold: Option<usize>,
    cuts: Vec<(usize, May)>,
    may: May,
    /// What is being made lies in a loop, or on a way into or out of one.
    turns: bool,
    stops: Vec<usize>,
    /// The bytes that runs which are called take below the frame.
    below: usize,
    calls: Vec<Call>,
    faults: Vec<Fault>,
    /// What the books found first.
    #[cfg(test)]
    wrong: std::cell::RefCell<Option<Defect>>,
}

fn home(at: i32) -> Mem {
    Mem::at(Reg::RBP, at)
}

fn size(ty: Type) -> Size {
    match ty {
        Type::I8 => Size::B,
        Type::I32 => Size::D,
        Type::I64 | Type::F64 => Size::Q,
    }
}

/// The int as wide as its type, with its sign above it.
pub(super) fn narrow(ty: Type, n: i64) -> i64 {
    match ty {
        Type::I8 => i64::from(n as i8),
        Type::I32 => i64::from(n as i32),
        Type::I64 | Type::F64 => n,
    }
}

fn cc(cc: IntCC) -> Cc {
    match cc {
        IntCC::Equal => Cc::E,
        IntCC::NotEqual => Cc::Ne,
        IntCC::SignedLessThan => Cc::L,
        IntCC::SignedLessThanOrEqual => Cc::Le,
        IntCC::SignedGreaterThan => Cc::G,
        IntCC::SignedGreaterThanOrEqual => Cc::Ge,
        IntCC::UnsignedLessThan => Cc::B,
        IntCC::UnsignedLessThanOrEqual => Cc::Be,
        IntCC::UnsignedGreaterThan => Cc::A,
        IntCC::UnsignedGreaterThanOrEqual => Cc::Ae,
    }
}

/// The same question with the two the other way round.
pub(super) fn turned(cc: IntCC) -> IntCC {
    match cc {
        IntCC::Equal | IntCC::NotEqual => cc,
        IntCC::SignedLessThan => IntCC::SignedGreaterThan,
        IntCC::SignedLessThanOrEqual => IntCC::SignedGreaterThanOrEqual,
        IntCC::SignedGreaterThan => IntCC::SignedLessThan,
        IntCC::SignedGreaterThanOrEqual => IntCC::SignedLessThanOrEqual,
        IntCC::UnsignedLessThan => IntCC::UnsignedGreaterThan,
        IntCC::UnsignedLessThanOrEqual => IntCC::UnsignedGreaterThanOrEqual,
        IntCC::UnsignedGreaterThan => IntCC::UnsignedLessThan,
        IntCC::UnsignedGreaterThanOrEqual => IntCC::UnsignedLessThanOrEqual,
    }
}

impl Making<'_> {
    // ----- the frame -------------------------------------------------------------

    fn frame(&self) -> usize {
        ((8 * self.words.get() + self.out) as usize).next_multiple_of(16)
    }

    /// So many words of the frame, the first one's place.
    fn room(&self, words: i32) -> i32 {
        self.words.set(self.words.get() + words);
        -8 * self.words.get()
    }

    fn home_of_variable(&self, var: Variable) -> Mem {
        let own = &self.variables[var.index()];
        if own.get() == 0 {
            own.set(self.room(1));
        }
        home(own.get())
    }

    /// The word of a slot that begins so many bytes on.
    fn in_slot(&self, slot: Slot, on: i32) -> Mem {
        let own = &self.slots[slot.index()];
        if own.get() == 0 {
            own.set(self.room(self.f.slots()[slot.index()] as i32 / 8));
        }
        home(own.get() + on)
    }

    fn home_of(&mut self, v: Value) -> i32 {
        if self.homes[v.index()] == 0 {
            self.homes[v.index()] = self.room(1);
        }
        self.homes[v.index()]
    }

    fn function(&mut self) -> Result<(), Defect> {
        self.asm.push(Reg::RBP);
        self.asm.mov(Reg::RBP, Reg::RSP);
        self.asm.alu_i(Alu::Sub, Size::Q, Reg::RSP, i32::MAX);
        let frame = self.asm.code.len() - 4;
        let table = |at: &usize| matches!(self.f.step(*at).0, Step::End(End::Table(..)));
        if (0..self.f.len()).any(|at| table(&at)) {
            self.aside = self.room(1);
        }
        // A value that is used where its making is not known may be used by
        // code that lies before it.
        for v in 0..self.f.values() as u32 {
            let (v, n) = (value(v), v as usize);
            if self.known.far[n] && self.known.same[n].is_none() && self.known.uses[n] > 0 {
                self.home_of(v);
            }
        }
        if self.f.signature.keeps_registers {
            let floats = (0..=SPARE_FLOAT.0).map(|n| any(Xmm(n)));
            for r in GENERAL
                .map(|r| r.0)
                .into_iter()
                .chain([SPARE.0])
                .chain(floats)
            {
                let at = self.room(1);
                self.saved.push((r, at));
                self.store_any(home(at), r);
            }
        }
        self.borrow_to(self.lent.needs[0]);
        for var in self.known.zero.clone() {
            if self.f.common().is_some_and(|all| all.contains(&var)) {
                return Err(format!("{var:?} has nothing of what bodies have in common"));
            }
            let at = self.home_of_variable(var);
            self.asm.store_i(Size::Q, at, 0);
            // Where the code in no loop has a register for it, it has that from
            // the first instruction on.
            if let Some(r) = self.kept(var) {
                self.asm.zero(Reg(r));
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
        self.finish()?;
        let bytes = self.frame() as i32;
        self.asm.code[frame..frame + 4].copy_from_slice(&bytes.to_le_bytes());
        if bytes >= PAGE {
            self.touch_the_pages(frame, bytes)?;
        }
        Ok(())
    }

    /// A frame of a page or more is touched page by page from the top on,
    /// before it is taken: the page behind a stack's end is met and not
    /// stepped over. That is done behind the function's code, and costs a
    /// function with a smaller frame nothing. It writes to no register: a
    /// function that keeps them all has not saved one yet.
    ///
    /// A page, and not only more than one. Windows commits a stack a page
    /// at a time, through the one guard page below what is committed, so
    /// every page has to be met in order, not only the last. A function
    /// whose frame is exactly a page, entered with its frame pointer at a
    /// page's start, would have its first call write the return address
    /// eight bytes below the guard page, which is a fault and not a
    /// growth. Below a page it cannot happen: a frame is a multiple of
    /// sixteen bytes, so from one return address to the next is 4,088
    /// bytes at most. Cranelift's inline probe has the same rule (a probe
    /// for each whole page of the frame).
    fn touch_the_pages(&mut self, frame: usize, bytes: i32) -> Result<(), Defect> {
        let there = self.asm.code.len();
        for n in 1..=bytes / PAGE {
            let at = Mem::at(Reg::RSP, -PAGE * n);
            self.asm.test_m(Size::D, at, Reg::RAX);
        }
        self.asm.alu_i(Alu::Sub, Size::Q, Reg::RSP, bytes);
        let back = self.asm.jmp(0);
        self.tell(back, frame + 4)?;
        // In place of the seven bytes of the subtraction.
        self.asm.code[frame - 3] = 0xe9;
        self.asm.code[frame + 2..frame + 4].copy_from_slice(&[0x66, 0x90]);
        self.tell(frame - 2, there)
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
                    self.store_any(home(at), r);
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
        let (mut ints, mut floats, mut above) = (ARGUMENTS.iter(), 0..FLOAT_ARGUMENTS, 16);
        for v in given {
            let register = match self.f.type_of(v) {
                Type::F64 => floats.next().map(|n| any(Xmm(n))),
                _ => ints.next().map(|r| r.0),
            };
            match register {
                Some(r) => self.make(v, r),
                None => {
                    self.homes[v.index()] = above;
                    above += 8;
                }
            }
        }
    }

    /// The ways from one region to another, one for all that lead from the
    /// same to the same block, and all of the code where it stays.
    fn finish(&mut self) -> Result<(), Defect> {
        self.cold.get_or_insert(self.asm.code.len());
        let mut across: Vec<(To, usize)> = Vec::new();
        let all = self.jumps.iter().map(|(_, to)| *to);
        let all = all.chain(self.tables.iter().flat_map(|(_, to)| to.iter().copied()));
        for to in all.collect::<Vec<_>>() {
            let To::Across(region, block) = to else {
                continue;
            };
            if across.iter().any(|(known, _)| *known == to) {
                continue;
            }
            across.push((to, self.asm.code.len()));
            self.turns = region != 0 || self.regions.of[block.index()] != 0;
            self.cut(May::Run);
            self.state = self.nothing_known(block);
            self.region = region;
            self.holds_nothing();
            self.cross(block)?;
            self.jump(To::Block(block));
        }
        for (n, (state, region, block)) in std::mem::take(&mut self.back).into_iter().enumerate() {
            across.push((To::Back(n), self.asm.code.len()));
            self.turns = region != 0 || self.regions.of[block.index()] != 0;
            self.cut(May::Run);
            (self.state, self.region) = (state, region);
            self.stamp += 1;
            for v in &self.known.needs[block.index()] {
                self.beyond[v.index()] = self.stamp;
            }
            self.arrive(block)?;
            self.jump(To::Block(block));
        }
        let outs = self.left_at.iter().enumerate();
        across.extend(outs.filter_map(|(n, at)| at.map(|at| (To::Out(n), at))));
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
        let loose = Loose {
            code: std::mem::take(&mut self.asm.code),
            labels,
            jumps,
            tables,
            calls: std::mem::take(&mut self.calls),
            cold: self.cold.unwrap_or_default(),
            cuts: std::mem::take(&mut self.cuts),
            stops: std::mem::take(&mut self.stops),
            loops: self.regions.inner.iter().map(|b| b.index()).collect(),
        };
        (self.asm.code, self.calls, self.below) = laid(&loose)?;
        Ok(())
    }

    /// Something begins here, that may be in a run that is called or not.
    ///
    /// In a loop it says so. Cold code there comes back into the loop, and
    /// what the generator calls cold is not always seldom: a list of records
    /// takes the way aside for every element, where a call and a return for
    /// each run of a few instructions were a tenth of the turn
    /// (`bench/typed/records.cigar`). So a run in a loop is called only
    /// where it is long ([`super::tight`]).
    fn cut(&mut self, may: May) {
        if self.cold.is_some() {
            let may = match (self.turns, may) {
                (true, May::Run) => May::Turn,
                (true, May::Call) => May::TurnCall,
                _ => may,
            };
            self.may = may;
            self.cuts.push((self.asm.code.len(), may));
        }
    }

    /// The next of several things that belong together.
    fn part(&mut self) {
        self.cut(self.may);
    }

    /// The code does not go on here.
    fn stop(&mut self) {
        if self.cold.is_some() {
            self.stops.push(self.asm.code.len());
        }
    }

    fn tell(&mut self, at: usize, to: usize) -> Result<(), Defect> {
        if to == usize::MAX {
            return Err("a way to a block that was not made".to_string());
        }
        let away = i32::try_from(to as i64 - (at + 4) as i64);
        let away = away.map_err(|_| "a block is too far away")?;
        self.asm.code[at..at + 4].copy_from_slice(&away.to_le_bytes());
        Ok(())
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
        #[cfg(test)]
        self.asks(!self.state.lost.contains(&var), || {
            format!("{var:?} is asked for, which is lost here")
        });
        if let Some(r) = self.kept(var) {
            return register(r);
        }
        match self.word(var) {
            Some(word) => register(word.r),
            None => Place::Mem(self.home_of_variable(var)),
        }
    }

    /// The variable's word, where a register that is not its own has it.
    fn word(&self, var: Variable) -> Option<&Word> {
        self.state.words.iter().find(|word| word.var == var)
    }

    fn place(&self, v: Value) -> Result<Place, Defect> {
        match self.known.same[v.index()] {
            Some(Same::Int(n)) => return Ok(Place::Int(narrow(self.f.type_of(v), n))),
            Some(Same::Float(n)) => return Ok(Place::Float(n)),
            Some(Same::Var(var)) => return Ok(self.variable(var)),
            None => {}
        }
        if let Some(unread) = self.unread.filter(|unread| unread.v == v) {
            return Ok(Place::Mem(unread.at));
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
            at => Ok(Place::Mem(home(at))),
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

    /// Whether the register is a variable's for the whole region.
    fn is_kept(&self, r: Any) -> bool {
        self.own_of[self.region] >> r & 1 != 0
    }

    fn hold(&mut self, r: Any) {
        self.held |= 1 << r;
        self.copied &= !(1 << r);
    }

    fn holds_nothing(&mut self) {
        (self.held, self.copied) = (0, 0);
    }

    /// [`Making::hold`] of one that is only read to be copied.
    fn hold_what_is_copied(&mut self, r: Any) {
        if !self.held(r) {
            self.held |= 1 << r;
            self.copied |= 1 << r;
        }
    }

    fn held(&self, r: Any) -> bool {
        self.held >> r & 1 != 0
    }

    /// Whether nobody needs what `v` is after this use, and the register it
    /// is in has nothing else that anybody asks for.
    fn is_last(&self, v: Value) -> bool {
        let Some(n) = self.entry(v) else {
            return false;
        };
        // A value in it, or a variable's word that this value is.
        let (r, values) = match self.state.values[n].at {
            At::Register(r) => (r, 1),
            At::Variable(var) => match self.word(var) {
                Some(word) => (word.r, 0),
                None => return false,
            },
            At::Home => return false,
        };
        let is_asked = |word: &Word| {
            let is = |e: &Entry| e.at == At::Variable(word.var) && e.v != v;
            let by = self
                .state
                .values
                .iter()
                .any(|e| is(e) && self.left(e.v) > 0);
            word.r == r && (by || self.is_read_on(word.var))
        };
        self.left(v) == 1
            && self.state.count[r as usize] == values
            && !self.held(r)
            && !self.is_kept(r)
            && !self.state.words.iter().any(is_asked)
    }

    /// One use of `v` is done.
    fn used(&mut self, v: Value) {
        self.unread.take_if(|unread| unread.v == v);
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

    /// Whether what the variable holds is asked for from here on.
    fn is_asked(&self, var: Variable) -> bool {
        match self.ahead {
            Ahead::Rest(block, after) => self.needed_after(after, block, var),
            Ahead::Start(block) => {
                let is = |e: &Entry| e.at == At::Variable(var) && self.left(e.v) > 0;
                self.known.is_live(block, var) || self.state.values.iter().any(is)
            }
        }
    }

    /// Whether anybody reads the variable from here on.
    fn is_read_on(&self, var: Variable) -> bool {
        match self.ahead {
            Ahead::Rest(block, after) => self.is_read_after(after, block, var),
            Ahead::Start(block) => self.known.is_live(block, var),
        }
    }

    /// Whether the value lies in the frame as well.
    fn is_at_home(&self, entry: &Entry) -> bool {
        entry.home != 0 || self.homes[entry.v.index()] != 0
    }

    /// The variable's home gets its word.
    fn go_home(&mut self, word: Word) {
        self.part();
        self.store_any(self.home_of_variable(word.var), word.r);
        self.part();
    }

    /// Nothing is known any more to be in the register. What is still asked
    /// for goes home, and only once where a value is a variable's word too: it
    /// is what the variable holds then. But a variable that shares a register in some loop has
    /// nothing in its place that its life doesn't say ([`Known::lives`]).
    fn give_up(&mut self, r: Any) {
        let own = |e: &Entry| e.at == At::Register(r) && self.left(e.v) > 0;
        let alone = |e: &Entry| own(e) && !self.is_at_home(e);
        let has_none = self.state.values.iter().any(alone);
        let mut its = None;
        for n in 0..self.state.words.len() {
            let word = self.state.words[n];
            if word.r != r {
                continue;
            }
            let may_have_it = !self.regions.shares(word.var);
            if word.behind {
                // Its home is left as it is where nobody asks for the word any more.
                let is_needed = has_none && its.is_none() && may_have_it;
                if !self.is_asked(word.var) && !is_needed {
                    #[cfg(test)]
                    self.state.lost.push(word.var);
                    continue;
                }
                self.go_home(word);
            }
            if may_have_it {
                its = Some(word.var);
            }
        }
        self.state.words.retain(|word| word.r != r);
        for n in 0..self.state.values.len() {
            let entry = self.state.values[n];
            if entry.at != At::Register(r) {
                continue;
            }
            self.state.values[n].at = At::Home;
            if self.is_at_home(&entry) || self.left(entry.v) == 0 {
                continue;
            }
            if let Some(var) = its {
                self.state.values[n].at = At::Variable(var);
                self.state.values[n].since = self.now;
                #[cfg(test)]
                self.beside.push((entry.v, var));
                continue;
            }
            let old = self.state.free.pop();
            let at = old.unwrap_or_else(|| self.room(1));
            self.part();
            self.store_any(home(at), r);
            self.part();
            self.state.values[n].home = at;
            self.state.values[n].fresh = old.is_none();
            self.state.values[n].since = self.now;
        }
        self.state.count[r as usize] = 0;
    }

    /// What the one register has is in the other, which has nothing.
    fn shift(&mut self, from: Any, to: Any) {
        self.asm.mov(Reg(to), Reg(from));
        for entry in &mut self.state.values {
            if entry.at == At::Register(from) {
                entry.at = At::Register(to);
            }
        }
        for word in &mut self.state.words {
            if word.r == from {
                word.r = to;
            }
        }
        self.state.count[to as usize] = self.state.count[from as usize];
        self.state.count[from as usize] = 0;
    }

    /// The registers that values and variables' words may be in here: none that
    /// is a variable's own.
    fn free_ones(&self, float: bool) -> u32 {
        let all = match float {
            true => FLOAT_SET,
            false => GENERAL_SET | self.lent.sets[self.state.borrowed],
        };
        all & !self.own_of[self.region]
    }

    /// The registers that have a value, and those that have a variable's word.
    fn full_ones(&self) -> (u32, u32) {
        let values = self.state.values.iter().fold(0, |set, e| match e.at {
            At::Register(r) => set | 1 << r,
            _ => set,
        });
        let words = self.state.words.iter();
        (values, words.fold(0, |set, word| set | 1 << word.r))
    }

    /// The register that is borrowed as the one with that number, and where
    /// what the caller had in it lies. The code that brings it back may be made
    /// before the code that borrows it.
    fn lent(&mut self, n: usize) -> (Any, i32) {
        if self.homes_of_lent[n] == 0 {
            self.homes_of_lent[n] = self.room(1);
        }
        (self.lent.order[n], self.homes_of_lent[n])
    }

    /// Borrow registers until it is so many: what the caller had in each goes
    /// home.
    fn borrow_to(&mut self, count: usize) {
        while self.state.borrowed < count {
            let (r, at) = self.lent(self.state.borrowed);
            self.part();
            self.store_any(home(at), r);
            self.part();
            self.state.borrowed += 1;
        }
    }

    /// Give registers back until so many are borrowed. Nobody asks for what is
    /// in them any more.
    fn give_back_to(&mut self, count: usize) {
        while self.state.borrowed > count {
            self.state.borrowed -= 1;
            let (r, at) = self.lent(self.state.borrowed);
            self.state.words.retain(|word| word.r != r);
            self.state
                .values
                .retain(|entry| entry.at != At::Register(r));
            self.state.count[r as usize] = 0;
            self.part();
            self.asm.load(Size::Q, Reg(r), home(at));
        }
    }

    /// What a block begins with where nothing is known.
    fn nothing_known(&self, block: Block) -> State {
        State {
            borrowed: self.lent.levels[block.index()],
            ..State::default()
        }
    }

    /// A register to write to, that the instruction in hand has not.
    fn free(&mut self, float: bool) -> Result<Any, Defect> {
        let all = self.free_ones(float);
        if all & !self.held == 0 {
            self.held &= !(all & self.copied);
        }
        let own = all & !self.held;
        let (values, words) = self.full_ones();
        let open = own & !values;
        if let Some(r) = first_of(open & !words) {
            self.hold(r);
            return Ok(r);
        }
        // One whose words are at home, or nobody's any more.
        let r = match first_of(open & !self.lost_with(open)) {
            Some(r) => r,
            None => self
                .given_up(own)
                .ok_or("an instruction has every register")?,
        };
        self.give_up(r);
        self.hold(r);
        Ok(r)
    }

    /// Those of the registers that have a variable's word which is asked for
    /// and is nowhere else.
    fn lost_with(&self, of: u32) -> u32 {
        let words = self.state.words.iter();
        let lost = words.filter(|word| of >> word.r & 1 != 0 && word.behind);
        let lost = lost.filter(|word| self.is_asked(word.var));
        lost.fold(0, |set, word| set | 1 << word.r)
    }

    /// Of these registers, which all have something, the one that is given up.
    ///
    /// It is the one whose content is asked for last on the way that runs. If
    /// that is never, it costs no load, and a content that is at home costs no
    /// store either. Where it costs both, one that is borrowed costs no more:
    /// what the caller has in it is stored here and loaded where the function
    /// returns, and until then there is one more. Code that hardly ever runs
    /// borrows none, and takes them by turns.
    fn given_up(&mut self, own: u32) -> Option<Any> {
        let mut store = self.lost_with(own);
        let at_home = self.state.words.iter().filter(|word| !word.behind);
        let at_home = at_home.fold(0, |set, word| set | 1 << word.r);
        for entry in &self.state.values {
            if let At::Register(r) = entry.at {
                if !self.is_at_home(entry) {
                    store |= 1 << r & !at_home;
                }
            }
        }
        let next = self.asked_next();
        let turns = (0..32).rev().map(|n| (self.turn + n) % 32);
        let turns = turns.filter(|r| own >> r & 1 != 0);
        // The first one of the best.
        let r = turns.max_by_key(|r| (next[*r], store >> r & 1 == 0))?;
        let borrowed = self.state.borrowed;
        let costs_both = store >> r & 1 != 0 && next[r] != NEVER;
        #[cfg(test)]
        let costs_both = costs_both || tests::AT_ONCE.get();
        let borrows = costs_both && self.borrows && r < 16 && borrowed < self.lent.count;
        #[cfg(test)]
        if self.borrows && r < 16 {
            let (full, more) = tests::RAN_OUT.get();
            tests::RAN_OUT.set((full + 1, more + usize::from(borrows)));
        }
        if borrows {
            self.borrow_to(borrowed + 1);
            return Some(self.lent.order[borrowed]);
        }
        self.turn = r + 1;
        Some(r as Any)
    }

    /// For each register when the way that runs asks for what it has.
    fn asked_next(&mut self) -> [u32; 32] {
        let mut next = [NEVER; 32];
        if !self.runs() {
            return next;
        }
        let later = self
            .later
            .get_or_insert_with(|| Later::of(self.f, &self.known));
        for word in &self.state.words {
            let next = &mut next[word.r as usize];
            *next = later.of_variable(word.var, self.made).min(*next);
        }
        for entry in &self.state.values {
            let r = match entry.at {
                At::Register(r) => Some(r),
                At::Variable(var) => {
                    let word = self.state.words.iter().find(|word| word.var == var);
                    word.map(|word| word.r)
                }
                At::Home => None,
            };
            if let Some(r) = r {
                let next = &mut next[r as usize];
                *next = later.of_value(entry.v, self.made).min(*next);
            }
        }
        next
    }

    /// Whether what is being made is code that runs.
    fn runs(&self) -> bool {
        matches!(self.ahead, Ahead::Rest(block, _) if !self.f.is_cold(block))
    }

    fn free_reg(&mut self) -> Result<Reg, Defect> {
        self.free(false).map(Reg)
    }

    fn free_xmm(&mut self) -> Result<Xmm, Defect> {
        self.free(true).map(|r| Xmm(r - 16))
    }

    /// The register for what the one instruction that is left makes: it reads
    /// all it reads before it writes, so that may be one that it reads, if
    /// nobody asks for what is in there any more.
    fn target(&mut self) -> Result<Reg, Defect> {
        self.holds_nothing();
        match self.wanted.take_if(|r| *r < 16) {
            Some(r) => {
                self.hold(r);
                Ok(Reg(r))
            }
            None => self.free_reg(),
        }
    }

    fn target_xmm(&mut self) -> Result<Xmm, Defect> {
        self.holds_nothing();
        match self.wanted.take_if(|r| *r >= 16) {
            Some(r) => {
                self.hold(r);
                Ok(Xmm(r - 16))
            }
            None => self.free_xmm(),
        }
    }

    /// Whether what this step makes of `x` and what else it holds may be made
    /// in the register it is wanted in: that is `x`'s own, or nobody's here.
    fn wanted_for(&mut self, x: Place) -> Option<Any> {
        let own = match x {
            Place::Reg(r) => Some(r.0),
            Place::Xmm(x) => Some(any(x)),
            _ => None,
        };
        let held = self.held;
        self.wanted
            .take_if(|r| own == Some(*r) || held >> *r & 1 == 0)
    }

    /// `v` was just loaded to a register.
    fn learn(&mut self, v: Value, r: Any) {
        if let Some(var) = self.variable_of(v) {
            let behind = false;
            return self.state.words.push(Word { var, r, behind });
        }
        self.state.count[r as usize] += 1;
        let at = At::Register(r);
        match self.entry(v) {
            Some(n) => self.state.values[n].at = at,
            None => self.state.values.push(Entry::new(v, at)),
        }
    }

    /// Whether what `op` reads as `v` is left where it lies for the next step, which can take it
    /// from there and alone uses it.
    fn is_left(&self, op: &Op, v: Value, after: Option<usize>) -> bool {
        let next = after.map(|at| self.f.step(at).0);
        self.known.uses[v.index()] == 1 && next.is_some_and(|next| is_read_by(op, v, next))
    }

    fn is_unread(&self, v: Value) -> bool {
        self.unread.is_some_and(|unread| unread.v == v)
    }

    /// `v` goes to a register, if it was left where it lies and is wanted in one after all.
    fn read_now(&mut self, v: Value) -> Result<(), Defect> {
        let Some(Unread { at, .. }) = self.unread.take_if(|unread| unread.v == v) else {
            return Ok(());
        };
        let to = match self.f.type_of(v) {
            Type::F64 => {
                let to = self.free_xmm()?;
                self.asm.fload(to, at);
                any(to)
            }
            ty => {
                let to = self.free_reg()?;
                match ty {
                    Type::I8 => self.asm.load_b(to, at),
                    ty => self.asm.load(size(ty), to, at),
                }
                to.0
            }
        };
        self.state.count[to as usize] += 1;
        self.state.values.push(Entry::new(v, At::Register(to)));
        self.held &= !(1 << to);
        Ok(())
    }

    /// The register `v` is in, or is loaded to. It is not written to.
    fn reg(&mut self, v: Value) -> Result<Reg, Defect> {
        self.read_now(v)?;
        let r = match self.place(v)? {
            Place::Reg(r) => r,
            Place::Mem(at) => {
                let r = self.free_reg()?;
                self.asm.load(Size::Q, r, at);
                self.learn(v, r.0);
                r
            }
            Place::Int(n) => {
                let r = self.free_reg()?;
                self.constant(r, n);
                r
            }
            place => return Err(format!("{v:?} is no int: {place:?}")),
        };
        self.hold(r.0);
        Ok(r)
    }

    fn xmm(&mut self, v: Value) -> Result<Xmm, Defect> {
        self.read_now(v)?;
        let x = match self.place(v)? {
            Place::Xmm(x) => x,
            Place::Mem(at) => {
                let x = self.free_xmm()?;
                self.asm.fload(x, at);
                self.learn(v, any(x));
                x
            }
            Place::Float(n) => {
                let x = self.free_xmm()?;
                self.float(x, n);
                x
            }
            place => return Err(format!("{v:?} is no float: {place:?}")),
        };
        self.hold(any(x));
        Ok(x)
    }

    fn constant(&mut self, to: Reg, n: i64) {
        match n {
            0 => self.asm.zero(to),
            n => self.asm.mov_i(to, n),
        }
    }

    fn float(&mut self, to: Xmm, bits: u64) {
        match bits {
            0 => self.asm.fzero(to),
            bits => {
                self.asm.mov_i(SPARE, bits as i64);
                self.asm.fbits(to, SPARE);
            }
        }
    }

    /// Whether the way that runs asks for `v` once more here and never again. A cold block may:
    /// it loads what it wants.
    fn is_done_with(&mut self, v: Value) -> bool {
        match (self.left(v), self.here[v.index()]) {
            (1, _) => true,
            (2, 1) if self.runs() => {
                let later = self
                    .later
                    .get_or_insert_with(|| Later::of(self.f, &self.known));
                later.of_value(v, self.made) == NEVER
            }
            _ => false,
        }
    }

    /// `v` as the second of two: where it is, if an instruction can take it
    /// from there and nobody asks for it again soon.
    fn operand(&mut self, v: Value) -> Result<Place, Defect> {
        match self.place(v)? {
            Place::Int(n) if i32::try_from(n).is_err() => {
                self.asm.mov_i(SPARE, n);
                Ok(Place::Reg(SPARE))
            }
            Place::Int(n) => Ok(Place::Int(n)),
            Place::Mem(at) if self.is_done_with(v) => Ok(Place::Mem(at)),
            _ if self.f.type_of(v) == Type::F64 => self.xmm(v).map(Place::Xmm),
            _ => self.reg(v).map(Place::Reg),
        }
    }

    /// The register is written over, and nobody asks for the variables whose
    /// words it has.
    fn let_words_go(&mut self, r: Any) {
        #[cfg(test)]
        for word in self.state.words.iter().filter(|word| word.r == r) {
            if word.behind {
                self.state.lost.push(word.var);
            }
        }
        self.state.words.retain(|word| word.r != r);
    }

    /// A register that has what `v` is, and may be written to.
    fn take(&mut self, v: Value) -> Result<Reg, Defect> {
        self.read_now(v)?;
        let from = self.place(v)?;
        if let Some(r) = self.wanted_for(from) {
            self.move_to(Reg(r), from)?;
            self.used(v);
            self.hold(r);
            return Ok(Reg(r));
        }
        if let (Place::Reg(r), true) = (from, self.is_last(v)) {
            self.let_words_go(r.0);
            self.used(v);
            self.hold(r.0);
            return Ok(r);
        }
        if let Place::Reg(r) = from {
            self.hold_what_is_copied(r.0);
        }
        let to = self.free_reg()?;
        self.move_to(to, from)?;
        self.used(v);
        Ok(to)
    }

    fn take_xmm(&mut self, v: Value) -> Result<Xmm, Defect> {
        self.read_now(v)?;
        let from = self.place(v)?;
        if let Some(r) = self.wanted_for(from) {
            self.move_to_float(Xmm(r - 16), from)?;
            self.used(v);
            self.hold(r);
            return Ok(Xmm(r - 16));
        }
        if let (Place::Xmm(x), true) = (from, self.is_last(v)) {
            self.let_words_go(any(x));
            self.used(v);
            self.hold(any(x));
            return Ok(x);
        }
        if let Place::Xmm(x) = from {
            self.hold_what_is_copied(any(x));
        }
        let to = self.free_xmm()?;
        self.move_to_float(to, from)?;
        self.used(v);
        Ok(to)
    }

    fn move_to(&mut self, to: Reg, from: Place) -> Result<(), Defect> {
        match from {
            Place::Reg(r) if r == to => {}
            Place::Reg(r) => self.asm.mov(to, r),
            Place::Mem(at) => self.asm.load(Size::Q, to, at),
            Place::Int(n) => self.asm.mov_i(to, n),
            Place::Xmm(_) | Place::Float(_) => return Err("a float for an int".to_string()),
        }
        Ok(())
    }

    fn move_to_float(&mut self, to: Xmm, from: Place) -> Result<(), Defect> {
        match from {
            Place::Xmm(x) if x == to => {}
            Place::Xmm(x) => self.asm.fmov(to, x),
            Place::Mem(at) => self.asm.fload(to, at),
            Place::Float(n) => self.float(to, n),
            Place::Reg(_) | Place::Int(_) => return Err("an int for a float".to_string()),
        }
        Ok(())
    }

    fn store_any(&mut self, to: Mem, r: Any) {
        match register(r) {
            Place::Xmm(x) => self.asm.fstore(to, x),
            _ => self.asm.store(Size::Q, to, Reg(r)),
        }
    }

    /// A value was made, in a register.
    fn make(&mut self, v: Value, r: Any) {
        let far = self.known.far[v.index()] && self.known.uses[v.index()] > 0;
        if far {
            let at = self.home_of(v);
            self.store_any(home(at), r);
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
        self.starts[block.index()] = self.asm.code.len();
        if self.f.is_cold(block) {
            self.cold.get_or_insert(self.asm.code.len());
        }
        self.turns = self.regions.of[block.index()] != 0;
        self.cut(May::Run);
        self.holds_nothing();
        // What the last step of another block freed was free there. Here the
        // word may be some value's.
        self.freed.clear();
        // Whoever comes here by another way has other flags.
        self.told = None;
        self.kept = None;
        if block != self.known.order[0] {
            let own = self.regions.of[block.index()];
            let there = self.there[block.index()].take();
            (self.state, self.region) = there.unwrap_or_else(|| (self.nothing_known(block), own));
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
        #[cfg(test)]
        self.lose_the_others(block);
        let runs = !self.f.is_cold(block);
        self.borrows = runs && self.region == 0 && !self.f.signature.keeps_registers;
        let steps = self.f.steps_of(block);
        for at in steps.clone() {
            if self.known.idle[at] {
                continue;
            }
            self.cut(May::Run);
            (self.held, self.copied) = (self.unread.map_or(0, |unread| unread.holds()), 0);
            self.state.free.append(&mut self.freed);
            let (step, makes) = self.f.step(at);
            let after = (at + 1..steps.end).find(|at| !self.known.idle[*at]);
            self.ahead = Ahead::Rest(block, after);
            self.made += u32::from(runs);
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
        if let Some(what) = self.wrong.take() {
            return Err(what);
        }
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
        for (n, word) in self.state.words.iter().enumerate() {
            let var = word.var;
            if self.state.words[..n].iter().any(|x| x.var == var) || self.kept(var).is_some() {
                return Err(format!("{var:?} is in two registers"));
            }
            let r = word.r;
            if self.free_ones(r >= 16) >> r & 1 == 0 {
                return Err(format!("{var:?} is in {r}, which is not its to have"));
            }
        }
        for (n, e) in values.iter().enumerate() {
            if values[..n].iter().any(|x| x.v == e.v) {
                return Err(format!("{:?} is there twice", e.v));
            }
            if self.left(e.v) == 0 {
                return Err(format!("{:?} is kept, and nobody uses it", e.v));
            }
            if let At::Register(r) = e.at {
                if self.free_ones(r >= 16) >> r & 1 == 0 && !self.is_kept(r) {
                    return Err(format!("{:?} is in {r}, which is the caller's", e.v));
                }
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

    /// Where a block begins no variable is lost that is asked for from there on.
    /// Each of the others is, if no register is known to have its word: another
    /// way to the block may have left anything in its own one or at home.
    #[cfg(test)]
    fn lose_the_others(&mut self, block: Block) {
        for var in (0..self.f.variables().len() as u32).map(crate::ir::variable) {
            let lost = self.state.lost.contains(&var);
            if self.is_asked_in(block, var, &self.state) {
                self.asks(!lost, || {
                    format!("{block:?} begins with {var:?}, which is lost here")
                });
            } else if !lost && self.word(var).is_none() {
                self.state.lost.push(var);
            }
        }
    }

    /// Whether the variable's life has the value in its place, or the variable shares no register
    /// in any loop and nobody asks for its life.
    #[cfg(test)]
    fn may_be_there(&self, v: Value, var: Variable) -> bool {
        self.places.has(v, var)
            || self.known.steady[var.index()]
            || self.beside.contains(&(v, var)) && !self.regions.shares(var)
    }

    /// What `step` did to a variable is so in the lives as well ([`Lives::have`](super::known::Lives::have)).
    #[cfg(test)]
    fn lives_are_right(
        &self,
        step: &Step,
        after: Option<usize>,
        block: Block,
    ) -> Result<(), Defect> {
        self.lives.have(self.f, step, |var| {
            let is = |e: &Entry| {
                e.at == At::Variable(var) && self.left(e.v) > 0 && self.places.has(e.v, var)
            };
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
        self.ahead = Ahead::Start(to);
        self.borrow_to(self.lent.needs[new]);
        let (old, new) = (self.regions.all[old].clone(), self.regions.all[new].clone());
        for (var, r) in &old.kept {
            let is_behind = new.register(*var).is_none() && old.stale.contains(var);
            if is_behind && self.is_asked(*var) {
                self.store_any(self.home_of_variable(*var), *r);
            }
        }
        // A variable goes from the register that has its word to its own, and
        // home as well where the region takes its home to have it.
        for word in self.state.words.clone() {
            let there = new.register(word.var).is_some() && !new.stale.contains(&word.var);
            if there && word.behind && self.is_asked(word.var) {
                self.go_home(word);
            }
        }
        let mut moves = Vec::new();
        let mut asked = 0u64;
        for (var, r) in &new.kept {
            if self.is_asked(*var) {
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
        self.state
            .words
            .retain(|word| new.register(word.var).is_none());
        // What is in a register that is a variable's from here on goes home.
        for (_, r) in &new.kept {
            self.give_up(*r);
        }
        self.moves(moves)?;
        self.region = self.regions.of[to.index()];
        Ok(())
    }

    fn jump(&mut self, to: To) {
        let at = self.asm.jmp(0);
        self.jumps.push((at, to));
    }

    fn jump_if(&mut self, cc: Cc, to: To) {
        let at = self.asm.jcc(cc, 0);
        self.jumps.push((at, to));
    }

    /// Where a jump from here, the end of `block`, to a block goes: past what
    /// lies between the two, where that block cannot do it itself.
    fn way(&mut self, block: Block, to: Block) -> To {
        if self.known.from[to.index()] == Some(block) {
            return To::Block(to);
        }
        self.forget(to);
        #[cfg(test)]
        self.can_meet(to);
        if !self.is_there(to) {
            self.back.push((self.state.clone(), self.region, to));
            return To::Back(self.back.len() - 1);
        }
        match self.regions.of[to.index()] == self.region {
            true => To::Block(to),
            false => To::Across(self.region, to),
        }
    }

    /// Whether a block that others lead to as well finds everything where it is now.
    fn is_there(&self, to: Block) -> bool {
        let late = |word: &Word| word.behind && self.known.is_live(to, word.var);
        match self.known.rejoined[to.index()] {
            true => self.is_met(to),
            false => {
                let level = self.lent.levels[to.index()];
                self.state.borrowed == level && !self.state.words.iter().any(late)
            }
        }
    }

    /// What lies between here and a block that others lead to as well: all is
    /// brought to where that one finds it. Where it knows of nothing that is
    /// home, but for the variables its region has registers for.
    fn arrive(&mut self, to: Block) -> Result<(), Defect> {
        self.holds_nothing();
        self.ahead = Ahead::Start(to);
        #[cfg(test)]
        self.can_meet(to);
        if self.known.rejoined[to.index()] {
            self.cross(to)?;
            self.forget(to);
            return self.meet(to);
        }
        let there = self.regions.of[to.index()];
        for n in 0..self.state.words.len() {
            let word = self.state.words[n];
            if self.regions.all[there].register(word.var).is_none() {
                if word.behind && self.known.is_live(to, word.var) {
                    self.go_home(word);
                }
                self.state.words[n].behind = false;
            }
        }
        let level = self.lent.levels[to.index()];
        self.borrow_to(level);
        self.cross(to)?;
        self.give_back_to(level);
        Ok(())
    }

    /// What a block that is rejoined was to find in a register, and what this way
    /// has only at home, is not loaded here for whoever comes behind: he may never
    /// ask, or lose it first. If the block is not made yet, it begins without.
    fn forget(&mut self, to: Block) {
        let runs = |block: Block| !self.f.is_cold(block);
        let is_ahead = self.there[to.index()].is_some() && self.known.rejoined[to.index()];
        if !is_ahead || !runs(to) || !runs(self.known.order[self.now]) {
            return;
        }
        let Some(mut fixed) = self.fixed[to.index()].take() else {
            return;
        };
        let later = self
            .later
            .get_or_insert_with(|| Later::of(self.f, &self.known));
        let kept = &self.regions.all[self.region];
        let words = &self.state.words;
        let mut went = false;
        fixed.words.retain(|word| {
            let is_here =
                words.iter().any(|x| x.var == word.var) || kept.register(word.var).is_some();
            let stays = word.behind || is_here || later.variable_in(word.var, to) <= SOON;
            went |= !stays;
            stays
        });
        let mut n = 0;
        while n < fixed.values.len() {
            let entry = fixed.values[n];
            n += 1;
            let At::Register(r) = entry.at else {
                continue;
            };
            let is_far = self.homes[entry.v.index()] != 0;
            let here = self.state.values.iter().find(|e| e.v == entry.v);
            let is_home = here.is_none_or(|e| e.at == At::Home);
            if !is_home || !is_far && entry.home == 0 || later.value_in(entry.v, to) <= SOON {
                continue;
            }
            went = true;
            fixed.count[r as usize] -= 1;
            if entry.home != 0 {
                fixed.values[n - 1].at = At::Home;
            } else {
                n -= 1;
                fixed.values.remove(n);
            }
        }
        if let Some((there, _)) = self.there[to.index()].as_mut().filter(|_| went) {
            there.clone_from(&fixed);
        }
        self.fixed[to.index()] = Some(fixed);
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
            borrowed: self.state.borrowed,
            #[cfg(test)]
            lost: self.state.lost.clone(),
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
            let before = entry.since <= parted;
            let everywhere = entry.home != 0 && before;
            // What became so on this way alone is so on all of them from the
            // block on that they lead to.
            let mut new = Entry::new(v, entry.at);
            new.since = match before {
                true => entry.since,
                false => self.known.place[to.index()],
            };
            if everywhere {
                (new.home, new.fresh) = (entry.home, entry.fresh);
            }
            // What a variable holds is the same on all of the ways where none
            // of them wrote it, and where each has it: it is asked for there.
            let same =
                |var: Variable| self.known.is_live(to, var) && !self.known.is_changed(to, var);
            match entry.at {
                // It is a variable's word as well, and one register does: but not for one that
                // shares a register in some loop ([`Self::give_up`]).
                At::Register(r) => {
                    let mut its = self.state.words.iter().filter(|word| word.r == r);
                    let may_have_it = |var: Variable| same(var) && !self.regions.shares(var);
                    if let Some(word) = its.find(|word| may_have_it(word.var)) {
                        new.at = At::Variable(word.var);
                        new.since = self.known.place[to.index()];
                        #[cfg(test)]
                        self.beside.push((v, word.var));
                    }
                }
                // Or it was the variable's word before the ways parted.
                At::Variable(var) if same(var) || before && !self.known.is_changed(to, var) => {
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
                // No other way knows of a home that was nobody's when it got
                // it, or it has the same there: each brings it home.
                At::Home if entry.home != 0 && entry.fresh => {
                    (new.home, new.fresh) = (entry.home, true);
                }
                _ => {
                    let from = self.place(v)?;
                    let float = self.f.type_of(v) == Type::F64;
                    if self.has_one_left(float) {
                        let r = self.free(float)?;
                        self.move_any(r, from)?;
                        new.at = At::Register(r);
                        // Where the block's other ways lead it may still be
                        // looked for as what the variable holds.
                        if entry.at == At::Home {
                            let n = self.entry(v).ok_or("a value that got lost")?;
                            self.state.values[n].at = new.at;
                            self.state.count[r as usize] += 1;
                        }
                    } else {
                        new.home = self.room(1);
                        new.since = self.known.place[to.index()];
                        new.fresh = true;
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
        // that had another use for the register loads it again. Where a value
        // has the register, or another variable, the word is at home.
        for n in 0..self.state.words.len() {
            let word = self.state.words[n];
            if !self.is_asked_in(to, word.var, &state) {
                continue;
            }
            let is_taken = state.words.iter().any(|other| other.r == word.r);
            if state.count[word.r as usize] == 0 && !is_taken {
                state.words.push(word);
                self.hold(word.r);
            } else if word.behind {
                self.go_home(word);
                self.state.words[n].behind = false;
            }
        }
        Ok(state)
    }

    /// Whether a block that begins with `state` asks for what the variable
    /// holds, or a value there is that.
    fn is_asked_in(&self, block: Block, var: Variable, state: &State) -> bool {
        let is = |e: &Entry| e.at == At::Variable(var);
        self.known.is_live(block, var) || state.values.iter().any(is)
    }

    /// Whether there is a register to write to that nothing holds on to.
    fn has_one_left(&self, float: bool) -> bool {
        self.free_ones(float) & !self.held != 0
    }

    /// Write to a word of the frame what is there or elsewhere.
    fn bring_home(&mut self, at: i32, from: Place) -> Result<(), Defect> {
        let from = match from {
            Place::Mem(from) if from == home(at) => return Ok(()),
            Place::Mem(from) => {
                self.asm.load(Size::Q, SPARE, from);
                Place::Reg(SPARE)
            }
            from => from,
        };
        self.put(home(at), Size::Q, from)
    }

    /// Whether a block that is rejoined finds what it needs where it is now.
    fn is_met(&self, to: Block) -> bool {
        let fixed = self.fixed[to.index()].as_ref();
        self.region == self.regions.of[to.index()]
            && fixed.is_some_and(|fixed| {
                let is_there = |entry: &Entry| match entry.at {
                    At::Register(r) => self.place(entry.v) == Ok(register(r)),
                    At::Home => self.is_home(entry),
                    At::Variable(_) => true,
                };
                let has = |word: &Word| self.word(word.var).is_some_and(|one| one.r == word.r);
                fixed.borrowed == self.state.borrowed
                    && fixed.values.iter().all(is_there)
                    && fixed.words.iter().all(has)
                    && self.late(to, fixed).next().is_none()
            })
    }

    /// The variables whose home is behind here and may not be where the block
    /// that is rejoined begins.
    fn late<'a>(&'a self, to: Block, fixed: &'a State) -> impl Iterator<Item = Word> + 'a {
        let behind = self.state.words.iter().filter(|word| word.behind);
        let late = behind.filter(move |word| {
            let same = |other: &Word| other.var == word.var && other.behind;
            self.is_asked_in(to, word.var, fixed) && !fixed.words.iter().any(same)
        });
        late.copied()
    }

    /// Bring what a block that is rejoined needs to where it finds it.
    fn meet(&mut self, to: Block) -> Result<(), Defect> {
        let fixed = self.fixed[to.index()].clone();
        let fixed = fixed.ok_or("a way back to a block that was not made")?;
        // First what is written home: its register may be another one's next.
        for word in self.late(to, &fixed).collect::<Vec<_>>() {
            self.go_home(word);
        }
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
        for word in &fixed.words {
            moves.push((word.r, self.variable(word.var)));
        }
        // What is borrowed there and not here is the caller's until now, and
        // what is borrowed here alone has to be it again.
        self.borrow_to(fixed.borrowed);
        self.moves(moves)?;
        self.give_back_to(fixed.borrowed);
        Ok(())
    }

    /// Something the books hold the pass to. What is not so is told behind the
    /// step, or at the end ([`Making::wrong`]).
    #[cfg(test)]
    fn asks(&self, is: bool, what: impl FnOnce() -> Defect) {
        if !is {
            self.wrong.borrow_mut().get_or_insert_with(what);
        }
    }

    /// What a block that others lead to as well takes to be so is so here, or can
    /// be made so: a variable that is asked for there is not lost, a value it
    /// takes for a variable's word is that, and a home it finds a value in is
    /// no other value's here.
    #[cfg(test)]
    fn can_meet(&self, to: Block) {
        let nothing = State::default();
        let there = match self.known.rejoined[to.index()] {
            true => self.fixed[to.index()].as_ref(),
            false => Some(&nothing),
        };
        let Some(there) = there else { return };
        for var in &self.state.lost {
            let asked = self.is_asked_in(to, *var, there);
            self.asks(!asked, || {
                format!("{to:?} asks for {var:?}, which is lost here")
            });
        }
        for entry in &there.values {
            let v = entry.v;
            let here = self.entry(v).map(|n| self.state.values[n]);
            if let At::Variable(var) = entry.at {
                let same = self.known.is_live(to, var) && !self.known.is_changed(to, var);
                let is = here.is_some_and(|here| here.at == entry.at);
                self.asks(same || is, || {
                    format!("{to:?} takes {v:?} for {var:?}: {here:?}")
                });
            }
            let needed = |e: &Entry| there.values.iter().any(|x| x.v == e.v);
            let other = |e: &Entry| e.v != v && e.home == entry.home && needed(e);
            let taken = entry.home != 0 && self.state.values.iter().any(other);
            self.asks(!taken, || {
                format!("{to:?} finds {v:?} where another one lies")
            });
        }
    }

    /// Where this block says of a block that others lead to as well what it finds
    /// where, that is still so when it has said the same of the next one.
    #[cfg(test)]
    fn is_still_so(&self, to: Block) {
        let there = self.fixed[to.index()].as_ref();
        let Some(there) = there.filter(|_| self.known.rejoined[to.index()]) else {
            return;
        };
        for word in &there.words {
            let is = self.word(word.var).is_some_and(|one| one.r == word.r);
            self.asks(is, || {
                format!("{to:?} finds {:?} in {} no more", word.var, word.r)
            });
        }
    }

    /// Whether a value has the same home here.
    fn is_home(&self, there: &Entry) -> bool {
        let here = self.entry(there.v).map(|n| self.state.values[n].home);
        here == Some(there.home)
    }

    fn end(&mut self, block: Block, end: &End, next: Option<Block>) -> Result<(), Defect> {
        let end = self.going(end);
        let (mut flags, mut by) = (None, None);
        match &end {
            End::Jump(to, with) => self.pass(*to, with)?,
            End::Branch(c, ..) => flags = Some(self.flags(*c)?),
            End::Return(with) => return self.leave(with),
            End::Table(n, ..) => {
                by = Some(self.reg(*n)?);
                self.used(*n);
            }
        }
        self.borrows = false;
        // Moves from here on touch no flags, and the register that a table is
        // gone by stays as it is: it is read behind them. `SPARE` would not
        // do, some of them go through it.
        self.holds_nothing();
        if let Some(r) = by {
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
        #[cfg(test)]
        on.iter().for_each(|to| self.is_still_so(*to));
        for to in on {
            if !self.known.rejoined[to.index()] {
                self.there[to.index()] = Some((self.state.clone(), self.region));
            }
        }
        let last = match (&end, flags, by) {
            (End::Jump(to, _), ..) => Some(*to),
            (End::Branch(_, then, other), Some(flags), _) => {
                self.branch(flags, block, *then, *other, next)
            }
            (End::Table(_, default, to), _, Some(by)) => {
                self.by_table(by, block, *default, to);
                None
            }
            _ => None,
        };
        if let Some(to) = last {
            if self.known.from[to.index()] != Some(block) {
                self.arrive(to)?;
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

    /// Jumps where the flags say so; the block that is left, which is gone on
    /// in from here.
    ///
    /// Where neither lies next, the way back of a loop is the one that the question jumps, if
    /// there is nothing to be done on it: a jump less for each turn.
    fn branch(
        &mut self,
        flags: Flags,
        block: Block,
        then: Block,
        other: Block,
        next: Option<Block>,
    ) -> Option<Block> {
        let (yes, no) = match flags {
            Flags::One(cc) => (cc, cc.otherwise()),
            Flags::Equal => {
                let to = self.way(block, other);
                self.jump_if(Cc::P, to);
                (Cc::E, Cc::Ne)
            }
            Flags::NotEqual => {
                let to = self.way(block, then);
                self.jump_if(Cc::P, to);
                (Cc::Ne, Cc::E)
            }
        };
        let turns = |to: Block| {
            let is_one = self.known.goes_back(self.f, block, to);
            is_one && self.regions.of[to.index()] == self.region && self.is_there(to)
        };
        if Some(then) == next || Some(other) != next && turns(other) && !turns(then) {
            let to = self.way(block, other);
            self.jump_if(no, to);
            return Some(then);
        }
        let to = self.way(block, then);
        self.jump_if(yes, to);
        Some(other)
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
                Place::Mem(_) if self.f.type_of(*v) == Type::F64 => Place::Xmm(self.xmm(*v)?),
                Place::Mem(_) => Place::Reg(self.reg(*v)?),
                Place::Reg(r) => {
                    self.hold(r.0);
                    Place::Reg(r)
                }
                Place::Xmm(x) => {
                    self.hold(any(x));
                    Place::Xmm(x)
                }
                constant => constant,
            };
            moves.push((param, from, *v));
        }
        for (param, from, _) in &moves {
            let at = home(self.home_of(*param));
            self.put(at, Size::Q, *from)?;
        }
        for (.., v) in moves {
            self.used(v);
        }
        Ok(())
    }

    /// Write to memory what is in a register or a constant.
    fn put(&mut self, to: Mem, size: Size, from: Place) -> Result<(), Defect> {
        let n = match from {
            Place::Reg(r) => {
                self.asm.store(size, to, r);
                return Ok(());
            }
            Place::Xmm(x) => {
                self.asm.fstore(to, x);
                return Ok(());
            }
            Place::Int(n) => n,
            Place::Float(bits) => bits as i64,
            Place::Mem(_) => return Err("from memory to memory".to_string()),
        };
        match (size, i32::try_from(n)) {
            (Size::Q, Err(_)) => {
                self.asm.mov_i(SPARE, n);
                self.asm.store(Size::Q, to, SPARE);
            }
            _ => self.asm.store_i(size, to, n as i32),
        }
        Ok(())
    }

    /// The way of a table that the `i32` in `by` counts to.
    fn by_table(&mut self, by: Reg, block: Block, default: Block, to: &[Block]) {
        self.asm.widen_d(SPARE, by);
        self.asm.alu_i(Alu::Cmp, Size::D, SPARE, to.len() as i32);
        let default = self.way(block, default);
        self.jump_if(Cc::Ae, default);
        // `RAX` makes room for the table's address, and has its own back
        // where it goes on.
        let ways: Vec<To> = to.iter().map(|to| self.way(block, *to)).collect();
        self.asm.store(Size::Q, home(self.aside), Reg::RAX);
        let table = self.asm.lea_here(Reg::RAX, 0);
        self.asm.load_signed(
            SPARE,
            Mem {
                base: Reg::RAX,
                index: Some((SPARE, 2)),
                disp: 0,
            },
        );
        self.asm.alu(Alu::Add, Size::Q, SPARE, Reg::RAX);
        self.asm.load(Size::Q, Reg::RAX, home(self.aside));
        self.asm.jmp_to(SPARE);
        self.stop();
        self.tables.push((table, ways));
    }

    fn leave(&mut self, with: &[Value]) -> Result<(), Defect> {
        let mut moves = Vec::new();
        let common = match self.f.signature.is_a_body {
            true => &BODIES.common[..],
            false => &[],
        };
        let mut ints = [Reg::RAX.0, Reg::RDX.0].iter().chain(common);
        let mut floats = [Xmm(0), Xmm(1)].into_iter();
        for v in with {
            let to = match self.f.type_of(*v) {
                Type::F64 => floats.next().map(any),
                _ => ints.next().copied(),
            };
            moves.push((to.ok_or("more results than two")?, self.place(*v)?));
        }
        // Nobody asks for the flags any more. A zero is shorter so, and a
        // number with one bit in its upper half has a part of its own for
        // that, which others may have too.
        let (known, moves): (Vec<_>, Vec<_>) = moves
            .into_iter()
            .partition(|(_, from)| matches!(from, Place::Int(_)));
        self.moves(moves)?;
        for v in with {
            self.used(*v);
        }
        for (r, from) in known {
            self.part();
            match from {
                Place::Int(n) if n >> 32 > 0 && (n >> 32).count_ones() == 1 => {
                    self.constant(Reg(r), i64::from(n as u32));
                    self.part();
                    self.asm.set_bit(Reg(r), n.ilog2() as u8);
                }
                Place::Int(n) => self.constant(Reg(r), n),
                _ => {}
            }
        }
        // One way out for all that have as many registers to give back, where
        // it is long.
        loop {
            self.part();
            let left = self.state.borrowed;
            let long = self.saved.len() + left > 1;
            if self.left_at[left].is_some() && long && !self.runs() {
                self.jump(To::Out(left));
                return Ok(());
            }
            self.left_at[left].get_or_insert(self.asm.code.len());
            if left == 0 {
                break;
            }
            self.give_back_to(left - 1);
        }
        for (r, at) in self.saved.clone() {
            match register(r) {
                Place::Xmm(x) => self.asm.fload(x, home(at)),
                _ => self.asm.load(Size::Q, Reg(r), home(at)),
            }
        }
        self.asm.leave();
        self.asm.ret();
        self.stop();
        Ok(())
    }

    /// All of these at once: what one is moved from may be what another is
    /// moved to.
    fn moves(&mut self, moves: Vec<(Any, Place)>) -> Result<(), Defect> {
        let from = |place: &Place| match place {
            Place::Reg(r) => Some(r.0),
            Place::Xmm(x) => Some(any(*x)),
            _ => None,
        };
        let aside = |to: Any| if to >= 16 { any(SPARE_FLOAT) } else { SPARE.0 };
        for (to, place) in in_order(moves, from, register, aside) {
            if to != aside(to) {
                self.part();
            }
            self.move_any(to, place)?;
        }
        Ok(())
    }

    fn move_any(&mut self, to: Any, from: Place) -> Result<(), Defect> {
        match register(to) {
            Place::Xmm(x) => self.move_to_float(x, from),
            _ => self.move_to(Reg(to), from),
        }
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
                Type::F64 => any(self.xmm(v)?),
                _ => self.reg(v)?.0,
            };
            let at = self.home_of(v);
            self.store_any(home(at), r);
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
                Place::Xmm(x) if kept.is_none() => any(x),
                from => {
                    // Not over what is written.
                    match self.place(v)? {
                        Place::Reg(r) => self.hold(r.0),
                        Place::Xmm(x) => self.hold(any(x)),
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
        // It has a word again, in its own register or in another.
        #[cfg(test)]
        self.state.lost.retain(|x| *x != var);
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
            #[cfg(test)]
            for (other, its) in &self.regions.all[self.region].kept {
                if *its == r && *other != var {
                    self.state.lost.push(*other);
                }
            }
            self.used(v);
            return Ok(());
        }
        self.state.words.retain(|word| word.var != var);
        let from = match self.place(v)? {
            Place::Mem(_) if self.f.type_of(v) == Type::F64 => Place::Xmm(self.xmm(v)?),
            // It's loaded to where a block ahead looks for it.
            Place::Mem(at) => match self.is_soon(var).filter(|_| !self.is_unread(v)) {
                Some(r) => {
                    self.asm.load(Size::Q, r, at);
                    self.learn(v, r.0);
                    self.hold(r.0);
                    Place::Reg(r)
                }
                None => Place::Reg(self.reg(v)?),
            },
            Place::Int(n) => match self.is_soon(var) {
                Some(r) => {
                    self.constant(r, n);
                    Place::Reg(r)
                }
                None => Place::Int(n),
            },
            from => from,
        };
        // The register has it, for as long as that is not another variable's
        // own, which may be written to. A constant that nobody asks for soon
        // has none, and goes home.
        let r = match from {
            Place::Reg(r) => Some(r.0),
            Place::Xmm(x) => Some(any(x)),
            _ => None,
        };
        match r.filter(|r| !self.is_kept(*r)) {
            Some(r) => {
                let behind = true;
                self.state.words.push(Word { var, r, behind });
            }
            None => self.put(self.home_of_variable(var), Size::Q, from)?,
        }
        self.used(v);
        Ok(())
    }

    /// A register that has nothing, for a constant or a word of the frame that is
    /// written to the variable, if the way that runs asks for that soon: the one that a
    /// block ahead finds the variable in, or any.
    fn is_soon(&mut self, var: Variable) -> Option<Reg> {
        let Ahead::Rest(block, _) = self.ahead else {
            return None;
        };
        if !self.runs() || self.f.variables()[var.index()] == Type::F64 {
            return None;
        }
        let later = self
            .later
            .get_or_insert_with(|| Later::of(self.f, &self.known));
        if later.of_variable(var, self.made).saturating_sub(self.made) > SOON {
            return None;
        }
        let (values, words) = self.full_ones();
        let open = self.free_ones(false) & !self.held & !values & !words;
        let mut there = None;
        self.known.each_way(self.f, block, |to| {
            let fixed = self.fixed[to.index()].as_ref();
            let its = fixed.and_then(|fixed| fixed.words.iter().find(|word| word.var == var));
            there = there.or(its.map(|word| word.r).filter(|r| open >> r & 1 != 0));
        });
        there.or(first_of(open)).map(Reg)
    }

    // ----- questions ---------------------------------------------------------------

    /// The flags say whether `c` is not zero.
    fn flags(&mut self, c: Value) -> Result<Flags, Defect> {
        match self.asked.take() {
            Some((v, asked)) if v == c => {
                self.used(c);
                self.ask(asked)
            }
            _ => {
                let size = size(self.f.type_of(c));
                match self.operand(c)? {
                    Place::Mem(at) => self.asm.alu_i_to_m(Alu::Cmp, size, at, 0),
                    Place::Int(n) => {
                        self.asm.mov_i(SPARE, n);
                        self.asm.test(size, SPARE, SPARE);
                    }
                    Place::Reg(r) if size == Size::Q && self.is_told(r) => {}
                    Place::Reg(r) => self.asm.test(size, r, r),
                    _ => return Err("a float asked whether it is zero".to_string()),
                }
                self.used(c);
                Ok(Flags::One(Cc::Ne))
            }
        }
    }

    /// The flags have the answer to `asked`. They have it still if it was asked just before, with
    /// nothing but choices since.
    fn ask(&mut self, asked: Asked) -> Result<Flags, Defect> {
        let kept = self.kept.filter(|(was, ..)| *was == asked);
        if let Some((.., flags, _)) = kept.filter(|_| self.has_its_flags()) {
            match asked {
                Asked::Ints(_, x, y) | Asked::Floats(_, x, y) => {
                    self.used(x);
                    self.used(y);
                }
                Asked::IntAndConstant(_, x, _) => self.used(x),
                Asked::Answered(_) => {}
            }
            return Ok(flags);
        }
        let flags = self.ask_anew(asked)?;
        self.kept = Some((asked, flags, self.asm.code.len()));
        Ok(flags)
    }

    /// Whether the flags are those of the last question still.
    fn has_its_flags(&self) -> bool {
        self.kept
            .is_some_and(|(.., end)| end == self.asm.code.len())
    }

    /// Whatever was put into the code since `had` said so moves something, and no flag.
    fn keep_flags(&mut self, had: bool) {
        if let Some((.., end)) = self.kept.as_mut().filter(|_| had) {
            *end = self.asm.code.len();
        }
    }

    fn ask_anew(&mut self, asked: Asked) -> Result<Flags, Defect> {
        match asked {
            Asked::Answered(cc) => Ok(Flags::One(cc)),
            Asked::IntAndConstant(how, x, n) => self.compare(how, x, n),
            Asked::Ints(how, x, y) => {
                if let Place::Int(n) = self.place(y)? {
                    self.used(y);
                    return self.compare(how, x, n);
                }
                if let Place::Int(n) = self.place(x)? {
                    self.used(x);
                    return self.compare(turned(how), y, n);
                }
                let (how, x, y) = match self.is_unread(x) {
                    true => (turned(how), y, x),
                    false => (how, x, y),
                };
                let size = size(self.f.type_of(x));
                let a = self.reg(x)?;
                match self.operand(y)? {
                    Place::Mem(at) => self.asm.alu_m(Alu::Cmp, size, a, at),
                    Place::Reg(b) => self.asm.alu(Alu::Cmp, size, a, b),
                    _ => return Err("an int compared with a float".to_string()),
                }
                self.used(x);
                self.used(y);
                Ok(Flags::One(cc(how)))
            }
            Asked::Floats(how, x, y) => {
                // Less is said as greater, so that no order says no.
                let (x, y, flags) = match how {
                    FloatCC::Equal => (x, y, Flags::Equal),
                    FloatCC::NotEqual => (x, y, Flags::NotEqual),
                    FloatCC::LessThan => (y, x, Flags::One(Cc::A)),
                    FloatCC::LessThanOrEqual => (y, x, Flags::One(Cc::Ae)),
                    FloatCC::GreaterThan => (x, y, Flags::One(Cc::A)),
                    FloatCC::GreaterThanOrEqual => (x, y, Flags::One(Cc::Ae)),
                    FloatCC::Unordered => (x, y, Flags::One(Cc::P)),
                };
                // Which of the two comes first says nothing here.
                let is_either = matches!(flags, Flags::Equal | Flags::NotEqual | Flags::One(Cc::P));
                let (x, y) = match is_either && self.is_unread(x) {
                    true => (y, x),
                    false => (x, y),
                };
                let a = self.xmm(x)?;
                match self.float_operand(y)? {
                    Place::Mem(at) => self.asm.fcmp_m(a, at),
                    Place::Xmm(b) => self.asm.fcmp(a, b),
                    _ => return Err("a float compared with an int".to_string()),
                }
                self.used(x);
                self.used(y);
                Ok(flags)
            }
        }
    }

    /// The flags of an int and a constant.
    fn compare(&mut self, how: IntCC, x: Value, n: i64) -> Result<Flags, Defect> {
        let ty = self.f.type_of(x);
        let (size, n) = (size(ty), narrow(ty, n));
        match (self.place(x)?, i32::try_from(n)) {
            (Place::Mem(at), Ok(n)) if self.left(x) == 1 => {
                self.asm.alu_i_to_m(Alu::Cmp, size, at, n);
            }
            (_, Ok(0)) => {
                let a = self.reg(x)?;
                // What was just made has its flags, but for what an overflow
                // says beside the sign.
                let known = match how {
                    IntCC::Equal | IntCC::NotEqual => Some(cc(how)),
                    IntCC::SignedLessThan => Some(Cc::S),
                    IntCC::SignedGreaterThanOrEqual => Some(Cc::Ns),
                    _ => None,
                };
                if let (Some(known), Size::Q, true) = (known, size, self.is_told(a)) {
                    self.used(x);
                    return Ok(Flags::One(known));
                }
                self.asm.test(size, a, a);
            }
            (_, Ok(n)) => {
                let a = self.reg(x)?;
                self.asm.alu_i(Alu::Cmp, size, a, n);
            }
            (_, Err(_)) => {
                let a = self.reg(x)?;
                self.asm.mov_i(SPARE, n);
                self.asm.alu(Alu::Cmp, size, a, SPARE);
            }
        }
        self.used(x);
        Ok(Flags::One(cc(how)))
    }

    /// The second of two floats, from memory where it is there and nobody
    /// asks for it again soon.
    fn float_operand(&mut self, v: Value) -> Result<Place, Defect> {
        match self.place(v)? {
            Place::Mem(at) if self.is_done_with(v) => Ok(Place::Mem(at)),
            _ => self.xmm(v).map(Place::Xmm),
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
        let flags = self.ask(asked)?;
        // Nothing from here on touches the flags.
        let to = self.target()?;
        match flags {
            Flags::One(cc) => self.asm.set(cc, to),
            Flags::Equal | Flags::NotEqual => {
                let (a, b, both) = match flags {
                    Flags::Equal => (Cc::E, Cc::Np, Alu::And),
                    _ => (Cc::Ne, Cc::P, Alu::Or),
                };
                self.asm.set(a, to);
                self.asm.set(b, SPARE);
                self.asm.alu(both, Size::D, to, SPARE);
            }
        }
        self.make(v, to.0);
        Ok(())
    }

    // ----- operations ----------------------------------------------------------------

    fn alu(&mut self, op: Alu, size: Size, to: Reg, with: Place) -> Result<(), Defect> {
        match with {
            Place::Reg(r) => self.asm.alu(op, size, to, r),
            Place::Mem(at) => self.asm.alu_m(op, size, to, at),
            Place::Int(n) => self.asm.alu_i(op, size, to, n as i32),
            _ => return Err("an int put together with a float".to_string()),
        }
        Ok(())
    }

    /// Which of two goes first, where it does not matter to the result: the one that lies where
    /// the result is wanted, one that is lost anyway, and a constant last.
    fn in_order(&self, x: Value, y: Value) -> (Value, Value) {
        let is_there = |v: Value| match (self.wanted, self.place(v)) {
            (Some(to), Ok(place)) => place == register(to),
            _ => false,
        };
        let constant = |v: Value| matches!(self.known.same[v.index()], Some(Same::Int(_)));
        let turn = match (constant(x), constant(y)) {
            (true, false) => true,
            (false, false) if self.is_unread(x) => true,
            (false, false) if self.is_unread(y) => false,
            (false, false) if is_there(x) || is_there(y) => is_there(y),
            (false, false) => !self.is_last(x) && self.is_last(y),
            _ => false,
        };
        if turn {
            (y, x)
        } else {
            (x, y)
        }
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
                let size = match self.f.type_of(*x) {
                    Type::I64 => Size::Q,
                    _ => Size::D,
                };
                let (op, turns) = match op {
                    IntOp::Add => (Alu::Add, true),
                    IntOp::And => (Alu::And, true),
                    IntOp::Or => (Alu::Or, true),
                    _ => (Alu::Sub, false),
                };
                let (x, y) = if turns {
                    self.in_order(*x, *y)
                } else {
                    (*x, *y)
                };
                let with = self.operand(y)?;
                let to = match (op, self.place(x)?, with) {
                    // The sum in a third register.
                    (Alu::Add, Place::Reg(base), Place::Reg(index))
                        if !self.is_last(x) && self.wanted != Some(base.0) =>
                    {
                        self.hold(base.0);
                        let to = self.target()?;
                        let index = Some((index, 0));
                        self.asm.lea(
                            to,
                            Mem {
                                base,
                                index,
                                disp: 0,
                            },
                        );
                        self.used(x);
                        to
                    }
                    _ => {
                        let to = self.take(x)?;
                        self.alu(op, size, to, with)?;
                        self.tells(to, size);
                        to
                    }
                };
                self.used(y);
                self.make(v, to.0);
            }
            Op::IntImmOp(op, x, n) => {
                let to = self.with_constant(*op, *x, *n)?;
                self.make(v, to.0);
            }
            Op::IntNeg(x) => {
                let to = self.take(*x)?;
                self.asm.neg(to);
                self.make(v, to.0);
            }
            Op::Checked(op, x, y) => {
                let (x, y) = match op {
                    CheckedOp::Sub | CheckedOp::Take => (*x, *y),
                    CheckedOp::Add | CheckedOp::Mul => self.in_order(*x, *y),
                };
                let with = self.operand(y)?;
                let to = match (op, with) {
                    (CheckedOp::Mul, Place::Int(n)) => {
                        let from = self.reg(x)?;
                        self.used(x);
                        let to = self.target()?;
                        self.asm.imul_i(to, from, n as i32);
                        to
                    }
                    (CheckedOp::Mul, with) => {
                        let to = self.take(x)?;
                        match with {
                            Place::Mem(at) => self.asm.imul_m(to, at),
                            Place::Reg(r) => self.asm.imul(to, r),
                            _ => return Err("an int times a float".to_string()),
                        }
                        to
                    }
                    (op, with) => {
                        let to = self.take(x)?;
                        let is = if *op == CheckedOp::Add {
                            Alu::Add
                        } else {
                            Alu::Sub
                        };
                        self.alu(is, Size::Q, to, with)?;
                        self.tells(to, Size::Q);
                        to
                    }
                };
                self.used(y);
                self.make(v, to.0);
                // The register that was wanted was for the result.
                self.wanted = None;
                let over = value(makes.start + 1);
                if self.known.uses[over.index()] > 0 {
                    // To write a variable touches no flags.
                    let end = self.f.steps_of(block).end;
                    let next = after.and_then(|at| {
                        let mut left = (at..end).filter(|at| !self.known.idle[*at]);
                        left.find(|at| !matches!(self.f.step(*at).0, Step::Write(..)))
                    });
                    // The sign and an overflow say together what the comparison would.
                    let over_is = match op {
                        CheckedOp::Take => Cc::L,
                        CheckedOp::Add | CheckedOp::Sub | CheckedOp::Mul => Cc::O,
                    };
                    self.question(over, Asked::Answered(over_is), next)?;
                }
            }
            Op::FloatOp(op, x, y) => {
                let (op, turns) = match op {
                    FloatOp::Add => (Sse::Add, true),
                    FloatOp::Mul => (Sse::Mul, true),
                    FloatOp::Sub => (Sse::Sub, false),
                    FloatOp::Div => (Sse::Div, false),
                };
                let (x, y) = if turns {
                    self.in_order(*x, *y)
                } else {
                    (*x, *y)
                };
                let with = self.float_operand(y)?;
                let to = self.take_xmm(x)?;
                self.sse(op, to, with)?;
                self.used(y);
                self.make(v, any(to));
            }
            Op::Sqrt(x) => {
                let with = self.float_operand(*x)?;
                let to = self.target_xmm()?;
                self.sse(Sse::Sqrt, to, with)?;
                self.used(*x);
                self.make(v, any(to));
            }
            Op::FloatNeg(x) => {
                let to = self.take_xmm(*x)?;
                self.asm.mov_i(SPARE, i64::MIN);
                self.asm.fbits(SPARE_FLOAT, SPARE);
                self.asm.fxor(to, SPARE_FLOAT);
                self.make(v, any(to));
            }
            Op::IntCmp(how, x, y) => self.question(v, Asked::Ints(*how, *x, *y), after)?,
            Op::IntCmpImm(how, x, n) => {
                self.question(v, Asked::IntAndConstant(*how, *x, *n), after)?;
            }
            Op::FloatCmp(how, x, y) => self.question(v, Asked::Floats(*how, *x, *y), after)?,
            Op::ToInt(x) => {
                let from = self.xmm(*x)?;
                self.used(*x);
                let to = self.target()?;
                self.asm.int_of(to, from);
                self.make(v, to.0);
            }
            Op::ToFloat(x) => {
                let from = match self.place(*x)? {
                    Place::Mem(at) if self.left(*x) == 1 => Place::Mem(at),
                    _ => Place::Reg(self.reg(*x)?),
                };
                let to = self.target_xmm()?;
                self.asm.fzero(to);
                match from {
                    Place::Mem(at) => self.asm.float_of_m(to, at),
                    Place::Reg(from) => self.asm.float_of(to, from),
                    _ => return Err("a float for an int".to_string()),
                }
                self.used(*x);
                self.make(v, any(to));
            }
            Op::Bits(Type::F64, x) => {
                let from = self.operand(*x)?;
                let to = self.target_xmm()?;
                match from {
                    Place::Mem(at) => self.asm.fload(to, at),
                    Place::Reg(r) => self.asm.fbits(to, r),
                    Place::Int(n) => self.float(to, n as u64),
                    _ => return Err("the bits of a float as a float".to_string()),
                }
                self.used(*x);
                self.make(v, any(to));
            }
            Op::Bits(_, x) => {
                let from = self.place(*x)?;
                if let Place::Xmm(x) = from {
                    self.hold(any(x));
                }
                let to = self.target()?;
                match from {
                    Place::Xmm(x) => self.asm.bits(to, x),
                    Place::Mem(at) => self.asm.load(Size::Q, to, at),
                    Place::Float(n) => self.asm.mov_i(to, n as i64),
                    _ => return Err("the bits of an int as an int".to_string()),
                }
                self.used(*x);
                self.make(v, to.0);
            }
            Op::Widen(_, x) => {
                let from = self.place(*x)?;
                let narrow = size(self.f.type_of(*x));
                let to = match self.is_last(*x) && self.wanted.is_none() {
                    true => self.take(*x)?,
                    false => {
                        if let Place::Reg(r) = from {
                            self.hold(r.0);
                        }
                        let to = self.target()?;
                        self.used(*x);
                        to
                    }
                };
                match (from, narrow) {
                    (Place::Reg(r), Size::B) => self.asm.widen_b(to, r),
                    (Place::Reg(r), _) => self.asm.widen_d(to, r),
                    (Place::Mem(at), Size::B) => self.asm.load_b(to, at),
                    (Place::Mem(at), _) => self.asm.load(Size::D, to, at),
                    (Place::Int(n), Size::B) => self.asm.mov_i(to, i64::from(n as u8)),
                    (Place::Int(n), _) => self.asm.mov_i(to, i64::from(n as u32)),
                    _ => return Err("a float made wider".to_string()),
                }
                self.make(v, to.0);
            }
            Op::Narrow(_, x) => {
                // The same word: what lies above a narrow int says nothing.
                match self.variable_of(*x) {
                    Some(var) => {
                        #[cfg(test)]
                        if self.beside.contains(&(*x, var)) {
                            self.beside.push((v, var));
                        }
                        self.read(var, v)?
                    }
                    None => {
                        let from = self.reg(*x)?;
                        self.make(v, from.0);
                    }
                }
                self.used(*x);
            }
            Op::Select(c, x, y) => self.select(v, *c, *x, *y)?,
            Op::Load(ty, ..) | Op::LoadBy(ty, ..) => {
                let from = match op {
                    Op::LoadBy(_, at, index, on) => self.by_index(*at, *index, *on)?,
                    Op::Load(_, at, on) => {
                        let from = Mem::at(self.reg(*at)?, *on);
                        self.used(*at);
                        from
                    }
                    _ => return Err("a read of another kind".to_string()),
                };
                if self.is_left(op, v, after) {
                    self.unread = Some(Unread { v, at: from });
                    self.wanted = None;
                    return Ok(());
                }
                if *ty == Type::F64 {
                    let to = self.target_xmm()?;
                    self.asm.fload(to, from);
                    self.make(v, any(to));
                    return Ok(());
                }
                let to = self.target()?;
                match ty {
                    Type::I8 => self.asm.load_b(to, from),
                    ty => self.asm.load(size(*ty), to, from),
                }
                self.make(v, to.0);
            }
            Op::Load16(at, on) | Op::Load32(at, on) => {
                let from = Mem::at(self.reg(*at)?, *on);
                self.used(*at);
                let to = self.target()?;
                match op {
                    Op::Load16(..) => self.asm.load_w(to, from),
                    _ => self.asm.load(Size::D, to, from),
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
            Op::AddTo(at, on, n) | Op::AddToCmp(_, at, on, n) => {
                let to = Mem::at(self.reg(*at)?, *on);
                self.used(*at);
                self.asm.alu_i_to_m(Alu::Add, Size::Q, to, *n as i32);
                if let Op::AddToCmp(how, ..) = op {
                    self.question(v, Asked::Answered(cc(*how)), after)?;
                }
            }
            Op::SlotLoad(slot, on) => {
                let to = self.target()?;
                self.asm.load(Size::Q, to, self.in_slot(*slot, *on));
                self.make(v, to.0);
            }
            Op::SlotStore(x, slot, on) => {
                let from = self.in_hand(*x)?;
                self.put(self.in_slot(*slot, *on), Size::Q, from)?;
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

    /// The word that lies `on` bytes and eight times `index` behind `at`. Both are used by it,
    /// and their registers are held for the instruction in hand.
    fn by_index(&mut self, at: Value, index: Value, on: i32) -> Result<Mem, Defect> {
        let base = self.reg(at)?;
        let by = self.reg(index)?;
        self.used(at);
        self.used(index);
        Ok(Mem {
            base,
            index: Some((by, 3)),
            disp: on,
        })
    }

    /// Where a value is that is written to memory: a register or a constant.
    fn in_hand(&mut self, v: Value) -> Result<Place, Defect> {
        match self.place(v)? {
            Place::Int(n) => Ok(Place::Int(n)),
            Place::Float(n) => Ok(Place::Float(n)),
            _ if self.f.type_of(v) == Type::F64 => self.xmm(v).map(Place::Xmm),
            _ => self.reg(v).map(Place::Reg),
        }
    }

    fn sse(&mut self, op: Sse, to: Xmm, with: Place) -> Result<(), Defect> {
        match with {
            Place::Xmm(x) => self.asm.sse(op, to, x),
            Place::Mem(at) => self.asm.sse_m(op, to, at),
            _ => return Err("a float put together with an int".to_string()),
        }
        Ok(())
    }

    /// An int and a constant: the register the result is in.
    fn with_constant(&mut self, op: IntImmOp, x: Value, n: i64) -> Result<Reg, Defect> {
        let ty = self.f.type_of(x);
        let n = narrow(ty, n);
        let size = if ty == Type::I64 { Size::Q } else { Size::D };
        let short = i32::try_from(n).ok();
        match op {
            IntImmOp::Add => {
                let own = self.place(x)? == self.wanted.map_or(Place::Int(0), register);
                if let (Place::Reg(base), Some(disp), false) =
                    (self.place(x)?, short, self.is_last(x) || own)
                {
                    self.hold(base.0);
                    let to = self.target()?;
                    self.asm.lea(to, Mem::at(base, disp));
                    self.used(x);
                    return Ok(to);
                }
            }
            IntImmOp::Mul => {
                if let (2, Place::Reg(base), false) = (n, self.place(x)?, self.is_last(x)) {
                    self.hold(base.0);
                    self.used(x);
                    let to = self.target()?;
                    let index = Some((base, 0));
                    self.asm.lea(
                        to,
                        Mem {
                            base,
                            index,
                            disp: 0,
                        },
                    );
                    return Ok(to);
                }
                if n > 0 && n.count_ones() == 1 {
                    let to = self.take(x)?;
                    if n > 1 {
                        self.asm.shl(to, n.trailing_zeros() as u8);
                    }
                    return Ok(to);
                }
                if let Some(n) = short {
                    let from = self.reg(x)?;
                    self.used(x);
                    let to = self.target()?;
                    self.asm.imul_i(to, from, n);
                    return Ok(to);
                }
                let to = self.take(x)?;
                self.asm.mov_i(SPARE, n);
                self.asm.imul(to, SPARE);
                return Ok(to);
            }
            IntImmOp::ShiftDown => {
                let to = self.take(x)?;
                if n > 0 {
                    self.asm.shr(to, n as u8);
                }
                return Ok(to);
            }
            IntImmOp::Or | IntImmOp::Xor => {}
        }
        let to = self.take(x)?;
        let op = match op {
            IntImmOp::Add => Alu::Add,
            IntImmOp::Or => Alu::Or,
            _ => Alu::Xor,
        };
        match short {
            Some(n) => self.asm.alu_i(op, size, to, n),
            None => {
                self.asm.mov_i(SPARE, n);
                self.asm.alu(op, size, to, SPARE);
            }
        }
        self.tells(to, size);
        Ok(to)
    }

    /// Whether the flags tell of what is in the register, as a test of it
    /// would.
    fn is_told(&self, r: Reg) -> bool {
        self.told == Some((r, self.asm.code.len()))
    }

    /// The flags tell of what was just made in a register, and do until the
    /// next instruction.
    fn tells(&mut self, r: Reg, size: Size) {
        self.told = (size == Size::Q).then_some((r, self.asm.code.len()));
    }

    /// Nothing that is still needed is in the register: it goes to another
    /// one where there is one, and home where there is none.
    fn clear(&mut self, r: Reg) {
        let is = |e: &Entry| e.at == At::Register(r.0) && self.left(e.v) > 0;
        if self.state.values.iter().any(is) || self.lost_with(1 << r.0) != 0 {
            let (values, words) = self.full_ones();
            let open = self.free_ones(false) & !(self.held | values | words | 1 << r.0);
            if let Some(to) = first_of(open) {
                self.shift(r.0, to);
            }
        }
        self.give_up(r.0);
    }

    /// By a constant: a product's upper half says how often it goes, and a
    /// division takes three times as long (Granlund and Montgomery; the number
    /// is found as Warren does).
    fn divide_by(&mut self, x: Value, by: i64, whole: bool) -> Result<Reg, Defect> {
        let from = self.reg(x)?;
        let size = by.unsigned_abs();
        if size.is_power_of_two() {
            let power = size.trailing_zeros() as u8;
            let to = self.free_reg()?;
            match (power, whole) {
                (0, true) => self.asm.mov(to, from),
                (0, false) => self.asm.zero(to),
                _ => {
                    // One below zero is moved up first, so that what is cut
                    // off is towards zero.
                    self.asm.mov(SPARE, from);
                    self.asm.sar(SPARE, 63);
                    self.asm.shr(SPARE, 64 - power);
                    let index = Some((SPARE, 0));
                    let sum = Mem {
                        index,
                        ..Mem::at(from, 0)
                    };
                    self.asm.lea(to, sum);
                    let mask = i32::try_from(size as i64 - 1);
                    if whole {
                        self.asm.sar(to, power);
                    } else if let Ok(mask) = mask {
                        // What is cut off, less what it was moved up by.
                        self.asm.alu_i(Alu::And, Size::D, to, mask);
                        self.asm.alu(Alu::Sub, Size::Q, to, SPARE);
                    } else {
                        let mask = (size as i64).wrapping_neg();
                        self.alu_constant(Alu::And, to, mask);
                        self.asm.neg(to);
                        self.asm.alu(Alu::Add, Size::Q, to, from);
                    }
                }
            }
            if whole && by < 0 {
                self.asm.neg(to);
            }
            self.used(x);
            return Ok(to);
        }
        // `x` stands by, out of the two registers of the product.
        self.hold(Reg::RAX.0);
        self.hold(Reg::RDX.0);
        let aside = match from == Reg::RAX || from == Reg::RDX {
            true => {
                let to = self.free_reg()?;
                self.asm.mov(to, from);
                to
            }
            false => from,
        };
        self.hold(aside.0);
        self.used(x);
        self.clear(Reg::RAX);
        self.clear(Reg::RDX);
        let (times, shift) = reciprocal(by);
        self.asm.mov_i(Reg::RAX, times);
        self.asm.imul_whole(aside);
        if by > 0 && times < 0 {
            self.asm.alu(Alu::Add, Size::Q, Reg::RDX, aside);
        } else if by < 0 && times > 0 {
            self.asm.alu(Alu::Sub, Size::Q, Reg::RDX, aside);
        }
        if shift > 0 {
            self.asm.sar(Reg::RDX, shift);
        }
        // Towards zero: one more where it is below.
        self.asm.mov(SPARE, Reg::RDX);
        self.asm.shr(SPARE, 63);
        self.asm.alu(Alu::Add, Size::Q, Reg::RDX, SPARE);
        if whole {
            return Ok(Reg::RDX);
        }
        match i32::try_from(by) {
            Ok(by) => self.asm.imul_i(Reg::RDX, Reg::RDX, by),
            Err(_) => {
                self.asm.mov_i(SPARE, by);
                self.asm.imul(Reg::RDX, SPARE);
            }
        }
        self.asm.mov(Reg::RAX, aside);
        self.asm.alu(Alu::Sub, Size::Q, Reg::RAX, Reg::RDX);
        Ok(Reg::RAX)
    }

    /// `to = to op n`, by way of the spare register where it has to be.
    fn alu_constant(&mut self, op: Alu, to: Reg, n: i64) {
        match i32::try_from(n) {
            Ok(n) => self.asm.alu_i(op, Size::Q, to, n),
            Err(_) => {
                self.asm.mov_i(SPARE, n);
                self.asm.alu(op, Size::Q, to, SPARE);
            }
        }
    }

    /// The machine divides `RDX:RAX`, and leaves both results there.
    fn divide(&mut self, x: Value, y: Value, whole: bool) -> Result<Reg, Defect> {
        if let Place::Int(by) = self.place(y)? {
            if by != 0 && !matches!(self.place(x)?, Place::Int(_)) {
                self.used(y);
                return self.divide_by(x, by, whole);
            }
        }
        let of = self.place(x)?;
        if let Place::Reg(r) = of {
            self.hold(r.0);
        }
        // The divisor is in neither of the two.
        let by = match self.place(y)? {
            Place::Reg(r) if r != Reg::RAX && r != Reg::RDX => r,
            from => {
                self.move_to(SPARE, from)?;
                SPARE
            }
        };
        for r in [by, Reg::RAX, Reg::RDX] {
            self.hold(r.0);
        }
        self.used(x);
        self.used(y);
        self.clear(Reg::RAX);
        self.clear(Reg::RDX);
        self.move_to(Reg::RAX, of)?;
        self.asm.cqo();
        self.asm.idiv(by);
        self.faults
            .extend([Fault::DivisionByZero, Fault::DivisionOverflow]);
        Ok(if whole { Reg::RAX } else { Reg::RDX })
    }

    /// One of two, by what the flags say.
    fn select(&mut self, v: Value, c: Value, x: Value, y: Value) -> Result<(), Defect> {
        // Equal floats take two flags to say so and one of two to say no, so
        // the second value is the one that is put over the first.
        let equal = matches!(self.asked, Some((q, Asked::Floats(FloatCC::Equal, ..))) if q == c);
        let (over, under) = if equal { (y, x) } else { (x, y) };
        // The question is read after the first of the two is where the result
        // goes to.
        let asks = match self.asked {
            Some((q, Asked::Ints(_, a, b) | Asked::Floats(_, a, b))) if q == c => vec![a, b],
            Some((q, Asked::IntAndConstant(_, a, _))) if q == c => vec![a],
            _ => vec![c],
        };
        for v in asks {
            if self
                .wanted
                .is_some_and(|r| self.place(v) == Ok(register(r)))
            {
                self.wanted = None;
            }
        }
        if self.f.type_of(v) == Type::F64 {
            let from = self.xmm(over)?;
            let to = self.take_xmm(under)?;
            let flags = self.flags(c)?;
            let mut to_end = Vec::new();
            match flags {
                Flags::One(cc) => to_end.push(self.asm.jcc_near(cc.otherwise(), 0)),
                Flags::Equal | Flags::NotEqual => {
                    let there = self.asm.jcc_near(Cc::P, 0);
                    to_end.push(self.asm.jcc_near(Cc::E, 0));
                    self.near(there);
                }
            }
            self.asm.fmov(to, from);
            for at in to_end {
                self.near(at);
            }
            self.used(over);
            self.make(v, any(to));
            return Ok(());
        }
        let had = self.has_its_flags();
        let from = match self.operand(over)? {
            Place::Int(n) => {
                let r = self.free_reg()?;
                self.asm.mov_i(r, n);
                Place::Reg(r)
            }
            // The flags may need the spare one.
            Place::Reg(SPARE) => {
                let r = self.free_reg()?;
                self.asm.mov(r, SPARE);
                Place::Reg(r)
            }
            from => from,
        };
        let to = self.take(under)?;
        self.keep_flags(had);
        let ccs: &[Cc] = match self.flags(c)? {
            Flags::One(cc) => &[cc],
            Flags::Equal | Flags::NotEqual => &[Cc::Ne, Cc::P],
        };
        let had = self.has_its_flags();
        for cc in ccs {
            match from {
                Place::Reg(r) => self.asm.cmov(*cc, to, r),
                Place::Mem(at) => self.asm.cmov_m(*cc, to, at),
                _ => return Err("an int or a float".to_string()),
            }
        }
        self.keep_flags(had);
        self.used(over);
        self.make(v, to.0);
        Ok(())
    }

    /// The near jump at `at` goes here.
    fn near(&mut self, at: usize) {
        self.asm.code[at] = (self.asm.code.len() - at - 1) as u8;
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

    /// What is asked for behind a call on the way that runs goes to borrowed
    /// registers, as far as there are some that have nothing: a call leaves
    /// them as they are.
    fn over_a_call(&mut self) {
        let (values, words) = self.full_ones();
        let borrowed = self.free_ones(false) & !GENERAL_SET;
        let mut open = borrowed & !(self.held | values | words);
        if open == 0 {
            return;
        }
        let next = self.asked_next();
        for r in GENERAL.map(|r| r.0) {
            if next[r as usize] == NEVER {
                continue;
            }
            let Some(to) = first_of(open) else {
                return;
            };
            self.shift(r, to);
            open &= !(1 << to);
        }
    }

    fn call(
        &mut self,
        target: Target,
        sig: &Signature,
        with: &[Value],
        makes: Range<u32>,
        (block, after): (Block, Option<usize>),
    ) -> Result<(), Defect> {
        // Where each argument goes: a register, or a word of the stack.
        let ints = match sig.is_a_body {
            true => [&BODIES.common[..], BODIES.words].concat(),
            false => ARGUMENTS.map(|r| r.0).to_vec(),
        };
        let (mut ints, mut floats, mut above) = (ints.into_iter(), 0..FLOAT_ARGUMENTS, 0);
        let (mut moves, mut pushed) = (Vec::new(), Vec::new());
        // Of the registers of what bodies have in common, those that another word is in behind the
        // call than now: the steps' always is, and one of the others where the call is given
        // something else than what lies there.
        let mut others = 0;
        if sig.is_a_body {
            for (n, r) in BODIES.common.into_iter().enumerate() {
                if n == COMMON_STEPS || self.place(with[n])? != register(r) {
                    others |= 1 << r;
                }
            }
        }
        for v in with {
            let register = match self.f.type_of(*v) {
                Type::F64 => floats.next().map(|n| any(Xmm(n))),
                _ => ints.next(),
            };
            let from = self.place(*v)?;
            match register {
                Some(r) => moves.push((r, from)),
                None => {
                    pushed.push((Mem::at(Reg::RSP, above), from));
                    above += 8;
                }
            }
        }
        // What is called by its address is called where that lies, if no argument comes there.
        let mut its = Reg::RAX;
        if let Target::At(at) = target {
            match self.place(at)? {
                Place::Reg(r) if moves.iter().all(|(to, _)| *to != r.0) => {
                    self.hold(r.0);
                    its = r;
                }
                from => moves.push((its.0, from)),
            }
        }
        // What is said by the stack's top is said where the call is.
        let by_top = !pushed.is_empty();
        if by_top {
            self.cut(May::Stay);
        }
        for (to, from) in pushed {
            let from = match from {
                Place::Mem(at) => {
                    self.asm.load(Size::Q, SPARE, at);
                    Place::Reg(SPARE)
                }
                from => from,
            };
            self.put(to, Size::Q, from)?;
        }
        self.out = self.out.max(above);

        // What is needed after it goes home before anything is moved.
        with.iter().for_each(|v| self.used(*v));
        if let Target::At(at) = target {
            self.used(at);
        }
        match sig.keeps_registers {
            true => moves.iter().for_each(|(to, _)| self.give_up(*to)),
            false => {
                // Each argument is where it was until it is moved.
                for (_, from) in &moves {
                    if let Place::Reg(r) = from {
                        self.hold(r.0);
                    }
                }
                self.over_a_call();
                let (values, words) = self.full_ones();
                let mut full = (values | words) & (GENERAL_SET | FLOAT_SET);
                while full != 0 {
                    self.give_up(full.trailing_zeros() as Any);
                    full &= full - 1;
                }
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
                if MACHINE.kept.contains(&r) && others >> r & 1 == 0 {
                    continue;
                }
                if !self.needed_after(after, block, var) {
                    #[cfg(test)]
                    self.state.lost.push(var);
                    continue;
                }
                let at = self.home_of_variable(var);
                if self.regions.all[self.region].stale.contains(&var) {
                    self.store_any(at, r);
                }
                back.push((r, Place::Mem(at)));
            }
        }
        self.moves(moves)?;
        if sig.is_a_body {
            self.further_on(sig.further);
        }
        self.cut(if by_top { May::Stay } else { May::Call });
        match target {
            Target::Function(to) => {
                // A body is gone into behind its door. That's the address that a function's row
                // has, too.
                let on = if sig.is_a_body { DOOR as i32 } else { 0 };
                let offset = self.asm.call(on) as u32;
                self.calls.push(Call { offset, to });
            }
            Target::At(_) => self.asm.call_to(its),
        }
        self.cut(May::Run);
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
            self.move_any(r, from)?;
        }
        let mut ints = [Reg::RAX, Reg::RDX].into_iter();
        let mut floats = [Xmm(0), Xmm(1)].into_iter();
        for (n, ty) in makes.zip(&sig.returns).take(2) {
            let r = match ty {
                Type::F64 => floats.next().map(any),
                _ => ints.next().map(|r| r.0),
            };
            self.make(value(n), r.ok_or("more results than two")?);
        }
        Ok(())
    }

    /// What bodies have in common is so much more from here on, each in its register.
    fn further_on(&mut self, more: [i32; COMMON]) {
        for (r, more) in BODIES.common.into_iter().zip(more) {
            if more != 0 {
                self.part();
                self.asm.alu_i(Alu::Add, Size::Q, Reg(r), more);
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
            if !self.is_at_home(&entry) {
                let at = self.room(1);
                self.store_any(home(at), steps);
                (self.state.values[n].home, self.state.values[n].fresh) = (at, true);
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
            self.store_any(home(at), r);
            if self.left(v) > 0 {
                self.state.values.push(Entry::new(v, At::Home));
            }
        }
        Ok(())
    }
}

fn register(r: Any) -> Place {
    match r {
        0..=15 => Place::Reg(Reg(r)),
        _ => Place::Xmm(Xmm(r - 16)),
    }
}

/// What to multiply an int by, and how far to move the product's upper half
/// down, for its quotient by `by`: 2 and more, or -2 and less, and no power of
/// two (Warren, Hacker's Delight, 10-4).
pub(super) fn reciprocal(by: i64) -> (i64, u8) {
    const TWO_63: u64 = 1 << 63;
    let size = by.unsigned_abs();
    let t = TWO_63 + (by as u64 >> 63);
    let limit = t - 1 - t % size;
    let mut p = 63;
    let (mut q1, mut r1) = (TWO_63 / limit, TWO_63 % limit);
    let (mut q2, mut r2) = (TWO_63 / size, TWO_63 % size);
    loop {
        p += 1;
        (q1, r1) = (q1 * 2, r1 * 2);
        if r1 >= limit {
            (q1, r1) = (q1 + 1, r1 - limit);
        }
        (q2, r2) = (q2 * 2, r2 * 2);
        if r2 >= size {
            (q2, r2) = (q2 + 1, r2 - size);
        }
        let left = size - r2;
        if q1 >= left && (q1 != left || r1 != 0) {
            break;
        }
    }
    let times = (q2 + 1) as i64;
    let times = if by < 0 { times.wrapping_neg() } else { times };
    (times, (p - 64) as u8)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    thread_local! {
        /// What the function made last on this thread has below its frame
        /// for the runs that are called.
        pub static BELOW: Cell<usize> = const { Cell::new(0) };
        /// How often the registers for ints ran out on this thread in code that
        /// runs and is in no loop, and how often one was borrowed then.
        pub static RAN_OUT: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
        /// On this thread one is borrowed each time, and not only where that
        /// costs no more than to give up another.
        pub static AT_ONCE: Cell<bool> = const { Cell::new(false) };
    }

    /// The quotient as the code reckons it.
    fn by_product(x: i64, by: i64) -> i64 {
        let (times, shift) = reciprocal(by);
        let mut q = ((i128::from(x) * i128::from(times)) >> 64) as i64;
        if by > 0 && times < 0 {
            q = q.wrapping_add(x);
        } else if by < 0 && times > 0 {
            q = q.wrapping_sub(x);
        }
        q >>= shift;
        q + (q as u64 >> 63) as i64
    }

    #[test]
    fn a_product_says_how_often_it_goes() {
        let edges = [
            0,
            1,
            -1,
            2,
            6,
            99,
            100,
            101,
            -100,
            i64::MAX,
            i64::MIN,
            i64::MAX - 1,
            1 << 40,
        ];
        let more = (0..200i64).map(|n| n.wrapping_mul(0x9e37_79b9_7f4a_7c15_u64 as i64));
        let all: Vec<i64> = edges.into_iter().chain(more).collect();
        let known = (reciprocal(3), reciprocal(7), reciprocal(-5));
        // From the book's table for 64 bits.
        assert_eq!(known.0, (0x5555_5555_5555_5556, 0));
        assert_eq!(known.1, (0x4924_9249_2492_4925, 1));
        assert_eq!(known.2, (0x9999_9999_9999_9999_u64 as i64, 1));
        for by in all
            .iter()
            .copied()
            .filter(|by| !by.unsigned_abs().is_power_of_two() && *by != 0)
        {
            for x in &all {
                assert_eq!(by_product(*x, by), x / by, "{x} / {by}");
                // Next to where the quotient changes.
                for near in [-1, 0, 1] {
                    let x = (x / by).wrapping_mul(by).wrapping_add(near);
                    assert_eq!(by_product(x, by), x / by, "{x} / {by}");
                }
            }
        }
    }
}
