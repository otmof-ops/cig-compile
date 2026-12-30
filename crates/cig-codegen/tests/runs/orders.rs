// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which of two values is less. Machine code knows it of two numbers. Of two texts the
//! runtime says it, with no frame to look at and nothing that has to be put there. What has
//! no order is an error, which the bytecode raises.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// What a comparison of `x` and `y` did: its answer, or the pc the body left at.
fn told(op: Op, m: &Module, mode: Mode, x: &Value, y: &Value) -> Result<bool, Stop> {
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
        (Stop::At(0), _) => {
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
