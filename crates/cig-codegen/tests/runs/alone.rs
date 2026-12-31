// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Builtins and methods that are given their arguments and nothing else: a body calls them
//! with the values as it has them, and no frame stands for that.

use cigscript::stdlib::{builtin_index, Alone};

use super::called::{regs, Bodies, PLENTY};
use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// Where the call is, in each of [`ways`].
const PC: u32 = 4;

/// `main(x, y, z) { snuff x.name(y, z) }` with so many of them, or `name(x, y, z)` of a function,
/// in each way the lowering writes it. The result goes to R3, which is returned.
fn ways(name: &str, n: usize) -> Vec<(&'static str, Module, u32)> {
    let index = builtin_index(name);
    let which = match index {
        Some(index) => Alone::function(index, n),
        None => Alone::method(name, n),
    };
    let which = which.expect("one that is called so").number();
    let (n, index) = (n as u8, index.map(|index| index as u8));
    // A function's arguments lie behind the result, and a method's begin there.
    let from = if index.is_some() { 4 } else { 3 };
    let mut window: Vec<Instr> = (0..n)
        .map(|k| Instr::abc(Op::MOV, from + k, k, 0))
        .collect();
    window.insert(0, steps(0, 1));
    window.resize(PC as usize, Instr::abc(Op::NOP, 0, 0, 0));
    let mut listed = vec![steps(0, 1)];
    listed.resize(PC as usize, Instr::abc(Op::NOP, 0, 0, 0));
    match index {
        Some(index) => {
            window.push(Instr::abc(Op::CALLB, 3, index, n));
            listed.push(Instr::abc(Op::CALLB_L, 3, index, 0));
        }
        None => {
            window.push(Instr::abc(Op::CALLM, 3, 0, n - 1));
            listed.push(Instr::abc(Op::CALLM_L, 3, 0, 0));
        }
    }
    let of = |mut code: Vec<Instr>| {
        code.push(Instr::abc(Op::RET, 3, 0, 0));
        let mut main = function(8, 3, code);
        main.constants = vec![Constant::Str(name.into())];
        main.lists = vec![(0..u16::from(n)).map(Operand::Reg).collect()];
        module(main)
    };
    vec![
        ("a window", of(window), which),
        ("a list", of(listed), which),
    ]
}

fn ints_of(items: &[i64]) -> Value {
    Value::list(items.iter().copied().map(Value::Int).collect())
}

/// How a run of such a function went: where the body left, R3, and the host.
fn ran(
    m: &Module,
    mode: Mode,
    args: &[Value],
    mut host: Recording,
) -> (Stop, Value, Recording, Context) {
    let (code, rows) = load(m, Rule::Every, mode);
    let mut frame: Vec<Value> = args.to_vec();
    frame.resize(8, Value::Null);
    let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    (stop, frame[3].clone(), host, ctx)
}

/// What a builtin is given is what the registers have, and what it gives is in the register of
/// the result: with one holder that is the register's. Nobody stands in a frame, and nobody is
/// counted for the call.
#[test]
fn a_builtin_is_lent_its_arguments_and_gives_a_value_with_a_holder() {
    let given = [ints_of(&[1, 2]), Value::str("a text"), Value::float(-0.5)];
    let gives = [
        Value::Null,
        Value::bool(true),
        Value::bool(false),
        Value::Int(-7),
        Value::float(2.5),
        Value::str("made"),
        ints_of(&[5]),
    ];
    for (name, n) in [
        ("slice", 3),
        ("contains", 2),
        ("keys", 1),
        ("str", 1),
        ("range", 3),
    ] {
        for (way, m, which) in ways(name, n) {
            for mode in MODES {
                for result in &gives {
                    let said = format!("{name}, {way}, {mode:?}: {}", result.repr());
                    let host = Recording {
                        builtin_returns: vec![Came::Back(result.clone())],
                        ..Recording::default()
                    };
                    let (stop, got, host, ctx) = ran(&m, mode, &given[..n], host);
                    // The function's result is left for the VM to return.
                    assert_eq!(stop, Stop::At(PC + 1), "{said}");
                    assert_eq!(got.repr(), result.repr(), "{said}");
                    let args = given[..n].iter().map(Value::repr).collect();
                    assert_eq!(host.builtin_calls, [(which, args)], "{said}");
                    // The list is this test's, and the register's that it came in.
                    assert_eq!(host.builtin_holders, [2], "{said}");
                    let others = [&host.quick_calls, &host.again_calls, &host.clear_calls];
                    assert!(others.iter().all(|calls| calls.is_empty()), "{said}");
                    assert!(host.run_calls.is_empty() && host.stood.is_empty(), "{said}");
                    assert_eq!((ctx.steps_left, ctx.flags), (99, 0), "{said}");
                    // This test has the result, and `got` is what the register had.
                    if matches!(result, Value::Str(_) | Value::List(_)) {
                        assert_eq!(holders(result), 2, "{said}");
                    }
                    drop((got, host));
                    assert_eq!(holders(&given[0]), 1, "{said}");
                }
            }
        }
    }
}

/// An error is with the host. The body returns at the call, with the frame as the bytecode has it
/// there, and that is no guess that failed.
#[test]
fn an_error_of_a_builtin_ends_the_body_where_it_was_called() {
    for (name, n) in [("slice", 2), ("range", 3)] {
        for (way, m, which) in ways(name, n) {
            for mode in MODES {
                let said = format!("{name}, {way}, {mode:?}");
                let args = [ints_of(&[1]), Value::Int(1), Value::Int(2)];
                let host = Recording {
                    builtin_returns: vec![Came::Raised],
                    ..Recording::default()
                };
                let (stop, _, host, ctx) = ran(&m, mode, &args[..n], host);
                assert_eq!(stop, Stop::Raised(PC), "{said}");
                assert_eq!(host.builtin_calls.len(), 1, "{said}: it's called once");
                assert_eq!(host.builtin_calls[0].0, which, "{said}");
                assert!(
                    host.quick_calls.is_empty() && host.run_calls.is_empty(),
                    "{said}"
                );
                assert_eq!((ctx.steps_left, ctx.flags), (99, 0), "{said}");
                drop(host);
                assert_eq!(holders(&args[0]), 1, "{said}");
            }
        }
    }
}

/// Where the runtime says that it goes another way nothing was done: the body returns at the
/// call, which counts as a guess that failed, and the bytecode does it.
#[test]
fn what_is_done_another_way_is_the_bytecodes_to_do() {
    for (name, n) in [("slice", 2), ("get", 2)] {
        for (way, m, _) in ways(name, n) {
            for mode in MODES {
                let said = format!("{name}, {way}, {mode:?}");
                let args = [ints_of(&[1]), Value::Int(1)];
                let (stop, got, host, ctx) = ran(&m, mode, &args, Recording::default());
                assert_eq!(stop, Stop::At(PC), "{said}");
                assert_eq!(ctx.flags, Context::LEFT_ON_A_GUESS, "{said}");
                assert_eq!(host.builtin_calls.len(), 1, "{said}");
                assert!(host.quick_calls.is_empty() && host.run_calls.is_empty());
                drop((got, host));
                assert_eq!(holders(&args[0]), 1, "{said}");
            }
        }
    }
}

/// The program puts a function of its own under the name `get` in some map, on a way that isn't
/// taken here. So the runtime does `x.get(1)` where the frame stands, whatever `x` turns out to
/// be, and of a map that the body made itself. Of a list the builtin is asked as ever.
#[test]
fn a_name_that_a_map_may_have_a_function_under_is_the_runtimes() {
    let of = |on: u16| {
        let code = vec![
            steps(0, 1),
            Instr::abc(Op::NEWMAP, 6, 0, 0),
            Instr::abc(Op::LISTOF, 5, 1, 0),
            Instr::abx(Op::TESTN, 2, 2),
            Instr::abx(Op::CLOSURE, 4, 0),
            Instr::abc(Op::SETFIELD, 1, 0, 4),
            Instr::abc(Op::CALLM_L, 3, 0, 0),
            Instr::abc(Op::RET, 3, 0, 0),
        ];
        let mut main = function(8, 3, code);
        main.constants = vec![Constant::Str("get".into())];
        main.lists = vec![
            vec![Operand::Reg(on), Operand::Reg(0)],
            vec![Operand::Reg(0)],
        ];
        main.children = vec![add()];
        module(main)
    };
    let args = [Value::Int(0), Value::map(Default::default())];
    for mode in MODES {
        for (on, asked) in [(1, (0, 1)), (6, (0, 1)), (5, (1, 0))] {
            let host = Recording {
                quick_returns: vec![(1, Some((3, Value::Int(7))))],
                builtin_returns: vec![Came::Back(Value::Int(7))],
                ..Recording::default()
            };
            let (stop, got, host, _) = ran(&of(on), mode, &args, host);
            assert_eq!((stop, &*got.repr()), (Stop::At(7), "7"), "{mode:?}");
            // The list and the map are made by the body.
            let calls = (host.builtin_calls.len(), host.quick_calls.len());
            assert_eq!(calls, asked, "{mode:?}, R{on}");
        }
    }
}

/// One with more arguments than there are registers for goes the way it went.
#[test]
fn a_builtin_with_four_arguments_is_run_where_the_frame_stands() {
    let index = builtin_index("math.max").expect("a builtin") as u8;
    let code = vec![
        steps(0, 1),
        Instr::abc(Op::CALLB_L, 3, index, 0),
        Instr::abc(Op::RET, 3, 0, 0),
    ];
    let mut main = function(8, 3, code);
    main.lists = vec![[0, 1, 1, 2].map(Operand::Reg).to_vec()];
    let m = module(main);
    for mode in MODES {
        let host = Recording {
            quick_returns: vec![(1, Some((3, Value::Int(9))))],
            ..Recording::default()
        };
        let args = [ints_of(&[1]), Value::Int(1), Value::Int(2)];
        let (stop, got, host, _) = ran(&m, mode, &args, host);
        assert_eq!((stop, got.repr().as_str()), (Stop::At(2), "9"), "{mode:?}");
        let asked = (host.builtin_calls.len(), host.quick_calls.len());
        assert_eq!(asked, (0, 1), "{mode:?}");
    }
}

/// One that changes a list or a map may let go of what lies in there. So an item that the body
/// was lent has a holder of its own for the call, whether anybody reads it behind that or not.
#[test]
fn what_a_builtin_may_let_go_of_has_another_holder_meanwhile() {
    for (name, args, held) in [("insert", &[0, 1, 4][..], 3), ("contains", &[0, 4], 2)] {
        for read in [3, 4] {
            // `item = x[y]; R3 = x.name(..item..)`, and one of the two is returned.
            let code = vec![
                steps(0, 1),
                Instr::abc(Op::GETINDEX, 4, 0, 1),
                Instr::abc(Op::CALLM_L, 3, 0, 0),
                Instr::abc(Op::RET, read, 0, 0),
            ];
            let mut main = function(8, 2, code);
            main.constants = vec![Constant::Str(name.into())];
            main.lists = vec![args.iter().copied().map(Operand::Reg).collect()];
            let m = module(main);
            for mode in MODES {
                let said = format!("{name}, R{read} is read, {mode:?}");
                let (code, rows) = load(&m, Rule::Every, mode);
                let item = ints_of(&[7]);
                let mut frame = vec![Value::list(vec![item.clone()]), Value::Int(0)];
                frame.resize(8, Value::Null);
                let mut host = Recording {
                    builtin_returns: vec![Came::Back(Value::Null)],
                    ..Recording::default()
                };
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(stop, Stop::At(3), "{said}");
                // The test has the item, and so has the list, which is the register's.
                assert_eq!(host.builtin_holders, [1, held], "{said}");
                drop(frame);
                assert_eq!(holders(&item), 1, "{said}");
            }
        }
    }
}

/// `for i in 0..3 { total += items[i]; str(i) }`: what the body knows of the list stays known
/// over the call, and over `items.remove(1)` it doesn't. (This host puts other items there in
/// the meantime. So who asks again finds those.)
#[test]
fn what_a_body_knows_stays_known_over_a_builtin_that_changes_nothing() {
    let index = builtin_index("str").expect("a builtin") as u8;
    let calls = [
        (Instr::abc(Op::CALLB_L, 7, index, 1), "6"),
        (Instr::abc(Op::CALLM_L, 7, 3, 2), "306"),
    ];
    for (call, total) in calls {
        a_loop_that_reads_and_calls(call, total);
    }
}

/// `a = items[2]; str(a); a + items[2]`: behind a builtin that changes nothing the body reads
/// where it read before, and behind `items.remove(1)` it looks again. (This host, too, puts other
/// items there in the meantime.)
#[test]
fn a_list_is_looked_at_again_behind_a_builtin_that_changes_it() {
    let index = builtin_index("str").expect("a builtin") as u8;
    // (`str` moves no list, and an audit would say so.)
    let calls = [
        (
            Instr::abc(Op::CALLB_L, 4, index, 0),
            "6",
            vec![Mode::Walked],
        ),
        (Instr::abc(Op::CALLM_L, 4, 1, 1), "106", MODES.to_vec()),
    ];
    for (call, total, modes) in calls {
        let code = vec![
            Instr::asbx(Op::LOADINT, 1, 2),
            Instr::abc(Op::GETINDEX, 2, 0, 1),
            call,
            Instr::abc(Op::GETINDEX, 3, 0, 1),
            Instr::abc(Op::ADD, 3, 2, 3),
            Instr::abc(Op::RET, 3, 0, 0),
        ];
        let mut main = function(5, 1, code);
        main.constants = vec![Constant::Int(1), Constant::Str("remove".into())];
        main.lists = vec![
            vec![Operand::Reg(2)],
            vec![Operand::Reg(0), Operand::Const(0)],
        ];
        let m = module(main);
        for mode in modes {
            let host = Recording {
                moves_list: Some(0),
                builtin_returns: vec![Came::Back(Value::str("3"))],
                ..Recording::default()
            };
            let (stop, got, host, _) = ran(&m, mode, &[ints_of(&[1, 2, 3])], host);
            assert_eq!((stop, &*got.repr()), (Stop::At(5), total), "{mode:?}");
            assert_eq!(host.builtin_calls.len(), 1, "{mode:?}");
        }
    }
}

fn a_loop_that_reads_and_calls(call: Instr, total: &str) {
    let mut main = function(
        8,
        0,
        vec![
            Instr::abc(Op::LISTOF, 0, 0, 0),
            Instr::asbx(Op::LOADINT, 5, 0),
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 3),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 5),
            steps(1, 1), // pc 6
            Instr::abc(Op::GETINDEX, 6, 0, 4),
            Instr::abc(Op::ADD, 5, 5, 6),
            call,
            Instr::asbx(Op::FORLOOP, 1, -5),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    main.constants = vec![
        Constant::Int(1),
        Constant::Int(2),
        Constant::Int(3),
        Constant::Str("remove".into()),
    ];
    main.lists = vec![
        (0..3).map(Operand::Const).collect(),
        vec![Operand::Reg(4)],
        vec![Operand::Reg(0), Operand::Const(0)],
    ];
    let m = module(main);
    let (code, rows) = load(&m, Rule::Every, Mode::Walked);
    let mut frame = vec![Value::Null; 8];
    let mut host = Recording {
        moves_list: Some(0),
        builtin_returns: (0..3)
            .map(|n| Came::Back(Value::str(format!("{n}"))))
            .collect(),
        ..Recording::default()
    };
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
    assert_eq!(stop, Stop::At(11));
    assert_eq!(host.builtin_calls.len(), 3);
    assert_eq!(frame[5].repr(), total);
}

/// The function in place that calls one has no frame, and none is made. What the call is given
/// lies where the loop around it has it. An error says which call it was in.
#[test]
fn a_builtin_is_called_in_a_call_in_place() {
    let index = builtin_index("str").expect("a builtin") as u8;
    // `does(o, i) { snuff str(i) }`, written in the loop that calls it.
    let mut does = small(vec![Instr::abc(Op::CALLB_L, 2, index, 0)], Vec::new());
    does.lists = vec![vec![Operand::Reg(1)]];
    let m = loop_that_calls(does);
    for mode in MODES {
        let bodies = Bodies::of(&m, mode, &[0, 1]);
        assert_eq!(bodies.rows[0].calls.len(), 1, "{mode:?}: it is in place");
        let mut its = regs(at_the_call(0, 9));
        let mut host = Recording {
            builtin_returns: vec![Came::Back(Value::str("nine"))],
            ..Recording::default()
        };
        let came = bodies.enter(5, &mut its, PLENTY, &mut host);
        assert_eq!(came.stop, Stop::At(11), "{mode:?}");
        assert_eq!(host.builtin_calls[0].1, ["9"], "{mode:?}");
        assert!(
            host.quick_calls.is_empty() && host.stood.is_empty(),
            "{mode:?}"
        );
        let mut its = regs(at_the_call(0, 9));
        let mut host = Recording {
            builtin_returns: vec![Came::Raised],
            ..Recording::default()
        };
        let came = bodies.enter(5, &mut its, PLENTY, &mut host);
        // The pc is of the function in place, and the context says which call that is.
        assert_eq!(came.stop, Stop::Raised(1), "{mode:?}");
    }
}

/// `does(o, i) { snuff str(i) }` once more, with the call's window from `o` on, so that `i`
/// itself is what it's given. An argument that stands in a range of registers isn't lent to a
/// function in place: it's where the function has it, and is read there.
#[test]
fn a_window_in_a_call_in_place_has_its_arguments_where_the_function_has_them() {
    let index = builtin_index("str").expect("a builtin") as u8;
    let work = vec![
        Instr::abc(Op::CALLB, 0, index, 1),
        Instr::abc(Op::MOV, 2, 0, 0),
    ];
    let m = loop_that_calls(small(work, Vec::new()));
    for mode in MODES {
        let bodies = Bodies::of(&m, mode, &[0, 1]);
        assert_eq!(bodies.rows[0].calls.len(), 1, "{mode:?}: it is in place");
        let mut its = regs(at_the_call(0, 9));
        let mut host = Recording {
            builtin_returns: vec![Came::Back(Value::str("nine"))],
            ..Recording::default()
        };
        let came = bodies.enter(5, &mut its, PLENTY, &mut host);
        assert_eq!(came.stop, Stop::At(11), "{mode:?}");
        assert_eq!(host.builtin_calls.len(), 1, "{mode:?}");
        assert_eq!(host.builtin_calls[0].1, ["9"], "{mode:?}");
        assert_eq!(its[0].repr(), "\"nine\"", "{mode:?}");
    }
}

/// `"a ${x}${7}${y}"`, as a list of operands and as a window: what lies in registers is handed
/// over, lent, with the number of the function and of the list, and nobody stands in a frame.
#[test]
fn a_text_in_quotes_is_put_together_with_no_frame() {
    let of = |form: Instr, list: Vec<Operand>| {
        let mut main = function(8, 3, vec![steps(0, 1), form, Instr::abc(Op::RET, 3, 0, 0)]);
        main.constants = vec![Constant::Str("a ".into()), Constant::Int(7)];
        main.lists = vec![vec![Operand::Reg(0)], list];
        module(main)
    };
    let (reg, constant) = (Operand::Reg, Operand::Const);
    let listed = |parts: &[Operand]| of(Instr::abc(Op::INTERP_L, 3, 1, 0), parts.to_vec());
    let window = |n: u8| of(Instr::abc(Op::INTERP, 3, 0, n - 1), Vec::new());
    let by_list = Alone::text(0, 1).expect("a number").number();
    let all = Alone::TEXT_OF_ALL.number();
    let args = [ints_of(&[1, 2]), Value::str("a text"), Value::float(-0.5)];
    let cases = [
        (
            listed(&[constant(0), reg(0), constant(1), reg(1)]),
            by_list,
            &[0, 1][..],
        ),
        (listed(&[reg(2), reg(0), reg(2)]), by_list, &[2, 0, 2]),
        (listed(&[constant(0), constant(1)]), by_list, &[]),
        (window(1), all, &[0]),
        (window(3), all, &[0, 1, 2]),
    ];
    for (m, which, given) in &cases {
        for mode in MODES {
            let made = Value::str("made");
            let host = Recording {
                builtin_returns: vec![Came::Back(made.clone())],
                ..Recording::default()
            };
            let (stop, got, host, _) = ran(m, mode, &args, host);
            assert_eq!((stop, got.repr()), (Stop::At(2), made.repr()), "{mode:?}");
            let given = given.iter().map(|r| args[*r as usize].repr()).collect();
            assert_eq!(host.builtin_calls, [(*which, given)], "{mode:?}");
            assert!(
                host.quick_calls.is_empty() && host.stood.is_empty(),
                "{mode:?}"
            );
            drop(host);
            assert_eq!([holders(&made), holders(&args[0])], [2, 1], "{mode:?}");
        }
    }
    // So it is where the text takes the register that a number was in.
    let text = Instr::abc(Op::INTERP_L, 3, 1, 0);
    let mut over = of(text, vec![reg(3), constant(0), reg(1)]);
    over.main.instrs.insert(1, Instr::asbx(Op::LOADINT, 3, 5));
    for mode in MODES {
        let host = Recording {
            builtin_returns: vec![Came::Back(Value::str("made"))],
            ..Recording::default()
        };
        let (stop, got, host, _) = ran(&over, mode, &args, host);
        assert_eq!((stop, &*got.repr()), (Stop::At(3), "\"made\""), "{mode:?}");
        let given = vec!["5".to_string(), args[1].repr()];
        assert_eq!(host.builtin_calls, [(by_list, given)], "{mode:?}");
        assert!(host.quick_calls.is_empty(), "{mode:?}");
    }
    // A text that grows is the runtime's, which makes it longer in its register. And so is one
    // with more parts than go into the machine's.
    let grows = of(Instr::abc(Op::INTERP_L, 0, 1, 0), vec![reg(0), constant(0)]);
    let many = listed(&[reg(0), reg(1), reg(2), reg(0)]);
    for m in [grows, many] {
        for mode in MODES {
            let host = Recording {
                quick_returns: vec![(1, None)],
                ..Recording::default()
            };
            let (stop, _, host, _) = ran(&m, mode, &args, host);
            assert_eq!(stop, Stop::At(2), "{mode:?}");
            assert_eq!(
                (host.quick_calls.len(), host.builtin_calls.len()),
                (1, 0),
                "{mode:?}"
            );
        }
    }
}

/// In a function that is written where it's called the lists have other numbers. The runtime is
/// told the function's own, and what the caller lends it.
#[test]
fn a_text_of_a_function_in_place_is_that_functions_own() {
    let mut callee = small(
        vec![Instr::abc(Op::INTERP_L, 2, 1, 0)],
        vec![Constant::Int(1)],
    );
    let (reg, constant) = (Operand::Reg, Operand::Const);
    callee.lists = vec![Vec::new(), vec![reg(1), constant(0), reg(0)]];
    let mut m = loop_that_calls(callee);
    m.main.lists = vec![Vec::new(), Vec::new(), vec![reg(0)]];
    let which = Alone::text(1, 1).expect("a number").number();
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Loops, mode);
        assert_eq!(rows[0].calls.len(), 1, "{mode:?}: in place");
        let mut frame = at_the_call(0, 0);
        let mut host = Recording {
            builtin_returns: vec![Came::Back(Value::str("s")); 10],
            ..Recording::default()
        };
        enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
        assert_eq!(host.builtin_calls.len(), 10, "{mode:?}");
        assert!(host
            .builtin_calls
            .iter()
            .all(|(n, args)| (*n, args.len()) == (which, 2)));
    }
}
