// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A value that goes from one place to another takes its holder along. Wherever the body leaves
//! between the two halves of that, each place that has the value has a holder of its own.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `m[0]; was = l[i]; l[i] = l[j]; x = m[k]; l[j] = was; return x`, with `l`, `i`, `j`, `k` and `m` in
/// the first five registers, `was` in `R5` and `x` in `R7`. Behind the first line `m` is known to be
/// a list, and all that can happen between the halves is that it has no such item.
fn swap() -> Module {
    module(function(
        8,
        5,
        vec![
            Instr::asbx(Op::LOADINT, 7, 0),
            Instr::abc(Op::GETINDEX, 7, 4, 7),
            Instr::abc(Op::GETINDEX, 5, 0, 1),
            Instr::abc(Op::GETINDEX, 6, 0, 2),
            Instr::abc(Op::SETINDEX, 0, 1, 6),
            Instr::abc(Op::GETINDEX, 7, 4, 3),
            Instr::abc(Op::SETINDEX, 0, 2, 5),
            Instr::abc(Op::RET, 7, 0, 0),
        ],
    ))
}

const BETWEEN: u32 = 5;
const END: u32 = 7;

/// A list, a map and a text that nobody else has.
fn three() -> [Value; 3] {
    [
        list_of(ints(&[1])),
        whole(&record(&[("v", Value::Int(2))])),
        Value::str("a text of its own"),
    ]
}

/// How many hold each of these beside the test itself.
fn held(all: &[Value]) -> Vec<usize> {
    all.iter().map(|v| holders(v) - 1).collect()
}

/// The two items change places, also where they are one. If there's no `m[k]` the body leaves
/// between the halves: the first place has the second item too by then, and `was` has the first.
#[test]
fn wherever_the_body_leaves_each_place_has_a_holder() {
    let m = swap();
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (i, j) in [(0, 1), (1, 2), (2, 0), (0, 0), (2, 2)] {
            for k in [0, 9] {
                let said = format!("{mode:?} {i} {j} {k}");
                let own = three();
                let l = list_of(own.to_vec());
                let mut frame = vec![Value::Null; 8];
                (frame[0], frame[4]) = (l.clone(), list_of(ints(&[7])));
                for (r, n) in [(1, i), (2, j), (3, k)] {
                    frame[r] = Value::Int(n);
                }
                let mut host = Recording::default();
                let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                super::called::was_left_alone(&host, &said);
                let (a, b) = (i as usize, j as usize);
                let mut want = own.each_ref().map(Value::repr);
                let mut has = [1; 3];
                if k == 0 {
                    assert_eq!((is, frame[7].repr()), (Stop::At(END), "7".into()), "{said}");
                    want.swap(a, b);
                } else {
                    assert_eq!(is, Stop::At(BETWEEN), "{said}");
                    assert_eq!(frame[5].repr(), own[a].repr(), "{said}");
                    want[a] = own[b].repr();
                    has[b] += 1;
                }
                assert_eq!(elements(&l), want, "{said}");
                assert_eq!(held(&own), has, "{said}");
                drop(frame);
                drop(l);
                assert_eq!(
                    held(&own),
                    [0; 3],
                    "{said}: something has a holder too many"
                );
            }
        }
    }
}

/// Between the halves the runtime reads a field, whose site knows no shape yet. Everything has a holder
/// and lies in its place for as long, and behind that nothing of it is left there.
#[test]
fn what_was_put_down_for_the_runtime_is_taken_up_again() {
    let mut f = function(
        8,
        5,
        vec![
            Instr::abc(Op::GETINDEX, 5, 0, 1),
            Instr::abc(Op::GETINDEX, 6, 0, 2),
            Instr::abc(Op::SETINDEX, 0, 1, 6),
            Instr::abc(Op::GETFIELD, 7, 4, 0),
            Instr::abc(Op::SETINDEX, 0, 2, 5),
            Instr::abc(Op::RET, 7, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("v".into())];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let own = three();
        let l = list_of(own.to_vec());
        let record = whole(&record(&[("v", Value::Int(7))]));
        let mut frame = vec![l.clone(), Value::Int(0), Value::Int(1), Value::Null, record];
        frame.resize(8, Value::Null);
        let mut host = Recording {
            quick_returns: vec![(1, Some((7, Value::Int(7))))],
            ..Recording::default()
        };
        let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        let ran = (is, frame[7].repr(), host.quick_calls);
        assert_eq!(ran, (Stop::At(5), "7".into(), vec![3]), "{mode:?}");
        assert_eq!(host.quick_frames[0][5], own[0].repr(), "{mode:?}");
        assert_eq!(frame[5].repr(), "null", "{mode:?}: it has moved on");
        drop(frame);
        assert_eq!(held(&own), [1; 3], "{mode:?}");
    }
}

/// Nobody asks how many hold a value that only changes places: the body does the same where the
/// answer is wrong. (Whoever let go of one would find it to be the last, and it would be gone.)
#[test]
fn nobody_asks_how_many_hold_what_moves() {
    let m = swap();
    for mode in [Mode::Walked] {
        let (code, rows) = load(&m, Rule::Every, mode);
        let own = three();
        let l = list_of(own.to_vec());
        let mut frame = vec![Value::Null; 8];
        (frame[0], frame[4]) = (l.clone(), list_of(ints(&[7])));
        for (r, n) in [(1, 0), (2, 1), (3, 0)] {
            frame[r] = Value::Int(n);
        }
        // One is all that says it holds each, and there are the list and the test.
        let counts: Vec<*mut i64> = own.iter().map(count_of).collect();
        for at in &counts {
            // SAFETY: the word lies in a block that `own` holds, and nobody else runs.
            unsafe { **at -= 1 };
        }
        let mut host = Recording::default();
        let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(is, Stop::At(END), "{mode:?}");
        for at in &counts {
            // SAFETY: as above.
            assert_eq!(unsafe { **at }, 1, "{mode:?}");
            // SAFETY: as above.
            unsafe { **at += 1 };
        }
        assert_eq!(
            elements(&l)[..2],
            [own[1].repr(), own[0].repr()],
            "{mode:?}"
        );
    }
}

/// Where the block of `v` says how many hold it.
fn count_of(v: &Value) -> *mut i64 {
    // SAFETY: a value that owns memory has the address of its block behind its tag, and the count is
    // the block's first word ([`cig_native::block::COUNT`]).
    let words = unsafe { std::ptr::from_ref(v).cast::<[usize; 2]>().read() };
    (words[1] + cig_native::block::COUNT) as *mut i64
}

/// `was = [k]; was = l[i]; other = was; l[i] = y; return [was, other]`: a list with `k` waits in the
/// place that `was` gets, and goes there. The two registers have one holder between them until the
/// list of the two is made. Without the first line nothing waits there.
#[test]
fn two_registers_have_what_the_place_had() {
    for has_older in [false, true] {
        let first = match has_older {
            true => Instr::abc(Op::LISTOF, 5, 1, 0),
            false => Instr::abc(Op::NOP, 0, 0, 0),
        };
        let mut f = function(
            8,
            4,
            vec![
                first,
                Instr::abc(Op::GETINDEX, 5, 0, 1),
                Instr::abc(Op::MOV, 6, 5, 0),
                Instr::abc(Op::SETINDEX, 0, 1, 2),
                Instr::abc(Op::LISTOF, 7, 0, 0),
                Instr::abc(Op::RET, 7, 0, 0),
            ],
        );
        f.lists = vec![
            vec![Operand::Reg(5), Operand::Reg(6)],
            vec![Operand::Reg(3)],
        ];
        let m = module(f);
        for mode in MODES {
            let (code, rows) = load(&m, Rule::Every, mode);
            let said = format!("{mode:?} {has_older}");
            let own = three();
            let (new, k) = (list_of(ints(&[3])), list_of(ints(&[4])));
            let l = list_of(own.to_vec());
            let mut frame = vec![l.clone(), Value::Int(1), new.clone(), k.clone()];
            frame.resize(8, Value::Null);
            let mut host = Recording::default();
            let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(is, Stop::At(5), "{said}");
            assert_eq!(frame[7].repr(), "[{v: 2}, {v: 2}]", "{said}");
            assert_eq!(elements(&l)[1], "[3]", "{said}");
            drop(frame);
            // The test has them all, and the list has two of the three and `new`.
            assert_eq!(held(&own), [1, 0, 1], "{said}");
            assert_eq!((holders(&k), holders(&new)), (1, 2), "{said}");
        }
    }
}

/// `r = [n]; same = r; l[i] = same`: the list that is made goes to its place by way of two registers,
/// and nobody else has it behind that.
#[test]
fn what_is_made_goes_to_its_place_by_way_of_two_registers() {
    let mut f = function(
        6,
        3,
        vec![
            Instr::abc(Op::GETINDEX, 5, 0, 1),
            Instr::abc(Op::LISTOF, 3, 0, 0),
            Instr::abc(Op::MOV, 4, 3, 0),
            Instr::abc(Op::SETINDEX, 0, 1, 4),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    f.lists = vec![vec![Operand::Reg(2)]];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let own = three();
        let l = list_of(own.to_vec());
        let mut frame = vec![Value::Null; 6];
        (frame[0], frame[1], frame[2]) = (l.clone(), Value::Int(0), Value::Int(8));
        let mut host = Recording::default();
        let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(
            (is, frame[5].repr()),
            (Stop::At(4), "[1]".into()),
            "{mode:?}"
        );
        drop(frame);
        assert_eq!(held(&own), [0, 1, 1], "{mode:?}");
        let Value::List(items) = &l else { panic!() };
        assert_eq!(holders(&items.borrow()[0]), 1, "{mode:?}");
        assert_eq!(items.borrow()[0].repr(), "[8]", "{mode:?}");
    }
}

/// `was = l[i]; inside = was[0]; l[i] = y; was = 0; return inside[0]`: the item goes with `was`, which has
/// its holder by then, and what `inside` was lent out of it stays. So the body goes on to its end.
#[test]
fn what_was_lent_from_inside_of_it_stays() {
    let m = module(function(
        7,
        4,
        vec![
            Instr::abc(Op::GETINDEX, 4, 0, 1),
            Instr::abc(Op::GETINDEX, 5, 4, 3),
            Instr::abc(Op::SETINDEX, 0, 1, 2),
            Instr::asbx(Op::LOADINT, 4, 0),
            Instr::abc(Op::GETINDEX, 6, 5, 3),
            Instr::abc(Op::RET, 6, 0, 0),
        ],
    ));
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let inside = list_of(ints(&[5]));
        let l = list_of(vec![list_of(vec![inside.clone()])]);
        let mut frame = vec![l.clone(), Value::Int(0), Value::Int(8), Value::Int(0)];
        frame.resize(7, Value::Null);
        let mut host = Recording::default();
        let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!((is, frame[6].repr()), (Stop::At(5), "5".into()), "{mode:?}");
        drop(frame);
        assert_eq!(
            (elements(&l)[0].as_str(), holders(&inside)),
            ("8", 1),
            "{mode:?}"
        );
    }
}

/// `row = l[i]; inside = row.v; keep.w; if rare { keep.w = row; snuff keep.w }; l[i] = 8; snuff inside[0]`.
/// On the way that is seldom taken `row` was read out of `keep` as well. On the other one `inside` hangs on
/// what goes from `l`, and has its holder by then. So the body goes on to its end, whichever of the two
/// ways the code has first.
#[test]
fn what_was_lent_from_inside_stays_whatever_another_way_has_read() {
    let rare = [
        Instr::abc(Op::SETFIELD, 4, 1, 6),
        Instr::abc(Op::GETFIELD, 8, 4, 1),
        Instr::abc(Op::RET, 8, 0, 0),
    ];
    let usual = [
        Instr::abc(Op::SETINDEX, 0, 1, 2),
        Instr::abc(Op::GETINDEX, 8, 7, 3),
        Instr::abc(Op::RET, 8, 0, 0),
    ];
    for mode in MODES {
        for (test, first, other, end) in [(Op::TESTN, rare, usual, 9), (Op::TEST, usual, rare, 6)] {
            let mut code = vec![
                Instr::abc(Op::GETINDEX, 6, 0, 1),
                Instr::abc(Op::GETFIELD, 7, 6, 0),
                Instr::abc(Op::GETFIELD, 8, 4, 1),
                Instr::asbx(test, 5, 3),
            ];
            code.extend(first);
            code.extend(other);
            let mut f = function(9, 6, code);
            f.constants = ["v", "w"].map(|s| Constant::Str(s.into())).to_vec();
            let (code, rows) = load(&module(f), Rule::Every, mode);
            // (Nobody else has the list, or the body wouldn't have to hold it in time.)
            let row = record(&[("v", list_of(ints(&[5])))]);
            let keep = record(&[("w", Value::Null)]);
            let mut sites = vec![found(shape_of(&keep), 0); 256];
            sites[1] = found(shape_of(&row), 0);
            let mut frame = vec![list_of(vec![row])];
            frame.extend([0, 8, 0].map(Value::Int));
            frame.extend([keep, Value::bool(false)]);
            frame.resize(9, Value::Null);
            let mut host = Recording {
                sites,
                ..Recording::default()
            };
            let (is, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let gave = (is, frame[8].repr());
            assert_eq!(gave, (Stop::At(end), "5".into()), "{mode:?} {test:?}");
        }
    }
}

/// The picture knows 256 items at the most, and forgets the first one for the next. `l[1] = 0; x = l[0]`,
/// 250 items of `m`, `l[1] = x`, six more, `l[0] = y`: where the second half comes nobody knows any more
/// that `l[0]` is what `x` waits for. So it's counted in front of that, and the old value goes like any
/// other.
#[test]
fn the_old_place_is_forgotten_between_the_halves() {
    let read = |k: i16| {
        [
            Instr::asbx(Op::LOADINT, 6, k),
            Instr::abc(Op::GETINDEX, 7, 1, 6),
        ]
    };
    let mut code = vec![
        Instr::asbx(Op::LOADINT, 3, 0),
        Instr::asbx(Op::LOADINT, 4, 1),
        Instr::abc(Op::SETINDEX, 0, 4, 3),
        Instr::abc(Op::GETINDEX, 5, 0, 3),
    ];
    code.extend((0..250).flat_map(read));
    code.push(Instr::abc(Op::SETINDEX, 0, 4, 5));
    code.extend((250..256).flat_map(read));
    code.push(Instr::abc(Op::SETINDEX, 0, 3, 2));
    code.push(Instr::abc(Op::RET, 7, 0, 0));
    let end = code.len() as u32 - 1;
    let m = module(function(8, 3, code));
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let moves = list_of(ints(&[5]));
        let l = list_of(vec![moves.clone(), Value::Null]);
        let many: Vec<i64> = (0..256).collect();
        let mut frame = vec![l.clone(), list_of(ints(&many)), Value::Int(8)];
        frame.resize(8, Value::Null);
        let mut host = Recording::default();
        let (is, _) = enter(&code, &rows, 0, &mut frame, 1000, &mut host);
        assert_eq!(
            (is, frame[7].repr()),
            (Stop::At(end), "255".into()),
            "{mode:?}"
        );
        drop(frame);
        let has = elements(&l).join(" ");
        assert_eq!((has, holders(&moves)), ("8 [5]".into(), 2), "{mode:?}");
    }
}
