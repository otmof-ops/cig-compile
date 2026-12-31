// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What a map has under a text: the runtime says where it lies, once for as long as no map may
//! have got a key or lost one, and the body reads and writes it there.

use super::*;
// The marks of a profile, and not of a context.
use crate::marked;
use cigscript::stdlib::builtin_index;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `main(m, k, j, v)`: a map, two texts and any value. The result goes to R4, and the last
/// instruction returns it.
fn of(work: Vec<Instr>) -> (Module, Profile) {
    let mut code = vec![steps(0, 1)];
    code.extend(work);
    code.push(Instr::abc(Op::RET, 4, 0, 0));
    // Runs saw a map and a text at each of these.
    let is_one = |i: &Instr| matches!(i.op(), Some(Op::GETINDEX | Op::SETINDEX));
    let sites = (0u32..).zip(&code).filter(|(_, i)| is_one(i));
    let kinds = |pc: u32| (pc, operands(TagSet::MAP, TagSet::STR));
    let seen = profile_of(0, sites.map(|(pc, _)| kinds(pc)).collect());
    let mut main = function(10, 4, code);
    main.constants = ["a", "has", "get", "inc"]
        .map(|s| Constant::Str(s.into()))
        .into_iter()
        .chain([Constant::Int(3)])
        .collect();
    let (reg, a) = (Operand::Reg, Operand::Const(0));
    main.lists = vec![
        vec![reg(0), reg(1)],
        vec![reg(0), a],
        vec![reg(0), a, reg(3)],
        [4, 5, 6, 7, 8].map(reg).into(),
        vec![reg(0), a, Operand::Const(4)],
    ];
    (module(main), seen)
}

fn read(to: u8, key: u8) -> Instr {
    Instr::abc(Op::GETINDEX, to, 0, key)
}

fn write(key: u8, from: u8) -> Instr {
    Instr::abc(Op::SETINDEX, 0, key, from)
}

/// `R(to) = m.has(k)` and so on, by the name's constant and with one of the lists of `of`:
/// `(m, k)`, `(m, "a")`, `(m, "a", v)`, and 4 is `(m, "a", 3)`.
fn method(to: u8, name: u8, list: u8) -> Instr {
    Instr::abc(Op::CALLM_L, to, name, list)
}

const HAS: u8 = 1;
const GET: u8 = 2;
const INC: u8 = 3;

/// Where the body left, its flags, the frame, and the keys that it asked for.
type Ran = (Stop, u32, Vec<Value>, Vec<(ByKey, String)>);

fn ran((m, seen): &(Module, Profile), mode: Mode, args: &[&Value]) -> Ran {
    let (code, rows) = load_from(m, Rule::Every, mode, Some(seen));
    let mut frame: Vec<Value> = args.iter().copied().cloned().collect();
    frame.resize(10, Value::Null);
    let mut host = Recording::default();
    LOOKED_FOR.with_borrow_mut(Vec::clear);
    let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    assert!(host.quick_calls.is_empty() && host.builtin_calls.is_empty());
    assert!(host.run_calls.is_empty() && host.stood.is_empty());
    (stop, ctx.flags, frame, LOOKED_FOR.with_borrow(Clone::clone))
}

/// How many registers of the frame hold this very list.
fn lies_in(frame: &[Value], list: &Value) -> usize {
    let is_it = |v: &&Value| match (v, list) {
        (Value::List(a), Value::List(b)) => cigscript::held::Held::ptr_eq(a, b),
        _ => false,
    };
    frame.iter().filter(is_it).count()
}

fn asked(all: &[(ByKey, &str)]) -> Vec<(ByKey, String)> {
    let each = all.iter().map(|(how, key)| (*how, format!("\"{key}\"")));
    each.collect()
}

#[test]
fn a_key_is_looked_for_once() {
    // t = m[k] + 3; m[k] = t; [t, m[k], m.has(k), m.get(k), m.inc(k)]
    let m = of(vec![
        read(4, 1),
        Instr::abc(Op::ADDK, 4, 4, 4),
        write(1, 4),
        read(5, 1),
        method(6, HAS, 0),
        method(7, GET, 0),
        method(8, INC, 0),
        Instr::abc(Op::LISTOF, 4, 3, 0),
    ]);
    for mode in MODES {
        let map = record(&[("n", Value::Int(1)), ("a", Value::Int(7))]);
        let key = Value::str("a");
        let (stop, _, frame, keys) = ran(&m, mode, &[&map, &key]);
        assert_eq!(stop, Stop::At(9), "{mode:?}");
        assert_eq!(frame[4].repr(), "[10, 10, true, 10, 11]", "{mode:?}");
        assert_eq!(map.repr(), "{n: 1, a: 11}", "{mode:?}");
        // A build that audits itself asks again and again whether it's still so.
        if mode == Mode::Walked {
            assert_eq!(keys, asked(&[(ByKey::Item, "a")]));
        }
    }
}

/// Two texts of the same letters are two keys to the body, and one to the map. So what one is
/// known to have ends when something is written under the other, and where it lies stays known.
#[test]
fn a_write_under_one_key_may_be_under_another() {
    // a = m[k]; b = m[j]; m[k] = v; m[j]
    let m = of(vec![read(5, 1), read(6, 2), write(1, 3), read(4, 2)]);
    for mode in MODES {
        for (other, want) in [("a", "9"), ("n", "1")] {
            let map = record(&[("n", Value::Int(1)), ("a", Value::Int(7))]);
            let (key, other) = (Value::str("a"), Value::str(other));
            let args = [&map, &key, &other, &Value::Int(9)];
            let (stop, _, frame, keys) = ran(&m, mode, &args);
            assert_eq!((stop, &*frame[4].repr()), (Stop::At(5), want), "{mode:?}");
            if mode == Mode::Walked {
                assert_eq!(keys.len(), 2, "{keys:?}");
            }
        }
    }
}

/// `m.a` and `m[k]` may be one place as well, whichever of the two is written.
#[test]
fn a_field_and_what_is_under_a_key_may_be_one() {
    let get = |to: u8| Instr::abc(Op::GETFIELD, to, 0, 0);
    let set = |from: u8| Instr::abc(Op::SETFIELD, 0, 0, from);
    // x = m.a; y = m[k]; m[k] = v; z = m.a; m.a = x; [z, m[k]] as a sum
    let m = of(vec![
        get(5),
        read(6, 1),
        write(1, 3),
        get(7),
        set(5),
        read(8, 1),
        Instr::abc(Op::MULK, 7, 7, 4),
        Instr::abc(Op::ADD, 4, 7, 8),
    ]);
    for mode in MODES {
        for (key, want) in [("a", 9 * 3 + 7), ("n", 7 * 3 + 9)] {
            let map = record(&[("n", Value::Int(1)), ("a", Value::Int(7))]);
            let (code, rows) = load_from(&m.0, Rule::Every, mode, Some(&m.1));
            let mut frame = vec![map.clone(), Value::str(key), Value::Null, Value::Int(9)];
            frame.resize(10, Value::Null);
            let shape = shape_of(&map);
            let mut sites = vec![0; 10];
            for pc in [1, 4, 5] {
                sites[pc] = found(shape, 1);
            }
            let mut host = Recording {
                sites,
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(9), "{mode:?} {key}");
            assert_eq!(frame[4].repr(), want.to_string(), "{mode:?} {key}");
        }
    }
}

/// A key that the map hasn't got is made for a write, and then whatever was known to lie
/// somewhere may lie elsewhere.
#[test]
fn a_new_key_moves_the_others() {
    let m = of(vec![read(5, 1), write(2, 3), read(4, 1)]);
    for mode in MODES {
        let map = record(&[("a", Value::Int(7))]);
        let args = [&map, &Value::str("a"), &Value::str("new"), &Value::Int(9)];
        let (stop, _, frame, keys) = ran(&m, mode, &args);
        assert_eq!((stop, &*frame[4].repr()), (Stop::At(4), "7"), "{mode:?}");
        assert_eq!(map.repr(), "{a: 7, new: 9}", "{mode:?}");
        if mode == Mode::Walked {
            let all = [(ByKey::Item, "a"), (ByKey::Set, "new"), (ByKey::Item, "a")];
            assert_eq!(keys, asked(&all));
        }
    }
}

/// No such key is an error, and the bytecode's to raise: no guess was wrong. Where the runtime
/// can't say it the body leaves too, and that counts.
#[test]
fn a_key_that_nobody_finds_is_the_bytecodes() {
    let map = record(&[("n", Value::Int(1))]);
    for mode in MODES {
        let args = [&map, &Value::str("a")];
        let (stop, flags, ..) = ran(&of(vec![read(4, 1)]), mode, &args);
        assert_eq!((stop, flags), (Stop::At(1), 0), "{mode:?}");
        for work in [read(4, 1), write(1, 0)] {
            ANOTHER_WAY.set(true);
            let (stop, flags, _, keys) = ran(&of(vec![work]), mode, &args);
            ANOTHER_WAY.set(false);
            assert_eq!(stop, Stop::At(1), "{mode:?}");
            assert_eq!(flags, Context::LEFT_ON_A_GUESS, "{mode:?}");
            assert_eq!(keys.len(), 1, "{mode:?}");
        }
        assert_eq!(map.repr(), "{n: 1}", "{mode:?}");
    }
}

/// What owns memory under a key has a holder more where a register gets it, and one less where
/// something else comes in its place.
#[test]
fn what_lies_under_a_key_is_held_by_whoever_has_it() {
    // a = m[k]; m[k] = v; a
    let m = of(vec![read(4, 1), write(1, 3)]);
    for mode in MODES {
        let (old, new) = (list_of(ints(&[1])), list_of(ints(&[2])));
        let map = record(&[("a", old.clone())]);
        let (stop, _, frame, _) = ran(&m, mode, &[&map, &Value::str("a"), &Value::Null, &new]);
        assert_eq!((stop, &*frame[4].repr()), (Stop::At(3), "[1]"), "{mode:?}");
        assert_eq!(map.repr(), "{a: [2]}", "{mode:?}");
        // This test and R4 have the old one, and this test and the map the new one.
        let in_frame = [&old, &new].map(|list| lies_in(&frame, list));
        assert_eq!(in_frame[0], 1, "{mode:?}");
        assert_eq!(
            [holders(&old), holders(&new)],
            [2, 2 + in_frame[1]],
            "{mode:?}"
        );
        drop((frame, map));
        assert_eq!([holders(&old), holders(&new)], [1, 1], "{mode:?}");
        // The last holder of the old one is its place.
        let map = record(&[("a", list_of(vec![new.clone()]))]);
        let only = of(vec![write(1, 3)]);
        ran(
            &only,
            mode,
            &[&map, &Value::str("a"), &Value::Null, &Value::Int(5)],
        );
        assert_eq!(
            (map.repr(), holders(&new)),
            ("{a: 5}".into(), 1),
            "{mode:?}"
        );
    }
}

/// `m.inc("a")` and `m.inc("a", 3)`: an int gets the sum where it lies, and a key that isn't
/// there begins with 0. What is no int, or gets none, is the bytecode's.
#[test]
fn a_number_under_a_key_is_counted_up_where_it_lies() {
    // m[j] = v says what `m` is.
    let of = |list: u8| of(vec![write(2, 3), method(4, INC, list)]);
    let (one, more) = (of(1), of(4));
    let most = Value::Int(i64::MAX);
    for mode in MODES {
        for (had, by_one, by_three) in [
            (Some(Value::Int(5)), Some("6"), Some("8")),
            (Some(Value::Int(-1)), Some("0"), Some("2")),
            (None, Some("1"), Some("3")),
            (Some(most.clone()), None, None),
            (Some(Value::float(1.5)), None, None),
            (Some(Value::str("t")), None, None),
        ] {
            for (m, want) in [(&one, by_one), (&more, by_three)] {
                let fields: Vec<(&str, Value)> = had.iter().map(|v| ("a", v.clone())).collect();
                let map = record(&fields);
                let said = format!("{mode:?}: {}", map.repr());
                let args = [&map, &Value::Null, &Value::str("j"), &Value::Int(5)];
                let (stop, flags, frame, _) = ran(m, mode, &args);
                let Value::Map(map) = &map else {
                    unreachable!()
                };
                let now = map.borrow().get("a").map(Value::repr);
                match want {
                    Some(want) => {
                        assert_eq!((stop, &*frame[4].repr()), (Stop::At(3), want), "{said}");
                        assert_eq!(now.as_deref(), Some(want), "{said}");
                    }
                    None => {
                        assert_eq!(stop, Stop::At(2), "{said}");
                        let is_an_int = matches!(had, Some(Value::Int(_)));
                        assert_eq!(flags == 0, is_an_int, "{said}");
                        assert_eq!(now, had.as_ref().map(Value::repr), "{said}");
                    }
                }
            }
        }
    }
}

/// `m.get("a", v)` gives what lies there, or `v`: either with a holder for the register. With
/// no other one it's null that comes.
#[test]
fn what_get_gives_has_a_holder() {
    let of = |list: u8| of(vec![write(2, 2), method(4, GET, list)]);
    for mode in MODES {
        for (is_there, list) in [(true, 2), (false, 2), (true, 1), (false, 1)] {
            let said = format!("{mode:?}: {is_there}, {list}");
            let (there, other) = (list_of(ints(&[1])), list_of(ints(&[2])));
            let fields = if is_there {
                vec![("a", there.clone())]
            } else {
                vec![]
            };
            let map = record(&fields);
            drop(fields);
            let args = [&map, &Value::Null, &Value::str("j"), &other];
            let (stop, _, frame, _) = ran(&of(list), mode, &args);
            let want = match (is_there, list) {
                (true, _) => "[1]",
                (false, 2) => "[2]",
                _ => "null",
            };
            assert_eq!((stop, &*frame[4].repr()), (Stop::At(3), want), "{said}");
            let in_map = usize::from(is_there);
            let both = [holders(&there), holders(&other)];
            let in_frame = [&there, &other].map(|list| lies_in(&frame, list));
            assert_eq!(both, [1 + in_map + in_frame[0], 1 + in_frame[1]], "{said}");
            drop(frame);
            assert_eq!(
                [holders(&there), holders(&other)],
                [1 + in_map, 1],
                "{said}"
            );
        }
    }
}

/// `xs = m.a; x = xs[0]; m[k] = v; str(0); x`, and somebody else has `xs` as well. The write by
/// the key takes `xs` out of `m.a`, which the way to `x` leads through, and lets go of nothing
/// yet. So `x` has a holder of its own from there on: whoever lets go of the last one of `xs`
/// later can't know that `x` hangs on that. (A builtin looks at no frame, so nobody has counted
/// anything for one by then.)
#[test]
fn what_hangs_on_a_value_that_others_hold_is_held_when_it_leaves_its_key() {
    let index = builtin_index("str").expect("a builtin") as u8;
    let (mut m, _) = of(vec![
        Instr::abc(Op::GETFIELD, 5, 0, 0),
        Instr::asbx(Op::LOADINT, 6, 0),
        Instr::abc(Op::GETINDEX, 4, 5, 6),
        write(1, 3),
        Instr::abc(Op::CALLB_L, 7, index, 5),
    ]);
    m.main.lists.push(vec![Operand::Reg(6)]);
    let of_a_list = operands(TagSet::LIST, TagSet::INT);
    let by_a_key = operands(TagSet::MAP, TagSet::STR);
    let seen = profile_of(0, vec![(3, of_a_list), (4, by_a_key)]);
    for mode in MODES {
        let x = list_of(ints(&[1]));
        let xs = list_of(vec![x.clone()]);
        let map = record(&[("a", xs.clone())]);
        let (code, rows) = load_from(&m, Rule::Every, mode, Some(&seen));
        let mut sites = vec![0; 10];
        sites[1] = found(shape_of(&map), 0);
        let mut frame = vec![map.clone(), Value::str("a"), Value::Null, Value::Int(5)];
        frame.resize(10, Value::Null);
        let mut host = Recording {
            sites,
            builtin_returns: vec![Came::Back(Value::str("0"))],
            watched: Some(x.clone()),
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!((stop, &*frame[4].repr()), (Stop::At(6), "[1]"), "{mode:?}");
        assert_eq!((map.repr(), holders(&xs)), ("{a: 5}".into(), 1), "{mode:?}");
        // This test's two, the one of `xs`, and R4's.
        assert_eq!(host.held_at_builtin, [4], "{mode:?}");
    }
}

/// `xs = m.a; x = xs[0]; m[k] = v; x`: the write may put `xs` out of its place, and `x` was
/// lent from in there.
#[test]
fn what_hangs_on_an_old_value_is_held_before_it_goes() {
    let (m, _) = of(vec![
        Instr::abc(Op::GETFIELD, 5, 0, 0),
        Instr::asbx(Op::LOADINT, 6, 0),
        Instr::abc(Op::GETINDEX, 4, 5, 6),
        write(1, 3),
    ]);
    let seen = profile_of(
        0,
        vec![
            (3, operands(TagSet::LIST, TagSet::INT)),
            (4, operands(TagSet::MAP, TagSet::STR)),
        ],
    );
    for mode in MODES {
        let x = list_of(ints(&[1]));
        let map = record(&[("a", list_of(vec![x.clone()]))]);
        let (code, rows) = load_from(&m, Rule::Every, mode, Some(&seen));
        let mut sites = vec![0; 10];
        sites[1] = found(shape_of(&map), 0);
        let mut frame = vec![map.clone(), Value::str("a"), Value::Null, Value::Int(5)];
        frame.resize(10, Value::Null);
        let mut host = Recording {
            sites,
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!((stop, &*frame[4].repr()), (Stop::At(5), "[1]"), "{mode:?}");
        assert_eq!(map.repr(), "{a: 5}", "{mode:?}");
        // This test's, and one for each register that has it still.
        assert_eq!(holders(&x), 1 + lies_in(&frame, &x), "{mode:?}");
        assert!(lies_in(&frame, &x) >= 1, "{mode:?}");
    }
}

/// `R1 = "a"`, behind `m[j] = v`, which says what `m` is.
fn a_map_and_a_key() -> [Instr; 2] {
    [write(2, 3), Instr::abx(Op::LOADK, 1, 0)]
}

/// `if not m.has(k) { m[k] = v }; m[k]`: the one way knows the place from the question, and the
/// other from the writing. So behind them nobody looks for it again.
#[test]
fn a_key_is_known_where_the_ways_meet() {
    let mut work: Vec<Instr> = a_map_and_a_key().into();
    work.extend([
        method(5, HAS, 0),
        Instr::asbx(Op::TEST, 5, 1),
        write(1, 3),
        read(4, 1),
    ]);
    let m = of(work);
    for mode in MODES {
        for is_there in [true, false] {
            let fields: &[(&str, Value)] = match is_there {
                true => &[("a", Value::Int(7))],
                false => &[("n", Value::Int(1))],
            };
            let map = record(fields);
            let args = [&map, &Value::Null, &Value::str("j"), &Value::Int(9)];
            let (stop, _, frame, keys) = ran(&m, mode, &args);
            let want = if is_there { "7" } else { "9" };
            assert_eq!((stop, &*frame[4].repr()), (Stop::At(7), want), "{mode:?}");
            if mode == Mode::Walked {
                let all = [(ByKey::Set, "j"), (ByKey::Has, "a"), (ByKey::Set, "a")];
                let all = if is_there { &all[..2] } else { &all[..] };
                assert_eq!(keys, asked(all));
            }
        }
    }
}

/// `if not m.has(k) { m[k] = v } else { x = m[k] }; m[k]`: each way knows what lies there, and it
/// isn't the same.
#[test]
fn what_lies_under_a_key_is_each_ways_own() {
    let mut work: Vec<Instr> = a_map_and_a_key().into();
    work.extend([
        method(5, HAS, 0),
        Instr::asbx(Op::TEST, 5, 2),
        write(1, 3),
        Instr::asbx(Op::JMP, 0, 1),
        read(6, 1),
        read(4, 1),
    ]);
    let m = of(work);
    for mode in MODES {
        for (field, want) in [("a", "7"), ("n", "9")] {
            let map = record(&[(field, Value::Int(7))]);
            let args = [&map, &Value::Null, &Value::str("j"), &Value::Int(9)];
            let (stop, _, frame, _) = ran(&m, mode, &args);
            assert_eq!((stop, &*frame[4].repr()), (Stop::At(9), want), "{mode:?}");
        }
    }
}

/// `is = m.has(k); if not v { m[k] = v }; m[k]`: only the way that wrote it is sure that the key
/// is there. On the other one the error is the bytecode's to raise.
#[test]
fn a_key_is_there_if_every_way_says_so() {
    let mut work: Vec<Instr> = a_map_and_a_key().into();
    work.extend([
        method(5, HAS, 0),
        Instr::asbx(Op::TEST, 3, 1),
        write(1, 3),
        read(4, 1),
    ]);
    let m = of(work);
    for mode in MODES {
        for (v, stops, want) in [(0, 7, "0"), (9, 6, "null")] {
            let map = record(&[("n", Value::Int(1))]);
            let args = [&map, &Value::Null, &Value::str("j"), &Value::Int(v)];
            let (stop, flags, frame, _) = ran(&m, mode, &args);
            let is = (stop, flags, &*frame[4].repr());
            assert_eq!(is, (Stop::At(stops), 0, want), "{mode:?}");
        }
    }
}

/// `if m.has(k) { x = 1 } else { x = m[k] }`: the answer is so on the one way, and not on the
/// other.
#[test]
fn an_answer_says_nothing_of_the_other_way() {
    let mut work: Vec<Instr> = a_map_and_a_key().into();
    work.extend([
        method(5, HAS, 0),
        Instr::asbx(Op::TEST, 5, 1),
        read(4, 1),
        read(6, 2),
    ]);
    let m = of(work);
    for mode in MODES {
        for (field, stops) in [("a", 7), ("n", 5)] {
            let map = record(&[(field, Value::Int(7))]);
            let args = [&map, &Value::Null, &Value::str("j"), &Value::Int(9)];
            let (stop, flags, ..) = ran(&m, mode, &args);
            assert_eq!((stop, flags), (Stop::At(stops), 0), "{mode:?} {field}");
        }
    }
}

/// `k = o.a; m[k]; m[k] = v; k = o.a; m[k]`: the write may give `m` a key, and what lies in `o`
/// stays known. So it's the same key, and looked for once. If `o` is `m` it isn't so: then the
/// write may have been one to `o.a`.
///
/// A body that holds what the runs met leaves in front of the write then, as at a guess that
/// failed. Any other goes on in its second version. Where no run came by the write nobody asks,
/// and the key is looked for twice.
#[test]
fn a_field_of_another_map_stays_what_it_is() {
    let get = |to: u8| Instr::abc(Op::GETFIELD, to, 1, 0);
    let (m, seen) = of(vec![get(5), read(7, 5), write(5, 3), get(6), read(4, 6)]);
    let mut passed_by = seen.clone();
    passed_by.functions[0].sites.retain(|site| site.pc != 3);
    let bodies = [
        ("what runs met", seen.clone(), true, 1),
        ("one that has lost", marked(seen, &[], &[], 1), false, 1),
        ("no run came by", passed_by, false, 2),
    ];
    for mode in MODES {
        for (which, seen, leaves, once) in &bodies {
            for (is_one, holds) in [(false, "n"), (true, "a"), (true, "n")] {
                let said = format!("{mode:?}, {which}: {is_one}, {holds}");
                let other = record(&[("n", Value::Int(1)), ("a", Value::str(holds))]);
                let map = match is_one {
                    true => other.clone(),
                    false => record(&[("n", Value::Int(1))]),
                };
                let (code, rows) = load_from(&m, Rule::Every, mode, Some(seen));
                let mut sites = vec![0; 10];
                for pc in [1, 4] {
                    sites[pc] = found(shape_of(&other), 1);
                }
                let mut host = Recording {
                    sites,
                    ..Recording::default()
                };
                // What is written is a key that the map has, so that `o.a` can name it.
                let mut frame = vec![map.clone(), other.clone(), Value::Null, Value::str("n")];
                frame.resize(10, Value::Null);
                let was = map.repr();
                LOOKED_FOR.with_borrow_mut(Vec::clear);
                let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                let keys = LOOKED_FOR.with_borrow(Clone::clone);
                let on_a_guess = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
                if is_one && *leaves {
                    let is = (stop, on_a_guess, map.repr());
                    assert_eq!(is, (Stop::At(3), true, was), "{said}");
                    continue;
                }
                // `m.a = "n"` makes `o.a` the text "n", and under that is 1.
                let want = if is_one && holds == "a" { "1" } else { "\"n\"" };
                let is = (stop, on_a_guess, frame[4].repr());
                assert_eq!(is, (Stop::At(6), false, want.to_string()), "{said}");
                if mode == Mode::Walked {
                    let twice = if is_one { 2 } else { *once };
                    assert_eq!(keys.len(), twice, "{said}: {keys:?}");
                }
            }
        }
    }
}
