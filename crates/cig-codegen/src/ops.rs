// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The opcodes the generator knows, in one place.
//!
//! A body is right only when every instruction of its function is one
//! the generator has decided about: whether a frame is made there (the
//! pc after it is a resume point, and registers are undefined after
//! it), whether the frame ends there, what it reads and writes. The
//! passes each ask about a few opcodes and let the rest fall through
//! (`_ =>`), which for an opcode nobody decided about would mean "it
//! does nothing special": no resume point after a call, no register
//! forgotten.
//!
//! So [`answer`] is a `match` over every opcode with no fallback. An
//! opcode cig-script's bytecode gains does not compile here until it is
//! given an answer, and the answer that needs no thought is
//! [`Answer::Declined`]: a function that holds such an instruction gets
//! no body, its report says which instruction, and the VM runs its
//! bytecode ([`crate::body`]). A fallback arm anywhere else in the
//! crate is reached only for an opcode this list has classed: nothing
//! of a function is flowed into a body, typed, planned or emitted
//! before [`declined`] has looked at every instruction of it.
//!
//! What an instruction reads is the bytecode's own table
//! ([`crate::types::reads`]), and what it writes [`crate::types::writes`],
//! which matches every opcode too and is held to the bytecode's.

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::opcode::Op;

/// What the generator does with an opcode.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Answer {
    /// Machine code has a form for it, or asks the runtime to run it
    /// where the frame stands: `body::class_of` says which, by its
    /// operands' types. Where neither covers the operands the
    /// interpreter runs it.
    Inline,
    /// No form: the interpreter runs it, in a stretch or with the body
    /// left, on the registers [`crate::types::reads`] and
    /// [`crate::types::writes`] give for it. (Nobody runs a `try.enter` or a
    /// `try.leave` of a function that is quiet: [`crate::flow::Flow::is_nothing`].)
    Interp,
    /// It makes a frame the VM comes back from at the next pc: that pc
    /// starts a block and is a resume point, and the registers above
    /// its result are undefined after it. Left to the VM's own loop, or
    /// carried in a stretch.
    Call,
    /// The frame ends: the body returns at it. A `throw` is one, whatever the
    /// caller does with the error: nothing comes back from it to the next pc.
    Exit,
    /// The `wide` prefix: no instruction of its own. The decoder folds
    /// it into the instruction it widens.
    Prefix,
    /// The generator has no answer: a function that holds it gets no
    /// body.
    Declined,
}

/// The answer for `op`. No fallback: a new opcode is a compile error
/// here until it has one.
pub(crate) fn answer(op: Op) -> Answer {
    match op {
        Op::NOP
        | Op::MOV
        | Op::LOADK
        | Op::LOADNULL
        | Op::LOADBOOL
        | Op::LOADINT
        | Op::ADD
        | Op::SUB
        | Op::MUL
        | Op::DIV
        | Op::MOD
        | Op::NEG
        | Op::ADDK
        | Op::SUBK
        | Op::MULK
        | Op::DIVK
        | Op::MODK
        | Op::EQ
        | Op::LT
        | Op::LE
        | Op::NOT
        | Op::EQK
        | Op::LTK
        | Op::LEK
        | Op::EQJ
        | Op::LTJ
        | Op::LEJ
        | Op::NEJ
        | Op::JMP
        | Op::LOOP
        | Op::TEST
        | Op::TESTN
        | Op::TESTSET
        | Op::FORPREP
        | Op::FORLOOP
        | Op::ITERPREP
        | Op::ITERNEXT
        | Op::NEWLIST
        | Op::NEWMAP
        | Op::GETFIELD
        | Op::SETFIELD
        | Op::GETINDEX
        | Op::SETINDEX
        | Op::APPENDLIST
        | Op::INSERTMAP
        | Op::INTERP
        | Op::CALLB
        | Op::CALLM
        // The five that name their operands in a list: each is one
        // instruction the runtime runs, as its window form is.
        | Op::INTERP_L
        | Op::CALLB_L
        | Op::CALLM_L
        | Op::LISTOF
        | Op::MAPOF
        | Op::GETUP
        | Op::SETUP
        | Op::CELLGET
        | Op::CLOSURE
        | Op::STEPS => Answer::Inline,
        Op::LOADG
        | Op::POW
        | Op::POWK
        | Op::CELLNEW
        | Op::CELLSET
        | Op::TRY_ENTER
        | Op::TRY_LEAVE
        | Op::BURN_ENTER
        | Op::BURN_OP
        | Op::BURN_LEAVE
        | Op::COMP_ENTER
        | Op::COMP_LEAVE
        | Op::PACK
        | Op::EXHALE
        | Op::CHAIN_MAKE => Answer::Interp,
        // A function value in `R(A)`, or a function the instruction
        // names by its index.
        Op::CALL | Op::CALLF => Answer::Call,
        Op::RET | Op::TAILCALL | Op::THROW => Answer::Exit,
        Op::WIDE => Answer::Prefix,
    }
}

/// The first instruction of `code` that `knows` declines, as its pc and
/// opcode: why the function gets no body.
pub(crate) fn declined(
    code: &[Option<DecodedInstr>],
    knows: &dyn Fn(Op) -> Answer,
) -> Option<(u32, Op)> {
    code.iter()
        .flatten()
        .find(|d| knows(d.op) == Answer::Declined)
        .map(|d| (d.pc, d.op))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow;
    use crate::types as typed;
    use cigscript::cig_bytecode::instr::{decode_table, Instr};

    fn every_op() -> Vec<Op> {
        (0..=u8::MAX).filter_map(Op::from_byte).collect()
    }

    #[test]
    fn a_call_is_what_the_passes_take_for_one_and_nothing_else_is() {
        let mut calls = Vec::new();
        for op in every_op() {
            if op == Op::WIDE {
                assert_eq!(answer(op), Answer::Prefix);
                continue;
            }
            let (_, table) = decode_table(&[Instr::abc(op, 1, 0, 0), Instr::abc(Op::NOP, 0, 0, 0)])
                .expect("decodes");
            let d = table[0].expect("an instruction");
            let call = answer(op) == Answer::Call;
            // Registers are undefined after a call, and after nothing
            // else; the pc after it is where a frame is gone back to.
            assert_eq!(typed::writes(&d).above.is_some(), call, "{op:?}");
            assert_eq!(flow::is_call(op), call, "{op:?}");
            if call {
                calls.push(op);
            }
        }
        assert_eq!(calls, [Op::CALL, Op::CALLF]);
        // Today the generator has an answer for every opcode.
        assert!(every_op().iter().all(|op| answer(*op) != Answer::Declined));
    }

    #[test]
    fn the_first_declined_instruction_is_named_by_its_pc() {
        let (_, code) = decode_table(&[
            Instr::asbx(Op::LOADINT, 1, 7),
            Instr::abc(Op::CALLF, 0, 1, 0),
            Instr::abc(Op::CALLF, 0, 1, 0),
            Instr::abc(Op::RET, 0, 0, 0),
        ])
        .expect("decodes");
        assert_eq!(declined(&code, &answer), None);
        let no_callf = |op: Op| match op {
            Op::CALLF => Answer::Declined,
            other => answer(other),
        };
        assert_eq!(declined(&code, &no_callf), Some((1, Op::CALLF)));
    }
}
