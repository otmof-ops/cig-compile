// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The frame, and who holds what: when a value is counted, written to its place and let
//! go of.

use super::*;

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
        let reg = &mut self.picture.regs[r as usize];
        let (owns, was) = (reg.owns, reg.what);
        *reg = Reg {
            what,
            stored: false,
            owns,
            likely,
            by: By::Nobody,
            counted: false,
        };
        // A script that writes a number over a list has done with the list. What
        // is older than the register's own value waits for its place to be used.
        if owns && was.may_own() && what.is_plain() {
            self.let_go_of(b, next, r);
        }
    }

    /// The value that register `r` was given a moment ago is lent by `by`.
    pub(super) fn is_lent(&mut self, r: u32, by: By) {
        self.picture.regs[r as usize].by = by;
    }

    /// A value that owns memory is about to go from a place like `by`. Whoever was
    /// lent what lay there, and is read from `next` on, holds it from here on. What
    /// that makes room for may be the last holder of something, and then the body may
    /// have to leave: the bytecode goes on at `at`, and all in front of that is done.
    pub(super) fn hold_what_is_lent(&mut self, b: &mut Builder, (at, next): (u32, u32), by: By) {
        let is_due = |w: &Self, r: &u32| {
            let reg = w.picture.regs[*r as usize];
            let by_it = reg.by == by || reg.by == By::Nobody;
            by_it && reg.is_lent() && !reg.counted && w.is_live(next, *r)
        };
        let due: Vec<u32> = (0..self.g.flow.reg_count)
            .filter(|r| is_due(self, r))
            .collect();
        if b.is_cold() {
            if !due.is_empty() {
                self.settle(b, at);
            }
            return;
        }
        for r in due {
            self.store(b, at, r);
        }
    }

    /// One holder more of `what`.
    pub(super) fn count(&mut self, b: &mut Builder, what: What) {
        let at = match what {
            What::Block(_, at) => at,
            What::Any(tag, bits) => {
                let owns = Self::owns(b, tag);
                if b.is_cold() {
                    self.owned_or_nothing(b, owns, bits)
                } else {
                    let (aside, on) = (b.create_block(), b.create_block());
                    b.set_cold_block(aside);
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

    /// Where a value's block is if it has one, and a word that nobody reads where
    /// the count would be if not: on a way aside there is no other way for that,
    /// which would meet the first one behind it.
    fn owned_or_nothing(&mut self, b: &mut Builder, owns: Value, bits: Value) -> Value {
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
    fn write(&mut self, b: &mut Builder, r: u32) {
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
        let reg = self.picture.regs[r as usize];
        if reg.stored {
            return;
        }
        self.count(b, reg.what);
        if b.is_cold() {
            if reg.owns {
                if self.is_any_lent_but(next, r) {
                    self.broken = Some(format!("what goes from R{r} at {next} may be lent"));
                }
                self.let_lie_go(b, r);
            }
            self.write(b, r);
            return;
        }
        if reg.owns {
            // Nothing that goes takes it along.
            self.picture.regs[r as usize].counted = true;
            self.let_go_of(b, next, r);
        }
        self.write(b, r);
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

    /// The other way round: what [`Walk::settle`] wrote is lent again, as it was in
    /// `was`. A value whose last holder is its place in the frame can't be, and the
    /// body leaves at `pc`.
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
        for r in lent {
            let before = was.regs[r as usize];
            let at = match before.what {
                What::Block(_, at) => at,
                What::Any(tag, bits) => {
                    let owns = Self::owns(b, tag);
                    self.owned_or_nothing(b, owns, bits)
                }
                _ => continue,
            };
            let holders = b.ins().load(types::I64, at, COUNT);
            let last = b.ins().icmp_imm_s(IntCC::Equal, holders, 1);
            self.leave_if(b, last, pc, true);
            let less = b.ins().iadd_imm_s(holders, -1);
            b.ins().store(less, at, COUNT);
            let frame = b.use_var(self.frame);
            let null = b.ins().iconst(types::I8, i64::from(value::NULL));
            b.ins().store(null, frame, Self::slot(r) + TAG);
            self.picture.regs[r as usize] = before;
        }
    }

    /// What lies in the register's place is let go of, if it owns memory, by an
    /// instruction that goes on at `next`. Null lies there then, or a number, or the
    /// register's value if that is counted and about to be written.
    pub(super) fn let_go_of(&mut self, b: &mut Builder, next: u32, r: u32) {
        if b.is_cold() {
            let was = self.picture.clone();
            self.settle(b, next);
            self.seldom(b, HLP_CLEAR, r, types::I32);
            self.picture.regs[r as usize].owns = false;
            self.lend_again(b, next, &was);
            self.picture = was;
            self.picture.regs[r as usize].owns = false;
            return;
        }
        self.hold_what_is_lent(b, (next, next), By::Place(r));
        let frame = b.use_var(self.frame);
        let tag = b.ins().load(types::I8, frame, Self::slot(r) + TAG);
        let owns = Self::owns(b, tag);
        let (aside, last, on) = (b.create_block(), b.create_block(), b.create_block());
        b.set_cold_block(aside);
        b.set_cold_block(last);
        b.ins().brif(owns, aside, on);
        b.switch_to_block(aside);
        let at = b.ins().load(types::I64, frame, Self::slot(r) + PAYLOAD);
        let holders = b.ins().load(types::I64, at, COUNT);
        let alone = b.ins().icmp_imm_s(IntCC::Equal, holders, 1);
        let others = b.create_block();
        b.set_cold_block(others);
        b.ins().brif(alone, last, others);
        b.switch_to_block(others);
        let less = b.ins().iadd_imm_s(holders, -1);
        b.ins().store(less, at, COUNT);
        let null = b.ins().iconst(types::I8, i64::from(value::NULL));
        b.ins().store(null, frame, Self::slot(r) + TAG);
        b.ins().jump(on, &[]);
        // It is the last holder of something. What was lent may lie in that.
        b.switch_to_block(last);
        let was = self.picture.clone();
        self.settle(b, next);
        if !was.regs[r as usize].counted {
            self.seldom(b, HLP_CLEAR, r, types::I32);
            self.picture.regs[r as usize].owns = false;
        }
        self.lend_again(b, next, &was);
        // The places of others that are about to be written have their values now:
        // that is one holder, and the writing another.
        for (q, reg) in (0u32..).zip(&was.regs) {
            if reg.counted && q != r {
                self.count(b, reg.what);
            }
        }
        b.ins().jump(on, &[]);
        self.picture = was;
        self.picture.regs[r as usize].owns = false;
        b.switch_to_block(on);
    }
}
