// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which of two values is less. Machine code knows it of two numbers, and of a text and one
//! of a single byte that stands in the program. Of any other two texts the runtime says it,
//! with no frame to look at and nothing that has to be put there. What has no order is an
//! error, which the bytecode raises.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// What a comparison of `x` and `y` did: its answer, or the pc the body left at.
fn told(op: Op, m: &Module, mode: Mode, x: &Value, y: &Value) -> Result<bool, Stop> {
    told_at(0, op, m, mode, x, y)
}

/// The same of a comparison at `pc`.
fn told_at(pc: u32, op: Op, m: &Module, mode: Mode, x: &Value, y: &Value) -> Result<bool, Stop> {
    let (code, rows) = load(m, Rule::Every, mode);
    let mut frame = vec![x.clone(), y.clone(), Value::Null];
    let mut host = Recording::default();
    COMPARED.set(0);
    let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    // Nobody stood in a frame, and nothing was run.
    let ran = [
        host.quick_calls.len(),
        host.again_calls.len(),
        host.run_calls.len(),
    ];
    assert_eq!((ran, host.stood.len()), ([0; 3], 0), "{op:?} {mode:?}");
    match (stop, &frame[2]) {
        (Stop::At(at), _) if at == pc => {
            // An error is no guess that failed: the way in stays open.
            assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{op:?} {mode:?}");
            Err(stop)
        }
        (_, Value::Bool(is)) => Ok(is.get()),
        (_, Value::Int(jumped)) => Ok(*jumped == 1),
        (_, other) => panic!("{op:?} {mode:?}: {}", other.repr()),
    }
}

/// The four instructions, and whether each has two equal ones in order too.
fn each() -> [(Op, Module, bool); 4] {
    [
        (Op::LT, two_args(Op::LT), false),
        (Op::LE, two_args(Op::LE), true),
        (Op::LTJ, jump_on(Op::LTJ), false),
        (Op::LEJ, jump_on(Op::LEJ), true),
    ]
}

#[test]
fn two_texts_are_in_the_order_that_the_runtime_has_them_in() {
    let long = "a name that is long enough";
    let mut all: Vec<String> = [0, 1, 7, 8, 9, 15, 16, 17].map(|n| long[..n].into()).into();
    all.extend(["a name", "b", "a namf that", "Zoë", "zoo", "é"].map(String::from));
    for (op, m, or_equal) in &each() {
        for mode in MODES {
            for x in &all {
                for y in &all {
                    let want = if *or_equal { x <= y } else { x < y };
                    let got = told(*op, m, mode, &Value::str(x), &Value::str(y));
                    assert_eq!(got, Ok(want), "{op:?} {mode:?}: {x:?} {y:?}");
                    assert_eq!(COMPARED.get(), 1, "{op:?} {mode:?}: it was asked once");
                }
            }
        }
    }
}

/// `fn(a, b) { return a op b }`, where the program has `text` for one of the two: as the
/// instruction's constant, or loaded in front of it, as `b` or as `a`.
fn beside(op: Op, text: &str, is_first: bool) -> Module {
    let by_name = matches!(op, Op::LTK | Op::LEK | Op::ADDK);
    let jumps = matches!(op, Op::LTJ | Op::LEJ);
    let (x, y) = if is_first { (3, 1) } else { (0, 3) };
    let code = match (by_name, jumps) {
        (true, _) => vec![Instr::abc(op, 2, 0, 0), Instr::abc(Op::RET, 2, 0, 0)],
        (_, false) => vec![
            Instr::abx(Op::LOADK, 3, 0),
            Instr::abc(op, 2, x, y),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
        (_, true) => vec![
            Instr::abx(Op::LOADK, 3, 0),
            Instr::abc(op, x, y, 2),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::abc(Op::RET, 2, 0, 0),
            Instr::asbx(Op::LOADINT, 2, 1),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    };
    let mut f = function(4, 2, code);
    f.constants = vec![Constant::Str(text.into())];
    module(f)
}

#[test]
fn beside_a_text_of_a_single_byte_nobody_is_asked() {
    let all = [
        "", "a", "b", "c", "bb", "ba", "aa", "a name", "c name", "\0", "\u{7f}", "é",
    ];
    for op in [Op::LTK, Op::LEK, Op::LT, Op::LE, Op::LTJ, Op::LEJ] {
        let or_equal = matches!(op, Op::LE | Op::LEJ | Op::LEK);
        // Behind the load of the text, where there is one.
        let at = u32::from(!matches!(op, Op::LTK | Op::LEK));
        for known in ["b", "", "bb", "é", "\0"] {
            let asked = usize::from(known.len() != 1);
            for is_first in [false, true] {
                if is_first && at == 0 {
                    continue;
                }
                let m = beside(op, known, is_first);
                for mode in MODES {
                    for other in all {
                        let (x, y) = if is_first {
                            (known, other)
                        } else {
                            (other, known)
                        };
                        let want = if or_equal { x <= y } else { x < y };
                        let said = format!("{op:?} {mode:?}: {x:?} {y:?}");
                        let given = Value::str(other);
                        assert_eq!(
                            told_at(at, op, &m, mode, &given, &given),
                            Ok(want),
                            "{said}"
                        );
                        assert_eq!(COMPARED.get(), asked, "{said}");
                    }
                    // Beside a text nothing else has an order.
                    let others = of_each_kind().into_iter();
                    for other in others.filter(|other| !matches!(other, Value::Str(_))) {
                        let got = told_at(at, op, &m, mode, &other, &other);
                        assert_eq!(got, Err(Stop::At(at)), "{op:?} {mode:?}: {}", other.repr());
                    }
                }
            }
        }
    }
}

/// One instruction at a time there is no form for an order beside a text of the program, nor for
/// a sum. The interpreter runs either, and that is no guess that failed.
#[test]
fn one_by_one_the_interpreter_runs_what_stands_beside_a_text() {
    for op in [Op::LTK, Op::LEK, Op::ADDK] {
        let m = beside(op, "b", false);
        let gives = match op {
            Op::ADDK => Value::str("ab"),
            _ => Value::bool(true),
        };
        for mode in ONE_BY_ONE {
            let (code, rows) = load(&m, Rule::Every, mode);
            let mut frame = vec![Value::Null; 4];
            frame[0] = Value::str("a");
            let mut host = Recording {
                run_returns: vec![Stop::At(1)],
                run_writes: vec![vec![(2, gives.clone())]],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let made = (stop, frame[2].repr());
            assert_eq!(made, (Stop::At(1), gives.repr()), "{op:?} {mode:?}");
            assert_eq!(host.run_calls, [(0, 1)], "{op:?} {mode:?}");
            assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{op:?} {mode:?}");
        }
    }
}

#[test]
fn what_has_no_order_leaves_the_body_as_an_error_does() {
    let nan = Value::float(f64::NAN);
    for (op, m, _) in &each() {
        for mode in MODES {
            let mut all = of_each_kind();
            all.push(nan.clone());
            for x in &all {
                for y in &all {
                    let number = |v: &Value| v.as_f64().is_some_and(|x| !x.is_nan());
                    let text = |v: &Value| matches!(v, Value::Str(_));
                    let has = number(x) && number(y) || text(x) && text(y);
                    let got = told(*op, m, mode, x, y);
                    let said = format!("{op:?} {mode:?}: {} {}", x.repr(), y.repr());
                    assert_eq!(got.is_ok(), has, "{said}: {got:?}");
                    // Of two numbers nobody is asked, and of a NaN neither.
                    let numbers = x.as_f64().is_some() && y.as_f64().is_some();
                    assert_eq!(COMPARED.get(), usize::from(!numbers), "{said}");
                }
            }
        }
    }
}
