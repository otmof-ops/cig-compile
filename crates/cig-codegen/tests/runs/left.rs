// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What lies where nobody reads it when a loop begins, and what its turns leave there.

use super::called::{regs, too_long, Bodies, PLENTY};
use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `for i in 0..3 { work }; return sum`, with the sum in `R2`, `i` in `R6` and a zero in `R8`.
/// The loop's first instruction is the fifth, and each turn takes one step there.
fn turns(work: &[Instr]) -> Function {
    let far = work.len() as i16 + 2;
    let first = [
        Instr::asbx(Op::LOADINT, 8, 0),
        Instr::asbx(Op::LOADINT, 2, 0),
        Instr::asbx(Op::LOADINT, 3, 0),
        Instr::asbx(Op::LOADINT, 4, 3),
        Instr::asbx(Op::LOADINT, 5, 1),
        Instr::asbx(Op::FORPREP, 3, far),
        steps(1, 1),
    ];
    let last = [
        Instr::asbx(Op::FORLOOP, 3, -far),
        Instr::abc(Op::RET, 2, 0, 0),
    ];
    function(10, 2, [&first[..], work, &last].concat())
}

const HEAD: u32 = 6;

fn rows_of(n: i64) -> Value {
    list_of((1..=n).map(|i| list_of(vec![Value::Int(i)])).collect())
}

/// `for i in 0..3 { v = xs[i]; sum += v[0] }`, where something else lies in the place of `v`.
/// That goes before the first turn, and what the loop is lent never comes to that place.
#[test]
fn a_place_that_no_turn_fills_is_empty_from_the_beginning() {
    let f = turns(&[
        Instr::abc(Op::GETINDEX, 1, 0, 6),
        Instr::abc(Op::GETINDEX, 7, 1, 8),
        Instr::abc(Op::ADD, 2, 2, 7),
    ]);
    let end = f.instrs.len() as u32 - 1;
    let m = module(f);
    for mode in MODES {
        let (code, bodies) = load(&m, Rule::Every, mode);
        for (n, stop, sum) in [(0, HEAD, "0"), (1, HEAD, "1"), (100, end, "6")] {
            let said = format!("{mode:?}, {n} steps");
            let (xs, old) = (rows_of(3), list_of(Vec::new()));
            let mut frame = vec![Value::Null; 10];
            (frame[0], frame[1]) = (xs.clone(), old.clone());
            let mut host = Recording::default();
            let (is, _) = enter(&code, &bodies, 0, &mut frame, n, &mut host);
            assert_eq!(
                (is, frame[2].repr()),
                (Stop::At(stop), sum.into()),
                "{said}"
            );
            assert_eq!(holders(&old), 1, "{said}: it's gone from there");
            super::called::was_left_alone(&host, &said);
            drop(frame);
            assert_eq!(holders(&xs), 1, "{said}");
        }
    }
}

/// `w = [7]; for i in 0..3 { sum += w[0]; w = xs[i] }`: the first value lies in its own place, and
/// goes when the first turn has read it.
#[test]
fn a_value_of_its_own_is_there_until_a_turn_has_read_it() {
    let mut f = turns(&[
        Instr::abc(Op::GETINDEX, 7, 1, 8),
        Instr::abc(Op::ADD, 2, 2, 7),
        Instr::abc(Op::GETINDEX, 1, 0, 6),
    ]);
    // In front of the loop, and the list is read behind it.
    f.constants = vec![Constant::Int(7)];
    f.lists = vec![
        vec![Operand::Const(0)],
        vec![Operand::Reg(2), Operand::Reg(1)],
    ];
    f.instrs.insert(1, Instr::abc(Op::LISTOF, 1, 0, 0));
    let end = f.instrs.len() as u32 - 1;
    f.instrs
        .insert(end as usize, Instr::abc(Op::LISTOF, 2, 1, 0));
    let m = module(f);
    for mode in MODES {
        let (code, bodies) = load(&m, Rule::Every, mode);
        let (xs, said) = (rows_of(3), format!("{mode:?}"));
        let mut frame = vec![Value::Null; 10];
        frame[0] = xs.clone();
        let mut host = Recording::default();
        let (is, _) = enter(&code, &bodies, 0, &mut frame, 100, &mut host);
        let made = (is, frame[2].repr());
        assert_eq!(made, (Stop::At(end + 1), "[10, [3]]".into()), "{said}");
        assert!(host.run_calls.is_empty(), "{said}");
        drop(frame);
        assert_eq!(holders(&xs), 1, "{said}");
    }
}

/// `f(s) { v = s[0]; w = v; for i in 0..3 { v = w }; return [w, v] }`, called in each of two turns.
/// A character of one byte is a text that the runtime has for good, and the loop of `f` is made
/// for that. Any other one the runtime makes: it lies in the place of `v`, which the loop writes
/// over, and is lent to `w`. So it goes to the place of `w` in front of the loop, and stays there.
#[test]
fn what_a_loop_reads_stays_where_its_lender_goes() {
    let mut f = turns(&[Instr::abc(Op::MOV, 1, 7, 0)]);
    for (n, d) in [
        Instr::abc(Op::GETINDEX, 1, 0, 8),
        Instr::abc(Op::MOV, 7, 1, 0),
    ]
    .into_iter()
    .enumerate()
    {
        f.instrs.insert(1 + n, d);
    }
    let end = f.instrs.len() - 1;
    f.instrs.insert(end, Instr::abc(Op::LISTOF, 2, 0, 0));
    f.lists = vec![vec![Operand::Reg(7), Operand::Reg(1)]];
    f.kind = FuncKind::Pull;
    let f = too_long(f);
    let mut main = function(
        9,
        0,
        vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 2),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 6),
            steps(1, 1), // pc 4, where the runtime comes in
            Instr::abx(Op::LOADK, 7, 0),
            Instr::asbx(Op::LOADINT, 8, 0),
            Instr::abc(Op::CALLF, 6, 2, 0),
            Instr::abc(Op::MOV, 5, 6, 0),
            Instr::asbx(Op::FORLOOP, 1, -6),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    main.constants = vec![Constant::Str("\u{e9}a".into())];
    main.children = vec![f];
    main.callees = vec![1];
    let m = module(main);
    for mode in MODES {
        let bodies = Bodies::as_it_ships(&m, mode, &[0, 2]);
        let resumes: Vec<&[u32]> = bodies.rows.iter().map(|row| &row.resumes[..]).collect();
        assert_eq!(resumes, [&[4][..], &[0]], "{mode:?}: nobody else comes in");
        let count = |n| Value::Int(n);
        let its = vec![Value::Null, count(0), count(2), count(1), count(0)];
        let mut its = regs(its);
        let made = |text| (1, Some((1, Value::str(text))));
        let mut host = Recording {
            called_at: 7,
            quick_returns: vec![made("made just now"), made("made anew")],
            ..Recording::default()
        };
        let came = bodies.enter(4, &mut its, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::At(10), vec![0, 2]),
            "{mode:?}"
        );
        let Value::List(list) = &its[5] else {
            panic!("{mode:?}: {}", its[5].repr());
        };
        // Its two items, and nobody else. A text that was let go of has any number there.
        let held = holders(&list.borrow()[0]);
        if held != 2 {
            std::mem::forget(its);
            panic!("{mode:?}: {held} hold it");
        }
        assert_eq!(its[5].repr(), "[\"made anew\", \"made anew\"]", "{mode:?}");
    }
}

/// `for i in 0..3 { v = [i]; sum += v[0] }`: what a turn makes lies there until the next one
/// comes, since the runtime has room for that at hand then.
#[test]
fn what_a_turn_makes_waits_for_the_next_one() {
    let mut f = turns(&[
        Instr::abc(Op::LISTOF, 1, 0, 0),
        Instr::abc(Op::GETINDEX, 7, 1, 8),
        Instr::abc(Op::ADD, 2, 2, 7),
    ]);
    f.lists = vec![vec![Operand::Reg(6)]];
    let end = f.instrs.len() as u32 - 1;
    let m = module(f);
    for mode in MODES {
        let (code, bodies) = load(&m, Rule::Every, mode);
        for (n, stop, sum, lies) in [(2, HEAD, "1", Some("[1]")), (100, end, "3", None)] {
            let said = format!("{mode:?}, {n} steps");
            let old = list_of(Vec::new());
            let mut frame = vec![Value::Null; 10];
            frame[1] = old.clone();
            let mut host = Recording::default();
            let (is, _) = enter(&code, &bodies, 0, &mut frame, n, &mut host);
            assert_eq!(
                (is, frame[2].repr()),
                (Stop::At(stop), sum.into()),
                "{said}"
            );
            if let Some(lies) = lies {
                assert_eq!(frame[1].repr(), lies, "{said}");
            }
            assert_eq!(holders(&old), 1, "{said}");
        }
    }
}

/// `for i in 0..3 { sum += w[0]; v = [xs[i]]; w = v[0] }`: each turn reads what the one before it
/// left, out of a list that lies where nobody reads it.
#[test]
fn what_the_next_turn_is_lent_out_of_a_place_stays_there() {
    let mut f = turns(&[
        Instr::abc(Op::GETINDEX, 7, 9, 8),
        Instr::abc(Op::ADD, 2, 2, 7),
        Instr::abc(Op::GETINDEX, 7, 0, 6),
        Instr::abc(Op::LISTOF, 1, 0, 0),
        Instr::abc(Op::GETINDEX, 9, 1, 8),
    ]);
    // In front of the loop: `w = xs[0]`.
    f.instrs.insert(1, Instr::abc(Op::GETINDEX, 9, 0, 8));
    f.lists = vec![vec![Operand::Reg(7)]];
    let end = f.instrs.len() as u32 - 1;
    let m = module(f);
    for mode in MODES {
        let (code, bodies) = load(&m, Rule::Every, mode);
        for (n, stop, sum) in [(2, HEAD + 1, "2"), (100, end, "4")] {
            let said = format!("{mode:?}, {n} steps");
            let xs = rows_of(3);
            let mut frame = vec![Value::Null; 10];
            frame[0] = xs.clone();
            let mut host = Recording::default();
            let (is, _) = enter(&code, &bodies, 0, &mut frame, n, &mut host);
            assert_eq!(
                (is, frame[2].repr()),
                (Stop::At(stop), sum.into()),
                "{said}"
            );
            assert!(host.run_calls.is_empty(), "{said}");
            drop(frame);
            assert_eq!(holders(&xs), 1, "{said}");
        }
    }
}

/// `f() { s = "ab"; for i in 0..3 { s = s + "c"; last = s; if i < 1 {}; if 1 < i { s = "c" } };
/// return [last] }`,
/// called in each of two turns. A text that a loop makes longer is at home where two ways come
/// together, so the last turn puts the new `s` there, and the old one goes. `last` is lent that
/// on both ways, by the place of `s`. On this one it has to have a holder of its own from there
/// on, and keep it: nobody lends it then, and its place mustn't count as one that has nothing.
#[test]
fn what_a_register_is_lent_stays_where_a_way_puts_something_else_in_its_lenders_place() {
    let mut f = turns(&[
        Instr::abc(Op::ADD, 1, 1, 0),
        Instr::abc(Op::MOV, 7, 1, 0),
        // Two ways that do the same: behind them nobody knows the text of `s` by its name.
        Instr::abc(Op::LTJ, 6, 5, 1),
        Instr::asbx(Op::JMP, 0, 1),
        Instr::asbx(Op::LOADINT, 9, 0),
        Instr::abc(Op::LTJ, 5, 6, 1),
        Instr::asbx(Op::JMP, 0, 1),
        Instr::abc(Op::MOV, 1, 0, 0),
    ]);
    f.instrs.insert(0, Instr::abx(Op::LOADK, 0, 0));
    f.instrs.insert(1, Instr::abx(Op::LOADK, 1, 1));
    f.constants = ["c", "ab"].map(|text| Constant::Str(text.into())).into();
    let end = f.instrs.len() - 1;
    f.instrs.insert(end, Instr::abc(Op::LISTOF, 2, 0, 0));
    f.lists = vec![vec![Operand::Reg(7)]];
    f.kind = FuncKind::Pull;
    let mut main = function(
        9,
        0,
        vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 2),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::asbx(Op::FORPREP, 1, 6),
            steps(1, 1), // pc 4, where the runtime comes in
            Instr::asbx(Op::LOADINT, 7, 0),
            Instr::asbx(Op::LOADINT, 8, 0),
            Instr::abc(Op::CALLF, 6, 2, 0),
            Instr::abc(Op::MOV, 5, 6, 0),
            Instr::asbx(Op::FORLOOP, 1, -6),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    main.children = vec![f];
    main.callees = vec![1];
    let m = module(main);
    for mode in MODES {
        let bodies = Bodies::as_it_ships(&m, mode, &[0, 2]);
        let resumes: Vec<&[u32]> = bodies.rows.iter().map(|row| &row.resumes[..]).collect();
        assert_eq!(resumes, [&[4][..], &[0]], "{mode:?}: nobody else comes in");
        let count = |n| Value::Int(n);
        let its = vec![Value::Null, count(0), count(2), count(1), count(0)];
        let mut its = regs(its);
        // The program has its own texts for good, so the runtime makes the first one longer. It
        // is made longer where it lies from there on, being known to be one of single bytes.
        let made = || {
            let text = Value::str("abc");
            if let Value::Str(text) = &text {
                let _ = cig_native::text::Text::is_one_byte(text);
            }
            (1, Some((8, text)))
        };
        let mut host = Recording {
            called_at: 7,
            quick_returns: vec![made(), made()],
            ..Recording::default()
        };
        let came = bodies.enter(4, &mut its, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::At(10), vec![0, 0]),
            "{mode:?}"
        );
        let Value::List(list) = &its[5] else {
            panic!("{mode:?}: {}", its[5].repr());
        };
        // The list's item, and nobody else. A text that was let go of has any number there.
        let held = holders(&list.borrow()[0]);
        if held != 1 {
            std::mem::forget(its);
            panic!("{mode:?}: {held} hold it");
        }
        assert_eq!(its[5].repr(), "[\"abccc\"]", "{mode:?}");
    }
}
