// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A call of the runtime that leaves every machine register as it was
//! (decision 0014).
//!
//! Most of what a body runs as machine code has a test that can fail, and
//! behind the test a call of the runtime that is seldom made. Under the
//! system's convention such a call leaves few of the general registers as
//! they were and none of the float registers whole. The register allocator
//! sees the blocks of a function in one line, and the block with the call
//! lies between the instruction and what comes after it. So a value that
//! lives over the instruction meets the call there and goes to the stack for
//! it, in every turn of a loop that never makes the call.
//!
//! A body makes its seldom calls through a function of its own instead, the
//! *keeper*, by a convention that leaves every register as it was
//! ([`Signature::that_keeps_registers`]). The keeper saves what the runtime's function
//! may use and puts it back: some 60 instructions, which a call that is
//! seldom made can bear and one that is made in every turn cannot. A call is
//! seldom by what it is for (`again`, whose calls the runtime counts and
//! gives a body up for), by the instruction it stands behind, or by the loop
//! it is made in ([`quiet`]).
//!
//! **It takes as little as it can.** Each argument of a call has a machine
//! register of its own that has to be free there, on a way that is hardly
//! ever run, and what lived in it lives elsewhere in the loop around: with
//! five arguments `countto` executed 8% more than with four. So the helper's
//! place in the table and the number it takes are one argument, and what the
//! helper returns goes to the context, in the field a view's first value
//! comes in ([`CONTEXT_LEFT`]): a body reads that right after the call that
//! put it there, and leaves nothing in it. An address that a helper takes
//! after the number goes the same way.
//!
//! Each body has a keeper of its own, behind its code ([`crate::behind`]).

use cig_native::layout::{CONTEXT_HELPERS, CONTEXT_LEFT};

use crate::ir::{types, Builder, Callee, Func, Function, Signature, Value, ADDRESS};

/// `keeper(ctx, what)`: calls the helper that `what` names ([`what`]) with
/// the context, its number, and what `ctx.left` holds, and stores there what
/// it returns.
fn signature() -> Signature {
    Signature::that_keeps_registers(&[ADDRESS, types::I64])
}

/// The keeper's argument: the helper at `at` of the table, for `n`.
pub(crate) fn what(b: &mut Builder, at: usize, n: u32) -> Value {
    b.ins().iconst(types::I64, (at as i64) << 32 | i64::from(n))
}

/// The keeper as the body `b` builds calls it.
pub(crate) fn import(b: &mut Builder) -> Func {
    let signature = b.import_signature(signature());
    b.import_function(Callee::Keeper, signature)
}

/// The keeper itself.
pub(crate) fn function() -> Function {
    let mut b = Builder::new(signature());
    // By either system's convention a function looks at no more of a
    // register than its parameter has, and at no argument it does not
    // take. One that returns less than a word leaves the rest of the
    // register undefined, which the body does not read.
    let helper = Signature::new(&[ADDRESS, types::I64, types::I64], &[types::I64]);
    let helper = b.import_signature(helper);
    let entry = b.create_block();
    let params = b.take_params(entry);
    let (ctx, what) = (params[0], params[1]);
    b.switch_to_block(entry);
    let left = CONTEXT_LEFT as i32;
    let helpers = b.ins().load(ADDRESS, ctx, CONTEXT_HELPERS as i32);
    let at = b.ins().ushr_imm_u(what, 32);
    let place = b.ins().iadd(helpers, at);
    let f = b.ins().load(ADDRESS, place, 0);
    let address = b.ins().load(types::I64, ctx, left);
    let got = b.ins().call_indirect(helper, f, &[ctx, what, address])[0];
    b.ins().store(got, ctx, left);
    b.ins().return_(&[]);
    b.finish()
}

/// For each loop of `spans`, by the pcs it runs from and to, whether a turn
/// of it holds none of `pcs`, the loops inside it aside: whether it is the
/// innermost loop around none.
///
/// With the pcs of what the runtime runs by its nature it says whether a
/// value that owns memory is seldom made there. Where it is not, the runtime
/// has to free one in every turn.
pub(crate) fn quiet(spans: &[(u32, u32)], pcs: impl Iterator<Item = u32>) -> Vec<bool> {
    let mut quiet = vec![true; spans.len()];
    for pc in pcs {
        let around = spans.iter().zip(&mut quiet);
        let around = around.filter(|((start, end), _)| (*start..*end).contains(&pc));
        if let Some((_, is)) = around.min_by_key(|((start, end), _)| end - start) {
            *is = false;
        }
    }
    quiet
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behind::Behind;
    use crate::cranelift::Cranelift;
    use cig_native::Arch;

    #[test]
    fn the_keeper_has_room_for_every_register_the_runtime_may_use() {
        // Sixteen float registers and nine general ones on x86-64; on
        // aarch64 32 and 18, the float registers whole there too.
        for (arch, least) in [
            (Arch::X86_64, 16 * 16 + 9 * 8),
            (Arch::Aarch64, 32 * 16 + 18 * 8),
        ] {
            let back_end = Cranelift::new(arch, true).expect("a target");
            let behind = Behind::new(&back_end, false).expect("a keeper");
            let frame = behind.one(Callee::Keeper).frame_bytes;
            assert!(frame >= least, "{arch:?}: {frame}");
            assert!(frame < cig_native::MAX_FRAME, "{arch:?}");
        }
    }

    #[test]
    fn a_loop_is_quiet_when_nothing_of_its_own_is_the_runtimes() {
        // `(2 .. (4 .. 8) .. 12) .. (14 .. 18)`.
        let spans = [(2, 12), (4, 8), (14, 18)];
        let with = |pcs: &[u32]| quiet(&spans, pcs.iter().copied());
        assert_eq!(with(&[]), [true, true, true]);
        // In the innermost it is that loop's alone, from its first pc on.
        assert_eq!(with(&[4]), [true, false, true]);
        assert_eq!(with(&[7]), [true, false, true]);
        // One loop further out, before the inner one and behind it.
        assert_eq!(with(&[3]), [false, true, true]);
        assert_eq!(with(&[8]), [false, true, true]);
        // In no loop, and in the other one.
        assert_eq!(with(&[1, 12, 13, 18]), [true, true, true]);
        assert_eq!(with(&[17]), [true, true, false]);
        assert_eq!(with(&[5, 9, 14]), [false, false, false]);
    }
}
