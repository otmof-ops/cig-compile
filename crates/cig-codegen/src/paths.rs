// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which instructions reach one value inside a list or a map, and how the
//! way to it is named.
//!
//! `rows[i].x` is two instructions: one gives the row to a register, the
//! next reads the row's field and nobody reads the row again. Run one by
//! one, the runtime counts a share of the row for the register, frees what
//! the register held, and counts the share down when the register is written
//! next, all for a value nobody keeps. An [`Access`] is such a run of
//! instructions taken as one: machine code looks at each list and map on
//! the way where it lies ([`crate::body`], "A value inside a value"), and
//! no register takes any of them.
//!
//! What is on the way is named by a [`Path`]: the register that holds the
//! outermost list or map, and a [`Step`] for each value inside another. Two
//! accesses with one path look at one list or map, so what machine code
//! knows of it after the first holds for the second, for as long as nothing
//! the path names is written. An index that was computed just before is
//! named by what it was computed from, down to the variables
//! ([`Index::Made`]): `grid[(y + 1) % h]` is the same row in every turn of a
//! loop over `x`, whatever registers the sum and the remainder are put in.
//!
//! **What an access does not write, it still counts as written.** The
//! registers of what lies on the way, and of an index computed there, keep
//! what they held. Where a name has to stop at one of them, it names a value
//! of the script that changed all the same: so an access starts with
//! forgetting every path that names one ([`Access::unwritten`]).
//!
//! **A row that is read more than once stays where it lies too.** In
//! `rows[i].x += v` one register has the row for a read and a store, and in
//! `r = rows[i]` for as many as there are. A [`Loan`] says so: from the
//! instruction that reads the row to the last one that reads the register,
//! machine code knows the row by its path, and leaves the register as it
//! was. What cannot do with that (the runtime, the interpreter, an
//! instruction that wants the row itself) has it put in the register first.
//! Where that is sure to come, a builtin's call in between, nothing is lent:
//! it would be handed over in every turn.
//!
//! This is bytecode alone: which instructions are machine code and what is
//! held in machine registers is the caller's to say.

use std::collections::{BTreeMap, BTreeSet};

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{Constant, Function};
use cigscript::cig_bytecode::opcode::Op;

use crate::flow::Flow;
use crate::live::Live;
use crate::plan::past_nops;
use crate::splice::Captured;
use crate::types;

/// How many instructions an access may have, and how far back an index is
/// looked for. Both are far over what a statement of a script lowers to.
const MOST: usize = 16;

/// What holds the outermost list or map of a way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Root {
    /// A register.
    Reg(u32),
    /// A captured variable.
    Captured(Captured),
}

/// How an index is named: by what it cannot change without.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Index {
    /// An int the script says.
    Int(i64),
    /// What the register holds.
    Reg(u32),
    /// What the captured variable holds.
    Captured(Captured),
    /// What this opcode (`add`, `sub`, `mul` or `mod`) gives of two ints.
    Made(u8, Box<Index>, Box<Index>),
}

impl Index {
    fn names(&self, r: u32) -> bool {
        match self {
            Index::Int(_) => false,
            Index::Captured(x) => x.closure == Some(r),
            Index::Reg(x) => *x == r,
            Index::Made(_, x, y) => x.names(r) || y.names(r),
        }
    }

    fn names_captured(&self, one: Captured) -> bool {
        match self {
            Index::Int(_) | Index::Reg(_) => false,
            Index::Captured(x) => x.same == one.same,
            Index::Made(_, x, y) => x.names_captured(one) || y.names_captured(one),
        }
    }
}

/// One step from a list or a map to a value in it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    /// A field, by the constant that is its name.
    Field(u32),
    /// An element.
    Element(Index),
}

/// The way to a list or a map inside another.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Path {
    /// What holds the outermost one.
    pub root: Root,
    /// The steps from there: one at least from a register, whose own list
    /// or map is no matter of a path.
    pub steps: Vec<Step>,
}

impl Path {
    /// Whether writing register `r` ends what is known of what lies here:
    /// it holds the outermost list or map, or the closure that captured that,
    /// or an index was read from it.
    pub fn names(&self, r: u32) -> bool {
        let root = match self.root {
            Root::Reg(x) => x == r,
            Root::Captured(x) => x.closure == Some(r),
        };
        root || self.any_index(|index| index.names(r))
    }

    /// The same for writing the captured variable `one`.
    pub fn names_captured(&self, one: Captured) -> bool {
        let root = matches!(self.root, Root::Captured(x) if x.same == one.same);
        root || self.any_index(|index| index.names_captured(one))
    }

    fn any_index(&self, is: impl Fn(&Index) -> bool) -> bool {
        self.steps.iter().any(|step| match step {
            Step::Element(index) => is(index),
            Step::Field(_) => false,
        })
    }
}

/// Instructions that reach one value inside a list or a map, in the order
/// they run.
#[derive(Clone, Debug)]
pub(crate) struct Access {
    /// The `getup` it starts with, where a captured variable holds the
    /// outermost list or map: no register takes that either.
    pub from: Option<DecodedInstr>,
    /// The reads and, last, the read or the store of the value: each but
    /// the first looks into what the one before it gave. One alone is an
    /// access where a captured variable holds what it looks into, and where
    /// what it reads is lent ([`Loan`]).
    pub steps: Vec<DecodedInstr>,
    /// The instructions between them that compute an index on the way.
    pub between: Vec<DecodedInstr>,
    /// What the last one looks into.
    pub path: Path,
}

impl Access {
    /// The pc of its first instruction.
    pub fn start(&self) -> u32 {
        self.from.as_ref().unwrap_or(&self.steps[0]).pc
    }

    /// The instruction that reads or stores the value.
    pub fn last(&self) -> &DecodedInstr {
        &self.steps[self.steps.len() - 1]
    }

    /// The way to what step `n` looks into: for a step after the first, and
    /// for the first where a captured variable holds that.
    pub fn into(&self, n: usize) -> Path {
        Path {
            root: self.path.root,
            steps: self.path.steps[..n].to_vec(),
        }
    }

    /// The registers its instructions write that it leaves as they were:
    /// every one's but the last's.
    pub fn unwritten(&self) -> impl Iterator<Item = u32> + '_ {
        let on_the_way = &self.steps[..self.steps.len() - 1];
        let all = self.from.iter().chain(on_the_way).chain(&self.between);
        all.map(|d| d.a)
    }

    /// Every instruction that reads something, in the order they run: all but
    /// the one it may start [`from`](Self::from).
    pub fn in_order(&self) -> Vec<DecodedInstr> {
        let mut all = self.steps.clone();
        all.extend(self.between.iter().copied());
        all.sort_by_key(|d| d.pc);
        all
    }
}

/// The register an instruction that reads or stores a value inside a list
/// or a map finds that in; none for any other instruction.
pub(crate) fn object(d: &DecodedInstr) -> Option<u32> {
    match d.op {
        Op::GETFIELD | Op::GETINDEX => Some(d.b_u),
        Op::SETFIELD | Op::SETINDEX => Some(d.a),
        _ => None,
    }
}

/// The register of its index, where it has one.
pub(crate) fn index(d: &DecodedInstr) -> Option<u32> {
    match d.op {
        Op::GETINDEX => Some(d.c),
        Op::SETINDEX => Some(d.b_u),
        _ => None,
    }
}

/// The register of the value it stores, where it stores one.
pub(crate) fn stored(d: &DecodedInstr) -> Option<u32> {
    match d.op {
        Op::SETFIELD | Op::SETINDEX => Some(d.c),
        _ => None,
    }
}

fn is_read(d: &DecodedInstr) -> bool {
    matches!(d.op, Op::GETFIELD | Op::GETINDEX)
}

/// A list or a map that an instruction reads out of another, and that
/// machine code need not put in the instruction's register for as long as
/// what reads the register looks into it.
#[derive(Clone, Debug)]
pub(crate) struct Loan {
    /// The register.
    pub reg: u32,
    /// The way to it: an access whose last step but one gives it, and whose
    /// last is the first instruction that looks into it.
    pub access: Access,
    /// The pcs before which the register has it: from the instruction after
    /// the read to the last one that reads the register, on every way. The
    /// interpreter may arrive at any of them with the register written.
    pub within: BTreeSet<u32>,
}

impl Loan {
    /// The instruction that reads it out of the other.
    pub fn given_by(&self) -> &DecodedInstr {
        &self.access.steps[self.access.steps.len() - 2]
    }
}

/// What a function's instructions reach inside its lists and maps.
#[derive(Debug, Default)]
pub(crate) struct Paths {
    /// The accesses, by their first instruction, each as long as it can be.
    /// One that starts at another's second step is an access too: it is
    /// what is left when the first step has to be run by itself.
    pub accesses: Vec<Access>,
    /// What is lent, by the instruction that reads it.
    pub loans: Vec<Loan>,
}

/// What the finder has to be told of a function's instructions.
pub(crate) struct Asked<'a> {
    /// Which are machine code, by pc: all of an access are.
    pub native: &'a dyn Fn(u32) -> bool,
    /// Which run without the runtime reading the frame, but for when a test
    /// of theirs fails: nothing is lent across any other.
    pub alone: &'a dyn Fn(u32) -> bool,
    /// Whether a register is held in the same way before two instructions,
    /// which every register an access does not write has to be: going from
    /// its first instruction to past its last is one step for them.
    pub alike: &'a dyn Fn(u32, u32, u32) -> bool,
}

/// The accesses and loans of a function.
pub(crate) fn paths(
    f: &Function,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    live: &Live,
    asked: &Asked,
) -> Paths {
    let native = asked.native;
    let mut accesses: Vec<Access> = code
        .iter()
        .flatten()
        .filter(|d| (is_read(d) || d.op == Op::GETUP) && native(d.pc))
        .filter_map(|d| from(f, flow, code, live, native, asked.alike, d))
        .collect();
    // A function with a handler has every register read everywhere: nothing
    // in it stays out of its register.
    if flow.handlers {
        return Paths {
            accesses,
            loans: Vec::new(),
        };
    }
    let mut came_from: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (pc, tos) in &flow.succs {
        for to in tos {
            came_from.entry(*to).or_default().push(*pc);
        }
    }
    let mut loans: Vec<Loan> = Vec::new();
    for d in code.iter().flatten() {
        if !is_read(d) || !native(d.pc) {
            continue;
        }
        // What an access reads on its way is in no register to begin with.
        // The value one ends with is reached by the whole of it.
        let on_a_way = |a: &Access| a.steps[..a.steps.len() - 1].iter().any(|s| s.pc == d.pc);
        if accesses.iter().any(on_a_way) {
            continue;
        }
        let ends_here = accesses.iter().find(|a| a.last().pc == d.pc);
        let single = Access {
            from: None,
            steps: vec![*d],
            between: Vec::new(),
            path: Path {
                root: Root::Reg(d.b_u),
                steps: Vec::new(),
            },
        };
        let to = ends_here.unwrap_or(&single);
        // Not out of a list or a map that is lent itself: that is in its
        // register only for as long as something reads it.
        let lent =
            |l: &Loan| Root::Reg(l.reg) == to.path.root && l.within.contains(&to.steps[0].pc);
        if loans.iter().any(lent) {
            continue;
        }
        let Some(loan) = loan(f, flow, code, live, asked, &came_from, to) else {
            continue;
        };
        if ends_here.is_none() {
            accesses.push(single);
        }
        loans.push(loan);
    }
    Paths { accesses, loans }
}

/// What the last step of `to` reads, as a loan: where the register it goes
/// to is looked into, by one kind of instruction, and has nothing else in it
/// before any that reads it, and where nothing on the way to the last of
/// them has the runtime read the frame.
fn loan(
    f: &Function,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    live: &Live,
    asked: &Asked,
    came_from: &BTreeMap<u32, Vec<u32>>,
    to: &Access,
) -> Option<Loan> {
    let by = to.last();
    let reg = by.a;
    let at = |pc: u32| code.get(pc as usize).and_then(Option::as_ref);
    let writes = |d: &DecodedInstr| {
        let w = types::writes(d);
        w.above.is_some_and(|above| reg >= above) || w.regs.iter().any(|(r, _)| *r == reg)
    };
    let mut within = BTreeSet::new();
    let mut work: Vec<u32> = flow.succs.get(&by.pc)?.clone();
    while let Some(pc) = work.pop() {
        if !live.before(pc, reg) || !within.insert(pc) {
            continue;
        }
        if pc == by.pc || !(asked.alone)(pc) {
            return None;
        }
        if !writes(at(pc)?) {
            work.extend(flow.succs.get(&pc).into_iter().flatten());
        }
    }
    let given =
        |pc: &u32| *pc == by.pc || (within.contains(pc) && at(*pc).is_some_and(|d| !writes(d)));
    let one_way_in = |pc: &u32| came_from.get(pc).is_some_and(|from| from.iter().all(given));
    if !within.iter().all(one_way_in) {
        return None;
    }
    let looks = |d: &&DecodedInstr| {
        let others = [index(d), stored(d)];
        object(d) == Some(reg) && (asked.native)(d.pc) && !others.contains(&Some(reg))
    };
    let mut looking = within.iter().filter_map(|pc| at(*pc)).filter(looks);
    let first = looking.next()?;
    let a_field = |d: &DecodedInstr| index(d).is_none();
    if looking.any(|d| a_field(d) != a_field(first)) {
        return None;
    }
    let mut access = to.clone();
    access.path.steps.push(match index(by) {
        Some(r) => Step::Element(
            Line {
                f,
                flow,
                code,
                end: by.pc,
            }
            .name(r),
        ),
        None => Step::Field(by.c),
    });
    // The register is its own index (`r = rows[r]`): what names it is gone.
    if access.path.names(reg) {
        return None;
    }
    // Nor one whose way loses a register while something still reads the row:
    // it would have to be handed over there.
    let loses = |pc: &u32| {
        let lost = at(*pc).is_some_and(|d| {
            let written = types::writes(d).regs;
            written.iter().any(|(r, _)| access.path.names(*r))
                || (d.op == Op::SETUP && access.path.names_captured(flow.captured(d.a)))
        });
        let mut next = flow.succs.get(pc).into_iter().flatten();
        lost && next.any(|pc| within.contains(pc))
    };
    if within.iter().any(loses) {
        return None;
    }
    access.steps.push(*first);
    Some(Loan {
        reg,
        access,
        within,
    })
}

/// The access that starts with `first`.
fn from(
    f: &Function,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    live: &Live,
    native: &dyn Fn(u32) -> bool,
    alike: &dyn Fn(u32, u32, u32) -> bool,
    first: &DecodedInstr,
) -> Option<Access> {
    // From a captured variable the first step is the one after.
    let (given, root, mut steps) = match first.op {
        Op::GETUP => {
            let root = Root::Captured(flow.captured(first.b_u));
            (Some(*first), root, Vec::new())
        }
        _ => (None, Root::Reg(object(first)?), vec![*first]),
    };
    let after = |d: &DecodedInstr| past_nops(code, d).unwrap_or(d.pc + d.width);
    let mut between: Vec<DecodedInstr> = Vec::new();
    // How long the longest whole access found so far is: its steps and
    // what is between them.
    let mut whole: Option<(usize, usize)> = None;
    // The registers of what is on the way: each is read by the next step
    // alone.
    let mut on_the_way = BTreeSet::from([first.a]);
    let mut pc = after(first);
    for _ in 0..MOST {
        let Some(Some(d)) = code.get(pc as usize) else {
            break;
        };
        if !native(pc) || flow.leaders.binary_search(&pc).is_ok() {
            break;
        }
        let from = steps.last().unwrap_or(first).a;
        let mut others = types::reads(d, f);
        if object(d) == Some(from) {
            // The next step. What it looks into is read by nothing else, and
            // by nothing after.
            others = [index(d), stored(d)].into_iter().flatten().collect();
            let kept = live.before(d.pc + d.width, from) && !(is_read(d) && d.a == from);
            let made = |r: &u32| between.iter().any(|b| b.a == *r);
            if kept
                || others.iter().any(|r| on_the_way.contains(r))
                || stored(d).is_some_and(|r| made(&r))
            {
                break;
            }
            steps.push(*d);
            whole = Some((steps.len(), between.len()));
            if !is_read(d) {
                break;
            }
            on_the_way.insert(d.a);
        } else {
            // An index computed on the way, of numbers and of plain reads.
            let made = |r: u32| between.iter().any(|b| b.a == r);
            let plain = match d.op {
                Op::LOADINT | Op::MOV | Op::GETUP => true,
                Op::LOADK => matches!(f.constants.get(d.b_u as usize), Some(Constant::Int(_))),
                Op::ADD | Op::SUB | Op::MUL | Op::MOD => true,
                Op::ADDK | Op::SUBK | Op::MULK | Op::MODK => {
                    matches!(f.constants.get(d.c as usize), Some(Constant::Int(_)))
                }
                Op::GETFIELD | Op::GETINDEX => !made(d.b_u),
                _ => false,
            };
            let reads_the_way = others.iter().any(|r| on_the_way.contains(r));
            let writes_the_root = root == Root::Reg(d.a);
            if !plain || reads_the_way || on_the_way.contains(&d.a) || writes_the_root {
                break;
            }
            between.push(*d);
        }
        pc = after(d);
    }
    let (n, m) = whole?;
    steps.truncate(n);
    between.truncate(m);
    let last = steps[n - 1];
    let next = last.pc + last.width;
    // An index computed on the way goes to no register, so nothing after the
    // access may read one. (Nothing reads what a step looked into: that was
    // asked at the step.) What the last instruction writes, it writes.
    let written = is_read(&last).then_some(last.a);
    let read_after = |r: u32| Some(r) != written && live.before(next, r);
    if between.iter().any(|d| read_after(d.a)) {
        return None;
    }
    let mut rest = (0..flow.reg_count).filter(|r| read_after(*r));
    if !rest.all(|r| alike(first.pc, last.pc, r)) {
        return None;
    }
    let path = Path {
        root,
        steps: steps[..n - 1]
            .iter()
            .map(|d| match index(d) {
                Some(r) => Step::Element(
                    Line {
                        f,
                        flow,
                        code,
                        end: d.pc,
                    }
                    .name(r),
                ),
                None => Step::Field(d.c),
            })
            .collect(),
    };
    Some(Access {
        from: given,
        steps,
        between,
        path,
    })
}

/// Whether an instruction of this kind writes no captured variable and calls
/// nothing that might.
fn stays_put(op: Op) -> bool {
    matches!(
        op,
        Op::NOP
            | Op::STEPS
            | Op::MOV
            | Op::LOADK
            | Op::LOADNULL
            | Op::LOADBOOL
            | Op::LOADINT
            | Op::ADD
            | Op::SUB
            | Op::MUL
            | Op::DIV
            | Op::MOD
            | Op::ADDK
            | Op::SUBK
            | Op::MULK
            | Op::DIVK
            | Op::MODK
            | Op::NEG
            | Op::GETFIELD
            | Op::SETFIELD
            | Op::GETINDEX
            | Op::SETINDEX
            | Op::GETUP
    )
}

/// The straight line of instructions that ends before the one at `end`, which
/// reads an index.
struct Line<'a> {
    f: &'a Function,
    flow: &'a Flow,
    code: &'a [Option<DecodedInstr>],
    end: u32,
}

impl Line<'_> {
    /// How the index the last instruction reads from `r` is named.
    fn name(&self, r: u32) -> Index {
        self.value(r, self.end, MOST).unwrap_or(Index::Reg(r))
    }

    /// How what `r` holds before the instruction at `at` is named, by what
    /// still holds it before the last one. `None` when nothing does.
    fn value(&self, r: u32, at: u32, depth: usize) -> Option<Index> {
        let made = self.written_by(r, at).filter(|_| depth > 0);
        made.and_then(|d| self.made(&d, depth - 1))
            .or_else(|| self.kept(r, at).then_some(Index::Reg(r)))
    }

    /// What the instruction `d` puts in its register, by what it reads.
    fn made(&self, d: &DecodedInstr, depth: usize) -> Option<Index> {
        let konst = |i: u32| match self.f.constants.get(i as usize) {
            Some(Constant::Int(n)) => Some(Index::Int(*n)),
            _ => None,
        };
        let value = |r: u32| self.value(r, d.pc, depth);
        let (op, y) = match d.op {
            Op::LOADINT => return Some(Index::Int(i64::from(d.b_s))),
            Op::LOADK => return konst(d.b_u),
            Op::GETUP => return self.captured(d),
            Op::MOV => return value(d.b_u),
            Op::ADD | Op::SUB | Op::MUL | Op::MOD => (d.op, value(d.c)?),
            Op::ADDK => (Op::ADD, konst(d.c)?),
            Op::SUBK => (Op::SUB, konst(d.c)?),
            Op::MULK => (Op::MUL, konst(d.c)?),
            Op::MODK => (Op::MOD, konst(d.c)?),
            _ => return None,
        };
        let x = value(d.b_u)?;
        Some(Index::Made(op as u8, Box::new(x), Box::new(y)))
    }

    /// What the `getup` `d` gave, by the variable's name, where nothing up to
    /// the last instruction can have written the variable: a `setup`, or a
    /// function of the script's that some instruction calls.
    fn captured(&self, d: &DecodedInstr) -> Option<Index> {
        let mut pc = self.end;
        while pc > d.pc {
            let before = self.before(pc)?;
            if before.pc != d.pc && !stays_put(before.op) {
                return None;
            }
            pc = before.pc;
        }
        Some(Index::Captured(self.flow.captured(d.b_u)))
    }

    /// The instruction before the one at `at` in the line, if any.
    fn before(&self, at: u32) -> Option<&DecodedInstr> {
        if self.flow.leaders.binary_search(&at).is_ok() {
            return None;
        }
        let here = (0..at).rev().take(2);
        here.filter_map(|pc| self.code.get(pc as usize))
            .find_map(Option::as_ref)
    }

    /// The instruction of the line that last wrote `r` before the one at
    /// `at`.
    fn written_by(&self, r: u32, at: u32) -> Option<DecodedInstr> {
        let mut at = at;
        for _ in 0..MOST {
            let d = self.before(at)?;
            let w = types::writes(d);
            if w.above.is_some() {
                return None;
            }
            if w.regs.iter().any(|(x, _)| *x == r) {
                return Some(*d);
            }
            at = d.pc;
        }
        None
    }

    /// Whether nothing writes `r` from the instruction at `at` to the last.
    fn kept(&self, r: u32, at: u32) -> bool {
        let mut pc = self.end;
        while pc > at {
            let Some(d) = self.before(pc) else {
                return false;
            };
            let w = types::writes(d);
            if w.above.is_some() || w.regs.iter().any(|(x, _)| *x == r) {
                return false;
            }
            pc = d.pc;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    //! Which instructions are one access, and what its path is. `R0` holds
    //! the outermost list or map in each; `R1` and `R2` are numbers, and what
    //! comes after the instructions reads those three alone.

    use super::*;
    use crate::flow::flow;
    use crate::live::live;
    use cigscript::cig_bytecode::instr::{decode_table, Instr};
    use cigscript::cig_bytecode::module::{FuncKind, HandlerEntry, SpanBase, RESERVED_U32};

    fn abc(op: Op, a: u8, b: u8, c: u8) -> Instr {
        Instr::abc(op, a, b, c)
    }

    fn nop() -> Instr {
        abc(Op::NOP, 0, 0, 0)
    }

    /// `code`, then a store into the list in `R0` of `R2` by `R1`, which
    /// reads all three, and a return.
    fn function(code: Vec<Instr>, constants: Vec<Constant>) -> Function {
        let mut instrs = code;
        instrs.extend([
            abc(Op::SETINDEX, 0, 1, 2),
            nop(),
            nop(),
            abc(Op::RET, 1, 0, 0),
        ]);
        Function {
            name: String::new(),
            kind: FuncKind::Pull,
            reg_count: 8,
            arity: 3,
            requires_burn: false,
            upvalues: Vec::new(),
            constants,
            children: Vec::new(),
            callees: Vec::new(),
            lists: Vec::new(),
            regions: Vec::new(),
            handlers: Vec::new(),
            instrs,
            span_base: SpanBase::default(),
            lines: Vec::new(),
            region_rows: Vec::new(),
        }
    }

    /// The accesses of `code`, each as the pcs of its steps, the pcs between
    /// them and its path, where every instruction is machine code.
    fn found(code: Vec<Instr>, constants: Vec<Constant>) -> Vec<(Vec<u32>, Vec<u32>, Path)> {
        found_where(code, constants, &|_| true, &|_, _, _| true)
    }

    fn paths_of(
        f: &Function,
        native: &dyn Fn(u32) -> bool,
        alike: &dyn Fn(u32, u32, u32) -> bool,
    ) -> Paths {
        let flow = flow(f).expect("flows");
        let (_, table) = decode_table(&f.instrs).expect("decodes");
        let live = live(f, &flow);
        let asked = Asked {
            native,
            alone: native,
            alike,
        };
        paths(f, &flow, &table, &live, &asked)
    }

    fn accesses_of(
        code: Vec<Instr>,
        constants: Vec<Constant>,
        native: &dyn Fn(u32) -> bool,
        alike: &dyn Fn(u32, u32, u32) -> bool,
    ) -> Vec<Access> {
        paths_of(&function(code, constants), native, alike).accesses
    }

    /// The loans of `code`: the pc that reads each, its register, the pcs it
    /// is known at and the way to it.
    fn lent(code: Vec<Instr>) -> Vec<(u32, u32, Vec<u32>, Path)> {
        lent_in(&function(code, vec![]), &|_| true)
    }

    fn lent_in(f: &Function, native: &dyn Fn(u32) -> bool) -> Vec<(u32, u32, Vec<u32>, Path)> {
        let loans = paths_of(f, native, &|_, _, _| true).loans;
        let said = |l: Loan| {
            let within = l.within.iter().copied().collect();
            (l.given_by().pc, l.reg, within, l.access.path)
        };
        loans.into_iter().map(said).collect()
    }

    fn found_where(
        code: Vec<Instr>,
        constants: Vec<Constant>,
        native: &dyn Fn(u32) -> bool,
        alike: &dyn Fn(u32, u32, u32) -> bool,
    ) -> Vec<(Vec<u32>, Vec<u32>, Path)> {
        accesses_of(code, constants, native, alike)
            .into_iter()
            .filter(|a| a.steps.len() > 1)
            .map(|a| {
                let pcs = |of: &[DecodedInstr]| of.iter().map(|d| d.pc).collect();
                (pcs(&a.steps), pcs(&a.between), a.path)
            })
            .collect()
    }

    fn path(root: u32, steps: Vec<Step>) -> Path {
        Path {
            root: Root::Reg(root),
            steps,
        }
    }

    fn made(op: Op, x: Index, y: Index) -> Index {
        Index::Made(op as u8, Box::new(x), Box::new(y))
    }

    /// `R2 = R0[R1].x`.
    fn row_x() -> Vec<Instr> {
        vec![
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::GETFIELD, 2, 4, 0),
        ]
    }

    #[test]
    fn a_field_of_a_row_is_one_access_and_so_is_a_store_there() {
        let row = path(0, vec![Step::Element(Index::Reg(1))]);
        assert_eq!(found(row_x(), vec![]), [(vec![0, 2], vec![], row.clone())]);
        let mut store = row_x();
        store[2] = abc(Op::SETFIELD, 4, 0, 2);
        assert_eq!(found(store, vec![]), [(vec![0, 2], vec![], row.clone())]);
        assert!(row.names(0) && row.names(1) && !row.names(2) && !row.names(4));
    }

    #[test]
    fn what_reads_the_row_too_keeps_it_in_its_register() {
        // `r.x` and then `r.y`; the row stored somewhere; the row as the
        // index of itself.
        for after in [
            abc(Op::GETFIELD, 5, 4, 1),
            abc(Op::MOV, 1, 4, 0),
            abc(Op::EQ, 1, 4, 2),
        ] {
            let mut code = row_x();
            code.push(after);
            assert_eq!(found(code, vec![]), [], "{after:?}");
        }
        let code = vec![
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::GETINDEX, 2, 4, 4),
            nop(),
        ];
        assert_eq!(found(code, vec![]), []);
        // A step that writes the row's own register over is the last to
        // read it.
        let mut code = row_x();
        code[2] = abc(Op::GETFIELD, 4, 4, 0);
        code.push(abc(Op::MOV, 2, 4, 0));
        assert_eq!(found(code, vec![])[0].0, [0, 2]);
        // `r = m.rows[k]; r.x; r.y`: the row is its register's, and the way
        // to it is an access all the same.
        let code = vec![
            abc(Op::GETFIELD, 4, 0, 0),
            abc(Op::GETINDEX, 5, 4, 1),
            nop(),
            abc(Op::GETFIELD, 2, 5, 1),
            abc(Op::GETFIELD, 1, 5, 2),
        ];
        let rows = path(0, vec![Step::Field(0)]);
        assert_eq!(found(code, vec![]), [(vec![0, 1], vec![], rows)]);
    }

    #[test]
    fn what_is_computed_on_the_way_reads_and_writes_nothing_that_is_on_it() {
        // The list is in `R3`, which nobody reads later.
        for (why, computed, index) in [
            ("reads the row", abc(Op::GETINDEX, 5, 6, 4), 5),
            ("writes the row's", Instr::asbx(Op::LOADINT, 4, 1), 1),
            ("writes the list's", abc(Op::ADDK, 3, 1, 0), 3),
        ] {
            let code = vec![
                abc(Op::GETINDEX, 4, 3, 1),
                nop(),
                computed,
                nop(),
                abc(Op::GETINDEX, 2, 4, index),
                nop(),
            ];
            // A `nop` ends an access unless it is an index's own.
            let code: Vec<Instr> = match computed.op() == Some(Op::GETINDEX) {
                true => code,
                false => [&code[..3], &code[4..]].concat(),
            };
            assert_eq!(found(code, vec![Constant::Int(1)]), [], "{why}");
        }
    }

    #[test]
    fn an_access_leaves_every_register_but_its_lasts_unwritten() {
        // `grid[k][(k + 1) % 3]`: the row's, and the index's two.
        let code = vec![
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::ADDK, 5, 1, 0),
            abc(Op::MODK, 6, 5, 1),
            abc(Op::GETINDEX, 2, 4, 6),
            nop(),
        ];
        let constants = vec![Constant::Int(1), Constant::Int(3)];
        let all = accesses_of(code, constants, &|_| true, &|_, _, _| true);
        assert_eq!(all[0].unwritten().collect::<Vec<_>>(), [4, 5, 6]);
    }

    #[test]
    fn an_access_is_as_long_as_its_steps_go_and_each_later_step_starts_one() {
        // `m.rows[k].l[0]`.
        let code = vec![
            abc(Op::GETFIELD, 4, 0, 0),
            abc(Op::GETINDEX, 4, 4, 1),
            nop(),
            abc(Op::GETFIELD, 5, 4, 1),
            Instr::asbx(Op::LOADINT, 6, 0),
            abc(Op::GETINDEX, 2, 5, 6),
            nop(),
        ];
        let of =
            |i: usize| [Step::Field(0), Step::Element(Index::Reg(1)), Step::Field(1)][i..].to_vec();
        assert_eq!(
            found(code, vec![]),
            [
                (vec![0, 1, 3, 5], vec![4], path(0, of(0))),
                (vec![1, 3, 5], vec![4], path(4, of(1))),
                (vec![3, 5], vec![4], path(4, of(2))),
            ]
        );
    }

    #[test]
    fn an_index_is_named_by_the_variables_it_comes_from() {
        // `rows[(k + 1) % 3].x`, with the sum and the remainder in one
        // register, and the constants in the pool or loaded.
        let constants = vec![Constant::Int(1), Constant::Int(3)];
        let sum = made(
            Op::MOD,
            made(Op::ADD, Index::Reg(1), Index::Int(1)),
            Index::Int(3),
        );
        let read = [
            abc(Op::GETINDEX, 4, 0, 5),
            nop(),
            abc(Op::GETFIELD, 2, 4, 0),
        ];
        for first in [
            vec![abc(Op::ADDK, 5, 1, 0), abc(Op::MODK, 5, 5, 1)],
            vec![
                Instr::asbx(Op::LOADINT, 6, 1),
                abc(Op::ADD, 6, 1, 6),
                Instr::abx(Op::LOADK, 7, 1),
                abc(Op::MOD, 5, 6, 7),
            ],
        ] {
            let mut code = first;
            code.extend(read);
            let all = found(code, constants.clone());
            assert_eq!(all[0].2, path(0, vec![Step::Element(sum.clone())]));
        }
        assert!(sum.names(1) && !sum.names(5) && !sum.names(6));
        // Each computation is named by what it is and by both its sides.
        let of = |op, y| made(op, Index::Reg(1), y);
        for (by, name) in [
            (abc(Op::ADD, 5, 1, 2), of(Op::ADD, Index::Reg(2))),
            (abc(Op::SUB, 5, 1, 2), of(Op::SUB, Index::Reg(2))),
            (abc(Op::MUL, 5, 1, 2), of(Op::MUL, Index::Reg(2))),
            (abc(Op::MOD, 5, 1, 2), of(Op::MOD, Index::Reg(2))),
            (abc(Op::ADDK, 5, 1, 1), of(Op::ADD, Index::Int(3))),
            (abc(Op::SUBK, 5, 1, 1), of(Op::SUB, Index::Int(3))),
            (abc(Op::MULK, 5, 1, 1), of(Op::MUL, Index::Int(3))),
            (abc(Op::MODK, 5, 1, 1), of(Op::MOD, Index::Int(3))),
        ] {
            let mut code = vec![by];
            code.extend(read);
            assert!(name.names(1), "{by:?}");
            assert_eq!(name.names(2), name == of(by.op().unwrap(), Index::Reg(2)));
            let row = path(0, vec![Step::Element(name)]);
            assert_eq!(found(code, constants.clone())[0].2, row, "{by:?}");
        }
        // Where another way comes in between, what computed the index on
        // this one says nothing of it.
        let mut code = vec![Instr::asbx(Op::TEST, 1, 1), abc(Op::ADDK, 5, 1, 0)];
        code.extend(read);
        let named = found(code, constants.clone())[0].2.clone();
        assert_eq!(named, path(0, vec![Step::Element(Index::Reg(5))]));
        // What it comes from is written again before the read: it is the
        // register's, whose value nothing has changed.
        let mut code = vec![abc(Op::ADDK, 5, 1, 0), Instr::asbx(Op::LOADINT, 1, 9)];
        code.extend(read);
        let named = found(code, constants.clone())[0].2.clone();
        assert_eq!(named, path(0, vec![Step::Element(Index::Reg(5))]));
        // `k = k + 1; rows[k].x`: the sum is of what `k` was.
        let mut code = vec![abc(Op::ADDK, 5, 5, 0)];
        code.extend(read);
        let named = found(code, constants.clone())[0].2.clone();
        assert_eq!(named, path(0, vec![Step::Element(Index::Reg(5))]));
        // A copy is what it was copied from, and a computation machine code
        // has no index of is the register's.
        let mut code = vec![abc(Op::MOV, 5, 1, 0)];
        code.extend(read);
        let named = found(code, vec![])[0].2.clone();
        assert_eq!(named, path(0, vec![Step::Element(Index::Reg(1))]));
        let mut code = vec![abc(Op::DIV, 5, 1, 2)];
        code.extend(read);
        let named = found(code, vec![])[0].2.clone();
        assert_eq!(named, path(0, vec![Step::Element(Index::Reg(5))]));
    }

    #[test]
    fn an_index_computed_between_two_steps_is_part_of_the_access() {
        // `grid[k][(k + 1) % 3]`.
        let code = vec![
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::ADDK, 5, 1, 0),
            abc(Op::MODK, 6, 5, 1),
            abc(Op::GETINDEX, 2, 4, 6),
            nop(),
        ];
        let constants = vec![Constant::Int(1), Constant::Int(3)];
        let row = path(0, vec![Step::Element(Index::Reg(1))]);
        assert_eq!(
            found(code.clone(), constants.clone()),
            [(vec![0, 4], vec![2, 3], row)]
        );
        // Not one whose register is read again, one a script's function
        // computes, or one by something else than numbers.
        let mut again = code.clone();
        again.push(abc(Op::MOV, 1, 6, 0));
        assert_eq!(found(again, constants.clone()), []);
        for other in [
            abc(Op::DIV, 5, 1, 2),
            abc(Op::CALL, 5, 0, 0),
            abc(Op::ADDK, 5, 1, 2),
        ] {
            let mut code = code.clone();
            code[2] = other;
            let mut constants = constants.clone();
            constants.push(Constant::Str("a".to_string()));
            assert_eq!(found(code, constants), [], "{other:?}");
        }
        // Nor one that writes the outermost list's register.
        let mut code = code;
        code[2] = abc(Op::ADDK, 0, 1, 0);
        code[3] = abc(Op::MODK, 6, 0, 1);
        assert_eq!(found(code, constants), []);
    }

    #[test]
    fn an_access_is_machine_code_throughout_and_is_entered_at_its_start_alone() {
        assert_eq!(
            found_where(row_x(), vec![], &|pc| pc != 2, &|_, _, _| true),
            []
        );
        assert_eq!(
            found_where(row_x(), vec![], &|pc| pc != 0, &|_, _, _| true),
            []
        );
        // A register the script reads later is held in another way at the
        // end than at the start.
        let other = |from: u32, to: u32, r: u32| (from, to, r) != (0, 2, 1);
        assert_eq!(found_where(row_x(), vec![], &|_| true, &other), []);
        // One that is not read later may be.
        let other = |_: u32, _: u32, r: u32| r != 7;
        assert_eq!(found_where(row_x(), vec![], &|_| true, &other).len(), 1);
        // A jump goes to the second instruction: the row is in its register
        // on that way.
        let code = vec![
            Instr::asbx(Op::TEST, 1, 2),
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::GETFIELD, 2, 4, 0),
        ];
        assert_eq!(found(code, vec![]), []);
    }

    #[test]
    fn a_value_computed_after_the_row_was_read_is_not_stored_by_an_access() {
        // `rows[k].x = k + 1` with the sum taken last: what is computed on
        // the way is an int or the access is not taken, and a value may be
        // anything.
        let code = vec![
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::ADDK, 5, 1, 0),
            abc(Op::SETFIELD, 4, 1, 5),
        ];
        assert_eq!(found(code, vec![Constant::Int(1)]), []);
    }

    /// `R4 = R0[R1]`, then `after`.
    fn row_then(after: &[Instr]) -> Vec<Instr> {
        let mut code = vec![abc(Op::GETINDEX, 4, 0, 1), nop()];
        code.extend(after);
        code
    }

    /// The way to `R0[R1]`.
    fn one_row() -> Path {
        path(0, vec![Step::Element(Index::Reg(1))])
    }

    /// The captured variable the function names by the number `up`, of its
    /// own.
    fn own(up: u32) -> Captured {
        Captured {
            closure: None,
            up,
            same: up,
        }
    }

    /// The way from the captured variable 3.
    fn captured(steps: Vec<Step>) -> Path {
        Path {
            root: Root::Captured(own(3)),
            steps,
        }
    }

    #[test]
    fn a_way_starts_at_a_captured_variable_as_it_does_at_a_register() {
        // `rows[k].x`, and `m.x`: no register takes the list or the map.
        let code = vec![
            abc(Op::GETUP, 4, 3, 0),
            abc(Op::GETINDEX, 5, 4, 1),
            nop(),
            abc(Op::GETFIELD, 2, 5, 0),
        ];
        let row = captured(vec![Step::Element(Index::Reg(1))]);
        let all = accesses_of(code.clone(), vec![], &|_| true, &|_, _, _| true);
        let whole = &all[0];
        assert_eq!((whole.start(), whole.last().pc, &whole.path), (0, 3, &row));
        assert_eq!(whole.unwritten().collect::<Vec<_>>(), [4, 5]);
        assert_eq!((whole.into(0), whole.into(1)), (captured(vec![]), row));
        let code = vec![abc(Op::GETUP, 4, 3, 0), abc(Op::GETFIELD, 2, 4, 0)];
        let all = accesses_of(code, vec![], &|_| true, &|_, _, _| true);
        let pcs = |a: &Access| (a.start(), a.steps.len(), a.path.clone());
        let all: Vec<_> = all.iter().map(pcs).collect();
        assert_eq!(all, [(0, 1, captured(vec![]))]);
        // Not where the register is read again, and not from a `getup` that
        // is no machine code.
        for (read_again, native) in [(true, 0), (false, 1)] {
            let mut code = vec![abc(Op::GETUP, 4, 3, 0), abc(Op::GETFIELD, 2, 4, 0)];
            if read_again {
                code.push(abc(Op::MOV, 1, 4, 0));
            }
            let all = accesses_of(code, vec![], &|pc| pc >= native, &|_, _, _| true);
            assert!(all.iter().all(|a| a.from.is_none()), "{read_again}");
        }
    }

    #[test]
    fn a_way_names_the_captured_variables_it_comes_from() {
        // `rows[n].x`, with `n` captured, and `rows[(n + 1) % n].x`.
        let read = [
            abc(Op::GETINDEX, 4, 0, 5),
            nop(),
            abc(Op::GETFIELD, 2, 4, 0),
        ];
        let named = |first: Vec<Instr>| {
            let mut code = first;
            code.extend(read);
            found(code, vec![Constant::Int(1)])[0].2.clone()
        };
        let n = path(0, vec![Step::Element(Index::Captured(own(2)))]);
        assert_eq!(named(vec![abc(Op::GETUP, 5, 2, 0)]), n);
        assert!(n.names_captured(own(2)) && !n.names_captured(own(0)) && !n.names(2) && n.names(0));
        let sum = made(Op::ADD, Index::Captured(own(2)), Index::Int(1));
        let rest = made(Op::MOD, sum, Index::Captured(own(2)));
        let code = vec![
            abc(Op::GETUP, 5, 2, 0),
            abc(Op::ADDK, 5, 5, 0),
            abc(Op::GETUP, 6, 2, 0),
            abc(Op::MOD, 5, 5, 6),
        ];
        let rest = path(0, vec![Step::Element(rest)]);
        assert_eq!(named(code), rest);
        assert!(rest.names_captured(own(2)) && !rest.names_captured(own(1)));
        // The list itself, and not a register of the same number.
        let of = captured(vec![Step::Field(0)]);
        assert!(of.names_captured(own(3)) && !of.names(3) && !of.names_captured(own(0)));
        // Written between the `getup` and the read, by this function or by
        // one that is called: the index is what the register holds.
        for between in [
            abc(Op::SETUP, 2, 1, 0),
            abc(Op::SETUP, 7, 1, 0),
            abc(Op::CALL, 7, 0, 0),
            abc(Op::CALLB, 7, 0, 0),
        ] {
            let by = path(0, vec![Step::Element(Index::Reg(5))]);
            let code = vec![abc(Op::GETUP, 5, 2, 0), between];
            assert_eq!(named(code), by, "{between:?}");
        }
        // What writes no variable may stand there.
        let code = vec![abc(Op::GETUP, 5, 2, 0), abc(Op::ADDK, 7, 1, 0)];
        assert_eq!(named(code), n);
    }

    #[test]
    fn a_row_of_a_captured_list_is_lent_while_nobody_writes_the_variable() {
        // `r = rows[k]; r.x; r.y`.
        let row = |between: &[Instr]| {
            let mut code = vec![
                abc(Op::GETUP, 5, 3, 0),
                abc(Op::GETINDEX, 4, 5, 1),
                nop(),
                abc(Op::GETFIELD, 2, 4, 0),
            ];
            code.extend(between);
            code.push(abc(Op::GETFIELD, 1, 4, 1));
            code
        };
        let way = captured(vec![Step::Element(Index::Reg(1))]);
        assert_eq!(lent(row(&[])), [(1, 4, vec![2, 3, 4], way.clone())]);
        let other = [abc(Op::SETUP, 2, 1, 0)];
        assert_eq!(lent(row(&other)), [(1, 4, vec![2, 3, 4, 5], way)]);
        assert_eq!(lent(row(&[abc(Op::SETUP, 3, 1, 0)])), []);
    }

    #[test]
    fn a_row_that_is_read_more_than_once_is_lent() {
        // `rows[k].x += v`, which reads the row for the read and the store.
        let (get, set) = (abc(Op::GETFIELD, 5, 4, 0), abc(Op::SETFIELD, 4, 0, 5));
        let add = row_then(&[get, abc(Op::ADD, 5, 5, 2), set]);
        assert_eq!(lent(add), [(0, 4, vec![1, 2, 3, 4], one_row())]);
        // Read for itself in between, or last: whoever wants it is given it.
        let and_kept = row_then(&[get, abc(Op::MOV, 2, 4, 0), set]);
        assert_eq!(lent(and_kept), [(0, 4, vec![1, 2, 3, 4], one_row())]);
        // What is known of it ends with the last that reads it.
        let once_more = row_then(&[get, set, abc(Op::MOV, 1, 5, 0)]);
        assert_eq!(lent(once_more), [(0, 4, vec![1, 2, 3], one_row())]);
        // And with the one that puts something else in the register:
        // `r = r.next`, read again after.
        let on = row_then(&[get, abc(Op::GETFIELD, 4, 4, 1), abc(Op::MOV, 1, 4, 0)]);
        assert_eq!(lent(on), [(0, 4, vec![1, 2, 3], one_row())]);
        // Lists as well: `h = grid[k]; h[a] = h[b]`.
        let list = row_then(&[
            abc(Op::GETINDEX, 5, 4, 2),
            nop(),
            abc(Op::SETINDEX, 4, 1, 5),
            nop(),
            nop(),
        ]);
        assert_eq!(lent(list), [(0, 4, vec![1, 2, 3, 4], one_row())]);
        // At the end of a way: `r = m.rows[k]`.
        let code = vec![
            abc(Op::GETFIELD, 4, 0, 0),
            abc(Op::GETINDEX, 4, 4, 1),
            nop(),
            abc(Op::GETFIELD, 2, 4, 1),
            abc(Op::GETFIELD, 1, 4, 2),
        ];
        let way = path(0, vec![Step::Field(0), Step::Element(Index::Reg(1))]);
        assert_eq!(lent(code), [(1, 4, vec![2, 3, 4], way)]);
    }

    #[test]
    fn a_row_no_instruction_can_look_into_where_it_lies_is_its_registers() {
        let get = abc(Op::GETFIELD, 5, 4, 0);
        for (why, after) in [
            ("read by one alone, an access", vec![get]),
            (
                "read for itself alone",
                vec![abc(Op::MOV, 2, 4, 0), abc(Op::MOV, 1, 4, 0)],
            ),
            // `r[r]` and `r.x = r`.
            (
                "its own index",
                vec![
                    abc(Op::GETINDEX, 2, 4, 4),
                    nop(),
                    abc(Op::GETINDEX, 1, 4, 4),
                    nop(),
                ],
            ),
            (
                "stored in itself",
                vec![abc(Op::SETFIELD, 4, 0, 4), abc(Op::SETFIELD, 4, 1, 4)],
            ),
            (
                "a map for one and a list for another",
                vec![get, abc(Op::GETINDEX, 2, 4, 1), nop()],
            ),
        ] {
            assert_eq!(lent(row_then(&after)), [], "{why}");
        }
        // What its way starts from, or its index, is written while something
        // still reads it; the last that does may.
        let twice = |between: Instr, last: Instr| row_then(&[get, between, last]);
        for reg in [0, 1] {
            let write = Instr::asbx(Op::LOADINT, reg, 1);
            let still_read = twice(write, abc(Op::GETFIELD, 2, 4, 1));
            assert_eq!(lent(still_read), [], "R{reg}");
            let last = twice(nop(), abc(Op::GETFIELD, reg, 4, 1));
            assert_eq!(lent(last).len(), 1, "R{reg}");
        }
        // `r = rows[r]`: what the way was named by is gone.
        let own = vec![
            abc(Op::GETINDEX, 1, 0, 1),
            nop(),
            abc(Op::GETFIELD, 5, 1, 0),
            abc(Op::GETFIELD, 1, 1, 1),
        ];
        assert_eq!(lent(own), []);
        // The register comes from elsewhere on another way.
        let two = vec![
            Instr::asbx(Op::TEST, 1, 2),
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::GETFIELD, 5, 4, 0),
            abc(Op::GETFIELD, 2, 4, 1),
        ];
        assert_eq!(lent(two), []);
        // An instruction that knows it is not machine code that runs alone,
        // first, in between or last.
        let twice = row_then(&[
            get,
            abc(Op::CALLB, 5, 7, 1),
            abc(Op::GETFIELD, 2, 4, 1),
            abc(Op::MOV, 1, 5, 0),
        ]);
        let f = function(twice, vec![]);
        assert_eq!(lent_in(&f, &|_| true).len(), 1);
        for of_the_runtime in [0, 2, 3, 4] {
            let native = |pc| pc != of_the_runtime;
            assert_eq!(lent_in(&f, &native), [], "{of_the_runtime}");
        }
        assert_eq!(lent_in(&f, &|pc| pc != 5).len(), 1, "after the last");
    }

    #[test]
    fn nothing_is_lent_out_of_what_is_lent() {
        // `rows = m.rows; r = rows[k]; r.x; r.y; rows[a]`: the rows are lent,
        // and are in no register for the row to be reached from.
        let code = vec![
            abc(Op::GETFIELD, 4, 0, 0),
            abc(Op::GETINDEX, 5, 4, 1),
            nop(),
            abc(Op::GETFIELD, 6, 5, 1),
            abc(Op::GETFIELD, 6, 5, 2),
            abc(Op::GETINDEX, 2, 4, 2),
            nop(),
        ];
        let rows = path(0, vec![Step::Field(0)]);
        assert_eq!(lent(code), [(0, 4, vec![1, 2, 3, 4, 5], rows)]);
    }

    #[test]
    fn nothing_is_lent_in_a_function_that_catches_errors() {
        let (get, set) = (abc(Op::GETFIELD, 5, 4, 0), abc(Op::SETFIELD, 4, 0, 5));
        let mut f = function(row_then(&[get, set]), vec![]);
        assert_eq!(lent_in(&f, &|_| true).len(), 1);
        f.handlers = vec![HandlerEntry {
            pc_start: 0,
            pc_end: 4,
            handler_pc: 4,
            catch_reg: 7,
            finally_pc: RESERVED_U32,
        }];
        assert_eq!(lent_in(&f, &|_| true), []);
    }
}
