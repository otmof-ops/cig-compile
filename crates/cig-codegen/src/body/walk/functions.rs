// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Functions that a script makes while it runs, with no frame for it
//! ([`cig_native::Helpers::new_function`]).

use super::*;
use cigscript::cig_bytecode::{UpvalDesc, UpvalKind};

/// So many variables a function captures at the most that is made here: each takes two of the
/// words that the context has for a body to hand something over in.
const MOST: usize = cig_native::MAX_ARGS / 2;

/// The registers whose variables the function captures that the `closure` `d` makes, in the order
/// it has them. `None` where the runtime makes it from a frame: over more than [`MOST`], over
/// a variable that the function around it captured itself, and into a register that `carries` a
/// cell.
pub(in crate::body) fn captured_here(
    f: &BcFunction,
    d: &DecodedInstr,
    carries: impl Fn(u32) -> bool,
) -> Option<Vec<u32>> {
    let child = f.children.get(d.b_u as usize)?;
    let few = child.upvalues.len() <= MOST && d.op == Op::CLOSURE && !carries(d.a);
    let own = |up: &UpvalDesc| up.kind == UpvalKind::ParentLocal;
    let own = few && child.upvalues.iter().all(own);
    own.then(|| child.upvalues.iter().map(|up| u32::from(up.index)))
        .map(Iterator::collect)
}

impl Walk<'_> {
    /// `closure`: the runtime makes the function out of what it captures, and this body lays that
    /// down for it: the value of each variable, or, of one that is shared, the register that
    /// carries its cell. All of it is lent, and the runtime counts the function as one holder
    /// more. No frame stands for that, nothing is written to one, and all that is known stays
    /// known.
    ///
    /// The runtime went to the frame for each of them before. It had to stand up the calls that
    /// machine code had made since then, and that took longer than the function.
    pub(super) fn closure(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let captured = captured_here(self.g.f, d, |r| self.is_shared(r));
        let which = (self.g.child)(d.pc, d.b_u);
        let (Some(captured), Some(which)) = (captured, which) else {
            return self.by_the_runtime(b, d);
        };
        let (pc, next) = (d.pc, d.pc + d.width);
        self.audit(b, pc);
        let mut row = Vec::with_capacity(captured.len());
        for r in captured {
            row.push(if self.is_shared(r) {
                let frame = b.use_var(self.frame);
                let place = b.ins().iadd_imm_s(frame, i64::from(Self::slot(r)));
                (self.int(b, i64::from(block::SHARED)), place)
            } else {
                let what = self.whole_of(b, Of::Reg(r))?;
                let (tag, bits) = self.parts(b, what);
                (b.ins().uextend(types::I64, tag), bits)
            });
        }
        // The whole word of each kind: whoever reads the two together waits for no byte.
        let ctx = b.use_var(self.ctx);
        for (at, (tag, bits)) in (SLOTS..).step_by(value::SIZE).zip(&row) {
            b.ins().store(*tag, ctx, at + TAG);
            b.ins().store(*bits, ctx, at + PAYLOAD);
        }
        let at = b.ins().iadd_imm_s(ctx, i64::from(SLOTS));
        let which = b.ins().iconst(types::I32, i64::from(which as i32));
        let n = b.ins().iconst(types::I32, row.len() as i64);
        let (function, lost) = self.while_it_looks(b, (next, Some(d.a)), |w, b| {
            w.helper(b, HLP_NEW_FUNCTION, w.function_sig, &[which, n, at])
        });
        let none = b.ins().icmp_imm_s(IntCC::Equal, function, 0);
        self.leave_if(b, none, pc, false);
        let made = What::Block(value::FUNC, function);
        self.gets(b, next, d.a, made, Kinds::FUNCTION);
        if let Some(lost) = lost {
            self.leave_if(b, lost, next, true);
        }
        // Most go in the loop's next turn.
        self.made.insert(function);
        Ok(())
    }
}
