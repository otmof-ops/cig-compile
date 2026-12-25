// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A function and the ones written where it calls them, as one function
//! (decision 0018).
//!
//! A small function on numbers can be begun again from its call, so machine
//! code of one is an inline form ([`crate::calls`]). A function that reads a
//! list or writes a map cannot: its machine code has to be left in the middle,
//! and the bytecode goes on there. What makes that simple is where a `callf`
//! puts its callee's registers: `R(0)` is the caller's `R(A + 1)`, in the
//! caller's own frame. So the two functions can be read as one, on one row of
//! registers, with the callee's instructions where the call was.
//!
//! This module writes that one function ([`splice`]), as bytecode. Every pass
//! of the generator reads it as it reads any other and knows nothing of calls:
//! types go from an argument to what is done with it, a list in view stays in
//! view, and a guess is the callee's record. Only two things know better, and
//! ask [`Spliced`]: which pcs the runtime is told ([`At`]), since those are the
//! functions' own, and what may be in one stretch of the interpreter's.
//!
//! ## What it changes
//!
//! - A register, a constant, an operand list and a callee are numbered anew:
//!   the callee's registers from the call's `R(A + 1)`, its pools after the
//!   caller's.
//! - A `ret R` is what a return does: the call's `R(A)` takes the value, and
//!   it goes on after the call.
//! - A call gives its function null in every register past the arguments. That
//!   is written where the function may read one before it writes it.
//! - Every jump is reckoned anew.
//! - **An argument is lent.** A call copies each argument into a register of
//!   its own, and a value that owns memory is counted there and freed again:
//!   as much work as most of these functions do. Where the function only reads
//!   it, and nothing else than a `mov` put it there, it is read where the
//!   caller has it, and the `mov` is left out. The runtime knows nothing of
//!   that. For the one instruction it runs where the frame stands the register
//!   shows the caller's value ([`Spliced::read`]); before the interpreter runs
//!   any, and before the body stops where the bytecode would read it, it gets
//!   its copy after all ([`Spliced::due`]).
//!
//! ## Which calls
//!
//! A frame of the function has to be its registers and nothing beside them,
//! since the runtime makes one from the bytecode alone
//! ([`cig_native::Placed`]): no `try`, no burn, no cell, no closure, no loop.
//! It has [`MOST`] instructions at most; calls nest [`DEEP`] deep; all of them
//! together add [`SUM`] instructions to a function; and one that calls itself
//! goes in once.

use std::collections::{BTreeMap, BTreeSet};

use cig_native::Placed;
use cigscript::cig_bytecode::instr::{decode_table, wide_prefix, DecodedInstr, Instr};
use cigscript::cig_bytecode::module::{Function as BcFunction, SpanBase};
use cigscript::cig_bytecode::opcode::{Fmt, Op, OperandKind};
use cigscript::cig_bytecode::Operand;

use crate::flow;
use crate::live::{self, Live};
use crate::ops::{self, Answer};
use crate::plan;
use crate::types as typed;

/// The instructions a function has at most that is written where it is called.
pub(crate) const MOST: u32 = 40;

/// The instructions all of them add to one function at most.
pub(crate) const SUM: u32 = 200;

/// How deep they nest.
pub(crate) const DEEP: usize = 3;

/// The registers the one function has at most.
const REGISTERS: u32 = 1000;

/// A function that can be written where it is called.
pub(crate) struct Bare {
    pub(crate) code: Vec<Option<DecodedInstr>>,
    /// Its instructions.
    pub(crate) size: u32,
    /// How often a call runs each ([`plan::shares`]).
    pub(crate) shares: BTreeMap<u32, u32>,
    /// The registers past its arguments that it may read before it writes
    /// them.
    nulls: Vec<u32>,
    live: Live,
    /// The pcs something jumps to.
    targets: BTreeSet<u32>,
    /// The arguments it only reads, each by its number and as one operand: an
    /// instruction can be given another register for it.
    lendable: Vec<bool>,
}

/// The functions of a module, and which of them can be written where they are
/// called.
pub(crate) struct Bares<'m> {
    functions: Vec<&'m BcFunction>,
    bare: Vec<Option<Bare>>,
}

impl<'m> Bares<'m> {
    /// Those of `functions`, the module's in the VM's order.
    pub(crate) fn of(functions: &[&'m BcFunction]) -> Bares<'m> {
        let named: BTreeSet<u32> = functions.iter().flat_map(|f| &f.callees).copied().collect();
        let bare = (0u32..)
            .zip(functions)
            .map(|(func, f)| match named.contains(&func) {
                true => Bare::of(f),
                false => None,
            });
        Bares {
            bare: bare.collect(),
            functions: functions.to_vec(),
        }
    }

    /// What function `func` leaves to the interpreter, whatever its operands
    /// are: `left` says it of an instruction. An argument that two of those
    /// read is not lent. Each of them is given a copy, and with two of them the
    /// call's own would have been one.
    pub(crate) fn is_known_to_leave(&mut self, func: u32, left: impl Fn(&DecodedInstr) -> bool) {
        let (Some(Some(bare)), Some(f)) = (
            self.bare.get_mut(func as usize),
            self.functions.get(func as usize),
        ) else {
            return;
        };
        for (p, lendable) in (0u32..).zip(&mut bare.lendable) {
            let instrs = bare.code.iter().flatten();
            let given = instrs.filter(|d| left(d) && typed::reads(d, f).contains(&p));
            *lendable &= given.count() <= 1;
        }
    }

    /// Function `func`, where it can be written in place.
    pub(crate) fn at(&self, func: u32) -> Option<&Bare> {
        self.bare.get(func as usize)?.as_ref()
    }

    fn function(&self, func: u32) -> Option<&'m BcFunction> {
        self.functions.get(func as usize).copied()
    }
}

impl Bare {
    fn of(f: &BcFunction) -> Option<Bare> {
        let holds_registers_alone = f.handlers.is_empty()
            && f.regions.is_empty()
            && f.region_rows.is_empty()
            && f.children.is_empty()
            && f.upvalues.is_empty()
            && !f.requires_burn;
        // A `wide` takes a word more.
        if !holds_registers_alone || f.instrs.len() as u32 > 2 * MOST {
            return None;
        }
        let (_, code) = decode_table(&f.instrs).ok()?;
        let flow = flow::flow(f).ok()?;
        let known = |d: &DecodedInstr| {
            !matches!(ops::answer(d.op), Answer::Declined | Answer::Prefix) && d.op != Op::TAILCALL
        };
        let size = code.iter().flatten().count() as u32;
        let fits = size <= MOST && flow.loop_heads.is_empty() && flow.cells.is_empty();
        if !fits || !code.iter().flatten().all(known) {
            return None;
        }
        let live = live::live(f, &flow);
        let past = u32::from(f.arity)..f.reg_count;
        let nulls = past.filter(|r| live.before(0, *r)).collect();
        let lendable = (0..u32::from(f.arity)).map(|p| is_lendable(f, &code, p));
        Some(Bare {
            size,
            nulls,
            live,
            targets: targets(&code),
            shares: plan::shares(&flow, &code),
            lendable: lendable.collect(),
            code,
        })
    }
}

/// The pcs a function's instructions jump to.
fn targets(code: &[Option<DecodedInstr>]) -> BTreeSet<u32> {
    code.iter().flatten().filter_map(flow::target_of).collect()
}

/// Whether `f` only reads its argument number `p`, and each instruction that
/// does names it as an operand. A range of registers cannot have one of them
/// elsewhere.
fn is_lendable(f: &BcFunction, code: &[Option<DecodedInstr>], p: u32) -> bool {
    for d in code.iter().flatten() {
        let written = typed::writes(d);
        if written.regs.iter().any(|(r, _)| *r == p) {
            return false;
        }
        if !typed::reads(d, f).contains(&p) {
            continue;
        }
        let info = d.op.info();
        let named = [(info.a, d.a), (info.b, d.b_u), (info.c, d.c)];
        let as_operand = named.contains(&(OperandKind::Reg, p));
        let in_a_list = typed::operands(d, f)
            .iter()
            .any(|operand| operand.reg() == Some(p));
        let in_a_range = named
            .iter()
            .any(|(kind, first)| *kind == OperandKind::RegRange && *first <= p);
        if in_a_range || !(as_operand || in_a_list) {
            return false;
        }
    }
    true
}

/// An argument that is read where the caller has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lent {
    /// The register the call would have it in.
    pub(crate) to: u32,
    /// The register it is read in.
    pub(crate) from: u32,
}

/// Where an instruction of the one function is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct At {
    /// The call in place it is in, by its place in [`Spliced::calls`] counted
    /// from 1; 0 where it is the function's own.
    pub(crate) within: u32,
    /// Its pc in the function that call is of: where that function's bytecode
    /// goes on when machine code stops in front of it.
    pub(crate) pc: u32,
    /// The pc there after it.
    pub(crate) next: u32,
    /// It does a part of what a call or a return does, and is no instruction
    /// of either function. The runtime cannot run it alone.
    pub(crate) added: bool,
}

/// One call written in place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Call {
    /// Its row of the body's tables.
    pub(crate) placed: Placed,
    /// The function it calls.
    pub(crate) func: u32,
    /// That one's `R(0)`, in the function's registers.
    first: u32,
}

/// A function with the calls in it written in place: the bytecode of all of
/// them as one function.
#[derive(Debug)]
pub(crate) struct Spliced {
    pub(crate) f: BcFunction,
    /// The calls in place, each after the one it is inside of.
    pub(crate) calls: Vec<Call>,
    /// Where each instruction is from, by its pc in `f`.
    at: BTreeMap<u32, At>,
    /// Where the function's own instructions are in `f`, by their pcs.
    own: BTreeMap<u32, u32>,
    /// For a call and a pc of `f`: the first pc of that call's function that
    /// is there. What is left out is where the next one is.
    stands: BTreeMap<Place, u32>,
    due: BTreeMap<u32, Vec<Lent>>,
    read: BTreeMap<u32, Vec<Lent>>,
}

impl Spliced {
    /// Where the instruction at `pc` of the one function is from.
    ///
    /// Past the last instruction it is the end of the function that one is of.
    pub(crate) fn at(&self, pc: u32) -> At {
        if let Some(at) = self.at.get(&pc) {
            return *at;
        }
        let last = self.at.range(..pc).next_back();
        let end = last.map_or(pc, |(_, at)| at.next);
        At {
            within: 0,
            pc: end,
            next: end,
            added: true,
        }
    }

    /// Where the registers of call number `call` start, counted from 0.
    pub(crate) fn first(&self, call: usize) -> Option<u32> {
        self.calls.get(call).map(|call| call.first)
    }

    /// The arguments that have to be in the registers the calls have them in
    /// if the bytecode goes on at `pc`: the ones somebody still reads there.
    pub(crate) fn due(&self, pc: u32) -> &[Lent] {
        self.due.get(&pc).map_or(&[], Vec::as_slice)
    }

    /// The ones the instruction at `pc` reads, when the runtime runs it.
    pub(crate) fn read(&self, pc: u32) -> &[Lent] {
        self.read.get(&pc).map_or(&[], Vec::as_slice)
    }

    /// The instructions that are one of the functions', by their pcs in the
    /// one, and where each is from.
    pub(crate) fn instructions(&self) -> impl Iterator<Item = (u32, At)> + '_ {
        let each = self.at.iter().map(|(pc, at)| (*pc, *at));
        each.filter(|(_, at)| !at.added)
    }

    /// The pc of the one function at which the function's own instruction at
    /// `pc` starts, or what the call that was there became.
    pub(crate) fn of_own(&self, pc: u32) -> Option<u32> {
        self.own.get(&pc).copied()
    }

    /// The instruction at `pc` is one of the function's own.
    pub(crate) fn is_own(&self, pc: u32) -> bool {
        let at = self.at(pc);
        at.within == 0 && !at.added
    }

    /// Where the runtime stands, in the function the instruction at `from` is
    /// in, when it has run that and the one function goes on at `to`: at `to`'s
    /// own pc, or at the call that `to` starts.
    pub(crate) fn stands_at(&self, from: u32, to: u32) -> u32 {
        self.seen_from(self.at(from).within, to)
    }

    /// The pc of the function's own at which its bytecode goes on when it goes
    /// on at `pc`.
    pub(crate) fn own_at(&self, pc: u32) -> u32 {
        self.seen_from(0, pc)
    }

    fn seen_from(&self, within: u32, pc: u32) -> u32 {
        if let Some(stands) = self.stands.get(&(within, pc)) {
            return *stands;
        }
        let mut at = self.at(pc);
        while at.within > within {
            let Some(call) = self.calls.get(at.within as usize - 1) else {
                break;
            };
            at.pc = call.placed.pc;
            at.within = call.placed.within;
        }
        at.pc
    }

    /// The function an instruction at `pc` is in: the one called there, or
    /// `own`.
    pub(crate) fn function_at(&self, pc: u32, own: u32) -> u32 {
        match self.at(pc).within.checked_sub(1) {
            Some(call) => self.calls.get(call as usize).map_or(own, |call| call.func),
            None => own,
        }
    }

    /// Whether what is at `pc` is in another function than what is before it,
    /// or no instruction of either: no stretch of the interpreter's runs over
    /// such a pc.
    ///
    /// Nor one over what is left out: the interpreter would do it.
    pub(crate) fn cuts(&self, before: u32, pc: u32) -> bool {
        let (last, at) = (self.at(before), self.at(pc));
        let whole = last.within == at.within && last.next == at.pc;
        !whole || last.added || at.added
    }
}

/// How the numbers in one function's instructions are read in the one that
/// holds them.
#[derive(Clone, Default)]
struct Shift {
    registers: u32,
    constants: u32,
    lists: u32,
    callees: u32,
    /// Where its lent arguments are, by their numbers.
    lent: BTreeMap<u32, u32>,
}

impl Shift {
    fn register(&self, r: u32) -> u32 {
        let lent = self.lent.get(&r).copied();
        lent.unwrap_or(self.registers + r)
    }

    fn of(&self, kind: OperandKind, operand: u32) -> u32 {
        match kind {
            OperandKind::Reg => self.register(operand),
            OperandKind::RegRange => operand + self.registers,
            OperandKind::Const | OperandKind::StrConst => operand + self.constants,
            OperandKind::List => operand + self.lists,
            OperandKind::Callee => operand + self.callees,
            _ => operand,
        }
    }
}

/// A place in one of the functions: the call it is in, and the pc.
type Place = (u32, u32);

/// One instruction on its way into the one function.
struct Item {
    at: At,
    op: Op,
    a: u32,
    /// `B`, `Bx` or `sBx`, a signed one by its bits.
    b: u32,
    c: u32,
    /// Where it jumps.
    to: Option<Place>,
    /// It is left out: what it copied is lent.
    dropped: bool,
}

/// A lent argument of a call, while the function is written.
struct Loan {
    /// The argument's number.
    p: u32,
    lent: Lent,
    /// The item that is left out for it.
    since: usize,
}

struct Splicer<'a, 'm> {
    bares: &'a Bares<'m>,
    /// The function's own calls that are written in place.
    chosen: &'a BTreeSet<u32>,
    f: BcFunction,
    items: Vec<Item>,
    calls: Vec<Call>,
    /// The item each place starts.
    starts: BTreeMap<Place, usize>,
    /// Where each function's constants and callees are in the one's.
    pools: BTreeMap<u32, (u32, u32)>,
    /// The instructions the calls have added so far.
    added: u32,
    /// The lent arguments of each call in place, and the item its function
    /// starts at.
    loans: Vec<(Vec<Loan>, usize)>,
}

/// Function `func` with its calls at `chosen` written in place, and in those
/// the calls that can be. `None` where a function holds what cannot be carried
/// over: a handler, a cell or a burn, whose tables name pcs and registers; or
/// where there is nothing to write.
pub(crate) fn splice(bares: &Bares<'_>, func: u32, chosen: &BTreeSet<u32>) -> Option<Spliced> {
    let f = bares.function(func)?;
    let (_, code) = decode_table(&f.instrs).ok()?;
    if chosen.is_empty() || !takes_calls(f, &code) {
        return None;
    }
    let mut splicer = Splicer {
        bares,
        chosen,
        f: f.clone(),
        items: Vec::with_capacity(2 * code.len()),
        calls: Vec::new(),
        starts: BTreeMap::new(),
        pools: BTreeMap::new(),
        added: 0,
        loans: Vec::new(),
    };
    let targets = targets(&code);
    splicer.function(&code, &targets, &Shift::default(), 0, &mut Vec::new())?;
    (!splicer.calls.is_empty()).then_some(())?;
    splicer.laid_out()
}

/// Whether calls of `f`, whose instructions are `code`, can be written in
/// place in it: a frame of it holds no cell, which a call would end, and no
/// table of it names pcs.
pub(crate) fn takes_calls(f: &BcFunction, code: &[Option<DecodedInstr>]) -> bool {
    f.handlers.is_empty()
        && f.regions.is_empty()
        && f.region_rows.is_empty()
        && !code.iter().flatten().any(|d| d.op == Op::CELLNEW)
}

impl Splicer<'_, '_> {
    /// Write the instructions `code` of the function that call `within` is of
    /// (the function's own where it is 0), with their numbers read as `shift`
    /// says; `targets` are the pcs something in it jumps to. `around` are the
    /// functions of the calls it is in.
    fn function(
        &mut self,
        code: &[Option<DecodedInstr>],
        targets: &BTreeSet<u32>,
        shift: &Shift,
        within: u32,
        around: &mut Vec<u32>,
    ) -> Option<()> {
        let last = code.iter().flatten().last()?.pc;
        for d in code.iter().flatten() {
            let start = self.items.len();
            self.starts.insert((within, d.pc), start);
            let at = At {
                within,
                pc: d.pc,
                next: d.pc + d.width,
                added: false,
            };
            if d.op == Op::CALLF && self.call(d, targets, shift, within, around)? {
                continue;
            }
            if d.op == Op::RET && within != 0 {
                self.ret(d, shift, within, d.pc == last)?;
                continue;
            }
            let info = d.op.info();
            let b = match info.fmt {
                Fmt::AsBx => d.b_s as u32,
                Fmt::ABC | Fmt::ABx => d.b_u,
            };
            self.items.push(Item {
                at,
                op: d.op,
                a: shift.of(info.a, d.a),
                b: shift.of(info.b, b),
                c: shift.of(info.c, d.c),
                to: flow::target_of(d).map(|pc| (within, pc)),
                dropped: false,
            });
        }
        Some(())
    }

    /// The `callf` `d` of the function that call `within` is of, written in
    /// place: `false` where it stays a call.
    fn call(
        &mut self,
        d: &DecodedInstr,
        targets: &BTreeSet<u32>,
        shift: &Shift,
        within: u32,
        around: &mut Vec<u32>,
    ) -> Option<bool> {
        let func = *self.f.callees.get((shift.callees + d.c) as usize)?;
        let wanted = within != 0 || self.chosen.contains(&d.pc);
        let Some(bare) = self.bares.at(func).filter(|_| wanted) else {
            return Some(false);
        };
        let first = shift.registers + d.a + 1;
        let f = self.bares.function(func)?;
        let fits = around.len() < DEEP
            && !around.contains(&func)
            && self.added + bare.size <= SUM
            && first + f.reg_count <= REGISTERS;
        if !fits {
            return Some(false);
        }
        self.added += bare.size;
        self.f.reg_count = self.f.reg_count.max(first + f.reg_count);
        // A way that comes to the call from elsewhere has its arguments where
        // a call has them.
        let loans = match targets.contains(&d.pc) {
            true => Vec::new(),
            false => self.lend(bare, first, targets, within),
        };
        let (constants, callees) = self.pool(func, f);
        let inner = Shift {
            registers: first,
            constants,
            callees,
            // A list names registers: each call has its own.
            lists: self.f.lists.len() as u32,
            lent: loans.iter().map(|loan| (loan.p, loan.lent.from)).collect(),
        };
        for list in &f.lists {
            let operands = list.iter().map(|operand| match operand {
                Operand::Reg(r) => half(inner.register(u32::from(*r))).map(Operand::Reg),
                Operand::Const(k) => half(u32::from(*k) + inner.constants).map(Operand::Const),
            });
            self.f.lists.push(operands.collect::<Option<_>>()?);
        }
        let placed = Placed { within, pc: d.pc };
        self.calls.push(Call {
            placed,
            func,
            first,
        });
        let call = self.calls.len() as u32;
        // In front of these the call has not begun.
        let at = At {
            within,
            pc: d.pc,
            next: d.pc + d.width,
            added: true,
        };
        let null = |r: &u32| Item {
            at,
            op: Op::LOADNULL,
            a: first + r,
            b: 0,
            c: 0,
            to: None,
            dropped: false,
        };
        self.items.extend(bare.nulls.iter().map(null));
        self.loans.push((loans, self.items.len()));
        around.push(func);
        self.function(&bare.code, &bare.targets, &inner, call, around)?;
        around.pop();
        Some(true)
    }

    /// The arguments of a call of `bare` that are lent, in the function that
    /// call `within` is of: what the instructions in front of the call put in
    /// its registers, from `first` on, is a copy of one of the caller's own
    /// that keeps its value until the call is over. The copies are left out.
    fn lend(&mut self, bare: &Bare, first: u32, targets: &BTreeSet<u32>, within: u32) -> Vec<Loan> {
        let mut loans = Vec::new();
        for (p, lendable) in (0u32..).zip(&bare.lendable) {
            let to = first + p;
            let Some((since, from)) = self.copied(to, targets, within).filter(|_| *lendable) else {
                continue;
            };
            // Below the call's registers: the function writes none of those.
            if from + 1 >= first {
                continue;
            }
            self.items[since].dropped = true;
            loans.push(Loan {
                p,
                lent: Lent { to, from },
                since,
            });
        }
        loans
    }

    /// The item that copied a register to register `to`, ahead of the one that
    /// comes next, and which: nothing after it wrote either, or read `to`, and
    /// there is one way from it to here.
    fn copied(&self, to: u32, targets: &BTreeSet<u32>, within: u32) -> Option<(usize, u32)> {
        let mut written = BTreeSet::new();
        for (i, item) in self.items.iter().enumerate().rev() {
            if item.dropped {
                // It wrote another argument's register, and does no more.
                if targets.contains(&item.at.pc) {
                    return None;
                }
                continue;
            }
            if item.at.within != within || item.at.added || item.to.is_some() {
                return None;
            }
            let d = item.decoded();
            let writes = typed::writes(&d);
            if writes.regs.iter().any(|(r, _)| *r == to) {
                let copies = d.op == Op::MOV && !written.contains(&d.b_u);
                return copies.then_some((i, d.b_u));
            }
            let lost = writes.above.is_some_and(|above| above <= to);
            if lost || typed::reads(&d, &self.f).contains(&to) || targets.contains(&item.at.pc) {
                return None;
            }
            written.extend(writes.regs.iter().map(|(r, _)| *r));
        }
        None
    }

    /// Where the constants and the callees of `func` are in the one function's
    /// pools: added the first time it is called.
    fn pool(&mut self, func: u32, f: &BcFunction) -> (u32, u32) {
        if let Some(at) = self.pools.get(&func) {
            return *at;
        }
        let at = (self.f.constants.len() as u32, self.f.callees.len() as u32);
        self.f.constants.extend(f.constants.iter().cloned());
        self.f.callees.extend(&f.callees);
        self.pools.insert(func, at);
        at
    }

    /// The `ret` `d` of call `within`: the register the call's result goes to
    /// takes the value, and it goes on after the call. Nothing jumps where
    /// that follows, after the function's `last` instruction.
    fn ret(&mut self, d: &DecodedInstr, shift: &Shift, within: u32, last: bool) -> Option<()> {
        let placed = self.calls.get(within as usize - 1)?.placed;
        // The call's `R(A)` is the register below the function's first.
        let to = shift.registers.checked_sub(1)?;
        self.items.push(Item {
            at: At {
                within,
                pc: d.pc,
                next: d.pc + d.width,
                added: true,
            },
            op: Op::MOV,
            a: to,
            b: shift.register(d.a),
            c: 0,
            to: None,
            dropped: false,
        });
        if !last {
            // A `callf` is one word, or two; what follows it is the place its
            // caller goes on at.
            let after = self.after(placed)?;
            self.items.push(Item {
                at: At {
                    within: placed.within,
                    pc: after,
                    next: after,
                    added: true,
                },
                op: Op::JMP,
                a: 0,
                b: 0,
                c: 0,
                to: Some((placed.within, after)),
                dropped: false,
            });
        }
        Some(())
    }

    /// The pc after the `callf` of `placed`, in the function it is in.
    fn after(&self, placed: Placed) -> Option<u32> {
        let func = match placed.within.checked_sub(1) {
            None => return next_of(&self.f.instrs, placed.pc),
            Some(call) => self.calls.get(call as usize)?.func,
        };
        next_of(&self.bares.function(func)?.instrs, placed.pc)
    }

    /// The items as a function's words.
    fn laid_out(mut self) -> Option<Spliced> {
        // A jump's reach depends on where everything lies, and where that is
        // on which instructions take two words. An instruction only ever
        // grows.
        let mut wide = vec![false; self.items.len()];
        let pcs = loop {
            let mut pcs = Vec::with_capacity(self.items.len());
            let mut pc = 0;
            for (item, wide) in self.items.iter().zip(&wide) {
                pcs.push(pc);
                if !item.dropped {
                    pc += 1 + u32::from(*wide);
                }
            }
            let mut grew = false;
            for (i, item) in self.items.iter().enumerate() {
                if !item.dropped && !wide[i] && !item.is_narrow(self.reach(i, &pcs)?) {
                    wide[i] = true;
                    grew = true;
                }
            }
            if !grew {
                break pcs;
            }
        };
        let mut instrs = Vec::with_capacity(self.items.len());
        for (i, item) in self.items.iter().enumerate() {
            if !item.dropped {
                item.write(self.reach(i, &pcs)?, wide[i], &mut instrs)?;
            }
        }
        let (mut due, mut read) = (BTreeMap::new(), BTreeMap::new());
        for (i, item) in self.items.iter().enumerate().filter(|(_, i)| !i.dropped) {
            due.insert(pcs[i], self.due(i)?);
            read.insert(pcs[i], self.read(item)?);
        }
        due.retain(|_, lent| !lent.is_empty());
        read.retain(|_, lent| !lent.is_empty());
        let kept = pcs
            .iter()
            .zip(&self.items)
            .filter(|(_, item)| !item.dropped);
        let at = kept.map(|(pc, item)| (*pc, item.at));
        let own = self.starts.iter().filter(|((within, _), _)| *within == 0);
        let own = own.map(|((_, pc), item)| Some((*pc, *pcs.get(*item)?)));
        let own = own.collect::<Option<_>>()?;
        let at = at.collect();
        let mut stands = BTreeMap::new();
        // Ascending, so that the first pc of each place stays.
        for ((within, pc), item) in &self.starts {
            stands.entry((*within, *pcs.get(*item)?)).or_insert(*pc);
        }
        self.f.instrs = instrs;
        // Positions are the functions' own, by the pcs of theirs.
        self.f.lines = Vec::new();
        self.f.span_base = SpanBase {
            byte_offset: 0,
            line: 0,
            col: 0,
        };
        Some(Spliced {
            f: self.f,
            calls: self.calls,
            at,
            own,
            stands,
            due,
            read,
        })
    }

    /// The function call `call` is of.
    fn called(&self, call: u32) -> Option<&Bare> {
        let func = self.calls.get((call as usize).checked_sub(1)?)?.func;
        self.bares.at(func)
    }

    /// The lent arguments somebody reads again when the bytecode goes on at
    /// item `i`: in the function it is in, in the ones around that when their
    /// calls have returned, and in one that is about to be called.
    fn due(&self, i: usize) -> Option<Vec<Lent>> {
        let at = self.items[i].at;
        let mut due = Vec::new();
        for (call, (loans, begins)) in (1u32..).zip(&self.loans) {
            let bare = self.called(call)?;
            for loan in loans
                .iter()
                .filter(|loan| (loan.since..*begins).contains(&i))
            {
                if bare.live.before(0, loan.p) {
                    due.push(loan.lent);
                }
            }
        }
        let (mut within, mut pc) = (at.within, at.pc);
        while let Some(n) = within.checked_sub(1) {
            let bare = self.called(within)?;
            for loan in &self.loans.get(n as usize)?.0 {
                if bare.live.before(pc, loan.p) {
                    due.push(loan.lent);
                }
            }
            let placed = self.calls.get(n as usize)?.placed;
            (within, pc) = (placed.within, self.after(placed)?);
        }
        Some(due)
    }

    /// The lent arguments of the function `item` is of that its instruction
    /// reads there.
    fn read(&self, item: &Item) -> Option<Vec<Lent>> {
        let Some(n) = item.at.within.checked_sub(1).filter(|_| !item.at.added) else {
            return Some(Vec::new());
        };
        let func = self.calls.get(n as usize)?.func;
        let f = self.bares.function(func)?;
        let d = self
            .bares
            .at(func)?
            .code
            .get(item.at.pc as usize)?
            .as_ref()?;
        let reads = typed::reads(d, f);
        let loans = self.loans.get(n as usize)?.0.iter();
        let read = loans.filter(|loan| reads.contains(&loan.p));
        Some(read.map(|loan| loan.lent).collect())
    }

    /// How far item `i` jumps: from the word after its first.
    fn reach(&self, i: usize, pcs: &[u32]) -> Option<i32> {
        let Some(to) = self.items.get(i)?.to else {
            return Some(0);
        };
        let to = *pcs.get(*self.starts.get(&to)?)?;
        i32::try_from(i64::from(to) - i64::from(pcs.get(i)? + 1)).ok()
    }
}

/// A number as an operand list has it.
fn half(number: u32) -> Option<u16> {
    u16::try_from(number).ok()
}

/// The pc after the instruction at `pc`.
fn next_of(instrs: &[Instr], pc: u32) -> Option<u32> {
    let d = cigscript::cig_bytecode::instr::decode(instrs, pc).ok()?;
    Some(pc + d.width)
}

impl Item {
    /// The instruction as the passes read one. It is at no pc yet, and one
    /// that jumps goes nowhere.
    fn decoded(&self) -> DecodedInstr {
        DecodedInstr {
            pc: 0,
            width: 1,
            op: self.op,
            fmt: self.op.info().fmt,
            a: self.a,
            b_u: self.b,
            b_s: self.b as i32,
            c: self.c,
            c_s: self.c as i32,
            wide: false,
        }
    }

    /// The operands as the words have them, for one that jumps `reach` words.
    fn operands(&self, reach: i32) -> (u32, u32, u32) {
        match (self.to, self.op.info().fmt) {
            (None, _) => (self.a, self.b, self.c),
            (Some(_), Fmt::ABC) => (self.a, self.b, reach as u32),
            (Some(_), Fmt::ABx | Fmt::AsBx) => (self.a, reach as u32, self.c),
        }
    }

    /// One word holds it.
    fn is_narrow(&self, reach: i32) -> bool {
        let byte = |v: u32| v <= 0xFF;
        let (a, b, c) = self.operands(reach);
        byte(a)
            && match self.op.info().fmt {
                Fmt::ABC if self.to.is_some() => byte(b) && i8::try_from(reach).is_ok(),
                Fmt::ABC => byte(b) && byte(c),
                Fmt::ABx => b <= 0xFFFF,
                Fmt::AsBx => i16::try_from(b as i32).is_ok(),
            }
    }

    /// Its words, two where it is `wide`; `None` where two do not hold it.
    fn write(&self, reach: i32, wide: bool, out: &mut Vec<Instr>) -> Option<()> {
        let fits = |v: u32| half(v).is_some();
        let (a, b, c) = self.operands(reach);
        let fmt = self.op.info().fmt;
        if wide {
            let holds = match fmt {
                Fmt::ABC if self.to.is_some() => fits(b) && i16::try_from(reach).is_ok(),
                Fmt::ABC => fits(b) && fits(c),
                Fmt::ABx | Fmt::AsBx => true,
            };
            if !fits(a) || !holds {
                return None;
            }
            let high = match fmt {
                Fmt::ABC => (c & 0xFF00) | (b >> 8 & 0xFF),
                Fmt::ABx | Fmt::AsBx => b >> 16,
            };
            out.push(wide_prefix((a >> 8) as u8, high as u16));
        }
        out.push(match fmt {
            Fmt::ABC => Instr::abc(self.op, a as u8, b as u8, c as u8),
            Fmt::ABx => Instr::abx(self.op, a as u8, b as u16),
            Fmt::AsBx => Instr::asbx(self.op, a as u8, b as u16 as i16),
        });
        Some(())
    }
}

#[cfg(test)]
mod tests;
