// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What is known where ways come together: an item that each of them has looked at by an index of
//! its own, or in a list of its own. And sums, which are known until then.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `R0[R1]` and then `other`, behind them `work` unless `R6` is false, and `R0[R1]` again.
fn looks_again(other: Instr, work: &[Instr]) -> Module {
    let first = [
        Instr::abc(Op::GETINDEX, 3, 0, 1),
        other,
        Instr::asbx(Op::TESTN, 6, work.len() as i16),
    ];
    let last = [
        Instr::abc(Op::GETINDEX, 5, 0, 1),
        Instr::abc(Op::RET, 5, 0, 0),
    ];
    module(function(8, 8, [&first[..], work, &last].concat()))
}

/// What the function gives of a list, two indexes, whether it works, and another list.
fn gives(
    m: &Module,
    mode: Mode,
    xs: &Value,
    (i, j): (i64, i64),
    works: bool,
    ys: &Value,
) -> String {
    let (code, rows) = load(m, Rule::Every, mode);
    let mut frame = vec![Value::Null; 8];
    (frame[0], frame[1], frame[2]) = (xs.clone(), Value::Int(i), Value::Int(j));
    (frame[6], frame[7]) = (Value::bool(works), ys.clone());
    let mut host = Recording::default();
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    let said = format!("{mode:?} {} {i} {j} {works}", xs.repr());
    let end = m.main.instrs.len() as u32 - 1;
    assert_eq!(stop, Stop::At(end), "{said}");
    super::called::was_left_alone(&host, &said);
    frame[5].repr()
}

fn things() -> Vec<Value> {
    let half = Value::float(0.5);
    let row = list_of(ints(&[1, 2]));
    vec![
        Value::Int(3),
        half,
        Value::Null,
        row,
        Value::Int(-3),
        Value::Str("text".into()),
    ]
}

/// `if works { i = j }`: each way has looked at the item that is read behind both.
#[test]
fn an_item_is_known_by_the_index_that_each_way_brings() {
    let other = Instr::abc(Op::GETINDEX, 4, 0, 2);
    let m = looks_again(other, &[Instr::abc(Op::MOV, 1, 2, 0)]);
    for mode in MODES {
        let xs = list_of(things());
        let count = things().len() as i64;
        for (i, j) in (0..count).flat_map(|i| (0..count).map(move |j| (i, j))) {
            for works in [false, true] {
                let want = &things()[if works { j } else { i } as usize];
                let got = gives(&m, mode, &xs, (i, j), works, &Value::Null);
                assert_eq!(got, want.repr(), "{mode:?} {i} {j} {works}");
            }
        }
        assert_eq!(holders(&xs), 1, "{mode:?}");
    }
}

/// `if works { xs = ys }`, and `if works { xs[j] = xs[i]; i = j }`.
#[test]
fn an_item_is_known_in_the_list_that_each_way_brings() {
    let of_the_other = Instr::abc(Op::GETINDEX, 4, 7, 1);
    let takes = looks_again(of_the_other, &[Instr::abc(Op::MOV, 0, 7, 0)]);
    let moves = [
        Instr::abc(Op::SETINDEX, 0, 2, 3),
        Instr::abc(Op::MOV, 1, 2, 0),
    ];
    let writes = looks_again(Instr::abc(Op::GETINDEX, 4, 0, 2), &moves);
    for mode in MODES {
        let ys = list_of(ints(&[7, 8, 9, 10, 11, 12]));
        for i in 0..6 {
            let xs = list_of(things());
            let own = things()[i as usize].repr();
            let of_ys = (7 + i).to_string();
            assert_eq!(gives(&takes, mode, &xs, (i, 0), false, &ys), own);
            assert_eq!(gives(&takes, mode, &xs, (i, 0), true, &ys), of_ys);
            assert_eq!(gives(&writes, mode, &xs, (i, 1), true, &ys), own);
            assert_eq!(gives(&writes, mode, &xs, (i, 1), false, &ys), own);
        }
        assert_eq!(holders(&ys), 1, "{mode:?}");
    }
}

/// `xs[i] + 1; xs[j][0]; if works { i = j }; return xs[i]`: one way knows a number, the other one a
/// list. Behind them it may be either, and no way out is taken for that.
#[test]
fn two_ways_may_bring_items_of_two_kinds() {
    let mut f = function(
        8,
        8,
        vec![
            Instr::asbx(Op::LOADINT, 5, 0),
            Instr::abc(Op::GETINDEX, 3, 0, 1),
            Instr::abc(Op::GETINDEX, 4, 0, 2),
            Instr::abc(Op::ADDK, 7, 3, 0),
            Instr::abc(Op::GETINDEX, 4, 4, 5),
            Instr::asbx(Op::TESTN, 6, 1),
            Instr::abc(Op::MOV, 1, 2, 0),
            Instr::abc(Op::GETINDEX, 5, 0, 1),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    f.constants = vec![Constant::Int(1)];
    let m = module(f);
    for mode in MODES {
        let xs = list_of(vec![Value::Int(3), list_of(ints(&[7]))]);
        assert_eq!(gives(&m, mode, &xs, (0, 1), false, &Value::Null), "3");
        assert_eq!(gives(&m, mode, &xs, (0, 1), true, &Value::Null), "[7]");
    }
}

/// `if looks { if xs[j] < xs[i] { i = j } }; xs[i]`: a way that hasn't looked does so at its end. Its
/// index may count from the end. If there's no such item the bytecode has the error.
#[test]
fn a_way_that_has_not_looked_does() {
    let m = module(function(
        8,
        8,
        vec![
            Instr::asbx(Op::TESTN, 6, 5),
            Instr::abc(Op::GETINDEX, 3, 0, 2),
            Instr::abc(Op::GETINDEX, 4, 0, 1),
            Instr::abc(Op::LTJ, 3, 4, 1),
            Instr::asbx(Op::JMP, 0, 1),
            Instr::abc(Op::MOV, 1, 2, 0),
            Instr::abc(Op::GETINDEX, 5, 0, 1),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    ));
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (i, looks, stop, want) in [
            (0, true, 7, "0.5"),
            (1, true, 7, "0.5"),
            (4, true, 7, "-3"),
            (0, false, 7, "3"),
            (3, false, 7, "[1, 2]"),
            (-1, false, 7, "\"text\""),
            (6, false, 6, "null"),
        ] {
            let mut frame = vec![Value::Null; 8];
            (frame[0], frame[1]) = (list_of(things()), Value::Int(i));
            (frame[2], frame[6]) = (Value::Int(1), Value::bool(looks));
            let mut host = Recording::default();
            let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let said = format!("{mode:?} {i} {looks}");
            assert_eq!(
                (is, frame[5].repr()),
                (Stop::At(stop), want.into()),
                "{said}"
            );
            super::called::was_left_alone(&host, &said);
        }
    }
}

/// Each of these is another sum, and all of them are others once a way has written one of the
/// numbers.
#[test]
fn a_sum_is_the_same_as_none_but_itself() {
    let mut f = function(
        12,
        3,
        vec![
            Instr::abc(Op::ADD, 3, 0, 1),
            Instr::abc(Op::SUB, 4, 0, 1),
            Instr::abc(Op::MUL, 5, 0, 1),
            Instr::asbx(Op::TESTN, 2, 2),
            Instr::abc(Op::ADDK, 11, 0, 0),
            Instr::abc(Op::ADD, 0, 0, 1),
            Instr::abc(Op::ADD, 6, 0, 1),
            Instr::abc(Op::ADD, 7, 1, 0),
            Instr::abc(Op::ADDK, 8, 0, 0),
            Instr::abc(Op::ADDK, 9, 0, 1),
            Instr::abc(Op::SUBK, 10, 0, 0),
            Instr::abc(Op::LISTOF, 3, 0, 0),
            Instr::abc(Op::RET, 3, 0, 0),
        ],
    );
    f.constants = vec![Constant::Int(1), Constant::Int(2)];
    f.lists = vec![(3..11).map(Operand::Reg).collect()];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (a, b, again, stop, want) in [
            (7, 3, false, 12, "[10, 4, 21, 10, 10, 8, 9, 6]"),
            (7, 3, true, 12, "[10, 4, 21, 13, 13, 11, 12, 9]"),
            (i64::MAX, 0, true, 4, "9223372036854775807"),
            (i64::MAX, 0, false, 8, "9223372036854775807"),
            (i64::MAX - 1, 1, true, 6, "9223372036854775807"),
            (i64::MAX, 1, true, 0, "null"),
        ] {
            let mut frame = vec![Value::Null; 12];
            (frame[0], frame[1], frame[2]) = (Value::Int(a), Value::Int(b), Value::bool(again));
            let mut host = Recording::default();
            let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let said = format!("{mode:?} {a} {b} {again}");
            assert_eq!(
                (is, frame[3].repr()),
                (Stop::At(stop), want.into()),
                "{said}"
            );
        }
    }
}

/// `if works { a + 1 }; return a + 1`: the way on which nobody asked does.
#[test]
fn a_sum_that_one_way_asked_is_asked_behind_both() {
    let mut f = function(
        6,
        3,
        vec![
            Instr::abc(Op::ADD, 3, 0, 1),
            Instr::asbx(Op::TESTN, 2, 1),
            Instr::abc(Op::ADDK, 4, 0, 0),
            Instr::abc(Op::ADDK, 5, 0, 0),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    f.constants = vec![Constant::Int(1)];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (a, works, stop, want) in [
            (7, true, 4, "8"),
            (7, false, 4, "8"),
            (i64::MAX, true, 2, "null"),
            (i64::MAX, false, 3, "null"),
        ] {
            let mut frame = vec![Value::Null; 6];
            (frame[0], frame[1], frame[2]) = (Value::Int(a), Value::Int(-1), Value::bool(works));
            let mut host = Recording::default();
            let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let said = format!("{mode:?} {a} {works}");
            assert_eq!(
                (is, frame[5].repr()),
                (Stop::At(stop), want.into()),
                "{said}"
            );
        }
    }
}
