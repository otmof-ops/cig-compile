// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What a body does with something that no run met at a site. A lean one leaves there, as at any
//! guess that failed. Once machine code of the function has lost, or where runs met two kinds of
//! things, or none was there, the body takes whatever comes.

use super::*;
// The marks of a profile, and not of a context.
use crate::marked;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// Where the body left, whether as at a guess that failed, and the frame.
type Ran = (Stop, bool, Vec<Value>);

fn ran(m: &Module, seen: &Profile, mode: Mode, args: &[Value]) -> Ran {
    let (code, rows) = load_from(m, Rule::Every, mode, Some(seen));
    let mut frame = args.to_vec();
    frame.resize(m.main.reg_count as usize, Value::Null);
    let mut host = Recording::default();
    let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    assert!(host.quick_calls.is_empty() && host.run_calls.is_empty());
    assert!(host.stood.is_empty());
    (stop, ctx.flags & Context::LEFT_ON_A_GUESS != 0, frame)
}

/// What a profile says of the site at `pc` where nothing is taken for granted there any more: a
/// guess left there, runs met another kind as well, or none was there.
fn unsure(pc: u32, met: (TagSet, TagSet), other: (TagSet, TagSet)) -> [Profile; 3] {
    let both = operands(met.0.join(other.0), met.1.join(other.1));
    let one = profile_of(0, vec![(pc, operands(met.0, met.1))]);
    let left = marked(one, &[pc], &[], 0);
    [
        left,
        profile_of(0, vec![(pc, both)]),
        profile_of(0, Vec::new()),
    ]
}

/// `fn(a, b) { return a op b }`, on numbers.
#[test]
fn a_number_of_a_kind_that_no_run_met_leaves_until_a_mark_says_so() {
    let (int, float) = (TagSet::INT, TagSet::FLOAT);
    let (two, half) = (|| Value::Int(2), || Value::float(0.5));
    // The op, what runs met, a pair of those, another pair, and what that gives.
    let each = [
        (Op::ADD, (int, int), [two(), two()], [half(), two()], "2.5"),
        (Op::ADD, (int, int), [two(), two()], [half(), half()], "1.0"),
        (Op::SUB, (int, int), [two(), two()], [two(), half()], "1.5"),
        (
            Op::MUL,
            (float, float),
            [half(), half()],
            [two(), two()],
            "4",
        ),
        (
            Op::MUL,
            (float, int),
            [half(), two()],
            [two(), half()],
            "1.0",
        ),
        (Op::LT, (int, int), [two(), two()], [half(), two()], "true"),
        (
            Op::LE,
            (float, float),
            [half(), half()],
            [two(), half()],
            "false",
        ),
    ];
    for (op, met, usual, other, gives) in each {
        let m = two_args(op);
        let kind = |v: &Value| match v {
            Value::Int(_) => int,
            _ => float,
        };
        let its = (kind(&other[0]), kind(&other[1]));
        for mode in MODES {
            let said = format!("{op:?} {mode:?}: {}, {}", other[0].repr(), other[1].repr());
            let first = profile_of(0, vec![(0, operands(met.0, met.1))]);
            let (stop, _, _) = ran(&m, &first, mode, &usual);
            assert_eq!(stop, Stop::At(1), "{said}: what runs met");
            // It left in front of the instruction, with nothing done.
            let (stop, on_a_guess, frame) = ran(&m, &first, mode, &other);
            assert_eq!((stop, on_a_guess), (Stop::At(0), true), "{said}");
            let as_it_was = [other[0].repr(), other[1].repr(), "null".to_string()];
            assert_eq!([0, 1, 2].map(|r| frame[r].repr()), as_it_was, "{said}");
            for seen in unsure(0, met, its) {
                let (stop, on_a_guess, frame) = ran(&m, &seen, mode, &other);
                assert_eq!((stop, on_a_guess), (Stop::At(1), false), "{said}: {seen:?}");
                assert_eq!(frame[2].repr(), gives, "{said}: {seen:?}");
            }
        }
    }
}

/// `fn(a) { return a * 2 + a * 3 }`, of ints, until a guess left at the first product. The next
/// body asks nobody of what is made of `a` for an int, and goes on to the end with a float.
#[test]
fn what_a_guess_left_with_leaves_nowhere_else() {
    let mut f = function(
        4,
        1,
        vec![
            Instr::abc(Op::MULK, 1, 0, 0),
            Instr::abc(Op::MULK, 2, 0, 1),
            Instr::abc(Op::ADD, 3, 1, 2),
            Instr::abc(Op::RET, 3, 0, 0),
        ],
    );
    f.constants = vec![Constant::Int(2), Constant::Int(3)];
    let m = module(f);
    let ints = || operands(TagSet::INT, TagSet::INT);
    let met = profile_of(0, vec![(0, ints()), (1, ints()), (2, ints())]);
    for mode in MODES {
        let (stop, on_a_guess, _) = ran(&m, &met, mode, &[Value::float(0.5)]);
        assert_eq!((stop, on_a_guess), (Stop::At(0), true), "{mode:?}");
        for left in [0, 1] {
            let seen = marked(met.clone(), &[left], &[], 0);
            for (a, sum) in [(Value::float(0.5), "2.5"), (Value::Int(4), "20")] {
                let (stop, on_a_guess, frame) = ran(&m, &seen, mode, &[a]);
                let got = (stop, on_a_guess, &*frame[3].repr());
                assert_eq!(got, (Stop::At(3), false, sum), "{mode:?}, left at {left}");
            }
        }
    }
}

/// `fn(xs, i) { x = xs[i]; x == x; return x }`: runs read texts by their place from the beginning. (If
/// they were numbers the list might lie another way, and a body never leaves for that.)
#[test]
fn a_place_that_counts_from_the_end_leaves_a_lean_body_and_no_other() {
    let m = module(function(
        4,
        2,
        vec![
            Instr::abc(Op::GETINDEX, 2, 0, 1),
            Instr::abc(Op::EQ, 3, 2, 2),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    ));
    let met = (TagSet::LIST, TagSet::INT);
    let xs = || list_of(["a", "b", "c"].map(Value::str).to_vec());
    let texts = || operands(TagSet::STR, TagSet::STR);
    let one = || profile_of(0, vec![(0, operands(met.0, met.1)), (1, texts())]);
    for mode in MODES {
        let (stop, _, frame) = ran(&m, &one(), mode, &[xs(), Value::Int(1)]);
        assert_eq!(
            (stop, &*frame[2].repr()),
            (Stop::At(2), "\"b\""),
            "{mode:?}"
        );
        let list = xs();
        let (stop, on_a_guess, frame) = ran(&m, &one(), mode, &[list.clone(), Value::Int(-1)]);
        assert_eq!((stop, on_a_guess), (Stop::At(0), true), "{mode:?}");
        assert_eq!(frame[2].repr(), "null", "{mode:?}");
        assert_eq!(holders(&list), 2, "{mode:?}: the frame's and this one");
        // A guess that left elsewhere says nothing of this one.
        let seen = marked(one(), &[2], &[], 0);
        let (stop, on_a_guess, _) = ran(&m, &seen, mode, &[xs(), Value::Int(-1)]);
        assert_eq!((stop, on_a_guess), (Stop::At(0), true), "{mode:?}");
        // One that left behind it does, and so does a function that lost a way in, or a build.
        let [left, _, nothing] = unsure(0, met, met);
        let behind = marked(one(), &[1], &[], 0);
        let closed = marked(one(), &[], &[2], 0);
        let lost = marked(one(), &[], &[], 1);
        let each = [left, nothing, behind, closed, lost];
        for seen in each {
            let said = format!("{mode:?}: {seen:?}");
            let (stop, on_a_guess, frame) = ran(&m, &seen, mode, &[xs(), Value::Int(-1)]);
            assert_eq!((stop, on_a_guess), (Stop::At(2), false), "{said}");
            assert_eq!(frame[2].repr(), "\"c\"", "{said}");
            // No such item is an error, and no guess of anybody's.
            let (stop, on_a_guess, _) = ran(&m, &seen, mode, &[xs(), Value::Int(3)]);
            assert_eq!((stop, on_a_guess), (Stop::At(0), false), "{said}");
        }
    }
}

/// `fn(xs, i, ys, j) { t = xs[i]; y = ys[j]; t == t; y == y; return y }`, on lists of texts as
/// in front of this. A guess left at the first item once, so a place
/// that counts from the end goes on aside there. What is made for whatever comes has no guess in
/// it, though runs met one kind of place at the second item.
#[test]
fn what_went_aside_leaves_no_more() {
    let m = module(function(
        7,
        4,
        vec![
            Instr::abc(Op::GETINDEX, 4, 0, 1),
            Instr::abc(Op::EQ, 6, 4, 4),
            Instr::abc(Op::GETINDEX, 5, 2, 3),
            Instr::abc(Op::EQ, 6, 5, 5),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    ));
    let items = || operands(TagSet::LIST, TagSet::INT);
    let texts = || operands(TagSet::STR, TagSet::STR);
    let all = vec![(0, items()), (1, texts()), (2, items()), (3, texts())];
    let seen = marked(profile_of(0, all), &[0], &[], 0);
    let xs = || list_of(["a", "b", "c"].map(Value::str).to_vec());
    for mode in MODES {
        for (i, stop, gives) in [(1, 2, "null"), (-1, 4, "\"c\"")] {
            let args = [xs(), Value::Int(i), xs(), Value::Int(-1)];
            let (is, on_a_guess, frame) = ran(&m, &seen, mode, &args);
            let said = format!("{mode:?}: the first at {i}");
            assert_eq!((is, on_a_guess), (Stop::At(stop), stop == 2), "{said}");
            assert_eq!(frame[5].repr(), gives, "{said}");
        }
    }
}

/// What runs saw at a field: maps with these keys.
fn with_keys(keys: &[&str]) -> Seen {
    let keys = keys.iter().map(|key| key.to_string()).collect();
    Seen::Field {
        shapes: vec![keys],
        more: false,
    }
}

/// `fn(o, x) { o.n = x; return x }`. Where runs saw that a map gets its field there, it does so in
/// every turn, and the body goes on with that. Where they saw maps that have it, one without
/// leaves a lean body behind the write, which is done once.
#[test]
fn a_write_that_adds_its_field_leaves_where_runs_saw_none() {
    let mut f = function(
        3,
        2,
        vec![
            Instr::abc(Op::SETFIELD, 0, 0, 1),
            Instr::abc(Op::MOV, 2, 1, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("n".into())];
    let m = module(f);
    for mode in MODES {
        for (keys, lost, goes_on) in [
            (&["b", "n"][..], 0, false),
            (&["b", "n"][..], 1, true),
            (&["b"][..], 0, true),
        ] {
            let said = format!("{mode:?}: {keys:?}, lost {lost}");
            let seen = marked(profile_of(0, vec![(0, with_keys(keys))]), &[], &[], lost);
            let (code, rows) = load_from(&m, Rule::Every, mode, Some(&seen));
            let o = record(&[("b", Value::Int(1))]);
            let mut frame = vec![o.clone(), Value::Int(0), Value::Null];
            let mut host = Recording {
                quick_adds: Some((0, 0, "n")),
                quick_returns: vec![(1, None)],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let on_a_guess = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
            let at = if goes_on { 2 } else { 1 };
            assert_eq!((stop, on_a_guess), (Stop::At(at), !goes_on), "{said}");
            assert_eq!(host.quick_calls, [0], "{said}");
            assert_eq!(o.repr(), "{b: 1, n: 0}", "{said}");
        }
    }
}

/// `fn(o) { return o.n + 1 }`: runs saw maps of one shape with an int there. One of another shape
/// has a float, which the runtime finds. A lean body leaves behind the read.
#[test]
fn a_field_of_another_kind_leaves_a_lean_body_behind_the_read() {
    let mut f = function(
        3,
        1,
        vec![
            Instr::abc(Op::GETFIELD, 1, 0, 0),
            Instr::abc(Op::ADDK, 2, 1, 1),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("n".into()), Constant::Int(1)];
    let m = module(f);
    let ints = || (1, operands(TagSet::INT, TagSet::INT));
    for mode in MODES {
        for goes_on in [false, true] {
            // One that left at the sum may have been a guess of it, or of the read in front of it.
            let left: &[u32] = if goes_on { &[1] } else { &[] };
            let seen = profile_of(0, vec![(0, with_keys(&["n"])), ints()]);
            let seen = marked(seen, left, &[], 0);
            let (code, rows) = load_from(&m, Rule::Every, mode, Some(&seen));
            let o = record(&[("b", Value::Int(1)), ("n", Value::float(2.5))]);
            let mut frame = vec![o, Value::Null, Value::Null];
            let mut host = Recording {
                quick_returns: vec![(1, Some((1, Value::float(2.5))))],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let on_a_guess = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
            assert_eq!(on_a_guess, !goes_on, "{mode:?}");
            assert_eq!(host.quick_calls, [0], "{mode:?}");
            // The bytecode finds what the read gave. Whoever goes on needs it no more.
            let (at, r, holds) = if goes_on {
                (2, 2, "3.5")
            } else {
                (1, 1, "2.5")
            };
            assert_eq!((stop, &*frame[r].repr()), (Stop::At(at), holds), "{mode:?}");
        }
    }
}

/// `fn(o) { t = o.n; o.n = t; return t }` with a map of which nobody can say where the field lies: it
/// got a key by `m[k] = v`, or has too many. The runtime reads it, and the body can't write it. So it
/// leaves there, behind the read, whether it's lean or not: nobody has said that such a map may
/// come. The mark says so, and the next build goes on. The runtime writes the field, too. A body
/// that always left lost the function its machine code for good.
#[test]
fn a_field_that_lies_nobody_knows_where_is_written_by_the_runtime_once_a_mark_says_so() {
    let mut f = function(
        2,
        1,
        vec![
            Instr::abc(Op::GETFIELD, 1, 0, 0),
            Instr::abc(Op::SETFIELD, 0, 0, 1),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("n".into())];
    let m = module(f);
    let lean = profile_of(0, vec![(0, with_keys(&["n"])), (1, with_keys(&["n"]))]);
    let left = marked(lean.clone(), &[1], &[], 0);
    let others = profile_of(0, Vec::new());
    for mode in MODES {
        for (seen, goes_on) in [(&lean, false), (&left, true), (&others, false)] {
            let (code, rows) = load_from(&m, Rule::Every, mode, Some(seen));
            let o = record(&[("b", Value::Int(1)), ("n", Value::Int(2))]);
            let mut frame = vec![o, Value::Null];
            let mut host = Recording {
                quick_returns: vec![(1, Some((1, Value::Int(2)))), (1, None)],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let on_a_guess = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
            let said = format!("{mode:?}, {} marks", seen.functions[0].left.len());
            assert_eq!(on_a_guess, !goes_on, "{said}");
            let (at, calls): (u32, &[u32]) = if goes_on { (2, &[0, 1]) } else { (1, &[0]) };
            assert_eq!(
                (stop, &host.quick_calls[..]),
                (Stop::At(at), calls),
                "{said}"
            );
            assert_eq!(frame[1].repr(), "2", "{said}");
        }
    }
}

/// `fn(o) { t = o?.n; o.n = t; return t }`: the code says that the key may be missing. So a body goes
/// on aside from the first build on, whoever comes, and the runtime writes the field there.
#[test]
fn a_field_that_may_be_missing_is_written_by_the_runtime_from_the_first_build_on() {
    let mut f = function(
        2,
        1,
        vec![
            Instr::abc(Op::GETFIELD, 1, 0, 0),
            Instr::abc(Op::NOP, 1, 0, 0),
            Instr::abc(Op::SETFIELD, 0, 0, 1),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("n".into())];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load_from(&m, Rule::Every, mode, None);
        let mut frame = vec![record(&[("b", Value::Int(1))]), Value::Null];
        let mut host = Recording {
            quick_returns: vec![(1, Some((1, Value::Null))), (1, None)],
            ..Recording::default()
        };
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{mode:?}");
        assert_eq!(
            (stop, &host.quick_calls[..]),
            (Stop::At(3), &[0, 2][..]),
            "{mode:?}"
        );
        assert_eq!(frame[1].repr(), "null", "{mode:?}");
    }
}

/// Where no run was recorded a body takes whatever comes: with no kind known, both ways are there.
#[test]
fn with_no_record_a_body_takes_whatever_comes() {
    let m = two_args(Op::ADD);
    for mode in MODES {
        for args in [
            [Value::Int(2), Value::Int(3)],
            [Value::float(0.5), Value::Int(3)],
        ] {
            let (code, rows) = load(&m, Rule::Every, mode);
            let mut frame = args.to_vec();
            frame.push(Value::Null);
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut Recording::default());
            assert_eq!(stop, Stop::At(1), "{mode:?}: {}", frame[2].repr());
        }
    }
}

/// A lean body is the smaller one, and a mark makes it what it was without all this.
#[test]
fn a_lean_body_is_smaller() {
    let m = two_args(Op::ADD);
    let bytes = |p: &Profile| {
        let made = bodies_from(&m, Rule::Every, Arch::X86_64, Mode::Walked, Some(p));
        made.expect("bodies").code.len()
    };
    let lean = profile_of(0, vec![(0, operands(TagSet::INT, TagSet::INT))]);
    let left = marked(lean.clone(), &[0], &[], 0);
    let (lean, left) = (bytes(&lean), bytes(&left));
    assert!(
        lean * 10 < left * 9,
        "{lean} bytes, and {left} once a guess has left there"
    );
}
