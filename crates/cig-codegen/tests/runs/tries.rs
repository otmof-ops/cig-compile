// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A function with a `try`. What is raised in it is the interpreter's to raise, which finds
//! the catch and comes into the body there. So the frame has to be whole for the catch, and
//! the body begins there with nothing but what lies in it. Opening the `try` and closing it
//! is nobody's to do where the function is quiet, and the interpreter's where it isn't.

use super::*;
use cigscript::cig_bytecode::module::{HandlerEntry, RESERVED_U32};

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `x = 1; y = 2; try { x = FIRST; y = x / b; x = 5 } ashtray e { return [x, y, e] }
/// return [y, x]`, where `a`, `b`, `x`, `y` and `e` are the first five registers. The `try`
/// guards up to `end`: 7 is its body whole. With 5 its last statement stands outside, which
/// nobody writes, and the VM keeps a record of the `try`.
fn divides(first: Instr, end: u32) -> Module {
    let mut f = function(
        6,
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 1),
            Instr::asbx(Op::LOADINT, 3, 2),
            Instr::abx(Op::TRY_ENTER, 0, 0),
            first,
            Instr::abc(Op::DIV, 3, 2, 1),
            Instr::asbx(Op::LOADINT, 2, 5),
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::asbx(Op::JMP, 0, 2),
            Instr::abc(Op::LISTOF, 5, 0, 0), // pc 8, the catch
            Instr::abc(Op::RET, 5, 0, 0),
            Instr::abc(Op::LISTOF, 5, 1, 0),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    let list = |regs: &[u16]| regs.iter().map(|r| Operand::Reg(*r)).collect();
    f.constants = vec![Constant::Int(1)];
    f.lists = vec![list(&[2, 3, 4]), list(&[3, 2]), list(&[0])];
    f.handlers = vec![HandlerEntry {
        pc_start: 3,
        pc_end: end,
        handler_pc: 8,
        catch_reg: 4,
        finally_pc: RESERVED_U32,
    }];
    module(f)
}

/// The frame of such a function when it was called with these two.
fn called_with(a: Value, b: Value) -> Vec<Value> {
    let mut frame = vec![Value::Null; 6];
    (frame[0], frame[1]) = (a, b);
    frame
}

/// Each way of making the body, with the end of what the `try` guards and with whether its
/// two instructions are the interpreter's.
fn ways() -> impl Iterator<Item = (Mode, u32, bool)> {
    let each = |mode| [(mode, 7, false), (mode, 5, true)];
    MODES.into_iter().flat_map(each)
}

/// The interpreter opens the `try`, if that is its own to do, and goes on as `then` says the
/// next time it is asked.
fn runs(opens: bool, then: Stop) -> Recording {
    let opened = opens.then_some(Stop::At(3));
    Recording {
        run_returns: opened.into_iter().chain([then]).collect(),
        ..Recording::default()
    }
}

#[test]
fn a_catch_finds_what_was_written_before_the_error_and_nothing_else() {
    for (mode, end, own) in ways() {
        let m = divides(Instr::abc(Op::ADDK, 2, 0, 0), end);
        let (code, rows) = load(&m, Rule::Every, mode);
        assert_eq!(rows[0].resumes, [0, 8], "{mode:?}: the catch is a way in");
        // Nothing is raised.
        let mut frame = called_with(Value::Int(7), Value::Int(2));
        let mut host = runs(own, Stop::At(7));
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!((stop, frame[5].repr().as_str()), (Stop::At(11), "[4, 5]"));
        let tries: &[(u32, u32)] = if own { &[(2, 3), (6, 7)] } else { &[] };
        assert_eq!(host.run_calls, tries, "{mode:?}");
        // The division raises: `x` is the new one, `y` the old one.
        let mut frame = called_with(Value::Int(7), Value::Int(0));
        let mut host = runs(own, Stop::At(7));
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(4), "{mode:?}: where the bytecode raises");
        assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
        let found = [2, 3].map(|r: usize| frame[r].repr());
        assert_eq!(found, ["8", "2"], "{mode:?}");
        // The interpreter puts the error into its register, and comes in at the catch.
        frame[4] = Value::str("by zero");
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 8, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(9), "{mode:?}");
        assert_eq!(frame[5].repr(), "[8, 2, \"by zero\"]", "{mode:?}");
    }
}

/// What the `try` made is held by its register's place when the error comes, once, and what
/// that register had is gone.
#[test]
fn a_catch_finds_a_list_that_was_made_before_the_error() {
    for (mode, end, own) in ways() {
        let m = divides(Instr::abc(Op::LISTOF, 2, 2, 0), end);
        let (code, rows) = load(&m, Rule::Every, mode);
        let a = list_of(ints(&[3]));
        let mut frame = called_with(a.clone(), Value::Int(2));
        let mut host = Recording {
            // No list is divided, and whoever is asked says so.
            quick_returns: vec![(2, None)],
            ..runs(own, Stop::Raised(4))
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::Raised(4), "{mode:?}");
        let found = [2, 3].map(|r: usize| frame[r].repr());
        assert_eq!(found, ["[[3]]", "2"], "{mode:?}");
        assert_eq!(holders(&frame[2]), 1, "{mode:?}");
        drop(frame);
        assert_eq!(holders(&a), 1, "{mode:?}");
    }
}
