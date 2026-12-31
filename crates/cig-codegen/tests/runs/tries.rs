// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A function with a `try`. What is raised in it is the interpreter's to raise, which finds
//! the catch and comes into the body there. So the frame has to be whole for the catch, and
//! the body begins there with nothing but what lies in it. Opening the `try` and closing it
//! is nobody's to do where the function is quiet, and the interpreter's where it isn't.

use super::called::{calls_once, regs, sum, too_long, Bodies, Room, PLENTY};
use super::*;
use cigscript::cig_bytecode::module::{HandlerEntry, RESERVED_U32};

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `x = 1; y = 2; try { x = FIRST; y = x / b; x = 5 } ashtray e { return [x, y, e] }
/// return [y, x]`, where `a`, `b`, `x`, `y` and `e` are the first five registers. The `try`
/// guards up to `end`: 7 is its body whole. With 5 its last statement stands outside, which
/// nobody writes, and the VM keeps a record of the `try`.
fn divides(first: Instr, end: u32) -> Module {
    module(divider(first, end))
}

/// That function itself.
fn divider(first: Instr, end: u32) -> Function {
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
    f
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
        let counts = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
        assert!(counts, "{mode:?}: a loop may come here in each turn");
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

/// A body calls such a function like any other, where nobody has to know that its `try` is
/// open. An error in it comes back with its frame whole for its own catch. The runtime finds
/// that by where the error was raised, and runs the function on from there.
#[test]
fn a_function_with_a_quiet_try_is_called_and_comes_back_with_what_its_catch_reads() {
    for (mode, end, own) in ways() {
        let said = format!("{mode:?}, guarded up to {end}");
        let mut f = divider(Instr::abc(Op::ADDK, 2, 0, 0), end);
        f.kind = FuncKind::Pull;
        let m = calls_once(too_long(f));
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let mut its = regs(vec![Value::Int(7), Value::Int(2)]);
        let mut host = Recording {
            called_at: 3,
            run_returns: vec![Stop::At(4)],
            ..Recording::default()
        };
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(came.stop, Stop::At(4), "{said}");
        if own {
            // Of this one the VM keeps a record, so it makes the call.
            assert_eq!(came.calls, [0, 0], "{said}");
            assert_eq!(host.run_calls, [(3, 4)], "{said}");
            continue;
        }
        assert_eq!(came.calls, [0, 1], "{said}");
        assert!(host.run_calls.is_empty(), "{said}");
        assert_eq!(its[2].repr(), "[4, 5]", "{said}");
        // The division raises: in the called function's own registers `x` is the new one and
        // `y` the old one, for whoever looks.
        let mut its = regs(vec![Value::Int(7), Value::Int(0)]);
        let mut host = Recording {
            called_at: 3,
            carry_returns: vec![(Stop::At(4), Some((2, Value::str("caught"))))],
            ..Recording::default()
        };
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(came.stop, Stop::At(4), "{said}: the caller goes on");
        assert_eq!(host.carry_calls, [(Stop::At(4), 1)], "{said}");
        assert_eq!(host.carry_frames[0][2..4], ["8", "2"], "{said}");
        assert_eq!(its[2].repr(), "\"caught\"", "{said}");
    }
}

/// `try { R2 = a + 1; R3 = R2 / b } finally { R2 += 1 }; return [R2, R3]`, with a copy of the
/// `finally` where nothing is raised: only an error comes into the one at the handler's place.
/// What that reads is in the frame then, and what it doesn't read needn't be. The body goes on
/// there from the interpreter, as in a catch, and leaves where the error is raised again.
#[test]
fn a_finally_for_errors_is_a_way_in_and_its_end_a_way_out() {
    let mut f = function(
        6,
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 1),
            Instr::asbx(Op::LOADINT, 3, 2),
            Instr::abx(Op::TRY_ENTER, 0, 0),
            Instr::abc(Op::ADDK, 2, 0, 0),
            Instr::abc(Op::DIV, 3, 2, 1),
            Instr::abc(Op::TRY_LEAVE, 1, 0, 0),
            Instr::abc(Op::ADDK, 2, 2, 0), // pc 6, the copy
            Instr::asbx(Op::JMP, 0, 2),
            Instr::abc(Op::ADDK, 2, 2, 0), // pc 8, the errors' own
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::abc(Op::LISTOF, 5, 0, 0),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    f.constants = vec![Constant::Int(1)];
    f.lists = vec![vec![Operand::Reg(2), Operand::Reg(3)]];
    f.handlers = vec![HandlerEntry {
        pc_start: 3,
        pc_end: 8,
        handler_pc: 8,
        catch_reg: RESERVED_U32,
        finally_pc: 8,
    }];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        assert_eq!(rows[0].resumes, [0, 8], "{mode:?}");
        // Nothing is raised, and nobody is asked about the `try`.
        let mut frame = called_with(Value::Int(7), Value::Int(2));
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!((stop, frame[5].repr().as_str()), (Stop::At(11), "[9, 4]"));
        assert!(host.run_calls.is_empty(), "{mode:?}");
        // The division raises. It's this function's to take, and may come in each turn.
        let mut frame = called_with(Value::Int(7), Value::Int(0));
        let mut host = runs(false, Stop::At(7));
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(
            (stop, frame[2].repr().as_str()),
            (Stop::At(4), "8"),
            "{mode:?}"
        );
        assert_ne!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
        // The interpreter has the error wait, and comes in there. At the end it raises that
        // again, and no `try` of the function takes it: nobody reads what the block wrote.
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 8, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(9), "{mode:?}");
        assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
        assert!(host.run_calls.is_empty(), "{mode:?}");
    }
}

/// `x = 1; try { exhale a } ashtray e { x = a; f(); exhale x } finally { x = [a] }; snuff x`, with
/// one `finally` for all who come. `a` and `x` are registers 0 and 3. From the call on it's all the
/// interpreter's where machine code has lost twice behind that, and it comes out in front of the
/// `ret`. What the catch put into `x` is gone by then: the `finally` was on the way.
#[test]
fn a_catch_that_the_interpreter_runs_comes_out_behind_the_finally() {
    let mut f = function(
        5,
        1,
        vec![
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::abx(Op::TRY_ENTER, 0, 0),
            Instr::abc(Op::EXHALE, 0, 1, 0),
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::asbx(Op::JMP, 0, 7),
            Instr::abc(Op::MOV, 3, 0, 0), // pc 5, the catch
            Instr::abc(Op::CALLF, 4, 0, 0),
            Instr::abc(Op::EXHALE, 3, 1, 0),
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::asbx(Op::JMP, 0, 2),
            Instr::abc(Op::LISTOF, 3, 0, 0), // pc 10, the `finally`
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::abc(Op::RET, 3, 0, 0),
        ],
    );
    f.lists = vec![vec![Operand::Reg(0)]];
    f.handlers = vec![HandlerEntry {
        pc_start: 2,
        pc_end: 4,
        handler_pc: 5,
        catch_reg: 2,
        finally_pc: 10,
    }];
    let mut called = function(1, 0, vec![Instr::abc(Op::RET, 0, 0, 0)]);
    called.kind = FuncKind::Pull;
    (f.children, f.callees) = (vec![called], vec![1]);
    let m = module(f);
    let mut record = profile_of(0, Vec::new());
    (record.functions[0].closed, record.functions[0].lost) = (vec![7], 2);
    for mode in MODES {
        let (code, rows) = load_from(&m, Rule::Every, mode, Some(&record));
        let mut frame = vec![Value::Null; 5];
        (frame[0], frame[2]) = (Value::str("a text"), Value::str("an error"));
        let made = vec![(3, list_of(ints(&[7])))];
        let mut host = Recording {
            run_returns: vec![Stop::At(7), Stop::At(12)],
            run_writes: vec![Vec::new(), made],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 5, &mut frame, 100, &mut host);
        assert_eq!(host.run_calls, [(6, 7), (7, 12)], "{mode:?}");
        assert_eq!(stop, Stop::At(12), "{mode:?}");
        assert_eq!(frame[3].repr(), "[7]", "{mode:?}");
    }
}

/// An error that no `try` of the function takes ends the call. The body isn't entered again
/// for it, so the runtime has nothing to count.
#[test]
fn an_error_that_is_not_caught_here_does_not_count() {
    for mode in MODES {
        // The `try` guards what is in front of the division.
        let m = divides(Instr::abc(Op::ADDK, 2, 0, 0), 4);
        let (code, rows) = load(&m, Rule::Every, mode);
        let mut frame = called_with(Value::Int(7), Value::Int(0));
        let mut host = runs(true, Stop::At(7));
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(4), "{mode:?}");
        assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
    }
}

/// Nor is it a failure where the steps end inside of a `try`: nothing went wrong.
#[test]
fn a_body_whose_steps_end_in_a_try_does_not_count_that() {
    // A block of its own begins with the `steps`, since one way comes there from the test.
    let mut f = function(
        3,
        2,
        vec![
            Instr::abx(Op::TRY_ENTER, 0, 0),
            Instr::asbx(Op::TEST, 0, 1),
            Instr::asbx(Op::LOADINT, 0, 1),
            steps(0, 5), // pc 3
            Instr::abc(Op::DIV, 0, 0, 1),
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::abc(Op::RET, 0, 0, 0),
            Instr::abc(Op::RET, 1, 0, 0), // pc 7, the catch
        ],
    );
    f.handlers = vec![HandlerEntry {
        pc_start: 1,
        pc_end: 6,
        handler_pc: 7,
        catch_reg: 2,
        finally_pc: RESERVED_U32,
    }];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (budget, at) in [(4, 3), (5, 4)] {
            let mut frame = vec![Value::Int(7), Value::Int(0), Value::Null];
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, budget, &mut host);
            assert_eq!(stop, Stop::At(at), "{mode:?}");
            // With one step more it's the division that ends it, by zero.
            let counts = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
            assert_eq!(counts, at == 4, "{mode:?}");
        }
    }
}

/// What the `try` made is held by its register's place when the error comes, once, and what
/// that register had is gone. The runtime has made the error, and nobody runs the division
/// again.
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
            ..runs(own, Stop::At(7))
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::Raised(4), "{mode:?}");
        let opened: &[(u32, u32)] = if own { &[(2, 3)] } else { &[] };
        assert_eq!(host.run_calls, opened, "{mode:?}");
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
        let mut host = Recording::default();
        let (stop, ctx) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!((stop, ctx.within), (Stop::At(1), 1), "{mode:?}");
        assert_ne!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}: counted");
        assert_eq!(frame[0].repr(), "6", "{mode:?}");
        assert_eq!(
            host.run_calls,
            [],
            "{mode:?}: the `try` is nobody's to open"
        );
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
        // It goes well, and nobody is asked for either end of the `try`.
        let mut its = own();
        let mut host = Recording::default();
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(host.run_calls, [], "{said}");
        assert_eq!(
            (came.stop, came.calls),
            (Stop::At(13), vec![0, 1]),
            "{said}"
        );
        assert_eq!(its[5].repr(), "[9]", "{said}");
        // The budget ends at the function's first step, and the runtime says so.
        let mut its = own();
        let mut host = Recording {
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
            run_returns: vec![Stop::Raised(6)],
            ..Recording::default()
        };
        let came = bodies.enter(0, &mut its, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::Raised(6), vec![0, 0]),
            "{said}"
        );
        assert_eq!(host.run_calls, [(6, 7)], "{said}");
        assert_eq!(its[4].repr(), "7", "{said}: `t` is the old one");
    }
}

/// The VM asks the function alone whether it keeps a record of its tries. This one is come to
/// in one loop or in two, as no lowering writes it, and so it does. With the call in place,
/// whose `steps` stand in none, it looks as if it needn't.
#[test]
fn a_function_that_needs_its_records_alone_needs_them_with_a_call_in_place() {
    let mut main = function(
        12,
        0,
        vec![
            Instr::asbx(Op::LOADINT, 0, 1),
            Instr::asbx(Op::TEST, 5, 2),
            steps(1, 1),
            Instr::asbx(Op::JMP, 0, 1),
            steps(2, 1),
            Instr::abc(Op::MOV, 7, 5, 0), // pc 5
            Instr::abc(Op::MOV, 8, 4, 0),
            Instr::abc(Op::CALLF, 6, 2, 0),
            Instr::abx(Op::TRY_ENTER, 0, 0), // pc 8
            Instr::abc(Op::ADD, 0, 0, 6),
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
            Instr::abc(Op::RET, 0, 0, 0),
            Instr::abc(Op::TRY_LEAVE, 0, 0, 0), // pc 12, the catch
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    );
    main.children = vec![element()];
    main.callees = vec![1];
    main.handlers = vec![HandlerEntry {
        pc_start: 9,
        pc_end: 11,
        handler_pc: 12,
        catch_reg: 10,
        finally_pc: RESERVED_U32,
    }];
    let m = module(main);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        assert_eq!(rows[0].calls.len(), 1, "{mode:?}");
        let mut frame = about_to_give(list_of(ints(&[4, 5])));
        let mut host = Recording {
            run_returns: vec![Stop::At(9), Stop::At(11)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!((stop, frame[0].repr().as_str()), (Stop::At(11), "5"));
        assert_eq!(host.run_calls, [(8, 9), (10, 11)], "{mode:?}");
    }
}

/// `items = [1, 2, 3]; for i in 0..3 { try { total += items[i]; "${i}" } ashtray { } }`, or the
/// same without the `try`.
fn a_loop_over_a_list(tries: bool) -> Module {
    let of_the_try = |op| match tries {
        true => Instr::abc(op, 0, 0, 0),
        false => Instr::abc(Op::NOP, 0, 0, 0),
    };
    let mut f = function(
        8,
        0,
        vec![
            Instr::abc(Op::LISTOF, 0, 0, 0),
            Instr::asbx(Op::LOADINT, 5, 0),
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 3),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 9),
            steps(1, 1), // pc 6
            of_the_try(Op::TRY_ENTER),
            Instr::abc(Op::GETINDEX, 6, 0, 4),
            Instr::abc(Op::ADD, 5, 5, 6),
            Instr::abc(Op::INTERP, 7, 4, 3),
            of_the_try(Op::TRY_LEAVE),
            Instr::asbx(Op::JMP, 0, 1),
            of_the_try(Op::TRY_LEAVE), // pc 13, the catch
            Instr::asbx(Op::FORLOOP, 1, -9),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    f.constants = vec![Constant::Int(1), Constant::Int(2), Constant::Int(3)];
    f.lists = vec![(0..3).map(Operand::Const).collect()];
    if tries {
        f.handlers = vec![HandlerEntry {
            pc_start: 8,
            pc_end: 12,
            handler_pc: 13,
            catch_reg: 6,
            finally_pc: RESERVED_U32,
        }];
    }
    module(f)
}

/// Where the VM comes in at a catch nothing is known, and that is nothing to the way that runs:
/// a loop with a `try` in it asks its list where the items lie as often as without, which is
/// once. (The runtime puts others there in each turn here, as it makes the text, which it never
/// does. So who asks again finds those.)
#[test]
fn a_loop_with_a_try_knows_what_it_knows_without() {
    for tries in [false, true] {
        let (code, rows) = load(&a_loop_over_a_list(tries), Rule::Every, Mode::Walked);
        let mut frame = vec![Value::Null; 8];
        let mut host = Recording {
            moves_list: Some(0),
            quick_returns: vec![(1, Some((7, Value::Null))); 3],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(15), "tries: {tries}");
        assert_eq!(host.quick_calls, [10; 3], "tries: {tries}");
        assert_eq!(frame[5].repr(), "6", "tries: {tries}");
    }
}
