// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The ways into a body: from the VM at a block, and from another body or the VM at the
//! start of the function.

use super::*;

impl Walk<'_> {
    pub(super) fn enter(&mut self, b: &mut Builder, params: &[Value], rows: Value) -> Made<()> {
        // Bodies enter it, which is the way that runs then. If none does, the VM's is.
        let door = self
            .g
            .door
            .filter(|_| self.g.plan.resumes.first() == Some(&0));
        let (called, entered) = (b.create_block(), b.create_block());
        b.set_cold_block(match door {
            Some(_) => entered,
            None => called,
        });
        // One comparison says that the function is called, and with what it expects.
        let expected = self.expected_arguments(door.is_some());
        let (mut asked, mut is) = (CALLED, CALLED);
        for (at, tag) in (0..).step_by(8).zip(&expected) {
            if let Some(tag) = tag {
                asked |= 0xFF << at;
                is |= u32::from(*tag) << at;
            }
        }
        let refused = b.create_block();
        b.set_cold_block(refused);
        if asked == CALLED {
            let is_called = b.ins().icmp_imm_s(IntCC::SignedLessThan, self.at, 0);
            b.ins().brif(is_called, called, entered);
        } else {
            // Of an argument that the function doesn't take nobody says anything but null.
            let all = expected.iter().all(Option::is_some);
            let its = match all {
                true => self.at,
                false => {
                    let asked = b.ins().iconst(types::I32, i64::from(asked as i32));
                    b.ins().band(self.at, asked)
                }
            };
            let other = b.create_block();
            b.set_cold_block(other);
            let is_so = b.ins().icmp_imm_s(IntCC::Equal, its, i64::from(is as i32));
            b.ins().brif(is_so, called, other);
            // Something else came than was expected. The VM makes that call.
            b.switch_to_block(other);
            let is_called = b.ins().icmp_imm_s(IntCC::SignedLessThan, self.at, 0);
            b.ins().brif(is_called, refused, entered);
        }
        b.switch_to_block(refused);
        let bits = b.ins().iconst(types::I64, REFUSED as i64);
        called::comes_back(b, bits);

        b.switch_to_block(entered);
        let defect = b.create_block();
        b.set_cold_block(defect);
        let landings: Vec<Block> = self
            .g
            .plan
            .resumes
            .iter()
            .map(|_| b.create_block())
            .collect();
        b.ins().br_table(self.at, defect, &landings);
        b.switch_to_block(defect);
        let bits = b.ins().iconst(types::I64, Stop::Defect(0).bits() as i64);
        called::comes_back(b, bits);
        let own = match self.g.one {
            Some(one) => one.own_registers(),
            None => self.g.flow.reg_count,
        };
        self.unseen = true;
        for (pc, landing) in self.g.plan.resumes.iter().zip(&landings) {
            // An error leads to a catch, with nothing known. It goes on in the second
            // versions, so that what stands behind the `try` knows what it knows without
            // one.
            let mut handlers = self.g.flow.handler_entries.iter();
            let is_a_catch = handlers.any(|h| [h.handler_pc, h.finally_pc].contains(pc));
            if door.is_some() || is_a_catch {
                b.set_cold_block(*landing);
            }
            b.switch_to_block(*landing);
            let frame = b.ins().load(ADDRESS, params[0], CTX_FRAME);
            b.def_var(self.frame, frame);
            let steps = b.ins().load(types::I64, params[0], CTX_STEPS_LEFT);
            b.def_var(self.steps, steps);
            let none = b.ins().iconst(ADDRESS, 0);
            b.def_var(self.closure, none);
            // The VM leaves what it had in registers that nobody reads again. Where the
            // function begins that is an argument alone, and those of calls in place
            // have nothing. The runtime clears them, with nobody asked before: this is run
            // once where the VM comes in, and there are many such ways, each with nearly all
            // of the function's registers. A question and an answer for each of them were a
            // third of what is made of a long top level.
            let had = match *pc {
                0 => u32::from(self.g.f.arity),
                _ => own,
            };
            let left: Vec<u32> = (0..had).filter(|r| !self.is_live(*pc, *r)).collect();
            self.give_up(b, &left);
            for r in 0..self.g.flow.reg_count {
                self.picture.regs[r as usize] = match self.is_live(*pc, r) {
                    true => Reg::found(self.starts(*pc, r)),
                    false => Reg::DEAD,
                };
            }
            // Where bodies call it, the runtime calls it as they do, and comes in here with
            // what the body refused: arguments that nobody expected.
            if *pc == 0 && door.is_some() {
                self.guessed_wrong(b, 0);
                continue;
            }
            self.is_aside = is_a_catch;
            self.go(b, *pc)?;
            self.is_aside = false;
        }
        self.unseen = false;

        // By another body.
        b.switch_to_block(called);
        match door {
            Some(door) => self.is_called(b, (door, refused), params, rows, &expected),
            None => {
                b.ins().jump(refused, &[]);
                Ok(())
            }
        }
    }

    /// The tag that each of the first arguments is expected to have where another body
    /// calls the function: one that is read, and is of one kind as far as anybody can say.
    fn expected_arguments(&self, is_called: bool) -> Vec<Option<u8>> {
        let takes = (0..u32::from(self.g.f.arity)).take(ARGUMENTS);
        let kinds = |r: u32| tag_of(self.g.reach.parameter(self.g.func, r));
        let expected = takes.map(|r| kinds(r).filter(|_| is_called && self.is_live(0, r)));
        expected.collect()
    }

    /// Another body calls the function, with arguments of these tags as far as that is
    /// known: a record, one call more, and its registers as it finds them. The first
    /// arguments are lent it for as long as it runs, and are in no register's place.
    fn is_called(
        &mut self,
        b: &mut Builder,
        (door, no): (Door, Block),
        params: &[Value],
        rows: Value,
        tags: &[Option<u8>],
    ) -> Made<()> {
        let (how, r0) = (params[1], params[2]);
        let steps = door.record(b, params[0], r0, how, rows, no)?;
        b.def_var(self.frame, r0);
        b.def_var(self.steps, steps);
        if (self.g.captures)(self.g.func) != 0 {
            let closure = Door::closure(b, params[0], r0, how);
            b.def_var(self.closure, closure);
        }
        let arity = u32::from(self.g.f.arity);
        for r in 0..self.g.flow.reg_count {
            let kinds = || self.g.reach.parameter(self.g.func, r);
            self.picture.regs[r as usize] = match tags.get(r as usize) {
                Some(_) if !self.is_live(0, r) => Reg::DEAD,
                Some(tag) => {
                    let bits = params[called::WORDS + r as usize];
                    let what = match tag {
                        Some(tag) => What::of(*tag, narrowed(b, *tag, bits)),
                        None => What::Any(called::tag_of_argument(b, how, r), bits),
                    };
                    Reg {
                        what,
                        stored: false,
                        owns: false,
                        by: By::Always,
                        ..Reg::found(kinds())
                    }
                }
                None if r < arity => Reg::found(kinds()),
                None if r < door.own_registers() => Reg::NULL,
                // Those of the calls in place. Whoever was called there before has left
                // nothing.
                None => Reg::DEAD,
            };
        }
        self.picture.called = true;
        self.go(b, 0)
    }

    /// Nothing that owns memory lies in the places of these registers after this,
    /// which nobody reads: one question for all.
    pub(super) fn clean(&mut self, b: &mut Builder, regs: Vec<u32>) {
        let cold = b.is_cold();
        self.where_any_owns(b, &regs, |w, b| {
            if cold {
                w.give_up(b, &regs);
            } else {
                for r in &regs {
                    w.let_lie_go(b, *r);
                }
            }
        });
    }

    /// Where something that owns memory lies in the place of any of these registers,
    /// `then` runs, in a block that seldom does. One question for all of them.
    pub(super) fn where_any_owns(
        &mut self,
        b: &mut Builder,
        regs: &[u32],
        then: impl FnOnce(&mut Self, &mut Builder),
    ) {
        let frame = b.use_var(self.frame);
        let mut all: Option<Value> = None;
        for r in regs {
            let tag = b.ins().load(types::I8, frame, Self::slot(*r) + TAG);
            all = Some(match all {
                None => tag,
                Some(so_far) => b.ins().bor(so_far, tag),
            });
        }
        let Some(all) = all else { return };
        let owns = b.ins().icmp_imm_s(
            IntCC::UnsignedGreaterThanOrEqual,
            all,
            i64::from(value::OWNS),
        );
        let (aside, on, cold) = (b.create_block(), b.create_block(), b.is_cold());
        b.set_cold_block(aside);
        if cold {
            b.set_cold_block(on);
        }
        b.ins().brif(owns, aside, on);
        b.switch_to_block(aside);
        then(self, b);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
    }

    /// What lies in the register's place is let go of, in a block that seldom runs.
    /// Nothing that anybody was lent hangs on it.
    ///
    /// Mostly somebody else has it, and then one holder less is all there is to it. A road
    /// that leaves the body is run once in a while, and there are very many of them: there
    /// the runtime is asked for that too, which is the least code.
    pub(super) fn let_lie_go(&mut self, b: &mut Builder, r: u32) {
        let frame = b.use_var(self.frame);
        let tag = b.ins().load(types::I8, frame, Self::slot(r) + TAG);
        let owns = Self::owns(b, tag);
        let (has, on) = (b.create_block(), b.create_block());
        b.set_cold_block(has);
        b.set_cold_block(on);
        b.ins().brif(owns, has, on);
        b.switch_to_block(has);
        if !self.leaves {
            let (others, last) = (b.create_block(), b.create_block());
            b.set_cold_block(others);
            b.set_cold_block(last);
            let at = b.ins().load(types::I64, frame, Self::slot(r) + PAYLOAD);
            let holders = b.ins().load(types::I64, at, COUNT);
            let alone = b.ins().icmp_imm_s(IntCC::Equal, holders, 1);
            b.ins().brif(alone, last, others);
            b.switch_to_block(others);
            let less = b.ins().iadd_imm_s(holders, -1);
            b.ins().store(less, at, COUNT);
            self.is_empty_now(b, r);
            b.ins().jump(on, &[]);
            b.switch_to_block(last);
        }
        let often = !self.leaves && self.picture.regs[r as usize].is_new;
        self.gives_up(b, (r, 1), often);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
    }

    pub(super) fn slot(r: u32) -> i32 {
        (r as usize * value::SIZE) as i32
    }

    /// The kinds that register `r` is expected to be of where the block at `pc`
    /// begins.
    pub(super) fn starts(&self, pc: u32, r: u32) -> Kinds {
        let kinds = self.known_to_start(pc, r);
        match kinds == Kinds::default() {
            true => self.ever.get(r as usize).copied().unwrap_or(Kinds::ANY),
            false => kinds,
        }
    }

    /// The same where the function that the block is of says it, and none at all
    /// where not.
    fn known_to_start(&self, pc: u32, r: u32) -> Kinds {
        let ty = self.g.types.before(pc).get(r as usize).copied();
        if let Some(kinds) = ty.and_then(kinds_of_type) {
            return kinds;
        }
        let at = self.g.at(pc);
        let own = match (at.within.checked_sub(1), self.g.one) {
            (Some(call), Some(one)) => {
                let first = one.first(call as usize);
                first.and_then(|first| r.checked_sub(first))
            }
            _ => Some(r),
        };
        let func = self.g.function_at(pc);
        own.map_or(Kinds::default(), |own| {
            self.g.reach.starts(func, at.pc, own)
        })
    }

    /// The kinds that register `r` is expected to be of at `pc`, where these ways
    /// come together, and what a turn writes to it.
    pub(super) fn meets(&self, pc: u32, r: u32, ways: &[&Way], written: Kinds) -> Kinds {
        let kinds = match self.known_to_start(pc, r) {
            kinds if kinds != Kinds::default() => kinds,
            _ => ways.iter().fold(written, |all, way| {
                let reg = way.picture.regs[r as usize];
                all.or(reg.what.tag().map_or(reg.likely, kinds_with))
            }),
        };
        match tag_of(kinds) {
            Some(_) => kinds,
            None => narrower(kinds, self.read_next_as(pc, r)),
        }
    }

    /// What the next instruction behind `pc` that reads register `r` has seen in it,
    /// as the code lies there. Nothing where another value is written first.
    fn read_next_as(&self, pc: u32, r: u32) -> Kinds {
        for d in self.g.code.iter().skip(pc as usize).flatten() {
            let seen = self.g.seen(d).into_iter().find(|(of, _)| *of == r);
            if let Some((_, kinds)) = seen {
                return kinds;
            }
            if typed::writes(d).regs.iter().any(|(of, _)| *of == r) {
                break;
            }
        }
        Kinds::default()
    }

    /// Whether anybody reads register `r` from `pc` on, before it is written. One that may
    /// carry a cell is always read ([`Walk::is_shared`]).
    pub(super) fn is_live(&self, pc: u32, r: u32) -> bool {
        let is_read = self.g.live.before(pc, r) || self.due.contains(&(pc, r));
        r < self.g.flow.reg_count && (is_read || self.is_shared(r))
    }

    /// Whether register `r` may carry a cell: a variable that the function shares with one
    /// inside it. The value lies in the cell, and is read and written there
    /// ([`Walk::ask_cell`]). Whatever lies in the register's place is older, and for machine
    /// code it's there all through the function: never looked at, written or let go of.
    pub(super) fn is_shared(&self, r: u32) -> bool {
        self.g.flow.cells.contains(&r)
    }
}
