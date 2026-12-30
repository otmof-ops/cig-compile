// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What lies where nobody reads it when a loop begins, and what its turns leave there.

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
