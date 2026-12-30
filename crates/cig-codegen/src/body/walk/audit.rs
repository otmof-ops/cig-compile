// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! In a build that audits itself: what the picture says is held to what is there.

use super::*;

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
        called::comes_back(b, bits);
        b.switch_to_block(on);
    }

    /// The runtime promises that nobody borrows a list or a map while machine code runs
    /// (interface 13), so a body reads and writes them without a question. In a build
    /// that audits the one at `block` is held to it.
    pub(super) fn nobody_borrows(&mut self, b: &mut Builder, block: Value) {
        if self.g.audits {
            let busy = b.ins().load(types::I64, block, BUSY);
            let is = b.ins().icmp_imm_s(IntCC::NotEqual, busy, 0);
            self.is_so(b, is);
        }
    }

    /// A map that passes for one of a literal's has its fields where that one puts them,
    /// so it has a shape. In a build that audits the one at `block` is held to it.
    pub(super) fn has_a_shape(&mut self, b: &mut Builder, block: Value) {
        if self.g.audits {
            let is = b.ins().uload32(block, SHAPE);
            let none = b.ins().icmp_imm_s(IntCC::Equal, is, 0);
            self.is_so(b, none);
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
    /// anything that it doesn't know of.
    pub(super) fn audit(&mut self, b: &mut Builder, pc: u32) {
        if !self.g.audits {
            return;
        }
        let frame = b.use_var(self.frame);
        let mut wrong: Option<Value> = None;
        for r in 0..self.g.flow.reg_count {
            let reg = self.picture.regs[r as usize];
            let mut says = |b: &mut Builder, not_so: Value| {
                wrong = Some(match wrong {
                    None => not_so,
                    Some(so_far) => b.ins().bor(so_far, not_so),
                });
            };
            if !reg.owns {
                let tag = b.ins().load(types::I8, frame, Self::slot(r) + TAG);
                let owns = Self::owns(b, tag);
                says(b, owns);
            }
            let is_said = !matches!(reg.what, What::Unseen | What::Dead);
            if reg.stored && is_said && (reg.owns || self.is_live(pc, r)) {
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
        if let Some(wrong) = wrong {
            self.is_so(b, wrong);
        }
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

    /// In a build that audits: the field still holds what it held, if it has a place.
    pub(super) fn audit_field(&mut self, b: &mut Builder, field: Field) {
        if !self.g.audits || !field.or_nowhere {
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
        self.audit_holds(b, field.at, field.holds);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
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
