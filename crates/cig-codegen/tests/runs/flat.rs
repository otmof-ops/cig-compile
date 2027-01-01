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
/// runs in which all of them did take that back: the next build has a list of whole numbers, and
/// the runtime hears of it only for its memory. When a list comes with something left the body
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
                assert_eq!((asked(), APPENDED.with_borrow(Vec::len)), (0, 1), "{said}");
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
            }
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

/// `return xs[0]`, or `xs[-1]`, with no loop around it and nobody who can tell what `xs` has. A list of
/// numbers has no value there. It's made one of values, and the body leaves: the bytecode does the
/// rest. Whoever comes with that list again finds the item, and so does everybody with a list of
/// values. No guess has failed, so nobody counts it.
#[test]
fn a_list_of_numbers_that_is_read_outside_of_a_loop_is_made_one_of_values_on_the_way_out() {
    let lists: [fn() -> Vec<Value>; 5] = [
        || ints(&[4, 5]),
        || vec![Value::float(0.5), Value::float(1.5)],
        || vec![Value::bool(true)],
        || vec![Value::str("a text"), Value::Int(1)],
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
                let mut host = Recording::default();
                let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                assert!(host.quick_calls.is_empty(), "{mode:?} {}", xs.repr());
                assert_eq!(
                    ctx.flags & Context::LEFT_ON_A_GUESS,
                    0,
                    "{mode:?} {}",
                    xs.repr()
                );
                (stop, frame[2].repr(), MADE_PLAIN.with_borrow(Vec::len))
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
                let (was_flat, first) = (is_flat(&xs), run(&xs));
                assert!(item.is_none() || !is_flat(&xs), "{said}");
                let left = (Stop::At(1), "null".to_string(), 1);
                match item {
                    None => assert_eq!(first, left, "{said}"),
                    Some(item) => {
                        let read = (Stop::At(2), item, 0);
                        assert_eq!(first, if was_flat { left } else { read.clone() }, "{said}");
                        assert_eq!(run(&xs), read, "{said}: once more");
                    }
                }
                assert_eq!(holders(&xs), 1, "{said}");
            }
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
    // (Where it's called it doesn't read by an index: a function with no loop leaves for that.)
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
