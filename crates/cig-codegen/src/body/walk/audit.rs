// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! In a build that audits itself: what the picture says is held to what is there.

use super::*;
use crate::ir::{COMMON, COMMON_STEPS};

/// Where a body says in the context, in a build that audits, which record and which registers a
/// function has that it calls: in the word that nobody has a use for, and zero where nobody has said
/// anything ([`Walk::word_for`]).
const SAID: i32 = cig_native::layout::CONTEXT_FREE as i32;

/// The part of that word that says which record it is about.
const WHOSE: i64 = 0xFFFF;

impl Walk<'_> {
    /// In a build that audits: the body stops with a defect where `wrong`.
    pub(super) fn is_so(&mut self, b: &mut Builder, wrong: Value) {
        let (defect, on) = (b.create_block(), b.create_block());
        b.set_cold_block(defect);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(wrong, defect, on);
        b.switch_to_block(defect);
        let pc = self.g.at(self.here).pc;
        let bits = b.ins().iconst(types::I64, Stop::Defect(pc).bits() as i64);
        // (One way back for all of them: a function that audits itself has thousands.)
        self.ends_with(b, Vec::new(), bits);
        b.switch_to_block(on);
    }

    /// In a build that audits, in front of the call of a body: what bodies have `common` lies in
    /// the machine's own frame too from here on, whatever becomes of the registers for it. And
    /// the context says of the call which registers it has and which record, so many bytes and so
    /// many records further on. (A back end without registers for it leaves nothing to ask.)
    pub(super) fn lends_in_common(
        &mut self,
        b: &mut Builder,
        common: [Variable; COMMON],
        (registers, records): (i64, i64),
    ) -> Option<Slot> {
        (self.g.audits && self.g.keeps_the_common).then(|| {
            let slot = b.create_slot(8 * COMMON as u32);
            for (at, var) in (0..).step_by(8).zip(common) {
                let v = b.use_var(var);
                b.ins().stack_store(v, slot, at);
            }
            let own = [self.ctx, self.frame, self.record];
            let [ctx, r0, record] = own.map(|var| b.use_var(var));
            let theirs = b.ins().iadd_imm_s(r0, registers);
            let record = b.ins().iadd_imm_s(record, records * FRAME);
            let said = Self::word_for(b, theirs, record);
            b.ins().store(said, ctx, SAID);
            slot
        })
    }

    /// The word for a call with the registers at `r0` and this `record` ([`SAID`]): which place of
    /// sixteen bytes, and below that which record, each as far as two bytes can say it.
    fn word_for(b: &mut Builder, r0: Value, record: Value) -> Value {
        let [place, which] = [(r0, value::SIZE as i64), (record, FRAME)]
            .map(|(at, size)| b.ins().ushr_imm_u(at, size.trailing_zeros().into()));
        let place = b.ins().imul_imm_s(place, WHOSE + 1);
        let last = b.ins().iconst(types::I64, WHOSE);
        let which = b.ins().band(which, last);
        let word = b.ins().bor(place, which);
        b.ins().ireduce(types::I32, word)
    }

    /// Nobody has said anything of a call any more.
    fn says_nothing(&mut self, b: &mut Builder) {
        let ctx = b.use_var(self.ctx);
        let nothing = b.ins().iconst(types::I32, 0);
        b.ins().store(nothing, ctx, SAID);
    }

    /// Behind that call, which `gave` this: three of the four are what they were, and there are no
    /// more steps left than before.
    pub(super) fn has_all_in_common(
        &mut self,
        b: &mut Builder,
        slot: Option<Slot>,
        gave: &[Value],
    ) {
        let Some(slot) = slot else {
            return;
        };
        self.says_nothing(b);
        let theirs = &gave[gave.len() - COMMON..];
        let mut wrong = b.ins().iconst(types::I8, 0);
        for (n, v) in theirs.iter().enumerate() {
            let was = b.ins().stack_load(slot, 8 * n as i32);
            let is = match n {
                COMMON_STEPS => b.ins().icmp(IntCC::SignedGreaterThan, *v, was),
                _ => b.ins().icmp(IntCC::NotEqual, *v, was),
            };
            wrong = b.ins().bor(wrong, is);
        }
        self.is_so(b, wrong);
    }

    /// In a build that audits, behind a helper: the body's record is the innermost, as it was in
    /// front of it, whatever ran meanwhile.
    pub(super) fn is_innermost_still(&mut self, b: &mut Builder) {
        if self.g.audits {
            let (ctx, own) = (b.use_var(self.ctx), b.use_var(self.record));
            let top = b.ins().load(ADDRESS, ctx, called::CTX_TOP);
            let wrong = b.ins().icmp(IntCC::NotEqual, top, own);
            self.is_so(b, wrong);
        }
    }

    /// In a build that audits, where a function is called: whoever called it has written the steps
    /// into the record, and if a body said something of this call, it has those registers
    /// ([`Walk::lends_in_common`]). The runtime says nothing of a call. Nor does a body that isn't
    /// held to its picture, as one that is too long for that: what was said of its own call is
    /// still there when it calls another function.
    pub(super) fn is_given_in_common(&mut self, b: &mut Builder) {
        if !self.g.audits {
            return;
        }
        let common = [self.ctx, self.frame, self.steps, self.record];
        let [ctx, r0, left, record] = common.map(|var| b.use_var(var));
        let entered = b.ins().load(types::I64, record, FRAME_ENTERED);
        let wrong = b.ins().icmp(IntCC::NotEqual, entered, left);
        let said = b.ins().load(types::I32, ctx, SAID);
        let has_said = b.ins().icmp_imm_s(IntCC::NotEqual, said, 0);
        let is = Self::word_for(b, r0, record);
        let last = b.ins().iconst(types::I32, WHOSE);
        let [whose, own] = [said, is].map(|word| b.ins().band(word, last));
        let of_this = b.ins().icmp(IntCC::Equal, whose, own);
        let of_this = b.ins().band(has_said, of_this);
        let elsewhere = b.ins().icmp(IntCC::NotEqual, said, is);
        let elsewhere = b.ins().band(of_this, elsewhere);
        let wrong = b.ins().bor(wrong, elsewhere);
        self.says_nothing(b);
        self.is_so(b, wrong);
    }

    /// The runtime promises that nobody borrows a list or a map while machine code runs
    /// (interface 13), so a body reads and writes them without a question. In a build
    /// that audits the one at `block` is held to it.
    pub(super) fn nobody_borrows(&mut self, b: &mut Builder, block: Value) {
        if self.g.audits {
            // In a list of numbers or bools the word rests far below zero ([`block::FLAT`]).
            let busy = b.ins().load(types::I32, block, BUSY);
            let rests =
                [0, block::FLAT].map(|at| b.ins().icmp_imm_s(IntCC::Equal, busy, i64::from(at)));
            let rests = b.ins().bor(rests[0], rests[1]);
            let is = b.ins().bxor_imm_s(rests, 1);
            self.is_so(b, is);
        }
    }

    /// A map that passes for one of a literal's has its fields where that one puts them,
    /// so it has a shape. In a build that audits the one at `block` is held to it.
    pub(super) fn has_a_shape(&mut self, b: &mut Builder, block: Value) {
        if self.g.audits {
            let word = self.word_of(b, block);
            let shape = self.bare_shape(b, word);
            let none = b.ins().icmp_imm_s(IntCC::Equal, shape, 0);
            self.is_so(b, none);
        }
    }

    /// Where the word of a map is a shape and nothing else, its values lie behind its head,
    /// and that is where a body goes without another look. And no map's word is zero. In a
    /// build that audits the one at `block` is held to both, each time somebody looks into
    /// it. (With a bit above the shape a body goes by the address, which can't be wrong.)
    pub(super) fn told_where(&mut self, b: &mut Builder, block: Value) {
        if self.g.audits {
            let word = self.word_of(b, block);
            let shape = self.bare_shape(b, word);
            let bare = b.ins().ireduce(types::I32, shape);
            let plain = b.ins().icmp(IntCC::Equal, word, bare);
            let first = b.ins().load(ADDRESS, block, MAP_ITEMS);
            let behind = b.ins().iadd_imm_s(block, i64::from(VALUES));
            let elsewhere = b.ins().icmp(IntCC::NotEqual, first, behind);
            let wrong = b.ins().band(plain, elsewhere);
            let none = b.ins().icmp_imm_s(IntCC::Equal, word, 0);
            let wrong = b.ins().bor(wrong, none);
            self.is_so(b, wrong);
        }
    }

    /// The runtime promises that a character of one byte is its own text for that one
    /// ([`cig_native::Context::letters`]), so nobody has to hold it. In a build that audits
    /// the text at `text`, whose byte is `byte`, is held to it.
    pub(super) fn is_the_kept_one(&mut self, b: &mut Builder, text: Value, byte: Value) {
        if self.g.audits {
            let ctx = b.use_var(self.ctx);
            let row = b.ins().load(ADDRESS, ctx, CTX_LETTERS);
            let none = b.ins().icmp_imm_s(IntCC::Equal, row, 0);
            self.is_so(b, none);
            let far = b.ins().imul_imm_s(byte, 8);
            let at = b.ins().iadd(row, far);
            let kept = b.ins().load(types::I64, at, 0);
            let other = b.ins().icmp(IntCC::NotEqual, kept, text);
            self.is_so(b, other);
        }
    }

    /// A register's cell is asked for once, and the register keeps it until an instruction
    /// gives it another. In a build that audits, `at` is held to be where the value of the
    /// cell `up` lies.
    pub(super) fn is_its_cell(&mut self, b: &mut Builder, up: u32, at: Value) {
        if self.g.audits {
            let now = self.seldom(b, HLP_CAPTURED, up, ADDRESS);
            let other = b.ins().icmp(IntCC::NotEqual, now, at);
            self.is_so(b, other);
        }
    }

    /// Whether another value than `what` lies at `at`. Of a null and of a bool the
    /// other bytes say nothing.
    fn is_another(&mut self, b: &mut Builder, at: Value, offset: i32, what: What) -> Value {
        let (tag, bits) = self.parts(b, what);
        let there = b.ins().load(types::I8, at, offset + TAG);
        let other = b.ins().icmp(IntCC::NotEqual, there, tag);
        let payload = b.ins().load(types::I64, at, offset + PAYLOAD);
        let differs = match what {
            What::Null => return other,
            What::Bool(_) => {
                let (one, two) = (
                    b.ins().ireduce(types::I8, payload),
                    b.ins().ireduce(types::I8, bits),
                );
                b.ins().icmp(IntCC::NotEqual, one, two)
            }
            What::Any(..) => {
                let differs = b.ins().icmp(IntCC::NotEqual, payload, bits);
                // Of a null nothing lies behind the tag, and of a bool a byte: the
                // tags of both are the lowest.
                const _: () = assert!(value::NULL < value::BOOL && value::BOOL < value::INT);
                let bool = i64::from(value::BOOL);
                let whole = b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, tag, bool);
                b.ins().band(differs, whole)
            }
            _ => b.ins().icmp(IntCC::NotEqual, payload, bits),
        };
        b.ins().bor(other, differs)
    }

    /// In a build that audits: the place of each register that is read from `pc` on has
    /// the value that the picture says, what it is lent has a holder, and no place owns
    /// anything that it doesn't know of. What was answered on the way is still so.
    pub(super) fn audit(&mut self, b: &mut Builder, pc: u32) {
        if !self.g.audits {
            return;
        }
        let frame = b.use_var(self.frame);
        let mut wrong = self.owns_unsaid(b, frame);
        for r in 0..self.g.flow.reg_count {
            let reg = self.picture.regs[r as usize];
            let mut says = |b: &mut Builder, not_so: Value| {
                wrong = Some(match wrong {
                    None => not_so,
                    Some(so_far) => b.ins().bor(so_far, not_so),
                });
            };
            let is_said = !matches!(reg.what, What::Unseen | What::Dead);
            let is_unwritten = self.picture.unwritten.contains(&r);
            if !is_unwritten && reg.stored && is_said && (reg.owns || self.is_live(pc, r)) {
                let another = self.is_another(b, frame, Self::slot(r), reg.what);
                says(b, another);
            }
            let at = match reg.what {
                // On its way out a body may have the last one: nothing goes before it is
                // counted.
                _ if self.leaves || !reg.is_lent() || !self.is_live(pc, r) => None,
                What::Any(tag, bits) => {
                    let owns = Self::owns(b, tag);
                    Some(self.owned_or_nothing(b, owns, bits))
                }
                what => what.at(),
            };
            if let Some(at) = at {
                // Memory that was freed has none, or more than there can be.
                let holders = b.ins().load(types::I64, at, COUNT);
                let others = b.ins().iadd_imm_s(holders, -1);
                let most = b.ins().ushr_imm_u(others, 32);
                let none = b.ins().icmp_imm_s(IntCC::NotEqual, most, 0);
                says(b, none);
            }
        }
        // On its way out a body may have counted down the last one of these, too.
        let unheld = match self.leaves {
            true => Vec::new(),
            false => self.picture.unheld.clone(),
        };
        for what in unheld {
            let (tag, bits) = self.parts(b, what);
            let owns = Self::owns(b, tag);
            let at = self.owned_or_nothing(b, owns, bits);
            let holders = b.ins().load(types::I64, at, COUNT);
            let none = b.ins().icmp_imm_s(IntCC::SignedLessThan, holders, 1);
            wrong = Some(match wrong {
                None => none,
                Some(so_far) => b.ins().bor(so_far, none),
            });
        }
        for not_so in self.answered_otherwise(b, pc) {
            wrong = Some(match wrong {
                None => not_so,
                Some(so_far) => b.ins().bor(so_far, not_so),
            });
        }
        for tag in self.picture.numbers.clone() {
            let from = b.ins().iadd_imm_s(tag, -i64::from(value::INT));
            let none = b
                .ins()
                .icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, from, 2);
            wrong = Some(match wrong {
                None => none,
                Some(so_far) => b.ins().bor(so_far, none),
            });
        }
        if let Some(wrong) = wrong {
            self.is_so(b, wrong);
        }
    }

    /// Whether something owns memory in a place of which the picture says that nothing does, or that
    /// what the register has isn't written there. A function has many such places, and is asked at
    /// each block: a question for each of them was most of what an audited build is
    /// ([`auditor`]).
    fn owns_unsaid(&mut self, b: &mut Builder, frame: Value) -> Option<Value> {
        // So few are a load each. A call and what it's given takes as much.
        const FEW: usize = 3;
        let regs = (0u32..).zip(&self.picture.regs[..self.g.flow.reg_count as usize]);
        let is_nobodys = |(r, reg): &(u32, &Reg)| !reg.owns || self.picture.unwritten.contains(r);
        let all: Vec<u32> = regs.filter(is_nobodys).map(|(r, _)| r).collect();
        let place = |r: u32| i64::from(Self::slot(r));
        let tags = match all[..] {
            [] => return None,
            _ if all.len() <= FEW => {
                let tag = |r: &u32| b.ins().load(types::I8, frame, Self::slot(*r) + TAG);
                let tags: Vec<Value> = all.iter().map(tag).collect();
                tags.into_iter().reduce(|x, y| b.ins().bor(x, y))?
            }
            // (The rest of an audit puts something there of its own, so this is asked first.)
            _ => {
                let (auditor, ctx) = (self.auditor?, b.use_var(self.ctx));
                let none = b.ins().iconst(types::I64, 0);
                b.ins().store(none, ctx, CTX_LEFT);
                let mut rest = &all[..];
                while let [first, ..] = rest {
                    let (its, others) =
                        rest.split_at(rest.partition_point(|r| r - first < auditor::AT_ONCE));
                    let which = its.iter().fold(0_u64, |which, r| which | 1 << (r - first));
                    let from = b.ins().iadd_imm_s(frame, place(*first));
                    let which = b.ins().iconst(types::I64, which as i64);
                    b.ins().call(auditor, &[ctx, from, which]);
                    rest = others;
                }
                b.ins().load(types::I64, ctx, CTX_LEFT)
            }
        };
        Some(Self::owns(b, tags))
    }

    /// For each answer that the picture has whether it's another one by now: of a bool that was
    /// asked, and which character a value is. Nobody may look at a text that no register has any
    /// more, nor on the way out, where the last holder may have gone.
    fn answered_otherwise(&mut self, b: &mut Builder, pc: u32) -> Vec<Value> {
        let mut all = Vec::new();
        for (answer, is) in self.picture.truths.clone() {
            let other = match is {
                true => IntCC::Equal,
                false => IntCC::NotEqual,
            };
            all.push(b.ins().icmp_imm_s(other, answer, 0));
        }
        for (what, byte) in self.picture.bytes.clone() {
            let has = |(r, reg): (u32, &Reg)| reg.what == what && self.is_live(pc, r);
            if self.leaves || !(0u32..).zip(&self.picture.regs).any(has) {
                continue;
            }
            let (tag, bits) = self.parts(b, what);
            let is_text = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::STR));
            let text = self.owned_or_nothing(b, is_text, bits);
            let only = Self::only_byte(b, text);
            let none = b.ins().iconst(types::I64, NO_BYTE);
            let now = b.ins().select(is_text, only, none);
            all.push(b.ins().icmp(IntCC::NotEqual, now, byte));
        }
        all
    }

    /// In a build that audits: no register's place owns anything, which is what a
    /// function that returns leaves.
    pub(super) fn audit_nothing_left(&mut self, b: &mut Builder) {
        if !self.g.audits {
            return;
        }
        let frame = b.use_var(self.frame);
        let mut all: Option<Value> = None;
        for r in 0..self.g.flow.reg_count {
            let tag = b.ins().load(types::I8, frame, Self::slot(r) + TAG);
            all = Some(match all {
                None => tag,
                Some(so_far) => b.ins().bor(so_far, tag),
            });
        }
        if let Some(all) = all {
            let owns = Self::owns(b, all);
            self.is_so(b, owns);
        }
    }

    /// Whether the field that `d` writes may have what `d` puts there already. For
    /// `m.out = m.out + x` the runtime makes the text longer where it lies, if the field and
    /// the sum's first operand are all that hold it, and gives the field the longer one at
    /// once (cig-script's decision 0033, point 9). That's a text as before, and may lie
    /// elsewhere.
    pub(super) fn has_the_sum(&self, d: &DecodedInstr) -> bool {
        let mut before = self.g.code[..d.pc as usize].iter().rev().flatten();
        before.next().is_some_and(|sum| {
            sum.pc + sum.width == d.pc && typed::grows_where_it_goes(sum, d, self.g.f)
        })
    }

    /// In a build that audits: the field still holds what it held, if it has a place.
    pub(super) fn audit_field(&mut self, b: &mut Builder, field: Field) {
        if !self.g.audits || !field.or_nowhere {
            self.lies_in(b, field.block, field.at);
            return self.audit_holds(b, field.at, field.holds);
        }
        let (there, on) = (b.create_block(), b.create_block());
        if b.is_cold() {
            b.set_cold_block(there);
            b.set_cold_block(on);
        }
        let nowhere = b.ins().icmp_imm_s(IntCC::Equal, field.at, 0);
        b.ins().brif(nowhere, on, there);
        b.switch_to_block(there);
        self.lies_in(b, field.block, field.at);
        self.audit_holds(b, field.at, field.holds);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
    }

    /// In a build that audits: `at` is the place of one of the values that the map at `block`
    /// has, by the address and the number in its head. (Values that moved leave behind what
    /// they were. So a body that looks for them where they lay mostly finds the right one,
    /// and only its place gives it away.)
    pub(super) fn lies_in(&mut self, b: &mut Builder, block: Value, at: Value) {
        if self.g.audits {
            let first = b.ins().load(ADDRESS, block, MAP_ITEMS);
            let len = b.ins().uload32(block, MAP_LEN);
            let far = b.ins().isub(at, first);
            let all = b.ins().imul_imm_s(len, block::ENTRY as i64);
            let outside = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, far, all);
            self.is_so(b, outside);
        }
    }

    /// In a build that audits: what is said to lie at `at` lies there.
    pub(super) fn audit_holds(&mut self, b: &mut Builder, at: Value, holds: Holds) {
        if !self.g.audits {
            return;
        }
        let wrong = match holds {
            Holds::This(what) => self.is_another(b, at, 0, what),
            Holds::One(tag) => {
                let there = b.ins().load(types::I8, at, TAG);
                b.ins().icmp_imm_s(IntCC::NotEqual, there, i64::from(tag))
            }
            Holds::Nobody => return,
        };
        self.is_so(b, wrong);
    }
}
