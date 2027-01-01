// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The Cranelift back end: the IR said over again to Cranelift's frontend,
//! step by step, and compiled by Cranelift with the settings of
//! [`crate::isa`].
//!
//! It adds nothing and leaves nothing out. A variable is a variable of the
//! frontend, which builds the SSA form from it; a block, a slot and an
//! operation are Cranelift's own. The steps are said in the order they were
//! said to the [`crate::ir::Builder`], so what Cranelift numbers by order it
//! numbers as if the emitter had called it.

use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::entity::packed_option::ReservedValue;
use cranelift_codegen::ir::{
    self as clif, condcodes, types, AbiParam, BlockArg, ExtFuncData, ExternalName, InstBuilder,
    JumpTableData, MemFlagsData, StackSlotData, StackSlotKind, TrapCode, UserExternalName,
    UserFuncName,
};
use cranelift_codegen::isa::{CallConv, OwnedTargetIsa, TargetIsa};
use cranelift_codegen::{Context, RelocTarget};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};

use cig_native::Arch;

use crate::backend::{Backend, Call, Fault, Made};
use crate::ir::{
    Callee, CheckedOp, End, FloatCC, FloatOp, Function, IntCC, IntImmOp, IntOp, Op, Signature,
    Step, Type,
};
use crate::isa::{self, IsaError};

/// Cranelift, for one machine.
pub struct Cranelift {
    arch: Arch,
    isa: OwnedTargetIsa,
}

impl Cranelift {
    /// For `arch`, with its verifier run on what is compiled where
    /// `verified` ([`isa::target`]).
    pub fn new(arch: Arch, verified: bool) -> Result<Cranelift, IsaError> {
        let isa = isa::target(arch, verified)?;
        Ok(Cranelift { arch, isa })
    }

    /// `f` in Cranelift's IR.
    pub(crate) fn translated(&self, f: &Function) -> clif::Function {
        translated(f, &*self.isa)
    }

    /// The machine code of what [`Cranelift::translated`] gave.
    pub(crate) fn finished(&self, func: clif::Function) -> Result<Made, String> {
        let isa = &*self.isa;
        let mut cx = Context::for_function(func);
        cx.compile(isa, &mut ControlPlane::default())
            .map_err(|e| format!("{e:?}"))?;
        let compiled = cx
            .take_compiled_code()
            .ok_or("Cranelift did not leave a compiled code")?;
        let buffer = &compiled.buffer;
        let (mut calls, mut stray) = (Vec::new(), Vec::new());
        for r in buffer.relocs() {
            let name = match &r.target {
                RelocTarget::ExternalName(ExternalName::User(name)) => {
                    cx.func.params.user_named_funcs().get(*name)
                }
                _ => None,
            };
            // Both machines' calls start four bytes that say how far:
            // `R_X86_64_PLT32` with its addend of -4, and `bl` itself.
            match name.map(callee) {
                Some(to) => calls.push(Call {
                    offset: r.offset,
                    to,
                }),
                None => stray.push(format!("{:?}", r.target)),
            }
        }
        let faults = buffer.traps().iter().map(|t| match t.code {
            TrapCode::INTEGER_DIVISION_BY_ZERO => Fault::DivisionByZero,
            TrapCode::INTEGER_OVERFLOW => Fault::DivisionOverflow,
            _ => Fault::Other(format!("{t:?}")),
        });
        // `frame_to_fp_offset` is the distance from the stack pointer up to
        // the frame pointer while the frame is active: the clobbered
        // callee-saved registers, the spill and stack slots and the outgoing
        // arguments (`sp_to_fp_offset` in Cranelift's `machinst/abi.rs`).
        // Above the frame pointer lie the saved frame pointer and the return
        // address, one pointer each on both targets (pushed by `call` and
        // the prologue on x86-64, stored as a pair by the prologue on
        // aarch64).
        let frame = buffer
            .frame_layout()
            .ok_or("Cranelift gave no frame layout")?
            .frame_to_fp_offset as usize;
        Ok(Made {
            code: buffer.data().to_vec(),
            frame_bytes: frame + 2 * isa.pointer_bytes() as usize,
            calls,
            stray,
            faults: faults.collect(),
            second: None,
        })
    }
}

impl Backend for Cranelift {
    fn arch(&self) -> Arch {
        self.arch
    }

    fn compile(&self, f: &Function) -> Result<Made, String> {
        debug_assert_eq!(f.check(), Ok(()));
        self.finished(self.translated(&f.by_the_system()))
    }
}

/// The name Cranelift knows a callee by.
fn name(callee: Callee) -> UserExternalName {
    match callee {
        Callee::Unit(index) => UserExternalName::new(0, index),
        Callee::Keeper => UserExternalName::new(1, 0),
        Callee::Finder => UserExternalName::new(2, 0),
        Callee::Auditor => UserExternalName::new(3, 0),
    }
}

/// The callee of a name that [`name`] gave.
fn callee(name: &UserExternalName) -> Callee {
    match name.namespace {
        0 => Callee::Unit(name.index),
        1 => Callee::Keeper,
        2 => Callee::Finder,
        _ => Callee::Auditor,
    }
}

fn ty(ty: Type) -> clif::Type {
    match ty {
        Type::I8 => types::I8,
        Type::I32 => types::I32,
        Type::I64 => types::I64,
        Type::F64 => types::F64,
    }
}

fn signature(sig: &Signature, isa: &dyn TargetIsa) -> clif::Signature {
    let convention = match sig.keeps_registers {
        true => CallConv::PreserveAll,
        false => isa.default_call_conv(),
    };
    let mut made = clif::Signature::new(convention);
    let params = |types: &[Type]| types.iter().map(|t| AbiParam::new(ty(*t))).collect();
    made.params = params(&sig.params);
    made.returns = params(&sig.returns);
    made
}

fn int_cc(cc: IntCC) -> condcodes::IntCC {
    use condcodes::IntCC as Cc;
    match cc {
        IntCC::Equal => Cc::Equal,
        IntCC::NotEqual => Cc::NotEqual,
        IntCC::SignedLessThan => Cc::SignedLessThan,
        IntCC::SignedLessThanOrEqual => Cc::SignedLessThanOrEqual,
        IntCC::SignedGreaterThan => Cc::SignedGreaterThan,
        IntCC::SignedGreaterThanOrEqual => Cc::SignedGreaterThanOrEqual,
        IntCC::UnsignedLessThan => Cc::UnsignedLessThan,
        IntCC::UnsignedLessThanOrEqual => Cc::UnsignedLessThanOrEqual,
        IntCC::UnsignedGreaterThan => Cc::UnsignedGreaterThan,
        IntCC::UnsignedGreaterThanOrEqual => Cc::UnsignedGreaterThanOrEqual,
    }
}

fn float_cc(cc: FloatCC) -> condcodes::FloatCC {
    use condcodes::FloatCC as Cc;
    match cc {
        FloatCC::Equal => Cc::Equal,
        FloatCC::NotEqual => Cc::NotEqual,
        FloatCC::LessThan => Cc::LessThan,
        FloatCC::LessThanOrEqual => Cc::LessThanOrEqual,
        FloatCC::GreaterThan => Cc::GreaterThan,
        FloatCC::GreaterThanOrEqual => Cc::GreaterThanOrEqual,
        FloatCC::Unordered => Cc::Unordered,
    }
}

/// `f` in Cranelift's IR.
fn translated(f: &Function, isa: &dyn TargetIsa) -> clif::Function {
    let own = signature(&f.signature, isa);
    let mut func = clif::Function::with_name_signature(UserFuncName::user(0, 0), own);
    let mut fbc = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut fbc);
    let ptr = isa.pointer_type();
    // Every place in memory is there, and aligned.
    let there = MemFlagsData::trusted();

    // What has a number of its own kind, in the order of the numbers.
    let blocks: Vec<_> = (0..f.blocks()).map(|_| b.create_block()).collect();
    for (n, block) in blocks.iter().enumerate() {
        if f.is_cold(crate::ir::block(n as u32)) {
            b.set_cold_block(*block);
        }
    }
    let variables: Vec<_> = f
        .variables()
        .iter()
        .map(|t| b.declare_var(ty(*t)))
        .collect();
    let slot = |bytes: &u32| StackSlotData::new(StackSlotKind::ExplicitSlot, *bytes, 3);
    let slots: Vec<_> = f
        .slots()
        .iter()
        .map(|bytes| b.create_sized_stack_slot(slot(bytes)))
        .collect();
    let signatures: Vec<_> = f
        .signatures()
        .iter()
        .map(|sig| b.import_signature(signature(sig, isa)))
        .collect();
    let mut callees = Vec::with_capacity(f.callees().len());
    for (callee, sig) in f.callees() {
        let name = b.func.declare_imported_user_function(name(*callee));
        callees.push(b.import_function(ExtFuncData {
            name: ExternalName::user(name),
            signature: signatures[sig.index()],
            colocated: true,
            patchable: false,
        }));
    }

    // Cranelift's value for each of the function's, by number.
    let mut values = vec![clif::Value::reserved_value(); f.values()];
    for (step, makes) in f.steps() {
        let makes = makes.start as usize..makes.end as usize;
        let v = |v: &crate::ir::Value| values[v.index()];
        let all = |vs: &[crate::ir::Value]| vs.iter().map(v).collect::<Vec<_>>();
        let block = |to: &crate::ir::Block| blocks[to.index()];
        let made = match step {
            Step::Params(first) => {
                b.append_block_params_for_function_params(block(first));
                let params = b.block_params(block(first));
                values[makes].copy_from_slice(params);
                continue;
            }
            Step::Param(of, t) => b.append_block_param(block(of), ty(*t)),
            Step::To(to) => {
                b.switch_to_block(block(to));
                continue;
            }
            Step::Read(var) => b.use_var(variables[var.index()]),
            Step::Write(var, x) => {
                b.def_var(variables[var.index()], v(x));
                continue;
            }
            Step::End(end) => {
                match end {
                    End::Jump(to, with) => {
                        let with: Vec<_> = all(with).into_iter().map(BlockArg::Value).collect();
                        b.ins().jump(block(to), &with)
                    }
                    End::Branch(c, then, other) => {
                        b.ins().brif(v(c), block(then), &[], block(other), &[])
                    }
                    End::Table(n, default, to) => {
                        let mut on = |to| b.func.dfg.block_call(block(to), &[]);
                        let table: Vec<_> = to.iter().map(&mut on).collect();
                        let table = JumpTableData::new(on(default), &table);
                        let table = b.create_jump_table(table);
                        b.ins().br_table(v(n), table)
                    }
                    End::Return(with) => b.ins().return_(&all(with)),
                };
                continue;
            }
            Step::Op(op) => match op {
                Op::Int(t, n) => b.ins().iconst(ty(*t), *n),
                Op::Float(bits) => b.ins().f64const(f64::from_bits(*bits)),
                Op::IntOp(op, x, y) => {
                    let (x, y) = (v(x), v(y));
                    match op {
                        IntOp::Add => b.ins().iadd(x, y),
                        IntOp::Sub => b.ins().isub(x, y),
                        IntOp::And => b.ins().band(x, y),
                        IntOp::Or => b.ins().bor(x, y),
                        IntOp::Div => b.ins().sdiv(x, y),
                        IntOp::Rem => b.ins().srem(x, y),
                    }
                }
                Op::IntImmOp(op, x, n) => {
                    let (x, n) = (v(x), *n);
                    match op {
                        IntImmOp::Add => b.ins().iadd_imm_s(x, n),
                        IntImmOp::Mul => b.ins().imul_imm_s(x, n),
                        IntImmOp::Or => b.ins().bor_imm_s(x, n),
                        IntImmOp::Xor => b.ins().bxor_imm_s(x, n),
                        IntImmOp::ShiftDown => b.ins().ushr_imm_u(x, n),
                    }
                }
                Op::IntNeg(x) => b.ins().ineg(v(x)),
                Op::Checked(op, x, y) => {
                    let (x, y) = (v(x), v(y));
                    let (made, over) = match op {
                        CheckedOp::Add => b.ins().sadd_overflow(x, y),
                        CheckedOp::Sub => b.ins().ssub_overflow(x, y),
                        CheckedOp::Mul => b.ins().smul_overflow(x, y),
                        CheckedOp::Take => {
                            let less = b.ins().icmp(condcodes::IntCC::SignedLessThan, x, y);
                            (b.ins().isub(x, y), less)
                        }
                    };
                    values[makes].copy_from_slice(&[made, over]);
                    continue;
                }
                Op::FloatOp(op, x, y) => {
                    let (x, y) = (v(x), v(y));
                    match op {
                        FloatOp::Add => b.ins().fadd(x, y),
                        FloatOp::Sub => b.ins().fsub(x, y),
                        FloatOp::Mul => b.ins().fmul(x, y),
                        FloatOp::Div => b.ins().fdiv(x, y),
                    }
                }
                Op::FloatNeg(x) => b.ins().fneg(v(x)),
                Op::Sqrt(x) => b.ins().sqrt(v(x)),
                Op::IntCmp(cc, x, y) => b.ins().icmp(int_cc(*cc), v(x), v(y)),
                Op::IntCmpImm(cc, x, n) => b.ins().icmp_imm_s(int_cc(*cc), v(x), *n),
                Op::FloatCmp(cc, x, y) => b.ins().fcmp(float_cc(*cc), v(x), v(y)),
                Op::ToFloat(x) => b.ins().fcvt_from_sint(types::F64, v(x)),
                // The one of the two that can't trap. They differ for floats
                // this is never asked of.
                Op::ToInt(x) => b.ins().fcvt_to_sint_sat(types::I64, v(x)),
                Op::Bits(t, x) => b.ins().bitcast(ty(*t), MemFlagsData::new(), v(x)),
                Op::Widen(t, x) => b.ins().uextend(ty(*t), v(x)),
                Op::Narrow(t, x) => b.ins().ireduce(ty(*t), v(x)),
                Op::Select(c, x, y) => b.ins().select(v(c), v(x), v(y)),
                Op::Load(t, at, offset) => b.ins().load(ty(*t), there, v(at), *offset),
                Op::Load16(at, offset) => b.ins().uload16(types::I64, there, v(at), *offset),
                Op::Load32(at, offset) => b.ins().uload32(there, v(at), *offset),
                Op::LoadBy(t, at, index, offset) => {
                    let on = b.ins().imul_imm_s(v(index), 8);
                    let at = b.ins().iadd(v(at), on);
                    b.ins().load(ty(*t), there, at, *offset)
                }
                Op::AddTo(at, offset, more) | Op::AddToCmp(_, at, offset, more) => {
                    let was = b.ins().load(types::I64, there, v(at), *offset);
                    let is = b.ins().iadd_imm_s(was, *more);
                    b.ins().store(there, is, v(at), *offset);
                    match op {
                        Op::AddToCmp(cc, ..) => b.ins().icmp_imm_s(int_cc(*cc), is, 0),
                        _ => continue,
                    }
                }
                Op::Store(x, at, offset) => {
                    b.ins().store(there, v(x), v(at), *offset);
                    continue;
                }
                Op::HandBack(..) => unreachable!("only a body does, and this is none"),
                Op::SlotLoad(slot, offset) => {
                    let slot = slots[slot.index()];
                    b.ins().stack_load(ptr, types::I64, slot, *offset)
                }
                Op::SlotStore(x, slot, offset) => {
                    b.ins().stack_store(ptr, v(x), slots[slot.index()], *offset);
                    continue;
                }
                Op::Call(func, with) => {
                    let call = b.ins().call(callees[func.index()], &all(with));
                    values[makes].copy_from_slice(b.inst_results(call));
                    continue;
                }
                Op::CallAt(sig, at, with) => {
                    let sig = signatures[sig.index()];
                    let call = b.ins().call_indirect(sig, v(at), &all(with));
                    values[makes].copy_from_slice(b.inst_results(call));
                    continue;
                }
            },
        };
        values[makes].fill(made);
    }
    b.seal_all_blocks();
    b.finalize(isa.frontend_config());
    func
}
