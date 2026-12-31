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
    let mut frame = vec![v.clone(), Value::Null, Value::Null, Value::Null];
    let mut host = Recording {
        quick_returns: vec![(1, Some((1, Value::Int(77))))],
        reads_nothing: true,
        ..Recording::default()
    };
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    assert!(matches!(stop, Stop::At(_)), "{stop:?}");
    assert!(host.again_calls.is_empty() && host.run_calls.is_empty());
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

/// Whether machine code reads a map's size where `len` asks for it: the walk does, for the
/// builtin.
fn reads_a_maps(way: &str, mode: Mode) -> bool {
    way.starts_with("callb") && is_walked(mode)
}

/// Whether the body goes on aside with whatever is no list and no text: the walk does for the
/// method, since a map may have a function of its own under that name.
fn goes_aside_with_others(way: &str, mode: Mode) -> bool {
    way.starts_with("callm") && is_walked(mode)
}

fn is_walked(mode: Mode) -> bool {
    matches!(mode, Mode::Walked | Mode::WalkedAudited)
}

/// A map's size is in its block where its keys have a shape, an empty one's too. One of so many
/// keys that it's a table says nothing there, and the runtime is asked.
#[test]
fn a_map_with_a_shape_has_its_size_beside_it() {
    let names: Vec<String> = (0..40).map(|n| format!("k{n}")).collect();
    let of = |n: usize| {
        let fields: Vec<_> = names[..n]
            .iter()
            .map(|k| (k.as_str(), Value::Int(1)))
            .collect();
        record(&fields)
    };
    for (way, m, pc) in ways() {
        for mode in MODES
            .into_iter()
            .filter(|mode| !goes_aside_with_others(way, *mode))
        {
            for n in [0, 1, 2, 3, 31, 32, 33, 40] {
                let (found, asked) = length(&m, mode, &of(n));
                match reads_a_maps(way, mode) && n <= 32 {
                    true => assert_eq!(
                        (found, asked),
                        (n.to_string(), vec![]),
                        "{way} {mode:?} {n}"
                    ),
                    false => assert_eq!(
                        (found, asked),
                        ("77".into(), vec![pc]),
                        "{way} {mode:?} {n}"
                    ),
                }
            }
        }
    }
}

/// A text of more than one byte a character, one nobody has looked at yet, a map
/// where it may have a function under the name, and what has no length.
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
            let is_the_runtimes = |v: &&Value| match v {
                Value::Str(_) => true,
                Value::Map(_) if reads_a_maps(way, mode) => false,
                _ => !goes_aside_with_others(way, mode),
            };
            for v in values.iter().filter(is_the_runtimes) {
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

/// `a = o.n; o.len(); return o.n`, where `o` has a `len` of its own, which writes `o.n` and
/// gives `o` so many keys that its values lie elsewhere. What was read before the call is not
/// what is there behind it, nor where it was.
#[test]
fn what_a_maps_own_len_changes_is_read_anew() {
    let copy = |to: u8, from: u8| Instr::abc(Op::MOV, to, from, 0);
    let read = |to: u8| Instr::abc(Op::GETFIELD, to, 0, 0);
    let ret = Instr::abc(Op::RET, 2, 0, 0);
    let ways = [
        (
            "callm.l",
            vec![read(1), Instr::abc(Op::CALLM_L, 3, 1, 0), read(2), ret],
            1,
        ),
        (
            "callm",
            vec![
                read(1),
                copy(3, 0),
                Instr::abc(Op::CALLM, 3, 1, 0),
                read(2),
                ret,
            ],
            2,
        ),
    ];
    for (way, code, pc) in ways {
        // On a way that isn't taken the program puts a function under that name. So the
        // runtime does the call from the start.
        let own = vec![
            Instr::abx(Op::TESTN, 4, 2),
            Instr::abx(Op::CLOSURE, 4, 0),
            Instr::abc(Op::SETFIELD, 0, 1, 4),
        ];
        let (first, pc) = (own.len(), pc + own.len() as u32);
        let mut f = function(5, 1, [own, code].concat());
        f.constants = vec![Constant::Str("n".into()), Constant::Str("len".into())];
        f.lists = vec![vec![Operand::Reg(0)]];
        f.children = vec![add()];
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
            let o = record(&[("n", Value::Int(1)), ("len", Value::Null)]);
            let shape = shape_of(&o);
            let mut sites = vec![0; f.instrs.len()];
            (sites[first], sites[pc as usize + 1]) = (found(shape, 0), found(shape, 0));
            let mut fields = vec![("n".to_string(), Value::Int(2))];
            fields.extend((0..12).map(|k| (format!("k{k}"), Value::Int(k))));
            let mut frame = vec![Value::Null; 5];
            frame[0] = o;
            let mut host = Recording {
                sites,
                // Neither the call nor the field of a map with another shape is done at once.
                quick_returns: vec![(0, None), (1, Some((2, Value::Int(2))))],
                run_returns: vec![Stop::At(pc + 1)],
                run_writes: vec![vec![(3, Value::Int(9))]],
                run_fills: Some((0, fields)),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let asked = (&host.quick_calls, stop);
            assert_eq!(host.run_calls, [(pc, pc + 1)], "{way} {mode:?} {asked:?}");
            assert_eq!(
                host.quick_calls,
                [pc, pc + 1],
                "{way} {mode:?}: it asks anew"
            );
            assert_eq!(stop, Stop::At(pc + 2), "{way} {mode:?}");
            assert_eq!(frame[2].repr(), "2", "{way} {mode:?}: what is there now");
        }
    }
}

/// Where nobody knows what `x` is, `x.len()` of a map may run a function that the map has under
/// that name, which is no part of the code that goes on. Machine code for it is made where a mark
/// says that something came which was neither list nor text: aside, where the runtime does the
/// call and a frame stands. It does so with what has no length, too, and raises.
///
/// Without a mark the body leaves. In one that's made from what runs met that counts, so the mark
/// comes. A program that's compiled once has no next build, and would lose the loop for nothing.
#[test]
fn a_map_goes_on_aside_where_one_has_come_before() {
    for (way, m, pc) in ways() {
        for mode in MODES
            .into_iter()
            .filter(|mode| goes_aside_with_others(way, *mode))
        {
            let of_runs = profile_of(0, Vec::new());
            let left = crate::marked(of_runs.clone(), &[pc], &[], 0);
            for (seen, counts) in [(None, false), (Some(&of_runs), true), (Some(&left), false)] {
                let (code, rows) = load_from(&m, Rule::Every, mode, seen);
                for (v, given, is_other) in [
                    (record(&[("len", Value::Int(3))]), Some(9), true),
                    (record(&[]), Some(0), true),
                    (Value::Int(3), None, true),
                    (Value::Null, None, true),
                    (list_of(ints(&[1, 2])), Some(2), false),
                    (text_of("abc", true), Some(3), false),
                ] {
                    let mut frame = vec![v, Value::Null, Value::Null, Value::Null];
                    let writes = given.map(|given| (1, Value::Int(given)));
                    let mut host = Recording {
                        run_returns: vec![given.map_or(Stop::Raised(pc), |_| Stop::At(pc + 1))],
                        run_writes: vec![writes.into_iter().collect()],
                        ..Recording::default()
                    };
                    let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                    let marks = seen.map(|seen| seen.functions[0].left.len());
                    let of = format!("{way} {mode:?} of {}, marks {marks:?}", frame[0].repr());
                    let on_a_guess = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
                    assert_eq!(on_a_guess, counts && is_other, "{of}");
                    let by_the_runtime = is_other && marks == Some(1);
                    assert_eq!(!host.run_calls.is_empty(), by_the_runtime, "{of}");
                    if is_other && !by_the_runtime {
                        assert_eq!(stop, Stop::At(pc), "{of}");
                    } else if let Some(given) = given {
                        assert_eq!(stop, Stop::At(pc + 1), "{of}");
                        assert_eq!(frame[1].repr(), given.to_string(), "{of}");
                    } else {
                        assert_eq!(stop, Stop::Raised(pc), "{of}");
                    }
                }
            }
        }
    }
}

/// `if m`: a map is a true one where it has keys. One whose block doesn't say how many has them
/// elsewhere, or has lost its last. The runtime counts them where a mark says that such a one has
/// come. Without one the body leaves, which counts if there's a next build to read it.
#[test]
fn the_runtime_says_whether_a_map_that_has_no_shape_is_a_true_one() {
    let m = module(function(
        2,
        1,
        vec![
            Instr::asbx(Op::TESTN, 0, 2),
            Instr::asbx(Op::LOADINT, 1, 7),
            Instr::abc(Op::RET, 1, 0, 0),
            Instr::asbx(Op::LOADINT, 1, 8),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    ));
    let of = |n: i64| {
        let mut map = cigscript::shape::Entries::unshaped(0);
        for k in 0..n {
            map.insert(format!("k{k}").as_str().into(), Value::Int(k));
        }
        Value::record(map)
    };
    let of_runs = profile_of(0, Vec::new());
    let left = crate::marked(of_runs.clone(), &[0], &[], 0);
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        for (seen, counts) in [(None, false), (Some(&of_runs), true), (Some(&left), false)] {
            let marks = seen.map(|seen| seen.functions[0].left.len());
            let (code, rows) = load_from(&m, Rule::Every, mode, seen);
            for (n, gives) in [(0, "8"), (40, "7")] {
                let mut frame = vec![of(n), Value::Null];
                let mut host = Recording {
                    builtin_returns: vec![Came::Back(Value::Int(n))],
                    ..Recording::default()
                };
                let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                let said = format!("{mode:?}: {n} keys, marks {marks:?}, {stop:?}");
                let is_asked = marks == Some(1);
                assert_eq!(host.builtin_calls.len(), usize::from(is_asked), "{said}");
                let on_a_guess = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
                assert_eq!(on_a_guess, counts, "{said}");
                if is_asked {
                    assert_eq!(frame[1].repr(), gives, "{said}");
                } else {
                    assert_eq!(stop, Stop::At(0), "{said}");
                }
            }
            // One with a shape says so itself, an empty one's too.
            for (map, gives) in [(record(&[]), "8"), (record(&[("a", Value::Int(1))]), "7")] {
                let mut frame = vec![map, Value::Null];
                let mut host = Recording::default();
                enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(frame[1].repr(), gives, "{mode:?}, marks {marks:?}");
                assert!(host.builtin_calls.is_empty(), "{mode:?}, marks {marks:?}");
            }
        }
    }
}
