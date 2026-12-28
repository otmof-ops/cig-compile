// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Whether a value nobody knows the type of is true, as `Value::truthy` has it.

use super::*;
use cig_native::value;

const MODES: [Mode; 6] = [
    Mode::Promoted,
    Mode::Audited,
    Mode::Frame,
    Mode::Checked,
    Mode::Walked,
    Mode::WalkedAudited,
];

/// `R1 = 1` where `R0` is true, and 0 where it is not, in each shape in which a
/// value is asked.
fn asks() -> Vec<(&'static str, Module)> {
    let of = |instrs: Vec<Instr>| module(function(3, 1, instrs));
    let set = |to: i16| Instr::asbx(Op::LOADINT, 1, to);
    let ret = || Instr::abc(Op::RET, 1, 0, 0);
    let jumps = |ask: Instr, stays: i16| {
        let work = vec![set(1 - stays), ask, set(stays), ret()];
        of(work)
    };
    vec![
        ("test", jumps(Instr::asbx(Op::TEST, 0, 1), 0)),
        ("testn", jumps(Instr::asbx(Op::TESTN, 0, 1), 1)),
        ("testset", jumps(Instr::abc(Op::TESTSET, 2, 0, 1), 1)),
        ("not", {
            let not = Instr::abc(Op::NOT, 2, 0, 0);
            let ask = Instr::asbx(Op::TEST, 2, 1);
            of(vec![not, set(0), ask, set(1), ret()])
        }),
    ]
}

/// `b` in a register that held an int with every bit set: a bool is one byte of
/// it, and whoever puts one there leaves the others.
fn over_an_int(b: bool) -> Value {
    let mut words = [0_u64, u64::MAX];
    let bytes = words.as_mut_ptr().cast::<u8>();
    // SAFETY: a value is sixteen bytes laid out as `cig_native::value` says, and
    // a bool's are its tag and one byte of its payload.
    unsafe {
        bytes.add(value::TAG).write(value::BOOL);
        bytes.add(value::PAYLOAD).write(u8::from(b));
        std::mem::transmute(words)
    }
}

#[test]
fn a_value_is_true_as_the_runtime_has_it() {
    let ints = [0, 1, -1, 2, 256, 1 << 32, 1 << 63, -256, i64::MAX, i64::MIN];
    let floats = [0.0, -0.0, 0.5, -3.0, 1e-300, f64::INFINITY, f64::NAN];
    let mut values = vec![Value::Null, Value::bool(true), Value::bool(false)];
    values.extend([over_an_int(true), over_an_int(false)]);
    values.extend(ints.map(Value::Int));
    values.extend(floats.map(Value::float));
    for (shape, m) in asks() {
        for mode in MODES {
            let (code, rows) = load(&m, Rule::Every, mode);
            for v in &values {
                let mut frame = vec![v.clone(), Value::Null, Value::Null];
                let mut host = Recording::default();
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                let said = format!("{shape} {mode:?}: {}", v.repr());
                assert!(matches!(stop, Stop::At(_)), "{said}: {stop:?}");
                let want = i64::from(v.truthy());
                assert_eq!(frame[1].repr(), want.to_string(), "{said}");
                assert_eq!((host.run_calls, host.again_calls), (vec![], vec![]));
            }
        }
    }
}
