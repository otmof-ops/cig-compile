// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A call that a body makes by itself ([`cig_native::frames`], decision 0026):
//! it enters the body of the function it calls, and that one gives the result
//! back, with no word to the runtime.
//!
//! **The two bodies share the work** so that each does what it knows. The
//! caller has its registers in the frame, the arguments among them, says how
//! many loops it is in, and looks in the function's row whether there is a body
//! to enter. The body that is entered looks whether there is room for it, leaves
//! the one word behind by which the runtime finds out about the call, and makes
//! its registers ready. So a call is small where it is made, and what is long
//! about it is there once.
//!
//! **Three things can come of it.** The function returned: its body has put the
//! result where the caller has it, and the call goes on. Its body did not get
//! to the return, since the runtime took the frame, a guess failed, or an error
//! was raised: the runtime runs the function on from there (`carry`), and the
//! caller goes on after the call or returns the error. Or there was no room, or
//! no body yet, and nothing happened: the runtime makes the call, as it did
//! before a body could.
//!
//! **A call of a value** is the same call. A function value says in its block
//! which function it is of, by the address of that one's row, so the caller
//! looks there where a call by index knows the row. The closure stays in the
//! caller's register below the function's own until the function returns, and
//! its body reads what was captured from there.
//!
//! **A call inside a call in place** has frames around it that were never made.
//! The caller leaves a record of one word for each, as for a call, and takes
//! them away again.

use cig_native::block::{CAPTURED, ROW as BLOCK_ROW, SHARED, SHARED_VALUE};
use cig_native::frames::{IN_PLACE, MAX_CALL_PC, NEW};
use cig_native::layout::{CALLED, REFUSED, RETURNED};

use super::*;

const CTX_FUNCTIONS: i32 = cig_native::layout::CONTEXT_FUNCTIONS as i32;
pub(super) const CTX_TOP: i32 = cig_native::layout::CONTEXT_TOP as i32;
pub(super) const CTX_TOP_END: i32 = cig_native::layout::CONTEXT_TOP_END as i32;
const CTX_REGS_END: i32 = cig_native::layout::CONTEXT_REGS_END as i32;
const HLP_CARRY: i32 = cig_native::layout::HELPERS_CARRY as i32;
const FRAME: i64 = cig_native::layout::FRAME_SIZE as i64;
const FRAME_MARKS: i32 = cig_native::layout::FRAME_MARKS as i32;
const FRAME_NEST: i32 = cig_native::layout::FRAME_NEST as i32;
const FRAME_ENTERED: i32 = cig_native::layout::FRAME_ENTERED as i32;
const ROW: u32 = cig_native::layout::FUNCTION_SIZE as u32;
const ROW_CODE: i32 = cig_native::layout::FUNCTION_CODE as i32;
const ROW_SITES: i32 = cig_native::layout::FUNCTION_SITES as i32;
const ROW_CALLS: i32 = cig_native::layout::FUNCTION_CALLS as i32;
const ROW_ARITY: i32 = cig_native::layout::FUNCTION_ARITY as i32;
const _: () = {
    assert!(CTX_FUNCTIONS == 80);
    assert!(CTX_TOP == 88);
    assert!(CTX_TOP_END == 96);
    assert!(CTX_REGS_END == 104);
    assert!(HLP_CARRY == 128);
    assert!(FRAME == 64);
    assert!(FRAME_MARKS == 4);
    assert!(FRAME_NEST == 36);
    assert!(FRAME_ENTERED == 56);
    assert!(ROW == 48);
};

/// The signature of a body: `fn(ctx, at) -> u64` to the runtime, and with the
/// address of the function's `R(0)` and the word for its record where another
/// body enters it ([`CALLED`]). By the convention a function looks at no
/// argument it was not given: the last two are read on that way alone.
pub(super) fn body_signature() -> Signature {
    Signature::new(&[ADDRESS, types::I32, ADDRESS, types::I32], &[types::I64])
}

/// What a call by index has to know of the function it calls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Entered {
    /// The function, by its number in the module.
    pub(crate) func: u32,
    /// Its first instruction is a `steps`, which says how many loops it is in:
    /// none.
    starts: bool,
    /// It has a loop, so it may be in one when it returns.
    loops: bool,
}

/// Whether a body can call `f` by itself: a frame of it is its registers alone,
/// and the closure it runs. The runtime holds a function to the same before it
/// opens its row, so what this gets wrong costs a look at a row.
fn holds_registers_alone(f: &BcFunction) -> bool {
    f.handlers.is_empty() && f.regions.is_empty() && f.region_rows.is_empty() && !f.requires_burn
}

impl Entered {
    pub(super) fn starts(&self) -> bool {
        self.starts
    }

    pub(super) fn loops(&self) -> bool {
        self.loops
    }

    /// What there is to know of function `func`, `f`, where it can be called so.
    pub(crate) fn of(func: u32, f: &BcFunction) -> Option<Entered> {
        if func == 0 || !holds_registers_alone(f) || row(func, ROW_CALLS).is_none() {
            return None;
        }
        let (_, code) = decode_table(&f.instrs).ok()?;
        if code.iter().flatten().any(|d| d.op == Op::CELLNEW) {
            return None;
        }
        Some(Entered {
            func,
            starts: matches!(code.first(), Some(Some(d)) if d.op == Op::STEPS),
            loops: flow::has_loops(&code),
        })
    }
}

/// How far from the start of the table a word of function `func`'s row lies.
pub(super) fn row(func: u32, word: i32) -> Option<i32> {
    let row = func.checked_mul(ROW)?;
    i32::try_from(row).ok()?.checked_add(word)
}

/// What a body reads when it is entered, whoever enters it, and uses all
/// through: where the table of the program's functions is, and where its own
/// function's site cells are, for the bodies that use either.
#[derive(Clone, Copy)]
pub(super) struct Table {
    rows: Option<Variable>,
    cells: Option<Variable>,
}

impl Table {
    /// Read in the block being filled, for function `func`.
    pub(super) fn of(
        b: &mut Builder,
        ctx: Value,
        func: u32,
        reads_rows: bool,
        reads_cells: bool,
    ) -> Result<Table, String> {
        let mut table = Table {
            rows: None,
            cells: None,
        };
        if reads_rows || reads_cells {
            let rows = b.ins().load(ADDRESS, ctx, CTX_FUNCTIONS);
            let kept = b.declare_var(ADDRESS);
            b.def_var(kept, rows);
            table.rows = Some(kept);
            if reads_cells {
                let at = row(func, ROW_SITES).ok_or(TOO_HIGH)?;
                let cells = b.ins().load(ADDRESS, rows, at);
                let kept = b.declare_var(ADDRESS);
                b.def_var(kept, cells);
                table.cells = Some(kept);
            }
        }
        Ok(table)
    }

    pub(super) fn rows(&self, b: &mut Builder) -> Result<Value, String> {
        let unknown = || "a body that did not look where the functions are".to_string();
        Ok(b.use_var(self.rows.ok_or_else(unknown)?))
    }

    /// Where the site cells are of the function an instruction is of that is
    /// `within` a call `one` has in place, or in the body's own with 0.
    pub(super) fn cells(
        &self,
        b: &mut Builder,
        one: Option<&Spliced>,
        within: u32,
    ) -> Result<Value, String> {
        let Some(call) = within.checked_sub(1) else {
            let unknown = "a body that did not look where its site cells are";
            return Ok(b.use_var(self.cells.ok_or_else(|| unknown.to_string())?));
        };
        let call = one.and_then(|one| one.calls.get(call as usize));
        let func = call
            .ok_or("an instruction of no call in place")?
            .placed
            .func;
        let at = row(func, ROW_SITES).ok_or(TOO_HIGH)?;
        let rows = self.rows(b)?;
        Ok(b.ins().load(ADDRESS, rows, at))
    }
}

/// A call that machine code is about to make ([`Emit::making`]).
struct Making {
    pc: u32,
    next: u32,
    /// The pcs of the calls in place around it, the outermost first.
    around: Vec<u32>,
    /// The pc of the call itself, in the function it is in.
    own: u32,
    /// Where the code goes on behind it.
    join: Block,
    on: Block,
    /// Where the runtime makes it.
    runtimes: Block,
}

/// Why there is no body for a function numbered so high that its row cannot be
/// named in an instruction.
pub(super) const TOO_HIGH: &str = "a function's number is too high for its row";

/// How a body is entered by another one: the function's number, how many
/// registers it takes with those of its calls in place, and how deep those nest.
#[derive(Clone, Copy)]
pub(super) struct Door {
    func: u32,
    arity: u32,
    regs: u32,
    all_regs: u32,
    deep: u32,
    /// How many variables it captures.
    captures: u32,
}

impl Door {
    /// That of function `func`, `f`, whose body has the calls of `one` in place.
    pub(super) fn of(func: u32, f: &BcFunction, one: Option<&Spliced>) -> Door {
        let calls = one.map_or(&[][..], |one| &one.calls);
        // Each comes after the one it is inside of.
        let mut depths: Vec<u32> = Vec::with_capacity(calls.len());
        for call in calls {
            let around = call.placed.within.checked_sub(1);
            let around = around.and_then(|n| depths.get(n as usize).copied());
            depths.push(around.unwrap_or(0) + 1);
        }
        Door {
            func,
            arity: u32::from(f.arity),
            regs: f.reg_count,
            all_regs: one.map_or(f.reg_count, |one| one.f.reg_count.max(f.reg_count)),
            deep: depths.into_iter().max().unwrap_or(0),
            captures: f.upvalues.len() as u32,
        }
    }
}

impl Door {
    /// How many registers the function has, without those of its calls in place.
    pub(super) fn own_registers(&self) -> u32 {
        self.regs
    }

    /// The record of a call of this function: to
    /// `refused` where there is no room for it. It gives the steps that are left.
    pub(super) fn record(
        &self,
        b: &mut Builder,
        ctx: Value,
        r0: Value,
        marks: Value,
        rows: Value,
        refused: Block,
    ) -> Result<Value, String> {
        let top = b.ins().load(ADDRESS, ctx, CTX_TOP);
        let new = b.ins().iadd_imm_s(top, FRAME);
        // Room for the frames too that the runtime may have to make of the calls in
        // place.
        let last = match self.deep {
            0 => new,
            deep => b.ins().iadd_imm_s(new, FRAME * i64::from(deep)),
        };
        let top_end = b.ins().load(ADDRESS, ctx, CTX_TOP_END);
        let fits = b.ins().icmp(IntCC::UnsignedLessThan, last, top_end);
        let (on, has_room) = (b.create_block(), b.create_block());
        b.ins().brif(fits, on, refused);
        b.switch_to_block(on);
        let end = i64::from(self.all_regs) * value::SIZE as i64;
        let end = b.ins().iadd_imm_s(r0, end);
        let regs_end = b.ins().load(ADDRESS, ctx, CTX_REGS_END);
        let fits = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, end, regs_end);
        b.ins().brif(fits, has_room, refused);
        b.switch_to_block(has_room);
        let steps = b.ins().load(types::I64, ctx, CTX_STEPS_LEFT);
        b.ins().store(marks, new, FRAME_MARKS);
        b.ins().store(steps, new, FRAME_ENTERED);
        b.ins().store(new, ctx, CTX_TOP);
        let calls = row(self.func, ROW_CALLS).ok_or(TOO_HIGH)?;
        let so_far = b.ins().load(types::I64, rows, calls);
        let more = b.ins().iadd_imm_s(so_far, 1);
        b.ins().store(more, rows, calls);
        Ok(steps)
    }

    /// The call is over: its record goes, and the caller finds its registers.
    pub(super) fn is_over(b: &mut Builder, ctx: Value, frame: Value) {
        let top = b.ins().load(ADDRESS, ctx, CTX_TOP);
        let callers = b.ins().iadd_imm_s(top, -FRAME);
        b.ins().store(callers, ctx, CTX_TOP);
        b.ins().store(frame, ctx, CTX_FRAME);
        let bits = b.ins().iconst(types::I64, RETURNED as i64);
        b.ins().return_(&[bits]);
    }
}

impl Emit<'_> {
    /// Fill the block a body comes to that another one entered: what
    /// [`CALLED`] asks of it, then on in `first`, which is where it goes on
    /// when the runtime entered it at its first instruction.
    pub(super) fn is_entered(
        &mut self,
        b: &mut Builder,
        door: Door,
        (r0, marks): (Value, Value),
        first: Block,
    ) -> Result<(), String> {
        let refused = b.create_block();
        b.set_cold_block(refused);
        let ctx = b.use_var(self.ctx);
        // Room for the call, and for the frames the runtime may have to make of
        // the ones in place.
        let top = b.ins().load(ADDRESS, ctx, CTX_TOP);
        let new = b.ins().iadd_imm_s(top, FRAME);
        let last = match door.deep {
            0 => new,
            deep => b.ins().iadd_imm_s(new, FRAME * i64::from(deep)),
        };
        let top_end = b.ins().load(ADDRESS, ctx, CTX_TOP_END);
        let fits = b.ins().icmp(IntCC::UnsignedLessThan, last, top_end);
        self.only_if(b, fits, refused);
        let end = b.ins().iadd_imm_s(r0, i64::from(Self::slot(door.all_regs)));
        let regs_end = b.ins().load(ADDRESS, ctx, CTX_REGS_END);
        let fits = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, end, regs_end);
        self.only_if(b, fits, refused);
        // The record, and one call more.
        let steps = b.ins().load(types::I64, ctx, CTX_STEPS_LEFT);
        b.ins().store(marks, new, FRAME_MARKS);
        b.ins().store(steps, new, FRAME_ENTERED);
        b.ins().store(new, ctx, CTX_TOP);
        let calls = row(door.func, ROW_CALLS).ok_or(TOO_HIGH)?;
        let functions = match self.table.rows {
            Some(rows) => b.use_var(rows),
            None => b.ins().load(ADDRESS, ctx, CTX_FUNCTIONS),
        };
        let so_far = b.ins().load(types::I64, functions, calls);
        let more = b.ins().iadd_imm_s(so_far, 1);
        b.ins().store(more, functions, calls);
        b.def_var(self.frame, r0);
        b.def_var(self.steps, steps);
        // Whatever was called there last left values in the registers.
        for r in door.arity..door.regs {
            let (ok, stuck) = (b.create_block(), b.create_block());
            b.set_cold_block(stuck);
            self.let_go(b, 0, r, ok, stuck);
            // The runtime frees what a register holds that has no cell, and none
            // of this function's ever has.
            b.switch_to_block(stuck);
            let bits = b.ins().iconst(types::I64, Stop::Defect(0).bits() as i64);
            b.ins().return_(&[bits]);
            b.switch_to_block(ok);
            self.store(b, r, Opd::Null);
        }
        self.finds_what_it_captured(b, door);
        b.ins().jump(first, &[]);
        b.switch_to_block(refused);
        let bits = b.ins().iconst(types::I64, REFUSED as i64);
        b.ins().return_(&[bits]);
        Ok(())
    }

    /// Where what the function captured lies, for the variables the body reads
    /// or writes: found in the closure, which is in the register below the
    /// function's own, where the caller called it. (A body the VM entered asks
    /// the runtime, since nobody says where the closure is then:
    /// [`Emit::captured`].)
    fn finds_what_it_captured(&mut self, b: &mut Builder, door: Door) {
        let own = |((closure, up), slot): (&(Option<u32>, u32), &Slot)| {
            (closure.is_none() && *up < door.captures).then_some((*up, *slot))
        };
        let wanted: Vec<(u32, Slot)> = self.captured.iter().filter_map(own).collect();
        if wanted.is_empty() {
            return;
        }
        let frame = b.use_var(self.frame);
        let below = value::PAYLOAD as i32 - value::SIZE as i32;
        let closure = b.ins().load(ADDRESS, frame, below);
        // One variable lies in the closure, and several where it says.
        let (all, at) = match door.captures {
            1 => (closure, CAPTURED as i32),
            _ => (b.ins().load(ADDRESS, closure, CAPTURED as i32), 0),
        };
        for (up, slot) in wanted {
            let at = at + Self::slot(up);
            let tag = b.ins().load(types::I8, all, at + value::TAG as i32);
            let payload = b.ins().load(ADDRESS, all, at + value::PAYLOAD as i32);
            let shared =
                b.ins()
                    .icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, tag, i64::from(SHARED));
            let here = b.ins().iadd_imm_s(all, i64::from(at));
            let there = b.ins().iadd_imm_s(payload, SHARED_VALUE as i64);
            let place = b.ins().select(shared, there, here);
            b.ins().stack_store(place, slot, 0);
        }
    }

    /// How many loops the function is in at `pc`, where every way to there says
    /// the same: what the last `steps` before it in its block said.
    fn nest_at(&self, pc: u32) -> Option<u32> {
        if !self.nests {
            return Some(0);
        }
        let from = self.plan.leaders.partition_point(|leader| *leader <= pc);
        let from = self.plan.leaders.get(from.checked_sub(1)?).copied()?;
        let before = self.code.get(from as usize..pc as usize)?;
        // One of a call in place says nothing of this function.
        let own = |d: &&DecodedInstr| d.op == Op::STEPS && self.from(d.pc).within == 0;
        Some(before.iter().flatten().rev().find(own)?.a)
    }

    /// The address of the body that the call `d` enters: from the row of the
    /// function it names, or of the one the value in `R(A)` is of. To `other`
    /// where the runtime has to make the call: there is no body to enter, or
    /// the value is no function of this program that takes these arguments.
    fn body_to_enter(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        other: Block,
    ) -> Result<Value, String> {
        let rows = self.table.rows(b)?;
        let body = match d.op {
            Op::CALLF => {
                let entered = self.flow.entered.get(&d.c);
                let entered = entered.ok_or("a call of what no body can enter")?;
                let at = row(entered.func, ROW_CODE).ok_or(TOO_HIGH)?;
                b.ins().load(ADDRESS, rows, at)
            }
            _ => {
                let is_function = self.tag_is(b, d.a, value::FUNC);
                self.only_if(b, is_function, other);
                let held = self.bits(b, d.a);
                return self.body_of_a_value(b, held, d.b_u, other);
            }
        };
        let is_open = b.ins().icmp_imm_s(IntCC::NotEqual, body, 0);
        self.only_if(b, is_open, other);
        Ok(body)
    }

    /// The address of the body of the function whose block is at `held`, called
    /// with so many arguments: to `other` as in [`Emit::body_to_enter`].
    fn body_of_a_value(
        &mut self,
        b: &mut Builder,
        held: Value,
        arguments: u32,
        other: Block,
    ) -> Result<Value, String> {
        let rows = self.table.rows(b)?;
        let row = b.ins().load(ADDRESS, held, BLOCK_ROW as i32);
        // Zero is no row, and lies as far off as another program's.
        let far = b.ins().isub(row, rows);
        let all = i64::from(self.flow.functions) * i64::from(ROW);
        let ours = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, far, all);
        self.only_if(b, ours, other);
        let arity = b.ins().load(types::I32, row, ROW_ARITY);
        let takes = b
            .ins()
            .icmp_imm_s(IntCC::Equal, arity, i64::from(arguments));
        self.only_if(b, takes, other);
        let body = b.ins().load(ADDRESS, row, ROW_CODE);
        let is_open = b.ins().icmp_imm_s(IntCC::NotEqual, body, 0);
        self.only_if(b, is_open, other);
        Ok(body)
    }

    /// `callf A, B, K`, and `call A, B, 0`: of a function whose body this one
    /// enters, or the runtime where it can not.
    pub(super) fn call_by_itself(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
    ) -> Result<(), String> {
        let call = self.making(b, d)?;
        let of = self.flow.entered.get(&d.c).filter(|_| d.op == Op::CALLF);
        // Nobody knows what a value's function begins with, or has.
        let of = of.map_or((false, true), |of| (of.starts, of.loops));
        let body = self.body_to_enter(b, d, call.runtimes)?;
        self.goes_in(b, &call, body, of, (d.a, None))?;
        self.runtime_makes(b, &call)
    }

    /// `callm A, K, n` and `callm.l A, K, L`, of a name that no value of the
    /// runtime's has a method of: a map's function under that name, called as one
    /// in a register is ([`crate::methods`]).
    ///
    /// **It lies above every register of the function that calls it,** where the
    /// runtime looks for it too: its value first, then the arguments, and then
    /// the registers that are its own alone. What an earlier call left there goes
    /// first. The result moves down to `R(A)`.
    ///
    /// The map's shape and the site's cell say where the function lies, as they
    /// do for a `getfield`. The runtime writes the cell when it makes the call.
    pub(super) fn method_by_itself(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
    ) -> Result<(), String> {
        let (map, args) = methods::call_of(self.f, d).ok_or("no method of a script's")?;
        let call = self.making(b, d)?;
        let above = self.registers_at(d.pc)?;
        let (first, shape) = self.map_view(b, d.pc, map, call.runtimes)?;
        let place = self.field_at(b, d.pc, first, shape, call.runtimes)?;
        let at = place.address(b);
        let tag = b.ins().load(types::I8, at, value::TAG as i32);
        let is_function = b
            .ins()
            .icmp_imm_s(IntCC::Equal, tag, i64::from(value::FUNC));
        self.only_if(b, is_function, call.runtimes);
        let held = b.ins().load(types::I64, at, value::PAYLOAD as i32);
        let body = self.body_of_a_value(b, held, args.len() as u32, call.runtimes)?;
        // The body looks whether there is room for its registers. These are
        // written before that.
        let (frame, ctx) = (b.use_var(self.frame), b.use_var(self.ctx));
        let behind = i64::from(Self::slot(above + 1 + args.len() as u32));
        let end = b.ins().iadd_imm_s(frame, behind);
        let regs_end = b.ins().load(ADDRESS, ctx, CTX_REGS_END);
        let fits = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, end, regs_end);
        self.only_if(b, fits, call.runtimes);
        self.share(b, held);
        self.lies_ready(b, d.pc, above);
        self.takes(b, above, tag, held);
        for (n, arg) in (1..).zip(&args) {
            let (tag, bits) = self.handed_over(b, d.pc, arg)?;
            self.lies_ready(b, d.pc, above + n);
            let frame = b.use_var(self.frame);
            let to = Self::slot(above + n);
            b.ins().store(tag, frame, to + value::TAG as i32);
            if let Some(bits) = bits {
                b.ins().store(bits, frame, to + value::PAYLOAD as i32);
            }
        }
        self.goes_in(b, &call, body, (false, true), (above, Some(d.a)))?;
        self.runtime_makes(b, &call)
    }

    /// The tag and the payload of an operand that a call is given: one holder more
    /// where it owns memory.
    fn handed_over(
        &mut self,
        b: &mut Builder,
        pc: u32,
        operand: &Operand,
    ) -> Result<(Value, Option<Value>), String> {
        let value = match operand {
            Operand::Reg(r) => self.operand(b, pc, u32::from(*r)),
            Operand::Const(k) => {
                let k = u32::from(*k);
                if let Some(Constant::Str(_)) = self.f.constants.get(k as usize) {
                    let bits = self.constant_text(b, k)?;
                    self.share(b, bits);
                    let tag = b.ins().iconst(types::I8, i64::from(value::STR));
                    return Ok((tag, Some(bits)));
                }
                self.konst(b, k)?
            }
        };
        let (tag, bits) = self.tagged(b, value);
        if let (Opd::Reg(_), Some(bits)) = (value, bits) {
            self.share_any(b, tag, bits);
        }
        Ok((tag, bits))
    }

    /// Whoever ran the instruction at `pc` may have called functions, and each left
    /// what it had in its registers. Those lie above the calling function's own,
    /// where calls in place have theirs, and what writes to one of them may take it
    /// for one that holds a number: no instruction puts anything else there. So they
    /// are cleared. (What a `call` leaves, the types know of.)
    pub(super) fn others_ran(&mut self, b: &mut Builder, pc: u32) -> Result<(), String> {
        let d = self.instr(pc)?;
        if self.one.is_none() || matches!(d.op, Op::CALL | Op::CALLF) || !may_run_others(self.f, &d)
        {
            return Ok(());
        }
        for r in self.registers_at(pc)?..self.flow.reg_count {
            self.lies_ready(b, pc, r);
        }
        Ok(())
    }

    /// Register `r`, which is none of the function's own, holds nothing: what an
    /// earlier call left there is let go of.
    fn lies_ready(&mut self, b: &mut Builder, pc: u32, r: u32) {
        let (ok, stuck) = (b.create_block(), b.create_block());
        b.set_cold_block(stuck);
        self.let_go(b, pc, r, ok, stuck);
        // The runtime has to leave a register that carries a cell alone, and a
        // function that calls by itself has none.
        b.switch_to_block(stuck);
        b.ins().jump(ok, &[]);
        b.switch_to_block(ok);
    }

    /// How many registers lie below the ones of whatever the instruction at `pc`
    /// calls above its function's own: those of the function it is of, and in a
    /// call in place those below that.
    fn registers_at(&self, pc: u32) -> Result<u32, String> {
        let Some(one) = self.one else {
            return Ok(self.f.reg_count);
        };
        one.registers_at(pc)
            .ok_or_else(|| format!("no function has pc {pc}"))
    }

    /// What a call that machine code makes needs before it is made. The frame is
    /// whole then, as it is for the runtime: whoever is called may raise what
    /// this function catches.
    fn making(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<Making, String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        // The calls in place around it, which have no frame.
        let around = self.one.map_or(Some(Vec::new()), |one| one.around(pc));
        let around = around.ok_or_else(|| format!("the call at pc {pc} is the runtime's"))?;
        let own = self.from(pc).pc;
        let too_far = around.iter().chain([&own]).any(|pc| *pc > MAX_CALL_PC);
        // A window holds what it is called with, and an operand of a list lies
        // where it is lent from.
        let framed = self.one.is_some_and(|one| !one.framed(pc).is_empty());
        let reads = d.op != Op::CALLM_L && !self.read_there(pc, next).is_empty();
        if too_far || framed || reads {
            return Err(format!("the call at pc {pc} is not the body's own"));
        }
        let join = b.create_block();
        let runtimes = b.create_block();
        b.set_cold_block(runtimes);
        self.sync(b, pc);
        self.flush_steps(b);
        Ok(Making {
            pc,
            next,
            around,
            own,
            join,
            on: self.after.unwrap_or(join),
            runtimes,
        })
    }

    /// Into the body at `body`, whose function `starts` with a `steps` and has
    /// `loops`: the register below its `R(0)` is `below`, where its result goes,
    /// and that moves `to` another one where one is named.
    fn goes_in(
        &mut self,
        b: &mut Builder,
        call: &Making,
        body: Value,
        (starts, loops): (bool, bool),
        (below, to): (u32, Option<u32>),
    ) -> Result<(), String> {
        let (pc, next, on) = (call.pc, call.next, call.on);
        let deep = call.around.len() as i64;
        let ctx = b.use_var(self.ctx);
        if deep != 0 {
            self.has_room_for(b, deep as u32, call.runtimes);
        }
        let nest = self.nest_at(pc);
        if self.nests || deep != 0 {
            let top = b.ins().load(ADDRESS, ctx, CTX_TOP);
            if self.nests {
                let nest = match nest {
                    Some(n) => b.ins().iconst(types::I32, i64::from(n)),
                    None => b.ins().load(types::I32, ctx, CTX_NEST),
                };
                b.ins().store(nest, top, FRAME_NEST);
            }
            let steps = b.use_var(self.steps);
            for (n, pc) in (1..).zip(&call.around) {
                let marks = b.ins().iconst(types::I32, i64::from(NEW | IN_PLACE | pc));
                b.ins().store(marks, top, n * FRAME as i32 + FRAME_MARKS);
                b.ins().store(steps, top, n * FRAME as i32 + FRAME_ENTERED);
            }
            if deep != 0 {
                let last = b.ins().iadd_imm_s(top, deep * FRAME);
                b.ins().store(last, ctx, CTX_TOP);
            }
        }
        if nest != Some(0) && !starts {
            let none = b.ins().iconst(types::I32, 0);
            b.ins().store(none, ctx, CTX_NEST);
        }
        let frame = b.use_var(self.frame);
        let first = i64::from(Self::slot(below + 1));
        let r0 = b.ins().iadd_imm_s(frame, first);
        let how = b.ins().iconst(types::I32, i64::from(CALLED as i32));
        let marks = i64::from((NEW | call.own) as i32);
        let marks = b.ins().iconst(types::I32, marks);
        let args = [ctx, how, r0, marks];
        let given = b.ins().call_indirect(self.body_sig, body, &args)[0];
        // Nothing the caller saw stands: the function may have changed it.
        self.forget_views(b);
        self.may_write(b, pc, next);
        let (back, aside) = (b.create_block(), b.create_block());
        b.set_cold_block(aside);
        let returned = b.ins().icmp_imm_s(IntCC::Equal, given, RETURNED as i64);
        b.ins().brif(returned, back, aside);

        b.switch_to_block(back);
        self.is_back_from(b, deep);
        self.is_in(b, nest, loops);
        let theirs = b.ins().load(ADDRESS, ctx, CTX_FRAME);
        let frame = b.ins().iadd_imm_s(theirs, -first);
        b.def_var(self.frame, frame);
        let steps = b.ins().load(types::I64, ctx, CTX_STEPS_LEFT);
        b.def_var(self.steps, steps);
        if let Some(to) = to {
            self.lies_ready(b, pc, to);
            let (tag, bits) = (self.tag(b, below), self.bits(b, below));
            self.takes(b, to, tag, bits);
            self.store(b, below, Opd::Null);
        }
        self.after_run(b, pc, next, next, on, true)?;

        // It did not get to its return.
        b.switch_to_block(aside);
        let (refused, begun) = (b.create_block(), b.create_block());
        b.set_cold_block(refused);
        b.set_cold_block(begun);
        let is_refused = b.ins().icmp_imm_s(IntCC::Equal, given, REFUSED as i64);
        b.ins().brif(is_refused, refused, begun);
        b.switch_to_block(begun);
        let stop = self.helper(b, HLP_CARRY, self.carry_sig, &[given]);
        self.reload_context(b);
        // Where that is no way on, the stop is one of the call's function. What
        // is lent was given to nobody yet.
        self.says_where(b, pc);
        self.hand_back_with(b, stop, (pc, next), &[(next, on)], Some(on), &[])?;

        b.switch_to_block(refused);
        self.is_back_from(b, deep);
        self.is_in(b, nest, false);
        b.ins().jump(call.runtimes, &[]);
        Ok(())
    }

    /// The runtime makes the call where the body can not.
    fn runtime_makes(&mut self, b: &mut Builder, call: &Making) -> Result<(), String> {
        let (pc, next, on) = (call.pc, call.next, call.on);
        b.switch_to_block(call.runtimes);
        let stop = self.run(b, pc, next);
        self.hand_back(b, stop, pc, next, &[(next, on)], Some(on))?;
        b.switch_to_block(call.join);
        Ok(())
    }

    /// The records of `deep` calls in place are taken away: the context says
    /// where the innermost of them is. (After `carry` the runtime has done it.)
    fn is_back_from(&mut self, b: &mut Builder, deep: i64) {
        if deep != 0 {
            let ctx = b.use_var(self.ctx);
            let last = b.ins().load(ADDRESS, ctx, CTX_TOP);
            let own = b.ins().iadd_imm_s(last, -deep * FRAME);
            b.ins().store(own, ctx, CTX_TOP);
        }
    }

    /// The context says again how many loops this function is in: `nest`, or
    /// what its record has. Where that is none the function that was called has
    /// left it so, unless it has a loop of its own (`loops`).
    fn is_in(&mut self, b: &mut Builder, nest: Option<u32>, loops: bool) {
        if nest == Some(0) && !loops {
            return;
        }
        let ctx = b.use_var(self.ctx);
        let nest = match nest {
            Some(n) => b.ins().iconst(types::I32, i64::from(n)),
            None => {
                let top = b.ins().load(ADDRESS, ctx, CTX_TOP);
                b.ins().load(types::I32, top, FRAME_NEST)
            }
        };
        b.ins().store(nest, ctx, CTX_NEST);
    }

    /// `ret A`: where another body entered this one, the result goes to that
    /// one's register, the one below `R(0)`, and the call is over. Where the VM
    /// did, the return is the VM's.
    pub(super) fn returns(&mut self, b: &mut Builder, d: &DecodedInstr) {
        let (ours, theirs) = (b.create_block(), b.create_block());
        let by_a_body = b
            .ins()
            .icmp_imm_s(IntCC::Equal, self.at, i64::from(CALLED as i32));
        b.ins().brif(by_a_body, ours, theirs);
        b.switch_to_block(theirs);
        self.leave(b, d.pc);

        b.switch_to_block(ours);
        self.deliver_all(b, d.pc);
        let result = self.operand(b, d.pc, d.a);
        let frame = b.use_var(self.frame);
        let (from, to) = (Self::slot(d.a), -(value::SIZE as i32));
        let (tag, payload) = (value::TAG as i32, value::PAYLOAD as i32);
        // What the caller's register held: the function's own value, where it
        // was called through one. A value's two parts are read as wide as they
        // are written: the result often was a moment ago, and what is read wider
        // than that is waited for.
        let had = b.ins().load(types::I8, frame, to + tag);
        let held = b.ins().load(types::I64, frame, to + payload);
        let (kind, bits) = match result {
            Opd::Reg(r) => {
                let given = (self.tag(b, r), Some(self.bits(b, r)));
                // It moves.
                let null = b.ins().iconst(types::I8, i64::from(value::NULL));
                b.ins().store(null, frame, from + tag);
                given
            }
            known => self.tagged(b, known),
        };
        let give = |b: &mut Builder| {
            b.ins().store(kind, frame, to + tag);
            if let Some(bits) = bits {
                b.ins().store(bits, frame, to + payload);
            }
        };
        // It is let go of now, as the VM's own return does. Left in a register
        // of ours, it would live until some other call took that one: a closure
        // that nobody else has holds its variables, and whoever looks for what
        // holds nothing but itself finds it held (cig-script's decision 0027).
        let owns = self.owns(b, had);
        let (aside, last) = (b.create_block(), b.create_block());
        let (gives, over) = (b.create_block(), b.create_block());
        b.set_cold_block(last);
        b.ins().brif(owns, aside, gives);
        b.switch_to_block(aside);
        self.unshare(b, held, last);
        b.ins().jump(gives, &[]);
        b.switch_to_block(gives);
        give(b);
        b.ins().jump(over, &[]);
        // Nobody else has it: the runtime frees it, where the result was. It
        // looks for the function that was called in the register below ours, if
        // it has not looked at this call before. So it is asked once while that
        // still holds it, with nothing to free, and again when the two have
        // changed places.
        b.switch_to_block(last);
        let reg = b.ins().iconst(types::I32, i64::from(d.a));
        self.helper(b, HLP_CLEAR, self.reg_sig, &[reg]);
        b.ins().store(had, frame, from + tag);
        b.ins().store(held, frame, from + payload);
        give(b);
        self.helper(b, HLP_CLEAR, self.reg_sig, &[reg]);
        b.ins().jump(over, &[]);
        b.switch_to_block(over);
        self.flush_steps(b);
        let ctx = b.use_var(self.ctx);
        let top = b.ins().load(ADDRESS, ctx, CTX_TOP);
        let callers = b.ins().iadd_imm_s(top, -FRAME);
        b.ins().store(callers, ctx, CTX_TOP);
        b.ins().store(frame, ctx, CTX_FRAME);
        let bits = b.ins().iconst(types::I64, RETURNED as i64);
        b.ins().return_(&[bits]);
        self.filled = true;
    }

    /// Whether there is room for `deep` calls more, one in the other: `short`
    /// where there may be not.
    pub(super) fn has_room_for(&mut self, b: &mut Builder, deep: u32, short: Block) {
        let ctx = b.use_var(self.ctx);
        let top = b.ins().load(ADDRESS, ctx, CTX_TOP);
        let last = b.ins().iadd_imm_s(top, FRAME * i64::from(deep));
        let end = b.ins().load(ADDRESS, ctx, CTX_TOP_END);
        let fits = b.ins().icmp(IntCC::UnsignedLessThan, last, end);
        self.only_if(b, fits, short);
    }
}
