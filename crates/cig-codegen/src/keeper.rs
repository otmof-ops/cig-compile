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
//! ([`CallConv::PreserveAll`]). The keeper saves what the runtime's function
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

use cranelift_codegen::binemit::{Addend, CodeOffset, Reloc};
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::{
    self, types, AbiParam, ExtFuncData, ExternalName, FuncRef, Function, InstBuilder, MemFlagsData,
    Signature, Type, UserExternalName, UserFuncName,
};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_codegen::{Context, MachReloc, RelocTarget};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};

use cig_native::layout::{CONTEXT_HELPERS, CONTEXT_LEFT};
use cig_native::Arch;

/// The name a body calls its keeper by.
const NAME: UserExternalName = UserExternalName {
    namespace: 1,
    index: 0,
};

/// `keeper(ctx, what)`: calls the helper that `what` names ([`what`]) with
/// the context, its number, and what `ctx.left` holds, and stores there what
/// it returns.
fn signature(ptr: Type) -> Signature {
    let mut sig = Signature::new(CallConv::PreserveAll);
    sig.params.push(AbiParam::new(ptr));
    sig.params.push(AbiParam::new(types::I64));
    sig
}

/// The keeper's argument: the helper at `at` of the table, for `n`.
pub(crate) fn what(b: &mut FunctionBuilder, at: usize, n: u32) -> ir::Value {
    b.ins().iconst(types::I64, (at as i64) << 32 | i64::from(n))
}

/// The keeper as the body `b` builds calls it.
pub(crate) fn import(b: &mut FunctionBuilder, ptr: Type) -> FuncRef {
    import_as(b, ptr, NAME)
}

fn import_as(b: &mut FunctionBuilder, ptr: Type, name: UserExternalName) -> FuncRef {
    let signature = b.import_signature(signature(ptr));
    let name = b.func.declare_imported_user_function(name);
    b.import_function(ExtFuncData {
        name: ExternalName::user(name),
        signature,
        colocated: true,
        patchable: false,
    })
}

/// A call of the keeper in a body's code, which has to be told where the
/// keeper is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Call {
    offset: CodeOffset,
    kind: Reloc,
    addend: Addend,
}

impl Call {
    /// `reloc` of the compiled `func`, when it is a call of the keeper.
    pub fn of(func: &Function, reloc: &MachReloc) -> Option<Call> {
        let RelocTarget::ExternalName(ExternalName::User(name)) = &reloc.target else {
            return None;
        };
        let named = func.params.user_named_funcs().get(*name)?;
        (*named == NAME).then_some(Call {
            offset: reloc.offset,
            kind: reloc.kind,
            addend: reloc.addend,
        })
    }
}

/// The keeper, compiled for one target.
pub(crate) struct Keeper {
    code: Vec<u8>,
    /// The stack one call of it uses, the runtime's function aside.
    pub frame_bytes: usize,
}

impl Keeper {
    pub fn new(isa: &dyn TargetIsa) -> Result<Keeper, String> {
        let ptr = isa.pointer_type();
        let mut func = Function::with_name_signature(UserFuncName::user(1, 0), signature(ptr));
        let mut fbc = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut func, &mut fbc);
        // By either system's convention a function looks at no more of a
        // register than its parameter has, and at no argument it does not
        // take. One that returns less than a word leaves the rest of the
        // register undefined, which the body does not read.
        let mut helper = Signature::new(isa.default_call_conv());
        for ty in [ptr, types::I64, types::I64] {
            helper.params.push(AbiParam::new(ty));
        }
        helper.returns.push(AbiParam::new(types::I64));
        let helper = b.import_signature(helper);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let [ctx, what] = *b.block_params(entry) else {
            return Err("the keeper has two parameters".to_string());
        };
        let (flags, left) = (MemFlagsData::trusted(), CONTEXT_LEFT as i32);
        let helpers = b.ins().load(ptr, flags, ctx, CONTEXT_HELPERS as i32);
        let at = b.ins().ushr_imm_u(what, 32);
        let place = b.ins().iadd(helpers, at);
        let f = b.ins().load(ptr, flags, place, 0);
        let address = b.ins().load(types::I64, flags, ctx, left);
        let call = b.ins().call_indirect(helper, f, &[ctx, what, address]);
        let got = b.inst_results(call)[0];
        b.ins().store(flags, got, ctx, left);
        b.ins().return_(&[]);
        b.seal_all_blocks();
        b.finalize(isa.frontend_config());
        let mut cx = Context::for_function(func);
        cx.compile(isa, &mut ControlPlane::default())
            .map_err(|e| format!("{e:?}"))?;
        let compiled = cx
            .compiled_code()
            .ok_or("Cranelift did not leave a compiled code")?;
        let buffer = &compiled.buffer;
        if !buffer.relocs().is_empty() || !buffer.traps().is_empty() {
            return Err("the keeper calls the runtime alone, and cannot fault".to_string());
        }
        let layout = buffer
            .frame_layout()
            .ok_or("Cranelift gave no frame layout")?;
        Ok(Keeper {
            code: buffer.data().to_vec(),
            frame_bytes: layout.frame_to_fp_offset as usize + 2 * isa.pointer_bytes() as usize,
        })
    }

    /// The code of a body with the keeper behind it, and each of `calls`
    /// told where that is.
    pub fn behind(
        &self,
        isa: &dyn TargetIsa,
        arch: Arch,
        body: &[u8],
        calls: &[Call],
    ) -> Result<Vec<u8>, String> {
        let (mut text, mut cp) = (isa.text_section_builder(2), ControlPlane::default());
        let align = arch.code_align();
        text.append(true, body, align, &mut cp);
        text.append(true, &self.code, align, &mut cp);
        for call in calls {
            let at = u64::from(call.offset);
            if !text.resolve_reloc(at, call.kind, call.addend, 1) {
                return Err(format!("no way to resolve a call of the keeper: {call:?}"));
            }
        }
        Ok(text.finish(&mut cp))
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
    use crate::isa::target;

    /// A body of nothing but a call of the keeper, or of a function of
    /// another name: its code, and the calls of the keeper in it.
    fn calling(isa: &dyn TargetIsa, name: UserExternalName) -> (Vec<u8>, Vec<Call>) {
        let ptr = isa.pointer_type();
        let mut sig = Signature::new(isa.default_call_conv());
        sig.params.push(AbiParam::new(ptr));
        let mut func = Function::with_name_signature(UserFuncName::user(0, 0), sig);
        let mut fbc = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut func, &mut fbc);
        let keeper = import_as(&mut b, ptr, name);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let ctx = b.block_params(entry)[0];
        let what = what(&mut b, 16, 7);
        b.ins().call(keeper, &[ctx, what]);
        b.ins().return_(&[]);
        b.seal_all_blocks();
        b.finalize(isa.frontend_config());
        let mut cx = Context::for_function(func);
        cx.compile(isa, &mut ControlPlane::default())
            .expect("compiles");
        let buffer = &cx.compiled_code().expect("code").buffer;
        let calls = buffer.relocs().iter().filter_map(|r| Call::of(&cx.func, r));
        (buffer.data().to_vec(), calls.collect())
    }

    #[test]
    fn a_body_calls_the_keeper_that_lies_behind_it() {
        for arch in [Arch::X86_64, Arch::Aarch64] {
            let isa = target(arch, true).expect("a target");
            let keeper = Keeper::new(&*isa).expect("a keeper");
            let (body, calls) = calling(&*isa, NAME);
            assert_eq!(calls.len(), 1, "{arch:?}");
            let other = UserExternalName { index: 1, ..NAME };
            assert!(calling(&*isa, other).1.is_empty(), "{arch:?}");
            let code = keeper.behind(&*isa, arch, &body, &calls).expect("joined");
            assert_eq!(code.len(), body.len() + keeper.code.len(), "{arch:?}");
            assert!(code.ends_with(&keeper.code), "{arch:?}");
            // Where the call goes, as the machine reads it.
            let at = calls[0].offset as usize;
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
            assert_eq!(to, body.len() as i64, "{arch:?}");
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
            let isa = target(arch, true).expect("a target");
            let keeper = Keeper::new(&*isa).expect("a keeper");
            assert!(
                keeper.frame_bytes >= least,
                "{arch:?}: {}",
                keeper.frame_bytes
            );
            assert!(keeper.frame_bytes < cig_native::MAX_FRAME, "{arch:?}");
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
