// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Texts in machine code (decision 0027): every answer it gives by itself is the
//! one the runtime gives, and it asks for nothing on the way.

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

/// A text of `len` bytes of its own, one a character.
fn of(len: usize) -> String {
    (0..len)
        .map(|i| char::from(b'a' + (i % 26) as u8))
        .collect()
}

/// `text` with the byte at `at` another one.
fn but(text: &str, at: usize) -> String {
    let mut bytes = text.as_bytes().to_vec();
    bytes[at] = b'#';
    String::from_utf8(bytes).expect("one byte a character")
}

/// A value of `text` whose block says whether it is one byte a character, where
/// `known` asks it to find out.
fn value_of(text: &str, known: bool) -> Value {
    let made = Text::new(text);
    if known {
        let _ = Text::is_one_byte(&made);
    }
    Value::Str(made)
}

/// A module of one comparison, loaded.
struct Compares {
    op: Op,
    mode: Mode,
    code: cig_native::Code,
    rows: Vec<cig_native::Body>,
}

impl Compares {
    fn of(op: Op, m: &Module, mode: Mode) -> Compares {
        let (code, rows) = load(m, Rule::Every, mode);
        Compares {
            op,
            mode,
            code,
            rows,
        }
    }

    /// Whether it has `x` and `y` for equal: `eq` leaves it in a register, and
    /// `eqj` and `nej` go one way or the other. Nothing is asked for.
    fn has(&self, x: &Value, y: &Value, shape: &str) -> bool {
        let (op, mode) = (self.op, self.mode);
        let said = || format!("{op:?} {mode:?}, {shape}: {} and {}", x.repr(), y.repr());
        let mut frame = vec![x.clone(), y.clone(), Value::Null, Value::Null];
        let mut host = Recording::default();
        enter(&self.code, &self.rows, 0, &mut frame, 100, &mut host);
        assert!(host.quick_calls.is_empty(), "{}", said());
        assert!(host.again_calls.is_empty(), "{}", said());
        assert!(host.run_calls.is_empty(), "{}", said());
        match (op, &frame[2]) {
            (Op::EQ | Op::EQK, Value::Bool(b)) => b.get(),
            (Op::EQJ, Value::Int(went)) => *went == 1,
            (Op::NEJ, Value::Int(went)) => *went == 0,
            (_, other) => panic!("{}: {}", said(), other.repr()),
        }
    }
}

/// Two values in registers, compared each way.
fn compared() -> [(Op, Module); 3] {
    [
        (Op::EQ, two_args(Op::EQ)),
        (Op::EQJ, jump_on(Op::EQJ)),
        (Op::NEJ, jump_on(Op::NEJ)),
    ]
}

#[test]
fn two_texts_are_equal_when_their_bytes_are() {
    let mut pairs: Vec<(Value, Value)> = Vec::new();
    for len in (0..=25).chain([31, 32, 33, 64, 100]) {
        let text = of(len);
        let one = value_of(&text, false);
        // One block, and two with the same in them. What is known of one, and
        // not of the other, is no part of what it says.
        pairs.push((one.clone(), one.clone()));
        for known in [[false, false], [true, false], [false, true], [true, true]] {
            pairs.push((value_of(&text, known[0]), value_of(&text, known[1])));
        }
        // One byte is another, wherever it is; and one byte more.
        pairs.extend((0..len).map(|at| (one.clone(), value_of(&but(&text, at), true))));
        pairs.push((one, value_of(&of(len + 1), false)));
    }
    pairs.push((value_of("Zoë", false), value_of("Zoë", true)));
    pairs.push((value_of("Zoë", false), value_of("Zoe", true)));
    for (op, m) in &compared() {
        for mode in MODES {
            let compares = Compares::of(*op, m, mode);
            for (x, y) in &pairs {
                let got = compares.has(x, y, "two registers");
                assert_eq!(
                    got,
                    x.equals(y),
                    "{op:?} {mode:?}: {} {}",
                    x.repr(),
                    y.repr()
                );
            }
        }
    }
}

/// Any two values: what is in two lists or two maps is the runtime's to compare,
/// where they are not one, and nothing else is.
#[test]
fn values_of_every_kind_are_equal_as_the_runtime_has_it() {
    let of_each = || {
        let mut all = of_each_kind();
        all.extend([
            Value::float(0.0),
            Value::Int(2),
            Value::str("math"),
            Value::list(vec![Value::Int(1)]),
            record(&[("k", Value::Int(1))]),
        ]);
        all
    };
    let (left, right) = (of_each(), of_each());
    // The same values too, and not only ones like them.
    let pairs = || {
        let others = left.iter().flat_map(|x| right.iter().map(move |y| (x, y)));
        others.chain(left.iter().map(|x| (x, x)))
    };
    let is_one = |x: &Value, y: &Value| match (x, y) {
        (Value::List(a), Value::List(b)) => std::rc::Rc::ptr_eq(a, b),
        (Value::Map(a), Value::Map(b)) => std::rc::Rc::ptr_eq(a, b),
        _ => true,
    };
    for (op, m) in &compared() {
        for mode in MODES {
            let compares = Compares::of(*op, m, mode);
            for (x, y) in pairs() {
                let said = format!("{op:?} {mode:?}: {} and {}", x.repr(), y.repr());
                if is_one(x, y) {
                    assert_eq!(compares.has(x, y, "of a kind"), x.equals(y), "{said}");
                    continue;
                }
                let (code, rows) = (&compares.code, &compares.rows);
                let mut frame = vec![x.clone(), y.clone(), Value::Null];
                let mut host = Recording {
                    quick_returns: vec![(0, None)],
                    again_returns: vec![Stop::At(1)],
                    ..Recording::default()
                };
                enter(code, rows, 0, &mut frame, 100, &mut host);
                // A body made from a picture asks for a bool as for any other value.
                let is_walked = matches!(mode, Mode::Walked | Mode::WalkedAudited);
                match is_walked && *op == Op::EQ {
                    true => assert_eq!(host.quick_calls, [0], "{said}: the runtime's"),
                    false => assert_eq!(host.again_calls, [0], "{said}: the runtime's"),
                }
            }
        }
    }
}

/// `R0` against a text of the program, in each shape a comparison has: the
/// constant itself, one that was loaded before it on either side, and one that
/// was moved on from there. The register is `R0`, the answer goes to `R2`.
fn against(text: &str) -> Vec<(&'static str, Op, Module)> {
    let with = |instrs: Vec<Instr>| {
        let mut f = function(4, 1, instrs);
        f.constants = vec![Constant::Int(7), Constant::Str(text.to_string())];
        module(f)
    };
    let kept = |ahead: Vec<Instr>, compare: Instr| {
        let mut instrs = ahead;
        instrs.extend([compare, Instr::abc(Op::RET, 2, 0, 0)]);
        with(instrs)
    };
    let jumps = |ahead: Vec<Instr>, compare: Instr| {
        let mut instrs = ahead;
        instrs.extend([
            compare,
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::abc(Op::RET, 2, 0, 0),
            Instr::asbx(Op::LOADINT, 2, 1),
            Instr::abc(Op::RET, 2, 0, 0),
        ]);
        with(instrs)
    };
    let load = |r: u8| Instr::abx(Op::LOADK, r, 1);
    vec![
        (
            "a constant",
            Op::EQK,
            kept(Vec::new(), Instr::abc(Op::EQK, 2, 0, 1)),
        ),
        (
            "loaded, on the right",
            Op::EQ,
            kept(vec![load(1)], Instr::abc(Op::EQ, 2, 0, 1)),
        ),
        (
            "loaded, on the left",
            Op::EQ,
            kept(vec![load(1)], Instr::abc(Op::EQ, 2, 1, 0)),
        ),
        (
            "moved on",
            Op::EQ,
            kept(
                vec![load(3), Instr::abc(Op::MOV, 1, 3, 0)],
                Instr::abc(Op::EQ, 2, 0, 1),
            ),
        ),
        (
            "jumping, on the right",
            Op::EQJ,
            jumps(vec![load(1)], Instr::abc(Op::EQJ, 0, 1, 2)),
        ),
        (
            "jumping, on the left",
            Op::NEJ,
            jumps(vec![load(1)], Instr::abc(Op::NEJ, 1, 0, 2)),
        ),
    ]
}

#[test]
fn a_text_of_the_program_is_compared_with_its_bytes_in_the_code() {
    for len in (0..=9).chain([15, 16, 17, 24, 25, 31, 32, 33, 40]) {
        let text = of(len);
        let mut values: Vec<Value> = of_each_kind();
        values.extend([value_of(&text, false), value_of(&text, true)]);
        values.push(value_of(&of(len + 1), true));
        if len > 0 {
            values.push(value_of(&of(len - 1), false));
        }
        values.extend((0..len).map(|at| value_of(&but(&text, at), at % 2 == 0)));
        for (shape, op, m) in against(&text) {
            // A long constant is the interpreter's to compare as one, and is
            // compared where it lies when it was loaded.
            if op == Op::EQK && len > 32 {
                continue;
            }
            for mode in MODES {
                let want = value_of(&text, false);
                let compares = Compares::of(op, &m, mode);
                for v in &values {
                    let got = compares.has(v, &Value::Null, shape);
                    let said = format!("{shape}, {mode:?}: {} == {text:?}", v.repr());
                    assert_eq!(got, v.equals(&want), "{said}");
                }
            }
        }
    }
}

/// A text of the program goes into a register as one holder more of the
/// constant, and what the register held is let go of.
#[test]
fn a_text_of_the_program_is_loaded_by_machine_code() {
    let mut f = function(
        3,
        1,
        vec![
            Instr::abx(Op::LOADK, 1, 1),
            Instr::abx(Op::LOADK, 0, 0),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.constants = vec![
        Constant::Str("first".to_string()),
        Constant::Str("a second, longer than a word".to_string()),
    ];
    let m = module(f);
    for mode in ONE_BY_ONE {
        let (code, rows) = load(&m, Rule::Every, mode);
        let (list, text) = (list_of(ints(&[1])), Value::str("held twice"));
        let mut frame = vec![list.clone(), text.clone(), Value::Null];
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(2), "{mode:?}");
        assert!(host.quick_calls.is_empty(), "{mode:?}");
        assert!(host.clear_calls.is_empty(), "{mode:?}");
        assert_eq!(frame[0].repr(), "\"first\"", "{mode:?}");
        assert_eq!(
            frame[1].repr(),
            "\"a second, longer than a word\"",
            "{mode:?}"
        );
        // The constant's own holder, and the register.
        assert_eq!([0, 1].map(|r| holders(&frame[r])), [2, 2], "{mode:?}");
        assert_eq!([holders(&list), holders(&text)], [1, 1], "{mode:?}");
        drop(frame);
        // The last holder of what was there is the runtime's to take away.
        let mut frame = vec![Value::Null, Value::str("held once"), Value::Null];
        enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(host.clear_calls, [1], "{mode:?}");
        assert_eq!(holders(&frame[1]), 2, "{mode:?}");
    }
}

/// The constants of a function written in its caller are that function's, and
/// not the caller's of the same number.
#[test]
fn a_function_in_place_has_its_own_texts() {
    // f(a, b): R2 = "that"; if R2 == a { R2 = "same" }
    let mut callee = small(
        vec![
            Instr::abx(Op::LOADK, 2, 1),
            Instr::abc(Op::NEJ, 2, 0, 1),
            Instr::abx(Op::LOADK, 2, 0),
        ],
        vec![
            Constant::Str("same".to_string()),
            Constant::Str("that".to_string()),
        ],
    );
    callee.arity = 2;
    let mut m = loop_that_calls(callee);
    m.main.constants = vec![Constant::Str("not this".to_string()); 3];
    for mode in [
        Mode::Promoted,
        Mode::Audited,
        Mode::Frame,
        Mode::Walked,
        Mode::WalkedAudited,
    ] {
        for (given, want) in [("that", "same"), ("this", "that"), ("those", "that")] {
            let (code, rows) = load(&m, Rule::Every, mode);
            assert!(!rows[0].calls.is_empty(), "the call is in place");
            // The last turn of the loop: `total` is what the function gives.
            let mut frame = at_the_call(0, 9);
            frame.resize(16, Value::Null);
            frame[0] = Value::str(given);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 5, &mut frame, 1_000, &mut host);
            assert_eq!(stop, Stop::At(11), "{mode:?}");
            assert_eq!(frame[0].repr(), format!("{want:?}"), "{mode:?}: {given}");
            assert!(host.quick_calls.is_empty() && host.run_calls.is_empty());
        }
    }
}

/// What a register holds is known for as long as nothing else can be in it: not
/// where two ways meet, and not once it is written again.
#[test]
fn a_constant_is_known_until_something_else_may_be_there() {
    // `R2 = R1 == R3`, where `R1` is `"near"` or `"far"`, or what `R4` holds.
    let ret = || Instr::abc(Op::RET, 2, 0, 0);
    let compare = || Instr::abc(Op::EQ, 2, 1, 3);
    let either_way = vec![
        Instr::abx(Op::LOADK, 1, 0),
        Instr::asbx(Op::TEST, 0, 1),
        Instr::abx(Op::LOADK, 1, 1),
        compare(),
        ret(),
    ];
    let written_over = vec![
        Instr::abx(Op::LOADK, 1, 0),
        Instr::abc(Op::MOV, 1, 4, 0),
        compare(),
        ret(),
    ];
    let with = |instrs: Vec<Instr>| {
        let mut f = function(5, 5, instrs);
        f.constants = ["near", "far"].map(|t| Constant::Str(t.into())).into();
        module(f)
    };
    let (meet, over) = (with(either_way), with(written_over));
    let text = |t: &str| Value::Str(Text::new(t));
    for mode in MODES {
        for (m, goes, holds) in [
            (&meet, true, "near"),
            (&meet, false, "far"),
            (&over, true, "else"),
        ] {
            let (code, rows) = load(m, Rule::Every, mode);
            for other in ["near", "far", "else"] {
                let mut frame = vec![
                    Value::bool(goes),
                    Value::Null,
                    Value::Null,
                    text(other),
                    text("else"),
                ];
                let mut host = Recording::default();
                enter(&code, &rows, 0, &mut frame, 100, &mut host);
                let want = (holds == other).to_string();
                assert_eq!(frame[2].repr(), want, "{mode:?}: {holds} and {other}");
            }
        }
    }
}
