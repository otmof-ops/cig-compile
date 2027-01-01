// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! `[x].repeat(n)`: the list that a literal made for it is made longer where it lies, and
//! the runtime runs the instruction where that can't be. The tests' host gives a list that
//! it made longer another address each time, as the runtime may.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

fn callm(r: u8) -> Instr {
    Instr::abc(Op::CALLM, r, 0, 1)
}

fn listof(r: u8, list: u8) -> Instr {
    Instr::abc(Op::LISTOF, r, list, 0)
}

fn copy(to: u8, from: u8) -> Instr {
    Instr::abc(Op::MOV, to, from, 0)
}

fn number(r: u8, n: i16) -> Instr {
    Instr::asbx(Op::LOADINT, r, n)
}

/// `fn(x, n)` with eight registers and these lists of them.
fn of(instrs: Vec<Instr>, lists: &[&[u8]]) -> Module {
    let mut f = function(8, 2, instrs);
    f.constants = vec![Constant::Str("repeat".into())];
    let list = |list: &&[u8]| list.iter().map(|r| Operand::Reg(u16::from(*r))).collect();
    f.lists = lists.iter().map(list).collect();
    module(f)
}

/// The function's frame when it has run, where it stopped, and which instructions the
/// runtime was asked to run: each answers as `quick` says.
fn run(
    m: &Module,
    mode: Mode,
    given: (&Value, Value),
    quick: Option<(u32, Option<(u32, Value)>)>,
) -> (Vec<Value>, Stop, Vec<u32>) {
    let host = Recording {
        quick_returns: quick.into_iter().collect(),
        ..Recording::default()
    };
    let (frame, stop, host) = run_on(m, mode, given, host);
    (frame, stop, host.quick_calls)
}

/// The same on this host.
fn run_on(
    m: &Module,
    mode: Mode,
    given: (&Value, Value),
    mut host: Recording,
) -> (Vec<Value>, Stop, Recording) {
    let (code, rows) = load(m, Rule::Every, mode);
    let mut frame = vec![Value::Null; 8];
    (frame[0], frame[1]) = (given.0.clone(), given.1);
    ROOMS.with_borrow_mut(Vec::clear);
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    assert!(host.stood.is_empty() && host.clear_calls.is_empty());
    assert!(host.run_calls.is_empty() && host.again_calls.is_empty());
    (frame, stop, host)
}

/// `fn(x, n) { l = [x].repeat(n); return l }`.
fn repeats() -> Module {
    let ret = Instr::abc(Op::RET, 2, 0, 0);
    of(vec![listof(2, 0), copy(3, 1), callm(2), ret], &[&[0]])
}

#[test]
fn a_list_of_one_thing_is_made_longer_where_it_lies() {
    for mode in MODES {
        for n in [1, 2, 3, 40] {
            let x = list_of(ints(&[5]));
            let (frame, stop, asked) = run(&repeats(), mode, (&x, Value::Int(n)), None);
            assert_eq!(stop, Stop::At(3), "{mode:?} {n}");
            assert!(asked.is_empty(), "{mode:?} {n}: {asked:?}");
            let want = Value::list(vec![x.clone(); n as usize]);
            assert_eq!(frame[2].repr(), want.repr(), "{mode:?} {n}");
            assert_eq!(holders(&frame[2]), 1, "{mode:?} {n}");
            // This test, `want`, and every item. The register that it came in gave its own.
            assert_eq!(holders(&x), 1 + 2 * n as usize, "{mode:?} {n}");
        }
    }
}

/// Not once, less than that, and what is no number: the runtime runs the instruction, or
/// says what is wrong with it, and finds the list of one in its register.
#[test]
fn what_cannot_be_done_there_is_the_runtimes_to_do() {
    for mode in MODES {
        for n in [0, -1, i64::MIN] {
            let x = list_of(ints(&[5]));
            let gives = Some((1, Some((2, list_of(vec![])))));
            let (frame, stop, asked) = run(&repeats(), mode, (&x, Value::Int(n)), gives);
            assert_eq!((stop, &asked[..]), (Stop::At(3), &[2][..]), "{mode:?} {n}");
            assert_eq!((frame[2].repr().as_str(), holders(&x)), ("[]", 1));
            let (frame, stop, _) = run(&repeats(), mode, (&x, Value::Int(n)), Some((2, None)));
            assert_eq!(stop, Stop::Raised(2), "{mode:?} {n}");
            assert_eq!(
                [2, 3].map(|r: usize| frame[r].repr()),
                ["[[5]]".into(), n.to_string()]
            );
            assert_eq!(holders(&x), 2, "{mode:?} {n}");
        }
        let x = list_of(ints(&[5]));
        let (frame, stop, asked) = run(&repeats(), mode, (&x, Value::float(2.5)), None);
        assert_eq!((stop, asked.len()), (Stop::At(2), 0), "{mode:?}");
        assert_eq!([2, 3].map(|r: usize| frame[r].repr()), ["[[5]]", "2.5"]);
    }
}

/// `a = [x]; b = a.repeat(n); return [a, b]` keeps the list of one, and so do
/// `a = [x]; m = [a]; a = a.repeat(n); return [m, a]` and
/// `a = [x]; b = a; a = a.repeat(n); return [b, a]`, where nobody has counted `b` before. The
/// runtime makes the other one: with no frame for a list that the register is lent, and where
/// the frame stands when the list turns out to be somebody else's as well.
#[test]
fn a_list_that_somebody_else_has_stays_as_it_is() {
    let ret = |r| Instr::abc(Op::RET, r, 0, 0);
    let named = vec![
        listof(2, 0),
        copy(4, 2),
        copy(5, 1),
        callm(4),
        listof(6, 1),
        ret(6),
    ];
    let inside = vec![
        listof(2, 0),
        listof(4, 2),
        copy(3, 1),
        callm(2),
        listof(6, 3),
        ret(6),
    ];
    let lent = vec![
        listof(2, 0),
        copy(4, 2),
        copy(3, 1),
        callm(2),
        listof(6, 3),
        ret(6),
    ];
    let lists: &[&[u8]] = &[&[0], &[2, 4], &[2], &[4, 2]];
    for mode in MODES {
        for (instrs, r, asked, want) in [
            (&named, 4, (1, 0), "[[7], [8, 8]]"),
            (&inside, 2, (0, 1), "[[[7]], [8, 8]]"),
            (&lent, 2, (0, 1), "[[7], [8, 8]]"),
        ] {
            let gives = list_of(ints(&[8, 8]));
            let host = Recording {
                builtin_returns: vec![Came::Back(gives.clone())],
                quick_returns: vec![(1, Some((r, gives)))],
                ..Recording::default()
            };
            let given = (&Value::Int(7), Value::Int(2));
            let (frame, stop, host) = run_on(&of(instrs.clone(), lists), mode, given, host);
            assert_eq!(stop, Stop::At(5), "{mode:?} {want}");
            let calls = (host.builtin_calls.len(), host.quick_calls.len());
            assert_eq!(calls, asked, "{mode:?} {want}");
            assert_eq!(frame[6].repr(), want, "{mode:?}");
        }
    }
}

/// `l = [x]; y = l[0]; l = l.repeat(n); l[0] = 7; return [y, l]`: who was lent an item has it
/// still when the list lies somewhere else and the item is gone from it.
#[test]
fn what_was_read_out_of_the_list_stays_when_it_moves() {
    let instrs = vec![
        listof(2, 0),
        number(4, 0),
        Instr::abc(Op::GETINDEX, 5, 2, 4),
        copy(3, 1),
        callm(2),
        number(6, 7),
        Instr::abc(Op::SETINDEX, 2, 4, 6),
        listof(7, 1),
        Instr::abc(Op::RET, 7, 0, 0),
    ];
    let m = of(instrs, &[&[0], &[5, 2]]);
    for mode in MODES {
        for (n, want) in [(1, "[[5], [7]]"), (3, "[[5], [7, [5], [5]]]")] {
            let x = list_of(ints(&[5]));
            let (frame, stop, asked) = run(&m, mode, (&x, Value::Int(n)), None);
            assert_eq!((stop, asked.len()), (Stop::At(8), 0), "{mode:?} {n}");
            assert_eq!(frame[7].repr(), want, "{mode:?}");
            drop(frame);
            assert_eq!(holders(&x), 1, "{mode:?} {n}");
        }
    }
}

/// Where the program says how often right behind the literal, or in front of it, its list has the
/// room at once. So many that nobody should take memory for them ahead of the question are no such
/// case.
#[test]
fn a_literal_has_room_for_as_many_as_it_is_to_be() {
    let ret = Instr::abc(Op::RET, 2, 0, 0);
    let orders = [true, false].into_iter();
    for (mode, before) in orders.flat_map(|before| MODES.map(|mode| (mode, before))) {
        let of = |list: u8, n: i16| {
            let (made, count) = (listof(2, list), number(3, n));
            let two = if before { [count, made] } else { [made, count] };
            of([&two[..], &[callm(2), ret]].concat(), &[&[0], &[0, 1]])
        };
        for (list, n, room) in [
            (0, 4, 4),
            (1, 3, 6),
            (0, 1024, 1024),
            (0, 1025, 1),
            (1, 1024, 2),
            (0, 1, 1),
        ] {
            let m = of(list, n);
            let (frame, _, asked) = run(&m, mode, (&Value::Int(1), Value::Int(2)), None);
            assert!(asked.is_empty(), "{mode:?} {n}");
            let had = ROOMS.with_borrow(Clone::clone);
            assert_eq!(had, [room], "{mode:?} {n}");
            let Value::List(made) = &frame[2] else {
                panic!("a list");
            };
            let items = if list == 0 { 1 } else { 2 };
            assert_eq!(made.borrow().len(), items * n as usize, "{mode:?}");
        }
        // For none, and for less, it's what the literal has.
        for n in [0, -3] {
            let gives = Some((1, Some((2, list_of(vec![])))));
            run(&of(0, n), mode, (&Value::Int(1), Value::Int(2)), gives);
            assert_eq!(ROOMS.with_borrow(Clone::clone), [1], "{mode:?} {n}");
        }
    }
}

/// `for i in FROM..n { l = [x].repeat(i) }; return l`: how often is known when the list is made,
/// and it has the room for that. For none, for less and for too many it has room for one, and what
/// comes of it is `repeat`'s own. With two items it has room for those.
#[test]
fn a_literal_has_room_for_as_many_as_a_number_says() {
    let ret = Instr::abc(Op::RET, 2, 0, 0);
    let orders = [true, false].into_iter();
    for (mode, before) in orders.flat_map(|before| MODES.map(|mode| (mode, before))) {
        for (list, from, to, rooms) in [
            (0, 1, 5, vec![1, 2, 3, 4]),
            (0, 31, 35, vec![31, 32, 33, 34]),
            (0, 1023, 1026, vec![1023, 1024, 1]),
            (1, 2, 4, vec![2, 2]),
        ] {
            let (made, count) = (listof(2, list), copy(3, 7));
            let two = if before { [count, made] } else { [made, count] };
            let head = [
                number(4, from),
                number(5, to),
                number(6, 1),
                Instr::asbx(Op::FORPREP, 4, 4),
            ];
            let tail = [callm(2), Instr::asbx(Op::FORLOOP, 4, -4), ret];
            let m = of([&head[..], &two, &tail].concat(), &[&[0], &[0, 1]]);
            let said = format!("{mode:?} {list} {from}..{to}, before: {before}");
            let (frame, stop, asked) = run(&m, mode, (&Value::Int(1), Value::Int(2)), None);
            assert_eq!((stop, asked.len()), (Stop::At(8), 0), "{said}");
            assert_eq!(ROOMS.with_borrow(Clone::clone), rooms, "{said}");
            let Value::List(last) = &frame[2] else {
                panic!("a list");
            };
            let items = if list == 0 { 1 } else { 2 };
            assert_eq!(last.borrow().len(), items * (to - 1) as usize, "{said}");
        }
        // None at all, and less.
        for n in [0, -3] {
            let code = vec![
                number(4, n),
                number(5, n + 1),
                number(6, 1),
                Instr::asbx(Op::FORPREP, 4, 4),
                copy(3, 7),
                listof(2, 0),
                callm(2),
                Instr::asbx(Op::FORLOOP, 4, -4),
                ret,
            ];
            let gives = Some((1, Some((2, list_of(vec![])))));
            let m = of(code, &[&[0]]);
            run(&m, mode, (&Value::Int(1), Value::Int(2)), gives);
            assert_eq!(ROOMS.with_borrow(Clone::clone), [1], "{mode:?} {n}");
        }
    }
}
