// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A variable that a function shares with one that was made in it. Its register carries a
//! cell. The runtime says once where the cell's value lies, and machine code reads and writes
//! it there. The register's own place in the frame has whatever it had before that, which is
//! nobody's business here.

use super::*;
use cig_native::layout::OWN_CELL;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// Instructions on six registers, the first of them the one parameter, with the constants 1
/// and 10. The first is `cellnew R0`.
fn sharing(instrs: &[Instr]) -> Module {
    let cell = [Instr::abc(Op::CELLNEW, 0, 0, 0)];
    let mut f = function(6, 1, [&cell, instrs].concat());
    f.constants = vec![Constant::Int(1), Constant::Int(10)];
    module(f)
}

fn mov(to: u8, from: u8) -> Instr {
    Instr::abc(Op::MOV, to, from, 0)
}

fn ret(r: u8) -> Instr {
    Instr::abc(Op::RET, r, 0, 0)
}

/// A host whose `R0` carries a cell with `value` in it. The interpreter makes that cell, and
/// goes on behind it.
fn with_a_cell(value: Value) -> Recording {
    Recording {
        run_returns: vec![Stop::At(1)],
        cells: BTreeMap::from([(0, LinkedList::from([value]))]),
        ..Recording::default()
    }
}

/// Machine code asked so many times where the cell's value lies. A build that audits asks at
/// each read and write whether it lies there still.
fn asked(host: &Recording, mode: Mode, times: usize) {
    let all = &host.captured_calls;
    assert!(all.iter().all(|up| *up == OWN_CELL), "{mode:?}: {all:?}");
    match mode {
        Mode::Walked => assert_eq!(all.len(), times, "{mode:?}"),
        _ => assert!(all.len() > times, "{mode:?}: {all:?}"),
    }
}

/// What the cell holds that `R0` carries by now.
fn held(host: &Recording) -> &Value {
    host.cells[&0].back().expect("a cell")
}

#[test]
fn a_shared_variable_is_read_and_written_in_its_cell() {
    // `y = x + 1; x = y; return x * 10`
    let m = sharing(&[
        mov(1, 0),
        Instr::abc(Op::ADDK, 2, 1, 0),
        mov(0, 2),
        mov(1, 0),
        Instr::abc(Op::MULK, 2, 1, 1),
        ret(2),
    ]);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        // What the function was called with lies in the register's place still.
        let old = list_of(ints(&[1]));
        let mut frame = vec![Value::Null; 6];
        frame[0] = old.clone();
        let mut host = with_a_cell(Value::Int(4));
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!((stop, frame[2].repr().as_str()), (Stop::At(6), "50"));
        assert_eq!(held(&host).repr(), "5", "{mode:?}");
        assert_eq!(host.run_calls, [(0, 1)], "{mode:?}: the cell alone");
        asked(&host, mode, 1);
        assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
        assert_eq!((frame[0].repr().as_str(), holders(&old)), ("[1]", 2));
    }
}

/// `for i in 0..50 { x += i }`: whoever comes into the loop asks, and no turn does again.
#[test]
fn a_loop_asks_once_where_a_shared_variable_is() {
    let m = sharing(&[
        Instr::asbx(Op::LOADINT, 1, 0),
        Instr::asbx(Op::LOADINT, 2, 50),
        Instr::asbx(Op::LOADINT, 3, 1),
        Instr::asbx(Op::FORPREP, 1, 5),
        steps(1, 1), // pc 5
        mov(5, 0),
        Instr::abc(Op::ADD, 5, 5, 4),
        mov(0, 5),
        Instr::asbx(Op::FORLOOP, 1, -5),
        mov(5, 0),
        ret(5),
    ]);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        assert_eq!(rows[0].resumes, [0, 5], "{mode:?}");
        for (at, from) in [(0, 0), (5, 48)] {
            let mut frame = vec![Value::Null; 6];
            let window = [from, 50, 1, from].map(Value::Int);
            frame[1..5].clone_from_slice(&window);
            let mut host = with_a_cell(Value::Int(1_000));
            let (stop, _) = enter(&code, &rows, at, &mut frame, 100, &mut host);
            let sum: i64 = 1_000 + (from..50).sum::<i64>();
            assert_eq!(stop, Stop::At(11), "{mode:?} from {at}");
            assert_eq!(frame[5].repr(), sum.to_string(), "{mode:?} from {at}");
            assert_eq!(held(&host).repr(), sum.to_string(), "{mode:?} from {at}");
            asked(&host, mode, 1);
        }
    }
}

/// `y = x; say(); return [y, x]`: whatever runs in between may write the variable, or give the
/// register another cell. In the first case it is read again, and in the other asked for.
#[test]
fn what_somebody_else_wrote_is_read_again() {
    let m = sharing(&[
        mov(1, 0),
        Instr::abc(Op::EXHALE, 1, 1, 0),
        mov(2, 0),
        Instr::abc(Op::LISTOF, 3, 0, 0),
        ret(3),
    ]);
    let another = sharing(&[
        mov(1, 0),
        Instr::abc(Op::CELLNEW, 0, 0, 0),
        mov(2, 0),
        Instr::abc(Op::LISTOF, 3, 0, 0),
        ret(3),
    ]);
    for (mut m, times) in [(m, 1), (another, 2)] {
        m.main.lists = vec![vec![Operand::Reg(1), Operand::Reg(2)]];
        for mode in MODES {
            let (code, rows) = load(&m, Rule::Every, mode);
            let mut frame = vec![Value::Null; 6];
            let mut host = Recording {
                run_returns: vec![Stop::At(1), Stop::At(3)],
                run_cells: vec![None, Some((0, times == 2, Value::Int(7)))],
                ..with_a_cell(Value::Int(4))
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!((stop, frame[3].repr().as_str()), (Stop::At(5), "[4, 7]"));
            asked(&host, mode, times);
            let all: Vec<String> = host.cells[&0].iter().map(|it| it.repr()).collect();
            let want = if times == 2 { &["4", "7"][..] } else { &["7"] };
            assert_eq!(all, want, "{mode:?}");
        }
    }
}

/// `y = x; x = z; return y`: the variable lets go of the list that it had, and whoever read
/// it has it still.
#[test]
fn a_shared_variable_holds_what_it_has_and_nothing_else() {
    let m = sharing(&[
        mov(1, 0),
        Instr::abc(Op::LISTOF, 2, 0, 0),
        mov(0, 2),
        mov(3, 2),
        ret(1),
    ]);
    let mut m = m;
    m.main.lists = vec![vec![Operand::Const(0)]];
    let and_no_more = {
        let mut m = m.clone();
        m.main.instrs[5] = ret(3);
        m
    };
    for (m, reads) in [(&m, true), (&and_no_more, false)] {
        for mode in MODES {
            let (code, rows) = load(m, Rule::Every, mode);
            let had = list_of(ints(&[1, 2]));
            let mut frame = vec![Value::Null; 6];
            let mut host = with_a_cell(had.clone());
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(5), "{mode:?}");
            // The test's, and the register's that read it.
            assert_eq!(holders(&had), 1 + usize::from(reads), "{mode:?}");
            assert_eq!(held(&host).repr(), "[1]", "{mode:?}");
            let gives = if reads { "[1, 2]" } else { "[1]" };
            assert_eq!(frame[if reads { 1 } else { 3 }].repr(), gives, "{mode:?}");
            let held = held(&host).clone();
            drop((host, frame));
            assert_eq!((holders(&held), holders(&had)), (1, 1), "{mode:?}");
        }
    }
}

/// The register carries no cell: the bytecode reads what lies in its place.
#[test]
fn a_register_with_no_cell_is_the_interpreters() {
    let m = sharing(&[mov(1, 0), Instr::abc(Op::ADDK, 2, 1, 0), ret(2)]);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let mut frame = vec![Value::Null; 6];
        let mut host = Recording {
            run_returns: vec![Stop::At(1)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(1), "{mode:?}");
        assert_ne!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
    }
}

/// One instruction at a time there is no form for such a variable: the `mov`s are the
/// interpreter's. A function is made so if it's too long for the other way.
#[test]
fn one_instruction_at_a_time_the_interpreter_has_them() {
    let m = sharing(&[
        mov(1, 0),
        Instr::abc(Op::ADDK, 2, 1, 0),
        mov(0, 2),
        mov(1, 0),
        Instr::abc(Op::MULK, 2, 1, 1),
        ret(2),
    ]);
    for mode in [Mode::Promoted, Mode::Audited, Mode::Frame] {
        let (code, rows) = load(&m, Rule::Every, mode);
        let mut frame = vec![Value::Null; 6];
        let mut host = Recording {
            run_returns: vec![Stop::At(2), Stop::At(5)],
            run_writes: vec![vec![(1, Value::Int(4))], vec![(1, Value::Int(5))]],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!((stop, frame[2].repr().as_str()), (Stop::At(6), "50"));
        assert_eq!(host.run_calls, [(0, 2), (3, 5)], "{mode:?}");
        assert!(host.captured_calls.is_empty(), "{mode:?}");
    }
}

/// `y = x; x = z; return [y, x]`, where `z` is shared as well: a copy from one cell to another
/// is the interpreter's, and what the first one holds is read again.
#[test]
fn a_variable_that_got_what_another_one_has_is_read_again() {
    let mut m = sharing(&[
        Instr::abc(Op::CELLNEW, 4, 0, 0),
        mov(1, 0),
        mov(0, 4), // pc 3
        mov(2, 0),
        Instr::abc(Op::LISTOF, 3, 0, 0),
        ret(3),
    ]);
    m.main.lists = vec![vec![Operand::Reg(1), Operand::Reg(2)]];
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let mut frame = vec![Value::Null; 6];
        let mut host = Recording {
            run_returns: vec![Stop::At(2), Stop::At(4)],
            run_cells: vec![None, Some((0, false, Value::Int(7)))],
            ..with_a_cell(Value::Int(4))
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(host.run_calls, [(0, 2), (3, 4)], "{mode:?}");
        assert_eq!((stop, frame[3].repr().as_str()), (Stop::At(6), "[4, 7]"));
        asked(&host, mode, 1);
    }
}

/// `x = 1; f(i, i); s += x; x = 2; f(i, i); s += x` in a loop, where `f` is in place and adds
/// to a variable that it captured, which is the function's own `x`. Whatever one of them wrote
/// the other one reads.
#[test]
fn what_a_call_in_place_captured_may_be_the_functions_own() {
    let half = |x: i16| {
        [
            Instr::asbx(Op::LOADINT, 7, x),
            mov(0, 7),
            mov(8, 5),
            mov(9, 4),
            mov(10, 4),
            Instr::abc(Op::CALL, 8, 2, 0), // pc 12, 20
            mov(7, 0),
            Instr::abc(Op::ADD, 6, 6, 7),
        ]
    };
    let begin = [
        Instr::abc(Op::CELLNEW, 0, 0, 0),
        Instr::asbx(Op::LOADINT, 1, 0),
        Instr::asbx(Op::LOADINT, 2, 10),
        Instr::asbx(Op::LOADINT, 3, 1),
        Instr::asbx(Op::LOADINT, 6, 0),
        Instr::asbx(Op::FORPREP, 1, 18),
        steps(1, 1), // pc 6
    ];
    let end = [Instr::asbx(Op::FORLOOP, 1, -18), ret(6)];
    let mut main = function(12, 0, [&begin[..], &half(1), &half(2), &end].concat());
    let adds = vec![
        Instr::abc(Op::GETUP, 2, 0, 0),
        Instr::abc(Op::ADD, 2, 2, 0),
        Instr::abc(Op::SETUP, 0, 2, 0),
    ];
    let mut f = small(adds, Vec::new());
    f.upvalues = vec![captured_local(0)];
    main.children = vec![f];
    let m = module(main);
    let to_it = || Seen::Call {
        callees: vec![1],
        more: false,
    };
    let seen = profile_of(0, vec![(12, to_it()), (20, to_it())]);
    for mode in MODES {
        let bodies = called::Bodies::from_a_record(&m, mode, &[0, 2], Some(&seen));
        assert_eq!(bodies.rows[0].calls.len(), 2, "{mode:?}");
        let (block, there) = called::shared(&Value::Null);
        let mut f = called::Closure::of(&bodies, 1, vec![there]);
        let mut regs = called::regs(vec![Value::Null; 6]);
        regs[5] = f.value();
        let mut host = Recording {
            run_returns: vec![Stop::At(1)],
            // `R0`'s cell, and what `f` captured.
            captured_at: f.variables(),
            ..Recording::default()
        };
        let came = bodies.enter(0, &mut regs, called::PLENTY, &mut host);
        assert_eq!(came.stop, Stop::At(24), "{mode:?}");
        // 1 + i and 2 + i, ten times.
        assert_eq!(regs[6].repr(), "120", "{mode:?}");
        assert_eq!(host.run_calls, [(0, 1)], "{mode:?}: the cell alone");
        drop(block);
    }
}

/// What a captured variable gets is written where that lies, and what it had is let go of.
/// One that gets its first list, map or function is the runtime's to write, which remembers it
/// from then on.
#[test]
fn a_captured_variable_gets_its_first_list_from_the_runtime() {
    // (These tests have a text for a function.)
    let values: [fn() -> Value; 6] = [
        || Value::Null,
        || Value::Int(3),
        || Value::float(0.5),
        || Value::str("text"),
        || list_of(ints(&[1])),
        || Value::map(Default::default()),
    ];
    let leads = |v: &Value| matches!(v, Value::List(_) | Value::Map(_));
    let owns = |v: &Value| leads(v) || matches!(v, Value::Str(_));
    let setup = Instr::abc(Op::SETUP, 0, 0, 0);
    let mut main = function(6, 1, vec![steps(0, 1), setup, ret(0)]);
    main.upvalues = vec![UpvalDesc {
        kind: UpvalKind::ParentLocal,
        index: 0,
    }];
    let m = module(main);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (had, gets) in values
            .iter()
            .flat_map(|had| values.map(|gets| (had(), gets())))
        {
            let said = format!("{mode:?}: {} over {}", gets.repr(), had.repr());
            let mut frame = vec![Value::Null; 6];
            frame[0] = gets.clone();
            let mut host = Recording {
                captures: vec![had.clone()],
                quick_returns: vec![(1, None)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(2), "{said}");
            let is_first = leads(&gets) && !leads(&had);
            assert_eq!(host.quick_calls.len(), usize::from(is_first), "{said}");
            if is_first {
                continue;
            }
            assert_eq!(host.captures[0].repr(), gets.repr(), "{said}");
            // This test has each, and the register and the variable have the new one.
            if owns(&had) {
                assert_eq!(holders(&had), 1, "{said}: the old one");
            }
            if owns(&gets) {
                assert_eq!(holders(&gets), 3, "{said}: the new one");
            }
        }
    }
}

/// `s = [x]`: the body knows that it's a list, since it made it, and has to ask what the
/// variable had all the same.
#[test]
fn a_list_that_the_body_made_may_be_a_variables_first() {
    let mut main = function(
        6,
        1,
        vec![
            steps(0, 1),
            Instr::abc(Op::LISTOF, 1, 0, 0),
            Instr::abc(Op::SETUP, 0, 1, 0),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    );
    main.lists = vec![vec![Operand::Reg(0)]];
    main.upvalues = vec![captured_local(0)];
    let m = module(main);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (had, asks) in [
            (Value::Null, 1),
            (Value::str("text"), 1),
            (list_of(vec![]), 0),
            (Value::map(Default::default()), 0),
        ] {
            let said = format!("{mode:?}: over {}", had.repr());
            let mut frame = vec![Value::Null; 6];
            frame[0] = Value::Int(5);
            let mut host = Recording {
                captures: vec![had],
                quick_returns: vec![(1, None)],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(
                (stop, host.quick_calls.len()),
                (Stop::At(3), asks),
                "{said}"
            );
            let is = host.captures[0].repr();
            assert_eq!(is == "[5]", asks == 0, "{said}: {is}");
        }
    }
}
