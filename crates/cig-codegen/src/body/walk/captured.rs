// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Variables that a function shares: with the one it was made in, and with those that are
//! made in it.

use super::*;
use cig_native::layout::OWN_CELL;

impl Walk<'_> {
    /// Where the captured variable `up` lies: found once, in the closure that the
    /// function was called through, or by the runtime where the VM entered the
    /// body.
    fn ask_up(&mut self, b: &mut Builder, pc: u32, n: u32) -> Made<Value> {
        if let Some(known) = self.picture.ups.iter().find(|known| known.up == n) {
            return Ok(known.at);
        }
        let of = self.g.flow.captured(n);
        let at = b.declare_var(ADDRESS);
        let (ask, have, on) = (b.create_block(), b.create_block(), b.create_block());
        b.set_cold_block(ask);
        if b.is_cold() {
            b.set_cold_block(have);
            b.set_cold_block(on);
        }
        let (closure, func) = match of.closure {
            None => (b.use_var(self.closure), self.g.func),
            // A call in place has its closure in a register.
            Some(r) => (self.as_one(b, pc, r, value::FUNC)?, self.g.function_at(pc)),
        };
        let nobody = b.ins().icmp_imm_s(IntCC::Equal, closure, 0);
        b.ins().brif(nobody, ask, have);
        b.switch_to_block(have);
        // One variable lies in the closure, and several where it says.
        let captured = block::CAPTURED as i32;
        let (all, own) = match (self.g.captures)(func) {
            1 => (closure, captured),
            _ => (b.ins().load(ADDRESS, closure, captured), 0),
        };
        let own = own + Self::slot(of.up);
        let here = b.ins().iadd_imm_s(all, i64::from(own));
        let place = match self.g.reach.is_shared(func, of.up) {
            false => here,
            true => {
                let tag = b.ins().load(types::I8, all, own + TAG);
                let payload = b.ins().load(ADDRESS, all, own + PAYLOAD);
                let shared = b.ins().icmp_imm_s(
                    IntCC::UnsignedGreaterThanOrEqual,
                    tag,
                    i64::from(block::SHARED),
                );
                let there = b.ins().iadd_imm_s(payload, block::SHARED_VALUE as i64);
                b.ins().select(shared, there, here)
            }
        };
        b.def_var(at, place);
        b.ins().jump(on, &[]);
        b.switch_to_block(ask);
        let place = match of.closure {
            None => self.seldom(b, HLP_CAPTURED, of.up, ADDRESS),
            Some(_) => b.ins().iconst(ADDRESS, 0),
        };
        let none = b.ins().icmp_imm_s(IntCC::Equal, place, 0);
        self.leave_if(b, none, pc, false);
        b.def_var(at, place);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let at = b.use_var(at);
        self.picture.ups.push(Up {
            up: n,
            at,
            holds: Holds::Nobody,
        });
        Ok(at)
    }

    /// The function and the number in it that the captured variable `n` is of,
    /// which the instruction at `pc` names.
    fn up_of(&self, pc: u32, n: u32) -> (u32, u32) {
        let of = self.g.flow.captured(n);
        match of.closure {
            None => (self.g.func, of.up),
            Some(_) => (self.g.function_at(pc), of.up),
        }
    }

    pub(super) fn getup(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let at = self.ask_up(b, d.pc, d.b_u)?;
        self.gets_variable(b, d, d.b_u, at);
        Ok(())
    }

    /// `mov R, r`, where `r` carries a cell.
    pub(super) fn gets_shared(&mut self, b: &mut Builder, d: &DecodedInstr) {
        let at = self.ask_cell(b, d.pc, d.b_u);
        self.gets_variable(b, d, OWN_CELL | d.b_u, at);
    }

    /// The instruction `d` puts what the variable `up` holds, which lies at `at`, in its
    /// register.
    fn gets_variable(&mut self, b: &mut Builder, d: &DecodedInstr, up: u32, at: Value) {
        let (pc, next) = (d.pc, d.pc + d.width);
        let likely = self.g.leaves(pc);
        let known = self.picture.ups.iter().find(|known| known.up == up);
        let holds = known.map_or(Holds::Nobody, |known| known.holds);
        self.audit_holds(b, at, holds);
        let what = match holds {
            Holds::This(what) => what,
            holds => {
                let what = self.read(b, pc, at, likely, holds);
                if let (What::Any(tag, _), true) = (what, up & OWN_CELL == 0) {
                    // One that is shared after all is no value.
                    let shared = b.ins().icmp_imm_s(
                        IntCC::UnsignedGreaterThanOrEqual,
                        tag,
                        i64::from(block::SHARED),
                    );
                    self.leave_if(b, shared, pc, true);
                }
                what
            }
        };
        for known in &mut self.picture.ups {
            if known.up == up {
                known.holds = Holds::This(what);
            }
        }
        self.set(b, next, d.a, what, likely);
    }

    /// The variable `up` was written, and holds `holds`. Another may be the same one, in a
    /// call in place: nobody knows what that has.
    fn up_holds(&mut self, up: u32, holds: Holds) {
        let of = |up: u32| self.g.flow.captured(up);
        // What a call in place captured may be a variable of the function's own.
        let is_own = |up: u32| up & OWN_CELL != 0;
        let may_be = |own: u32, other: u32| is_own(own) && of(other).closure.is_some();
        for known in &mut self.picture.ups {
            let other = known.up;
            if other == up {
                known.holds = holds;
            } else if of(other).same == of(up).same || may_be(up, other) || may_be(other, up) {
                known.holds = Holds::Nobody;
            }
        }
    }

    /// Nobody has asked yet where the cells' values lie. Whoever enters the body begins so:
    /// it may have been left and entered again, and the cells may be others by then.
    pub(super) fn begin_with_no_cell(&mut self, b: &mut Builder) {
        let code = self.g.code.iter().flatten();
        let own = code.filter(|d| self.g.flow.shares.contains(&d.pc));
        let own = own.flat_map(|d| [d.a, d.b_u]);
        let own: BTreeSet<u32> = own.filter(|r| self.is_shared(*r)).collect();
        if own.is_empty() {
            return;
        }
        let none = b.ins().iconst(ADDRESS, 0);
        for r in own {
            let at = b.declare_var(ADDRESS);
            b.def_var(at, none);
            self.own_cells.insert(r, at);
        }
    }

    /// Where the value lies of the cell that register `r` carries. The runtime says it once
    /// for each cell: it stays where it is for as long as the register carries it. A turn of
    /// a loop finds what the one before it asked for.
    pub(super) fn ask_cell(&mut self, b: &mut Builder, pc: u32, r: u32) -> Value {
        let up = OWN_CELL | r;
        if let Some(known) = self.picture.ups.iter().find(|known| known.up == up) {
            let at = known.at;
            self.is_its_cell(b, up, at);
            return at;
        }
        let var = self.own_cells[&r];
        let (ask, on) = (b.create_block(), b.create_block());
        b.set_cold_block(ask);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        let at = b.use_var(var);
        let is_known = b.ins().icmp_imm_s(IntCC::NotEqual, at, 0);
        b.ins().brif(is_known, on, ask);
        b.switch_to_block(ask);
        let at = self.seldom(b, HLP_CAPTURED, up, ADDRESS);
        // It carries none: its value lies in its place then, for the interpreter.
        let none = b.ins().icmp_imm_s(IntCC::Equal, at, 0);
        self.leave_if(b, none, pc, true);
        b.def_var(var, at);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let at = b.use_var(var);
        self.is_its_cell(b, up, at);
        self.picture.ups.push(Up {
            up,
            at,
            holds: Holds::Nobody,
        });
        at
    }

    /// `mov r, R`, where `r` carries a cell. Unlike one that was captured the runtime has
    /// nothing to remember of it, whatever it gets.
    pub(super) fn puts_shared(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        self.look_if_unseen(b, d.b_u)?;
        let what = self.what(d.b_u)?;
        let (up, at) = (OWN_CELL | d.a, self.ask_cell(b, d.pc, d.a));
        let known = self.picture.ups.iter().find(|known| known.up == up);
        let had = known.map_or(Older::Unknown, |known| self.older(known.holds));
        self.replaces(b, d, (at, had), what, (Some(d.b_u), None));
        self.up_holds(up, Holds::This(what));
        Ok(())
    }

    /// The interpreter ran the instructions at `ran`. A cell that one of them wrote holds
    /// something else, and a register that got another cell, or lost the one it had, has to
    /// be asked for it again.
    pub(super) fn cells_were_run(&mut self, b: &mut Builder, ran: &BTreeSet<u32>) {
        let own = ran.iter().filter_map(|pc| self.g.code.get(*pc as usize));
        let own: Vec<DecodedInstr> = own.flatten().copied().collect();
        for d in own {
            for (r, _) in typed::writes(&d).regs {
                if !self.is_shared(r) {
                    continue;
                }
                let up = OWN_CELL | r;
                self.up_holds(up, Holds::Nobody);
                if d.op != Op::MOV {
                    self.picture.ups.retain(|known| known.up != up);
                    if let Some(var) = self.own_cells.get(&r) {
                        let none = b.ins().iconst(ADDRESS, 0);
                        b.def_var(*var, none);
                    }
                }
            }
        }
    }

    /// A captured variable gets a value. The runtime remembers one that gets its
    /// first list, map or function, which may lead back to it (cig-script's decision
    /// 0027).
    pub(super) fn setup(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (func, up) = self.up_of(d.pc, d.a);
        let (gets, likely) = (self.kinds_of(Of::Reg(d.b_u))?, self.g.reach.up(func, up));
        let numbers = Kinds::INT.or(Kinds::FLOAT);
        if may_own(likely) && !likely.may_be(numbers) || !gets.may_be(numbers.or(Kinds::BOOL)) {
            self.by_the_runtime(b, d)?;
            self.up_holds(d.a, Holds::Nobody);
            return Ok(());
        }
        self.look_if_unseen(b, d.b_u)?;
        let what = self.what(d.b_u)?;
        let at = self.ask_up(b, d.pc, d.a)?;
        if !what.is_plain() {
            self.gets_any(b, d, at, what);
            self.up_holds(d.a, Holds::Nobody);
            return Ok(());
        }
        let known = self.picture.ups.iter().find(|known| known.up == d.a);
        let had = known.map_or(Older::Unknown, |known| self.older(known.holds));
        self.replaces(b, d, (at, had), what, (None, None));
        self.up_holds(d.a, Holds::This(what));
        Ok(())
    }

    /// The variable at `at` gets `what`, which may be of any kind. The runtime writes
    /// it where that owns memory, or what lies there does.
    fn gets_any(&mut self, b: &mut Builder, d: &DecodedInstr, at: Value, what: What) {
        let (tag, bits) = self.parts(b, what);
        let had = b.ins().load(types::I8, at, TAG);
        let either = b.ins().bor(tag, had);
        let owns = Self::owns(b, either);
        let [aside, plain, done] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(aside);
        if b.is_cold() {
            b.set_cold_block(plain);
            b.set_cold_block(done);
        }
        b.ins().brif(owns, aside, plain);
        b.switch_to_block(aside);
        let (was, next) = (self.picture.clone(), d.pc + d.width);
        self.done_aside(b, d);
        self.lend_again(b, next, &was);
        b.ins().jump(done, &[]);
        self.picture = was;
        b.switch_to_block(plain);
        b.ins().store(tag, at, TAG);
        b.ins().store(bits, at, PAYLOAD);
        b.ins().jump(done, &[]);
        b.switch_to_block(done);
    }
}
