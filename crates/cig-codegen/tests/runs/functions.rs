// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A function that a script makes while it runs. The body lays down what it captures, and the
//! runtime makes it from that. No frame stands for it, so nothing is asked of one.

use super::*;
use cig_native::block::SHARED;
use cig_native::value::FUNC;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// A function over these registers of the one around it, or over these of its variables.
fn over(captured: &[(UpvalKind, u16)]) -> Function {
    let mut f = function(1, 0, vec![Instr::abc(Op::RET, 0, 0, 0)]);
    f.kind = FuncKind::Lambda;
    let each = captured.iter();
    f.upvalues = each
        .map(|(kind, index)| UpvalDesc {
            kind: *kind,
            index: *index,
        })
        .collect();
    f
}

fn over_registers(registers: &[u16]) -> Function {
    let each = registers.iter().map(|r| (UpvalKind::ParentLocal, *r));
    over(&each.collect::<Vec<_>>())
}

/// `fn(five values) { snuff <this function> }`.
fn makes(it: Function) -> Module {
    let mut f = function(
        6,
        5,
        vec![Instr::abx(Op::CLOSURE, 5, 0), Instr::abc(Op::RET, 5, 0, 0)],
    );
    f.children = vec![it];
    module(f)
}

fn five() -> Vec<Value> {
    let mut five = vec![
        Value::Int(7),
        list_of(ints(&[1, 2])),
        record(&[("n", Value::Int(3))]),
        Value::str("a text that is somewhere"),
        Value::float(2.5),
    ];
    five.push(Value::Null);
    five
}

#[test]
fn a_function_is_made_out_of_what_it_captures_and_nobody_looks_at_the_frame() {
    for mode in MODES {
        for registers in [&[][..], &[1], &[2, 0], &[3, 4, 1], &[0, 1, 2, 3]] {
            let (code, rows) = load(&makes(over_registers(registers)), Rule::Every, mode);
            let five = five();
            let mut frame = five.clone();
            let made = a_function();
            // Each value has two holders while the function is made: this test and the frame.
            let watched = registers.iter().find(|r| (1..=3).contains(*r));
            let mut host = Recording {
                function_returns: vec![Some(made.clone())],
                watched: watched.map(|r| five[*r as usize].clone()),
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(1), "{mode:?} {registers:?}");
            let laid: Vec<_> = registers
                .iter()
                .map(|r| laid_as(&five[*r as usize]))
                .collect();
            assert_eq!(host.function_calls, [(1, laid)], "{mode:?}");
            assert!(host.quick_calls.is_empty() && host.run_calls.is_empty());
            assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0);
            // All of it was lent. The frame lets go of it afterwards, and nobody else has it.
            assert!(host.held_at_builtin.iter().all(|held| *held == 3));
            assert_eq!(host.held_at_builtin.len(), usize::from(watched.is_some()));
            drop((frame.drain(..5), host));
            assert_eq!([&five[1], &five[2], &five[3]].map(holders), [1; 3]);
            // The one holder of the function is its register.
            assert_eq!(laid_as(&frame[0]), laid_as(&made), "{mode:?}");
            assert_eq!(laid_as(&made).0, FUNC);
            let Value::Func(made) = made else {
                panic!("a function")
            };
            assert_eq!(std::rc::Rc::strong_count(&made), 2, "{mode:?}");
        }
    }
}

/// `fn(tree, other) { stick part = tree.v; stick made = pack() => other; <the rest> }`. The runtime may
/// look for what holds itself when it makes a function, and doesn't know that a register is lent `part`.
/// If nobody reads `tree` again its place may have something else, behind a way aside. So `part` has a
/// holder more meanwhile, unless nobody reads it either, or `tree` is read again.
#[test]
fn what_a_register_is_lent_is_held_while_a_function_is_made() {
    let again = Instr::abc(Op::GETFIELD, 4, 0, 0);
    for mode in MODES {
        for (rest, gives, more) in [(None, 2, 1), (None, 3, 0), (Some(again), 2, 0)] {
            let mut code = vec![
                Instr::abc(Op::GETFIELD, 2, 0, 0),
                Instr::abx(Op::CLOSURE, 3, 0),
            ];
            code.extend(rest);
            code.push(Instr::abc(Op::RET, gives, 0, 0));
            let end = code.len() as u32 - 1;
            let mut f = function(5, 2, code);
            f.constants = vec![Constant::Str("v".into())];
            f.children = vec![over_registers(&[1])];
            let (code, rows) = load(&module(f), Rule::Every, mode);
            let part = list_of(ints(&[1]));
            let tree = whole(&record(&[("v", part.clone())]));
            let mut sites = vec![0; 256];
            (sites[0], sites[2]) = (found(shape_of(&tree), 0), found(shape_of(&tree), 0));
            let mut frame = vec![tree, list_of(ints(&[2]))];
            frame.resize(5, Value::Null);
            let mut host = Recording {
                sites,
                function_returns: vec![Some(a_function())],
                watched: Some(part.clone()),
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(end), "{mode:?}");
            assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0);
            // The tree has it, this test, and whoever watches.
            assert_eq!(host.held_at_builtin, [3 + more], "{mode:?} gives R{gives}");
            drop((frame, host));
            assert_eq!(holders(&part), 1, "{mode:?} gives R{gives}");
        }
    }
}

/// `fn(tree, keep, rare) { stick part = tree.v; keep.w; if rare { keep.w = part; snuff keep.w }; stick
/// made = pack() => keep; keep.w; snuff part }`. On the way that is seldom taken `part` was read out of
/// `keep` as well, which is read again behind the function. On the other one it hangs on nothing that
/// stays, and has a holder more meanwhile, whichever of the two ways the code has first.
#[test]
fn what_hangs_on_something_on_another_way_is_held_on_this_one() {
    let rare = [
        Instr::abc(Op::SETFIELD, 1, 1, 3),
        Instr::abc(Op::GETFIELD, 6, 1, 1),
        Instr::abc(Op::RET, 6, 0, 0),
    ];
    let usual = [
        Instr::abx(Op::CLOSURE, 4, 0),
        Instr::abc(Op::GETFIELD, 5, 1, 1),
        Instr::abc(Op::RET, 3, 0, 0),
    ];
    for mode in MODES {
        for (test, first, other, end) in [(Op::TESTN, rare, usual, 8), (Op::TEST, usual, rare, 5)] {
            let mut code = vec![
                Instr::abc(Op::GETFIELD, 3, 0, 0),
                Instr::abc(Op::GETFIELD, 5, 1, 1),
                Instr::asbx(test, 2, 3),
            ];
            code.extend(first);
            code.extend(other);
            let mut f = function(7, 3, code);
            f.constants = ["v", "w"].map(|s| Constant::Str(s.into())).to_vec();
            f.children = vec![over_registers(&[1])];
            let (code, rows) = load(&module(f), Rule::Every, mode);
            let part = list_of(ints(&[1]));
            let tree = whole(&record(&[("v", part.clone())]));
            let keep = whole(&record(&[("w", Value::Null)]));
            let mut sites = vec![found(shape_of(&keep), 0); 256];
            sites[0] = found(shape_of(&tree), 0);
            let mut frame = vec![tree, keep, Value::bool(false)];
            frame.resize(7, Value::Null);
            let mut host = Recording {
                sites,
                function_returns: vec![Some(a_function())],
                watched: Some(part.clone()),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(end), "{mode:?} {test:?}");
            // The tree has it, this test, and whoever watches.
            assert_eq!(host.held_at_builtin, [3 + 1], "{mode:?} {test:?}");
            drop((frame, host));
            assert_eq!(holders(&part), 1, "{mode:?} {test:?}");
        }
    }
}

/// Where the runtime has none to give the body leaves in front of it, and the bytecode makes it.
/// All that the function captures lies in the frame then, held as it was before.
#[test]
fn the_bytecode_makes_what_the_runtime_does_not() {
    for mode in MODES {
        for registers in [&[0u16, 1, 2, 3][..], &[4, 3, 2, 1]] {
            let (code, rows) = load(&makes(over_registers(registers)), Rule::Every, mode);
            let five = five();
            let mut frame = five.clone();
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(0), "{mode:?}");
            assert_eq!(host.function_calls.len(), 1, "{mode:?}");
            for r in registers.iter().map(|r| usize::from(*r)) {
                assert_eq!(laid_as(&frame[r]), laid_as(&five[r]), "{mode:?} {r}");
            }
            assert_eq!([&five[1], &five[2], &five[3]].map(holders), [2; 3]);
        }
    }
}

/// More than there is room for is for the runtime to find where a frame stands.
#[test]
fn what_a_body_can_not_lay_down_is_made_from_a_frame() {
    for mode in MODES {
        let m = makes(over_registers(&[0, 1, 2, 3, 4]));
        let (code, rows) = load(&m, Rule::Every, mode);
        let mut host = Recording {
            quick_returns: vec![(1, Some((5, a_function())))],
            ..Recording::default()
        };
        enter(&code, &rows, 0, &mut five(), 100, &mut host);
        assert_eq!(host.quick_calls, [0], "{mode:?}");
        assert!(host.function_calls.is_empty(), "{mode:?}");
    }
}

/// So is a function over a variable that the one around it captured itself, and one that goes into a
/// register that carries a cell: the first isn't in a register at all, and the second goes where
/// the cell has its value.
#[test]
fn what_lies_in_no_register_is_the_runtimes() {
    let around = {
        let mut f = function(
            6,
            5,
            vec![Instr::abx(Op::CLOSURE, 5, 0), Instr::abc(Op::RET, 5, 0, 0)],
        );
        f.upvalues = vec![UpvalDesc {
            kind: UpvalKind::ParentLocal,
            index: 0,
        }];
        f.children = vec![over(&[
            (UpvalKind::ParentLocal, 1),
            (UpvalKind::ParentUpvalue, 0),
        ])];
        module(f)
    };
    let into_a_cell = {
        let mut f = function(
            6,
            5,
            vec![
                Instr::abc(Op::CELLNEW, 5, 0, 0),
                Instr::abx(Op::CLOSURE, 5, 0),
                Instr::abc(Op::RET, 5, 0, 0),
            ],
        );
        f.children = vec![over_registers(&[1])];
        module(f)
    };
    for mode in MODES {
        for (m, at) in [(&around, 0), (&into_a_cell, 1)] {
            let (code, rows) = load(m, Rule::Every, mode);
            let mut host = Recording {
                run_returns: vec![Stop::At(1); 2],
                quick_returns: vec![(1, Some((5, a_function())))],
                ..Recording::default()
            };
            let mut frame = five();
            enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert!(host.function_calls.is_empty(), "{mode:?}, at {at}");
            let asked = host.quick_calls.contains(&at) || !host.run_calls.is_empty();
            assert!(asked, "{mode:?}, at {at}: {:?}", host.quick_calls);
        }
    }
}

/// `x = <a cell>; snuff pack() => [y, x]`: what is laid down of a shared variable is the register
/// that carries its cell. Nobody asks where its value lies.
#[test]
fn a_shared_variable_is_laid_down_as_its_register() {
    let mut f = function(
        6,
        2,
        vec![
            Instr::abc(Op::CELLNEW, 0, 0, 0),
            Instr::abx(Op::CLOSURE, 5, 0),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    f.children = vec![over_registers(&[1, 0])];
    for mode in MODES {
        let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
        // Its two arguments, and nothing in the registers that it hasn't written.
        let five = five();
        let mut frame = five[..2].to_vec();
        frame.resize(6, Value::Null);
        let mut host = Recording {
            run_returns: vec![Stop::At(1)],
            cells: BTreeMap::from([(0, LinkedList::from([Value::Int(4)]))]),
            function_returns: vec![Some(a_function())],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(2), "{mode:?}");
        let laid = vec![laid_as(&five[1]), (SHARED, 0)];
        assert_eq!(host.function_calls, [(1, laid)], "{mode:?}");
        assert!(host.quick_calls.is_empty(), "{mode:?}");
        // (A build that audits asks where the cell's value lies.)
        assert!(host.captured_calls.is_empty() || mode != Mode::Walked);
    }
}

/// A function in the place of its call makes the second of its own two functions, out of its own
/// registers. The runtime knows it by its number among all of them.
#[test]
fn a_call_in_place_names_its_own_function() {
    let mut makes_one = function(
        3,
        1,
        vec![
            steps(0, 1),
            Instr::abx(Op::CLOSURE, 1, 1),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    makes_one.kind = FuncKind::Pull;
    makes_one.children = vec![over_registers(&[0]), over_registers(&[0])];
    let mut main = function(
        12,
        5,
        vec![
            Instr::abc(Op::MOV, 6, 1, 0),
            Instr::abc(Op::CALLF, 5, 1, 0),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    main.children = vec![over_registers(&[]), makes_one];
    main.callees = vec![2];
    let m = module(main);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let placed = cig_native::Placed {
            within: 0,
            pc: 1,
            func: 2,
        };
        assert_eq!(rows[0].calls, [placed], "{mode:?}");
        let five = five();
        let mut frame = five.clone();
        frame.resize(16, Value::Null);
        let mut host = Recording {
            function_returns: vec![Some(a_function())],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(2), "{mode:?}");
        // The top level is 0, the first function in it 1, `makes_one` 2, and its two 3 and 4.
        let laid = vec![laid_as(&five[1])];
        assert_eq!(host.function_calls, [(4, laid)], "{mode:?}");
        assert!(host.within.is_empty(), "{mode:?}: no frame of the call");
    }
}
