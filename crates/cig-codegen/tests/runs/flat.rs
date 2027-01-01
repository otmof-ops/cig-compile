// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A list whose items are all whole numbers, all floats or all bools has them as such, with no
//! kind beside each. How a list lies is guessed by what is known of its items, and one that lies
//! another way is read and written as rightly as the others.

use super::called::was_left_alone;
use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// Who says by what the program divides. If the program does, with a number over a thousand, the
/// quotients pass for floats. If it's in a register nobody can say whether one of them is whole.
const SAID: [bool; 2] = [true, false];

/// `x / 1024` of the number in `from`.
fn divides(to: u8, from: u8, is_said: bool) -> Instr {
    match is_said {
        true => Instr::abc(Op::DIVK, to, from, 3),
        false => Instr::abc(Op::DIV, to, from, 3),
    }
}

/// `xs = [a / 1024, b / 1024, c / 1024]; work`, with the three in the first registers, 1024 in the
/// fourth, two more numbers in the next ones and `xs` in `R9`.
fn quotients(work: &[Instr], is_said: bool) -> Module {
    let first = [
        divides(6, 0, is_said),
        divides(7, 1, is_said),
        divides(8, 2, is_said),
        Instr::abc(Op::LISTOF, 9, 0, 0),
    ];
    let mut f = function(18, 6, [&first[..], work].concat());
    f.lists = vec![[6, 7, 8].map(Operand::Reg).to_vec()];
    f.constants = ["push", "pop", "len"]
        .map(|name| Constant::Str(name.into()))
        .to_vec();
    f.constants.push(Constant::Int(1024));
    f.constants.push(Constant::Int(2));
    module(f)
}

/// The first instruction behind the list, and the register that it's in.
const WORK: u32 = 4;
const XS: usize = 9;

/// What the first three registers have, and the list then: one of floats, one of whole numbers, and
/// two that have some of each.
const LISTS: [([i64; 3], [&str; 3]); 4] = [
    ([256, 512, 768], ["0.25", "0.5", "0.75"]),
    ([1024, 2048, 3072], ["1", "2", "3"]),
    ([256, 1024, 512], ["0.25", "1", "0.5"]),
    ([1024, 256, 2048], ["1", "0.25", "2"]),
];

struct Ran {
    stop: Stop,
    frame: Vec<Value>,
    left: i64,
    host: Recording,
}

impl Ran {
    fn of(m: &Module, mode: Mode, given: [i64; 3], more: [i64; 2]) -> Ran {
        let (code, rows) = load(m, Rule::Every, mode);
        let mut frame = ints(&[given[0], given[1], given[2], 1024, more[0], more[1]]);
        frame.resize(18, Value::Null);
        Ran::from((&code, &rows), 0, frame)
    }

    fn from(
        (code, rows): (&cig_native::Code, &[cig_native::Body]),
        pc: u32,
        mut frame: Vec<Value>,
    ) -> Ran {
        let mut host = Recording::default();
        ITEMS_OF.with_borrow_mut(Vec::clear);
        APPENDED.with_borrow_mut(Vec::clear);
        WRITTEN.with_borrow_mut(Vec::clear);
        MADE_PLAIN.with_borrow_mut(Vec::clear);
        let (stop, ctx) = enter(code, rows, pc, &mut frame, 100, &mut host);
        Ran {
            stop,
            frame,
            left: ctx.steps_left,
            host,
        }
    }

    fn list(&self) -> String {
        self.frame[XS].repr()
    }
}

/// How often the runtime was asked for an item, or for the memory of a list of values.
fn asked() -> usize {
    ITEMS_OF.with_borrow(Vec::len) + MADE_PLAIN.with_borrow(Vec::len)
}

fn listed(items: &[&str]) -> String {
    format!("[{}]", items.join(", "))
}

fn are_floats(items: &[&str]) -> bool {
    items.iter().all(|item| item.contains('.'))
}

/// `s = 0; for i in 0..3 { s += xs[i]; xs[i] = xs[i] * 2 }; return s`, from pc 4 on. The loop's head is
/// at pc 9.
fn reads_all() -> [Instr; 13] {
    [
        Instr::asbx(Op::LOADINT, 10, 0),
        Instr::asbx(Op::LOADINT, 11, 0),
        Instr::asbx(Op::LOADINT, 12, 3),
        Instr::asbx(Op::LOADINT, 13, 1),
        Instr::asbx(Op::FORPREP, 11, 7),
        steps(1, 1),
        Instr::abc(Op::GETINDEX, 15, 9, 14),
        Instr::abc(Op::ADD, 10, 10, 15),
        Instr::abc(Op::GETINDEX, 15, 9, 14),
        Instr::abc(Op::MULK, 15, 15, 4),
        Instr::abc(Op::SETINDEX, 9, 14, 15),
        Instr::asbx(Op::FORLOOP, 11, -7),
        Instr::abc(Op::RET, 10, 0, 0),
    ]
}

/// A list of quotients lies as floats if the program says that they pass for some, and all of these
/// are. Any other is one of values from the beginning, and machine code looks at all of them by
/// itself.
#[test]
fn every_item_is_read_however_the_list_lies() {
    for is_said in SAID {
        let all = quotients(&reads_all(), is_said);
        for mode in MODES {
            for ((given, items), sum) in LISTS.into_iter().zip(["1.5", "6", "1.75", "3.25"]) {
                let said = format!("{mode:?} {items:?} {is_said}");
                let ran = Ran::of(&all, mode, given, [0; 2]);
                assert_eq!(ran.stop, Stop::At(WORK + 12), "{said}");
                assert_eq!(ran.frame[10].repr(), sum, "{said}");
                assert_eq!(ran.left, 97, "{said}");
                was_left_alone(&ran.host, &said);
                assert_eq!(asked(), 0, "{said}");
            }
        }
    }
}

/// The same loop, and the bytecode comes in at its head with a list that it has made: whole numbers
/// lie as such in that one, whatever the program's text says of quotients. Nobody expects such a
/// list, so it's made one of values, once.
#[test]
fn a_list_that_nobody_expects_there_is_made_one_of_values_once() {
    for is_said in SAID {
        let all = quotients(&reads_all(), is_said);
        for mode in MODES {
            let (code, rows) = load(&all, Rule::Every, mode);
            for from in 0..3usize {
                let lists = [
                    vec![Value::Int(1), Value::Int(2), Value::Int(3)],
                    vec![Value::float(0.5), Value::float(2.5), Value::float(4.5)],
                    vec![Value::float(0.5), Value::Int(2), Value::float(4.5)],
                ];
                for items in lists {
                    let xs = Value::list(items.clone());
                    let said = format!("{mode:?} {} from {from}, {is_said}", xs.repr());
                    let is_one_of_floats = items.iter().all(|x| matches!(x, Value::Float(_)));
                    let was_flat = is_flat(&xs);
                    let mut frame = vec![Value::Null; 18];
                    frame[XS] = xs.clone();
                    for (r, n) in [
                        (10, 0),
                        (11, from as i64),
                        (12, 3),
                        (13, 1),
                        (14, from as i64),
                    ] {
                        frame[r] = Value::Int(n);
                    }
                    let ran = Ran::from((&code, &rows), WORK + 5, frame);
                    assert_eq!(ran.stop, Stop::At(WORK + 12), "{said}");
                    let number = |x: &Value| match x {
                        Value::Int(n) => *n as f64,
                        Value::Float(x) => x.get(),
                        x => panic!("{} is no number", x.repr()),
                    };
                    let sum: f64 = items[from..].iter().map(number).sum();
                    assert_eq!(number(&ran.frame[10]), sum, "{said}");
                    let stays = is_said && is_one_of_floats;
                    let made = MADE_PLAIN.with_borrow(Vec::len);
                    assert_eq!(made, usize::from(was_flat && !stays), "{said}");
                    // The runtime has the item too if it has made the list over.
                    assert!(ITEMS_OF.with_borrow(Vec::len) <= made, "{said}");
                    assert_eq!(is_flat(&xs), stays, "{said}");
                    let twice = |(at, x): (usize, &Value)| match at < from {
                        true => number(x),
                        false => number(x) * 2.0,
                    };
                    let want: Vec<f64> = items.iter().enumerate().map(twice).collect();
                    let Value::List(now) = &xs else {
                        panic!("no list")
                    };
                    let now: Vec<f64> = now.borrow().iter().map(number).collect();
                    assert_eq!(now, want, "{said}");
                    was_left_alone(&ran.host, &said);
                }
            }
        }
    }
}

/// `return xs[i]`, with every index that there is and one more at each end. There the body leaves
/// where it reads, and the bytecode says what is wrong.
#[test]
fn an_index_may_count_from_the_end_of_any_list() {
    for is_said in SAID {
        let one = quotients(
            &[
                Instr::abc(Op::GETINDEX, 10, 9, 4),
                Instr::abc(Op::RET, 10, 0, 0),
            ],
            is_said,
        );
        for mode in MODES {
            for (given, items) in LISTS {
                for i in -4i64..=3 {
                    let said = format!("{mode:?} {items:?} {i} {is_said}");
                    let ran = Ran::of(&one, mode, given, [i, 0]);
                    let at = if i < 0 { i + 3 } else { i };
                    match usize::try_from(at).ok().and_then(|at| items.get(at)) {
                        Some(item) => {
                            assert_eq!(ran.stop, Stop::At(WORK + 1), "{said}");
                            assert_eq!(ran.frame[10].repr(), *item, "{said}");
                        }
                        None => assert_eq!(ran.stop, Stop::At(WORK), "{said}"),
                    }
                    was_left_alone(&ran.host, &said);
                }
            }
        }
    }
}

/// `return xs[-2]`, and so on, with an index that the program says and a list of which it says nothing.
/// The index is counted from the end once. One that is past the beginning by then names nothing, and the
/// body leaves, whatever the list has there.
#[test]
fn an_index_that_the_program_says_is_counted_from_the_end_once() {
    for (mode, i) in MODES.iter().flat_map(|mode| (-7..=3).map(|i| (*mode, i))) {
        let mut f = function(
            6,
            1,
            vec![
                Instr::asbx(Op::LOADINT, 4, i),
                Instr::abc(Op::GETINDEX, 5, 0, 4),
                Instr::abc(Op::RET, 5, 0, 0),
            ],
        );
        f.constants = vec![Constant::Int(0)];
        let (code, rows) = load(&module(f), Rule::Every, mode);
        for xs in [
            Value::list(ints(&[1, 2, 3])),
            list_of(ints(&[1, 2, 3])),
            Value::list([0.5, 1.5, 2.5].map(Value::float).to_vec()),
            Value::list([true, false, true].map(Value::bool).to_vec()),
            Value::list(vec![Value::str("a"), Value::Int(2), Value::Null]),
        ] {
            let said = format!("{mode:?} {}[{i}]", xs.repr());
            let Value::List(list) = &xs else {
                panic!("{said}")
            };
            let at = usize::try_from(if i < 0 { i + 3 } else { i }).ok();
            let item = at.and_then(|at| list.items().get(at).map(Value::repr));
            // (The first one to come may leave, and have made the list one of values.)
            let mut came = Vec::new();
            for _ in 0..2 {
                let mut frame = vec![Value::Null; 6];
                frame[0] = xs.clone();
                let mut host = Recording::default();
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                came.push((stop, frame[5].repr()));
            }
            let left = (Stop::At(1), "null".to_string());
            match item {
                Some(item) => {
                    let read = (Stop::At(2), item);
                    assert!(came[0] == left || came[0] == read, "{said}: {came:?}");
                    assert_eq!(came[1], read, "{said}");
                }
                None => assert_eq!(came, [left.clone(), left], "{said}"),
            }
        }
    }
}

/// `x = d / 1024; xs[i] = x; return xs[i]`: a float lies over a float, and anything over a value. A
/// whole number in a list of floats makes it one of values, and that's the runtime's.
#[test]
fn an_item_is_written_however_the_list_lies() {
    for is_said in SAID {
        let writes = quotients(
            &[
                divides(10, 5, is_said),
                Instr::abc(Op::SETINDEX, 9, 4, 10),
                Instr::abc(Op::GETINDEX, 11, 9, 4),
                Instr::abc(Op::RET, 11, 0, 0),
            ],
            is_said,
        );
        for mode in MODES {
            for (given, items) in LISTS {
                for (d, new) in [(1536, "1.5"), (4096, "4")] {
                    for i in 0..3usize {
                        let said = format!("{mode:?} {items:?}[{i}] = {new}, {is_said}");
                        let ran = Ran::of(&writes, mode, given, [i as i64, d]);
                        assert_eq!(ran.stop, Stop::At(WORK + 3), "{said}");
                        assert_eq!(ran.frame[11].repr(), new, "{said}");
                        let mut want = items;
                        want[i] = new;
                        assert_eq!(ran.list(), listed(&want), "{said}");
                        was_left_alone(&ran.host, &said);
                        let was_one = is_said && are_floats(&items);
                        let is_changed = was_one && !new.contains('.');
                        let written = WRITTEN.with_borrow(Vec::len);
                        assert_eq!(written, usize::from(is_changed), "{said}");
                        assert_eq!(asked(), 0, "{said}");
                        assert_eq!(is_flat(&ran.frame[XS]), was_one && !is_changed, "{said}");
                    }
                }
            }
        }
    }
}

/// `x = d / 1024; xs.push(x); xs.push(x); return xs`. A float goes behind floats with no question
/// to the runtime but for room. A whole number makes that a list of values, and it goes behind
/// those that way.
#[test]
fn an_item_goes_behind_others_of_its_kind() {
    for is_said in SAID {
        let pushes = quotients(
            &[
                divides(10, 5, is_said),
                Instr::abc(Op::MOV, 11, 9, 0),
                Instr::abc(Op::MOV, 12, 10, 0),
                Instr::abc(Op::CALLM, 11, 0, 1),
                Instr::abc(Op::MOV, 11, 9, 0),
                Instr::abc(Op::MOV, 12, 10, 0),
                Instr::abc(Op::CALLM, 11, 0, 1),
                Instr::abc(Op::RET, 9, 0, 0),
            ],
            is_said,
        );
        for mode in MODES {
            for (given, items) in LISTS {
                for (d, new) in [(1536, "1.5"), (4096, "4")] {
                    let said = format!("{mode:?} {items:?} and {new}, {is_said}");
                    let ran = Ran::of(&pushes, mode, given, [0, d]);
                    assert_eq!(ran.stop, Stop::At(WORK + 7), "{said}");
                    let all = [&items[..], &[new, new]].concat();
                    assert_eq!(ran.list(), listed(&all), "{said}");
                    was_left_alone(&ran.host, &said);
                    let stays = is_said && are_floats(&all);
                    assert_eq!(is_flat(&ran.frame[XS]), stays, "{said}");
                    if stays {
                        assert_eq!((asked(), APPENDED.with_borrow(Vec::len)), (0, 0), "{said}");
                    }
                }
            }
        }
    }
}

/// `y = xs.pop(); return y`, and the list is one shorter. One of no items gives null.
#[test]
fn the_last_item_of_any_list_goes() {
    let pop = [
        Instr::abc(Op::MOV, 10, 9, 0),
        Instr::abc(Op::CALLM, 10, 1, 0),
    ];
    for (times, is_said) in (1..=4usize).flat_map(|times| SAID.map(|is_said| (times, is_said))) {
        let mut work = pop.repeat(times);
        work.push(Instr::abc(Op::RET, 10, 0, 0));
        let pops = quotients(&work, is_said);
        for mode in MODES {
            for (given, items) in LISTS {
                let said = format!("{mode:?} {items:?} {times} {is_said}");
                let ran = Ran::of(&pops, mode, given, [0; 2]);
                assert_eq!(ran.stop, Stop::At(WORK + 2 * times as u32), "{said}");
                let left = 3usize.checked_sub(times);
                let item = left.map_or("null", |left| items[left]);
                assert_eq!(ran.frame[10].repr(), item, "{said}");
                assert_eq!(ran.list(), listed(&items[..left.unwrap_or(0)]), "{said}");
                was_left_alone(&ran.host, &said);
                assert_eq!(asked(), 0, "{said}");
            }
        }
    }
}

/// `s = 0; for x in xs { s += x }; return s`, and no item is left out.
#[test]
fn a_loop_visits_every_item_of_any_list() {
    for is_said in SAID {
        let walks = quotients(
            &[
                Instr::asbx(Op::LOADINT, 10, 0),
                Instr::abc(Op::MOV, 11, 9, 0),
                Instr::abc(Op::ITERPREP, 11, 0, 0),
                Instr::asbx(Op::ITERNEXT, 11, 3),
                steps(1, 1),
                Instr::abc(Op::ADD, 10, 10, 14),
                Instr::asbx(Op::LOOP, 0, -4),
                Instr::abc(Op::RET, 10, 0, 0),
            ],
            is_said,
        );
        for mode in MODES {
            for ((given, items), sum) in LISTS.into_iter().zip(["1.5", "6", "1.75", "3.25"]) {
                let said = format!("{mode:?} {items:?} {is_said}");
                let ran = Ran::of(&walks, mode, given, [0; 2]);
                assert_eq!(ran.stop, Stop::At(WORK + 7), "{said}");
                assert_eq!(ran.frame[10].repr(), sum, "{said}");
                assert_eq!(ran.left, 97, "{said}");
                was_left_alone(&ran.host, &said);
                assert_eq!(asked(), 0, "{said}");
            }
        }
    }
}

/// `return xs.len()`, behind a pop or two.
#[test]
fn any_list_says_how_long_it_is() {
    for (times, is_said) in (0..=3usize).flat_map(|times| SAID.map(|is_said| (times, is_said))) {
        let pop = [
            Instr::abc(Op::MOV, 10, 9, 0),
            Instr::abc(Op::CALLM, 10, 1, 0),
        ];
        let mut work = pop.repeat(times);
        work.push(Instr::abc(Op::MOV, 10, 9, 0));
        work.push(Instr::abc(Op::CALLM, 10, 2, 0));
        work.push(Instr::abc(Op::RET, 10, 0, 0));
        let asks = quotients(&work, is_said);
        for mode in MODES {
            for (given, items) in LISTS {
                let said = format!("{mode:?} {items:?} {times} {is_said}");
                let ran = Ran::of(&asks, mode, given, [0; 2]);
                assert_eq!(ran.stop, Stop::At(WORK + 2 * times as u32 + 2), "{said}");
                assert_eq!(ran.frame[10].repr(), (3 - times).to_string(), "{said}");
                was_left_alone(&ran.host, &said);
            }
        }
    }
}

/// `xs = []; for i in 0..n { xs.push(i * by / 1024) }; s = 0; for i in 0..n { s += xs[i] }; return s`,
/// with `n` and `by` in the first registers, `xs` in `R9` and `s` in `R10`.
///
/// The text takes the quotients for floats. Where they come out whole the list is one of values. But
/// runs in which all of them did take that back: the next build makes a list for whole numbers, and
/// the runtime hears of it only for more memory. When a list comes with something left the body
/// leaves where it reads that, and the runs say so to the one after it. If some had something left
/// already, it's as the text says.
#[test]
fn runs_with_whole_quotients_take_the_guess_back() {
    let mut f = function(
        18,
        2,
        vec![
            Instr::abc(Op::NEWLIST, 9, 0, 0),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::abc(Op::MOV, 3, 0, 0),
            Instr::asbx(Op::LOADINT, 4, 1),
            Instr::asbx(Op::FORPREP, 2, 6),
            steps(1, 1),
            Instr::abc(Op::MUL, 8, 5, 1),
            Instr::abc(Op::MOV, 7, 9, 0),
            Instr::abc(Op::DIVK, 8, 8, 1),
            Instr::abc(Op::CALLM, 7, 0, 1),
            Instr::asbx(Op::FORLOOP, 2, -6),
            Instr::asbx(Op::LOADINT, 10, 0),
            Instr::asbx(Op::LOADINT, 11, 0),
            Instr::abc(Op::MOV, 12, 0, 0),
            Instr::asbx(Op::LOADINT, 13, 1),
            Instr::asbx(Op::FORPREP, 11, 4),
            steps(1, 1),
            Instr::abc(Op::GETINDEX, 15, 9, 14),
            Instr::abc(Op::ADD, 10, 10, 15),
            Instr::asbx(Op::FORLOOP, 11, -4),
            Instr::abc(Op::RET, 9, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("push".into()), Constant::Int(1024)];
    let end = f.instrs.len() as u32 - 1;
    let m = module(f);
    let met = |lists: Lists| {
        let (left, right) = (TagSet::LIST, TagSet::INT);
        let receiver = TagSet::LIST;
        let looks = Seen::Operands { left, right, lists };
        profile_of(0, vec![(9, Seen::Method { receiver, lists }), (17, looks)])
    };
    let whole = met(Lists::INTS);
    let both = met(Lists::FLOATS.join(Lists::VALUES));
    for mode in MODES {
        // What the runs met, by how much each number is multiplied, whether the numbers lie in the list
        // as such, and where the body leaves.
        for (seen, by, is_flat_then, stop) in [
            (None, 1024, false, end),
            (None, 341, false, end),
            (Some(&whole), 1024, true, end),
            (Some(&whole), 341, false, 17),
            (Some(&both), 1024, false, end),
        ] {
            let (code, rows) = load_from(&m, Rule::Every, mode, seen);
            let said = format!("{mode:?} by {by} behind runs: {}", seen.is_some());
            let mut frame = ints(&[20, by]);
            frame.resize(18, Value::Null);
            APPENDED.with_borrow_mut(Vec::clear);
            let ran = Ran::from((&code, &rows), 0, frame);
            assert_eq!(ran.stop, Stop::At(stop), "{said}");
            let quotient = |i: i64| match i * by % 1024 {
                0 => Value::Int(i * by / 1024),
                _ => Value::float((i * by) as f64 / 1024.0),
            };
            let want = Value::list((0..20).map(quotient).collect());
            assert_eq!(ran.frame[XS].repr(), want.repr(), "{said}");
            assert_eq!(is_flat(&ran.frame[XS]), is_flat_then, "{said}");
            was_left_alone(&ran.host, &said);
            if is_flat_then {
                assert_eq!((asked(), APPENDED.with_borrow(Vec::len)), (0, 0), "{said}");
            }
        }
    }
}

/// `xs = []; for i in 0..n { xs.push(what) }; return xs`. Of numbers nothing else is ever put into
/// it, so it's made with its memory, and the runtime hears of it again where that is full.
#[test]
fn a_list_that_will_have_numbers_is_made_for_them() {
    // `i`, `i < 1` and `i * 0.5`.
    let kinds = [
        (Instr::abc(Op::NOP, 0, 0, 0), 5u8),
        (Instr::abc(Op::LT, 6, 5, 4), 6),
        (Instr::abc(Op::MUL, 6, 5, 9), 6),
    ];
    for (makes, from) in kinds {
        let mut f = function(
            10,
            1,
            vec![
                Instr::abc(Op::NEWLIST, 1, 0, 0),
                Instr::abx(Op::LOADK, 9, 1),
                Instr::asbx(Op::LOADINT, 2, 0),
                Instr::abc(Op::MOV, 3, 0, 0),
                Instr::asbx(Op::LOADINT, 4, 1),
                Instr::asbx(Op::FORPREP, 2, 6),
                steps(1, 1),
                makes,
                Instr::abc(Op::MOV, 7, 1, 0),
                Instr::abc(Op::MOV, 8, from, 0),
                Instr::abc(Op::CALLM, 7, 0, 1),
                Instr::asbx(Op::FORLOOP, 2, -6),
                Instr::abc(Op::RET, 1, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("push".into()), Constant::Float(0.5)];
        let m = module(f);
        for mode in MODES {
            let (code, rows) = load(&m, Rule::Every, mode);
            for n in [0i64, 1, 2, 8, 9, 40, 90] {
                let said = format!("{mode:?} {from} {n}");
                let mut frame = vec![Value::Null; 10];
                frame[0] = Value::Int(n);
                let mut host = Recording::default();
                ROOMS.with_borrow_mut(Vec::clear);
                ROOM_MADE.set(0);
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert_eq!(stop, Stop::At(12), "{said}");
                was_left_alone(&host, &said);
                let item = |i: i64| match (from, makes.op()) {
                    (5, _) => Value::Int(i),
                    (_, Some(Op::LT)) => Value::bool(i < 1),
                    _ => Value::float(i as f64 * 0.5),
                };
                let want = Value::list((0..n).map(item).collect());
                assert_eq!(frame[1].repr(), want.repr(), "{said}");
                assert_eq!(ROOMS.with_borrow(Vec::len), 1, "{said}");
                let is_long = if from == 6 && makes.op() == Some(Op::LT) {
                    n > 64
                } else {
                    n > 8
                };
                assert_eq!(ROOM_MADE.get() > 0, is_long, "{said}");
                // (Whoever gives the block back goes by what it says.)
                if !is_long {
                    let in_one = if makes.op() == Some(Op::LT) { 16 } else { 2 };
                    assert_eq!(says_of_itself(&frame[1]), (4, 4 * in_one), "{said}");
                }
            }
        }
    }
}

/// `xs = []; for i in 0..n { if 90 < i { xs.push(i) } }; return xs`. The list is made with its memory, since
/// a loop fills it. But where runs went round that loop and none of them came to the push, it's made
/// with none, as one that nobody fills.
#[test]
fn a_list_that_no_run_has_filled_gets_no_memory_in_advance() {
    const ASKS: u32 = 7;
    const PUSHES: u32 = 11;
    let mut f = function(
        10,
        1,
        vec![
            Instr::abc(Op::NEWLIST, 1, 0, 0),
            Instr::asbx(Op::LOADINT, 9, 90),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::abc(Op::MOV, 3, 0, 0),
            Instr::asbx(Op::LOADINT, 4, 1),
            Instr::asbx(Op::FORPREP, 2, 7),
            steps(1, 1),
            Instr::abc(Op::LT, 6, 9, 5),
            Instr::asbx(Op::TESTN, 6, 3),
            Instr::abc(Op::MOV, 7, 1, 0),
            Instr::abc(Op::MOV, 8, 5, 0),
            Instr::abc(Op::CALLM, 7, 0, 1),
            Instr::asbx(Op::FORLOOP, 2, -7),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("push".into())];
    let m = module(f);
    let asks = Seen::Operands {
        left: TagSet::INT,
        right: TagSet::INT,
        lists: Lists::NONE,
    };
    let pushes = Seen::Method {
        receiver: TagSet::LIST,
        lists: Lists::INTS,
    };
    let round = profile_of(0, vec![(ASKS, asks.clone())]);
    let filled = profile_of(0, vec![(ASKS, asks), (PUSHES, pushes)]);
    let elsewhere = profile_of(0, Vec::new());
    for mode in MODES {
        // So many values' room is asked for: 64 bytes, or none.
        for (seen, room) in [
            (None, 4),
            (Some(&filled), 4),
            (Some(&round), 0),
            (Some(&elsewhere), 4),
        ] {
            let (code, rows) = load_from(&m, Rule::Every, mode, seen);
            for n in [0i64, 50, 93, 120] {
                let said = format!("{mode:?} {n}, {room} behind runs: {}", seen.is_some());
                let mut frame = vec![Value::Null; 10];
                frame[0] = Value::Int(n);
                let mut host = Recording::default();
                ROOMS.with_borrow_mut(Vec::clear);
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 1000, &mut host);
                assert_eq!(stop, Stop::At(13), "{said}");
                was_left_alone(&host, &said);
                let want = Value::list((91..n.max(91)).map(Value::Int).collect());
                assert_eq!(frame[1].repr(), want.repr(), "{said}");
                assert_eq!(ROOMS.with_borrow(Vec::clone), [room], "{said}");
            }
        }
    }
}

/// `m = {}; m[k] = []; m[k].push(k); return m`: whoever groups things begins so. The list goes under a
/// key right away, and is made with its memory. `l = []; l.push(k); return l` isn't that, and has no
/// loop either. So nobody gives that one anything before it has an item.
#[test]
fn a_list_that_goes_under_a_key_is_made_with_its_memory() {
    let grouped = vec![
        Instr::abc(Op::NEWMAP, 1, 0, 0),
        Instr::abc(Op::NEWLIST, 2, 0, 0),
        Instr::abc(Op::SETINDEX, 1, 0, 2),
        Instr::abc(Op::GETINDEX, 3, 1, 0),
        Instr::abc(Op::MOV, 4, 0, 0),
        Instr::abc(Op::CALLM, 3, 0, 1),
        Instr::abc(Op::RET, 1, 0, 0),
    ];
    let alone = vec![
        Instr::abc(Op::NEWLIST, 2, 0, 0),
        Instr::abc(Op::MOV, 3, 2, 0),
        Instr::abc(Op::MOV, 4, 0, 0),
        Instr::abc(Op::CALLM, 3, 0, 1),
        Instr::abc(Op::RET, 2, 0, 0),
    ];
    for (work, room) in [(grouped, 4), (alone, 0)] {
        let mut f = function(6, 1, work);
        f.constants = vec![Constant::Str("push".into())];
        let m = module(f);
        for mode in MODES {
            let (code, rows) = load(&m, Rule::Every, mode);
            let mut frame = vec![Value::Null; 6];
            frame[0] = Value::str("k");
            // (The runtime puts the list into the map, and that's the end of it here.)
            let mut host = Recording {
                run_returns: vec![Stop::At(6)],
                ..Recording::default()
            };
            ROOMS.with_borrow_mut(Vec::clear);
            enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let first = ROOMS.with_borrow(|all| all.first().copied());
            assert_eq!(first, Some(room), "{mode:?}");
        }
    }
}

/// `fn(xs, i, v) { xs[i] = v; xs.push(v); for x in xs { last = x }; return [last, xs[i]] }`, where
/// nobody can say what the list has, nor what comes to it: lists of each kind and of several, values
/// of each kind, with room and without.
///
/// A program that's compiled by itself takes the list for one of values, and has it made that once
/// if it isn't. Behind runs that came to none of this it's the second versions of the blocks that do
/// so, and it's once all the same.
#[test]
fn a_list_that_nobody_can_tell_about_is_made_one_of_values() {
    let mut f = function(
        12,
        3,
        vec![
            Instr::abc(Op::LOADNULL, 9, 0, 0),
            Instr::abc(Op::SETINDEX, 0, 1, 2),
            Instr::abc(Op::MOV, 3, 0, 0),
            Instr::abc(Op::MOV, 4, 2, 0),
            Instr::abc(Op::CALLM, 3, 0, 1),
            Instr::abc(Op::MOV, 5, 0, 0),
            Instr::abc(Op::ITERPREP, 5, 0, 0),
            Instr::asbx(Op::ITERNEXT, 5, 3),
            steps(1, 1),
            Instr::abc(Op::MOV, 9, 8, 0),
            Instr::asbx(Op::LOOP, 0, -4),
            Instr::abc(Op::GETINDEX, 10, 0, 1),
            Instr::abc(Op::LISTOF, 11, 0, 0),
            Instr::abc(Op::RET, 11, 0, 0),
        ],
    );
    f.lists = vec![vec![Operand::Reg(9), Operand::Reg(10)]];
    f.constants = vec![Constant::Str("push".into())];
    let m = module(f);
    let text = || Value::str("a text");
    let lists: [fn() -> Vec<Value>; 6] = [
        || ints(&[1, 2, 3]),
        || vec![Value::float(0.5), Value::float(1.5), Value::float(-0.0)],
        || vec![Value::bool(true), Value::bool(false), Value::bool(true)],
        || vec![Value::Int(1), Value::float(0.5), Value::bool(true)],
        || vec![Value::Null, Value::str("other"), Value::Int(4)],
        || (0..40).map(Value::Int).collect(),
    ];
    let values = [
        Value::Int(7),
        Value::float(2.5),
        Value::bool(false),
        Value::Null,
        text(),
        list_of(ints(&[9])),
    ];
    // (They came with a list that had nothing in it yet, so nobody knows how one lies.)
    let met = Seen::Operands {
        left: TagSet::LIST,
        right: TagSet::INT,
        lists: Lists::NONE,
    };
    let seen = profile_of(0, vec![(1, met)]);
    for mode in MODES {
        for profile in [None, Some(&seen)] {
            let (code, rows) = load_from(&m, Rule::Every, mode, profile);
            for items in lists {
                for v in &values {
                    for i in [0i64, 1, 2, -1, -3] {
                        let items = items();
                        let n = items.len();
                        let at = if i < 0 { i + n as i64 } else { i } as usize;
                        let mut want = items.clone();
                        want[at] = v.clone();
                        want.push(v.clone());
                        // The index counts from the end once more when the item is read again.
                        let read = if i < 0 { at + 1 } else { at };
                        let item = want[read].repr();
                        let want = Value::list(want);
                        let xs = Value::list(items);
                        let said = format!("{mode:?} {}[{i}] = {}", xs.repr(), v.repr());
                        // (Without what is wanted, and what the frame has.)
                        let held = holders_of(v).map(|held| held - 2);
                        let mut frame = vec![Value::Null; 12];
                        (frame[0], frame[1], frame[2]) = (xs.clone(), Value::Int(i), v.clone());
                        let mut host = Recording::default();
                        let is_flat = is_flat(&xs);
                        MADE_PLAIN.with_borrow_mut(Vec::clear);
                        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                        assert_eq!(stop, Stop::At(13), "{said}");
                        let made = MADE_PLAIN.with_borrow(|all| {
                            let made = all.iter().filter(|more| **more == 0);
                            made.count()
                        });
                        assert_eq!(made, usize::from(is_flat), "{said}");
                        assert_eq!(xs.repr(), want.repr(), "{said}");
                        let both = format!("[{}, {item}]", v.repr());
                        assert_eq!(frame[11].repr(), both, "{said}");
                        assert!(host.quick_calls.is_empty(), "{said}");
                        drop((frame, want));
                        assert_eq!(holders(&xs), 1, "{said}");
                        drop(xs);
                        assert_eq!(holders_of(v), held, "{said}");
                    }
                }
            }
        }
    }
}

/// `return xs[0]`, or `xs[-1]`, with no loop around it and nobody who can tell what `xs` has. In a list of
/// values the item lies where the code looks for it. A list of numbers has no value there: the runtime
/// gives that one item, and the list stays as it is, however often somebody comes with it. Only where
/// there is no such item the body leaves, and no guess has failed by that.
#[test]
fn an_item_of_any_list_is_read_outside_of_a_loop_and_the_list_stays_as_it_is() {
    let lists: [fn() -> Vec<Value>; 6] = [
        || ints(&[4, 5]),
        || vec![Value::float(0.5), Value::float(1.5)],
        || vec![Value::bool(true), Value::bool(false)],
        || vec![Value::str("a text"), Value::Int(1)],
        || vec![Value::Int(1), list_of(ints(&[2]))],
        Vec::new,
    ];
    for index in [0, -1] {
        let m = module(function(
            3,
            1,
            vec![
                Instr::asbx(Op::LOADINT, 1, index),
                Instr::abc(Op::GETINDEX, 2, 0, 1),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        ));
        for mode in MODES {
            let (code, rows) = load(&m, Rule::Every, mode);
            let run = |xs: &Value| {
                let mut frame = vec![xs.clone(), Value::Null, Value::Null];
                MADE_PLAIN.with_borrow_mut(Vec::clear);
                ITEMS_OF.with_borrow_mut(Vec::clear);
                let mut host = Recording::default();
                let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                let said = format!("{mode:?} {}", xs.repr());
                assert!(host.quick_calls.is_empty(), "{said}");
                assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{said}");
                assert_eq!(MADE_PLAIN.with_borrow(Vec::len), 0, "{said}");
                (stop, frame[2].repr(), ITEMS_OF.with_borrow(Vec::len))
            };
            for items in lists {
                let items = items();
                let item = match index {
                    0 => items.first(),
                    _ => items.last(),
                };
                let item = item.map(Value::repr);
                let xs = Value::list(items);
                let said = format!("{mode:?} {}[{index}]", xs.repr());
                let was_flat = is_flat(&xs);
                for _ in 0..2 {
                    // (An empty one has neither: the runtime is asked, and has none.)
                    let asked = usize::from(was_flat || item.is_none());
                    let want = match &item {
                        None => (Stop::At(1), "null".to_string(), asked),
                        Some(item) => (Stop::At(2), item.clone(), asked),
                    };
                    assert_eq!(run(&xs), want, "{said}");
                }
                assert_eq!((is_flat(&xs), holders(&xs)), (was_flat, 1), "{said}");
            }
        }
    }
}

/// `return xs[0] + 1` of such a list, behind runs that met whole numbers there. Whatever else the item is,
/// wherever it comes from, the body leaves with it, and says that a guess has failed.
#[test]
fn an_item_of_any_list_is_held_against_what_the_runs_met() {
    let mut f = function(
        3,
        1,
        vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::abc(Op::GETINDEX, 2, 0, 1),
            Instr::abc(Op::ADDK, 2, 2, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    f.constants = vec![Constant::Int(1)];
    let m = module(f);
    let met = profile_of(0, vec![(2, operands(TagSet::INT, TagSet::INT))]);
    for mode in MODES {
        let (code, rows) = load_from(&m, Rule::Every, mode, Some(&met));
        for (items, sum) in [
            (ints(&[4, 5]), Some("5")),
            (vec![Value::Int(4), Value::Null], Some("5")),
            (vec![Value::float(0.5), Value::float(1.5)], None),
            (vec![Value::bool(true), Value::bool(false)], None),
            (vec![Value::float(0.5), Value::Null], None),
        ] {
            let xs = Value::list(items);
            let said = format!("{mode:?} {}", xs.repr());
            let was_flat = is_flat(&xs);
            let mut frame = vec![xs.clone(), Value::Null, Value::Null];
            let mut host = Recording::default();
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let has_failed = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
            match sum {
                Some(sum) => {
                    assert_eq!((stop, has_failed), (Stop::At(3), false), "{said}");
                    assert_eq!(frame[2].repr(), sum, "{said}");
                }
                None => assert_eq!((stop, has_failed), (Stop::At(1), true), "{said}"),
            }
            assert_eq!(is_flat(&xs), was_flat, "{said}");
        }
    }
}

/// `xs[0] = v; return xs[0]` of such a list: over a value, over a number of its own kind, and over one
/// of another, which makes it a list of values. Nobody leaves for any of them.
#[test]
fn an_item_of_any_list_is_written_outside_of_a_loop() {
    let m = module(function(
        4,
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::abc(Op::SETINDEX, 0, 2, 1),
            Instr::abc(Op::GETINDEX, 3, 0, 2),
            Instr::abc(Op::RET, 3, 0, 0),
        ],
    ));
    let all = || {
        [
            Value::Int(7),
            Value::float(0.25),
            Value::bool(true),
            Value::str("a text"),
            list_of(ints(&[2])),
        ]
    };
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (was, v) in (0..5).flat_map(|was| (0..5).map(move |v| (was, v))) {
            let (was, v) = (all()[was].clone(), all()[v].clone());
            let xs = Value::list(vec![was.clone(), was]);
            let said = format!("{mode:?} {} gets {}", xs.repr(), v.repr());
            let mut frame = vec![xs.clone(), v.clone(), Value::Null, Value::Null];
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(3), "{said}");
            assert_eq!(frame[3].repr(), v.repr(), "{said}");
            let Value::List(list) = &xs else {
                panic!("a list")
            };
            assert_eq!(
                list.item(0).map(|item| item.repr()),
                Some(v.repr()),
                "{said}"
            );
        }
    }
}

/// `xs = [7]; s = 0; for x in xs { s += x }; return s`, entered where a turn begins, with a list of its
/// own as the VM may have it. The text says that all lists there have whole numbers as such. One that
/// has them as values, or has floats, isn't at its end: the body leaves, and that's a guess that failed.
#[test]
fn a_loop_leaves_with_a_list_that_lies_another_way_than_the_text_says() {
    const HEAD: u32 = 4;
    const END: u32 = 8;
    let mut f = function(
        6,
        0,
        vec![
            Instr::abc(Op::LISTOF, 0, 0, 0),
            Instr::asbx(Op::LOADINT, 5, 0),
            Instr::abc(Op::MOV, 1, 0, 0),
            Instr::abc(Op::ITERPREP, 1, 0, 0),
            Instr::asbx(Op::ITERNEXT, 1, 3),
            steps(1, 1),
            Instr::abc(Op::ADD, 5, 5, 4),
            Instr::asbx(Op::LOOP, 0, -4),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    f.constants = vec![Constant::Int(7)];
    f.lists = vec![vec![Operand::Const(0)]];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (xs, next, stop, sum) in [
            (Value::list(ints(&[1, 2, 3])), 0, END, 6),
            (Value::list(ints(&[1, 2, 3])), 2, END, 3),
            (Value::list(Vec::new()), 0, END, 0),
            (list_of(Vec::new()), 0, END, 0),
            (list_of(ints(&[1, 2, 3])), 0, HEAD, 0),
            (list_of(ints(&[1, 2, 3])), 2, HEAD, 0),
            // (It has no more of them, but nobody asks for that.)
            (list_of(ints(&[1, 2, 3])), 3, HEAD, 0),
            (Value::list(vec![Value::float(0.5)]), 0, HEAD, 0),
        ] {
            let said = format!("{mode:?} {} from {next} on", xs.repr());
            let mut frame = vec![Value::Null; 6];
            frame[..3].fill(xs.clone());
            (frame[3], frame[5]) = (Value::Int(next), Value::Int(0));
            let mut host = Recording::default();
            let (is, ctx) = enter(&code, &rows, HEAD, &mut frame, 100, &mut host);
            let is = (is, frame[5].repr());
            assert_eq!(is, (Stop::At(stop), sum.to_string()), "{said}");
            let counts = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
            assert_eq!(counts, stop == HEAD, "{said}");
            was_left_alone(&host, &said);
            drop(frame);
            assert_eq!(holders(&xs), 1, "{said}");
        }
    }
}

/// `xs = [v, 2, 3]; for x in xs { total += x; total += g(xs) }`. Each run came with a `v` that is a whole
/// number, or the text has one there. So the loop expects that and asks in front of it. Nothing in it
/// writes to `xs`, so it has no copy. But `g` reads the list as well: in a loop that gives the last item
/// times itself, or by an index. Where no record says how lists lay there, `g` makes it one of values, in
/// the middle of the loop, whether that calls `g` or has it in place. So the loop asks again at the end of
/// the turn, and leaves.
///
/// If runs saw lists of either form in `g`, this one is made for values from the beginning. If they saw
/// what the loop has seen, it stays as it is.
///
/// In a build that ships nobody comes in behind the call. A body that has a way in there knows nothing
/// any more, and asks for that reason alone. But an index that no run came to doesn't ship.
#[test]
fn a_list_that_a_loop_goes_over_is_made_one_of_values_by_whoever_it_calls() {
    use super::called::{regs, too_long, Bodies, PLENTY};
    let reads = |loops: bool| {
        let (at, work) = match loops {
            true => (
                3,
                vec![
                    steps(0, 1),
                    Instr::asbx(Op::LOADINT, 6, 0),
                    Instr::abc(Op::MOV, 2, 0, 0),
                    Instr::abc(Op::ITERPREP, 2, 0, 0),
                    Instr::asbx(Op::ITERNEXT, 2, 3),
                    steps(1, 1),
                    Instr::abc(Op::MUL, 6, 5, 5),
                    Instr::asbx(Op::LOOP, 0, -4),
                    Instr::abc(Op::RET, 6, 0, 0),
                ],
            ),
            // (An index that the text says would be another case: then `g` leaves.)
            false => (
                3,
                vec![
                    steps(0, 1),
                    Instr::asbx(Op::LOADINT, 1, 1),
                    Instr::abc(Op::ADD, 1, 1, 1),
                    Instr::abc(Op::GETINDEX, 6, 0, 1),
                    Instr::abc(Op::RET, 6, 0, 0),
                ],
            ),
        };
        let mut f = function(7, 1, work);
        f.kind = FuncKind::Pull;
        (f, at)
    };
    // The program's own list goes where a list of texts goes, too: so `g` can't tell.
    let makes = [
        Instr::abc(Op::LISTOF, 7, 0, 0),
        Instr::abc(Op::CALLF, 6, 1, 0),
        Instr::abc(Op::LISTOF, 0, 1, 0),
    ];
    let walks = [
        Instr::asbx(Op::LOADINT, 5, 0),
        Instr::abc(Op::MOV, 1, 0, 0),
        Instr::abc(Op::ITERPREP, 1, 0, 0),
        Instr::asbx(Op::ITERNEXT, 1, 6),
        steps(1, 1),
        Instr::abc(Op::ADD, 5, 5, 4),
        Instr::abc(Op::MOV, 7, 0, 0),
        Instr::abc(Op::CALLF, 6, 1, 0),
        Instr::abc(Op::ADD, 5, 5, 6),
        Instr::asbx(Op::LOOP, 0, -7),
        Instr::abc(Op::RET, 5, 0, 0),
    ];
    let met = |lists: Lists| {
        let (left, right) = (TagSet::LIST, TagSet::INT);
        Seen::Operands { left, right, lists }
    };
    let either = Lists::INTS.join(Lists::VALUES);
    // (Where it's called it doesn't read by an index: a function with no loop asks for the item.)
    let all = [(true, true), (true, false), (false, false)];
    let by_others = [Some(either), None, Some(Lists::INTS)];
    let cases = all
        .iter()
        .flat_map(|of| by_others.iter().map(move |said| (*of, false, *said)));
    // (Not in a loop that reckons with what it finds: this one is given a text as well.)
    let own = [((false, false), true, None)];
    for ((loops, is_called), is_own, seen) in cases.chain(own) {
        let (g, read) = reads(loops);
        let front = match is_own {
            true => makes.to_vec(),
            false => vec![Instr::abc(Op::LISTOF, 0, 2, 0)],
        };
        let head = front.len() as u32 + 3;
        let mut main = function(9, u16::from(!is_own), [&front[..], &walks].concat());
        main.constants = [1, 2, 3].map(Constant::Int).to_vec();
        main.constants.push(Constant::Str("text".into()));
        main.lists = vec![
            vec![Operand::Const(3); 3],
            (0..3).map(Operand::Const).collect(),
            vec![Operand::Reg(0), Operand::Const(1), Operand::Const(2)],
        ];
        main.callees = vec![1];
        main.children = vec![if is_called { too_long(g) } else { g }];
        let m = module(main);
        let mut profile = profile_of(0, vec![(head - 1, met(Lists::INTS))]);
        let mut its: Vec<_> = seen.iter().map(|lists| (read, met(*lists))).collect();
        its.extend(loops.then(|| (6, operands(TagSet::INT, TagSet::INT))));
        profile.functions.extend(profile_of(1, its).functions);
        let ships = [false, true].into_iter();
        for ships in ships.filter(|ships| !ships || loops || seen.is_some()) {
            // How many lists are made over, and whether the loop goes on to its end. (The VM made the one
            // that it comes in with, and that has its numbers as such.)
            let (made, goes_on) = match seen {
                Some(Lists::INTS) => (0, true),
                Some(_) => (usize::from(ships), true),
                None => (1, false),
            };
            let gives = if loops { 3 * 3 } else { 3 };
            let (stop, turns, total) = match goes_on {
                true => (head + 7, 3, 1 + 2 + 3 + 3 * gives),
                false => (head, 1, 1 + gives),
            };
            for mode in [Mode::Walked, Mode::WalkedAudited] {
                let said = format!(
                    "{mode:?}, loops: {loops}, called: {is_called}, own: {is_own}, seen: {seen:?}, ships: {ships}"
                );
                let arities = [u32::from(!is_own), 1];
                let bodies = match ships {
                    true => Bodies::as_it_ships_from(&m, mode, &arities, &profile),
                    false => Bodies::from_a_record(&m, mode, &arities, Some(&profile)),
                };
                let xs = Value::list(ints(&[1, 2, 3]));
                let mut frame = regs(vec![if ships { xs.clone() } else { Value::Int(1) }]);
                // The VM has begun the loop where that's the way in.
                let from = if ships { head } else { 0 };
                if ships {
                    (frame[1], frame[2]) = (xs.clone(), xs.clone());
                    (frame[3], frame[5]) = (Value::Int(0), Value::Int(0));
                }
                MADE_PLAIN.with_borrow_mut(Vec::clear);
                let mut host = Recording {
                    called_at: 7,
                    ..Recording::default()
                };
                let came = bodies.enter(from, &mut frame, PLENTY, &mut host);
                let calls = if is_called {
                    turns + u64::from(is_own && !ships)
                } else {
                    0
                };
                let is_made = MADE_PLAIN.with_borrow(Vec::len);
                let did = (came.stop, came.calls, frame[5].repr(), is_made);
                let due = (Stop::At(stop), vec![0, calls], total.to_string(), made);
                assert_eq!(did, due, "{said}");
                assert_eq!(is_flat(&frame[0]), seen == Some(Lists::INTS), "{said}");
                // The bytecode goes on with the item that comes next.
                if stop == head {
                    assert_eq!(frame[3].repr(), turns.to_string(), "{said}");
                }
            }
        }
    }
}

/// Whether the list has its items as such.
fn is_flat(xs: &Value) -> bool {
    let Value::List(list) = xs else {
        panic!("{} is no list", xs.repr());
    };
    list.plain().is_none()
}

/// What the block of a list says of itself: how many values it has room for, and how many items there
/// is room for where they lie.
fn says_of_itself(xs: &Value) -> (u32, u32) {
    let (tag, at) = cig_native::value::taken_apart(xs);
    assert_eq!(tag, cig_native::value::LIST, "{}", xs.repr());
    let at = at as *const u8;
    // SAFETY: a list's block lies there, and it stays as long as somebody has the list.
    unsafe {
        let state = at.add(cig_native::block::STATE).cast::<u16>().read();
        let room = at.add(cig_native::block::LIST_ROOM).cast::<u32>().read();
        (u32::from(state >> cig_native::block::OWN_SHIFT), room)
    }
}

fn holders_of(v: &Value) -> Option<usize> {
    matches!(v, Value::Str(_) | Value::List(_)).then(|| holders(v))
}

/// `xs = [v, 2, 3]; for x in xs { n += 1 }`, a loop that nobody recorded anything of, and behind it one
/// thing that has met whole numbers alone: another loop, `map`, `filter`, `pop`, `len`, an item that is
/// read or written, or a push. The first loop has made the list one of values by then. So nobody looks for
/// numbers in it, whatever the runs saw: a walk would go over nothing, and everybody else would leave, in
/// each run.
#[test]
fn a_list_that_a_loop_has_made_one_of_values_is_that_for_all_behind_it() {
    use super::called::{regs, was_left_alone, Bodies, Closure, PLENTY};
    const BEHIND: u32 = 11;
    let call = |name, n| Instr::abc(Op::CALLM, 7, name, n);
    let list = Instr::abc(Op::MOV, 7, 0, 0);
    let item = Instr::abc(Op::GETINDEX, 7, 0, 8);
    // What it does, which of its instructions have a record, and what is in `R7` then.
    let uses: [(&str, Vec<Instr>, &[u32], &str); 9] = [
        (
            "for",
            vec![
                Instr::abc(Op::MOV, 2, 0, 0),
                Instr::abc(Op::ITERPREP, 2, 0, 0),
                Instr::asbx(Op::ITERNEXT, 2, 3),
                steps(1, 1),
                Instr::abc(Op::ADD, 6, 6, 5),
                Instr::asbx(Op::LOOP, 0, -4),
                Instr::abc(Op::MOV, 7, 6, 0),
            ],
            &[1],
            "9",
        ),
        (
            "map",
            vec![list, Instr::abc(Op::MOV, 8, 1, 0), call(0, 1)],
            &[2],
            "[2, 4, 6]",
        ),
        (
            "filter",
            vec![list, Instr::abc(Op::MOV, 8, 1, 0), call(1, 1)],
            &[2],
            "[1, 2, 3]",
        ),
        ("pop", vec![list, call(2, 0)], &[1], "3"),
        ("len", vec![list, call(3, 0)], &[1], "3"),
        (
            "first",
            vec![Instr::asbx(Op::LOADINT, 8, 0), item],
            &[1],
            "1",
        ),
        (
            "last",
            vec![Instr::asbx(Op::LOADINT, 8, -1), item],
            &[1],
            "3",
        ),
        (
            "writes",
            vec![
                Instr::asbx(Op::LOADINT, 8, 1),
                Instr::abc(Op::SETINDEX, 0, 8, 6),
                item,
            ],
            &[1, 2],
            "3",
        ),
        (
            "push",
            vec![list, Instr::abc(Op::MOV, 8, 6, 0), call(4, 1), list],
            &[2],
            "[1, 2, 3, 3]",
        ),
    ];
    let of_one = |op| {
        let work = [
            steps(0, 1),
            Instr::abc(op, 1, 0, 0),
            Instr::abc(Op::RET, 1, 0, 0),
        ];
        let mut f = function(2, 1, work.to_vec());
        f.kind = FuncKind::Pull;
        f
    };
    for (name, work, sites, due) in uses {
        let front = vec![
            steps(0, 1),
            Instr::abx(Op::CLOSURE, 1, u16::from(name == "filter")),
            Instr::abc(Op::LISTOF, 0, 0, 0),
            steps(0, 1),
            Instr::asbx(Op::LOADINT, 6, 0),
            Instr::abc(Op::MOV, 2, 0, 0),
            Instr::abc(Op::ITERPREP, 2, 0, 0),
            Instr::asbx(Op::ITERNEXT, 2, 3),
            steps(1, 1),
            Instr::abc(Op::ADDK, 6, 6, 5),
            Instr::asbx(Op::LOOP, 0, -4),
        ];
        let end = BEHIND + work.len() as u32;
        let mut main = function(
            10,
            1,
            [front, work.clone(), vec![Instr::abc(Op::RET, 7, 0, 0)]].concat(),
        );
        main.constants = ["map", "filter", "pop", "len", "push"]
            .map(|name| Constant::Str(name.into()))
            .to_vec();
        main.constants.extend([1, 2, 3].map(Constant::Int));
        main.lists = vec![vec![Operand::Reg(0), Operand::Const(6), Operand::Const(7)]];
        // Twice as much, and yes to everything.
        main.children = vec![of_one(Op::ADD), of_one(Op::EQ)];
        let m = module(main);
        let met = |pc: u32, lists: Lists| {
            let (receiver, right) = (TagSet::LIST, TagSet::INT);
            let is_call = pc >= BEHIND && work[(pc - BEHIND) as usize].op() == Some(Op::CALLM);
            let seen = match is_call {
                true => Seen::Method { receiver, lists },
                false => Seen::Operands {
                    left: receiver,
                    right,
                    lists,
                },
            };
            (pc, seen)
        };
        let one = Seen::Operands {
            left: TagSet::INT,
            right: TagSet::INT,
            lists: Lists::NONE,
        };
        let mut of = vec![(9, one)];
        of.extend(sites.iter().map(|at| met(BEHIND + at, Lists::INTS)));
        let mut profile = profile_of(0, of);
        for func in [1, 2] {
            let ints = operands(TagSet::INT, TagSet::INT);
            profile
                .functions
                .extend(profile_of(func, vec![(1, ints)]).functions);
        }
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let said = format!("{name}, {mode:?}");
            let arities = [1, 1, 1];
            let bodies = Bodies::from_a_record(&m, mode, &arities, Some(&profile));
            let is_a_walk = ["map", "filter"].contains(&name);
            assert_eq!(bodies.rows[0].calls.len(), usize::from(is_a_walk), "{said}");
            // (The registers go first. They have the function still.)
            let mut f = Closure::of(&bodies, 1 + usize::from(name == "filter"), Vec::new());
            let mut frame = regs(vec![Value::Int(1)]);
            MADE_PLAIN.with_borrow_mut(Vec::clear);
            let mut host = Recording {
                function_returns: vec![Some(f.value())],
                ..Recording::default()
            };
            let came = bodies.enter(0, &mut frame, PLENTY, &mut host);
            // (A list that gets longer is told of as well, with how many come.)
            let made = MADE_PLAIN.with_borrow(|all| all.iter().filter(|more| **more == 0).count());
            let did = (came.stop, frame[7].repr(), made);
            assert_eq!(did, (Stop::At(end), due.to_string(), 1), "{said}");
            was_left_alone(&host, &said);
        }
    }
}

/// `for x in xs { turn }` with the loop's registers from `r` on and the list in `of`. Its head is the third
/// instruction.
fn walk_of(r: u8, of: u8, turn: &[Instr]) -> Vec<Instr> {
    let more = turn.len() as i16;
    let first = [
        Instr::abc(Op::MOV, r, of, 0),
        Instr::abc(Op::ITERPREP, r, 0, 0),
        Instr::asbx(Op::ITERNEXT, r, more + 2),
        steps(1, 1),
    ];
    [&first, turn, &[Instr::asbx(Op::LOOP, 0, -(more + 3))]].concat()
}

/// `for i in 0..end { turn }`, and the head is the fifth one.
fn count_to(r: u8, end: i16, turn: &[Instr]) -> Vec<Instr> {
    let more = turn.len() as i16;
    let first = [
        Instr::asbx(Op::LOADINT, r, 0),
        Instr::asbx(Op::LOADINT, r + 1, end),
        Instr::asbx(Op::LOADINT, r + 2, 1),
        Instr::asbx(Op::FORPREP, r, more + 2),
        steps(1, 1),
    ];
    [&first, turn, &[Instr::asbx(Op::FORLOOP, r, -(more + 2))]].concat()
}

/// A loop over a list in `R0`, of which somebody else reads the same list.
struct Shape {
    name: &'static str,
    work: Vec<Instr>,
    /// The instructions that have met whole numbers in their lists. The others have no record.
    met: &'static [u32],
    /// What `n` is behind all of it, where the condition in `R11` is no and where it's yes. Or where the
    /// body stops before that.
    gives: [(Option<u32>, &'static str); 2],
    /// The head of its outer loop, and the same of a run that begins there. None if the first loop is
    /// behind that by then.
    head: u32,
    ships: Option<[(Option<u32>, &'static str); 2]>,
}

/// Two readers of one list. Of one the runs say that it met whole numbers, and of the other there's no
/// record: that one makes the list one of values, in the middle of whatever the first one knows. So
/// that goes by nothing that it had read before, in any of these:
///
/// - **around:** `for x in xs { for y in xs { n += 1 } }`, and the outer loop has the record.
/// - **one of two:** the same, where the text says all of what is in `xs`, and the inner loop goes over
///   either of two lists.
/// - **beside:** `for i in 0..3 { n += xs[i]; n += ys[i] }`, and `ys` is `xs`.
/// - **read ahead:** `for y in ys { n += xs[0] }`, and `ys` is `xs`. The head has the place of the
///   item, and makes the loop's own list one of values.
/// - **one way:** `for k in 0..1 { if c { for y in xs { n += 1 } }; for x in xs { n += 1 } }`.
/// - **the other way:** the same with `else { n += 1 }`, so that the way which knows more comes first.
/// - **late:** `for y in xs { n += 1 }; for i in 0..3 { n += xs.len(); o.go() }`, where `xs` is empty to
///   begin with and `go` puts a number into it each time.
///
/// A loop whose list isn't what it expects any more leaves where its turn has ended.
///
/// In a build that ships the VM comes in at the outer loop's head alone. Where it may come in
/// anywhere, each block knows little enough for that, and asks for that reason.
#[test]
fn a_reader_with_no_record_makes_a_list_over_that_others_have_read() {
    use super::called::{regs, Bodies, PLENTY};
    let one_more = Instr::abc(Op::ADDK, 5, 5, 0);
    // `xs` in `R0`, another list in `R10`, and nothing in `n` yet. `R11` has the answer.
    let front = |xs: Instr| {
        vec![
            steps(0, 1),
            xs,
            Instr::abc(Op::LISTOF, 10, 2, 0),
            Instr::asbx(Op::LOADINT, 5, 0),
        ]
    };
    let (known, told) = (
        Instr::abc(Op::LISTOF, 0, 0, 0),
        Instr::abc(Op::LISTOF, 0, 1, 0),
    );
    let inner = |of: u8| walk_of(6, of, &[one_more]);
    let skips = |n: i16| Instr::asbx(Op::TESTN, 11, n);
    let reads_both = [
        Instr::abc(Op::GETINDEX, 6, 0, 4),
        Instr::abc(Op::ADD, 5, 5, 6),
        Instr::abc(Op::GETINDEX, 7, 10, 4),
        Instr::abc(Op::ADD, 5, 5, 7),
    ];
    let gets_longer = [
        Instr::abc(Op::CALLM_L, 6, 1, 3),
        Instr::abc(Op::ADD, 5, 5, 6),
        Instr::abc(Op::MOV, 7, 11, 0),
        Instr::abc(Op::CALLM, 7, 2, 0),
    ];
    let shapes = [
        Shape {
            name: "around",
            work: [front(known), walk_of(1, 0, &inner(0))].concat(),
            met: &[5],
            gives: [(Some(6), "3"); 2],
            head: 6,
            ships: Some([(Some(6), "3"); 2]),
        },
        Shape {
            name: "one of two",
            work: [
                front(told),
                vec![skips(1), Instr::abc(Op::MOV, 10, 0, 0)],
                walk_of(1, 0, &inner(10)),
            ]
            .concat(),
            met: &[],
            gives: [(None, "3"), (Some(8), "3")],
            head: 8,
            ships: Some([(None, "3"), (Some(8), "3")]),
        },
        Shape {
            name: "beside",
            work: [
                front(known),
                vec![Instr::abc(Op::MOV, 10, 0, 0)],
                count_to(1, 3, &reads_both),
            ]
            .concat(),
            met: &[10],
            gives: [(None, "12"); 2],
            head: 9,
            ships: Some([(Some(10), "2"); 2]),
        },
        Shape {
            name: "read ahead",
            work: [
                front(known),
                vec![Instr::abc(Op::MOV, 10, 0, 0)],
                walk_of(
                    1,
                    10,
                    &[
                        Instr::asbx(Op::LOADINT, 6, 0),
                        Instr::abc(Op::GETINDEX, 7, 0, 6),
                        Instr::abc(Op::ADD, 5, 5, 7),
                    ],
                ),
            ]
            .concat(),
            met: &[10],
            gives: [(None, "3"); 2],
            head: 7,
            // (The item was a number, and the list has none any more.)
            ships: Some([(Some(10), "0"); 2]),
        },
        Shape {
            name: "one way",
            work: [
                front(known),
                count_to(
                    12,
                    1,
                    &[vec![skips(6)], inner(0), walk_of(1, 0, &[one_more])].concat(),
                ),
            ]
            .concat(),
            met: &[],
            gives: [(None, "3"), (None, "6")],
            head: 8,
            ships: Some([(None, "3"), (None, "6")]),
        },
        Shape {
            name: "the other way",
            work: [
                front(known),
                count_to(
                    12,
                    1,
                    &[
                        vec![skips(7)],
                        inner(0),
                        vec![Instr::asbx(Op::JMP, 0, 1), one_more],
                        walk_of(1, 0, &[one_more]),
                    ]
                    .concat(),
                ),
            ]
            .concat(),
            met: &[],
            gives: [(None, "4"), (None, "6")],
            head: 8,
            ships: Some([(None, "4"), (None, "6")]),
        },
        Shape {
            name: "late",
            work: [
                front(Instr::abc(Op::NEWLIST, 0, 0, 0)),
                inner(0),
                count_to(1, 3, &gets_longer),
            ]
            .concat(),
            met: &[15],
            gives: [(None, "3"); 2],
            head: 0,
            ships: None,
        },
    ];
    let mut wrong = Vec::new();
    for shape in shapes {
        let (name, work) = (shape.name, &shape.work);
        let end = work.len() as u32;
        let op_at = |pc: u32| work[pc as usize].op();
        let back = vec![Instr::abc(Op::RET, 5, 0, 0)];
        let mut main = function(16, 1, [work.clone(), back].concat());
        main.constants = vec![
            Constant::Int(1),
            Constant::Str("len".into()),
            Constant::Str("go".into()),
        ];
        main.constants.extend([2, 3].map(Constant::Int));
        main.constants.push(Constant::Float(0.5));
        let (first, second) = (Operand::Const(3), Operand::Const(4));
        main.lists = vec![
            vec![Operand::Reg(0), first, second],
            vec![Operand::Const(0), first, second],
            vec![Operand::Const(5)],
            vec![Operand::Reg(0)],
        ];
        let m = module(main);
        let (receiver, right, lists) = (TagSet::LIST, TagSet::INT, Lists::INTS);
        let sites = (0..end).filter_map(|pc| {
            let ints = operands(TagSet::INT, TagSet::INT);
            let of_a_list = Seen::Operands {
                left: receiver,
                right,
                lists,
            };
            match op_at(pc) {
                Some(Op::ADD | Op::ADDK) => Some((pc, ints)),
                Some(Op::CALLM_L) if shape.met.contains(&pc) => {
                    Some((pc, Seen::Method { receiver, lists }))
                }
                _ if shape.met.contains(&pc) => Some((pc, of_a_list)),
                _ => None,
            }
        });
        let profile = profile_of(0, sites.collect());
        for (ships, mode, c) in [None, shape.ships]
            .into_iter()
            .take(1 + usize::from(shape.ships.is_some()))
            .flat_map(|ships| MODES.map(|mode| (ships, mode)))
            .flat_map(|(ships, mode)| [0, 1].map(|c| (ships, mode, c)))
        {
            let (due, ships) = (ships.unwrap_or(shape.gives), ships.is_some());
            let said = format!("{name}, {mode:?}, {c}, ships: {ships}");
            let bodies = match ships {
                true => Bodies::as_it_ships_from(&m, mode, &[1], &profile),
                false => Bodies::from_a_record(&m, mode, &[1], Some(&profile)),
            };
            let mut frame = regs(vec![Value::Int(1)]);
            frame[11] = Value::Int(c);
            if ships {
                // What the bytecode has by then: its lists have their numbers as such.
                let xs = Value::list(ints(&[1, 2, 3]));
                frame[10] = match name {
                    "one of two" if c == 0 => Value::list(vec![Value::float(0.5)]),
                    _ => xs.clone(),
                };
                let counts = op_at(shape.head) == Some(Op::STEPS);
                let (r, limit) = match op_at(shape.head - 1) {
                    Some(Op::FORPREP) if name != "beside" => (12, 1),
                    _ => (1, 3),
                };
                let of_the_loop = match counts {
                    true => ints(&[0, limit, 1, 0]),
                    false => vec![xs.clone(), xs.clone(), Value::Int(0), Value::Null],
                };
                for (n, v) in of_the_loop.into_iter().enumerate() {
                    frame[r + n] = v;
                }
                (frame[0], frame[5]) = (xs, Value::Int(0));
            }
            let calls = (0..end).rfind(|pc| op_at(*pc) == Some(Op::CALLM));
            let mut host = Recording {
                run_returns: vec![Stop::At(calls.map_or(0, |pc| pc + 1)); 3],
                run_puts: Some((0, Value::Int(9))),
                ..Recording::default()
            };
            let from = if ships { shape.head } else { 0 };
            let came = bodies.enter(from, &mut frame, PLENTY, &mut host);
            let (at, n) = due[c as usize];
            let want = (Stop::At(at.unwrap_or(end)), n.to_string());
            if (came.stop, frame[5].repr()) != want {
                let has = frame[5].repr();
                wrong.push(format!("{said}: {:?} {has}, and not {want:?}", came.stop));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A function of one argument that gives `x op x`.
fn of_itself(op: Op) -> Function {
    let work = [
        steps(0, 1),
        Instr::abc(op, 1, 0, 0),
        Instr::abc(Op::RET, 1, 0, 0),
    ];
    let mut f = function(2, 1, work.to_vec());
    f.kind = FuncKind::Pull;
    f
}

/// `xs = [item, item]; for i in 0..1 { out = xs.map(f); last = out[i] }; return out`, or `filter`, where `f`
/// gives `x op x`. The list is in `R0`, the function in `R1`, and the call has its registers from `R2` on.
fn walks(name: &str, op: Op, item: Constant) -> Module {
    let mut main = function(
        8,
        1,
        vec![
            steps(0, 1),
            Instr::abx(Op::CLOSURE, 1, 0),
            Instr::abc(Op::LISTOF, 0, 0, 0),
            Instr::asbx(Op::LOADINT, 4, 0),
            Instr::asbx(Op::LOADINT, 5, 1),
            Instr::asbx(Op::LOADINT, 6, 1),
            Instr::asbx(Op::FORPREP, 4, 6),
            steps(1, 1),
            Instr::abc(Op::MOV, 3, 1, 0),
            Instr::abc(Op::MOV, 2, 0, 0),
            Instr::abc(Op::CALLM, 2, 0, 1),
            Instr::abc(Op::GETINDEX, 3, 2, 7),
            Instr::asbx(Op::FORLOOP, 4, -6),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    main.constants = vec![Constant::Str(name.into()), item];
    main.lists = vec![vec![Operand::Const(1); 2]];
    main.children = vec![of_itself(op)];
    module(main)
}

/// The VM comes into a loop that walks a list, and brings one of its own. The text says that all
/// lists there have whole numbers as such. One that has them as values, or has floats, isn't an empty
/// one: the runtime walks it, or the body leaves.
#[test]
fn a_walk_asks_for_a_list_that_lies_another_way_than_the_text_says() {
    use super::called::{regs, Bodies, Closure, PLENTY};
    const HEAD: u32 = 7;
    const CALL: u32 = 10;
    for (name, op) in [("map", Op::ADD), ("filter", Op::EQ)] {
        let m = walks(name, op, Constant::Int(7));
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let bodies = Bodies::of(&m, mode, &[1, 1]);
            assert_eq!(
                bodies.rows[0].calls.len(),
                1,
                "{name}, {mode:?}: it's in place"
            );
            for (xs, is_expected) in [
                (Value::list(ints(&[1, 2])), true),
                (Value::list(Vec::new()), true),
                (list_of(ints(&[1, 2])), false),
                (Value::list(vec![Value::float(0.5)]), false),
            ] {
                let said = format!("{mode:?} {}.{name}", xs.repr());
                let want = match name {
                    "map" if xs.repr() != "[]" => "[2, 4]".to_string(),
                    _ => xs.repr(),
                };
                let mut f = Closure::of(&bodies, 1, Vec::new());
                let mut own = vec![xs, f.value(), Value::Null, Value::Null];
                own.extend(ints(&[0, 1, 1, 0]));
                let mut frame = regs(own);
                let mut host = Recording {
                    run_returns: vec![Stop::At(CALL + 1)],
                    run_writes: vec![vec![(2, Value::str("asked"))]],
                    ..Recording::default()
                };
                let came = bodies.enter(HEAD, &mut frame, PLENTY, &mut host);
                let asked = host.quick_calls.len() + host.run_calls.len();
                let did = format!("{:?} {}, asked {asked}", came.stop, frame[2].repr());
                // (There's no such item in a list of none.)
                let end = if want == "[]" { 11 } else { 13 };
                match is_expected {
                    true => assert_eq!(did, format!("At({end}) {want}, asked 0"), "{said}"),
                    false => {
                        let left = came.stop == Stop::At(HEAD) || came.stop == Stop::At(CALL);
                        assert!(left || asked > 0, "{said}: {did}");
                    }
                }
            }
        }
    }
}

/// What `map` gives lies by what the function gives, whatever it had of the list. What `filter` gives
/// lies as that one does. Each number goes where it belongs at once, and nobody looks through the list
/// once more.
#[test]
fn what_a_walk_makes_has_its_numbers_as_such() {
    use super::called::{regs, was_left_alone, Bodies, Closure, PLENTY};
    let (number, text) = (Constant::Int(3), Constant::Str("a".into()));
    for (name, op, item, due, has_numbers) in [
        ("map", Op::ADD, &number, "[6, 6]", true),
        ("map", Op::EQ, &number, "[true, true]", true),
        ("map", Op::EQ, &text, "[true, true]", true),
        ("filter", Op::EQ, &number, "[3, 3]", true),
        ("filter", Op::EQ, &text, "[\"a\", \"a\"]", false),
    ] {
        let m = walks(name, op, item.clone());
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let said = format!("{mode:?} [{item:?}; 2].{name} by {op:?}");
            let bodies = Bodies::of(&m, mode, &[1, 1]);
            let mut f = Closure::of(&bodies, 1, Vec::new());
            let mut frame = regs(vec![Value::Int(1)]);
            let mut host = Recording {
                function_returns: vec![Some(f.value())],
                ..Recording::default()
            };
            SETTLED.set(0);
            let came = bodies.enter(0, &mut frame, PLENTY, &mut host);
            let did = (came.stop, frame[2].repr(), is_flat(&frame[2]));
            assert_eq!(did, (Stop::At(13), due.to_string(), has_numbers), "{said}");
            was_left_alone(&host, &said);
            assert_eq!(SETTLED.get(), 0, "{said}");
        }
    }
}

/// The same with more items than a list has room for in its own block. Of `filter`, which says yes to
/// all of them, the runtime makes room for more, and the list stays one of numbers.
#[test]
fn a_walk_over_many_fills_one_list_of_numbers() {
    use super::called::{regs, Bodies, Closure, PLENTY};
    const HEAD: u32 = 7;
    for (name, op) in [("map", Op::ADD), ("filter", Op::EQ)] {
        let m = walks(name, op, Constant::Int(7));
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let bodies = Bodies::of(&m, mode, &[1, 1]);
            for n in [0i64, 1, 31, 32, 33, 64, 65, 200] {
                let said = format!("{mode:?} {name} of {n}");
                let all: Vec<i64> = (0..n).collect();
                let twice: Vec<i64> = all.iter().map(|x| x * 2).collect();
                let want = match name {
                    "map" => Value::list(ints(&twice)),
                    _ => Value::list(ints(&all)),
                };
                let mut f = Closure::of(&bodies, 1, Vec::new());
                let mut own = vec![Value::list(ints(&all)), f.value(), Value::Null, Value::Null];
                own.extend(ints(&[0, 1, 1, 0]));
                let mut frame = regs(own);
                let mut host = Recording::default();
                SETTLED.set(0);
                let came = bodies.enter(HEAD, &mut frame, PLENTY, &mut host);
                let end = if n == 0 { 11 } else { 13 };
                assert_eq!(came.stop, Stop::At(end), "{said}");
                assert_eq!(frame[2].repr(), want.repr(), "{said}");
                assert!(is_flat(&frame[2]), "{said}");
                assert_eq!(SETTLED.get(), 0, "{said}");
            }
        }
    }
}

/// What the program shows of a walk's function is of one kind, and nobody has a program where that's
/// wrong. So the analysis is made to be wrong here ([`cig_codegen::misled`]). No number comes to lie
/// among those of another kind: the body leaves in front of it, with a list that has those before it.
///
/// `map` has a function that gives what it gets, and `filter` one that says yes. With an analysis that
/// is wrong the runtime may have to do an instruction, and that's where such a run ends.
#[test]
fn a_walk_that_expects_another_kind_leaves_before_it_writes() {
    use super::called::{regs, Bodies, Closure, PLENTY};
    const HEAD: u32 = 7;
    const ELSEWHERE: Stop = Stop::At(99);
    let all = ints(&[3, 4, 5]);
    let parts: Vec<String> = (0..=3)
        .map(|n| Value::list(all[..n].to_vec()).repr())
        .collect();
    for (name, gives) in [
        ("map", vec![Instr::abc(Op::RET, 0, 0, 0)]),
        (
            "filter",
            vec![
                Instr::abc(Op::LOADBOOL, 1, 1, 0),
                Instr::abc(Op::RET, 1, 0, 0),
            ],
        ),
    ] {
        let mut m = walks(name, Op::EQ, Constant::Int(7));
        let mut f = function(2, 1, [vec![steps(0, 1)], gives].concat());
        f.kind = FuncKind::Pull;
        m.main.children = vec![f];
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let (mut left, mut ended) = (0, 0);
            for seed in 0..60 {
                let said = format!("{mode:?} {name}, misled by {seed}");
                let bodies = cig_codegen::misled(seed, || Bodies::of(&m, mode, &[1, 1]));
                let mut f = Closure::of(&bodies, 1, Vec::new());
                let mut own = vec![
                    Value::list(all.clone()),
                    f.value(),
                    Value::Null,
                    Value::Null,
                ];
                own.extend(ints(&[0, 1, 1, 0]));
                let mut frame = regs(own);
                let mut host = Recording {
                    run_returns: vec![ELSEWHERE; 4],
                    carry_returns: vec![(ELSEWHERE, None); 4],
                    ..Recording::default()
                };
                let came = bodies.enter(HEAD, &mut frame, PLENTY, &mut host);
                if came.stop == Stop::At(13) {
                    assert_eq!(frame[2].repr(), parts[3], "{said}");
                    ended += 1;
                } else {
                    left += 1;
                }
                let lists = frame.iter().filter(|v| matches!(v, Value::List(_)));
                for list in lists.map(Value::repr) {
                    assert!(parts.contains(&list), "{said}: {list}");
                }
            }
            assert!(
                left > 5 && ended > 5,
                "{mode:?} {name}: {left} left, {ended} came to the end"
            );
        }
    }
}

/// `xs = []; for i in 0..3 { n += xs.len(); o.go() }; return n`. The text shows nobody who puts
/// anything into `xs`, and `go` does so all the same. A list chooses how its items lie when it gets
/// the first one. So nobody knows anything of this one behind that call, and every turn asks anew.
#[test]
fn an_empty_list_may_become_any_other() {
    let mut f = function(
        9,
        1,
        vec![
            steps(0, 1),
            Instr::abc(Op::NEWLIST, 1, 0, 0),
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::asbx(Op::LOADINT, 4, 3),
            Instr::asbx(Op::LOADINT, 5, 1),
            Instr::asbx(Op::FORPREP, 3, 6),
            steps(1, 1),
            Instr::abc(Op::CALLM_L, 7, 0, 0),
            Instr::abc(Op::ADD, 2, 2, 7),
            Instr::abc(Op::MOV, 7, 0, 0),
            Instr::abc(Op::CALLM, 7, 1, 0),
            Instr::asbx(Op::FORLOOP, 3, -6),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    f.constants = ["len", "go"]
        .map(|name| Constant::Str(name.into()))
        .to_vec();
    f.lists = vec![vec![Operand::Reg(1)]];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for item in [
            Value::Int(9),
            Value::float(0.5),
            Value::bool(true),
            Value::str("a"),
        ] {
            let said = format!("{mode:?} {}", item.repr());
            let mut frame = vec![Value::Null; 9];
            let mut host = Recording {
                run_returns: vec![Stop::At(12); 3],
                run_writes: vec![vec![(7, Value::Null)]; 3],
                run_puts: Some((1, item)),
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(13), "{said}");
            assert_eq!(frame[2].repr(), "3", "{said}");
            assert_eq!(host.run_calls, [(11, 12); 3], "{said}");
        }
    }
}
