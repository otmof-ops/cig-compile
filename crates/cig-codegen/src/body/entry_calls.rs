// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Calls of typed entries that a body makes by itself ([`crate::entries`]).

use super::called::{row, CTX_TOP, CTX_TOP_END, TOO_HIGH};
use super::*;
use crate::entries::Entry;

const CTX_DEPTH_LEFT: i32 = cig_native::layout::CONTEXT_DEPTH_LEFT as i32;
const CTX_SLOTS: i32 = cig_native::layout::CONTEXT_SLOTS as i32;
const ROW_TAKES: i32 = cig_native::layout::FUNCTION_TAKES as i32;
const ROW_ENTRY: i32 = cig_native::layout::FUNCTION_ENTRY as i32;
/// The place of the result, behind those of the arguments.
const RESULT: i32 = CTX_SLOTS + 8 * cig_native::MAX_ARGS as i32;
/// The size of a call's record is two to this power.
const FRAME_BITS: i64 = cig_native::layout::FRAME_SIZE.trailing_zeros() as i64;
const _: () = {
    assert!(CTX_DEPTH_LEFT == 8);
    assert!(CTX_SLOTS == 112);
    assert!(ROW_TAKES == 36);
    assert!(ROW_ENTRY == 40);
    assert!(1 << FRAME_BITS == cig_native::layout::FRAME_SIZE);
};

/// The signature of an entry: `fn(ctx, arguments' slots, result's slot) ->
/// status`.
pub(super) fn entry_signature() -> Signature {
    Signature::new(&[ADDRESS; 3], &[types::I32])
}

impl Emit<'_> {
    /// `callf A, B, K` of a function with a typed entry that takes just what
    /// the arguments are ([`Types::entry`]): the entry is called, and its result
    /// is in `R(A)`.
    ///
    /// The runtime makes the call where the function's row has no such entry
    /// (the VM has not called it yet, or an earlier build's was another), where
    /// no more calls may nest, and where the entry came back with an error. It
    /// did nothing then but count steps, in a count that is not taken.
    pub(super) fn call_of_an_entry(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
    ) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let entry = self.types.entry(pc).cloned();
        let entry = entry.ok_or_else(|| format!("the call at pc {pc} goes to no typed entry"))?;
        let otherwise = b.create_block();
        let join = b.create_block();
        b.set_cold_block(otherwise);
        let gave = self.enter_typed(b, d, &entry, otherwise)?;
        self.write(b, pc, next, d.a, gave);
        b.ins().jump(join, &[]);

        b.switch_to_block(otherwise);
        let stop = self.run(b, pc, next);
        let on = self.after.unwrap_or(join);
        self.hand_back(b, stop, pc, next, &[(next, on)], Some(on))?;
        b.switch_to_block(join);
        Ok(())
    }

    /// The call of `entry` for `d`, and what it gave. To `otherwise` with
    /// nothing changed but `R(A)`, which nobody reads any more: it is made ready
    /// for the result ahead of the call, since an entry is called once.
    fn enter_typed(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        entry: &Entry,
        otherwise: Block,
    ) -> Result<Opd, String> {
        let pc = d.pc;
        let mut args = Vec::with_capacity(entry.takes.len());
        for (n, t) in (0..).zip(&entry.takes) {
            let x = self.operand(b, pc, d.a + 1 + n);
            let tag = match t {
                Ty::Null => value::NULL,
                t => tag_of(*t).ok_or("an argument of no type")?,
            };
            args.push(self.guard(b, x, tag, otherwise));
        }
        self.over(b, pc, d.a, otherwise);
        let ctx = b.use_var(self.ctx);
        let rows = self.table.rows(b)?;
        let of = |word| row(entry.func, word).ok_or(TOO_HIGH);
        let takes = b.ins().load(types::I32, rows, of(ROW_TAKES)?);
        let signature = i64::from(entry.signature as i32);
        let is_ours = b.ins().icmp_imm_s(IntCC::Equal, takes, signature);
        self.only_if(b, is_ours, otherwise);
        // This call takes a place under the limits, and its own calls the rest.
        let top = b.ins().load(ADDRESS, ctx, CTX_TOP);
        let end = b.ins().load(ADDRESS, ctx, CTX_TOP_END);
        let room = b.ins().isub(end, top);
        let records = b.ins().ushr_imm_u(room, FRAME_BITS);
        let left = b.ins().iadd_imm_s(records, -2);
        let fits = b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, left, 0);
        self.only_if(b, fits, otherwise);
        b.ins().store(left, ctx, CTX_DEPTH_LEFT);
        self.flush_steps(b);
        for (at, x) in (CTX_SLOTS..).step_by(8).zip(args) {
            let slot = match x {
                Opd::Null => b.ins().iconst(types::I64, 0),
                Opd::Bool(x) | Opd::Int(x) | Opd::Float(x) => x,
                Opd::Reg(_) => return Err("an argument that is no number".to_string()),
            };
            b.ins().store(slot, ctx, at);
        }
        let code = b.ins().load(ADDRESS, rows, of(ROW_ENTRY)?);
        let slots = b.ins().iadd_imm_s(ctx, i64::from(CTX_SLOTS));
        let result = b.ins().iadd_imm_s(ctx, i64::from(RESULT));
        let sig = b.import_signature(entry_signature());
        let status = b.ins().call_indirect(sig, code, &[ctx, slots, result])[0];
        let (gave, failed) = (b.create_block(), b.create_block());
        b.set_cold_block(failed);
        let is_well = b.ins().icmp_imm_s(IntCC::Equal, status, 0);
        b.ins().brif(is_well, gave, failed);

        // What it said of its error is for nobody: the runtime finds it again.
        b.switch_to_block(failed);
        let none = b.ins().iconst(types::I32, 0);
        b.ins().store(none, ctx, CTX_FLAGS);
        b.ins().jump(otherwise, &[]);

        b.switch_to_block(gave);
        let steps = b.ins().load(types::I64, ctx, CTX_STEPS_LEFT);
        b.def_var(self.steps, steps);
        Ok(match entry.gives {
            Ty::Null => Opd::Null,
            Ty::Bool => Opd::Bool(b.ins().load(types::I64, ctx, RESULT)),
            Ty::Int => Opd::Int(b.ins().load(types::I64, ctx, RESULT)),
            Ty::Float => Opd::Float(b.ins().load(types::F64, ctx, RESULT)),
            Ty::Any | Ty::None => return Err("an entry that gives no number".to_string()),
        })
    }
}
