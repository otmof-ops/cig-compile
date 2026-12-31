// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A map gets a field that it hasn't got. The body puts the value behind the last one by itself:
//! where the place in the code has met such a map, and where the map was made in the same body.
//! The runtime does it where there is no room, and where nobody knows which shape the map has
//! then.

use super::*;
use cigscript::shape::{Entries, EMPTY, FIRST};

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// What the place of a write knows of maps with `names`: it gave them the last of these.
fn gave(names: &[&str]) -> u64 {
    let of = |names: &[&str]| shape_of(&map_of(names, 0));
    let (last, entry) = (names.len() - 1, cig_native::block::ENTRY);
    let from = of(&names[..last]);
    cig_native::layout::field_cell(of(names), (last * entry) as u16, from as u16)
}

/// A map with these keys and `1` under the first, `2` under the next and so on, its values in its
/// own block, with room for so many more.
fn map_of(names: &[&str], more: usize) -> Value {
    let mut entries = Entries::with_capacity(names.len() + more);
    for (n, name) in (1..).zip(names) {
        entries.add_field(*name, Value::Int(n));
    }
    Value::record(entries)
}

fn room(map: &Value) -> usize {
    let Value::Map(map) = map else {
        panic!("not a map: {}", map.repr())
    };
    map.borrow().row().capacity()
}

/// `fn(m, v) { m.y = v; return [m.y, m.x] }`.
fn gets() -> Module {
    let mut f = function(
        5,
        2,
        vec![
            Instr::abc(Op::SETFIELD, 0, 1, 1),
            Instr::abc(Op::GETFIELD, 2, 0, 1),
            Instr::abc(Op::GETFIELD, 3, 0, 0),
            Instr::abc(Op::LISTOF, 4, 0, 0),
            Instr::abc(Op::RET, 4, 0, 0),
        ],
    );
    f.constants = ["x", "y"].map(|k| Constant::Str(k.into())).to_vec();
    f.lists = vec![vec![Operand::Reg(2), Operand::Reg(3)]];
    module(f)
}

#[test]
fn a_field_that_a_map_hasnt_got_goes_behind_its_last_one() {
    for mode in MODES {
        let (code, rows) = load(&gets(), Rule::Every, mode);
        let two = shape_of(&map_of(&["x", "y"], 0));
        let known = vec![gave(&["x", "y"]), found(two, 1), found(two, 0)];
        // With its values in its own block, and elsewhere.
        for m in [map_of(&["x"], 1), record(&[("x", Value::Int(1))])] {
            let had = room(&m);
            assert!(had > 1);
            let v = list_of(ints(&[7]));
            let mut frame = vec![m.clone(), v.clone(), Value::Null, Value::Null, Value::Null];
            let mut host = Recording {
                sites: known.clone(),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(4), "{mode:?}");
            assert_eq!(host.quick_calls, [0; 0], "{mode:?}: nobody was asked");
            assert_eq!(m.repr(), "{x: 1, y: [7]}", "{mode:?}");
            assert_eq!((shape_of(&m), room(&m)), (two, had), "{mode:?}");
            assert_eq!(frame[4].repr(), "[[7], 1]", "{mode:?}");
            // The value is held here, by the map and by the list.
            drop(frame);
            assert_eq!(holders(&v), 2, "{mode:?}");
        }
        // Without room, with another key, or of a shape that the place hasn't met: then it's the
        // runtime's. So it is where the place knows of no older shape.
        let three = shape_of(&map_of(&["x", "z", "y"], 0));
        let other = found(three, 2);
        for (m, site) in [
            (map_of(&["x"], 0), known[0]),
            (map_of(&["x", "z"], 1), known[0]),
            (map_of(&["x"], 1), other),
            (map_of(&["x"], 1), 0),
        ] {
            let mut frame = vec![
                m.clone(),
                Value::Int(9),
                Value::Null,
                Value::Null,
                Value::Null,
            ];
            let mut host = Recording {
                sites: vec![site, 0, 0],
                quick_returns: vec![(1, None)],
                quick_adds: Some((0, 0, "y")),
                ..Recording::default()
            };
            enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(host.quick_calls.first(), Some(&0), "{mode:?} {}", m.repr());
            assert_eq!(
                field(&m, "y"),
                "0",
                "{mode:?}: as the test's runtime writes it"
            );
        }
    }
}

/// `fn(m, n, v) { a = m.x; b = n.x; m.y = v; return [a, b, n.y, n.x] }`: what was known of `n` is
/// old where both are one map.
#[test]
fn a_map_that_gets_a_field_may_have_a_second_name() {
    let mut f = function(
        8,
        3,
        vec![
            Instr::abc(Op::GETFIELD, 3, 0, 0),
            Instr::abc(Op::GETFIELD, 4, 1, 0),
            Instr::abc(Op::SETFIELD, 0, 1, 2),
            Instr::abc(Op::GETFIELD, 5, 1, 1),
            Instr::abc(Op::GETFIELD, 6, 1, 0),
            Instr::abc(Op::LISTOF, 7, 0, 0),
            Instr::abc(Op::RET, 7, 0, 0),
        ],
    );
    f.constants = ["x", "y"].map(|k| Constant::Str(k.into())).to_vec();
    f.lists = vec![[3, 4, 5, 6].map(Operand::Reg).to_vec()];
    let (one, two) = (map_of(&["x"], 0), map_of(&["x", "y"], 0));
    let (one, two) = (shape_of(&one), shape_of(&two));
    for mode in MODES {
        let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
        for is_one in [false, true] {
            let m = map_of(&["x"], 3);
            let n = if is_one {
                m.clone()
            } else {
                map_of(&["x", "y"], 0)
            };
            let of_n = if is_one { one } else { two };
            let mut frame = vec![m.clone(), n, Value::Int(9)];
            frame.resize(8, Value::Null);
            let mut host = Recording {
                sites: vec![
                    found(one, 0),
                    found(of_n, 0),
                    gave(&["x", "y"]),
                    found(two, 1),
                    found(two, 0),
                ],
                quick_returns: vec![(1, None)],
                quick_adds: Some((2, 0, "y")),
                ..Recording::default()
            };
            enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(host.quick_calls.first(), is_one.then_some(&2), "{mode:?}");
            let y = if is_one { "0" } else { "9" };
            assert_eq!(field(&m, "y"), y, "{mode:?} {is_one}");
        }
    }
}

/// Row and all, what the table says for maps of `shape` at this place: `whose` row it is, and the
/// cell in it.
fn in_the_table(place: &u64, shape: u32, (whose, cell): (u64, u64)) -> Vec<u64> {
    let mut ways = vec![0; 2 * WAYS];
    let row = way_at(shape, std::ptr::from_ref(place) as u64) / 8;
    (ways[row], ways[row + 1]) = (whose, cell);
    ways
}

/// A place that has met other maps since finds what becomes of this one in the table, if the row is
/// its own and says so of this shape.
#[test]
fn what_becomes_of_a_map_that_was_met_before_is_in_the_table() {
    let one = shape_of(&map_of(&["x"], 0));
    let two = shape_of(&map_of(&["x", "y"], 0));
    let (this, other) = (gave(&["x", "y"]), gave(&["z", "y"]));
    for mode in MODES {
        let (code, rows) = load(&gets(), Rule::Every, mode);
        for (off_by, cell, is_known) in [(0, this, true), (8, this, false), (0, other, false)] {
            let m = map_of(&["x"], 1);
            let mut frame = vec![m.clone(), Value::Int(9)];
            frame.resize(5, Value::Null);
            // (As many as the test's runtime wants, or it would put them elsewhere.)
            let mut sites = vec![0; 256];
            sites[..3].copy_from_slice(&[other, found(two, 1), found(two, 0)]);
            let mut host = Recording {
                sites,
                quick_returns: vec![(1, None)],
                quick_adds: Some((0, 0, "y")),
                ..Recording::default()
            };
            let whose = std::ptr::from_ref(&host.sites[0]) as u64 + off_by;
            host.ways = in_the_table(&host.sites[0], one, (whose, cell));
            enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let said = format!("{mode:?} {off_by} {cell:x}");
            assert_eq!(
                host.quick_calls.first(),
                (!is_known).then_some(&0),
                "{said}"
            );
            assert_eq!(field(&m, "y"), if is_known { "9" } else { "0" }, "{said}");
        }
    }
}

/// `fn(a, b) { o = {x: a}; f(o, b); return o }` and `f(m, v) { m.y = v }`, which is written in the
/// call's place. The map was made outside of `f`, and other callers give `f` other maps: the cell
/// is that of all of them.
#[test]
fn a_function_in_place_is_given_maps_by_others_too() {
    let mut main = function(
        6,
        2,
        vec![
            Instr::abc(Op::MAPOF, 2, 0, 0),
            Instr::abc(Op::MOV, 4, 2, 0),
            Instr::abc(Op::MOV, 5, 1, 0),
            Instr::abc(Op::CALLF, 3, 2, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    main.constants = vec![Constant::Str("x".into())];
    main.lists = vec![vec![Operand::Const(0), Operand::Reg(0)]];
    let gives = vec![
        Instr::abc(Op::SETFIELD, 0, 0, 1),
        Instr::abc(Op::MOV, 2, 1, 0),
    ];
    main.children = vec![small(gives, vec![Constant::Str("y".into())])];
    main.callees = vec![1];
    let one = shape_of(&map_of(&["x"], 0));
    let (this, other) = (gave(&["x", "y"]), gave(&["z", "y"]));
    for mode in MODES {
        let (code, rows) = load(&module(main.clone()), Rule::Every, mode);
        assert_eq!(rows[0].calls.len(), 1, "{mode:?}");
        for (last, off_by, cell, is_known) in [
            (this, 0, 0, true),
            (other, 0, this, true),
            (other, 8, this, false),
            (other, 0, other, false),
        ] {
            let mut frame = vec![Value::Int(1), Value::Int(9)];
            frame.resize(6, Value::Null);
            let mut host = Recording {
                sites: vec![u64::from(one), 0, 0, 0, 0],
                placed: vec![vec![0, last, 0, 0]],
                quick_returns: vec![(1, None)],
                quick_adds: Some((1, 4, "y")),
                ..Recording::default()
            };
            let whose = std::ptr::from_ref(&host.placed[0][1]) as u64 + off_by;
            host.ways = in_the_table(&host.placed[0][1], one, (whose, cell));
            enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let said = format!("{mode:?} {last:x} {off_by} {cell:x}");
            assert_eq!(
                host.quick_calls.first(),
                (!is_known).then_some(&1),
                "{said}"
            );
            assert_eq!(
                field(&frame[2], "y"),
                if is_known { "9" } else { "0" },
                "{said}"
            );
        }
    }
}

/// `fn(m, i) { o = {}; o.x = 1; l = [m, o]; p = l[i]; t = p.x; o.y = 1; p.z = t; return o }`: `p`
/// may be the map that was made here, and the code knows what shape `p` had before that one got its
/// second field.
#[test]
fn a_map_that_was_made_here_may_come_back_out_of_a_list() {
    let mut f = function(
        7,
        2,
        vec![
            Instr::abc(Op::NEWMAP, 2, 0, 0),
            Instr::asbx(Op::LOADINT, 3, 1),
            Instr::abc(Op::SETFIELD, 2, 0, 3),
            Instr::abc(Op::LISTOF, 4, 0, 0),
            Instr::abc(Op::GETINDEX, 5, 4, 1),
            Instr::abc(Op::GETFIELD, 6, 5, 0),
            Instr::abc(Op::SETFIELD, 2, 1, 3),
            Instr::abc(Op::SETFIELD, 5, 2, 6),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    f.constants = NAMES[..3]
        .iter()
        .map(|k| Constant::Str((*k).into()))
        .collect();
    f.lists = vec![[0, 2].map(Operand::Reg).to_vec()];
    let one = shape_of(&map_of(&["x"], 0));
    for mode in MODES {
        let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
        for is_one in [false, true] {
            let m = map_of(&["x"], 3);
            let mut frame = vec![m.clone(), Value::Int(i64::from(is_one))];
            frame.resize(7, Value::Null);
            let mut host = Recording {
                sites: vec![0; 9],
                quick_returns: vec![(1, None)],
                quick_adds: Some((7, 5, "z")),
                ..Recording::default()
            };
            host.sites[2] = gave(&["x"]);
            host.sites[5] = found(one, 0);
            host.sites[6] = gave(&["x", "y"]);
            host.sites[7] = gave(&["x", "z"]);
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let said = format!("{mode:?} {is_one}");
            assert_eq!(stop, Stop::At(8), "{said}");
            // The place of the last write knows what becomes of `{x}`, and `o` has a `y` by then.
            assert_eq!(host.quick_calls.first(), is_one.then_some(&7), "{said}");
            let (o, other) = match is_one {
                true => ("{x: 1, y: 1, z: 0}", "{x: 1}"),
                false => ("{x: 1, y: 1}", "{x: 1, z: 1}"),
            };
            assert_eq!(
                (frame[2].repr(), m.repr()),
                (o.into(), other.into()),
                "{said}"
            );
        }
    }
}

/// `fn(a, b) { o = {}; o.x = a; o.y = b; o.z = 3; ...; o.x = b; return o }`, with so many fields.
fn makes(many: usize) -> Module {
    let mut code = vec![Instr::abc(Op::NEWMAP, 2, 0, 0)];
    code.push(Instr::asbx(Op::LOADINT, 3, 3));
    for n in 0..many as u8 {
        code.push(Instr::abc(Op::SETFIELD, 2, n, n.min(2) + u8::from(n >= 2)));
    }
    code.push(Instr::abc(Op::SETFIELD, 2, 0, 1));
    code.push(Instr::abc(Op::RET, 2, 0, 0));
    let mut f = function(4, 2, code);
    f.constants = NAMES[..many]
        .iter()
        .map(|k| Constant::Str((*k).into()))
        .collect();
    module(f)
}

const NAMES: [&str; 9] = ["x", "y", "z", "a", "b", "c", "d", "e", "f"];

/// The body knows every key of a map that it made. It asks for a block with room for the fields
/// that follow, and puts one behind the other.
#[test]
fn a_map_that_is_made_here_gets_its_fields_without_a_question() {
    for mode in MODES {
        for many in [1, 3, FIRST, 5, 9] {
            let (code, rows) = load(&makes(many), Rule::Every, mode);
            let mut sites = vec![0, 0];
            sites.extend((1..=many).map(|n| gave(&NAMES[..n])));
            sites.extend([found(shape_of(&map_of(&NAMES[..many], 0)), 0), 0]);
            let (a, b) = (list_of(ints(&[1])), list_of(ints(&[2])));
            let mut frame = vec![a.clone(), b.clone(), Value::Null, Value::Null];
            MAP_ROOMS.with_borrow_mut(Vec::clear);
            let mut host = Recording {
                sites: sites.clone(),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let said = format!("{mode:?} {many}");
            assert_eq!(stop, Stop::At(many as u32 + 3), "{said}");
            assert_eq!(host.quick_calls, [0; 0], "{said}: nobody was asked");
            let rooms = MAP_ROOMS.with_borrow(Clone::clone);
            assert_eq!(rooms, [many.max(FIRST) as u32], "{said}");
            let mut wants = vec!["x: [2]"];
            wants.extend([
                "y: [2]", "z: 3", "a: 3", "b: 3", "c: 3", "d: 3", "e: 3", "f: 3",
            ]);
            let wants = format!("{{{}}}", wants[..many].join(", "));
            assert_eq!(frame[2].repr(), wants, "{said}");
            assert_eq!(shape_of(&frame[2]), shape_of(&map_of(&NAMES[..many], 0)));
            // The first `x` is held by nobody but this test and maybe its register.
            drop(frame);
            assert_eq!((holders(&a), holders(&b)), (1, 1), "{said}");
            // Whichever write doesn't know the shape yet has the runtime do it, and so does one that
            // knows what becomes of another shape.
            for (unknown, name) in NAMES.iter().enumerate().take(many) {
                for site in [0, gave(&["other", name])] {
                    let mut frame = vec![a.clone(), b.clone(), Value::Null, Value::Null];
                    let mut host = Recording {
                        sites: sites.clone(),
                        quick_returns: vec![(1, None)],
                        quick_adds: Some((unknown as u32 + 2, 2, *name)),
                        ..Recording::default()
                    };
                    host.sites[unknown + 2] = site;
                    enter(&code, &rows, 0, &mut frame, 100, &mut host);
                    let asked = host.quick_calls.first().copied();
                    assert_eq!(asked, Some(unknown as u32 + 2), "{said} {name} {site:x}");
                    assert_ne!(field(&frame[2], name), "none", "{said} {name} {site:x}");
                }
            }
        }
    }
}

/// A literal's map gets room for the field behind it as well, but for the first one: that is the
/// runtime's to make. So the body looks whether there is room.
#[test]
fn a_literals_map_has_room_for_the_field_behind_it() {
    // `fn(a) { o = {x: a}; o.y = 3; return o }`.
    let mut f = function(
        3,
        1,
        vec![
            Instr::abc(Op::MAPOF, 1, 0, 0),
            Instr::asbx(Op::LOADINT, 2, 3),
            Instr::abc(Op::SETFIELD, 1, 1, 2),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.constants = ["x", "y"].map(|k| Constant::Str(k.into())).to_vec();
    f.lists = vec![vec![Operand::Const(0), Operand::Reg(0)]];
    let one = shape_of(&map_of(&["x"], 0));
    for mode in MODES {
        let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
        for is_first in [false, true] {
            let mut frame = vec![Value::Int(1), Value::Null, Value::Null];
            MAP_ROOMS.with_borrow_mut(Vec::clear);
            let mut host = Recording {
                sites: vec![
                    if is_first { 0 } else { u64::from(one) },
                    0,
                    gave(&["x", "y"]),
                ],
                quick_returns: match is_first {
                    true => vec![(1, Some((1, map_of(&["x"], 0)))), (1, None)],
                    false => Vec::new(),
                },
                quick_adds: Some((2, 1, "y")),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(3), "{mode:?} {is_first}");
            let (asked, rooms, y) = match is_first {
                true => (vec![0, 2], vec![], "0"),
                false => (vec![], vec![2], "3"),
            };
            assert_eq!(host.quick_calls, asked, "{mode:?} {is_first}");
            assert_eq!(
                MAP_ROOMS.with_borrow(Clone::clone),
                rooms,
                "{mode:?} {is_first}"
            );
            assert_eq!(field(&frame[1], "y"), y, "{mode:?} {is_first}");
        }
    }
}

/// `s = 0; for k in 0..3 { o = {}; o.x = k; o.y = s; s = s + k * 2 / 2 }; return [s, o]`. The loop
/// takes the quotient for a float and loses that bet at the end of its first turn. The version that
/// it goes on in gives its objects their fields as well.
#[test]
fn a_loop_that_lost_its_bet_still_gives_fields() {
    let mut f = function(
        10,
        0,
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::asbx(Op::LOADINT, 4, 3),
            Instr::asbx(Op::LOADINT, 5, 1),
            Instr::asbx(Op::FORPREP, 3, 8),
            steps(1, 1),
            Instr::abc(Op::NEWMAP, 8, 0, 0),
            Instr::abc(Op::SETFIELD, 8, 1, 6),
            Instr::abc(Op::SETFIELD, 8, 2, 2),
            Instr::abc(Op::MULK, 7, 6, 0),
            Instr::abc(Op::DIVK, 7, 7, 0),
            Instr::abc(Op::ADD, 2, 2, 7),
            Instr::asbx(Op::FORLOOP, 3, -8),
            Instr::abc(Op::LISTOF, 9, 0, 0),
            Instr::abc(Op::RET, 9, 0, 0),
        ],
    );
    f.constants = vec![Constant::Int(2)];
    let names = ["x", "y"].map(|k| Constant::Str(k.into()));
    f.constants.extend(names);
    f.lists = vec![[2, 8].map(Operand::Reg).to_vec()];
    for mode in MODES {
        let (code, rows) = load(&module(f.clone()), Rule::Every, mode);
        let mut frame = vec![Value::Null; 10];
        let mut sites = vec![0; 15];
        (sites[7], sites[8]) = (gave(&["x"]), gave(&["x", "y"]));
        let mut host = Recording {
            sites,
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(14), "{mode:?}");
        assert_eq!(frame[9].repr(), "[3, {x: 2, y: 1}]", "{mode:?}");
        super::called::was_left_alone(&host, &format!("{mode:?}"));
    }
}

/// The place that gives an empty map its first field knows the shape that maps without a key have.
#[test]
fn the_shape_of_no_key_is_one_too() {
    assert_eq!(gave(&["x"]) as u16, EMPTY as u16);
}
