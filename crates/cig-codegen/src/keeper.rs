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
//! Each body has a keeper of its own, behind its code: `cig` maps the bodies
//! of a script one by one, so a body reaches nothing outside its own bytes.

use cig_native::layout::{CONTEXT_HELPERS, CONTEXT_LEFT};
use cig_native::Arch;

use crate::backend::{self, Backend, Made};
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
fn function() -> Function {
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

/// The keeper, compiled for one machine.
pub(crate) struct Keeper(Made);

impl Keeper {
    pub fn new(back_end: &dyn Backend) -> Result<Keeper, String> {
        let made = back_end.compile_to_keep(&function())?;
        if !made.calls.is_empty() || !made.stray.is_empty() || !made.faults.is_empty() {
            return Err("the keeper calls the runtime alone, and cannot fault".to_string());
        }
        Ok(Keeper(made))
    }

    /// A body, with the keeper behind it where it calls one.
    pub fn behind(&self, arch: Arch, mut body: Made) -> Result<Made, String> {
        if body.calls.is_empty() {
            return Ok(body);
        }
        let pieces = [(&body.code[..], &body.calls[..]), (&self.0.code[..], &[])];
        let keeper = |_, to| (to == Callee::Keeper).then_some(1);
        let (code, _) = backend::join(arch, arch.code_align() as usize, pieces, keeper)?;
        body.code = code;
        body.calls.clear();
        body.frame_bytes += self.0.frame_bytes;
        Ok(body)
    }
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
    use crate::cranelift::Cranelift;

    /// A body of nothing but a call of the function `callee`.
    fn calling(back_end: &dyn Backend, callee: Callee) -> Made {
        let mut b = Builder::new(Signature::new(&[ADDRESS], &[]));
        let signature = b.import_signature(signature());
        let keeper = b.import_function(callee, signature);
        let entry = b.create_block();
        let ctx = b.take_params(entry)[0];
        b.switch_to_block(entry);
        let what = what(&mut b, 16, 7);
        b.ins().call(keeper, &[ctx, what]);
        b.ins().return_(&[]);
        back_end.compile(&b.finish()).expect("compiles")
    }

    #[test]
    fn a_body_calls_the_keeper_that_lies_behind_it() {
        for arch in [Arch::X86_64, Arch::Aarch64] {
            let back_end = Cranelift::new(arch, true).expect("a target");
            let keeper = Keeper::new(&back_end).expect("a keeper");
            let body = calling(&back_end, Callee::Keeper);
            assert_eq!(body.calls.len(), 1, "{arch:?}");
            // A body has no other function to call.
            let other = calling(&back_end, Callee::Unit(0));
            assert!(keeper.behind(arch, other).is_err(), "{arch:?}");
            let (len, at) = (body.code.len(), body.calls[0].offset as usize);
            let code = keeper.behind(arch, body).expect("joined").code;
            assert_eq!(code.len(), len + keeper.0.code.len(), "{arch:?}");
            assert!(code.ends_with(&keeper.0.code), "{arch:?}");
            // Where the call goes, as the machine reads it.
            let word = i32::from_le_bytes(code[at..at + 4].try_into().unwrap());
            let to = match arch {
                // From the end of the four bytes that say how far.
                Arch::X86_64 => at as i64 + 4 + i64::from(word),
                // `bl`, 26 bits of words from the instruction itself.
                Arch::Aarch64 => {
                    assert_eq!(word as u32 >> 26, 0b10_0101);
                    at as i64 + i64::from(word << 6 >> 6) * 4
                }
            };
            assert_eq!(to, len as i64, "{arch:?}");
        }
    }

    #[test]
    fn the_keeper_has_room_for_every_register_the_runtime_may_use() {
        // Sixteen float registers and nine general ones on x86-64; on
        // aarch64 32 and 18, the float registers whole there too.
        for (arch, least) in [
            (Arch::X86_64, 16 * 16 + 9 * 8),
            (Arch::Aarch64, 32 * 16 + 18 * 8),
        ] {
            let back_end = Cranelift::new(arch, true).expect("a target");
            let frame = Keeper::new(&back_end).expect("a keeper").0.frame_bytes;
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
