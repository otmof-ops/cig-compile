// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What is asked of the runtime, and how the code goes on behind it.

use super::*;

impl Walk<'_> {
    /// Call a helper that takes a number, where the call is seldom made.
    pub(super) fn seldom(&mut self, b: &mut Builder, at: i32, n: u32, gives: Type) -> Value {
        self.is_innermost(b);
        let what = keeper::what(b, at as usize, n);
        let ctx = b.use_var(self.ctx);
        b.ins().call(self.keeper, &[ctx, what]);
        b.ins().load(gives, ctx, CTX_LEFT)
    }

    /// There is no body: a run that came here would go wrong. Where none does, that is no
    /// reason ([`Picture::is_over`]).
    pub(super) fn refuses(&mut self, why: String) {
        if !self.picture.is_over {
            self.broken = Some(why);
        }
    }

    /// The context says that the body's record is the innermost, for the helper that is asked
    /// next. Nobody moves it where a function is called or returns, and one that was called may
    /// have said it of its own. So a body says it once in each block that asks for something,
    /// but where every way there has said it ([`Picture::innermost`]).
    pub(super) fn is_innermost(&mut self, b: &mut Builder) {
        let here = b.current_block();
        if self.picture.innermost || self.said_in == here {
            return self.is_innermost_still(b);
        }
        let (ctx, own) = (b.use_var(self.ctx), b.use_var(self.record));
        b.ins().store(own, ctx, called::CTX_TOP);
        self.said_in = here;
    }

    /// Everything the runtime may look at is as the bytecode would have it at
    /// `pc`: the registers that are read again, and in the context how many steps are left and
    /// whose record is the innermost.
    pub(super) fn whole(&mut self, b: &mut Builder, pc: u32) {
        self.registers_whole(b, pc);
        let (ctx, left) = (b.use_var(self.ctx), self.left_from_here(b));
        b.ins().store(left, ctx, CTX_STEPS_LEFT);
        self.is_innermost(b);
    }

    /// The same where the body leaves at `pc`. It gives back how many steps are left.
    pub(super) fn leaves_whole(&mut self, b: &mut Builder, pc: u32) {
        self.registers_whole(b, pc);
        let left = self.left_from_here(b);
        b.def_var(self.steps, left);
    }

    /// The steps that are left, with those that were taken for what is still to come.
    fn left_from_here(&mut self, b: &mut Builder) -> Value {
        let left = b.use_var(self.steps);
        match self.picture.ahead {
            0 => left,
            n => b.ins().iadd_imm_s(left, n),
        }
    }

    /// The registers that are read again have in their places what the bytecode would have there
    /// at `pc`.
    fn registers_whole(&mut self, b: &mut Builder, pc: u32) {
        // Between two calls that a builtin makes there is nothing that the runtime could go on
        // with. No body has a way out there: a function where one were is made without a walk.
        if self.g.is_sealed(pc) {
            self.refuses(format!(
                "the body leaves at {pc}, between two calls of a walk"
            ));
        }
        self.audit(b, pc);
        self.count_the_unheld(b);
        self.write_the_unwritten(b, &[]);
        if b.is_cold() {
            self.settle(b, pc);
        }
        let read = (0..self.g.flow.reg_count).filter(|r| self.is_live(pc, *r));
        let read: Vec<u32> = read.collect();
        if let Some(r) = read
            .iter()
            .find(|r| self.picture.regs[**r as usize].what == What::Dead)
        {
            let r = *r;
            self.refuses(format!("R{r} is read from {pc} on, and nowhere"));
        }
        self.store_all(b, pc, read);
    }

    /// The body leaves here, and the bytecode goes on at `pc`. A `cough` there is an error
    /// like any other: where it's caught, the runtime counts it.
    pub(super) fn leave(&mut self, b: &mut Builder, pc: u32) {
        self.leaves_whole(b, pc);
        let d = self.g.code.get(pc as usize).copied().flatten();
        if d.is_some_and(|d| self.g.flow.only_raises(&d)) && self.g.flow.catches(pc) {
            self.counts(b);
        }
        self.stops(b, Stop::At, pc);
        self.filled = true;
    }

    /// The body returns a stop at `pc`, with the frame whole.
    pub(super) fn stops(&mut self, b: &mut Builder, stop: fn(u32) -> Stop, pc: u32) {
        if stop(pc) == Stop::At(pc) {
            // The bytecode has every argument in the register that the call has it
            // in.
            let due = self.g.one.map_or(&[][..], |one| one.due(pc)).to_vec();
            self.give(b, pc, &due);
        }
        let own = self.says_where(b, pc);
        let bits = b.ins().iconst(types::I64, stop(own).bits() as i64);
        match stop(pc) == Stop::At(pc) {
            true => self.leaves_with(b, pc, bits),
            false => self.comes_back(b, bits),
        }
    }

    /// The context says which call in place the body is in at `pc`, if it is in
    /// one: the pc of the function that is of.
    pub(super) fn says_where(&mut self, b: &mut Builder, pc: u32) -> u32 {
        let at = self.g.at(pc);
        if at.within != 0 {
            let ctx = b.use_var(self.ctx);
            let within = b.ins().iconst(types::I32, i64::from(at.within));
            b.ins().store(within, ctx, CTX_WITHIN);
        }
        at.pc
    }

    /// The context says that the body is in its own function again, behind a helper
    /// that ran something at `pc`.
    pub(super) fn is_outside(&mut self, b: &mut Builder, pc: u32) {
        if self.g.at(pc).within != 0 {
            let ctx = b.use_var(self.ctx);
            let none = b.ins().iconst(types::I32, 0);
            b.ins().store(none, ctx, CTX_WITHIN);
        }
    }

    /// Where the runtime stands, in the function that the instruction at `from` is
    /// of, when the code goes on at `to`.
    pub(super) fn stands_at(&self, from: u32, to: u32) -> u32 {
        self.g.one.map_or(to, |one| one.stands_at(from, to))
    }

    /// The arguments and closures that a frame of the call has to have where the
    /// runtime runs an instruction from `from` to `to`.
    pub(super) fn given_there(&self, from: u32, to: u32) -> Vec<crate::splice::Lent> {
        let mut given = Vec::new();
        if let Some(one) = self.g.one {
            let read = (from..to).flat_map(|pc| one.read(pc));
            for lent in read.chain(one.framed(from)) {
                if !given.contains(lent) {
                    given.push(*lent);
                }
            }
        }
        given
    }

    /// The runtime is about to run the instructions from `from` to `to`. What they read
    /// that a call in place was lent has to lie where that call has it, for the runtime
    /// knows nothing of a loan. A function where it doesn't is refused, as is one whose
    /// way out misses a register.
    pub(super) fn has_what_they_read(&mut self, from: u32, to: u32) {
        for lent in self.given_there(from, to) {
            let has = &self.picture.regs[lent.to as usize];
            if has.what == What::Dead || !has.stored {
                let r = lent.to;
                self.refuses(format!("the runtime reads R{r} at {from}, which was lent"));
            }
        }
    }

    /// Each of these gets a copy of its own, where the call has it.
    pub(super) fn give(&mut self, b: &mut Builder, pc: u32, given: &[crate::splice::Lent]) {
        for lent in given {
            let from = self.picture.regs[lent.from as usize];
            let what = match from.what {
                What::Unseen => match self.look(b, lent.from) {
                    Ok((tag, bits)) => What::Any(tag, bits),
                    Err(_) => What::Dead,
                },
                what => what,
            };
            if what == What::Dead {
                self.refuses(format!("what R{} lent is gone at {pc}", lent.from));
                continue;
            }
            let to = &mut self.picture.regs[lent.to as usize];
            *to = Reg {
                what,
                stored: false,
                owns: to.owns,
                ..Reg::DEAD
            };
            self.store(b, pc, lent.to);
        }
    }

    /// The runtime stopped in the instruction at `pc` or somewhere behind it, and the
    /// bytecode goes on from there: a call in place finds in its registers what it was
    /// lent, but for what was `given` before. The frame is whole.
    pub(super) fn stops_there(
        &mut self,
        b: &mut Builder,
        pc: u32,
        given: &[crate::splice::Lent],
        stop: Value,
    ) {
        let due = self.g.one.map_or(&[][..], |one| one.due(pc)).to_vec();
        for lent in due.into_iter().filter(|lent| !given.contains(lent)) {
            let to = b.ins().iconst(types::I32, i64::from(lent.to));
            let from = b.ins().iconst(types::I32, i64::from(lent.from));
            self.helper(b, HLP_COPY, self.two_sig, &[to, from]);
        }
        // The runtime has counted, and said there how many steps are left.
        let ctx = b.use_var(self.ctx);
        let left = b.ins().load(types::I64, ctx, CTX_STEPS_LEFT);
        b.def_var(self.steps, left);
        self.comes_back(b, stop);
    }

    /// Nobody reads them any more, and what each was given lies in its place still.
    pub(super) fn took_back(&mut self, given: &[crate::splice::Lent]) {
        for lent in given {
            self.picture.regs[lent.to as usize] = Reg::LEFT;
        }
    }

    /// The steps that are left are what the context says. Those of what is
    /// still to come in the block are taken again, or the body leaves at `next`.
    fn take_the_steps(&mut self, b: &mut Builder, next: u32) {
        let ctx = b.use_var(self.ctx);
        let mut left = b.ins().load(types::I64, ctx, CTX_STEPS_LEFT);
        let ahead = self.picture.ahead;
        if ahead != 0 {
            left = b.ins().iadd_imm_s(left, -ahead);
        }
        b.def_var(self.steps, left);
        self.still_has_steps(b, next);
    }

    /// A function of the runtime's, at `at` in its table.
    pub(super) fn helper(&mut self, b: &mut Builder, at: i32, sig: Sig, args: &[Value]) -> Value {
        self.is_innermost(b);
        let gave = self.asks_on(b, at, sig, args)[0];
        self.is_innermost_still(b);
        gave
    }

    /// The same where another record is the innermost: that of a call which didn't get to its
    /// return.
    pub(super) fn asks_on(
        &mut self,
        b: &mut Builder,
        at: i32,
        sig: Sig,
        args: &[Value],
    ) -> Vec<Value> {
        let ctx = b.use_var(self.ctx);
        let helpers = b.ins().load(ADDRESS, ctx, CTX_HELPERS);
        let f = b.ins().load(ADDRESS, helpers, at);
        let all = [&[ctx], args].concat();
        b.ins().call_indirect(sig, f, &all)
    }

    /// The same of one that gives two words.
    pub(super) fn helper_of_two(
        &mut self,
        b: &mut Builder,
        at: i32,
        sig: Sig,
        args: &[Value],
    ) -> (Value, Value) {
        self.is_innermost(b);
        let gave = self.asks_on(b, at, sig, args);
        self.is_innermost_still(b);
        (gave[0], gave[1])
    }

    /// The same of one that gives nothing.
    pub(super) fn helper_of_none(&mut self, b: &mut Builder, at: i32, sig: Sig, args: &[Value]) {
        self.is_innermost(b);
        self.asks_on(b, at, sig, args);
        self.is_innermost_still(b);
    }

    /// The interpreter runs from `from` while it is in front of `to`: the stop it
    /// gives. The frame has to be whole.
    pub(super) fn run(&mut self, b: &mut Builder, from: u32, to: u32) -> Value {
        let which = match self.g.at(from).within {
            0 => HLP_RUN,
            _ => HLP_RUN_IN,
        };
        self.has_what_they_read(from, to);
        let end = self.stands_at(from, to);
        let own = self.says_where(b, from);
        let own = b.ins().iconst(types::I32, i64::from(own));
        let end = b.ins().iconst(types::I32, i64::from(end));
        self.helper(b, which, self.run_sig, &[own, end])
    }

    /// The registers that the instructions at `ran` write are whatever their places
    /// have, where the bytecode goes on at `at`.
    ///
    /// Where a `finally` begins there or began on the way, what one of those who come into it
    /// reads behind it is alive too, and the others have nothing of the kind
    /// ([`crate::live`]). It's whatever lies in its place: nobody in the `finally` looks.
    pub(super) fn was_run(&mut self, ran: &BTreeSet<u32>, at: u32) {
        let mut behind = ran.iter().chain([&at]);
        if behind.any(|pc| self.g.flow.begins_a_finally(*pc)) {
            for r in 0..self.g.flow.reg_count {
                if self.picture.regs[r as usize].what == What::Dead && self.is_live(at, r) {
                    self.picture.regs[r as usize] = Reg::found(Kinds::ANY);
                }
            }
        }
        let own = ran.iter().filter_map(|pc| self.g.code.get(*pc as usize));
        let own: Vec<DecodedInstr> = own.flatten().copied().collect();
        for d in &own {
            let its = typed::writes(d);
            for (r, _) in its.regs {
                self.has_another(r);
                let is_new = r == d.a && makes_one(d);
                self.picture.regs[r as usize] = match self.is_live(at, r) {
                    true => Reg {
                        is_new,
                        ..Reg::found(self.starts_at(at, r, d))
                    },
                    false => Reg {
                        likely: written_by(self.g, d, r),
                        is_new,
                        ..Reg::LEFT
                    },
                };
            }
            // Behind a call there is its result and nothing above that, whoever made it and
            // whatever was called. But of the registers above the function's own, where calls
            // in place have theirs, the runtime knows nothing, and of several instructions
            // nobody knows whether the call was among those that ran.
            let end = self.g.one.and_then(|one| one.registers_at(d.pc));
            let is_sure = |r: u32| own.len() == 1 && end.is_none_or(|end| r < end);
            for r in its.above.unwrap_or(u32::MAX)..self.picture.regs.len() as u32 {
                self.has_another(r);
                self.picture.regs[r as usize] = match self.is_live(at, r) {
                    true => Reg::found(Kinds::ANY),
                    false if is_sure(r) => Reg::DEAD,
                    false => self.picture.regs[r as usize].or_another(),
                };
            }
            // A map's function that the runtime calls has them above the calling one's
            // own. It is not said here whether one was called.
            let own = end.filter(|_| its.above.is_none() && may_run_others(self.g.f, d));
            for r in own.unwrap_or(u32::MAX)..self.picture.regs.len() as u32 {
                self.has_another(r);
                self.picture.regs[r as usize] = match self.is_live(at, r) {
                    true => Reg::found(Kinds::ANY),
                    false => self.picture.regs[r as usize].or_another(),
                };
            }
        }
        if own.iter().any(|d| may_run_others(self.g.f, d)) {
            let shared: BTreeSet<u32> = self.shared_ups();
            self.picture.forget(|up| shared.contains(&up));
        } else if own
            .iter()
            .any(|d| matches!(d.op, Op::SETFIELD | Op::SETINDEX))
        {
            self.picture.forget(|_| false);
        }
    }

    /// The kinds of register `r` at `at`, which `d` wrote last if it lies in front
    /// of that.
    fn starts_at(&self, at: u32, r: u32, d: &DecodedInstr) -> Kinds {
        match d.pc + d.width == at {
            true => written_by(self.g, d, r),
            false => self.starts(at, r),
        }
    }

    /// The captured variables that somebody else may write.
    fn shared_ups(&self) -> BTreeSet<u32> {
        let known = self.picture.ups.iter().map(|known| known.up);
        let shared = |n: &u32| {
            let of = self.g.flow.captured(*n);
            of.closure.is_some() || self.g.reach.is_shared(self.g.func, of.up)
        };
        known.filter(shared).collect()
    }

    /// The instructions from `from` to `to` are the interpreter's.
    pub(super) fn stretch(&mut self, b: &mut Builder, from: u32, to: u32) -> Made<()> {
        self.whole(b, from);
        let given = self.given_there(from, to);
        self.give(b, from, &given);
        let stop = self.run(b, from, to);
        self.took_back(&given);
        let end = self.g.code.len() as u32;
        // The ways through it from its first instruction: what lies behind a jump
        // in it may be another way's.
        let (mut inside, mut exits) = (BTreeSet::new(), BTreeSet::new());
        let mut open = vec![from];
        while let Some(pc) = open.pop() {
            if !inside.insert(pc) {
                continue;
            }
            let ways = self.g.flow.succs.get(&pc).into_iter().flatten().copied();
            for way in ways.filter(|way| *way < end) {
                match (from..to).contains(&way) {
                    true => open.push(way),
                    false => {
                        exits.insert(way);
                    }
                }
            }
        }
        // The stretch's end first: it is where most runs come out.
        let exits: Vec<u32> = (exits.take(&to).into_iter()).chain(exits).collect();
        let was = self.picture.clone();
        for at in exits {
            let (hit, miss) = (b.create_block(), b.create_block());
            let is = b.ins().icmp_imm_s(
                IntCC::Equal,
                stop,
                Stop::At(self.stands_at(from, at)).bits() as i64,
            );
            b.ins().brif(is, hit, miss);
            b.switch_to_block(hit);
            self.is_outside(b, from);
            self.picture = was.clone();
            self.was_run(&inside, at);
            self.cells_were_run(b, &inside);
            self.take_the_steps(b, at);
            self.go(b, at)?;
            b.switch_to_block(miss);
        }
        b.set_cold_block(b.current_block().ok_or("no block is filled")?);
        self.stops_there(b, from, &given, stop);
        self.filled = true;
        Ok(())
    }

    /// The runtime runs the instruction `d`, which goes on behind itself, and the
    /// code goes on with whatever it left.
    pub(super) fn by_the_runtime(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let jumps = flow::target_of(d).is_some() || d.op == Op::RET;
        if jumps {
            return self.stretch(b, pc, next);
        }
        self.whole(b, pc);
        let given = self.given_there(pc, next);
        self.give(b, pc, &given);
        let on = self.runs_quickly(b, pc, next, &given);
        // What it does not run that way the interpreter does.
        let stop = self.run(b, pc, next);
        self.goes_on(b, stop, (pc, next), &given, on, (|_, _| {}, |_, _| {}));
        self.took_back(&given);
        b.switch_to_block(on);
        self.is_outside(b, pc);
        self.was_run(&BTreeSet::from([pc]), next);
        self.cells_were_run(b, &BTreeSet::from([pc]));
        // A map may have a function of its own under the name of a method, and then
        // the interpreter called that.
        if may_run_others(self.g.f, d) {
            self.still_has_steps(b, next);
        }
        Ok(())
    }

    /// The runtime runs the one instruction at `pc` where the frame stands, which is whole:
    /// in the block that is given back it did. The one that is filled from here on is where
    /// it runs none of the kind that way, and nothing was done.
    pub(super) fn runs_quickly(
        &mut self,
        b: &mut Builder,
        pc: u32,
        next: u32,
        given: &[crate::splice::Lent],
    ) -> Block {
        let which = match self.g.at(pc).within {
            0 => HLP_QUICK,
            _ => HLP_QUICK_IN,
        };
        self.has_what_they_read(pc, next);
        let own = self.says_where(b, pc);
        let at = b.ins().iconst(types::I32, i64::from(own));
        let done = self.helper(b, which, self.one_sig, &[at]);
        let (on, not) = (b.create_block(), b.create_block());
        b.set_cold_block(not);
        let ran = b.ins().icmp_imm_s(IntCC::Equal, done, 1);
        b.ins().brif(ran, on, not);
        // It ran and has an error. Nobody runs it again: what it did, it did.
        b.switch_to_block(not);
        let (raised, run) = (b.create_block(), b.create_block());
        b.set_cold_block(raised);
        b.set_cold_block(run);
        let two = b.ins().icmp_imm_s(IntCC::Equal, done, 2);
        b.ins().brif(two, raised, run);
        b.switch_to_block(raised);
        let bits = b.ins().iconst(types::I64, Stop::Raised(own).bits() as i64);
        self.stops_there(b, pc, given, bits);
        b.switch_to_block(run);
        on
    }

    /// Something ran that may have taken steps. Those of what is still to come in the
    /// block were taken from what it left, and if there were not so many, the body
    /// leaves at `next`: the bytecode stops at the exact one.
    pub(super) fn still_has_steps(&mut self, b: &mut Builder, next: u32) {
        if self.picture.ahead != 0 {
            let left = b.use_var(self.steps);
            let short = b.ins().icmp_imm_s(IntCC::SignedLessThan, left, 0);
            self.hand_over_if(b, short, next);
        }
    }

    /// Where `stop` says that the bytecode goes on at `next`, the steps are taken
    /// again and it is on in `on`, once `then` is done. Any other stop is the body's own,
    /// behind `no_way`. A call in place was `given` its own of what it was lent.
    pub(super) fn goes_on(
        &mut self,
        b: &mut Builder,
        stop: Value,
        (pc, next): (u32, u32),
        given: &[crate::splice::Lent],
        on: Block,
        (no_way, then): (
            impl FnOnce(&mut Self, &mut Builder),
            impl FnOnce(&mut Self, &mut Builder),
        ),
    ) {
        let (here, out) = (b.create_block(), b.create_block());
        b.set_cold_block(here);
        b.set_cold_block(out);
        let is = b.ins().icmp_imm_s(
            IntCC::Equal,
            stop,
            Stop::At(self.stands_at(pc, next)).bits() as i64,
        );
        b.ins().brif(is, here, out);
        b.switch_to_block(out);
        no_way(self, b);
        self.stops_there(b, pc, given, stop);
        b.switch_to_block(here);
        let ctx = b.use_var(self.ctx);
        let left = b.ins().load(types::I64, ctx, CTX_STEPS_LEFT);
        let left = match self.picture.ahead {
            0 => left,
            ahead => b.ins().iadd_imm_s(left, -ahead),
        };
        b.def_var(self.steps, left);
        then(self, b);
        b.ins().jump(on, &[]);
    }
}
