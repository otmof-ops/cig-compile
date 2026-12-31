// SPDX-FileCopyrightText: 2027 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What a build that audits itself has to find. Nothing else shows that it still looks: with
//! nothing wrong, an audit that asks for nothing and one that asks for all of it are the same.

use super::*;

/// `r2 = r0 + "b"; if r1 { r3 = r1 }; snuff r2` in a function of so many registers. Of two texts the
/// runtime makes the sum, and behind the `if` is a block, where an audit asks.
fn sums(regs: u32) -> Module {
    let code = vec![
        Instr::abc(Op::ADDK, 2, 0, 0),
        Instr::asbx(Op::TESTN, 1, 1),
        Instr::abc(Op::MOV, 3, 1, 0),
        Instr::abc(Op::RET, 2, 0, 0),
    ];
    let mut f = function(regs, 2, code);
    f.constants = vec![Constant::Str("b".to_string())];
    module(f)
}

/// Where the function stops if the runtime leaves a text in register `r` as well.
fn stops_with(m: &Module, mode: Mode, regs: usize, r: Option<usize>) -> Stop {
    let (code, rows) = load(m, Rule::Every, mode);
    let mut frame = vec![Value::Null; regs];
    (frame[0], frame[1]) = (Value::str("a"), Value::bool(false));
    let left = r.map(|r| (r as u32, Value::str("nobody knows of it")));
    let writes = [(2, Value::str("ab"))].into_iter().chain(left);
    let mut host = Recording {
        run_returns: vec![Stop::At(1)],
        run_writes: vec![writes.collect()],
        ..Recording::default()
    };
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    assert_eq!(host.run_calls, [(0, 1)], "the runtime makes the sum");
    stop
}

/// The runtime leaves something that owns memory in a place where nothing is, as far as the body
/// can say. In a function of few registers each is asked by itself, and in one of many the auditor
/// looks through 64 with one call.
#[test]
fn an_audit_finds_what_lies_where_nothing_should() {
    for regs in [4, 6, 7, 40, 66, 67, 68, 90, 131, 200] {
        let m = sums(regs as u32);
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let said = format!("{mode:?}, {regs} registers");
            assert_eq!(stops_with(&m, mode, regs, None), Stop::At(3), "{said}");
        }
        for r in 3..regs {
            let stop = stops_with(&m, Mode::WalkedAudited, regs, Some(r));
            assert!(matches!(stop, Stop::Defect(_)), "R{r} of {regs}: {stop:?}");
        }
    }
}
