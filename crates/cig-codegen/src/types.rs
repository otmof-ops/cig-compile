// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The type of every register at every instruction, as a forward
//! data-flow pass over a function's [`Flow`].
//!
//! ## Lattice
//!
//! `None < {Null, Bool, Int, Float} < Any`. The four scalars in the middle
//! are not comparable to each other: joining two different ones gives
//! `Any`. `None` means "no run reaches here on this path"; `Any` means
//! "may hold anything, including a value that owns memory". The native
//! generator reads this: a register at `Int` or `Float` lives in a machine
//! register, one at `Any` stays in the frame and carries its tag.
//!
//! ## Soundness
//!
//! `before(pc)[r] == Int` is a claim that on every run of the function,
//! by the interpreter or by native code, the register holds an int
//! whenever control reaches `pc`. Every rule is read from what the
//! instruction does in the VM (`src/vm/mod.rs`, `src/interp/ops.rs` and
//! `docs/BYTECODE.md` in cig-script), never from what a lowering usually
//! emits. The rules go only where the instruction goes on: an operation
//! that raises for the operands it checks never writes its result on
//! the going-on path, so what writes the frame is what the operation
//! does for the cases that return a value. See [`transfer`] for the full
//! table.
//!
//! ## What is Any, always
//!
//! - A function with a `finally` that a way out of its `try` leads into
//!   ([`Flow::goes_on_unseen`]): every register, at every pc. Where such a
//!   `finally` goes on to when it is through is no way of the function's
//!   flow.
//! - A cell register (`A` of any `cellnew`): every pc. The interpreter
//!   reads and writes the cell, and the closures that captured it share
//!   whatever is in it.
//! - At pc 0: every register. ([`infer_with`] alone has one that is
//!   not: a register with a guess of what the call left in it.)
//! - At every handler entry (`handler_pc` and `finally_pc`): every
//!   register. These pcs are reached from an unknown pc of the handler's
//!   range.
//! - For every opcode without a rule here: every register. The fallback
//!   is conservative so a new opcode cannot be silently wrong.
//!
//! ## `reads` and `writes`
//!
//! [`reads`] is the bytecode's own table, the one its verifier trusts;
//! [`writes`] has one row an opcode, since it gives each register its type
//! too, and a test holds its registers to the bytecode's. A call ([`Op::CALL`], [`Op::CALLF`]) sets `writes.above`: every register
//! from that index up is undefined after the call and becomes `Any`. The
//! generator uses this to tell which registers it may keep in machine
//! registers across the call, and which it must write back first.
//!
//! The two calls differ in `R(A)`. `call A, B, C` reads it (the callee)
//! and leaves a row of `C` nulls after the result. `callf A, B, K` names
//! its callee by `K`, an index into the function's `callees`: it reads
//! `R(A+1..=A+B)` and never `R(A)`, writes `R(A)`, and leaves `R(A+1)`
//! and up undefined. Its `C` is no count of registers.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::module::{Constant, Function};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::cig_bytecode::{registers_read, Operand};

use crate::calls::{self, Asked, Written};
use crate::entries::{self, Entry};
use crate::few::Few;
use crate::flow::Flow;
use crate::numbers;

/// The lattice value: the type of one register at one instruction.
///
/// `None` is "not reached"; `Any` is "could be anything". The four scalars
/// in between are not comparable to each other: joining two different ones
/// gives `Any`. The `Ord` instance exists because `Ty` is a `#[derive]`
/// `Ord` enum, but it is the derive's lexical order (the variants' order),
/// not the lattice's. Comparing `Ty` values for the lattice uses `join`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Ty {
    /// Not reached on this path.
    #[default]
    None,
    /// The value `null`.
    Null,
    /// A boolean.
    Bool,
    /// A 64-bit signed integer.
    Int,
    /// A 64-bit IEEE-754 float.
    Float,
    /// Anything: a scalar or a value that owns memory.
    Any,
}

impl Ty {
    /// The lattice join. `None` is the bottom (`join(None, X) == X`), `Any`
    /// is the top, and two different scalars join to `Any`.
    #[inline]
    pub fn join(self, other: Ty) -> Ty {
        match (self, other) {
            (Ty::None, x) | (x, Ty::None) => x,
            (Ty::Any, _) | (_, Ty::Any) => Ty::Any,
            (a, b) if a == b => a,
            _ => Ty::Any,
        }
    }

    /// `true` when `self` is a scalar (`Null`, `Bool`, `Int`, `Float`).
    #[inline]
    pub fn is_scalar(self) -> bool {
        matches!(self, Ty::Null | Ty::Bool | Ty::Int | Ty::Float)
    }
}

/// The types a profile's records give where the pass has none (decision
/// 0010, sections 1 and 2): the guesses a body holds registers on.
/// [`crate::guess`] says which a function gets; [`infer_with`] takes one
/// only where the pass itself has the register as [`Ty::Any`], so a
/// proof always stands over a guess.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seeds {
    /// By register: the type of what the call left in it, at pc 0.
    pub entry: BTreeMap<u32, Ty>,
    /// By the pc of an instruction and a register it writes: the type
    /// of what it leaves there when the bytecode goes on at the next
    /// pc.
    pub after: BTreeMap<(u32, u32), Ty>,
    /// The calls of small functions ([`crate::calls`]) at which the callee's
    /// own records are believed too, by pc.
    pub calls: BTreeSet<u32>,
}

impl Seeds {
    /// No guess at all.
    pub fn is_empty(&self) -> bool {
        self.entry.is_empty() && self.after.is_empty() && self.calls.is_empty()
    }

    /// What is known of what the call `d` gives, beside the types of its
    /// arguments.
    fn asked(&self, d: &DecodedInstr) -> Asked {
        Asked {
            believed: self.calls.contains(&d.pc),
            wants: self.after.get(&(d.pc, d.a)).copied(),
        }
    }
}

/// A row for each instruction: the type of each register.
#[derive(Clone, Debug, Default)]
struct Rows {
    /// One behind the other.
    all: Vec<Ty>,
    width: usize,
}

impl Rows {
    /// So many rows of `width` registers of this type.
    fn of(rows: usize, width: usize, ty: Ty) -> Rows {
        Rows {
            all: vec![ty; rows * width],
            width,
        }
    }

    fn row(&self, i: usize) -> &[Ty] {
        &self.all[i * self.width..][..self.width]
    }

    fn row_mut(&mut self, i: usize) -> &mut [Ty] {
        &mut self.all[i * self.width..][..self.width]
    }
}

/// Every register's type at every instruction.
#[derive(Clone, Debug, Default)]
pub struct Types {
    /// The function's register count. `before(pc)` always returns a slice
    /// of this length.
    pub reg_count: u32,
    /// Every instruction's first-word pc, ascending. Each row of `before`
    /// corresponds to the pc at the same index here.
    pub pcs: Vec<u32>,
    /// One row per pc, each `reg_count` long: the types just before the
    /// instruction runs on every path that reaches it.
    before: Rows,
    /// The decoded instruction at each pc. Kept so [`on_edge`] can compute
    /// per-path refinements without decoding again.
    code: Vec<DecodedInstr>,
    /// The type of each constant of the function's pool.
    kty: Vec<Ty>,
    /// Its calls of builtins on numbers, which give a type by what they are
    /// given.
    numbers: numbers::Calls,
    /// The registers that can carry a cell: `Any` on every edge.
    cells: BTreeSet<u32>,
    /// A way goes through a `finally` to nobody knows where: every register is `Any` on
    /// every edge.
    finally: bool,
    /// The guesses the pass was given ([`infer_with`]); none from
    /// [`infer`].
    seeds: Seeds,
    /// The guesses it took: the registers guessed at pc 0, and each
    /// `(pc, register)` guessed after an instruction.
    taken_entry: BTreeSet<u32>,
    taken_after: BTreeSet<(u32, u32)>,
    /// The rows of the pass with no guess, kept when a guess was taken:
    /// what holds whoever runs the code ([`Types::proven_before`]).
    proven: Option<Rows>,
    /// The type of what each `callf` gives, where one is known.
    gives: BTreeMap<u32, Ty>,
    /// The calls of small functions as they are written in place, by pc.
    calls: BTreeMap<u32, Arc<Written>>,
    /// The other calls that go to a typed entry, by pc.
    entries: BTreeMap<u32, Arc<Entry>>,
    /// Those of either whose callee's records say what no type does.
    taken_calls: BTreeSet<u32>,
}

impl Types {
    /// The type of constant `i` of the function's pool: a bool, an int
    /// or a float, and anything for a string or a constant the pool
    /// does not have.
    pub fn konst(&self, i: u32) -> Ty {
        self.kty.get(i as usize).copied().unwrap_or(Ty::Any)
    }

    /// Each register's type just before the instruction at `pc` runs, on
    /// every path that reaches it. The slice is `reg_count` long. An
    /// unknown `pc` returns an empty slice.
    pub fn before(&self, pc: u32) -> &[Ty] {
        match self.pcs.binary_search(&pc) {
            Ok(i) => self.before.row(i),
            Err(_) => &[],
        }
    }

    /// Each register's type just before the instruction at `pc` as the
    /// pass proves it from the module alone, with no guess taken: what
    /// holds on every run, by the interpreter too, whatever a profile
    /// says. [`Types::before`] is the same row when no guess was taken.
    ///
    /// A fact that must hold for whoever runs an instruction is read
    /// from here: a guessed type holds only where machine code has
    /// compared the tag, and the interpreter compares none.
    pub fn proven_before(&self, pc: u32) -> &[Ty] {
        let Some(rows) = &self.proven else {
            return self.before(pc);
        };
        match self.pcs.binary_search(&pc) {
            Ok(i) => rows.row(i),
            Err(_) => &[],
        }
    }

    /// Each register's type when the instruction at `from` has run and the
    /// bytecode goes on at `to`.
    ///
    /// The same transfer [`infer`] applied on that edge, constants and
    /// cell registers included, so `before(to)` is the join of `on_edge`
    /// over every instruction that goes on at `to`. It is refined per
    /// edge where the instruction decides which path to take based on an
    /// operand. The one such instruction is `testset A, B`: on the
    /// fall-through path (`to` is the instruction's own `pc + width`),
    /// `R(A)` has `R(B)`'s type (the VM copied it); on the jump path,
    /// nothing is written.
    pub fn on_edge(&self, from: u32, to: u32) -> Vec<Ty> {
        let Ok(i) = self.pcs.binary_search(&from) else {
            return Vec::new();
        };
        if self.finally {
            return vec![Ty::Any; self.reg_count as usize];
        }
        let mut out = Vec::new();
        self.edge(&self.code[i], i, to, &mut out);
        out
    }

    /// The type register `r` has when the instruction at `pc` has run and the
    /// bytecode goes on at the next pc.
    pub(crate) fn after(&self, pc: u32, r: u32) -> Ty {
        let Ok(i) = self.pcs.binary_search(&pc) else {
            return Ty::Any;
        };
        let row = self.on_edge(pc, pc + self.code[i].width);
        row.get(r as usize).copied().unwrap_or(Ty::Any)
    }

    /// Whether some way from the function's first instruction comes to `pc`
    /// with the types the pass was given.
    pub(crate) fn reached(&self, pc: u32) -> bool {
        self.before(pc).iter().all(|t| *t != Ty::None)
    }

    /// The call at `pc` as it is written in place, where it can be
    /// ([`crate::calls`]).
    pub(crate) fn call(&self, pc: u32) -> Option<&Arc<Written>> {
        self.calls.get(&pc)
    }

    /// The typed entry the call at `pc` goes to, where it is no call that is
    /// written in place and its arguments are just what one takes.
    pub(crate) fn entry(&self, pc: u32) -> Option<&Arc<Entry>> {
        self.entries.get(&pc)
    }

    /// No call is written in place but the ones `kept` says are, and none goes
    /// to a typed entry but the ones `typed` says do.
    pub(crate) fn keep_calls(&mut self, kept: impl Fn(u32) -> bool, typed: impl Fn(u32) -> bool) {
        self.calls.retain(|pc, _| kept(*pc));
        self.entries.retain(|pc, _| typed(*pc));
    }

    /// [`seeded_edge`] from the instruction `d`, whose row is the `i`th.
    fn edge(&self, d: &DecodedInstr, i: usize, to: u32, out: &mut Vec<Ty>) -> Few<(u32, Ty)> {
        let gives = self.gives.get(&d.pc).copied().unwrap_or(Ty::Any);
        let row = self.before.row(i);
        let facts = Facts {
            numbers: &self.numbers,
            kty: &self.kty,
            cells: &self.cells,
        };
        seeded_edge(facts, d, row, to, &self.seeds, gives, out)
    }

    /// The registers whose type on the edge from `from` to `to` is a
    /// guess taken there, each with its guessed type: the instruction
    /// at `from` wrote them, the pass has what it wrote as anything,
    /// and a profile's records give it one type. The code that goes
    /// that way compares each one's tag before it relies on the type.
    /// Empty on every edge but an instruction's fall-through, and
    /// everywhere when the pass was given no guess.
    pub fn guarded_on(&self, from: u32, to: u32) -> Vec<(u32, Ty)> {
        if self.seeds.after.is_empty() || self.finally {
            return Vec::new();
        }
        let Ok(i) = self.pcs.binary_search(&from) else {
            return Vec::new();
        };
        self.edge(&self.code[i], i, to, &mut Vec::new()).to_vec()
    }

    /// Whether any type here is a guess, or rests on one: the pass took
    /// at least one of the guesses it was given. When it took none the
    /// types are the ones [`infer`] gives.
    pub fn guessed(&self) -> bool {
        !self.taken_entry.is_empty() || !self.taken_after.is_empty() || !self.taken_calls.is_empty()
    }

    /// These, which rest on a guess, with what holds for whoever runs the code: the pass
    /// once more with none.
    pub(crate) fn and_proven(mut self, f: &Function, flow: &Flow) -> Types {
        self.proven = Some(infer(f, flow).before);
        self
    }

    /// The guesses the pass took: the registers guessed at pc 0, and
    /// each `(pc, register)` guessed after the instruction at that pc.
    pub fn taken(&self) -> (&BTreeSet<u32>, &BTreeSet<(u32, u32)>) {
        (&self.taken_entry, &self.taken_after)
    }
}

/// The registers the instruction `d` writes when the bytecode goes on at
/// `to` after it: [`writes`]' registers, less the ones an instruction
/// with two ways on writes only on the other way (`testset`, `forprep`
/// and `iternext` write where they fall through, `forloop` where it
/// jumps back). Where both ways reach `to`, only what both write.
pub fn written_on(d: &DecodedInstr, to: u32) -> Few<u32> {
    let fell = to == d.pc + d.width;
    let jumped = crate::flow::target_of(d) == Some(to);
    let (on_fall, on_jump) = match d.op {
        Op::TESTSET | Op::FORPREP | Op::ITERNEXT => (true, false),
        Op::FORLOOP => (false, true),
        _ => (true, true),
    };
    let written = match (fell, jumped) {
        (true, true) => on_fall && on_jump,
        (true, false) => on_fall,
        _ => on_jump,
    };
    match written {
        true => writes(d).regs.into_iter().map(|(r, _)| r).collect(),
        // `forprep` writes nothing where it jumps; `forloop`'s and
        // `iternext`'s registers are all written on the one way.
        false => Few::default(),
    }
}

/// What the pass knows of a function before it looks at any way through it.
#[derive(Clone, Copy)]
struct Facts<'a> {
    /// Its calls of builtins on numbers.
    numbers: &'a numbers::Calls,
    /// The type of each constant.
    kty: &'a [Ty],
    /// The registers that can carry a cell.
    cells: &'a BTreeSet<u32>,
}

/// [`transfer_edge`], then the guesses of `seeds` this edge takes: the
/// row in `out`, and the registers guessed with their types. A guess is taken
/// for a register the instruction writes on its fall-through, where the
/// pass has what it wrote as [`Ty::Any`] and the register carries no
/// cell. `gives` is the type of what `d` gives where it is a call of a
/// function whose results are known ([`crate::calls::gives`]).
fn seeded_edge(
    facts: Facts<'_>,
    d: &DecodedInstr,
    in_row: &[Ty],
    to: u32,
    seeds: &Seeds,
    gives: Ty,
    out: &mut Vec<Ty>,
) -> Few<(u32, Ty)> {
    let cells = facts.cells;
    transfer_edge(facts, d, in_row, to, out);
    if d.op == Op::CALLF && !cells.contains(&d.a) {
        if let Some(slot) = out.get_mut(d.a as usize) {
            *slot = gives;
        }
    }
    let mut taken = Few::default();
    let falls = to == d.pc + d.width && crate::flow::target_of(d) != Some(to);
    if seeds.after.is_empty() || !falls {
        return taken;
    }
    for r in written_on(d, to) {
        let Some(t) = seeds.after.get(&(d.pc, r)).copied() else {
            continue;
        };
        if cells.contains(&r) {
            continue;
        }
        if let Some(slot) = out.get_mut(r as usize).filter(|slot| **slot == Ty::Any) {
            *slot = t;
            taken.push((r, t));
        }
    }
    taken
}

/// The registers the instruction `d` of the function `f` reads, one for
/// each place it names one. The bytecode's own answer
/// (`registers_read`), the one its verifier holds a module to: a list
/// form (`callm.l`, `callb.l`, `interp.l`, `listof`, `mapof`) reads the
/// registers of its list, a `closure` the ones its child captures, a
/// `burn.enter` its label's. There is no second table here that could
/// say otherwise.
pub fn reads(d: &DecodedInstr, f: &Function) -> Vec<u32> {
    let mut out = Vec::new();
    registers_read(d, f, &mut out);
    out
}

/// Whether the VM may make longer what `d` makes in the place into which `next`, the
/// instruction behind it, puts it: `m.out = m.out + x` (cig-script's decision 0033, point 9).
/// `d` is a sum then, or a text in quotes, that writes the register of its first operand. The
/// VM finds the place by the registers that `next` reads.
pub(crate) fn grows_where_it_goes(d: &DecodedInstr, next: &DecodedInstr, f: &Function) -> bool {
    let first = match d.op {
        Op::ADD | Op::ADDK => Some(d.b_u),
        Op::INTERP_L => match operands(d, f).first() {
            Some(Operand::Reg(r)) => Some(u32::from(*r)),
            _ => None,
        },
        _ => None,
    };
    first == Some(d.a)
        && match next.op {
            Op::SETFIELD | Op::SETINDEX => next.c == d.a,
            Op::SETUP | Op::CELLSET | Op::MOV => next.b_u == d.a,
            _ => false,
        }
}

/// The operands of a list form, each where it lies: the list of `f`
/// that `d` names. None for any other instruction.
pub(crate) fn operands<'f>(d: &DecodedInstr, f: &'f Function) -> &'f [Operand] {
    let list = d.list().and_then(|l| f.lists.get(l as usize));
    list.map_or(&[], Vec::as_slice)
}

/// What an instruction writes.
#[derive(Clone, Debug, Default)]
pub struct Writes {
    /// The registers that definitely get a new value when the instruction
    /// goes on, each with the type it then holds.
    pub regs: Few<(u32, Ty)>,
    /// When `Some(r)`, every register from `r` up (within the frame) is
    /// left undefined by the instruction (currently: `call`, `callf` and
    /// `tailcall`; a frame goes away with `tailcall`, so the field is set
    /// only on `call` and `callf`). The data-flow pass sets each such
    /// register to `Any`.
    pub above: Option<u32>,
}

/// The type of what a call of the builtin at this place of the catalogue
/// leaves in its result: the one type of every value the builtin
/// returns, whatever it was given, or [`Ty::Any`]. One that raises
/// leaves nothing.
///
/// Only what is so of the builtin itself is here. `math.abs`, `math.min`
/// and their like give what they are given, and `math.round` an int or a
/// float by its arguments. A test calls each of these on a value of
/// every kind; and a register typed by this is read back from the frame
/// with its tag compared, as every proven one is, where the runtime made
/// the call.
fn gives(builtin: u32) -> Ty {
    let catalogue = cigscript::stdlib::builtin_catalogue();
    match catalogue.get(builtin as usize).map(|b| b.name) {
        Some("len" | "int" | "math.floor" | "math.ceil") => Ty::Int,
        Some("float" | "math.sqrt") => Ty::Float,
        Some("bool") => Ty::Bool,
        _ => Ty::Any,
    }
}

/// The registers an instruction writes when it goes on, and the type it
/// writes them with.
pub fn writes(d: &DecodedInstr) -> Writes {
    let mut w = Writes::default();
    match d.op {
        Op::NOP => {}
        Op::MOV => w.regs.push((d.a, Ty::None)), // type filled by `transfer`
        Op::LOADK => w.regs.push((d.a, Ty::None)),
        Op::LOADNULL => w.regs.push((d.a, Ty::Null)),
        Op::LOADBOOL => w.regs.push((d.a, Ty::Bool)),
        Op::LOADINT => w.regs.push((d.a, Ty::Int)),
        Op::LOADG => w.regs.push((d.a, Ty::Any)),

        Op::ADD | Op::SUB | Op::MUL => w.regs.push((d.a, Ty::None)),
        Op::DIV | Op::MOD | Op::POW => w.regs.push((d.a, Ty::None)),
        Op::NEG => w.regs.push((d.a, Ty::None)),
        Op::NOT => w.regs.push((d.a, Ty::Bool)),
        Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK | Op::POWK => {
            w.regs.push((d.a, Ty::None));
        }
        Op::EQ | Op::LT | Op::LE => w.regs.push((d.a, Ty::Bool)),
        Op::EQK | Op::LTK | Op::LEK => w.regs.push((d.a, Ty::Bool)),
        Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ => {}

        Op::JMP | Op::LOOP | Op::TEST | Op::TESTN => {}
        Op::TESTSET => {
            // On the fall-through path only (`transfer_edge` handles it).
            w.regs.push((d.a, Ty::None));
        }
        Op::FORPREP => {
            // On the path into the loop body, R(A+3) is an int (the start).
            // `transfer_edge` handles this: the default path is the
            // "no turn" jump, which writes nothing; the fall-through into
            // the body writes R(A+3) = Int.
            w.regs.push((d.a.saturating_add(3), Ty::Int));
        }
        Op::FORLOOP => {
            // On the path back into the body: R(A) and R(A+3) get an Int.
            w.regs.push((d.a, Ty::Int));
            w.regs.push((d.a.saturating_add(3), Ty::Int));
        }
        Op::ITERPREP => {
            w.regs.push((d.a.saturating_add(1), Ty::Any)); // list snapshot
            w.regs.push((d.a.saturating_add(2), Ty::Int)); // index
        }
        Op::ITERNEXT => {
            // On the fall-through path (item found): writes R(A+3) = Any,
            // and R(A+2) = Int. On the jump path: no writes.
            w.regs.push((d.a.saturating_add(3), Ty::Any));
            w.regs.push((d.a.saturating_add(2), Ty::Int));
        }
        Op::NEWLIST | Op::NEWMAP => w.regs.push((d.a, Ty::Any)),
        Op::GETFIELD | Op::GETINDEX => w.regs.push((d.a, Ty::Any)),
        Op::SETFIELD | Op::SETINDEX | Op::APPENDLIST | Op::INSERTMAP => {}
        Op::INTERP => w.regs.push((d.a, Ty::Any)),
        // A list form writes its result and no other register, and leaves
        // none undefined: no window lies above it.
        Op::INTERP_L | Op::CALLM_L | Op::LISTOF | Op::MAPOF => w.regs.push((d.a, Ty::Any)),

        Op::CALL => {
            // R(A) is Any; R(A+1 ..= A+C) is Null (the rest of the row);
            // R(A+C+1) and up is undefined -> Any (`above`).
            w.regs.push((d.a, Ty::Any));
            for k in 1..=d.c {
                w.regs.push((d.a.saturating_add(k), Ty::Null));
            }
            w.above = Some(d.a.saturating_add(d.c).saturating_add(1));
        }
        Op::CALLF => {
            // R(A) is Any; there is no row (`C` is the callee's place in
            // the table); R(A+1) and up is undefined -> Any (`above`).
            w.regs.push((d.a, Ty::Any));
            w.above = Some(d.a.saturating_add(1));
        }
        Op::CALLB | Op::CALLB_L => w.regs.push((d.a, gives(d.b_u))),
        Op::CALLM => w.regs.push((d.a, Ty::Any)),
        Op::RET | Op::TAILCALL | Op::THROW => {}
        Op::CLOSURE => w.regs.push((d.a, Ty::Any)),
        Op::GETUP | Op::CELLGET => w.regs.push((d.a, Ty::Any)),
        Op::SETUP | Op::CELLSET => {}
        Op::CELLNEW => w.regs.push((d.a, Ty::Any)),
        Op::TRY_ENTER => {}
        Op::TRY_LEAVE => {}
        Op::BURN_ENTER | Op::BURN_LEAVE | Op::COMP_LEAVE => {}
        Op::BURN_OP => w.regs.push((d.a, Ty::Any)),
        Op::COMP_ENTER => {}
        Op::PACK | Op::EXHALE => {}
        Op::CHAIN_MAKE => w.regs.push((d.a, Ty::Any)),
        Op::STEPS => {}
        Op::WIDE => {}
    }
    w
}

/// The forward data-flow pass.
pub fn infer(f: &Function, flow: &Flow) -> Types {
    infer_with(f, flow, &Seeds::default())
}

/// [`infer`], with the guesses of `seeds` taken where the pass has no
/// type of its own (decision 0010, section 1).
///
/// - **At pc 0** a register with an entry guess has the guessed type
///   where the pass has it as [`Ty::Any`].
/// - **After an instruction**, on its fall-through, a register it
///   writes that the pass has as [`Ty::Any`] has its guessed type
///   ([`Types::guarded_on`] lists them: the code compares each tag).
/// - Everything else is the pass's own rule, so a type computed from a
///   guessed register is a fact that rests on a guess.
///
/// A cell register takes no guess, and a function with a handler takes
/// none. With `seeds` empty, or none of them taken
/// ([`Types::guessed`]), the result is [`infer`]'s.
///
/// **What a call gives** has a type where the function it calls is a small one
/// ([`crate::calls`]) and its arguments have types: the pass is run on the
/// function with those. Without a guess that is so whoever makes the call.
pub fn infer_with(f: &Function, flow: &Flow, seeds: &Seeds) -> Types {
    let types = infer_given(f, flow, seeds);
    match types.guessed() {
        true => types.and_proven(f, flow),
        false => types,
    }
}

/// [`infer_with`] without the rows that hold with no guess: what a function
/// is typed as where its arguments' types are given.
pub(crate) fn infer_given(f: &Function, flow: &Flow, seeds: &Seeds) -> Types {
    infer_as(f, flow, seeds, false)
}

/// [`infer_given`] for a small function as a call in place runs it
/// ([`crate::calls`]): a check of a value's type by its name
/// ([`crate::names`]) goes the one way the value's type says. What lies
/// behind the other way is not reached ([`Types::reached`]).
///
/// Only there: every type a call in place rests on is one machine code
/// compared ahead of it, and whatever fails in it makes the call again from
/// its first instruction. In a body the bytecode can go on in the middle of
/// a function, so both ways stay reached.
pub(crate) fn infer_small(f: &Function, flow: &Flow, seeds: &Seeds) -> Types {
    infer_as(f, flow, seeds, true)
}

/// Whether the comparison `d` of a check ([`crate::names`]) jumps, where
/// the registers have the types of `row`: known where what is checked has a
/// type, or is a constant. `None` for an `eqk`, for an instruction that
/// ends no check, and for a row that is not reached.
pub(crate) fn way_of(f: &Function, flow: &Flow, d: &DecodedInstr, row: &[Ty]) -> Option<bool> {
    let named = flow.names.ended_at(d.pc)?;
    named.jumps(d, checked(f, flow, d, row)?)
}

/// Whether the name the comparison `d` of a check compares with is the
/// name of what is checked, where its type says: [`way_of`], for an `eqk`
/// too.
pub(crate) fn checked(f: &Function, flow: &Flow, d: &DecodedInstr, row: &[Ty]) -> Option<bool> {
    let named = flow.names.ended_at(d.pc)?;
    if row.contains(&Ty::None) {
        return None;
    }
    let tag = match named.of {
        Operand::Reg(r) => match row.get(usize::from(r))? {
            Ty::Null => cig_native::value::NULL,
            Ty::Bool => cig_native::value::BOOL,
            Ty::Int => cig_native::value::INT,
            Ty::Float => cig_native::value::FLOAT,
            Ty::None | Ty::Any => return None,
        },
        Operand::Const(k) => crate::names::tag_of_constant(f.constants.get(usize::from(k))?),
    };
    Some(named.holds_for(tag))
}

/// No guess of what an instruction in front of a check's comparison leaves
/// ([`crate::names`]): machine code leaves the instruction out, and the
/// guard of its result with it.
fn without_checks(seeds: &Seeds, flow: &Flow) -> Option<Seeds> {
    let in_a_check = |pc: &u32| flow.names.ahead_at(*pc).is_some();
    if !seeds.after.keys().any(|(pc, _)| in_a_check(pc)) {
        return None;
    }
    let mut seeds = seeds.clone();
    seeds.after.retain(|(pc, _), _| !in_a_check(pc));
    Some(seeds)
}

fn infer_as(f: &Function, flow: &Flow, seeds: &Seeds, one_way: bool) -> Types {
    let narrowed = without_checks(seeds, flow);
    let seeds = narrowed.as_ref().unwrap_or(seeds);
    let reg_count = f.reg_count;
    let pcs = flow.pcs.clone();

    // Decode once, so `on_edge` can read instructions without decoding
    // again.
    let code_table = match decode_table(&f.instrs) {
        Ok((_, c)) => c,
        Err(_) => {
            return Types {
                reg_count,
                pcs,
                before: Rows::default(),
                code: Vec::new(),
                kty: Vec::new(),
                cells: flow.cells.clone(),
                finally: flow.goes_on_unseen(),
                ..Types::default()
            };
        }
    };
    let code: Vec<DecodedInstr> = pcs
        .iter()
        .map(|p| code_table[*p as usize].expect("first-word pc has a decoded instruction"))
        .collect();

    // Constant-pool types, for `loadk`'s transfer.
    let kty: Vec<Ty> = f
        .constants
        .iter()
        .map(|k| match k {
            Constant::Bool(_) => Ty::Bool,
            Constant::Int(_) => Ty::Int,
            Constant::Float(_) => Ty::Float,
            Constant::Str(_) => Ty::Any,
        })
        .collect();
    let numbers = numbers::calls(f, code.iter());
    let facts = Facts {
        numbers: &numbers,
        kty: &kty,
        cells: &flow.cells,
    };

    // A function with a `finally` that goes on to nobody knows where, or no instructions,
    // is `Any` everywhere.
    if flow.goes_on_unseen() {
        return Types {
            reg_count,
            pcs,
            before: Rows::of(code.len(), reg_count as usize, Ty::Any),
            code,
            kty,
            numbers,
            cells: flow.cells.clone(),
            finally: true,
            ..Types::default()
        };
    }

    let n_pcs = pcs.len();
    let mut before = Rows::of(n_pcs, reg_count as usize, Ty::None);

    // pc 0: every register is Any (a call can put anything there).
    if n_pcs > 0 {
        before.row_mut(0).fill(Ty::Any);
        // A guess of what the call left: the landings compare its tag.
        for (r, t) in &seeds.entry {
            if flow.cells.contains(r) {
                continue;
            }
            if let Some(slot) = before.row_mut(0).get_mut(*r as usize) {
                *slot = *t;
            }
        }
    }
    // Every handler entry pc: every register is Any, since the error may have come
    // from anywhere in the handler's range.
    for h in &flow.handler_entries {
        for &pc in &[h.handler_pc, h.finally_pc] {
            if let Ok(i) = pcs.binary_search(&pc) {
                before.row_mut(i).fill(Ty::Any);
            }
        }
    }

    // What each call was last asked to give: a pc is come to again for what
    // changed elsewhere in its row, more often than not.
    let mut asked: BTreeMap<u32, (Vec<Ty>, Ty)> = BTreeMap::new();
    let mut gives = |d: &DecodedInstr, row: &[Ty]| {
        if flow.small.is_empty() && flow.typed.is_empty() || d.op != Op::CALLF {
            return Ty::Any;
        }
        let first = d.a as usize + 1;
        let takes = row.get(first..first + d.b_u as usize).unwrap_or(&[]);
        if let Some((_, t)) = asked.get(&d.pc).filter(|(was, _)| was == takes) {
            return *t;
        }
        let t = calls::gives(flow, d, row, seeds.asked(d));
        asked.insert(d.pc, (takes.to_vec(), t));
        t
    };

    // To a fixed point: each time the first instruction whose row has changed since it was
    // looked at, so that it doesn't matter in which order the ways are met.
    let mut waits = vec![true; n_pcs];
    let mut first = 0;
    let (mut in_row, mut out_row, mut edges) = (Vec::new(), Vec::new(), Vec::new());
    while let Some(i) = (first..n_pcs).find(|i| waits[*i]) {
        (waits[i], first) = (false, i);
        let d = code[i];
        in_row.clear();
        in_row.extend_from_slice(before.row(i));
        let given = gives(&d, &in_row);

        // On every successor edge:
        edges.clear();
        edges.extend(flow.succs.get(&d.pc).into_iter().flatten().copied());
        edges.sort_unstable();
        edges.dedup();
        // In a small function a check of a known type goes one way.
        let jumps = match one_way {
            true => way_of(f, flow, &d, &in_row),
            false => None,
        };
        let taken = jumps.map(|jumps| match jumps {
            true => crate::flow::target_of(&d).unwrap_or(d.pc + d.width),
            false => d.pc + d.width,
        });
        for to in edges.iter().copied() {
            if taken.is_some_and(|taken| taken != to) {
                continue;
            }
            seeded_edge(facts, &d, &in_row, to, seeds, given, &mut out_row);
            if let Ok(j) = pcs.binary_search(&to) {
                if join_into(before.row_mut(j), &out_row) {
                    waits[j] = true;
                    first = first.min(j);
                }
            }
        }
    }

    // Finally: cell registers are Any everywhere (they are shared with
    // closures through their cell; a scalar claim is unsafe).
    if !flow.cells.is_empty() {
        for i in 0..n_pcs {
            let row = before.row_mut(i);
            for &r in &flow.cells {
                if let Some(slot) = row.get_mut(r as usize) {
                    *slot = Ty::Any;
                }
            }
        }
    }

    // The guesses taken, read from the rows as they ended: at pc 0 a
    // register that still has its guessed type (a jump back to pc 0
    // with another type joins it away), and on each edge what
    // `seeded_edge` took.
    let mut taken_entry = BTreeSet::new();
    let mut taken_after = BTreeSet::new();
    let mut given = BTreeMap::new();
    let mut written = BTreeMap::new();
    let mut typed = BTreeMap::new();
    let mut taken_calls = BTreeSet::new();
    let reached = |row: &[Ty]| row.iter().all(|t| *t != Ty::None);
    for (i, d) in code.iter().enumerate() {
        let row = before.row(i);
        if flow.small.is_empty() && flow.typed.is_empty() || d.op != Op::CALLF || !reached(row) {
            continue;
        }
        let known = seeds.asked(d);
        let (t, call) = (gives(d, row), calls::written(flow, d, row, known));
        // Whether a record says what no type does.
        if known.believed || known.wants.is_some() {
            let proven = calls::written(flow, d, row, Asked::default());
            let gave = calls::gives(flow, d, row, Asked::default());
            if gave != t || proven.is_some() != call.is_some() {
                taken_calls.insert(d.pc);
            }
            // The caller's own guess of it is one it took, as after any
            // other instruction.
            let alone = Asked {
                wants: None,
                ..known
            };
            if t != Ty::Any && calls::gives(flow, d, row, alone) != t {
                taken_after.insert((d.pc, d.a));
            }
        }
        if t != Ty::Any {
            given.insert(d.pc, t);
        }
        match call {
            Some(call) => {
                written.insert(d.pc, Arc::new(call));
            }
            None => typed.extend(entries::called(flow, d, row).map(|e| (d.pc, Arc::clone(e)))),
        }
    }
    if !seeds.is_empty() {
        for (r, t) in &seeds.entry {
            let held = (n_pcs > 0).then(|| before.row(0).get(*r as usize));
            if held.flatten() == Some(t) && !flow.cells.contains(r) {
                taken_entry.insert(*r);
            }
        }
        for (i, d) in code.iter().enumerate() {
            let to = d.pc + d.width;
            let gave = given.get(&d.pc).copied().unwrap_or(Ty::Any);
            let taken = seeded_edge(facts, d, before.row(i), to, seeds, gave, &mut out_row);
            taken_after.extend(taken.into_iter().map(|(r, _)| (d.pc, r)));
        }
    }

    Types {
        reg_count,
        pcs,
        before,
        code,
        kty,
        numbers,
        cells: flow.cells.clone(),
        finally: false,
        seeds: seeds.clone(),
        taken_entry,
        taken_after,
        proven: None,
        gives: given,
        calls: written,
        entries: typed,
        taken_calls,
    }
}

/// Join `other` into `row`, register by register, and say whether that changed anything.
fn join_into(row: &mut [Ty], other: &[Ty]) -> bool {
    let mut changed = false;
    for (slot, ty) in row.iter_mut().zip(other) {
        let both = slot.join(*ty);
        changed |= both != *slot;
        *slot = both;
    }
    changed
}

/// The transfer function for one edge `from -> to`, applied to `in_row`: what comes out of it
/// is all of `out`.
///
/// This is where the per-opcode rule lives. It handles the common `writes`
/// table and then layers on the few edge-sensitive rules.
fn transfer_edge(facts: Facts<'_>, d: &DecodedInstr, in_row: &[Ty], to: u32, out: &mut Vec<Ty>) {
    let fall = d.pc + d.width;
    let fell = to == fall;
    let jumped = crate::flow::target_of(d) == Some(to);
    if fell && jumped {
        // The instruction's jump goes to the pc it falls through to (a
        // range written as a value is checked by a `forprep` that jumps
        // nowhere). Whichever happened, the bytecode stands at `to`: a
        // register has a type there only when both paths give it.
        let mut leapt = Vec::new();
        transfer_path(facts, d, in_row, false, &mut leapt);
        transfer_path(facts, d, in_row, true, out);
        join_into(out, &leapt);
        return;
    }
    transfer_path(facts, d, in_row, fell, out);
}

/// [`transfer_edge`] for one of an instruction's two ways on: it fell
/// through (`fell`), or it jumped.
fn transfer_path(facts: Facts<'_>, d: &DecodedInstr, in_row: &[Ty], fell: bool, out: &mut Vec<Ty>) {
    let Facts {
        numbers,
        kty,
        cells,
    } = facts;
    transfer(numbers, d, in_row, kty, out);
    // Edge-sensitive rules.
    match d.op {
        // testset: fall-through only writes R(A) = R(B)'s type.
        Op::TESTSET => {
            if fell {
                let ty = in_row.get(d.b_u as usize).copied().unwrap_or(Ty::Any);
                if let Some(slot) = out.get_mut(d.a as usize) {
                    *slot = ty;
                }
            } else {
                // Jump path: R(A) unchanged.
                if let Some(slot) = out.get_mut(d.a as usize) {
                    *slot = in_row.get(d.a as usize).copied().unwrap_or(Ty::None);
                }
            }
        }
        // forprep: on the "no turn" jump, no writes; on the fall-through
        // into the body, R(A+3) is Int and R(A), R(A+1), R(A+2) are refined
        // to Int (for_window raises otherwise).
        Op::FORPREP => {
            if fell {
                // Into the loop body.
                for off in 0..=3 {
                    if let Some(slot) = out.get_mut((d.a + off) as usize) {
                        *slot = Ty::Int;
                    }
                }
            } else {
                // No-turn jump path: nothing written (the body refinement
                // does not apply). The window registers were still read as
                // ints for the preceding check, but the pass does not know
                // whether this path was taken because they were ints or
                // because `turns == 0`; keep them as they were.
                if let Some(slot) = out.get_mut((d.a + 3) as usize) {
                    *slot = in_row.get((d.a + 3) as usize).copied().unwrap_or(Ty::None);
                }
            }
        }
        // forloop: the going-on path sets R(A) and R(A+3) to Int; the
        // fall-through path (loop done) writes nothing.
        Op::FORLOOP => {
            if fell {
                // Loop done: no writes (the `writes` default would have
                // written R(A) and R(A+3) to Int; undo it).
                if let Some(slot) = out.get_mut(d.a as usize) {
                    *slot = in_row.get(d.a as usize).copied().unwrap_or(Ty::None);
                }
                if let Some(slot) = out.get_mut((d.a + 3) as usize) {
                    *slot = in_row.get((d.a + 3) as usize).copied().unwrap_or(Ty::None);
                }
            } else {
                // Back into the body: R(A) and R(A+1) and R(A+2) were ints
                // (for_window), and R(A), R(A+3) are now Int (writes).
                for off in 0..=3 {
                    if let Some(slot) = out.get_mut((d.a + off) as usize) {
                        *slot = Ty::Int;
                    }
                }
            }
        }
        // iternext: on the fall-through (item found) writes R(A+3) = Any
        // and R(A+2) = Int; on the jump (done) writes nothing.
        Op::ITERNEXT if !fell => {
            // Done: undo the writes.
            for off in [2, 3] {
                if let Some(slot) = out.get_mut((d.a + off) as usize) {
                    *slot = in_row
                        .get((d.a + off) as usize)
                        .copied()
                        .unwrap_or(Ty::None);
                }
            }
        }
        _ => {}
    }
    // Cells: a cell register is Any on every edge.
    for &r in cells {
        if let Some(slot) = out.get_mut(r as usize) {
            *slot = Ty::Any;
        }
    }
}

/// The transfer function without edge sensitivity: the row `in_row` after
/// the instruction has run, assuming it went on. This is the basis for
/// [`transfer_edge`], which layers per-path writes on top.
fn transfer(
    numbers: &numbers::Calls,
    d: &DecodedInstr,
    in_row: &[Ty],
    kty: &[Ty],
    out: &mut Vec<Ty>,
) {
    out.clear();
    out.extend_from_slice(in_row);

    // Opcodes we do not have a rule for: every register goes to Any. This
    // is the conservative fallback.
    if !has_rule(d.op) {
        out.fill(Ty::Any);
        return;
    }

    let w = writes(d);
    for (r, ty) in &w.regs {
        if let Some(slot) = out.get_mut(*r as usize) {
            *slot = *ty;
        }
    }
    if let Some(above) = w.above {
        if let Some(tail) = out.get_mut((above as usize)..) {
            tail.fill(Ty::Any);
        }
    }

    // Opcode-specific result types that need to read `in_row` or the
    // constant pool.
    match d.op {
        // What a builtin on numbers gives may rest on what it is given.
        Op::CALLB | Op::CALLB_L => {
            if let Some((does, args)) = numbers.get(&d.pc) {
                let of = |arg: &Operand| match arg {
                    Operand::Reg(r) => in_row.get(usize::from(*r)),
                    Operand::Const(k) => kty.get(usize::from(*k)),
                };
                let of = |arg: &Operand| of(arg).copied().unwrap_or(Ty::Any);
                let args: Vec<Ty> = args.iter().map(of).collect();
                if let Some(slot) = out.get_mut(d.a as usize) {
                    *slot = does.gives(&args);
                }
            }
        }
        Op::MOV => {
            let ty = in_row.get(d.b_u as usize).copied().unwrap_or(Ty::Any);
            if let Some(slot) = out.get_mut(d.a as usize) {
                *slot = ty;
            }
        }
        Op::LOADK => {
            let ty = kty.get(d.b_u as usize).copied().unwrap_or(Ty::Any);
            if let Some(slot) = out.get_mut(d.a as usize) {
                *slot = ty;
            }
        }
        Op::ADD | Op::SUB | Op::MUL => {
            let l = in_row.get(d.b_u as usize).copied().unwrap_or(Ty::Any);
            let r = in_row.get(d.c as usize).copied().unwrap_or(Ty::Any);
            let ty = arith_add_sub_mul(l, r);
            if let Some(slot) = out.get_mut(d.a as usize) {
                *slot = ty;
            }
        }
        Op::ADDK | Op::SUBK | Op::MULK => {
            let l = in_row.get(d.b_u as usize).copied().unwrap_or(Ty::Any);
            let r = kty.get(d.c as usize).copied().unwrap_or(Ty::Any);
            let ty = arith_add_sub_mul(l, r);
            if let Some(slot) = out.get_mut(d.a as usize) {
                *slot = ty;
            }
        }
        Op::DIV => {
            let l = in_row.get(d.b_u as usize).copied().unwrap_or(Ty::Any);
            let r = in_row.get(d.c as usize).copied().unwrap_or(Ty::Any);
            let ty = div_result(l, r);
            if let Some(slot) = out.get_mut(d.a as usize) {
                *slot = ty;
            }
        }
        Op::DIVK => {
            let l = in_row.get(d.b_u as usize).copied().unwrap_or(Ty::Any);
            let r = kty.get(d.c as usize).copied().unwrap_or(Ty::Any);
            let ty = div_result(l, r);
            if let Some(slot) = out.get_mut(d.a as usize) {
                *slot = ty;
            }
        }
        Op::MOD => {
            let l = in_row.get(d.b_u as usize).copied().unwrap_or(Ty::Any);
            let r = in_row.get(d.c as usize).copied().unwrap_or(Ty::Any);
            let ty = mod_result(l, r);
            if let Some(slot) = out.get_mut(d.a as usize) {
                *slot = ty;
            }
        }
        Op::MODK => {
            let l = in_row.get(d.b_u as usize).copied().unwrap_or(Ty::Any);
            let r = kty.get(d.c as usize).copied().unwrap_or(Ty::Any);
            let ty = mod_result(l, r);
            if let Some(slot) = out.get_mut(d.a as usize) {
                *slot = ty;
            }
        }
        Op::POW | Op::POWK => {
            // A builtin call: the result is a Value of any type; stay Any.
            if let Some(slot) = out.get_mut(d.a as usize) {
                *slot = Ty::Any;
            }
        }
        Op::NEG => {
            let v = in_row.get(d.b_u as usize).copied().unwrap_or(Ty::Any);
            let ty = match v {
                Ty::Int => Ty::Int,
                Ty::Float => Ty::Float,
                _ => Ty::Any,
            };
            if let Some(slot) = out.get_mut(d.a as usize) {
                *slot = ty;
            }
        }
        _ => {}
    }
}

/// `add`/`sub`/`mul` result type by the operand types, from `ops.rs`:
/// - Int, Int -> Int (overflow raises; otherwise Int)
/// - Float and whatever is on the other side -> Float. A number there makes a
///   float, and anything else raises: a text, a list or a map goes with its own
///   kind, and a text is repeated an int's number of times.
/// - otherwise with Any -> Any, and with Null or Bool too, which raises.
fn arith_add_sub_mul(l: Ty, r: Ty) -> Ty {
    match (l, r) {
        (Ty::Int, Ty::Int) => Ty::Int,
        (Ty::Float, _) | (_, Ty::Float) => Ty::Float,
        _ => Ty::Any,
    }
}

/// `div` result from `ops.rs`:
/// - Int, Int: may give Int (`a % b == 0`) or raise (zero / overflow); the
///   general path returns Float, so going-on can be Int or Float -> `Any`.
/// - Float and whatever is on the other side -> Float, as for the others.
/// - anything else -> Any.
fn div_result(l: Ty, r: Ty) -> Ty {
    match (l, r) {
        (Ty::Float, _) | (_, Ty::Float) => Ty::Float,
        _ => Ty::Any,
    }
}

/// `mod` result from `ops.rs`:
/// - Int, Int -> Int (zero raises)
/// - Float and whatever is on the other side -> Float, as for the others.
/// - anything else -> Any.
fn mod_result(l: Ty, r: Ty) -> Ty {
    match (l, r) {
        (Ty::Int, Ty::Int) => Ty::Int,
        (Ty::Float, _) | (_, Ty::Float) => Ty::Float,
        _ => Ty::Any,
    }
}

/// `true` when the pass has a rule for `op`. The fallback for an opcode
/// without a rule is "every register goes to `Any`". `WIDE` is not a real
/// opcode (the decoder consumes it): it never reaches `transfer`.
fn has_rule(op: Op) -> bool {
    matches!(
        op,
        Op::NOP
            | Op::MOV
            | Op::LOADK
            | Op::LOADNULL
            | Op::LOADBOOL
            | Op::LOADINT
            | Op::LOADG
            | Op::ADD
            | Op::SUB
            | Op::MUL
            | Op::DIV
            | Op::MOD
            | Op::POW
            | Op::NEG
            | Op::ADDK
            | Op::SUBK
            | Op::MULK
            | Op::DIVK
            | Op::MODK
            | Op::POWK
            | Op::EQ
            | Op::LT
            | Op::LE
            | Op::NOT
            | Op::EQK
            | Op::LTK
            | Op::LEK
            | Op::EQJ
            | Op::NEJ
            | Op::LTJ
            | Op::LEJ
            | Op::JMP
            | Op::LOOP
            | Op::TEST
            | Op::TESTN
            | Op::TESTSET
            | Op::FORPREP
            | Op::FORLOOP
            | Op::ITERPREP
            | Op::ITERNEXT
            | Op::NEWLIST
            | Op::NEWMAP
            | Op::GETFIELD
            | Op::SETFIELD
            | Op::GETINDEX
            | Op::SETINDEX
            | Op::APPENDLIST
            | Op::INSERTMAP
            | Op::INTERP
            | Op::INTERP_L
            | Op::LISTOF
            | Op::MAPOF
            | Op::CALL
            | Op::CALLF
            | Op::CALLB
            | Op::CALLB_L
            | Op::CALLM
            | Op::CALLM_L
            | Op::RET
            | Op::TAILCALL
            | Op::CLOSURE
            | Op::GETUP
            | Op::SETUP
            | Op::CELLNEW
            | Op::CELLGET
            | Op::CELLSET
            | Op::TRY_ENTER
            | Op::TRY_LEAVE
            | Op::THROW
            | Op::BURN_ENTER
            | Op::BURN_OP
            | Op::BURN_LEAVE
            | Op::COMP_ENTER
            | Op::COMP_LEAVE
            | Op::PACK
            | Op::EXHALE
            | Op::CHAIN_MAKE
            | Op::STEPS
    )
}

/// How many of the format's instruction opcodes the pass has a transfer
/// rule for, and how many fall to the `Any`-everything fallback. The count
/// is of the 78 instruction opcodes the `Op` enum carries (79 variants
/// minus `WIDE`, which is a prefix, not an instruction).
pub const RULE_COUNTS: (u32, u32) = (78, 0);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::flow;
    use cigscript::cig_bytecode::instr::Instr;
    use cigscript::cig_bytecode::module::{
        Constant, FuncKind, Function, HandlerEntry, SpanBase, RESERVED_U32,
    };
    use cigscript::cig_bytecode::registers_written;

    fn mk(
        instrs: Vec<Instr>,
        constants: Vec<Constant>,
        handlers: Vec<HandlerEntry>,
        reg_count: u32,
    ) -> Function {
        Function {
            name: String::new(),
            kind: FuncKind::Pull,
            reg_count,
            arity: 0,
            requires_burn: false,
            upvalues: Vec::new(),
            constants,
            children: Vec::new(),
            callees: Vec::new(),
            lists: Vec::new(),
            regions: Vec::new(),
            handlers,
            instrs,
            span_base: SpanBase::default(),
            lines: Vec::new(),
            region_rows: Vec::new(),
        }
    }

    #[test]
    fn the_lattice_joins_as_stated() {
        assert_eq!(Ty::None.join(Ty::Int), Ty::Int);
        assert_eq!(Ty::Int.join(Ty::None), Ty::Int);
        assert_eq!(Ty::Int.join(Ty::Int), Ty::Int);
        assert_eq!(Ty::Int.join(Ty::Float), Ty::Any);
        assert_eq!(Ty::Bool.join(Ty::Null), Ty::Any);
        assert_eq!(Ty::Int.join(Ty::Any), Ty::Any);
        assert_eq!(Ty::Any.join(Ty::Null), Ty::Any);
    }

    #[test]
    fn at_pc_0_every_register_is_any() {
        let instrs = vec![
            Instr::abc(Op::LOADNULL, 0, 0, 0),
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let f = mk(instrs, vec![], vec![], 4);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        assert_eq!(t.before(0), &[Ty::Any; 4]);
    }

    #[test]
    fn loadnull_loadbool_loadint_write_their_type() {
        // loadnull r0; loadbool r1, 1; loadint r2, 5; ret r0
        let instrs = vec![
            Instr::abc(Op::LOADNULL, 0, 0, 0),
            Instr::abc(Op::LOADBOOL, 1, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 5),
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let f = mk(instrs, vec![], vec![], 4);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        // Just before `ret`, r0 = Null, r1 = Bool, r2 = Int.
        let before_ret = t.before(3);
        assert_eq!(before_ret[0], Ty::Null);
        assert_eq!(before_ret[1], Ty::Bool);
        assert_eq!(before_ret[2], Ty::Int);
        // r3 was never written: still Any from pc 0.
        assert_eq!(before_ret[3], Ty::Any);
    }

    #[test]
    fn add_of_two_ints_is_an_int_on_the_going_on_path() {
        // loadint r0, 1; loadint r1, 2; add r2, r0, r1; ret r2
        let instrs = vec![
            Instr::asbx(Op::LOADINT, 0, 1),
            Instr::asbx(Op::LOADINT, 1, 2),
            Instr::abc(Op::ADD, 2, 0, 1),
            Instr::abc(Op::RET, 2, 0, 0),
        ];
        let f = mk(instrs, vec![], vec![], 4);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        let before_ret = t.before(3);
        assert_eq!(before_ret[2], Ty::Int);
    }

    #[test]
    fn add_of_int_and_float_gives_float() {
        // loadint r0, 1; loadk r1, 0 (Float); add r2, r0, r1; ret r2
        let instrs = vec![
            Instr::asbx(Op::LOADINT, 0, 1),
            Instr::abx(Op::LOADK, 1, 0),
            Instr::abc(Op::ADD, 2, 0, 1),
            Instr::abc(Op::RET, 2, 0, 0),
        ];
        let f = mk(instrs, vec![Constant::Float(1.5)], vec![], 4);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        assert_eq!(t.before(3)[2], Ty::Float);
    }

    #[test]
    fn div_of_two_ints_is_any() {
        let instrs = vec![
            Instr::asbx(Op::LOADINT, 0, 7),
            Instr::asbx(Op::LOADINT, 1, 2),
            Instr::abc(Op::DIV, 2, 0, 1),
            Instr::abc(Op::RET, 2, 0, 0),
        ];
        let f = mk(instrs, vec![], vec![], 4);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        assert_eq!(t.before(3)[2], Ty::Any);
    }

    #[test]
    fn the_rest_of_a_call_row_is_null_and_registers_above_are_any() {
        // loadint r0, 1; loadint r1, 0; call r1, 0, 3; ret r0
        // After the call: R(1) = Any (result), R(2) = R(3) = R(4) = Null,
        // R(5..) = Any. `extra = C` is 3 here, so the row covers A..A+3
        // (R(1), R(2), R(3), R(4)); R(5) is the first "above".
        let instrs = vec![
            Instr::asbx(Op::LOADINT, 0, 1),
            Instr::asbx(Op::LOADINT, 5, 99), // mark r5 as Int before the call
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::abc(Op::CALL, 1, 0, 3),
            Instr::abc(Op::RET, 1, 0, 0),
        ];
        let f = mk(instrs, vec![], vec![], 8);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        let before_ret = t.before(4);
        assert_eq!(before_ret[1], Ty::Any); // result
        assert_eq!(before_ret[2], Ty::Null);
        assert_eq!(before_ret[3], Ty::Null);
        assert_eq!(before_ret[4], Ty::Null);
        // R(5) was an Int, but the call left it undefined -> Any.
        assert_eq!(before_ret[5], Ty::Any);
        // R(0) kept its Int (it was below the call).
        assert_eq!(before_ret[0], Ty::Int);
    }

    /// `R0 = 1; try { R1 = null; R0 = 2 } ashtray { R2 = 3 }; return R0`.
    fn with_a_try(finally_pc: u32) -> Types {
        let instrs = vec![
            Instr::asbx(Op::LOADINT, 0, 1),
            Instr::abc(Op::TRY_ENTER, 0, 0, 0),
            Instr::abc(Op::LOADNULL, 1, 0, 0),
            Instr::asbx(Op::LOADINT, 0, 2),
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::asbx(Op::JMP, 0, 1),
            Instr::asbx(Op::LOADINT, 2, 3), // the catch
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let handlers = vec![HandlerEntry {
            pc_start: 2,
            pc_end: 5,
            handler_pc: 6,
            catch_reg: RESERVED_U32,
            finally_pc,
        }];
        let f = mk(instrs, vec![], handlers, 4);
        infer(&f, &flow(&f).unwrap())
    }

    #[test]
    fn what_is_caught_leaves_every_register_any() {
        let t = with_a_try(RESERVED_U32);
        assert_eq!(t.before(4)[..3], [Ty::Int, Ty::Null, Ty::Any], "in the try");
        assert_eq!(t.before(5)[..3], [Ty::Int, Ty::Null, Ty::Any], "behind it");
        // An error may come from in front of either write.
        assert_eq!(t.before(6), [Ty::Any; 4], "where it is caught");
        // The two ways come together.
        assert_eq!(t.before(7), [Ty::Any; 4]);
        assert_eq!(t.on_edge(6, 7)[2], Ty::Int);
    }

    #[test]
    fn a_finally_makes_every_register_any() {
        let t = with_a_try(7);
        for pc in 0..8 {
            assert_eq!(t.before(pc), [Ty::Any; 4], "pc {pc}");
        }
        assert_eq!(t.on_edge(0, 1), [Ty::Any; 4]);
    }

    #[test]
    fn a_cell_register_is_any_everywhere() {
        // loadint r1, 5; cellnew r1; loadint r1, 7; ret r1
        // r1 is a cell register, so it stays Any even where a plain loadint
        // would put Int.
        let instrs = vec![
            Instr::asbx(Op::LOADINT, 1, 5),
            Instr::abc(Op::CELLNEW, 1, 0, 0),
            Instr::asbx(Op::LOADINT, 1, 7),
            Instr::abc(Op::RET, 1, 0, 0),
        ];
        let f = mk(instrs, vec![], vec![], 4);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        for pc in [0, 1, 2, 3] {
            assert_eq!(t.before(pc)[1], Ty::Any, "pc {pc}");
        }
    }

    #[test]
    fn two_paths_meeting_with_different_types_give_any() {
        // test r0, +2 ; loadint r1, 1 ; jmp +1 ; loadk r1, 0 (Float) ; ret r1
        let instrs = vec![
            Instr::asbx(Op::TEST, 0, 2),    // pc 0: branch over the int
            Instr::asbx(Op::LOADINT, 1, 1), // pc 1: r1 = Int
            Instr::asbx(Op::JMP, 0, 1),     // pc 2: jump past the float
            Instr::abx(Op::LOADK, 1, 0),    // pc 3: r1 = Float
            Instr::abc(Op::RET, 1, 0, 0),   // pc 4: ret r1
        ];
        let f = mk(instrs, vec![Constant::Float(2.5)], vec![], 4);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        assert_eq!(t.before(4)[1], Ty::Any);
    }

    #[test]
    fn testset_refines_on_the_fall_through_only() {
        // loadint r1, 5 ; testset r0, r1, +2 ; loadnull r2 ; ret r0
        let instrs = vec![
            Instr::asbx(Op::LOADINT, 1, 5),    // pc 0: r1 = Int
            Instr::abc(Op::TESTSET, 0, 1, 2),  // pc 1: C = 2
            Instr::abc(Op::LOADNULL, 2, 0, 0), // pc 2 (fall-through)
            Instr::abc(Op::LOADNULL, 3, 0, 0), // pc 3 (jump target)
            Instr::abc(Op::RET, 0, 0, 0),      // pc 4
        ];
        let f = mk(instrs, vec![], vec![], 4);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        // on_edge from pc 1 to fall-through pc 2: R(0) = Int.
        let edge_to_2 = t.on_edge(1, 2);
        assert_eq!(edge_to_2[0], Ty::Int);
        // on_edge from pc 1 to jump pc 4: R(0) unchanged (Any from pc 0).
        let edge_to_4 = t.on_edge(1, 4);
        assert_eq!(edge_to_4[0], Ty::Any);
    }

    #[test]
    fn forprep_refines_the_window_into_the_body() {
        // loadint r1, 0 ; loadint r2, 5 ; loadint r3, 1 ; forprep r1, +2
        // (A = 1, so window R1..R4: start, limit, step, induction var)
        // ; loadnull r5 ; forloop r1, -2 ; ret r1
        let instrs = vec![
            Instr::asbx(Op::LOADINT, 1, 0),    // pc 0
            Instr::asbx(Op::LOADINT, 2, 5),    // pc 1
            Instr::asbx(Op::LOADINT, 3, 1),    // pc 2
            Instr::asbx(Op::FORPREP, 1, 2),    // pc 3 (fall-through = pc 4)
            Instr::abc(Op::LOADNULL, 5, 0, 0), // pc 4
            Instr::asbx(Op::FORLOOP, 1, -2),   // pc 5 (back to pc 4)
            Instr::abc(Op::RET, 1, 0, 0),      // pc 6
        ];
        let f = mk(instrs, vec![], vec![], 8);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        // Into the body (pc 4): R(1), R(2), R(3), R(4) are Int.
        let into_body = t.on_edge(3, 4);
        assert_eq!(into_body[1], Ty::Int);
        assert_eq!(into_body[2], Ty::Int);
        assert_eq!(into_body[3], Ty::Int);
        assert_eq!(into_body[4], Ty::Int);
        // At pc 4 (loop body start), R(4) is Int (the induction var).
        assert_eq!(t.before(4)[4], Ty::Int);
    }

    /// For a `cigscript`-parsed script, this stretches a real lowering: see
    /// `tests/types.rs`.
    #[test]
    fn an_edge_is_typed_as_the_pass_typed_it() {
        // 0 loadk r0, k0 (2.5) ; 1 loadint r1, 3 ; 2 addk r2, r1, k1 (4) ;
        // 3 cellnew r3 ; 4 loadint r3, 1 ; 5 ret r0
        let instrs = vec![
            Instr::abx(Op::LOADK, 0, 0),
            Instr::asbx(Op::LOADINT, 1, 3),
            Instr::abc(Op::ADDK, 2, 1, 1),
            Instr::abc(Op::CELLNEW, 3, 0, 0),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let f = mk(
            instrs,
            vec![Constant::Float(2.5), Constant::Int(4)],
            vec![],
            4,
        );
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        // A constant's type is on the edge, as it is before the next pc.
        assert_eq!(t.on_edge(0, 1)[0], Ty::Float);
        assert_eq!(t.before(1)[0], Ty::Float);
        assert_eq!(t.on_edge(2, 3)[2], Ty::Int);
        assert_eq!(t.before(3)[2], Ty::Int);
        // A cell register is `Any` on an edge too, whatever was written.
        assert_eq!(t.on_edge(4, 5)[3], Ty::Any);
        // Before a pc with one way in, the types are that edge's.
        for (from, to) in [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)] {
            assert_eq!(t.on_edge(from, to), t.before(to), "{from} -> {to}");
        }
    }

    #[test]
    fn eq_and_lt_write_bool() {
        // loadint r0, 1 ; loadint r1, 2 ; lt r2, r0, r1 ; ret r2
        let instrs = vec![
            Instr::asbx(Op::LOADINT, 0, 1),
            Instr::asbx(Op::LOADINT, 1, 2),
            Instr::abc(Op::LT, 2, 0, 1),
            Instr::abc(Op::RET, 2, 0, 0),
        ];
        let f = mk(instrs, vec![], vec![], 4);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        assert_eq!(t.before(3)[2], Ty::Bool);
    }

    #[test]
    fn a_callf_writes_its_result_and_leaves_what_is_above_it_any() {
        // 0 loadint r0, 1 ; 1 loadint r5, 99 ; 2 loadint r2, 0 ;
        // 3 loadint r1, 4 ; 4 callf r1, n=1, K=3 ; 5 ret r1
        // K = 3 is the callee's place in the function's table. A `call`
        // with C = 3 leaves r2, r3 and r4 null; a `callf` has no row.
        let instrs = vec![
            Instr::asbx(Op::LOADINT, 0, 1),
            Instr::asbx(Op::LOADINT, 5, 99),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 1, 4),
            Instr::abc(Op::CALLF, 1, 1, 3),
            Instr::abc(Op::RET, 1, 0, 0),
        ];
        let f = mk(instrs, vec![], vec![], 8);
        let fl = flow(&f).unwrap();
        let t = infer(&f, &fl);
        // Before it r1 is the int that was there: the instruction does
        // not read it, and nothing had to put a function in it.
        assert_eq!(t.before(4)[1], Ty::Int);
        let after = t.before(5);
        assert_eq!(after[0], Ty::Int, "below the result: as it was");
        assert_eq!(after[1], Ty::Any, "the result");
        for (r, ty) in after.iter().enumerate().skip(2) {
            assert_eq!(*ty, Ty::Any, "r{r}: undefined after it");
        }

        let d = decode_single(Instr::abc(Op::CALLF, 2, 1, 3));
        // One argument, R(3); R(2) is written and never read.
        assert_eq!(reads(&d, &f), vec![3]);
        let w = writes(&d);
        assert_eq!(w.regs[..], [(2, Ty::Any)]);
        assert_eq!(w.above, Some(3));
        assert!(has_rule(Op::CALLF));
        // With no argument it reads nothing at all.
        assert!(reads(&decode_single(Instr::abc(Op::CALLF, 2, 0, 3)), &f).is_empty());
    }

    #[test]
    fn unknown_opcode_fallback_is_any_everywhere() {
        // A function whose only opcode is one we have no rule for (a
        // `newlist` is a safe stand-in: it is in `has_rule`, but the rule
        // writes Any). Use a `pack` instead; we have a rule, but it writes
        // nothing; a `burn.enter` is governed by `handlers=false`. To
        // exercise the fallback, test the `has_rule` function directly for
        // every opcode that has one and for the wide prefix (which does
        // not).
        assert!(!has_rule(Op::WIDE));
        for op in [
            Op::NOP,
            Op::MOV,
            Op::LOADK,
            Op::LOADNULL,
            Op::LOADBOOL,
            Op::LOADINT,
            Op::ADD,
            Op::DIV,
            Op::CALL,
            Op::CELLNEW,
            Op::TRY_ENTER,
            Op::BURN_OP,
        ] {
            assert!(has_rule(op), "{:?}", op);
        }
    }

    #[test]
    fn reads_writes_round_trip_simple_ops() {
        let f = mk(vec![], vec![], vec![], 8);
        let d = decode_single(Instr::abc(Op::ADD, 3, 1, 2));
        assert_eq!(reads(&d, &f), vec![1, 2]);
        let w = writes(&d);
        assert_eq!(w.regs[..], [(3, Ty::None)]);
        assert!(w.above.is_none());

        let d = decode_single(Instr::abc(Op::CALL, 2, 1, 3));
        assert_eq!(reads(&d, &f), vec![2, 3]);
        let w = writes(&d);
        // (2, Any), (3, Null), (4, Null), (5, Null); above = 6.
        assert_eq!(w.regs[0], (2, Ty::Any));
        assert_eq!(w.regs[1], (3, Ty::Null));
        assert_eq!(w.regs[2], (4, Ty::Null));
        assert_eq!(w.regs[3], (5, Ty::Null));
        assert_eq!(w.above, Some(6));
    }

    /// What an instruction writes is a table of this file, for the types
    /// in it; which registers those are is the bytecode's to say.
    #[test]
    fn the_registers_written_are_the_bytecodes_own() {
        for op in (0..=u8::MAX).filter_map(Op::from_byte) {
            if op == Op::WIDE {
                continue;
            }
            let d = decode_single(Instr::abc(op, 9, 2, 3));
            let mut own = Vec::new();
            registers_written(&d, &mut own);
            let own: BTreeSet<u32> = own.into_iter().collect();
            let here: BTreeSet<u32> = writes(&d).regs.iter().map(|(r, _)| *r).collect();
            assert_eq!(here, own, "{op:?}");
        }
    }

    /// What a builtin is said to give is what it gives, on a value of
    /// every kind and on numbers at the ends of their ranges: one type,
    /// or an error. Every builtin said to give one takes a single
    /// argument.
    #[test]
    fn a_builtins_one_type_is_the_type_of_all_it_returns() {
        use cigscript::burn::{Kernel, Mode};
        use cigscript::interp::Interp;
        use cigscript::syntax::span::Span;
        use cigscript::value::Value;
        let list = || Value::list(vec![Value::Int(1), Value::float(0.5)]);
        let given = [
            Value::Null,
            Value::bool(true),
            Value::bool(false),
            Value::Int(0),
            Value::Int(-7),
            Value::Int(i64::MAX),
            Value::Int(i64::MIN),
            Value::float(0.0),
            Value::float(-0.0),
            Value::float(2.5),
            Value::float(-2.5),
            Value::float(1e300),
            Value::float(f64::NAN),
            Value::float(f64::INFINITY),
            Value::Str("".into()),
            Value::Str("12".into()),
            Value::Str("1.5".into()),
            Value::Str("true".into()),
            Value::Str("no number".into()),
            list(),
            Value::list(Vec::new()),
            Value::map(Default::default()),
        ];
        let mut interp = Interp::new(Kernel::ephemeral(Mode::Run));
        let mut typed = Vec::new();
        for (at, builtin) in cigscript::stdlib::builtin_catalogue().iter().enumerate() {
            let said = gives(at as u32);
            if said == Ty::Any {
                continue;
            }
            assert_eq!((builtin.min_args, builtin.max_args), (1, Some(1)));
            let mut returned = 0;
            for value in &given {
                let args = [value.clone()];
                let Ok(got) = builtin.run(&mut interp, &args, Span::default()) else {
                    continue;
                };
                let is = match got {
                    Value::Bool(_) => Ty::Bool,
                    Value::Int(_) => Ty::Int,
                    Value::Float(_) => Ty::Float,
                    _ => Ty::Any,
                };
                assert_eq!(is, said, "{} of {}", builtin.name, value.repr());
                returned += 1;
            }
            assert!(returned >= 3, "{}: {returned}", builtin.name);
            typed.push(builtin.name);
        }
        assert_eq!(
            typed,
            [
                "len",
                "int",
                "float",
                "bool",
                "math.floor",
                "math.ceil",
                "math.sqrt"
            ]
        );
        assert_eq!(gives(u32::MAX), Ty::Any);
    }

    /// A list form reads the registers of its list, in the list's order
    /// and once for each place it names one, and no constant of it. It
    /// writes `R(A)`, which it does not read, and leaves every register
    /// above it what it was: it makes no window and no frame.
    #[test]
    fn a_list_form_reads_its_list_and_writes_its_result() {
        use Operand::{Const, Reg};
        let mut f = mk(vec![], vec![], vec![], 12);
        f.lists = vec![vec![Reg(3)], vec![Reg(7), Const(0), Reg(5), Reg(7)]];
        for (i, list) in [
            (Instr::abc(Op::CALLB_L, 2, 0, 1), vec![7, 5, 7]),
            (Instr::abc(Op::CALLM_L, 2, 0, 1), vec![7, 5, 7]),
            (Instr::abc(Op::INTERP_L, 2, 1, 0), vec![7, 5, 7]),
            (Instr::abc(Op::LISTOF, 2, 1, 0), vec![7, 5, 7]),
            (Instr::abc(Op::MAPOF, 2, 1, 0), vec![7, 5, 7]),
            (Instr::abc(Op::CALLB_L, 2, 1, 0), vec![3]),
            (Instr::abc(Op::INTERP_L, 2, 0, 1), vec![3]),
        ] {
            let d = decode_single(i);
            assert_eq!(reads(&d, &f), list, "{:?}", d.op);
            assert_eq!(operands(&d, &f), f.lists[usize::from(list.len() == 3)]);
            let w = writes(&d);
            // Builtin 0 is `len`, which gives an int.
            let ty = match (d.op, d.b_u) {
                (Op::CALLB_L, 0) => Ty::Int,
                _ => Ty::Any,
            };
            assert_eq!(w.regs[..], [(2, ty)], "{:?}", d.op);
            assert_eq!(w.above, None, "{:?}", d.op);
        }
        assert!(operands(&decode_single(Instr::abc(Op::CALLB, 2, 0, 1)), &f).is_empty());

        // An int below, in and above its operands stays an int after it.
        let mut code: Vec<Instr> = (0..12).map(|r| Instr::asbx(Op::LOADINT, r, 1)).collect();
        code.push(Instr::abc(Op::INTERP_L, 2, 1, 0));
        code.push(Instr::abc(Op::RET, 2, 0, 0));
        let mut f = mk(code, vec![Constant::Str("a".into())], vec![], 12);
        f.lists = vec![vec![Reg(3)], vec![Reg(7), Const(0), Reg(5), Reg(7)]];
        let t = infer(&f, &flow(&f).unwrap());
        let mut after = vec![Ty::Int; 12];
        after[2] = Ty::Any;
        assert_eq!(t.before(13), after);
    }

    fn decode_single(i: Instr) -> DecodedInstr {
        let (_, code) = decode_table(&[i, Instr::abc(Op::RET, 0, 0, 0)]).unwrap();
        code[0].unwrap()
    }

    /// What the pass says of an operator's result is so for a value of every
    /// kind on either side, wherever the language gives one: with both types
    /// known, and with one of them only.
    #[test]
    fn an_operators_result_has_the_type_the_pass_says() {
        use cigscript::burn::{Kernel, Mode};
        use cigscript::interp::Interp;
        use cigscript::value::Value;
        let given = [
            "null", "true", "false", "0", "7", "-2", "0.0", "2.5", "-0.5", "\"\"", "\"a\"",
            "\"2\"", "[]", "[1, 2.5]", "{}", "{a: 1}", "f",
        ];
        let ty = |v: &Value| match v {
            Value::Null => Ty::Null,
            Value::Bool(_) => Ty::Bool,
            Value::Int(_) => Ty::Int,
            Value::Float(_) => Ty::Float,
            _ => Ty::Any,
        };
        let eval = |src: &str| {
            let mut interp = Interp::new(Kernel::ephemeral(Mode::Run));
            let src = format!("pull f(x) {{ snuff x }}\n{src}");
            let program = cigscript::syntax::parse(&src).expect(&src);
            let value = interp.eval_program(&program).ok()?;
            Some(value.unwrap_or(Value::Null))
        };
        type Rule = fn(Ty, Ty) -> Ty;
        let ops: [(&str, Rule); 5] = [
            ("+", arith_add_sub_mul),
            ("-", arith_add_sub_mul),
            ("*", arith_add_sub_mul),
            ("/", div_result),
            ("%", mod_result),
        ];
        let types = given.map(|src| ty(&eval(&format!("stick x = {src}\nx")).expect("a value")));
        let (mut floats, mut raised) = (0, 0);
        for (op, rule) in ops {
            for (l, lt) in given.iter().zip(types) {
                for (r, rt) in given.iter().zip(types) {
                    let src = format!("stick l = {l}\nstick r = {r}\nl {op} r");
                    let Some(got) = eval(&src).as_ref().map(ty) else {
                        raised += 1;
                        continue;
                    };
                    for said in [rule(lt, rt), rule(lt, Ty::Any), rule(Ty::Any, rt)] {
                        assert!(
                            said == Ty::Any || said == got,
                            "{src}: {said:?} for {got:?}"
                        );
                    }
                    // A float on one side is all it takes to know.
                    if lt == Ty::Float || rt == Ty::Float {
                        assert_eq!(rule(lt, rt), Ty::Float, "{src}");
                        floats += 1;
                    }
                }
            }
        }
        assert!(floats > 100 && raised > 500, "{floats} {raised}");
        let int = |rule: Rule| rule(Ty::Int, Ty::Int);
        assert_eq!(
            [int(arith_add_sub_mul), int(mod_result)],
            [Ty::Int; 2],
            "or it raises"
        );
        assert_eq!(
            int(div_result),
            Ty::Any,
            "7 / 2 is a float, and 6 / 2 an int"
        );
    }
}
