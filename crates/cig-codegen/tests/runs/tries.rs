// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A function with a `try`. What is raised in it is the interpreter's to raise, which finds
//! the catch and comes into the body there. So the frame has to be whole for the catch, and
//! the body begins there with nothing but what lies in it.

use super::called::{regs, sum, Bodies, Room, PLENTY};
use super::*;
use cigscript::cig_bytecode::module::{HandlerEntry, RESERVED_U32};

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `x = 1; y = 2; try { x = FIRST; y = x / b; x = 5 } ashtray e { return [x, y, e] }
/// return [y, x]`, where `a`, `b`, `x`, `y` and `e` are the first five registers.
fn divides(first: Instr) -> Module {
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
        pc_end: 7,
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

/// The two instructions of a `try` are the interpreter's, which goes on behind each.
fn tries() -> Recording {
    Recording {
        run_returns: vec![Stop::At(3), Stop::At(7)],
        ..Recording::default()
    }
}

#[test]
fn a_catch_finds_what_was_written_before_the_error_and_nothing_else() {
    let m = divides(Instr::abc(Op::ADDK, 2, 0, 0));
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        assert_eq!(rows[0].resumes, [0, 8], "{mode:?}: the catch is a way in");
        // Nothing is raised.
        let mut frame = called_with(Value::Int(7), Value::Int(2));
        let mut host = tries();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!((stop, frame[5].repr().as_str()), (Stop::At(11), "[4, 5]"));
        assert_eq!(host.run_calls, [(2, 3), (6, 7)], "{mode:?}");
        // The division raises: `x` is the new one, `y` the old one.
        let mut frame = called_with(Value::Int(7), Value::Int(0));
        let mut host = tries();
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
/// that register had is gone. The runtime has made the error, and nobody runs the division
/// again.
#[test]
fn a_catch_finds_a_list_that_was_made_before_the_error() {
    let m = divides(Instr::abc(Op::LISTOF, 2, 2, 0));
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let a = list_of(ints(&[3]));
        let mut frame = called_with(a.clone(), Value::Int(2));
        let mut host = Recording {
            // No list is divided, and whoever is asked says so.
            quick_returns: vec![(2, None)],
            run_returns: vec![Stop::At(3)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::Raised(4), "{mode:?}");
        assert_eq!(host.run_calls, [(2, 3)], "{mode:?}");
        let found = [2, 3].map(|r: usize| frame[r].repr());
        assert_eq!(found, ["[[3]]", "2"], "{mode:?}");
        assert_eq!(holders(&frame[2]), 1, "{mode:?}");
        drop(frame);
        assert_eq!(holders(&a), 1, "{mode:?}");
    }
}

/// `for i in 0..10 { try { total += held[i] } ashtray e { total += 100 } }`, where the list is
/// read by a function that is written in the call's place. The body stops in there, where the
/// bytecode raises the error, and the catch finds the total as it was in front of the call.
#[test]
fn an_error_in_a_call_in_place_comes_to_the_try_around_it() {
    let mut main = function(
        12,
        0,
        vec![
            Instr::asbx(Op::LOADINT, 0, 0),
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 10),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 11),
            steps(1, 1),
            Instr::abx(Op::TRY_ENTER, 0, 0),
            Instr::abc(Op::MOV, 7, 5, 0),
            Instr::abc(Op::MOV, 8, 4, 0),
            Instr::abc(Op::CALLF, 6, 2, 0),
            Instr::abc(Op::ADD, 0, 0, 6),
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::asbx(Op::JMP, 0, 2),
            Instr::abc(Op::ADDK, 0, 0, 0), // pc 13, the catch
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::asbx(Op::FORLOOP, 1, -11),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    );
    main.constants = vec![Constant::Int(100)];
    main.children = vec![element()];
    main.callees = vec![1];
    main.handlers = vec![HandlerEntry {
        pc_start: 7,
        pc_end: 12,
        handler_pc: 13,
        catch_reg: 10,
        finally_pc: RESERVED_U32,
    }];
    let m = module(main);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let placed = cig_native::Placed {
            within: 0,
            pc: 9,
            func: 1,
        };
        assert_eq!(rows[0].calls, [placed], "{mode:?}");
        let xs = list_of(ints(&[1, 2, 3]));
        let mut frame = about_to_give(xs.clone());
        // Three turns, and the beginning of the fourth, whose item is past the end.
        let turns = [Stop::At(7), Stop::At(12)].repeat(3);
        let mut host = Recording {
            run_returns: [&turns[..], &[Stop::At(7)]].concat(),
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, ctx.within), (Stop::At(1), 1), "{mode:?}");
        assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
        assert_eq!(frame[0].repr(), "6", "{mode:?}");
        let ran = [&[(6, 7), (11, 12)].repeat(3)[..], &[(6, 7)]].concat();
        assert_eq!(host.run_calls, ran, "{mode:?}");
        // This one, the function's register, and the call's argument, which the bytecode goes
        // on with in there.
        assert_eq!(holders(&xs), 3, "{mode:?}");
    }
}

/// `x = 1; t = 7; try { x = a + 1; t = f(a, b); x = 5 } ashtray e { return [READ, e] }
/// return [t]`, where `a`, `b`, `x`, `e` and `t` are the first five registers, and `f` adds
/// them up.
fn calls(read: u16) -> Module {
    let mut main = function(
        7,
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 1),
            Instr::asbx(Op::LOADINT, 4, 7),
            Instr::abx(Op::TRY_ENTER, 0, 0),
            Instr::abc(Op::ADDK, 2, 0, 0),
            Instr::abc(Op::MOV, 5, 0, 0),
            Instr::abc(Op::MOV, 6, 1, 0),
            Instr::abc(Op::CALLF, 4, 2, 0), // pc 6
            Instr::asbx(Op::LOADINT, 2, 5),
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::asbx(Op::JMP, 0, 2),
            Instr::abc(Op::LISTOF, 5, 0, 0), // pc 10, the catch
            Instr::abc(Op::RET, 5, 0, 0),
            Instr::abc(Op::LISTOF, 5, 1, 0),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    let list = |regs: &[u16]| regs.iter().map(|r| Operand::Reg(*r)).collect();
    main.constants = vec![Constant::Int(1)];
    main.lists = vec![list(&[read, 3]), list(&[4])];
    main.handlers = vec![HandlerEntry {
        pc_start: 3,
        pc_end: 9,
        handler_pc: 10,
        catch_reg: 3,
        finally_pc: RESERVED_U32,
    }];
    main.children = vec![sum()];
    main.callees = vec![1];
    module(main)
}

/// A body that calls another one writes nothing to its frame for it. Where that one goes wrong
/// the frame gets what the catch reads.
#[test]
fn a_catch_finds_what_was_written_before_a_call_that_went_wrong() {
    let m = calls(2);
    for mode in MODES {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let own = || regs(vec![Value::Int(7), Value::Int(2)]);
        // It goes well.
        let mut its = own();
        let mut host = Recording {
            run_returns: vec![Stop::At(3), Stop::At(9)],
            ..Recording::default()
        };
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::At(13), vec![0, 1]),
            "{said}"
        );
        assert_eq!(its[5].repr(), "[9]", "{said}");
        // The budget ends at the function's first step, and the runtime says so.
        let mut its = own();
        let mut host = Recording {
            run_returns: vec![Stop::At(3)],
            carry_returns: vec![(Stop::Raised(6), None)],
            ..Recording::default()
        };
        let none = Room { steps: 0, ..PLENTY };
        let came = bodies.enter(0, &mut its, none, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::Raised(6), vec![0, 1]),
            "{said}"
        );
        assert_eq!(host.carry_calls, [(Stop::At(0), 1)], "{said}");
        assert_eq!(its[2].repr(), "8", "{said}: `x` is the new one");
    }
}

/// The lowering lets no catch read what the register of a call's result had before. If one
/// does the runtime makes the call, with the frame whole.
#[test]
fn a_call_whose_register_a_catch_reads_is_the_runtimes() {
    let m = calls(4);
    for mode in MODES {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let mut its = regs(vec![Value::Int(7), Value::Int(2)]);
        let mut host = Recording {
            run_returns: vec![Stop::At(3), Stop::Raised(6)],
            ..Recording::default()
        };
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::Raised(6), vec![0, 0]),
            "{said}"
        );
        assert_eq!(host.run_calls, [(2, 3), (6, 7)], "{said}");
        assert_eq!(its[4].repr(), "7", "{said}: `t` is the old one");
    }
}
