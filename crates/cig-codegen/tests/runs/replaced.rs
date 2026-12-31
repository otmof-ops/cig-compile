// SPDX-FileCopyrightText: 2027 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! When a register gets another value in a loop, and what it had goes. If each turn writes it, that
//! waits for the next one, so there's room for that at hand. If only some do, it goes at once:
//! nobody knows when the next one comes.

use super::*;
use cigscript::stdlib::builtin_index;

/// `for i in 0..n { TURN; str(i) }; return kept`, with `kept` in `R0`, `n` in `R1` and `i` in `R5`.
fn loops(turn: &[Instr]) -> Module {
    let index = builtin_index("str").expect("a builtin") as u8;
    let len = turn.len() as i16;
    let head = [
        Instr::asbx(Op::LOADINT, 2, 0),
        Instr::abc(Op::MOV, 3, 1, 0),
        Instr::asbx(Op::LOADINT, 4, 1),
        Instr::asbx(Op::FORPREP, 2, len + 2),
    ];
    let tail = [
        Instr::abc(Op::CALLB_L, 7, index, 1),
        Instr::asbx(Op::FORLOOP, 2, -(len + 2)),
        Instr::abc(Op::RET, 0, 0, 0),
    ];
    let mut f = function(9, 2, [&head[..], turn, &tail].concat());
    f.constants = vec![Constant::Int(2)];
    f.lists = vec![vec![Operand::Reg(5)], vec![Operand::Reg(5)]];
    module(f)
}

/// How many have the list that `kept` is at first, at the end of each of five turns: the host that
/// counts them, and whoever else.
fn holders_by_turn(m: &Module, mode: Mode) -> Vec<usize> {
    let first = list_of(ints(&[7]));
    let (code, rows) = load(m, Rule::Every, mode);
    let mut frame = vec![Value::Null; 9];
    (frame[0], frame[1]) = (first.clone(), Value::Int(5));
    let mut host = Recording {
        builtin_returns: (0..5).map(|_| Came::Back(Value::str("i"))).collect(),
        watched: Some(first),
        ..Recording::default()
    };
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    let end = every_function(m).next().expect("a function").instrs.len() as u32 - 1;
    assert_eq!(stop, Stop::At(end), "{mode:?}");
    host.held_at_builtin
}

#[test]
fn what_a_register_had_goes_where_only_some_turns_write_it() {
    let writes = [
        Instr::abc(Op::LISTOF, 6, 0, 0),
        Instr::abc(Op::MOV, 0, 6, 0),
    ];
    // `if i == 2 { kept = [i] }`
    let now_and_then = [
        Instr::abc(Op::EQK, 8, 5, 0),
        Instr::asbx(Op::TESTN, 8, 2),
        writes[0],
        writes[1],
    ];
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        let seldom = holders_by_turn(&loops(&now_and_then), mode);
        assert_eq!(seldom, [2, 2, 1, 1, 1], "{mode:?}");
        // `kept = [i]`
        let always = holders_by_turn(&loops(&writes), mode);
        assert_eq!(always[1..], [1, 1, 1, 1], "{mode:?}: {always:?}");
    }
}
