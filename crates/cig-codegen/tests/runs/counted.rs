// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A loop over a range, whose index and variable are one register where no turn writes either.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `for i in 0..n { work; s += i }; return s`, with `n` in `R0`, `s` in `R1`, and the index, the
/// limit, the step and the variable from `R2` on.
fn counts(work: &[Instr]) -> Module {
    let far = work.len() as i16 + 3;
    let first = [
        Instr::asbx(Op::LOADINT, 1, 0),
        Instr::asbx(Op::LOADINT, 2, 0),
        Instr::abc(Op::MOV, 3, 0, 0),
        Instr::asbx(Op::LOADINT, 4, 1),
        Instr::asbx(Op::FORPREP, 2, far),
        steps(1, 1),
    ];
    let last = [
        Instr::abc(Op::ADD, 1, 1, 5),
        Instr::asbx(Op::FORLOOP, 2, -far),
        Instr::abc(Op::RET, 1, 0, 0),
    ];
    let mut f = function(6, 1, [&first[..], work, &last].concat());
    f.constants = vec![Constant::Int(10), Constant::Int(i64::MAX)];
    module(f)
}

/// Where the loop begins, and where a turn ends that has no work.
const HEAD: u32 = 5;
const LAST: u32 = 7;

/// `n` turns, or fewer steps than that.
fn run(m: &Module, mode: Mode, n: i64, steps: i64) -> (Stop, String) {
    let (code, rows) = load(m, Rule::Every, mode);
    let mut frame = vec![Value::Null; 6];
    frame[0] = Value::Int(n);
    let mut host = Recording::default();
    let (stop, _) = enter(&code, &rows, 0, &mut frame, steps, &mut host);
    super::called::was_left_alone(&host, &format!("{mode:?} {n} {steps}"));
    (stop, frame[1].repr())
}

#[test]
fn a_loop_counts_to_its_limit() {
    for mode in MODES {
        for (n, steps, stop, sum) in [
            (4, 100, LAST + 1, "6"),
            (1, 100, LAST + 1, "0"),
            (0, 100, LAST + 1, "0"),
            (4, 3, HEAD, "3"),
        ] {
            let came = run(&counts(&[]), mode, n, steps);
            assert_eq!(came, (Stop::At(stop), sum.into()), "{mode:?} {n} {steps}");
        }
    }
}

/// `i += 10` in the loop: the variable is the turn's, and the next one has the index again.
#[test]
fn a_turn_that_writes_the_variable_moves_no_index() {
    let m = counts(&[Instr::abc(Op::ADDK, 5, 5, 0)]);
    for mode in MODES {
        let came = run(&m, mode, 3, 100);
        assert_eq!(came, (Stop::At(LAST + 2), "33".into()), "{mode:?}");
    }
}

/// No script writes the index. Where a turn does all the same, it may be the last int there is,
/// and then the interpreter ends the loop.
#[test]
fn an_index_that_a_turn_writes_is_asked_whether_there_is_another_int() {
    let m = counts(&[Instr::abx(Op::LOADK, 2, 1)]);
    for mode in MODES {
        let came = run(&m, mode, 3, 100);
        assert_eq!(came, (Stop::At(LAST + 1), "0".into()), "{mode:?}");
    }
}
