// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Calls: of functions known by their index, through values, and of functions that lie in
//! maps.

use cigscript::cig_bytecode::module::RESERVED_U32;

use super::holders::DEEP;
use super::*;

/// An argument as a call hands it over.
#[derive(Clone, Copy)]
struct Handed {
    what: What,
    /// The call holds it until it is over. If not, somebody does who lets go of nothing
    /// meanwhile.
    held: bool,
}

/// A call that is about to be made ([`Walk::hands_over`]).
struct Calling {
    args: Vec<Handed>,
    /// The register below the called function's own.
    below: u32,
    /// The arguments' registers are the called function's: they lie right behind that.
    is_own: bool,
}

impl Walk<'_> {
    /// `callf A, B, K` and `call A, B`: of a function whose body this one enters by
    /// itself, or the runtime where it can not.
    pub(super) fn call(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        if let Some(entry) = self.typed_entry(d)? {
            return self.call_entry(b, d, &entry);
        }
        let Some(around) = self.around(d).filter(|_| !self.is_read_by_a_catch(d)) else {
            return self.by_the_runtime(b, d);
        };
        let of = self.g.flow.entered.get(&d.c).filter(|_| d.op == Op::CALLF);
        if d.op == Op::CALLF && of.is_none() {
            return self.by_the_runtime(b, d);
        }
        let takes: Vec<Of> = (d.a + 1..).take(d.b_u as usize).map(Of::Reg).collect();
        let call = self.hands_over(b, d, (d.a, true), &takes)?;
        let runtimes = b.create_block();
        b.set_cold_block(runtimes);
        let body = match of {
            Some(of) => {
                let rows = b.use_var(self.rows);
                let at = called::row(of.func, ROW_CODE).ok_or(called::TOO_HIGH)?;
                let body = b.ins().load(ADDRESS, rows, at);
                let is_open = b.ins().icmp_imm_s(IntCC::NotEqual, body, 0);
                only_if(b, is_open, runtimes);
                body
            }
            None => {
                let (tag, held) = self.look(b, d.a)?;
                let is = b
                    .ins()
                    .icmp_imm_s(IntCC::Equal, tag, i64::from(value::FUNC));
                only_if(b, is, runtimes);
                self.body_of(b, held, d.b_u, runtimes)
            }
        };
        let of = of.map_or((false, true), |of| (of.starts(), of.loops()));
        self.goes_in(b, d, (body, runtimes), of, &around, &call)
    }

    /// Whether whoever lends this register's value lets go of nothing while a function
    /// runs that was called from here, whose registers begin behind `below`, and none of
    /// what the result takes the place of.
    ///
    /// Who lends it was said where the register got it, and may be so no longer. The place it
    /// was lent from has something else by now, and what holds the value is its own place, or
    /// another map that the function may write to. The bytecode brings it home too where it
    /// comes into a loop. So that place's register has to have this very value still, and to
    /// have it there.
    pub(super) fn is_lent_for(&self, d: &DecodedInstr, reg: &Reg, below: u32) -> bool {
        let mut by = reg.by;
        for _ in 0..DEEP {
            let By::Place(q) = by else {
                return by == By::Always;
            };
            let lender = &self.picture.regs[q as usize];
            if q >= below || q == d.a || lender.what != reg.what {
                return false;
            }
            if lender.stored || lender.by == By::Place(q) {
                return true;
            }
            by = lender.by;
        }
        false
    }

    /// The registers with the functions of the calls in place that the instruction at `pc`
    /// is in, which have captured something: the runtime looks for them there when it makes
    /// frames of those calls.
    fn functions_around(&self, pc: u32) -> Vec<u32> {
        let Some(one) = self.g.one else {
            return Vec::new();
        };
        let (mut all, mut within) = (Vec::new(), one.at(pc).within);
        while let Some(call) = within
            .checked_sub(1)
            .and_then(|n| one.calls.get(n as usize))
        {
            let below = one
                .first(within as usize - 1)
                .and_then(|first| first.checked_sub(1));
            all.extend(below.filter(|_| (self.g.captures)(call.placed.func) != 0));
            within = call.placed.within;
        }
        all
    }

    /// The call `d` is about to be made, of a function whose registers begin behind
    /// `below`, with these arguments. Nobody looks at this one's frame while that one runs
    /// well, so there only goes to its place what the called one could take from somebody:
    /// a value that is read again and is lent by a field, an item or nobody knows whom. So is
    /// one that a call in place around this one was lent: where the called function raises, the
    /// runtime makes a frame of that call and reads it.
    ///
    /// The first arguments are handed over in registers of the machine's, and are lent for
    /// as long as the call takes. One that would have no holder until then the call holds
    /// itself. Its place, and all behind it, is the called function's, and has nothing.
    fn hands_over(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (below, is_own): (u32, bool),
        takes: &[Of],
    ) -> Made<Calling> {
        let (pc, next) = (d.pc, d.pc + d.width);
        self.audit(b, pc);
        for of in takes {
            if let Of::Reg(r) = of {
                self.look_if_unseen(b, *r)?;
            }
        }
        // The function that is called through a value lies in the register below its own.
        let mut there = self.functions_around(pc);
        there.extend((d.op == Op::CALL).then_some(d.a));
        let is_lost = |r: &&u32| self.picture.regs[**r as usize].what == What::Dead;
        if let Some(r) = there.iter().find(is_lost) {
            return Err(format!("the function that runs around {pc} isn't in R{r}"));
        }
        let due = |r: &u32| {
            let reg = &self.picture.regs[*r as usize];
            let may_go = reg.is_lent() && *r != d.a && !self.is_lent_for(d, reg, below);
            let is_read = self.is_live(next, *r) || self.due.contains(&(pc, *r));
            there.contains(r) || may_go && is_read
        };
        let due: Vec<u32> = (0..below.saturating_add(1).min(self.g.flow.reg_count))
            .filter(due)
            .collect();
        self.store_all(b, pc, due);
        self.makes_way(b, d, below);
        // Whatever is older than an argument goes, and so does what lies behind them.
        let own = |n: usize| below + 1 + n as u32;
        for n in 0..takes.len() {
            let reg = &self.picture.regs[own(n) as usize];
            if is_own && (n >= ARGUMENTS || reg.owns && reg.is_lent()) {
                // What lies in its place may be all that holds the argument.
                self.store(b, pc, own(n));
            } else if is_own && !reg.stored && reg.owns {
                self.let_go_of(b, pc, own(n));
            }
        }
        self.makes_room(b, pc, if is_own { own(takes.len()) } else { below });
        // Nothing can go wrong from here to the call.
        let mut args = Vec::with_capacity(takes.len());
        for (n, of) in takes.iter().enumerate() {
            let what = self.whole_of(b, *of)?;
            let mut held = false;
            if let (Of::Reg(r), true, true) = (*of, n < ARGUMENTS, what.may_own()) {
                let reg = self.picture.regs[r as usize];
                if reg.stored {
                    if is_own {
                        self.is_empty_now(b, r);
                        held = true;
                    }
                } else if !self.is_lent_for(d, &reg, below) {
                    self.count(b, what);
                    held = true;
                }
            }
            args.push(Handed { what, held });
        }
        if is_own {
            for n in 0..args.len().min(ARGUMENTS) {
                self.picture.regs[own(n) as usize] = Reg::DEAD;
            }
        }
        Ok(Calling {
            args,
            below,
            is_own,
        })
    }

    /// The call is over: whatever it held has a holder less.
    fn lets_go_of(&mut self, b: &mut Builder, args: &[Handed]) {
        for of in args.iter().filter(|of| of.held) {
            let [others, alone, on] = [(); 3].map(|()| b.create_block());
            b.set_cold_block(alone);
            if b.is_cold() {
                b.set_cold_block(others);
                b.set_cold_block(on);
            }
            let at = match of.what {
                What::Any(tag, bits) => {
                    let has = b.create_block();
                    let owns = Self::owns(b, tag);
                    b.set_cold_block(has);
                    b.set_cold_block(others);
                    b.ins().brif(owns, has, on);
                    b.switch_to_block(has);
                    bits
                }
                What::Block(_, at) => at,
                _ => continue,
            };
            let holders = b.ins().load(types::I64, at, COUNT);
            let is_last = b.ins().icmp_imm_s(IntCC::Equal, holders, 1);
            b.ins().brif(is_last, alone, others);
            b.switch_to_block(others);
            let less = b.ins().iadd_imm_s(holders, -1);
            b.ins().store(less, at, COUNT);
            b.ins().jump(on, &[]);
            // The runtime finds it in the context: no register's place has it.
            b.switch_to_block(alone);
            let (tag, bits) = self.parts(b, of.what);
            let ctx = b.use_var(self.ctx);
            b.ins().store(tag, ctx, SLOTS + TAG);
            b.ins().store(bits, ctx, SLOTS + PAYLOAD);
            let there = b.ins().iadd_imm_s(ctx, i64::from(SLOTS));
            let often = self.made.contains(&at);
            self.lets_go_at(b, there, 1, often);
            b.ins().jump(on, &[]);
            b.switch_to_block(on);
        }
    }

    /// The typed entry that the call `d` goes to, where its arguments are of the
    /// kinds that one takes, as far as anybody can say.
    fn typed_entry(&self, d: &DecodedInstr) -> Made<Option<std::sync::Arc<crate::entries::Entry>>> {
        let all = self.g.flow.typed.get(&d.c).filter(|_| d.op == Op::CALLF);
        for entry in all.into_iter().flatten() {
            let mut fits = true;
            for (n, ty) in (0..).zip(&entry.takes) {
                let takes = match ty {
                    Ty::Null => Kinds::NULL,
                    Ty::Bool => Kinds::BOOL,
                    Ty::Int => Kinds::INT,
                    Ty::Float => Kinds::FLOAT,
                    _ => return Ok(None),
                };
                fits &= self.kinds_of(Of::Reg(d.a + 1 + n))? == takes;
            }
            if fits {
                return Ok(Some(entry.clone()));
            }
        }
        Ok(None)
    }

    /// The call of a typed entry: with the numbers alone, and what it gave is one.
    /// The runtime makes the call where the function's row has no such entry yet,
    /// where no more calls may nest, and where the entry came back with an error.
    fn call_entry(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        entry: &crate::entries::Entry,
    ) -> Made<()> {
        const RESULT: i32 = SLOTS + 8 * cig_native::MAX_ARGS as i32;
        let (pc, next) = (d.pc, d.pc + d.width);
        // The runtime may have to make the call after all.
        self.makes_room(b, pc, d.a + 1 + entry.takes.len() as u32);
        let mut args = Vec::new();
        for (n, ty) in (0..).zip(&entry.takes) {
            let tag = match ty {
                Ty::Null => value::NULL,
                ty => tag_of_type(*ty).ok_or("an argument of no type")?,
            };
            args.push(self.as_one(b, pc, d.a + 1 + n, tag)?);
        }
        let miss = b.create_block();
        b.set_cold_block(miss);
        let (ctx, rows) = (b.use_var(self.ctx), b.use_var(self.rows));
        let word = |word: usize| called::row(entry.func, word as i32).ok_or(called::TOO_HIGH);
        let takes = word(cig_native::layout::FUNCTION_TAKES)?;
        let takes = b.ins().load(types::I32, rows, takes);
        let signature = i64::from(entry.signature as i32);
        let is_ours = b.ins().icmp_imm_s(IntCC::Equal, takes, signature);
        only_if(b, is_ours, miss);
        // This call takes a place under the limits, and its own calls the rest.
        let top = b.ins().load(ADDRESS, ctx, called::CTX_TOP);
        let end = b.ins().load(ADDRESS, ctx, called::CTX_TOP_END);
        let room = b.ins().isub(end, top);
        let records = b.ins().ushr_imm_u(room, i64::from(FRAME.trailing_zeros()));
        let left = b.ins().iadd_imm_s(records, -2);
        let fits = b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, left, 0);
        only_if(b, fits, miss);
        b.ins()
            .store(left, ctx, cig_native::layout::CONTEXT_DEPTH_LEFT as i32);
        let ahead = self.picture.ahead;
        let steps = b.use_var(self.steps);
        let steps = match ahead {
            0 => steps,
            n => b.ins().iadd_imm_s(steps, n),
        };
        b.ins().store(steps, ctx, CTX_STEPS_LEFT);
        for (at, (v, ty)) in (SLOTS..).step_by(8).zip(args.into_iter().zip(&entry.takes)) {
            let v = match ty {
                Ty::Bool => b.ins().uextend(types::I64, v),
                _ => v,
            };
            b.ins().store(v, ctx, at);
        }
        let code = word(cig_native::layout::FUNCTION_ENTRY)?;
        let code = b.ins().load(ADDRESS, rows, code);
        let slots = b.ins().iadd_imm_s(ctx, i64::from(SLOTS));
        let result = b.ins().iadd_imm_s(ctx, i64::from(RESULT));
        let sig = b.import_signature(entry_calls::entry_signature());
        let status = b.ins().call_indirect(sig, code, &[ctx, slots, result])[0];
        let (gave, failed, on) = (b.create_block(), b.create_block(), b.create_block());
        b.set_cold_block(failed);
        let is_well = b.ins().icmp_imm_s(IntCC::Equal, status, 0);
        b.ins().brif(is_well, gave, failed);
        // What it said of its error is for nobody: the runtime finds it again.
        b.switch_to_block(failed);
        let none = b.ins().iconst(types::I32, 0);
        b.ins().store(none, ctx, CTX_FLAGS);
        b.ins().jump(miss, &[]);

        b.switch_to_block(gave);
        let ctx = b.use_var(self.ctx);
        let left = b.ins().load(types::I64, ctx, CTX_STEPS_LEFT);
        let left = match ahead {
            0 => left,
            n => b.ins().iadd_imm_s(left, -n),
        };
        b.def_var(self.steps, left);
        let tag = match entry.gives {
            Ty::Null => value::NULL,
            ty => tag_of_type(ty).ok_or("an entry that gives no number")?,
        };
        let var = b.declare_var(type_of(tag));
        if tag != value::NULL {
            let v = b.ins().load(type_of(tag), ctx, RESULT);
            b.def_var(var, v);
        }
        b.ins().jump(on, &[]);

        // Nothing was done, but for steps in a count that is not taken.
        b.switch_to_block(miss);
        // What the register of the result had before is nobody's.
        let mut was = self.picture.clone();
        was.regs[d.a as usize].what = What::Dead;
        self.whole(b, pc);
        let given = self.given_there(pc, next);
        self.give(b, pc, &given);
        let stop = self.run(b, pc, next);
        self.took_back(&given);
        let here = b.create_block();
        b.set_cold_block(here);
        self.goes_on(b, stop, (pc, next), &given, here, (|_, _| {}, |_, _| {}));
        b.switch_to_block(here);
        self.is_outside(b, pc);
        self.was_run(&BTreeSet::from([pc]), next);
        self.picture.regs[d.a as usize] = Reg::found(Kinds::ANY);
        let v = self.as_one(b, next, d.a, tag)?;
        if tag != value::NULL {
            b.def_var(var, v);
        }
        self.lend_again(b, next, &was);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.picture = was;
        let what = match tag {
            value::NULL => What::Null,
            tag => What::of(tag, b.use_var(var)),
        };
        self.gives(b, d, what);
        if ahead != 0 {
            let left = b.use_var(self.steps);
            let short = b.ins().icmp_imm_s(IntCC::SignedLessThan, left, 0);
            self.hand_over_if(b, short, next);
        }
        Ok(())
    }

    /// The pcs of the calls in place that `d` is in, the outermost first: each in
    /// the function it is made in. Nothing where the runtime has to make the call.
    fn around(&self, d: &DecodedInstr) -> Option<Vec<u32>> {
        let around = match self.g.one {
            None => Vec::new(),
            Some(one) => {
                let reads = d.op != Op::CALLM_L && !one.read(d.pc).is_empty();
                if reads || !one.framed(d.pc).is_empty() {
                    return None;
                }
                one.around(d.pc)?
            }
        };
        let own = self.g.at(d.pc).pc;
        let far = around.iter().chain([&own]).any(|pc| *pc > MAX_CALL_PC);
        (!far).then_some(around)
    }

    /// The body of the function whose block is at `held`, called with so many
    /// arguments: to `other` where there is none that can be entered.
    fn body_of(&mut self, b: &mut Builder, held: Value, arguments: u32, other: Block) -> Value {
        let rows = b.use_var(self.rows);
        let row = b.ins().load(ADDRESS, held, block::ROW as i32);
        // Zero is no row, and lies as far off as another program's.
        let far = b.ins().isub(row, rows);
        let all = i64::from(self.g.flow.functions) * ROW;
        let ours = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, far, all);
        only_if(b, ours, other);
        let arity = b.ins().load(types::I32, row, ROW_ARITY);
        let takes = b
            .ins()
            .icmp_imm_s(IntCC::Equal, arity, i64::from(arguments));
        only_if(b, takes, other);
        let body = b.ins().load(ADDRESS, row, ROW_CODE);
        let is_open = b.ins().icmp_imm_s(IntCC::NotEqual, body, 0);
        only_if(b, is_open, other);
        body
    }

    /// Into the body at `body`, whose function `starts` with a `steps` and has `loops`, as
    /// far as anybody knows, with the `call` that is prepared. The code goes on behind it
    /// where the function has returned, or the runtime has made the call in its place,
    /// from `runtimes`.
    fn goes_in(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (body, runtimes): (Value, Block),
        (starts, loops): (bool, bool),
        around: &[u32],
        call: &Calling,
    ) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let ctx = b.use_var(self.ctx);
        let deep = around.len() as i64;
        let left = b.use_var(self.steps);
        let left = match self.picture.ahead {
            0 => left,
            n => b.ins().iadd_imm_s(left, n),
        };
        b.ins().store(left, ctx, CTX_STEPS_LEFT);
        if deep != 0 {
            // A record for each call in place around it, as for a call.
            let top = b.ins().load(ADDRESS, ctx, called::CTX_TOP);
            let last = b.ins().iadd_imm_s(top, deep * FRAME);
            let end = b.ins().load(ADDRESS, ctx, called::CTX_TOP_END);
            let fits = b.ins().icmp(IntCC::UnsignedLessThan, last, end);
            only_if(b, fits, runtimes);
            for (n, pc) in (1..).zip(around) {
                let marks = b
                    .ins()
                    .iconst(types::I32, i64::from((NEW | IN_PLACE | pc) as i32));
                let at = n * FRAME as i32;
                b.ins().store(marks, top, at + FRAME_MARKS);
                b.ins().store(left, top, at + FRAME_ENTERED);
            }
        }
        let nest = self.picture.nest.is;
        if self.nests {
            let n = match nest {
                Some(n) => b.ins().iconst(types::I32, i64::from(n)),
                None => b.ins().load(types::I32, ctx, CTX_NEST),
            };
            let top = b.ins().load(ADDRESS, ctx, called::CTX_TOP);
            b.ins().store(n, top, FRAME_NEST);
        }
        if deep != 0 {
            let top = b.ins().load(ADDRESS, ctx, called::CTX_TOP);
            let last = b.ins().iadd_imm_s(top, deep * FRAME);
            b.ins().store(last, ctx, called::CTX_TOP);
        }
        let says_none = nest == Some(0) && self.picture.nest.said;
        if !says_none && !starts {
            let none = b.ins().iconst(types::I32, 0);
            b.ins().store(none, ctx, CTX_NEST);
        }
        let frame = b.use_var(self.frame);
        let first = i64::from(Self::slot(call.below + 1));
        let r0 = b.ins().iadd_imm_s(frame, first);
        let (mut tags, mut words) = (Vec::new(), Vec::new());
        for of in call.args.iter().take(ARGUMENTS) {
            let (tag, bits) = self.parts(b, of.what);
            tags.push(of.what.tag().map_or(Tag::Is(tag), Tag::Known));
            words.push(bits);
        }
        let how = called::how(b, self.g.at(pc).pc, &tags);
        let sig = b.import_signature(called::body_signature(words.len()));
        let args = [&[ctx, how, r0][..], &words].concat();
        let gave = b.ins().call_indirect(sig, body, &args);
        let (given, word) = (gave[0], gave[1]);

        // One comparison says that it has returned, and with what is expected. The second
        // version of the bytecode's block takes whatever comes.
        let likely = self.g.leaves(pc);
        let expected = tag_of(likely).filter(|_| !self.is_aside);
        let [on, back, aside] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(aside);
        if b.is_cold() {
            b.set_cold_block(on);
            b.set_cold_block(back);
        }
        let returned = match expected {
            Some(tag) => {
                let what = RETURNED + u64::from(tag);
                b.ins().icmp_imm_s(IntCC::Equal, given, what as i64)
            }
            None => {
                let or_more = IntCC::UnsignedGreaterThanOrEqual;
                b.ins().icmp_imm_s(or_more, given, RETURNED as i64)
            }
        };
        b.ins().brif(returned, back, aside);
        let was = self.picture.clone();

        b.switch_to_block(back);
        let what = match expected {
            Some(tag) => What::of(tag, narrowed(b, tag, word)),
            None => What::Any(called::tag_of_result(b, given), word),
        };
        self.has_returned(b, d, (first, deep), call);
        self.gives_what_it_has(b, d, what, likely);
        // The ways here bring other values.
        let kept = match (what, expected) {
            (What::Null, _) => Kept::Same,
            (_, Some(tag)) => Kept::One(b.declare_var(type_of(tag))),
            _ => Kept::Two(b.declare_var(types::I8), b.declare_var(types::I64)),
        };
        self.says_what(b, kept, expected, what);
        b.ins().jump(on, &[]);
        let done = self.picture.clone();

        b.switch_to_block(aside);
        let [refused, not_refused, begun] = [(); 3].map(|()| b.create_block());
        for block in [refused, not_refused, begun] {
            b.set_cold_block(block);
        }
        let is_refused = b.ins().icmp_imm_s(IntCC::Equal, given, REFUSED as i64);
        b.ins().brif(is_refused, refused, not_refused);
        b.switch_to_block(not_refused);
        if expected.is_some() {
            // It gave something else.
            let other = b.create_block();
            b.set_cold_block(other);
            let or_more = IntCC::UnsignedGreaterThanOrEqual;
            let is = b.ins().icmp_imm_s(or_more, given, RETURNED as i64);
            b.ins().brif(is, other, begun);
            b.switch_to_block(other);
            self.picture = was.clone();
            let what = What::Any(called::tag_of_result(b, given), word);
            self.has_returned(b, d, (first, deep), call);
            self.gives_what_it_has(b, d, what, Kinds::ANY);
            self.is_back(b, d, loops);
            self.guessed_wrong(b, next);
        } else {
            b.ins().jump(begun, &[]);
        }

        // It did not get to its return, and has a holder of its own for whatever it reads
        // again. The runtime runs it on from there. Nobody looks at this one's frame
        // meanwhile, but if there is no way on behind the call.
        b.switch_to_block(begun);
        self.picture = was.clone();
        self.lets_go_of(b, &call.args);
        let stop = self.helper(b, CARRY, self.carry_sig, &[given]);
        // The stop is one of the call's function then.
        self.says_where(b, pc);
        let out = |w: &mut Self, b: &mut Builder| {
            let ctx = b.use_var(w.ctx);
            let frame = b.ins().load(ADDRESS, ctx, CTX_FRAME);
            b.def_var(w.frame, frame);
            w.is_whole_behind(b, d, call);
            w.picture = was.clone();
        };
        let gives = |w: &mut Self, b: &mut Builder| {
            w.no_more_above(d, call);
            w.takes_the_result(b, d, (kept, expected), loops, &done);
        };
        self.goes_on(b, stop, (pc, next), &[], on, (out, gives));

        // Nothing was done, and the runtime makes the call. What it reads lies in its
        // register.
        b.switch_to_block(refused);
        if nest.is_none() {
            // How many loops this one is in its record knows.
            let ctx = b.use_var(self.ctx);
            let top = b.ins().load(ADDRESS, ctx, called::CTX_TOP);
            let n = b
                .ins()
                .load(types::I32, top, FRAME_NEST - deep as i32 * FRAME as i32);
            b.ins().store(n, ctx, CTX_NEST);
        }
        self.leaves_records(b, deep);
        b.ins().jump(runtimes, &[]);
        b.switch_to_block(runtimes);
        self.picture = was.clone();
        self.makes_it_after_all(b, d, call);
        // A `callm.l` may read what a call in place was lent, and the runtime reads it
        // where that call has it.
        let lent = self.given_there(pc, next);
        self.give(b, pc, &lent);
        // The runtime put the result in its register, and all others have what they had.
        let gives = |w: &mut Self, b: &mut Builder| {
            w.picture = w.whole_behind(d, &was);
            w.took_back(&lent);
            w.no_more_above(d, call);
            w.takes_the_result(b, d, (kept, expected), loops, &done);
        };
        // Of a map that has no function under the name it's mostly the runtime's own method.
        let is_shared = self.g.flow.own.contains(&pc);
        let ran = is_shared.then(|| self.runs_quickly(b, pc, next, &lent));
        let stop = self.run(b, pc, next);
        self.goes_on(
            b,
            stop,
            (pc, next),
            &[],
            on,
            (|_: &mut Self, _: &mut Builder| {}, gives),
        );
        if let Some(ran) = ran {
            b.set_cold_block(ran);
            b.switch_to_block(ran);
            self.is_outside(b, pc);
            gives(self, b);
            b.ins().jump(on, &[]);
        }
        b.switch_to_block(on);
        self.picture = done;
        let reg = &mut self.picture.regs[d.a as usize];
        reg.what = match (kept, expected) {
            (Kept::One(var), Some(tag)) => What::of(tag, b.use_var(var)),
            (Kept::Two(tag, bits), _) => What::Any(b.use_var(tag), b.use_var(bits)),
            _ => What::Null,
        };
        self.is_back(b, d, loops);
        Ok(())
    }

    /// The function that was called has returned: the frame and the steps are where the
    /// context says, and what the call held goes, with the function itself where that lies
    /// above this one's registers.
    fn has_returned(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (first, deep): (i64, i64),
        call: &Calling,
    ) {
        self.leaves_records(b, deep);
        let ctx = b.use_var(self.ctx);
        let theirs = b.ins().load(ADDRESS, ctx, CTX_FRAME);
        let frame = b.ins().iadd_imm_s(theirs, -first);
        b.def_var(self.frame, frame);
        let left = b.ins().load(types::I64, ctx, CTX_STEPS_LEFT);
        let left = match self.picture.ahead {
            0 => left,
            ahead => b.ins().iadd_imm_s(left, -ahead),
        };
        b.def_var(self.steps, left);
        self.lets_go_of(b, &call.args);
        if call.below != d.a && self.picture.regs[call.below as usize].owns {
            let often = self.is_made(call.below);
            self.goes(b, call.below, |w, b| w.gives_up(b, (call.below, 1), often));
        }
        for reg in &mut self.picture.regs[call.below as usize + 1..] {
            *reg = Reg::DEAD;
        }
        if call.below != d.a {
            self.picture.regs[call.below as usize] = Reg::DEAD;
        }
    }

    /// The register of the result gets it, with the holder that the called function counted
    /// for it, and what that one may have changed is known no more.
    fn gives_what_it_has(&mut self, b: &mut Builder, d: &DecodedInstr, what: What, likely: Kinds) {
        let next = d.pc + d.width;
        // A function that was called through its value lies there, or something older. No
        // register that is read is lent that.
        let reg = self.picture.regs[d.a as usize];
        if reg.owns && (reg.stored || what.may_own()) {
            let often = self.is_made(d.a);
            self.goes(b, d.a, |w, b| w.gives_up(b, (d.a, 1), often));
        }
        match what.may_own() {
            true => self.gets(b, next, d.a, what, likely),
            false => self.set(b, next, d.a, what, likely),
        }
        let its = self.picture.regs[d.a as usize];
        self.was_run(&BTreeSet::from([d.pc]), next);
        self.picture.regs[d.a as usize] = its;
    }

    /// The call `d` is over, and nothing lies above the register of its result.
    fn no_more_above(&mut self, d: &DecodedInstr, call: &Calling) {
        for (r, reg) in (0u32..).zip(&mut self.picture.regs) {
            if r >= call.below && r != d.a {
                *reg = Reg::DEAD;
            }
        }
        self.was_run(&BTreeSet::from([d.pc]), d.pc + d.width);
    }

    /// The runtime left the call's result in its register's place, and the code goes on as
    /// if the called function had come back with it: the variables of `kept` have it, and
    /// the picture is `done`. Where it is of another kind than `expected` the code goes on
    /// aside.
    fn takes_the_result(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (kept, expected): (Kept, Option<u8>),
        loops: bool,
        done: &Picture,
    ) {
        let next = d.pc + d.width;
        self.picture.regs[d.a as usize] = Reg::found(Kinds::ANY);
        let (tag, bits) = match self.look(b, d.a) {
            Ok(two) => two,
            Err(why) => return self.broken = Some(why),
        };
        if let Some(expected) = expected {
            let [fine, other] = [(); 2].map(|()| b.create_block());
            b.set_cold_block(fine);
            b.set_cold_block(other);
            let is = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(expected));
            b.ins().brif(is, fine, other);
            b.switch_to_block(other);
            let was = self.picture.clone();
            self.is_back(b, d, loops);
            self.guessed_wrong(b, next);
            self.picture = was;
            b.switch_to_block(fine);
        }
        let what = What::Any(tag, bits);
        self.says_what(b, kept, expected, what);
        self.picture.regs[d.a as usize] = Reg {
            what,
            ..done.regs[d.a as usize]
        };
        self.lend_again(b, next, done);
    }

    /// The variables of `kept` have this value, which is of the kind that is `expected`, if
    /// one is.
    fn says_what(&mut self, b: &mut Builder, kept: Kept, expected: Option<u8>, what: What) {
        let (tag, bits) = self.parts(b, what);
        match (kept, expected) {
            (Kept::One(var), Some(expected)) => {
                let v = match payload(what) {
                    Some(v) => v,
                    None => narrowed(b, expected, bits),
                };
                b.def_var(var, v);
            }
            (Kept::Two(is, v), _) => {
                b.def_var(is, tag);
                b.def_var(v, bits);
            }
            _ => {}
        }
    }

    /// Whether an error of the call `d` is caught in this function by somebody who reads what
    /// the register of the result had before. Where a call goes wrong the frame gets what is
    /// read behind it, and that is all that a catch reads but for this one register. The
    /// lowering writes no such call.
    fn is_read_by_a_catch(&self, d: &DecodedInstr) -> bool {
        self.g.flow.handler_entries.iter().any(|h| {
            let guards = (h.pc_start..h.pc_end).contains(&d.pc);
            let ways = [h.handler_pc, h.finally_pc].into_iter();
            let mut ways = ways.filter(|pc| *pc != RESERVED_U32);
            guards && h.catch_reg != d.a && ways.any(|pc| self.g.live.before(pc, d.a))
        })
    }

    /// The registers that are read behind the call `d`, but for the one that has its
    /// result, and the ones that the calls in place around it were lent.
    ///
    /// The registers behind that of the result are the called function's, unless that one was
    /// found in a map, and nobody reads them again. They may count for read all the same: a
    /// `finally` reads what any way out of its `try` left for whoever it goes on to.
    fn read_behind(&self, d: &DecodedInstr) -> Vec<u32> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let is_read = |r: &u32| self.is_live(next, *r) || self.due.contains(&(pc, *r));
        let end = match d.op {
            Op::CALL | Op::CALLF => d.a,
            _ => self.g.flow.reg_count,
        };
        let all = (0..end).filter(|r| *r != d.a);
        all.filter(is_read).collect()
    }

    /// In a block that seldom runs: the frame has everything that is read behind the call
    /// `d`, for the bytecode, which goes on there.
    ///
    /// What the register of the result had before the call is read by nobody behind it. That
    /// one was lent a field's value, say, and nothing was counted for the call: the function
    /// that was called may have put something else into the field, and then it's gone.
    ///
    /// Whatever else is lent that way was held before the call ([`Walk::hands_over`]), or the
    /// function gets no body.
    fn is_whole_behind(&mut self, b: &mut Builder, d: &DecodedInstr, call: &Calling) {
        let result = &mut self.picture.regs[d.a as usize];
        *result = result.or_another();
        // What a call in place around this one was lent, and nobody reads again, may be gone.
        let mut read = self.read_behind(d);
        read.retain(|r| self.is_live(d.pc + d.width, *r));
        let is_lost = |r: &&u32| {
            let reg = &self.picture.regs[**r as usize];
            reg.what == What::Dead || reg.is_lent() && !self.is_lent_for(d, reg, call.below)
        };
        if let Some(r) = read.iter().find(is_lost) {
            self.broken = Some(format!("R{r} is read behind {}, and nowhere", d.pc));
        }
        self.settle(b, d.pc + d.width);
        self.store_all(b, d.pc + d.width, read);
    }

    /// The picture behind a call that the runtime made: `was` with every register that is
    /// read in its place.
    fn whole_behind(&self, d: &DecodedInstr, was: &Picture) -> Picture {
        let mut all = was.clone();
        let read = self.read_behind(d);
        for (r, reg) in (0u32..).zip(&mut all.regs) {
            if read.contains(&r) {
                if !reg.stored {
                    (reg.stored, reg.owns, reg.counted) = (true, reg.what.may_own(), false);
                    reg.older = None;
                }
            } else if !reg.stored && r != d.a && self.is_live(d.pc, r) {
                // The runtime read it there if it made the call.
                *reg = Reg {
                    likely: Kinds::ANY,
                    ..Reg::LEFT
                };
            }
        }
        all
    }

    /// The runtime makes the call `d`, which was prepared: every register that is read has
    /// its value in its place, and so have the arguments.
    fn makes_it_after_all(&mut self, b: &mut Builder, d: &DecodedInstr, call: &Calling) {
        for (r, (n, of)) in (call.below + 1..).zip(call.args.iter().enumerate()) {
            self.picture.regs[r as usize] = match call.is_own {
                true => Reg {
                    what: of.what,
                    stored: n >= ARGUMENTS,
                    owns: n >= ARGUMENTS && of.what.may_own(),
                    by: By::Always,
                    counted: of.held,
                    ..Reg::found(Kinds::ANY)
                },
                false => Reg::LEFT,
            };
        }
        if !call.is_own {
            self.picture.regs[call.below as usize] = Reg::LEFT;
        }
        if self.picture.nest.is != Some(0) {
            self.picture.nest.said = false;
        }
        self.whole(b, d.pc);
        if !call.is_own {
            self.lets_go_of(b, &call.args);
        }
    }

    /// The records of `deep` calls in place are taken away.
    fn leaves_records(&mut self, b: &mut Builder, deep: i64) {
        if deep != 0 {
            let ctx = b.use_var(self.ctx);
            let last = b.ins().load(ADDRESS, ctx, called::CTX_TOP);
            let own = b.ins().iadd_imm_s(last, -deep * FRAME);
            b.ins().store(own, ctx, called::CTX_TOP);
        }
    }

    /// Behind a call: the context says how many loops the function that was called
    /// left it in, and the steps of what is still to come were taken.
    fn is_back(&mut self, b: &mut Builder, d: &DecodedInstr, loops: bool) {
        self.is_outside(b, d.pc);
        match self.picture.nest.is {
            Some(0) if !loops => self.picture.nest.said = true,
            Some(_) => self.picture.nest.said = false,
            None => {
                let ctx = b.use_var(self.ctx);
                let top = b.ins().load(ADDRESS, ctx, called::CTX_TOP);
                let n = b.ins().load(types::I32, top, FRAME_NEST);
                b.ins().store(n, ctx, CTX_NEST);
            }
        }
        self.still_has_steps(b, d.pc + d.width);
    }

    /// `callm A, K, n` and `callm.l A, K, L` of a name that no value of the
    /// runtime's has a method of: a map's function under that name. It lies above
    /// every register of the function that calls it, with what it is given.
    pub(super) fn call_method(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let method = self.g.flow.method(self.g.f, d);
        let (map, args) = method.ok_or("no method of a script's")?;
        let pc = d.pc;
        let above = match self.g.one {
            Some(one) => one.registers_at(pc).ok_or("a pc of no function")?,
            None => self.g.flow.reg_count,
        };
        let is_map = self.what(map)?.tag().is_none_or(|tag| tag == value::MAP);
        let by_itself = is_map && !self.is_read_by_a_catch(d);
        let Some(around) = self.around(d).filter(|_| by_itself) else {
            return self.by_the_runtime(b, d);
        };
        // The runtime has a method of the name too, and a text or a list that comes here is no
        // guess that failed: that method is called, on a way aside.
        let is_shared = self.g.flow.own.contains(&pc) && self.what(map)?.tag().is_none();
        if is_shared && !self.goes_on_with(b, pc, &[(Of::Reg(map), value::MAP)])? {
            return self.by_the_runtime(b, d);
        }
        let block = self.as_one(b, pc, map, value::MAP)?;
        let runtimes = b.create_block();
        b.set_cold_block(runtimes);
        let name = self.name(d.b_u);
        let known = self.field_of(block, name);
        let lies = match known {
            None => self.in_a_record(b, pc, block, name)?,
            Some(_) => None,
        };
        let asked = self.ask_map(b, block);
        let takes = args.iter().map(|arg| match arg {
            Operand::Reg(r) => Of::Reg(u32::from(*r)),
            Operand::Const(k) => Of::Const(u32::from(*k)),
        });
        let takes: Vec<Of> = takes.collect();
        let call = self.hands_over(b, d, (above, false), &takes)?;
        let at = match known {
            Some(field) => {
                if field.or_nowhere {
                    let there = b.ins().icmp_imm_s(IntCC::NotEqual, field.at, 0);
                    only_if(b, there, runtimes);
                }
                field.at
            }
            None if lies.is_some() => lies.unwrap_or(asked.first),
            None => {
                let cell = self.cell(b, pc)?;
                self.at_a_site(b, cell, asked, |_, b, other| {
                    let same = b.ins().icmp_imm_s(IntCC::Equal, other, 0);
                    only_if(b, same, runtimes);
                })
            }
        };
        let tag = b.ins().load(types::I8, at, TAG);
        let is = b
            .ins()
            .icmp_imm_s(IntCC::Equal, tag, i64::from(value::FUNC));
        only_if(b, is, runtimes);
        let held = b.ins().load(types::I64, at, PAYLOAD);
        let body = self.body_of(b, held, args.len() as u32, runtimes);
        // The body looks whether there is room for its registers. These are
        // written before that.
        let (frame, ctx) = (b.use_var(self.frame), b.use_var(self.ctx));
        let behind = i64::from(Self::slot(above + 1 + args.len() as u32));
        let end = b.ins().iadd_imm_s(frame, behind);
        let regs_end = b.ins().load(ADDRESS, ctx, REGS_END);
        let fits = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, end, regs_end);
        only_if(b, fits, runtimes);
        let others = (1..).zip(&call.args).skip(ARGUMENTS);
        let others = others.map(|(n, of)| (n, of.what));
        for (n, what) in std::iter::once((0, What::Block(value::FUNC, held))).chain(others) {
            self.picture.regs[(above + n) as usize] = Reg {
                what,
                stored: false,
                owns: false,
                ..Reg::found(Kinds::ANY)
            };
            self.store(b, pc, above + n);
        }
        self.goes_in(b, d, (body, runtimes), (false, true), &around, &call)
    }

    pub(super) fn look_if_unseen(&mut self, b: &mut Builder, r: u32) -> Made<()> {
        if self.what(r)? == What::Unseen {
            self.look(b, r)?;
        }
        Ok(())
    }
}
