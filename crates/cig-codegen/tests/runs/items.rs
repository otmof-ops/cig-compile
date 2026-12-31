// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Items of lists. What was asked of one is known until somebody may have changed it, and one that
//! every turn of a loop reads is read in front of the loop.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `a[1]; for k in 0..n { row = a[i]; work; s += row[k] }; return s`, with `a` and `n` in the first
/// two registers, `s` in `R3`, `k` in `R7`, the row in `R8` and `i` in `R10`. Behind the first
/// line `a` is known to be a list.
fn sums(i: i16, work: &[Instr]) -> Module {
    sums_by(Instr::asbx(Op::LOADINT, 10, i), work)
}

/// The same with whatever `index` leaves in `R10`.
fn sums_by(index: Instr, work: &[Instr]) -> Module {
    let far = work.len() as i16 + 5;
    let first = [
        index,
        Instr::asbx(Op::LOADINT, 3, 0),
        Instr::asbx(Op::LOADINT, 4, 0),
        Instr::abc(Op::MOV, 5, 1, 0),
        Instr::asbx(Op::LOADINT, 6, 1),
        Instr::abc(Op::GETINDEX, 8, 0, 6),
        Instr::asbx(Op::FORPREP, 4, far),
        steps(1, 1),
        Instr::abc(Op::GETINDEX, 8, 0, 10),
    ];
    let last = [
        Instr::abc(Op::GETINDEX, 9, 8, 7),
        Instr::abc(Op::ADD, 3, 3, 9),
        Instr::asbx(Op::FORLOOP, 4, -far),
        Instr::abc(Op::RET, 3, 0, 0),
    ];
    module(function(11, 3, [&first[..], work, &last].concat()))
}

/// The loop's first instruction, and the last one of the function with no work in the loop.
const HEAD: u32 = 7;
const END: u32 = 12;

/// Two rows, and `third` lies behind them still: the list had it at its end.
fn grid_and(third: &Value) -> Value {
    let row = |of: [i64; 3]| list_of(ints(&of));
    let grid = list_of(vec![row([1, 2, 3]), row([4, 5, 6]), third.clone()]);
    if let Value::List(rows) = &grid {
        rows.borrow_mut().pop();
    }
    grid
}

fn grid() -> Value {
    grid_and(&Value::Null)
}

/// The row is read before the first turn. If there is none under that index the body leaves
/// there, and the bytecode has the error where it belongs. No turn, no question.
#[test]
fn what_every_turn_reads_is_read_in_front_of_the_loop() {
    for mode in MODES {
        for (i, n, stop, sum) in [
            (0, 3, END, "6"),
            (1, 2, END, "9"),
            (1, 0, END, "0"),
            (7, 0, END, "0"),
            (7, 2, HEAD, "0"),
            (2, 3, HEAD, "0"),
        ] {
            let (code, rows) = load(&sums(i, &[]), Rule::Every, mode);
            let said = format!("{mode:?} {i} {n}");
            let third = list_of(ints(&[7, 8, 9]));
            let a = grid_and(&third);
            let mut frame = vec![Value::Null; 11];
            (frame[0], frame[1]) = (a.clone(), Value::Int(n));
            let mut host = Recording::default();
            let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(
                (is, frame[3].repr()),
                (Stop::At(stop), sum.into()),
                "{said}"
            );
            super::called::was_left_alone(&host, &said);
            drop(frame);
            assert_eq!(holders(&a), 1, "{said}");
        }
    }
}

/// An index that counts from the end is worked out in front of the loop as well, whether the program
/// says it or whoever calls. If the list has no such item the turn has an error: the body leaves for
/// that, and the runtime doesn't count it as a guess that failed.
#[test]
fn an_index_from_the_end_is_found_in_front_of_the_loop() {
    // `i` is the function's third argument, and was an int whenever somebody looked.
    let given = sums_by(Instr::abc(Op::MOV, 10, 2, 0), &[]);
    let seen = profile_of(0, vec![(HEAD + 1, operands(TagSet::LIST, TagSet::INT))]);
    for mode in MODES {
        for (i, stop, sum) in [
            (-3, HEAD, "0"),
            (-2, END, "6"),
            (-1, END, "15"),
            (0, END, "6"),
            (1, END, "15"),
            (2, HEAD, "0"),
            (i64::MIN, HEAD, "0"),
            (i64::MAX, HEAD, "0"),
        ] {
            let mut all = vec![load_from(&given, Rule::Every, mode, Some(&seen))];
            all.extend(i16::try_from(i).map(|i| load(&sums(i, &[]), Rule::Every, mode)));
            for (code, rows) in &all {
                let said = format!("{mode:?} {i}");
                let a = grid();
                let mut frame = vec![Value::Null; 11];
                (frame[0], frame[1], frame[2]) = (a.clone(), Value::Int(3), Value::Int(i));
                let mut host = Recording::default();
                let (is, ctx) = enter(code, rows, 0, &mut frame, 100, &mut host);
                let ran = (is, frame[3].repr());
                assert_eq!(ran, (Stop::At(stop), sum.into()), "{said}");
                assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{said}");
                super::called::was_left_alone(&host, &said);
                drop(frame);
                assert_eq!(holders(&a), 1, "{said}");
            }
        }
    }
}

/// `a[1] = 1` in the loop, by the register that has the list or by another one: the row is read in
/// the turn itself, and is there until that has read from it.
#[test]
fn a_row_that_the_loop_replaces_is_read_in_the_turn_itself() {
    for of in [0, 2] {
        let m = sums(1, &[Instr::abc(Op::SETINDEX, of, 10, 6)]);
        for mode in MODES {
            let (code, rows) = load(&m, Rule::Every, mode);
            let a = grid();
            let mut frame = vec![Value::Null; 11];
            (frame[0], frame[1], frame[2]) = (a.clone(), Value::Int(1), a.clone());
            let mut host = Recording::default();
            let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            // One turn, with the row's first number, and `1` lies in its place behind that.
            let said = format!("{mode:?} {of}");
            assert_eq!(
                (is, frame[3].repr()),
                (Stop::At(END + 1), "4".into()),
                "{said}"
            );
            assert_eq!(a.repr(), "[[1, 2, 3], 1]", "{said}");
        }
    }
}

/// `t = v[i]; v[i] = v[j]; v[j] = t; return [v[i], v[j]]`, where the indexes may be equal.
#[test]
fn two_indexes_may_be_one() {
    let mut f = function(
        7,
        3,
        vec![
            Instr::abc(Op::GETINDEX, 3, 0, 1),
            Instr::abc(Op::GETINDEX, 4, 0, 2),
            Instr::abc(Op::SETINDEX, 0, 1, 4),
            Instr::abc(Op::SETINDEX, 0, 2, 3),
            Instr::abc(Op::GETINDEX, 5, 0, 1),
            Instr::abc(Op::GETINDEX, 6, 0, 2),
            Instr::abc(Op::LISTOF, 3, 0, 0),
            Instr::abc(Op::RET, 3, 0, 0),
        ],
    );
    f.lists = vec![vec![Operand::Reg(5), Operand::Reg(6)]];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (i, j, want) in [
            (0, 1, "[[4, 5, 6], [1, 2, 3]]"),
            (1, 1, "[[4, 5, 6], [4, 5, 6]]"),
        ] {
            let a = grid();
            let mut frame = vec![Value::Null; 7];
            (frame[0], frame[1], frame[2]) = (a.clone(), Value::Int(i), Value::Int(j));
            let mut host = Recording::default();
            let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(
                (is, frame[3].repr()),
                (Stop::At(7), want.into()),
                "{mode:?} {i} {j}"
            );
            assert!(host.run_calls.is_empty(), "{mode:?}");
        }
    }
}
