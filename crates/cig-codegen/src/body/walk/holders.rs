// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The frame, and who holds what: when a value is counted, written to its place and let
//! go of.

use super::*;

/// How far back the way to a value is followed. Two maps may hold each other, and nobody goes
/// round for ever.
pub(super) const DEEP: usize = 8;

impl Walk<'_> {
    /// Register `r` is about to have another value. If it had a function that runs in
    /// place, what is known of that one's variables goes with it.
    pub(super) fn has_another(&mut self, r: u32) {
        if self.g.one.is_some() {
            let flow = self.g.flow;
            let of = |up: &Up| flow.captured(up.up).closure == Some(r);
            self.picture.ups.retain(|up| !of(up));
        }
    }

    /// Register `r` gets `what`, by an instruction that goes on at `next`: a value
    /// that owns memory is lent.
    pub(super) fn set(&mut self, b: &mut Builder, next: u32, r: u32, what: What, likely: Kinds) {
        self.has_another(r);
        let often = self.is_made(r);
        let reg = &mut self.picture.regs[r as usize];
        let (owns, was, older) = (reg.owns, reg.what, reg.lies());
        let waits = reg.has_something();
        // What it had may lie there though not every way has brought it so.
        let is_late = waits || reg.owns && reg.is_lent();
        *reg = Reg {
            what,
            null_of: None,
            stored: false,
            owns,
            likely,
            by: By::Nobody,
            from: None,
            older,
            waits,
            is_late,
            counted: false,
            is_new: false,
        };
        // A script that writes a number over a list has done with the list. What
        // is older than the register's own value waits for its place to be used.
        if owns && was.may_own() && what.is_plain() {
            self.goes_from(b, next, r, often);
        } else if owns {
            self.may_have_to_stay(older);
        }
    }

    /// The list or map `older` lies in a register's place, and waits there for the place to
    /// be used. It goes when the runtime is asked for something, since the frame has every
    /// register's own value then. Whoever is lent something from inside of it has that in its
    /// place from there on, and keeps it there: so the place is one that may own something.
    fn may_have_to_stay(&mut self, older: Option<Value>) {
        for reg in &mut self.picture.regs {
            reg.owns |= reg.is_lent() && older.is_some() && reg.from == older;
        }
    }

    /// The value that register `r` was given a moment ago is lent by `by`, and hangs on
    /// `from` ([`Reg::from`]).
    pub(super) fn is_lent(&mut self, r: u32, by: By, from: Option<Value>) {
        let reg = &mut self.picture.regs[r as usize];
        (reg.by, reg.from) = (by, from);
    }

    /// The list or the map that register `r` has, if it has one.
    pub(super) fn block_in(&self, r: u32) -> Option<Value> {
        match self.picture.regs[r as usize].what {
            What::Block(_, at) | What::Any(_, at) => Some(at),
            _ => None,
        }
    }

    /// The value that register `r` was given a moment ago was read out of `of`.
    pub(super) fn came_out_of(&mut self, r: u32, of: Option<Value>, by: By) {
        if let (Some(at), Some(of)) = (self.block_in(r), of) {
            let (what, pc, lies) = (at, self.here, true);
            let holds = |reg: &Reg| reg.stored && reg.what.at() == Some(of);
            let held = self.picture.regs.iter().position(holds);
            let out = ReadOut {
                what,
                of,
                by,
                pc,
                held: held.map(|r| r as u32),
                lies,
            };
            self.picture.is_read_out(out);
        }
    }

    /// Whether what register `r` has was reached by way of what lies in `link`, a field of a
    /// map or an item of a list, or lies there itself.
    fn was_reached_by(&self, r: u32, link: (Value, By)) -> bool {
        if let Some(says) = self.g.holds_early {
            return says;
        }
        let mut at = self.block_in(r);
        for _ in 0..DEEP {
            let Some(out) = at.and_then(|at| self.picture.came_from(at)) else {
                return false;
            };
            if (out.of, out.by) == link {
                return true;
            }
            at = Some(out.of);
        }
        false
    }

    /// A value that owns memory is about to go from a place like `by`. Whoever was
    /// lent what lay there, and is read from `next` on, holds it from here on. What
    /// that makes room for may be the last holder of something, and then the body may
    /// have to leave: the bytecode goes on at `at`, and all in front of that is done.
    ///
    /// What goes takes along what only that holds, so whoever was lent something from inside
    /// of it holds that too: `v = s.head.value; s.head = s.head.next`. `of` is the list or the
    /// map that the place is in, where it is a field or an item.
    pub(super) fn hold_what_is_lent(
        &mut self,
        b: &mut Builder,
        (at, next): (u32, u32),
        by: By,
        of: Option<Value>,
    ) {
        let due = self.all_lent(next).into_iter();
        let due = due.filter(|r| self.may_go_with(*r, by, of)).collect();
        self.hold(b, at, due);
        // Another map's field of the same name may be this very one, and then what a register
        // is lent may have no holder behind this but itself: its place has it from there on.
        for r in self.all_lent(next) {
            self.picture.regs[r as usize].owns |= self.may_hang_on(r, by);
        }
    }

    /// The runtime is about to change a list or a map, and may let go of whatever lies in one,
    /// and of what hangs on that. Whoever is lent something from there holds it from here on, if
    /// it's read from `next` on or is one of `given`, which the runtime has meanwhile. The
    /// bytecode goes on at `at` if the body has to leave.
    pub(super) fn hold_what_may_go(
        &mut self,
        b: &mut Builder,
        (at, next): (u32, u32),
        given: impl Iterator<Item = u32>,
    ) {
        let mut due = self.all_lent(next);
        let is_lent = |r: &u32| !self.picture.regs[*r as usize].counted;
        due.extend(given.filter(is_lent));
        due.sort_unstable();
        due.dedup();
        // (It may also look for what holds nothing but itself: [`Walk::while_it_looks`].)
        let may_go = |r: &u32| {
            let reg = &self.picture.regs[*r as usize];
            reg.may_lose_it() || reg.is_lent() && !self.hangs_on_a_place(next, *r)
        };
        due.retain(may_go);
        self.hold(b, at, due);
    }

    /// Whether what register `r` is lent may go with what lies in a place like `by`, of
    /// whatever list or map: the way to it leads through such a one, or nobody knows all of
    /// that way. What a register's place has, or what is lent for good, goes with nothing.
    fn may_hang_on(&self, r: u32, by: By) -> bool {
        let is_kept = |by: By| matches!(by, By::Always | By::Place(_));
        if is_kept(by) || is_kept(self.picture.regs[r as usize].by) {
            return false;
        }
        if let Some(says) = self.g.holds_early {
            return says;
        }
        let mut at = self.block_in(r);
        for _ in 0..DEEP {
            let Some(block) = at else { return true };
            let Some(out) = self.picture.came_from(block) else {
                let mut regs = self.picture.regs.iter();
                return !regs
                    .any(|reg| reg.lies() == at || reg.by == By::Always && reg.what.at() == at);
            };
            if out.by == by {
                return true;
            }
            at = Some(out.of);
        }
        true
    }

    /// Whether what register `r` is lent may go when something goes from a place like `by`,
    /// of the list or map `of` if it is in one: it was lent from there, or it hangs on what
    /// lies there, or nobody knows.
    fn may_go_with(&self, r: u32, by: By, of: Option<Value>) -> bool {
        if let By::Place(place) = by {
            return self.picture.may_go_from(place, r);
        }
        let reg = &self.picture.regs[r as usize];
        let hangs = match reg.by {
            By::Field(_) | By::Item => of.is_some_and(|of| self.was_reached_by(r, (of, by))),
            _ => false,
        };
        hangs || reg.by == by || reg.by == By::Nobody
    }

    /// The registers that are lent what they have, and are read from `next` on. One that is
    /// counted and about to be written has its holder already.
    pub(super) fn all_lent(&self, next: u32) -> Vec<u32> {
        let is = |r: &u32| {
            let reg = &self.picture.regs[*r as usize];
            reg.is_lent() && !reg.counted && self.is_live(next, *r)
        };
        (0..self.g.flow.reg_count).filter(is).collect()
    }

    /// Each of the registers `due`, which are lent what they have, gets a holder of its own.
    /// The bytecode goes on at `at` if the body has to leave.
    pub(super) fn hold(&mut self, b: &mut Builder, at: u32, due: Vec<u32>) {
        let owns = |r: &u32| self.picture.regs[*r as usize].owns;
        if b.is_cold() && due.iter().any(owns) {
            let due = self.with_what_hangs_there(at, due);
            return self.meanwhile_held(b, at, &due, |_, _| {});
        }
        self.store_all(b, at, due);
    }

    /// `calls` something of the runtime's that may look for what holds nothing but itself, and the
    /// code goes on at `next` behind it. What that gives, and whether something that a register is
    /// lent has no holder any more: the body has to leave then, and the register has it for itself.
    ///
    /// The runtime goes by how many hold something, and knows of no register that is only lent it.
    /// Mostly that hangs on what the place of another register holds, and stays with that. But take
    /// `node = tree.to[0]`, where `node.up` is the tree. If something else gets the place that the
    /// tree had, the tree still has a holder, and nobody gave one to `node`. The runtime would let go
    /// of both. So whatever hangs on nothing that surely lies in some place has a holder more
    /// meanwhile.
    ///
    /// Register `but` gets something else.
    pub(super) fn while_it_looks<T>(
        &mut self,
        b: &mut Builder,
        (next, but): (u32, Option<u32>),
        calls: impl FnOnce(&mut Self, &mut Builder) -> T,
    ) -> (T, Option<Value>) {
        let mut all: Vec<What> = Vec::new();
        for r in self.all_lent(next) {
            let what = self.picture.regs[r as usize].what;
            if Some(r) != but && !self.hangs_on_a_place(next, r) && !all.contains(&what) {
                all.push(what);
            }
        }
        for what in &all {
            self.count(b, *what);
        }
        let gave = calls(self, b);
        let mut lost = None;
        for what in &all {
            self.one_less(b, *what, &mut lost);
        }
        (gave, lost)
    }

    /// Whether what register `r` is lent hangs on something that is surely held where the code goes on
    /// at `next`: by a variable that the function captured, by whoever called, or by the place of a
    /// register that is read again.
    ///
    /// Of one that nobody reads again the picture says what its place had. Behind a way aside that
    /// may be something else: a call in place that the runtime ran an instruction of has its arguments
    /// there. And what a value was read out of counts if that was on the way here, and if it must lie
    /// there still.
    fn hangs_on_a_place(&self, next: u32, r: u32) -> bool {
        let has = |q: usize, reg: &Reg, at: Value| {
            let its = reg.stored && self.is_live(next, q as u32) || reg.by == By::Always;
            its && reg.what.at() == Some(at)
        };
        let mut at = self.block_in(r);
        for _ in 0..DEEP {
            let Some(block) = at else { return false };
            let mut regs = self.picture.regs.iter().enumerate();
            let mut ups = self.picture.ups.iter().filter_map(|up| up.holds.what());
            if regs.any(|(q, reg)| has(q, reg, block)) || ups.any(|up| up.at() == at) {
                return true;
            }
            let out = self.picture.came_from(block).filter(|out| out.lies);
            at = out.map(|out| out.of);
        }
        false
    }

    /// The registers `due` and whoever is lent what may go when those get their values: what
    /// lies in their places goes then, and that may hold something for others.
    fn with_what_hangs_there(&self, next: u32, mut due: Vec<u32>) -> Vec<u32> {
        let lent = self.all_lent(next);
        let mut n = 0;
        while let Some(r) = due.get(n).copied() {
            n += 1;
            if self.picture.regs[r as usize].owns {
                let more = |q: &u32| !due.contains(q) && self.may_go_with(*q, By::Place(r), None);
                let more: Vec<u32> = lent.iter().copied().filter(more).collect();
                due.extend(more);
            }
        }
        due
    }

    /// One holder more of `what`.
    pub(super) fn count(&mut self, b: &mut Builder, what: What) {
        let at = match what {
            what if self.picture.is_a_number(what) => return,
            What::Block(_, at) => at,
            What::Any(tag, bits) => {
                let owns = Self::owns(b, tag);
                if b.is_cold() {
                    self.owned_or_nothing(b, owns, bits)
                } else {
                    let (aside, on) = (b.create_block(), b.create_block());
                    b.ins().brif(owns, aside, on);
                    b.switch_to_block(aside);
                    one_more(b, bits);
                    b.ins().jump(on, &[]);
                    b.switch_to_block(on);
                    return;
                }
            }
            _ => return,
        };
        one_more(b, at);
    }

    /// `what` gets another place that holds it, in an instruction that goes on at `next`:
    /// one holder more. If it is what register `r` has, and nobody reads that again, that
    /// one's place gives it the holder it was, and has nothing any more ([`Walk::giver`]).
    pub(super) fn holds_too(&mut self, b: &mut Builder, next: u32, r: Option<u32>, what: What) {
        let Some(r) = r.and_then(|r| self.giver(next, r, what)) else {
            return self.count(b, what);
        };
        self.gives_it_away(b, r);
        let moved = self.picture.regs[r as usize].lies();
        self.picture.regs[r as usize] = Reg {
            owns: false,
            ..Reg::DEAD
        };
        // Whoever was lent it from there is lent it by the new place, and what hangs on it
        // hangs on whatever has that.
        for reg in &mut self.picture.regs {
            if reg.by == By::Place(r) {
                reg.by = By::Nobody;
            }
            if reg.from.is_some() && reg.from == moved {
                reg.from = None;
            }
        }
    }

    /// Where a value's block is if it has one, and a word that nobody reads where
    /// the count would be if not: on a way aside there is no other way for that,
    /// which would meet the first one behind it.
    pub(super) fn owned_or_nothing(&mut self, b: &mut Builder, owns: Value, bits: Value) -> Value {
        let ctx = b.use_var(self.ctx);
        let two = b.ins().iconst(types::I64, 2);
        b.ins().store(two, ctx, CTX_LEFT);
        let nothing = b.ins().iadd_imm_s(ctx, i64::from(CTX_LEFT - COUNT));
        b.ins().select(owns, bits, nothing)
    }

    pub(super) fn owns(b: &mut Builder, tag: Value) -> Value {
        b.ins().icmp_imm_s(
            IntCC::UnsignedGreaterThanOrEqual,
            tag,
            i64::from(value::OWNS),
        )
    }

    /// The value of register `r` is written to its place in the frame, where what
    /// was there is gone, and is counted already.
    pub(super) fn write(&mut self, b: &mut Builder, r: u32) {
        let what = self.picture.regs[r as usize].what;
        let frame = b.use_var(self.frame);
        let (tag, bits) = self.parts(b, what);
        b.ins().store(tag, frame, Self::slot(r) + TAG);
        if what != What::Null {
            b.ins().store(bits, frame, Self::slot(r) + PAYLOAD);
        }
        let reg = &mut self.picture.regs[r as usize];
        (reg.stored, reg.owns, reg.counted) = (true, what.may_own(), false);
    }

    /// The register's place in the frame gets its value, if it has not got it, in
    /// an instruction that goes on at `next`.
    pub(super) fn store(&mut self, b: &mut Builder, next: u32, r: u32) {
        self.store_all(b, next, [r]);
    }

    /// The same of several registers. All of them are counted before anything goes from a
    /// place, so nothing that goes takes one of them along, and none has to be held
    /// meanwhile.
    pub(super) fn store_all(
        &mut self,
        b: &mut Builder,
        next: u32,
        all: impl IntoIterator<Item = u32>,
    ) {
        let is_due = |r: &u32| !self.picture.regs[*r as usize].stored;
        let due: Vec<u32> = all.into_iter().filter(is_due).collect();
        for r in &due {
            let reg = self.picture.regs[*r as usize];
            if !reg.counted {
                self.count(b, reg.what);
            }
            self.picture.regs[*r as usize].counted = true;
        }
        for r in due {
            if self.picture.regs[r as usize].owns {
                self.let_go_of(b, next, r);
            }
            self.write(b, r);
        }
    }

    /// Register `r` gets `what`, by an instruction that goes on at `next`: a value that
    /// is counted for it already and lies nowhere yet. Its place in the frame takes it.
    pub(super) fn gets(&mut self, b: &mut Builder, next: u32, r: u32, what: What, likely: Kinds) {
        self.has_another(r);
        let was = self.picture.regs[r as usize];
        self.picture.regs[r as usize] = Reg {
            what,
            null_of: None,
            stored: false,
            owns: was.owns,
            likely,
            by: By::Nobody,
            from: None,
            older: was.lies(),
            waits: was.has_something(),
            is_late: false,
            counted: true,
            is_new: false,
        };
        if was.owns {
            self.goes_from(b, next, r, true);
        }
        self.write(b, r);
    }

    /// The runtime lets go of what lies in the places of `n` registers from `r` on, which
    /// needs no frame. Nothing that owns memory lies there after it, and what only that
    /// held is gone too.
    pub(super) fn gives_up(&mut self, b: &mut Builder, (r, n): (u32, u32), often: bool) {
        (r..r + n).for_each(|r| self.is_written_home(r));
        let frame = b.use_var(self.frame);
        let at = b.ins().iadd_imm_s(frame, i64::from(Self::slot(r)));
        self.lets_go_at(b, at, n, often);
    }

    /// The same of `n` values that lie one behind the other from `at` on.
    ///
    /// Where it happens `often` the call is an ordinary one: where a loop makes something
    /// anew in every turn, what a register, a field or a call had of it goes in the next.
    /// Elsewhere it is made through the keeper, which takes longer, leaves every register
    /// as it is, and is less code.
    pub(super) fn lets_go_at(&mut self, b: &mut Builder, at: Value, n: u32, often: bool) {
        self.all_are_held();
        let ctx = b.use_var(self.ctx);
        if often {
            let helpers = b.ins().load(ADDRESS, ctx, CTX_HELPERS);
            let f = b.ins().load(ADDRESS, helpers, HLP_LET_GO);
            let n = b.ins().iconst(types::I32, i64::from(n));
            b.ins().call_indirect(self.goes_sig, f, &[ctx, n, at]);
            return;
        }
        b.ins().store(at, ctx, CTX_LEFT);
        let what = keeper::what(b, HLP_LET_GO as usize, n);
        b.ins().call(self.keeper, &[ctx, what]);
    }

    /// The place of register `r` gives the holder that it has to somebody else, and has nothing any
    /// more. If it wasn't written yet it never had anything.
    pub(super) fn gives_it_away(&mut self, b: &mut Builder, r: u32) {
        match self.picture.unwritten.iter().position(|x| *x == r) {
            Some(n) => drop(self.picture.unwritten.remove(n)),
            None => self.is_empty_now(b, r),
        }
    }

    /// Nothing that owns memory lies in the register's place any more.
    pub(super) fn is_empty_now(&mut self, b: &mut Builder, r: u32) {
        let frame = b.use_var(self.frame);
        let null = b.ins().iconst(types::I8, i64::from(value::NULL));
        b.ins().store(null, frame, Self::slot(r) + TAG);
    }

    /// Whether a register that is read from `pc` on, and is not `r`, is lent what
    /// it has.
    pub(super) fn is_any_lent_but(&self, pc: u32, r: u32) -> bool {
        let regs = (0..self.g.flow.reg_count).zip(&self.picture.regs);
        let mut lent = regs.filter(|(q, reg)| *q != r && reg.is_lent());
        lent.any(|(q, _)| self.is_live(pc, q))
    }

    /// The lent values that are read from `pc` on are written to the frame, each
    /// with its count, in a block that seldom runs. So is what is counted and about
    /// to be written.
    pub(super) fn settle(&mut self, b: &mut Builder, pc: u32) {
        let own = self.g.flow.reg_count;
        let is_due = |w: &Self, r: u32, reg: &Reg| {
            reg.counted || reg.is_lent() && r < own && w.is_live(pc, r)
        };
        let all: Vec<u32> = (0u32..)
            .zip(&self.picture.regs)
            .filter(|(r, reg)| is_due(self, *r, reg))
            .map(|(r, _)| r)
            .collect();
        // All are counted before anything goes.
        for r in &all {
            let reg = self.picture.regs[*r as usize];
            if !reg.counted {
                self.count(b, reg.what);
            }
        }
        for r in all {
            if self.picture.regs[r as usize].owns {
                self.let_lie_go(b, r);
            }
            self.write(b, r);
        }
    }

    /// The runtime runs `d` in a block that seldom runs, and writes a register's place. What
    /// another register was lent from there has no holder behind that but the one that it got
    /// for the time. So it isn't lent again: in `was`, the picture that the code goes on with,
    /// that register's own place may own something.
    pub(super) fn keep_what_it_lent(&self, was: &mut Picture, d: &DecodedInstr) {
        let next = d.pc + d.width;
        for (r, _) in typed::writes(d).regs {
            for q in (0..self.g.flow.reg_count).filter(|q| *q != r) {
                let is_lent = was.regs[q as usize].is_lent() && self.is_live(next, q);
                if is_lent && was.may_go_from(r, q) {
                    was.regs[q as usize].owns = true;
                }
            }
        }
    }

    /// The other way round: what [`Walk::settle`] wrote is lent again, as it was in
    /// `was`. A value whose last holder was its place in the frame can't be, and the
    /// body leaves at `pc` ([`Walk::one_less`]).
    pub(super) fn lend_again(&mut self, b: &mut Builder, pc: u32, was: &Picture) {
        // The places that own nothing in `was`, and may now: what they have is read
        // again, or nobody's.
        let places = (0..self.g.flow.reg_count).filter(|r| {
            let (before, now) = (was.regs[*r as usize], self.picture.regs[*r as usize]);
            !before.owns && now.owns
        });
        let is_read = |r: &u32| was.regs[*r as usize].what.may_own() && self.is_live(pc, *r);
        let (lent, nobodys): (Vec<u32>, Vec<u32>) = places.partition(is_read);
        // That goes first: something that is lent may hang on it.
        for r in nobodys {
            self.let_lie_go(b, r);
            self.picture.regs[r as usize] = was.regs[r as usize];
        }
        let mut gone = None;
        for r in lent {
            self.one_less(b, was.regs[r as usize].what, &mut gone);
            self.is_empty_now(b, r);
            self.picture.regs[r as usize] = was.regs[r as usize];
        }
        // What was written on the way here isn't there again.
        for r in was.unwritten.iter().copied() {
            if self.picture.unwritten.contains(&r) {
                continue;
            }
            let (now, then) = (self.picture.regs[r as usize], was.regs[r as usize]);
            if !now.stored || now.what != then.what {
                self.refuses(format!("R{r} has something else on the way aside"));
            }
            self.is_empty_now(b, r);
        }
        self.picture.unwritten.clone_from(&was.unwritten);
        // What was counted on the way here lies again where nobody has counted it.
        if self.picture.unheld.is_empty() {
            for what in &was.unheld {
                self.one_less(b, *what, &mut gone);
            }
            self.picture.unheld.clone_from(&was.unheld);
        }
        if let Some(gone) = gone {
            self.leave_if(b, gone, pc, true);
        }
    }

    /// One holder less of `what`, which a register is lent from here on, in a block that
    /// seldom runs. `gone` says whether that was the last one of any of them. The body leaves
    /// then, once for all, and nothing goes in between: on its way out each register that is
    /// lent something counts it before all else, and has it for itself.
    pub(super) fn one_less(&mut self, b: &mut Builder, what: What, gone: &mut Option<Value>) {
        let at = match what {
            What::Block(_, at) => at,
            What::Any(tag, bits) => {
                let owns = Self::owns(b, tag);
                self.owned_or_nothing(b, owns, bits)
            }
            _ => return,
        };
        let holders = b.ins().load(types::I64, at, COUNT);
        let less = b.ins().iadd_imm_s(holders, -1);
        b.ins().store(less, at, COUNT);
        let none = b.ins().icmp_imm_s(IntCC::Equal, less, 0);
        *gone = Some(match *gone {
            None => none,
            Some(so_far) => b.ins().bor(so_far, none),
        });
    }

    /// What lies in the register's place is let go of, if it owns memory, by an
    /// instruction that goes on at `next`. Null lies there then, or a number, or the
    /// register's value if that is counted and about to be written.
    pub(super) fn let_go_of(&mut self, b: &mut Builder, next: u32, r: u32) {
        self.goes_from(b, next, r, false);
    }

    /// [`Walk::let_go_of`], which knows whether that is most often the last holder: what a
    /// loop makes anew in every turn mostly goes in the next one.
    fn goes_from(&mut self, b: &mut Builder, next: u32, r: u32, often: bool) {
        if b.is_cold() {
            let due = self.all_lent(next).into_iter();
            let due = due.filter(|q| self.may_go_with(*q, By::Place(r), None));
            let due = due.collect();
            let due = self.with_what_hangs_there(next, due);
            self.picture.regs[r as usize].owns = false;
            self.meanwhile_held(b, next, &due, |w, b| w.let_lie_go(b, r));
            return;
        }
        self.hold_what_is_lent(b, (next, next), By::Place(r), None);
        self.goes(b, r, |w, b| {
            // It is the last holder of something, and that may hold what was lent.
            w.meanwhile_held(b, next, &[], |w, b| w.gives_up(b, (r, 1), often));
        });
    }

    /// What lies in the register's place goes, in a block that runs: one holder less, or
    /// what `last` does where there is no other. Nobody asks what it is if the picture
    /// says so.
    pub(super) fn goes(
        &mut self,
        b: &mut Builder,
        r: u32,
        last: impl FnOnce(&mut Self, &mut Builder),
    ) {
        self.all_are_held();
        self.is_written_home(r);
        let frame = b.use_var(self.frame);
        let [others, alone, on] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(alone);
        let reg = self.picture.regs[r as usize];
        // What is older than the register's value may be another thing behind a way aside.
        let known = reg.stored.then_some(reg.what);
        let at = match known {
            Some(What::Block(_, at)) => at,
            known => {
                let has = b.create_block();
                let tag = match known {
                    Some(What::Any(tag, _)) => tag,
                    _ => b.ins().load(types::I8, frame, Self::slot(r) + TAG),
                };
                let owns = Self::owns(b, tag);
                b.ins().brif(owns, has, on);
                b.switch_to_block(has);
                match known {
                    Some(What::Any(_, bits)) => bits,
                    _ => b.ins().load(types::I64, frame, Self::slot(r) + PAYLOAD),
                }
            }
        };
        let holders = b.ins().load(types::I64, at, COUNT);
        let is_last = b.ins().icmp_imm_s(IntCC::Equal, holders, 1);
        b.ins().brif(is_last, alone, others);
        b.switch_to_block(others);
        let less = b.ins().iadd_imm_s(holders, -1);
        b.ins().store(less, at, COUNT);
        self.is_empty_now(b, r);
        b.ins().jump(on, &[]);
        b.switch_to_block(alone);
        self.picture.regs[r as usize].owns = false;
        last(self, b);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
    }

    /// The call `d` is about to be made, of a function whose registers begin behind `below`.
    ///
    /// What is older than a register's own value waits for its place to be used. It doesn't
    /// for as long as a call takes: the function may make something as large, and there would
    /// be two of them at a time. The bytecode let go of it where it wrote the register. What
    /// the call's result takes the place of goes here as well, if the call doesn't read it.
    ///
    /// Only where the picture knows of something ([`Reg::has_something`]): a place that may
    /// own what a run left there seldom does, and asking each at each call takes time.
    pub(super) fn makes_way(&mut self, b: &mut Builder, d: &DecodedInstr, below: u32) {
        let reads_it = typed::reads(d, self.g.f).contains(&d.a);
        self.makes_way_at(b, d.pc, (Some(d), d.a, reads_it), below);
    }

    /// The same where a function with a loop begins in the place of its call, whose result goes
    /// into `R(below)`: it may make something as large, too.
    pub(super) fn makes_way_in_place(&mut self, b: &mut Builder, pc: u32, below: u32) {
        let reads_it = self.is_live(pc, below);
        self.makes_way_at(b, pc, (None, below, reads_it), below);
    }

    /// The same in front of `pc`, where a builtin's walk in place begins: that is over the list
    /// in register `list`, and its own registers begin at `behind`. Here the body can still
    /// leave, as whoever lets go of something may have to, and in the walk it can't.
    ///
    /// So what a register is lent gets a holder here already, if something may lie in its place.
    /// The head of the walk may want it to have one ([`Walk::fit`]), and that would go there.
    pub(super) fn makes_way_for_a_walk(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (list, behind): (u32, u32),
    ) {
        self.makes_way_at(b, pc, (None, list, true), behind.saturating_sub(1));
        for r in 0..behind {
            let reg = self.picture.regs[r as usize];
            if reg.is_lent() && reg.owns && self.is_live(pc, r) {
                self.store(b, pc, r);
            }
        }
    }

    /// In front of `pc`, where the call `d` is, if it's one. The result goes to `a`, which the
    /// call reads or not.
    fn makes_way_at(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (d, a, reads_it): (Option<&DecodedInstr>, u32, bool),
        below: u32,
    ) {
        for r in 0..below.saturating_add(1).min(self.g.flow.reg_count) {
            let reg = self.picture.regs[r as usize];
            if reg.counted || !reg.has_something() {
                continue;
            }
            // What a register had that nobody has written over is there for the bytecode too.
            let is_older = reg.has_older();
            let is_lent = |w: &Self| d.is_some_and(|d| w.is_lent_for(d, &reg, below));
            if r == a && !reads_it || is_older && !self.is_live(pc, r) {
                self.goes_from(b, pc, r, self.is_made(r));
                self.picture.regs[r as usize] = Reg::DEAD;
            } else if is_older && reg.by != By::Place(r) && is_lent(self) {
                self.goes_from(b, pc, r, false);
                self.picture.regs[r as usize].older = None;
            } else if is_older {
                // What lies there may as well be the register's own value, and nobody else
                // have it, whoever was said to lend it.
                self.store(b, pc, r);
            }
        }
    }

    /// None of the registers from `from` on has anything in its place after this: a
    /// function that is called there finds them so. Nobody reads them from `pc` on, but
    /// they may count for read: a `finally` reads what any way out of its `try` left for
    /// whoever it goes on to, and that is alive wherever an error leads there.
    pub(super) fn makes_room(&mut self, b: &mut Builder, pc: u32, from: u32) {
        let all = from..self.picture.regs.len() as u32;
        self.lie_empty(b, pc, all.clone().collect());
        for r in all {
            self.picture.regs[r as usize] = match self.is_live(pc, r) {
                true => Reg {
                    owns: false,
                    ..Reg::found(Kinds::NULL)
                },
                false => Reg::DEAD,
            };
        }
    }

    /// Nothing that owns memory lies in the places of these registers after this, which
    /// nobody reads from `next` on. Where there is seldom anything one question does for
    /// all of them.
    pub(super) fn lie_empty(&mut self, b: &mut Builder, next: u32, regs: Vec<u32>) {
        let (each, together) = self.asked_together(regs);
        for r in each {
            if self.picture.regs[r as usize].owns {
                self.goes_from(b, next, r, self.is_made(r));
            }
        }
        if together.is_empty() {
            return;
        }
        for r in &together {
            self.hold_what_is_lent(b, (next, next), By::Place(*r), None);
        }
        for r in &together {
            self.picture.regs[*r as usize].owns = false;
        }
        self.where_any_owns(b, &together, |w, b| {
            // It may be the last holder of something, and that may hold what was lent.
            w.meanwhile_held(b, next, &[], |w, b| w.give_up(b, &together));
        });
    }

    /// Whether what lies in the register's place was made in this function: nobody else has
    /// it then, as often as not. A loop makes one in each turn, and lets go of it there.
    pub(super) fn is_made(&self, r: u32) -> bool {
        let reg = &self.picture.regs[r as usize];
        let at = match reg.what {
            What::Block(_, at) | What::Any(_, at) => self.made.contains(&at),
            _ => reg.is_new,
        };
        reg.stored && at
    }

    /// Of these registers the ones that are asked by themselves what lies in their places,
    /// and the ones for which one question does: from three on that is less.
    fn asked_together(&self, regs: Vec<u32>) -> (Vec<u32>, Vec<u32>) {
        let is_seldom = |r: &u32| self.picture.regs[*r as usize].is_seldom_left();
        let (mut seldom, mut each): (Vec<u32>, Vec<u32>) = regs.into_iter().partition(is_seldom);
        if seldom.len() < 3 {
            each.append(&mut seldom);
        }
        (each, seldom)
    }

    /// The function returns, and what it gives has a holder. Nobody reads any of its
    /// registers again, and none of their places owns anything after this.
    pub(super) fn leaves_nothing(&mut self, b: &mut Builder) {
        self.write_the_unwritten(b, &[]);
        let regs = (0u32..).zip(&self.picture.regs);
        let all: Vec<u32> = regs.filter(|(_, reg)| reg.owns).map(|(r, _)| r).collect();
        if let (Some(first), Some(last), true) = (all.first(), all.last(), b.is_cold()) {
            // One call for all is the least code. It asks each what it has.
            self.gives_up(b, (*first, last - first + 1), false);
        } else {
            let (each, together) = self.asked_together(all.clone());
            for r in each {
                let often = self.is_made(r);
                self.goes(b, r, |w, b| w.gives_up(b, (r, 1), often));
            }
            self.where_any_owns(b, &together, |w, b| w.give_up(b, &together));
        }
        for r in all {
            self.picture.regs[r as usize] = Reg::DEAD;
        }
        self.audit_nothing_left(b);
    }

    /// The runtime lets go of what lies in the places of these registers, in ascending
    /// order: one call for each run of them, which is the least code.
    pub(super) fn give_up(&mut self, b: &mut Builder, regs: &[u32]) {
        let mut left = regs;
        while let Some(first) = left.first().copied() {
            let n = (first..).zip(left).take_while(|(r, x)| r == *x).count();
            self.gives_up(b, (first, n as u32), false);
            left = left.get(n..).unwrap_or_default();
        }
    }

    /// `goes` lets go of something without a look at the frame, in a block that seldom runs.
    /// Every value that is lent, and read from `next` on, has a holder more meanwhile, since
    /// that may be all that held it. The registers of `keep` keep theirs, and the others give
    /// it back ([`Walk::give_back`]).
    pub(super) fn meanwhile_held(
        &mut self,
        b: &mut Builder,
        next: u32,
        keep: &[u32],
        goes: impl FnOnce(&mut Self, &mut Builder),
    ) {
        let others = self.hold_all(b, next, keep);
        goes(self, b);
        self.give_back(b, next, keep, others);
    }

    /// One holder more of whatever is lent and read from `next` on. Each register of `keep`
    /// has one for itself. Of the others one does for all that are lent the same, and none is
    /// needed for what some register keeps: these are the values that are given back.
    fn hold_all(&mut self, b: &mut Builder, next: u32, keep: &[u32]) -> Vec<What> {
        for r in keep {
            self.count(b, self.picture.regs[*r as usize].what);
        }
        let what = |w: &Self, r: &u32| w.picture.regs[*r as usize].what;
        let mut others: Vec<What> = Vec::new();
        for r in self.all_lent(next) {
            let is = what(self, &r);
            if !others.contains(&is) && !keep.iter().any(|r| what(self, r) == is) {
                self.count(b, is);
                others.push(is);
            }
        }
        others
    }

    /// What [`Walk::hold_all`] took is settled: the registers of `keep` have their values in
    /// their places, and what lay there goes. The `others` have a holder less again.
    ///
    /// Where a value's own holder is gone by then, it is kept too, if the code goes on taking
    /// the place of a register that has it for one that may own something: it can as well be
    /// this. Otherwise the body leaves at `next`. Taking the first of a linked list comes here
    /// each time: `v = s.head.value; s.head = s.head.next`, and all that held `v` was the node.
    fn give_back(&mut self, b: &mut Builder, next: u32, keep: &[u32], others: Vec<What>) {
        for r in keep {
            if self.picture.regs[*r as usize].owns {
                self.let_lie_go(b, *r);
            }
            self.write(b, *r);
        }
        let owns = |r: &u32| self.picture.regs[*r as usize].owns;
        let homes: Vec<u32> = self.all_lent(next).into_iter().filter(owns).collect();
        let is_theirs = |w: &Self, what: &What| {
            let mut all = homes.iter().map(|r| w.picture.regs[*r as usize].what);
            all.any(|its| its == *what)
        };
        let (theirs, rest): (Vec<What>, Vec<What>) =
            (others.into_iter()).partition(|what| is_theirs(self, what));
        let (mut gone, mut lost) = (None, None);
        for what in theirs {
            self.one_less(b, what, &mut gone);
        }
        for what in rest {
            self.one_less(b, what, &mut lost);
        }
        if let Some(lost) = lost {
            self.leave_if(b, lost, next, true);
        }
        let Some(gone) = gone else { return };
        let (kept, on) = (b.create_block(), b.create_block());
        b.set_cold_block(kept);
        b.set_cold_block(on);
        b.ins().brif(gone, kept, on);
        b.switch_to_block(kept);
        let was = self.picture.clone();
        // All of them are counted once more: what lies in those places may hold another's.
        let others = self.hold_all(b, next, &homes);
        self.give_back(b, next, &homes, others);
        b.ins().jump(on, &[]);
        self.picture = was;
        b.switch_to_block(on);
    }
}
