// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The bytecode's control-flow facts: for each instruction, every pc it can
//! go on to, which registers can carry a cell, which pcs are the targets of
//! backward jumps, and whether the function has a handler (a `try`).
//!
//! A function is decoded once ([`cig_bytecode::instr::decode_table`]) and
//! every pc named here is a first-word pc. Nothing in [`Flow`] holds an
//! unordered map: a `BTreeMap`/`BTreeSet` keeps the same function giving the
//! same [`Flow`] on any host.
//!
//! ## What a successor is
//!
//! For an instruction decoded at first-word pc `p` with width `w`, the next
//! sequential pc is `p + w`. The successor set is:
//!
//! - `ret`, `tailcall`, `throw`: empty (the frame leaves).
//! - `jmp`, `loop`: the jump target only.
//! - `test`, `testn`, `testset`, `eqj`, `nej`, `ltj`, `lej`, `forprep`,
//!   `forloop`, `iternext`: fall-through and the jump target.
//! - `try.leave 0`: fall-through, and the `finally_pc` it leads into, from its
//!   `try` or from the catch of that, over-approximating a
//!   pending finally's resumption (see "Handlers" below). Nothing at the end of a
//!   `finally` that only errors come into, which raises its error again
//!   ([`Flow::only_raises`]). In a function that is quiet: that, or fall-through alone.
//! - `try.leave` with any other `A`: fall-through. It closes its `try`.
//! - Every other instruction: fall-through only.
//!
//! ## Handlers
//!
//! A handler's `handler_pc` and `finally_pc` are reached from every
//! instruction of its body range when that instruction raises. Modelling
//! every raise as an extra edge would clutter `succs`; instead, the pcs are
//! surfaced as [`Flow::handler_entries`] so the types pass can mark them as
//! entry points (every register `Any` there). The `succs` map includes a
//! `try.leave` → `finally_pc` edge so the normal control-flow path (`A = 0`
//! with a finally) is closed, as the VM's `leave` does. This is a sound
//! over-approximation of the exact pcs a `try.leave` from a finally stage
//! resumes to (`Pending::Next` holds a dynamic pc). Those are not in the map.
//! [`crate::finally`] has them for whoever asks what is read behind one, and the
//! passes that ask what a register holds take it for anything, all through a
//! function with such a `finally` ([`Flow::goes_on_unseen`]).
//!
//! In a function that is quiet ([`Quiet`]) only an error comes into a `finally`, as into
//! a catch. The lowering has written a copy of it for every other way. A function that isn't
//! may have such a one beside another that is one block for all ways.
//!
//! ## Loop heads
//!
//! A pc is a loop head when it is the target of a backward jump (target pc
//! at or before the jumping instruction's first-word pc: an instruction
//! that jumps to itself is a loop). The jumps
//! that can go backward are the unconditional `jmp` and `loop`, the
//! conditional `test`/`testn`/`testset`/`eqj`/`nej`/`ltj`/`lej`, and
//! `iternext`. `forprep` and `forloop` are also included (a wide negative
//! offset is possible even if not usual) since what counts is the target pc.
//!
//! ## Leaders
//!
//! A leader is a first-word pc that starts a block. The set is:
//!
//! - pc 0;
//! - every jump target (including `forprep`/`forloop`/`iternext` targets);
//! - the pc after every instruction that branches (so the fall-through path
//!   starts a block too);
//! - every handler's `handler_pc` and `finally_pc`;
//! - the pc after a `jmp`, a `loop`, a `ret`, a `tailcall`, a `throw`, a
//!   `call` and a `callf` (nothing falls through the first five, and a
//!   frame is gone back to after the last two).
//!
//! ## Resume points
//!
//! Where a function's native code can be entered (cig-compile's decision
//! 0008): pc 0, the pc after every `call` and every `callf`, every loop
//! head, and every handler's `handler_pc` and `finally_pc`. Each is a
//! leader.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::module::{Function, HandlerEntry, RESERVED_U32};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::cig_bytecode::Quiet;

use crate::body::Entered;
use crate::calls::Small;
use crate::entries::Entry;
use crate::finally::{finallys, Finallys};
use crate::names::{self, Names};
use crate::plan::Weight;
use crate::splice::Captured;

/// One handler of a function, as [`Flow`] reports it: the body's range, the
/// catch's entry (equal to the finally's entry when the handler has no
/// catch), and the finally's entry (or [`RESERVED_U32`] when there is none).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HandlerFlow {
    /// First pc of the body (inclusive, first-word).
    pub pc_start: u32,
    /// Pc after the body's last instruction.
    pub pc_end: u32,
    /// Where a raise in the body sends the frame (the catch's entry, or the
    /// finally's when the handler has no catch).
    pub handler_pc: u32,
    /// The finally's entry, or [`RESERVED_U32`] when there is none.
    pub finally_pc: u32,
    /// The register a catch binding takes, or [`RESERVED_U32`] when the
    /// handler has none.
    pub catch_reg: u32,
}

impl HandlerFlow {
    /// The handler as the bytecode has it (a sentinel, [`RESERVED_U32`], where it
    /// catches into no register or has no finally).
    pub(crate) fn of(h: &HandlerEntry) -> HandlerFlow {
        HandlerFlow {
            pc_start: h.pc_start,
            pc_end: h.pc_end,
            handler_pc: h.handler_pc,
            finally_pc: h.finally_pc,
            catch_reg: h.catch_reg,
        }
    }
}

/// The bytecode's flow facts for one function.
#[derive(Clone, Debug)]
pub struct Flow {
    /// Every first-word pc that starts a block, ascending.
    pub leaders: Vec<u32>,
    /// For each instruction (by first-word pc): the pcs it can go on to, in
    /// the bytecode's own flow.
    pub succs: BTreeMap<u32, Vec<u32>>,
    /// The targets of backward jumps.
    pub loop_heads: BTreeSet<u32>,
    /// The registers that can carry a cell: the `A` of every `cellnew`.
    pub cells: BTreeSet<u32>,
    /// A call of the function's ends one of those cells ([`ends_a_cell`]).
    pub(crate) ends_a_cell: bool,
    /// The `iterprep`s that machine code runs: of the loops that walk a list itself. Whoever
    /// knows the module says them ([`crate::walked`]).
    pub(crate) begins: crate::walked::Begins,
    /// The `mov`s that machine code runs though one of their two registers carries a
    /// cell ([`shares`]).
    pub(crate) shares: BTreeSet<u32>,
    /// The function has a handler (a `try`).
    pub handlers: bool,
    /// The function's handlers, in the function's own handler-table order.
    /// Empty when `handlers` is false.
    pub handler_entries: Vec<HandlerFlow>,
    /// Of a function that is quiet, which handler takes an error, by the pc it was
    /// raised at: the VM looks in the same table, and keeps no record of the tries it
    /// is in. So it waits for no `try.enter` and no `try.leave`
    /// ([`Flow::is_nothing`]).
    pub(crate) quiet: Option<Quiet>,
    /// Of a function that isn't: the ends of its `finally`s that only errors come into, by
    /// their pcs.
    pub(crate) raised_again: BTreeSet<u32>,
    /// The functions it calls that only raise, by their numbers in its table of
    /// callees: nothing comes back from such a call ([`Flow::never_returns`]). None
    /// until somebody who knows the module says so.
    pub(crate) raises: BTreeSet<u32>,
    /// Where the function's native code can be entered, ascending: pc 0,
    /// the pc after every `call` and `callf`, every loop head, every
    /// handler's `handler_pc` and `finally_pc`. The first is 0.
    pub resumes: Vec<u32>,
    /// Every first-word pc of the function. `succs`'s keys are a subset.
    pub pcs: Vec<u32>,
    /// The function's register count.
    pub reg_count: u32,
    /// Where its calls go: the small functions its `callf`s name, by their
    /// place in the function's `callees` ([`crate::calls`]). Empty from
    /// [`flow`], which sees one function alone.
    pub(crate) small: BTreeMap<u32, Arc<Small>>,
    /// The typed entries of the functions they name ([`crate::entries`]). Empty
    /// as `small` is.
    pub(crate) typed: BTreeMap<u32, Vec<Arc<Entry>>>,
    /// And the other functions they name that can be written in the call's
    /// place ([`crate::splice`]), with what one weighs there. Empty as
    /// `small` is, and once they are written.
    pub(crate) bare: BTreeMap<u32, Weight>,
    /// The calls through a value that can be written for the functions a
    /// profile saw there, by their pcs, with what one weighs. Empty as `bare`
    /// is.
    pub(crate) through: BTreeMap<u32, Weight>,
    /// The calls of a list's `map` or `filter` that can be written there with the function
    /// they are given ([`crate::splice`]), by their pcs, with what one weighs. Empty as
    /// `bare` is.
    pub(crate) walks: BTreeMap<u32, Weight>,
    /// The functions its `callf`s name whose body this function's can enter by
    /// itself ([`Entered`]), by their place in the function's `callees`. Empty
    /// as `small` is, and in a function that makes cells.
    pub(crate) entered: BTreeMap<u32, Entered>,
    /// How many functions the module has, where this one's body can make calls
    /// by itself; 0 where it can not.
    pub(crate) functions: u32,
    /// The calls of a method by a name that the runtime has one of too, and that go to a
    /// function of the script's in a map as far as anybody knows: by their pcs
    /// ([`Flow::method`]). Empty as `small` is.
    pub(crate) own: BTreeSet<u32>,
    /// The captured variables the function names, by their numbers, where it
    /// is one with others in it: empty where they are its own upvalues.
    pub(crate) captured: Vec<Captured>,
    /// The checks of a value's type by its name ([`crate::names`]): each
    /// `type_of(x) == "int"` that is a compare of a tag to machine code.
    pub(crate) names: Names,
}

impl Flow {
    /// Whether a `finally` begins at `pc`.
    pub(crate) fn begins_a_finally(&self, pc: u32) -> bool {
        self.handler_entries.iter().any(|h| h.finally_pc == pc)
    }

    /// Whether the function has a `finally`.
    pub(crate) fn has_a_finally(&self) -> bool {
        let mut all = self.handler_entries.iter();
        all.any(|h| h.finally_pc != RESERVED_U32)
    }

    /// Whether it has one that a way out of its `try` leads into. Where that goes on to when
    /// it is through is none of [`Flow::succs`] ([`crate::finally`]).
    pub(crate) fn goes_on_unseen(&self) -> bool {
        self.quiet.is_none() && self.has_a_finally()
    }

    /// Whether the VM keeps a record of its tries.
    pub(crate) fn keeps_records(&self) -> bool {
        self.handlers && self.quiet.is_none()
    }

    /// Whether `d` is nobody's to run: it opens or closes a `try` of a function that
    /// is quiet. (At the end of a `finally` there an error waits, and somebody has it.)
    pub(crate) fn is_nothing(&self, d: &DecodedInstr) -> bool {
        self.quiet.as_ref().is_some_and(|quiet| match d.op {
            Op::TRY_ENTER => true,
            Op::TRY_LEAVE => !quiet.ends_a_finally(d.pc),
            _ => false,
        })
    }

    /// Whether `d` raises an error and does nothing else: a `throw`, or the end of a
    /// `finally` that only errors come into.
    pub(crate) fn only_raises(&self, d: &DecodedInstr) -> bool {
        only_raises(self.quiet.as_ref(), d) || self.raised_again.contains(&d.pc)
    }

    /// Whether a `try` of the function takes an error that is raised at `pc`, in the
    /// function or in what it calls there. (Where the VM keeps a record of the tries, one
    /// may be left already at a pc between the instructions that it guards.)
    pub(crate) fn catches(&self, pc: u32) -> bool {
        match &self.quiet {
            Some(quiet) => quiet.at(pc as usize).is_some(),
            None => {
                let mut all = self.handler_entries.iter();
                all.any(|h| (h.pc_start..h.pc_end).contains(&pc))
            }
        }
    }

    /// Whether nothing comes back from the call `d`: the function that it names only
    /// raises.
    pub(crate) fn never_returns(&self, d: &DecodedInstr) -> bool {
        d.op == Op::CALLF && self.raises.contains(&d.c)
    }

    /// The captured variable the function names by the number `up`.
    pub(crate) fn captured(&self, up: u32) -> Captured {
        let own = Captured {
            closure: None,
            up,
            same: up,
        };
        self.captured.get(up as usize).copied().unwrap_or(own)
    }
}

/// Build the flow of `f`.
///
/// Fails when the function does not decode (a bad opcode, a dangling or
/// doubled `WIDE`, an empty instruction stream). The error is a short
/// human-readable string: it names the pc.
pub fn flow(f: &Function) -> Result<Flow, String> {
    if f.instrs.is_empty() {
        return Err("empty function".to_string());
    }
    let (first_word_pcs, code) = decode_table(&f.instrs).map_err(|e| format!("{e:?}"))?;

    // Every instruction's first-word pc, ascending.
    let pcs: Vec<u32> = first_word_pcs.iter().collect();

    let handler_entries: Vec<HandlerFlow> = f.handlers.iter().map(HandlerFlow::of).collect();
    let handlers = !handler_entries.is_empty();
    // The VM asks this of the function as the module has it. Whoever hands in one with
    // calls in place sees to it that the two say the same (`body.rs`).
    let quiet = Quiet::of(f, &code);

    // Successors.
    let mut succs: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for pc in &pcs {
        let Some(Some(d)) = code.get(*pc as usize) else {
            continue;
        };
        let to = match d.op {
            _ if only_raises(quiet.as_ref(), d) => Vec::new(),
            Op::TRY_LEAVE if quiet.is_some() => vec![d.pc + d.width],
            _ => successors(d, &handler_entries),
        };
        succs.insert(*pc, to);
    }

    // Cells: A of every cellnew.
    let mut cells: BTreeSet<u32> = BTreeSet::new();
    for d in code.iter().flatten() {
        if d.op == Op::CELLNEW {
            cells.insert(d.a);
        }
    }

    // Loop heads: targets of backward jumps.
    let mut loop_heads: BTreeSet<u32> = BTreeSet::new();
    for d in code.iter().flatten() {
        if let Some(target) = target_of(d) {
            if target <= d.pc {
                loop_heads.insert(target);
            }
        }
    }

    // Leaders: pc 0; every branch target; the pc after every branching
    // instruction; every handler's handler_pc and finally_pc.
    let mut leader_set: BTreeSet<u32> = BTreeSet::new();
    leader_set.insert(0);
    for d in code.iter().flatten() {
        let next = d.pc + d.width;
        match d.op {
            Op::JMP | Op::LOOP => {
                if let Some(t) = target_of(d) {
                    leader_set.insert(t);
                }
                // Nothing falls through a jump: what follows starts a
                // block of its own, reached or not.
                leader_set.insert(next);
            }
            Op::TEST
            | Op::TESTN
            | Op::TESTSET
            | Op::EQJ
            | Op::NEJ
            | Op::LTJ
            | Op::LEJ
            | Op::FORPREP
            | Op::FORLOOP
            | Op::ITERNEXT => {
                if let Some(t) = target_of(d) {
                    leader_set.insert(t);
                }
                leader_set.insert(next);
            }
            Op::RET | Op::TAILCALL | Op::THROW => {
                // The frame leaves: `next` is not reached by fall-through.
                // It starts a block of its own, reached by a jump or not at
                // all.
                leader_set.insert(next);
            }
            // The frame is gone back to at the pc after a call, whether
            // the callee is a value (`call`) or named by its index
            // (`callf`).
            op if is_call(op) => {
                leader_set.insert(next);
            }
            _ if only_raises(quiet.as_ref(), d) => {
                leader_set.insert(next);
            }
            Op::TRY_LEAVE if quiet.is_some() => {}
            Op::TRY_LEAVE => {
                leader_set.insert(next);
                for h in &handler_entries {
                    if (h.pc_start..h.pc_end).contains(&d.pc) && h.finally_pc != RESERVED_U32 {
                        leader_set.insert(h.finally_pc);
                    }
                }
            }
            _ => {}
        }
    }
    for h in &handler_entries {
        if h.handler_pc != RESERVED_U32 {
            leader_set.insert(h.handler_pc);
        }
        if h.finally_pc != RESERVED_U32 {
            leader_set.insert(h.finally_pc);
        }
    }
    // A leader must be a first-word pc; trim any that is not (a defensive
    // check, since the verifier already refuses a jump into a WIDE pair).
    let leaders: Vec<u32> = leader_set
        .into_iter()
        .filter(|pc| pcs.binary_search(pc).is_ok())
        .collect();

    // Resume points: every one is an instruction of the function, so a
    // call that ends the function has none after it.
    let mut resume_set: BTreeSet<u32> = loop_heads.clone();
    resume_set.insert(0);
    for d in code.iter().flatten() {
        if is_call(d.op) {
            resume_set.insert(d.pc + d.width);
        }
    }
    for h in &handler_entries {
        resume_set.extend([h.handler_pc, h.finally_pc]);
    }
    let resumes: Vec<u32> = resume_set
        .into_iter()
        .filter(|pc| pcs.binary_search(pc).is_ok())
        .collect();

    let mut flow = Flow {
        leaders,
        succs,
        resumes,
        loop_heads,
        cells,
        ends_a_cell: ends_a_cell(&code),
        shares: shares(&code),
        begins: BTreeMap::new(),
        handlers,
        handler_entries,
        quiet,
        raised_again: BTreeSet::new(),
        raises: BTreeSet::new(),
        pcs,
        reg_count: f.reg_count,
        small: BTreeMap::new(),
        typed: BTreeMap::new(),
        bare: BTreeMap::new(),
        through: BTreeMap::new(),
        walks: BTreeMap::new(),
        entered: BTreeMap::new(),
        functions: 0,
        own: BTreeSet::new(),
        captured: Vec::new(),
        names: Names::default(),
    };
    if flow.goes_on_unseen() {
        let all = finallys(&code, &flow);
        // A catch leads into the `finally` as its `try` does, and stands outside of what the
        // handler guards, which is all that [`successors`] sees.
        for (from, to) in into_finallys(&code, &flow, all.as_ref()) {
            let ways = flow.succs.entry(from).or_default();
            if !ways.contains(&to) {
                ways.push(to);
            }
        }
        // An error that waits at the end of a `finally` goes on from there, and if nobody else
        // comes into it, nobody goes on behind it.
        for (pc, (_, behind)) in all.into_iter().flat_map(|all| all.ends) {
            if behind.is_empty() {
                flow.raised_again.insert(pc);
                flow.succs.insert(pc, Vec::new());
            }
        }
    }
    // Last: a check is read from the flow itself, and from what is read
    // again in it.
    flow.names = names::names(f, &code, &flow);
    Ok(flow)
}

/// Each `try.leave` that leads into a `finally`, with where that begins. Where nobody can say which
/// `try` one belongs to (the lowering writes no such function), it may be any.
fn into_finallys(
    code: &[Option<DecodedInstr>],
    flow: &Flow,
    all: Option<&Finallys>,
) -> Vec<(u32, u32)> {
    if let Some(all) = all {
        let into = all.into.iter();
        return into
            .map(|(pc, (which, _))| (*pc, all.all[*which]))
            .collect();
    }
    let begins = flow.handler_entries.iter().map(|h| h.finally_pc);
    let begins: Vec<u32> = begins.filter(|pc| *pc != RESERVED_U32).collect();
    let leaves = code.iter().flatten();
    let leaves = leaves.filter(|d| d.op == Op::TRY_LEAVE && d.a == 0);
    let each = leaves.flat_map(|d| begins.iter().map(|to| (d.pc, *to)));
    each.collect()
}

/// [`Flow::only_raises`], in a function that is as `quiet` says.
fn only_raises(quiet: Option<&Quiet>, d: &DecodedInstr) -> bool {
    match d.op {
        Op::THROW => true,
        Op::TRY_LEAVE if d.a == 0 => quiet.is_some_and(|quiet| quiet.ends_a_finally(d.pc)),
        _ => false,
    }
}

/// Whether `op` makes a frame the VM comes back from at the next pc: a
/// `call` of a function value, or a `callf` of a function the
/// instruction names by its index. A `tailcall` ends the frame it is in
/// and is neither. The generator's one list of opcodes says which they
/// are.
pub fn is_call(op: Op) -> bool {
    crate::ops::answer(op) == crate::ops::Answer::Call
}

/// Whether a call in `code` ends a cell of the function's own: it ends those of the
/// registers from its first argument on, which are the callee's then. (A function that
/// lies in a map has its registers above all of these.)
pub(crate) fn ends_a_cell(code: &[Option<DecodedInstr>]) -> bool {
    let all = || code.iter().flatten();
    let cells = all().filter(|d| d.op == Op::CELLNEW);
    let last = cells.map(|d| d.a).max();
    let mut calls = all().filter(|d| is_call(d.op));
    last.is_some_and(|last| calls.any(|d| last > d.a))
}

/// The `mov`s between a register that has got a cell and one that never has any. The
/// lowering reads a variable that a function inside shares by such a `mov`, and writes it by
/// one. Whether the register carries its cell there is asked when the code runs: here the
/// instruction that gives it one only has to stand in front. None in a function whose calls
/// end cells, which are other ones later.
fn shares(code: &[Option<DecodedInstr>]) -> BTreeSet<u32> {
    let all = || code.iter().flatten();
    let cells = all().filter(|d| d.op == Op::CELLNEW);
    let cells: BTreeSet<u32> = cells.map(|d| d.a).collect();
    if cells.is_empty() || ends_a_cell(code) {
        return BTreeSet::new();
    }
    let mut made = BTreeSet::new();
    let mut shares = BTreeSet::new();
    for d in all() {
        if d.op == Op::CELLNEW {
            made.insert(d.a);
        }
        let (to, from) = (d.a, d.b_u);
        let reads = made.contains(&from) && !cells.contains(&to);
        let writes = made.contains(&to) && !cells.contains(&from);
        if d.op == Op::MOV && (reads || writes) {
            shares.insert(d.pc);
        }
    }
    shares
}

/// Whether function `f`, whose instructions are `code`, has a `finally` that goes on where none of
/// [`Flow::succs`] says ([`Flow::goes_on_unseen`]): for whoever has no flow of it.
pub(crate) fn goes_on_unseen(f: &Function, code: &[Option<DecodedInstr>]) -> bool {
    let has_a_finally = f.handlers.iter().any(|h| h.finally_pc != RESERVED_U32);
    has_a_finally && Quiet::of(f, code).is_none()
}

/// The pcs an instruction can go on to.
pub(crate) fn successors(d: &DecodedInstr, handlers: &[HandlerFlow]) -> Vec<u32> {
    let next = d.pc + d.width;
    let mut out: Vec<u32> = Vec::new();
    match d.op {
        Op::RET | Op::TAILCALL | Op::THROW => {}
        Op::JMP | Op::LOOP => {
            if let Some(t) = target_of(d) {
                out.push(t);
            }
        }
        Op::TEST
        | Op::TESTN
        | Op::TESTSET
        | Op::EQJ
        | Op::NEJ
        | Op::LTJ
        | Op::LEJ
        | Op::FORPREP
        | Op::FORLOOP
        | Op::ITERNEXT => {
            out.push(next);
            if let Some(t) = target_of(d) {
                if t != next {
                    out.push(t);
                }
            }
        }
        Op::TRY_LEAVE => {
            out.push(next);
            // Where a try.leave's pending finally resumes to is dynamic. A
            // sound over-approximation: every finally_pc of a handler whose
            // body range contains this instruction. With `A != 0` it goes into none.
            for h in handlers {
                if d.a == 0
                    && (h.pc_start..h.pc_end).contains(&d.pc)
                    && h.finally_pc != RESERVED_U32
                    && !out.contains(&h.finally_pc)
                {
                    out.push(h.finally_pc);
                }
            }
        }
        _ => {
            out.push(next);
        }
    }
    out
}

/// The blocks that begin at one of `leaders` and from which every way ends in an error
/// ([`Flow::only_raises`]) or with the program (`exit`). One runs once at most, unless
/// somebody catches the error.
pub(crate) fn lost(code: &[Option<DecodedInstr>], leaders: &[u32], flow: &Flow) -> BTreeSet<u32> {
    let ends = |d: &DecodedInstr| match d.op {
        _ if flow.only_raises(d) => true,
        Op::CALLB | Op::CALLB_L => {
            let builtin = cigscript::stdlib::builtin_catalogue().get(d.b_u as usize);
            builtin.is_some_and(|builtin| builtin.name == "exit")
        }
        _ => false,
    };
    // Each block with the ones it goes on in, or `None` where it ends in one of those.
    let blocks = leaders.iter().enumerate().map(|(n, from)| {
        let to = leaders.get(n + 1).copied().unwrap_or(code.len() as u32);
        let own = code.get(*from as usize..to as usize).unwrap_or_default();
        let last = own.iter().flatten().last();
        let on = last.and_then(|d| flow.succs.get(&d.pc)).cloned();
        let is_end = own.iter().flatten().any(ends);
        (*from, (!is_end).then(|| on.unwrap_or_default()))
    });
    let blocks: Vec<(u32, Option<Vec<u32>>)> = blocks.collect();
    let mut lost = BTreeSet::new();
    loop {
        let before = lost.len();
        for (from, on) in blocks.iter().rev() {
            let is_lost = on.as_ref().is_none_or(|on| {
                let mut each = on.iter();
                !on.is_empty() && each.all(|to| lost.contains(to))
            });
            if is_lost {
                lost.insert(*from);
            }
        }
        if lost.len() == before {
            return lost;
        }
    }
}

/// Whether a function of this `code` is ever in a loop of its own: one of its
/// `steps` says so. A loop that always ends in its first turn has no way back,
/// so its head is none of [`Flow::loop_heads`], and it is one all the same: an
/// error in it says so, and so does one in what it calls.
pub(crate) fn has_loops(code: &[Option<DecodedInstr>]) -> bool {
    let mut each = code.iter().flatten();
    each.any(|d| d.op == Op::STEPS && d.a != 0)
}

/// The jump target of an instruction that carries one, or `None`. The
/// offset is in instruction words from the pc after the first word.
pub fn target_of(d: &DecodedInstr) -> Option<u32> {
    match d.op {
        // AsBx jumps: offset is `b_s`.
        Op::JMP | Op::LOOP | Op::TEST | Op::TESTN | Op::FORPREP | Op::FORLOOP | Op::ITERNEXT => {
            jump_target(d.pc, d.b_s)
        }
        // ABC fused jumps: offset is `c_s`.
        Op::TESTSET | Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ => jump_target(d.pc, d.c_s),
        _ => None,
    }
}

/// `pc + 1 + offset` as the bytecode's rule has it, as a `u32`. `None` when
/// the arithmetic would wrap (the verifier has already refused that).
fn jump_target(pc: u32, offset: i32) -> Option<u32> {
    let i: i64 = i64::from(pc) + 1 + i64::from(offset);
    u32::try_from(i).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cigscript::cig_bytecode::instr::Instr;
    use cigscript::cig_bytecode::module::{FuncKind, Function, SpanBase};

    fn mk(instrs: Vec<Instr>, handlers: Vec<HandlerEntry>) -> Function {
        Function {
            name: String::new(),
            kind: FuncKind::Pull,
            reg_count: 8,
            arity: 0,
            requires_burn: false,
            upvalues: Vec::new(),
            constants: Vec::new(),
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

    /// How many blocks of `f` are lost, and how many it has.
    fn lost_of(body: &str) -> (usize, usize) {
        let source = format!("pull f(x) {{\n{body}\n}}\nexhale f(1)\n");
        let program = cigscript::syntax::parse(&source).expect("parses");
        let bytes = cigscript::lower::module_bytes(&program, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let f = &module.main.children[0];
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let flow = flow(f).expect("flows");
        (lost(&code, &flow.leaders, &flow).len(), flow.leaders.len())
    }

    #[test]
    fn a_block_is_lost_where_every_way_from_it_ends_in_an_error() {
        let lost = |body: &str| lost_of(body).0;
        assert_eq!(lost("  snuff x"), 0);
        assert!(lost("  if x > 1 {\n    cough \"no\"\n  }\n  snuff x") > 0);
        assert!(lost("  if x > 1 {\n    exit(2)\n  }\n  snuff x") > 0);
        // One of two ways goes on.
        let one =
            "  if x > 1 {\n    if x > 2 {\n      cough \"no\"\n    }\n    snuff 5\n  }\n  snuff x";
        let both = "  if x > 1 {\n    if x > 2 {\n      cough \"no\"\n    }\n    cough \"nor\"\n  }\n  snuff x";
        assert!(
            lost(both) > lost(one) + 1,
            "{} and {}",
            lost(both),
            lost(one)
        );
        // A loop that nobody leaves ends in nothing, and one behind which all is lost
        // may take long to get there.
        assert_eq!(lost("  while true {\n    x += 1\n  }"), 0);
        // All of it: the first block too.
        let (all, blocks) = lost_of("  cough \"always\"");
        assert!(all > 0 && all <= blocks);
    }

    #[test]
    fn a_ret_has_no_successors() {
        // loadnull r0; ret r0
        let instrs = vec![
            Instr::abc(Op::LOADNULL, 0, 0, 0),
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let f = mk(instrs, vec![]);
        let fl = flow(&f).unwrap();
        assert_eq!(fl.succs.get(&0), Some(&vec![1]));
        assert_eq!(fl.succs.get(&1), Some(&vec![]));
        assert!(!fl.handlers);
        assert_eq!(fl.pcs, vec![0, 1]);
        assert_eq!(fl.reg_count, 8);
    }

    #[test]
    fn a_conditional_jump_has_two_successors() {
        // test r0, +2 ; loadnull r1 ; loadnull r2 ; ret r0
        let instrs = vec![
            Instr::asbx(Op::TEST, 0, 2),
            Instr::abc(Op::LOADNULL, 1, 0, 0),
            Instr::abc(Op::LOADNULL, 2, 0, 0),
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let f = mk(instrs, vec![]);
        let fl = flow(&f).unwrap();
        // test at pc 0 with sBx=+2: fall-through pc 1, jump pc 3.
        let mut s0 = fl.succs.get(&0).unwrap().clone();
        s0.sort();
        assert_eq!(s0, vec![1, 3]);
        assert_eq!(fl.leaders, vec![0, 1, 3]);
        // A backward jump makes a loop head.
    }

    #[test]
    fn a_backward_jump_makes_a_loop_head() {
        // loadnull r0 ; jmp -2 ; ret r0
        let instrs = vec![
            Instr::abc(Op::LOADNULL, 0, 0, 0),
            Instr::asbx(Op::JMP, 0, -2),
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let f = mk(instrs, vec![]);
        let fl = flow(&f).unwrap();
        // jmp at pc 1 with offset -2: target = 1 + 1 + (-2) = 0.
        assert_eq!(fl.succs.get(&1), Some(&vec![0]));
        assert!(fl.loop_heads.contains(&0));
    }

    #[test]
    fn an_instruction_that_jumps_to_itself_is_a_loop_head() {
        // loadnull r0 ; jmp -1 (to itself) ; ret r0
        let instrs = vec![
            Instr::abc(Op::LOADNULL, 0, 0, 0),
            Instr::asbx(Op::JMP, 0, -1),
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let fl = flow(&mk(instrs, vec![])).unwrap();
        assert_eq!(fl.succs.get(&1), Some(&vec![1]));
        assert!(fl.loop_heads.contains(&1));
        // What follows a jump starts a block of its own.
        assert_eq!(fl.leaders, vec![0, 1, 2]);
        assert_eq!(fl.resumes, vec![0, 1]);
    }

    #[test]
    fn a_body_can_be_entered_at_its_start_after_a_call_and_at_a_loops_start() {
        // 0 loadnull r0 ; 1 call r0 (no arguments) ; 2 test r0, -2 (to 1) ;
        // 3 call r0 ; 4 ret r0
        let instrs = vec![
            Instr::abc(Op::LOADNULL, 0, 0, 0),
            Instr::abc(Op::CALL, 0, 0, 0),
            Instr::asbx(Op::TEST, 0, -2),
            Instr::abc(Op::CALL, 0, 0, 0),
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let fl = flow(&mk(instrs, vec![])).unwrap();
        // The start, the loop's start, and the pc after each call.
        assert_eq!(fl.resumes, vec![0, 1, 2, 4]);
        // Every resume point starts a block.
        for pc in &fl.resumes {
            assert!(fl.leaders.contains(pc), "{pc}");
        }
        // A call that ends the function has no instruction after it.
        let instrs = vec![
            Instr::abc(Op::LOADNULL, 0, 0, 0),
            Instr::abc(Op::CALL, 0, 0, 0),
        ];
        assert_eq!(flow(&mk(instrs, vec![])).unwrap().resumes, vec![0]);
    }

    #[test]
    fn the_pc_after_a_callf_starts_a_block_and_is_a_resume_point() {
        // 0 loadnull r1 ; 1 callf r0, n=1, K=0 ; 2 test r0, -2 (to 1) ;
        // 3 callf r0, n=0, K=1 ; 4 ret r0
        let instrs = vec![
            Instr::abc(Op::LOADNULL, 1, 0, 0),
            Instr::abc(Op::CALLF, 0, 1, 0),
            Instr::asbx(Op::TEST, 0, -2),
            Instr::abc(Op::CALLF, 0, 0, 1),
            Instr::abc(Op::RET, 0, 0, 0),
        ];
        let fl = flow(&mk(instrs, vec![])).unwrap();
        // The start, the loop's start, and the pc after each `callf`:
        // what a `call` in its place gives.
        assert_eq!(fl.resumes, vec![0, 1, 2, 4]);
        // The frame is gone back to at pc 2 and pc 4, so each starts a
        // block; nothing else makes pc 2 one.
        assert_eq!(fl.leaders, vec![0, 1, 2, 3, 4]);
        // It goes on at the next pc and nowhere else.
        assert_eq!(fl.succs.get(&1), Some(&vec![2]));
        assert!(is_call(Op::CALLF) && is_call(Op::CALL) && !is_call(Op::TAILCALL));
        // A `callf` that ends the function has no instruction after it.
        let instrs = vec![
            Instr::abc(Op::LOADNULL, 0, 0, 0),
            Instr::abc(Op::CALLF, 0, 0, 0),
        ];
        assert_eq!(flow(&mk(instrs, vec![])).unwrap().resumes, vec![0]);
    }

    #[test]
    fn cellnew_marks_the_cell_register() {
        let instrs = vec![
            Instr::abc(Op::LOADNULL, 2, 0, 0),
            Instr::abc(Op::CELLNEW, 2, 0, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ];
        let f = mk(instrs, vec![]);
        let fl = flow(&f).unwrap();
        assert!(fl.cells.contains(&2));
        assert!(!fl.cells.contains(&0));
    }

    #[test]
    fn a_call_ends_the_cells_of_the_registers_above_it() {
        let ends = |celled: u8, call: Instr| {
            let cell = Instr::abc(Op::CELLNEW, celled, 0, 0);
            let f = mk(vec![cell, call, Instr::abc(Op::RET, 0, 0, 0)], vec![]);
            flow(&f).expect("it flows").ends_a_cell
        };
        for op in [Op::CALL, Op::CALLF] {
            let call = Instr::abc(op, 2, 1, 0);
            let found = [1, 2, 3].map(|r| ends(r, call));
            assert_eq!(found, [false, false, true], "{op:?}");
        }
        // The registers of a function in a map lie above all of these.
        assert!(!ends(3, Instr::abc(Op::CALLM, 2, 0, 0)));
    }

    #[test]
    fn a_shared_variable_is_read_and_written_by_a_mov() {
        let mov = |to, from| Instr::abc(Op::MOV, to, from, 0);
        let instrs = vec![
            mov(1, 2),
            Instr::abc(Op::CELLNEW, 1, 0, 0),
            mov(1, 2),
            mov(2, 1),
            mov(1, 3),
            Instr::abc(Op::CELLNEW, 3, 0, 0),
            mov(1, 3),
            Instr::abc(Op::ADD, 2, 1, 2),
            Instr::abc(Op::RET, 2, 0, 0),
        ];
        // Not in front of the first `cellnew`, and none between two that carry a cell.
        let shares = |instrs| flow(&mk(instrs, vec![])).expect("it flows").shares;
        assert_eq!(shares(instrs.clone()), BTreeSet::from([2, 3]));
        // A call at `R0` ends the cells above it.
        let call = [Instr::abc(Op::CALLF, 0, 0, 0)];
        let ends = [&instrs[..], &call].concat();
        assert_eq!(shares(ends), BTreeSet::new());
    }

    #[test]
    fn a_handler_turns_the_flag_on_and_lists_its_pcs() {
        // Minimal shape: the try's body is one `nop`, then try.leave; the
        // handler_pc and finally_pc are later ret instructions. The verifier
        // is not run here (this is a Flow test), so the handler table just
        // names pcs.
        let instrs = vec![
            Instr::abc(Op::TRY_ENTER, 0, 0, 0), // pc 0
            Instr::abc(Op::NOP, 0, 0, 0),       // pc 1
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0), // pc 2
            Instr::abc(Op::JMP, 0, 0, 0),       // pc 3 (over handler)
            Instr::abc(Op::NOP, 0, 0, 0),       // pc 4  (handler_pc)
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0), // pc 5
            Instr::abc(Op::NOP, 0, 0, 0),       // pc 6  (finally_pc)
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0), // pc 7
            Instr::abc(Op::RET, 0, 0, 0),       // pc 8
        ];
        let handlers = vec![HandlerEntry {
            pc_start: 1,
            pc_end: 3,
            handler_pc: 4,
            catch_reg: RESERVED_U32,
            finally_pc: 6,
        }];
        let f = mk(instrs, handlers);
        let fl = flow(&f).unwrap();
        assert!(fl.handlers);
        assert_eq!(fl.handler_entries.len(), 1);
        assert_eq!(fl.handler_entries[0].handler_pc, 4);
        assert_eq!(fl.handler_entries[0].finally_pc, 6);
        // try.leave at pc 2 goes on at pc 3 and can resume into finally_pc 6.
        let mut s2 = fl.succs.get(&2).unwrap().clone();
        s2.sort();
        assert_eq!(s2, vec![3, 6]);
        // The handler's handler_pc and finally_pc are leaders.
        assert!(fl.leaders.contains(&4));
        assert!(fl.leaders.contains(&6));
    }

    #[test]
    fn a_try_of_a_quiet_function_is_nobodys_to_run_and_begins_no_block() {
        let code = |finally_pc: u32| {
            let instrs = vec![
                Instr::abc(Op::TRY_ENTER, 0, 0, 0), // pc 0
                Instr::abc(Op::NOP, 0, 0, 0),
                Instr::abc(Op::TRY_LEAVE, 0, 0, 0), // pc 2
                Instr::abc(Op::NOP, 0, 0, 0),
                Instr::abc(Op::RET, 0, 0, 0),
                Instr::abc(Op::TRY_LEAVE, 0, 0, 0), // pc 5: the catch
                Instr::abc(Op::RET, 0, 0, 0),
            ];
            let handlers = vec![HandlerEntry {
                pc_start: 1,
                pc_end: 3,
                handler_pc: 5,
                catch_reg: RESERVED_U32,
                finally_pc,
            }];
            mk(instrs, handlers)
        };
        for (finally_pc, quiet) in [(RESERVED_U32, true), (5, false)] {
            let f = code(finally_pc);
            let fl = flow(&f).unwrap();
            assert_eq!((fl.handlers, fl.quiet.is_some()), (true, quiet));
            assert_eq!(fl.leaders.contains(&3), !quiet);
            assert_eq!(fl.goes_on_unseen(), !quiet);
            let (_, table) = decode_table(&f.instrs).unwrap();
            let nothing = table.iter().flatten().filter(|d| fl.is_nothing(d));
            let nothing: Vec<u32> = nothing.map(|d| d.pc).collect();
            assert_eq!(nothing, if quiet { vec![0, 2, 5] } else { vec![] });
        }
        // The way out of the body closes the `try`, and only an error comes into the
        // `finally`: at its end that's raised again, and nothing goes on from there.
        let mut f = code(5);
        f.instrs[2] = Instr::abc(Op::TRY_LEAVE, 1, 0, 0);
        let fl = flow(&f).unwrap();
        assert!(fl.quiet.is_some() && fl.has_a_finally() && !fl.goes_on_unseen());
        let (_, table) = decode_table(&f.instrs).unwrap();
        let of = |is: &dyn Fn(&DecodedInstr) -> bool| -> Vec<u32> {
            let all = table.iter().flatten().filter(|d| is(d));
            all.map(|d| d.pc).collect()
        };
        assert_eq!(of(&|d| fl.is_nothing(d)), [0, 2]);
        assert_eq!(of(&|d| fl.only_raises(d)), [5]);
        assert_eq!([&fl.succs[&2][..], &fl.succs[&5]], [&[3][..], &[]]);
        assert_eq!([3, 6].map(|pc| fl.leaders.contains(&pc)), [false, true]);
    }

    /// Machine code leaves out what the VM keeps no record of. If the VM waited for one of
    /// them all the same, an error would go past its `try`: so the two are asked about the
    /// same functions, and have to say the same.
    #[test]
    fn a_function_is_quiet_here_where_it_is_to_the_vm() {
        let source = "\
pull one(x) {\n  try {\n    snuff 1 / x\n  } ashtray e {\n    snuff e.message\n  }\n}\n\
pull two(x) {\n  try {\n    snuff 1 / x\n  } ashtray e {\n    x = 1\n  } finally {\n    exhale x\n  }\n}\n\
pull three(x) {\n  for i in 0..x {\n    try {\n      burn {\n        exhale i\n        break\n      }\n    } ashtray e {\n      exhale e.message\n    }\n  }\n}\n\
pull four(x) {\n  burn {\n    try {\n      exhale 1 / x\n    } ashtray e {\n      exhale e.message\n    }\n  }\n}\n\
pull five(x) {\n  stick f = pack(y) => 1 / y\n  while x > 0 {\n    x = x - 1\n    try {\n      try {\n        exhale f(x)\n      } ashtray e {\n        if x == 0 {\n          break\n        }\n      }\n    } ashtray e {\n      continue\n    }\n  }\n  snuff f\n}\n\
pull six(x) {\n  try {\n    snuff x\n  } finally {\n    exhale [x].map(pack(y) => y)\n  }\n}\n\
exhale one(1), two(1), three(1), four(1), five(1), six(1)\n";
        let program = cigscript::syntax::parse(source).expect("parses");
        let bytes = cigscript::lower::module_bytes(&program, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let vm = cigscript::vm::open(bytes).unwrap_or_else(|e| panic!("{}", e.message));
        let (mut all, mut said) = (vec![&module.main], Vec::new());
        while let Some(f) = all.pop() {
            all.extend(f.children.iter().rev());
            let own = flow(f).expect("flows").quiet.is_some();
            assert_eq!(vm.is_quiet(said.len()), Some(own), "{}", f.name);
            said.push(own);
        }
        // The top level has no `try` at all, nor have the functions in `five` and `six`. A
        // `finally` with a function in it isn't written out.
        let quiet = [false, true, true, false, true, true, false, false, false];
        assert_eq!(said, quiet);
        assert_eq!(vm.is_quiet(said.len()), None);
    }

    #[test]
    fn an_empty_function_fails_to_flow() {
        let f = mk(vec![], vec![]);
        assert!(flow(&f).is_err());
    }
}
