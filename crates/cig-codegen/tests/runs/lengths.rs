// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! `len(x)` and `x.len()`, which machine code reads where a list and a text have
//! it, and asks the runtime for otherwise.

use super::*;
use cig_native::text::Text;

const MODES: [Mode; 6] = [
    Mode::Promoted,
    Mode::Audited,
    Mode::Frame,
    Mode::Checked,
    Mode::Walked,
    Mode::WalkedAudited,
];

/// `R1 = ` the length of `R0`, in each way the lowering writes that, and the pc
/// of the instruction that asks.
fn ways() -> Vec<(&'static str, Module, u32)> {
    let of = |instrs: Vec<Instr>| {
        let mut f = function(4, 1, instrs);
        f.constants = vec![Constant::Str("len".into())];
        f.lists = vec![vec![Operand::Reg(0)]];
        module(f)
    };
    let copy = |to: u8| Instr::abc(Op::MOV, to, 0, 0);
    let ret = || Instr::abc(Op::RET, 1, 0, 0);
    let len = builtin("len");
    vec![
        (
            "callb",
            of(vec![copy(2), Instr::abc(Op::CALLB, 1, len, 1), ret()]),
            1,
        ),
        (
            "callm",
            of(vec![copy(1), Instr::abc(Op::CALLM, 1, 0, 0), ret()]),
            1,
        ),
        (
            "callb.l",
            of(vec![Instr::abc(Op::CALLB_L, 1, len, 0), ret()]),
            0,
        ),
        (
            "callm.l",
            of(vec![Instr::abc(Op::CALLM_L, 1, 0, 0), ret()]),
            0,
        ),
    ]
}

/// A text whose block says whether it is one byte a character, where `asked`.
fn text_of(text: &str, asked: bool) -> Value {
    let made = Text::new(text);
    if asked {
        let _ = Text::is_one_byte(&made);
    }
    Value::Str(made)
}

/// What `m` leaves in `R1` when its `R0` is `v`, and how often the runtime was
/// asked, which gives 77.
fn length(m: &Module, mode: Mode, v: &Value) -> (String, Vec<u32>) {
    let (code, rows) = load(m, Rule::Every, mode);
    let held = list_of(vec![]);
    let mut frame = vec![v.clone(), held.clone(), Value::Null, Value::Null];
    let mut host = Recording {
        quick_returns: vec![(1, Some((1, Value::Int(77))))],
        reads_nothing: true,
        ..Recording::default()
    };
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    assert!(matches!(stop, Stop::At(_)), "{stop:?}");
    assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
    // What the result's register had is let go of.
    assert_eq!(holders(&held), 1, "this test alone");
    (frame[1].repr(), host.quick_calls)
}

#[test]
fn a_list_and_a_text_have_their_length_beside_them() {
    let long = "x".repeat(300);
    let values = [
        (list_of(vec![]), 0),
        (list_of(ints(&[7])), 1),
        (list_of(vec![Value::Null; 1000]), 1000),
        (text_of("", true), 0),
        (text_of("a", true), 1),
        (text_of("say \"it\"\n", true), 9),
        (text_of(&long, true), 300),
    ];
    for (way, m, _) in ways() {
        for mode in MODES {
            for (v, want) in &values {
                let (found, asked) = length(&m, mode, v);
                assert_eq!(found, want.to_string(), "{way} {mode:?} of {}", v.repr());
                assert!(asked.is_empty(), "{way} {mode:?} of {}", v.repr());
            }
        }
    }
}

/// A text of more than one byte a character, one nobody has looked at yet, a map,
/// which may have a function under the name, and what has no length.
#[test]
fn any_other_length_is_the_runtimes() {
    let values = [
        text_of("é", true),
        text_of("naïve text", true),
        text_of("a", false),
        record(&[]),
        record(&[("len", Value::Int(3))]),
        Value::Int(3),
        Value::float(1.5),
        Value::bool(true),
        Value::Null,
    ];
    for (way, m, pc) in ways() {
        for mode in MODES {
            for v in &values {
                let (found, asked) = length(&m, mode, v);
                assert_eq!(
                    (found.as_str(), asked),
                    ("77", vec![pc]),
                    "{way} {mode:?} of {}",
                    v.repr()
                );
            }
        }
    }
}

/// A list that somebody is in the middle of changing has no length to read: the
/// runtime says so.
#[test]
fn the_length_of_a_list_that_is_being_changed_is_the_runtimes() {
    let v = list_of(ints(&[1, 2]));
    let Value::List(list) = &v else {
        unreachable!("a list");
    };
    let writing = list.borrow_mut();
    for (way, m, pc) in ways() {
        for mode in ONE_BY_ONE {
            let (found, asked) = length(&m, mode, &v);
            assert_eq!((found.as_str(), asked), ("77", vec![pc]), "{way} {mode:?}");
        }
    }
    drop(writing);
    // Whoever only reads it is in nobody's way.
    let reading = list.borrow();
    for (way, m, _) in ways() {
        let (found, asked) = length(&m, Mode::Promoted, &v);
        assert!(found == "2" || asked.len() == 1, "{way}: {found}");
    }
    drop(reading);
}

/// The length of what a register holds as a number is the runtime's error.
#[test]
fn a_number_has_no_length_to_read() {
    let mut f = function(
        4,
        0,
        vec![
            Instr::asbx(Op::LOADINT, 0, 5),
            Instr::abc(Op::CALLB_L, 1, builtin("len"), 0),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.lists = vec![vec![Operand::Reg(0)]];
    let m = module(f);
    for mode in ONE_BY_ONE {
        let (code, rows) = load(&m, Rule::Every, mode);
        let mut frame = vec![Value::Null; 4];
        let mut host = Recording {
            quick_returns: vec![(2, None)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(host.quick_calls, [1], "{mode:?}");
        assert_eq!(
            frame[0].repr(),
            "5",
            "{mode:?}: the runtime finds it in the frame"
        );
        assert!(!matches!(stop, Stop::At(2)), "{mode:?}: {stop:?}");
    }
}

/// `total = 0; for i in 0..4 { total = total + len(xs) }; return total`: the
/// length goes straight to what holds the sum.
#[test]
fn a_length_in_a_loop_leaves_the_registers_alone() {
    let mut f = function(
        7,
        1,
        vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 4),
            Instr::asbx(Op::LOADINT, 4, 1),
            Instr::asbx(Op::FORPREP, 2, 4),
            steps(1, 1),
            Instr::abc(Op::CALLB_L, 6, builtin("len"), 0),
            Instr::abc(Op::ADD, 1, 1, 6),
            Instr::asbx(Op::FORLOOP, 2, -4),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.lists = vec![vec![Operand::Reg(0)]];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let mut frame = vec![Value::Null; 7];
        frame[0] = list_of(ints(&[1, 2, 3]));
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(9), "{mode:?}");
        assert_eq!(frame[1].repr(), "12", "{mode:?}");
        assert!(host.quick_calls.is_empty(), "{mode:?}");
    }
}
