// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Numbers of which nobody knows whether they are ints or floats, and the loops that take them for
//! floats.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `s = 0; for k in 0..n { s = s + (k * m + a) / 2 }; return s`. A half is an int or a float.
fn halves((m, a): (i64, i64), n: i16) -> Module {
    let mut f = function(
        8,
        0,
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::asbx(Op::LOADINT, 4, n),
            Instr::asbx(Op::LOADINT, 5, 1),
            Instr::asbx(Op::FORPREP, 3, 6),
            steps(1, 1),
            Instr::abc(Op::MULK, 7, 6, 0),
            Instr::abc(Op::ADDK, 7, 7, 1),
            Instr::abc(Op::DIVK, 7, 7, 2),
            Instr::abc(Op::ADD, 2, 2, 7),
            Instr::asbx(Op::FORLOOP, 3, -6),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    f.constants = [m, a, 2].map(Constant::Int).to_vec();
    module(f)
}

/// The loop's first instruction, and the last one of the function.
const HEAD: u32 = 5;
const END: u32 = 11;

/// Each kind of sum comes out as what it is: of floats, of ints, and of both in turn. Whoever
/// loses the bet goes on in machine code to the end of the loop, and takes his steps there.
#[test]
fn a_number_of_either_kind_is_taken_for_a_float_until_two_ints_meet() {
    let (floats, ints, both) = ((2, 1), (2, 0), (1, 0));
    for mode in MODES {
        for (of, turns, n, stop, sum) in [
            (floats, 3, 100, END, "4.5"),
            (ints, 3, 100, END, "3"),
            (both, 4, 100, END, "3.0"),
            (floats, 3, 2, HEAD, "2.0"),
            (ints, 3, 2, HEAD, "1"),
            (both, 4, 3, HEAD, "1.5"),
            (ints, 0, 100, END, "0"),
        ] {
            let said = format!("{mode:?} {of:?}, {turns} turns, {n} steps");
            let (code, rows) = load(&halves(of, turns), Rule::Every, mode);
            let mut frame = vec![Value::Null; 8];
            let mut host = Recording::default();
            let (is, _) = enter(&code, &rows, 0, &mut frame, n, &mut host);
            assert_eq!(
                (is, frame[2].repr()),
                (Stop::At(stop), sum.into()),
                "{said}"
            );
            super::called::was_left_alone(&host, &said);
        }
    }
}
