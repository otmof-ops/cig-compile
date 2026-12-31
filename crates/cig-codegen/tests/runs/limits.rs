// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A loop that counts and reads lists at its index stops where the shortest of them ends, and no
//! turn asks whether there is such an item. The VM does the turn that has none: the body leaves
//! where that one begins, and not at the instruction that reads.

use super::*;
// The marks of a profile, and not of a context.
use crate::marked;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `s = 0; for i in start..n { work; s += xs[i] }; return s`, with `xs` in `R0`, `n` in `R1` and
/// another list in `R2`; `s` in `R3`, `i` in `R7`. Whatever is read by an index was a list each
/// time that somebody looked, so the loop's head asks for that.
fn sums(start: i16, work: &[Instr]) -> (Module, Profile) {
    let far = work.len() as i16 + 4;
    let first = [
        Instr::asbx(Op::LOADINT, 3, 0),
        Instr::asbx(Op::LOADINT, 4, start),
        Instr::abc(Op::MOV, 5, 1, 0),
        Instr::asbx(Op::LOADINT, 6, 1),
        Instr::asbx(Op::FORPREP, 4, far),
        steps(1, 1),
    ];
    let last = [
        Instr::abc(Op::GETINDEX, 8, 0, 7),
        Instr::abc(Op::ADD, 3, 3, 8),
        Instr::asbx(Op::FORLOOP, 4, -far),
        Instr::abc(Op::RET, 3, 0, 0),
    ];
    let code = [&first[..], work, &last].concat();
    let reads = (0u32..).zip(&code);
    let reads = reads.filter(|(_, instr)| instr.op() == Some(Op::GETINDEX));
    let seen = reads.map(|(pc, _)| (pc, operands(TagSet::LIST, TagSet::INT)));
    let seen = profile_of(0, seen.collect());
    (module(function(10, 3, code)), seen)
}

/// The loop's first instruction. With no work in the loop the one that reads is the next but one,
/// and the function's last one is this.
const HEAD: u32 = 5;
const READS: u32 = 6;
const END: u32 = 9;

struct Ran {
    stop: Stop,
    frame: Vec<Value>,
    /// How many steps are left of a hundred.
    left: i64,
}

fn run((m, seen): &(Module, Profile), mode: Mode, pc: u32, mut frame: Vec<Value>) -> Ran {
    let (code, rows) = load_from(m, Rule::Every, mode, Some(seen));
    let mut host = Recording::default();
    let (stop, ctx) = enter(&code, &rows, pc, &mut frame, 100, &mut host);
    Ran {
        stop,
        frame,
        left: ctx.steps_left,
    }
}

fn entering(xs: &Value, n: i64, other: &Value) -> Vec<Value> {
    let mut frame = vec![Value::Null; 10];
    (frame[0], frame[1], frame[2]) = (xs.clone(), Value::Int(n), other.clone());
    frame
}

/// As long as the loop goes, longer, too short by one, by two, by all, and empty. Where the list
/// ends first the VM gets the sum of the turns before, that turn's index in both of its registers,
/// and all steps but those of the turns that were made.
#[test]
fn a_loop_stops_where_its_list_ends() {
    for mode in MODES {
        for (start, len, n) in [
            (0, 3, 3),
            (0, 5, 3),
            (0, 2, 3),
            (0, 1, 3),
            (0, 0, 3),
            (0, 0, 0),
            (1, 3, 5),
            (2, 2, 5),
            (3, 2, 5),
            (3, 9, 3),
        ] {
            let said = format!("{mode:?}: {start}..{n} of {len}");
            let items: Vec<i64> = (0..len).map(|k| 10 + k).collect();
            let xs = list_of(ints(&items));
            let ran = run(&sums(start, &[]), mode, 0, entering(&xs, n, &Value::Null));
            let first = i64::from(start);
            let most = n.min(len).max(first);
            let sum: i64 = (first..most).map(|k| 10 + k).sum();
            let is_short = first < n && most < n;
            let stop = if is_short { HEAD } else { END };
            assert_eq!(ran.stop, Stop::At(stop), "{said}");
            assert_eq!(ran.frame[3].repr(), sum.to_string(), "{said}");
            assert_eq!(ran.left, 100 - (most - first), "{said}");
            if is_short {
                assert_eq!(ran.frame[4].repr(), most.to_string(), "{said}");
                assert_eq!(ran.frame[7].repr(), most.to_string(), "{said}");
            }
            drop(ran);
            assert_eq!(holders(&xs), 1, "{said}");
        }
    }
}

/// An index below zero counts from the end. A loop that begins with one asks in each turn, and the
/// body leaves where it reads, since no run met such an index there. Once machine code of the
/// function has lost, it takes what comes.
#[test]
fn a_loop_from_below_zero_asks_in_each_turn() {
    for mode in MODES {
        let xs = list_of(ints(&[1, 20, 300]));
        let (m, seen) = sums(-2, &[]);
        let lost = marked(seen.clone(), &[], &[], 1);
        for (seen, stop, sum) in [(seen, READS, "0"), (lost, END, "341")] {
            let ran = run(&(m.clone(), seen), mode, 0, entering(&xs, 2, &Value::Null));
            assert_eq!(ran.stop, Stop::At(stop), "{mode:?}");
            assert_eq!(ran.frame[3].repr(), sum, "{mode:?}");
        }
        // The fourth item from the end is none, and the bytecode says so where it reads.
        let ran = run(&sums(-4, &[]), mode, 0, entering(&xs, 2, &Value::Null));
        assert_eq!(ran.stop, Stop::At(READS), "{mode:?}");
    }
}

/// `s += ys[i]` in front of it: the shorter one says where the loop stops, whichever that is.
#[test]
fn the_shorter_of_two_lists_says_where_it_stops() {
    let work = [
        Instr::abc(Op::GETINDEX, 9, 2, 7),
        Instr::abc(Op::ADD, 3, 3, 9),
    ];
    for mode in MODES {
        for (x, y) in [(2, 4), (4, 2), (3, 3), (0, 4), (4, 0)] {
            let (xs, ys) = (
                list_of(ints(&[1, 2, 3, 4][..x])),
                list_of(ints(&[10, 20, 30, 40][..y])),
            );
            let ran = run(&sums(0, &work), mode, 0, entering(&xs, 4, &ys));
            let most = x.min(y) as i64;
            let sum: i64 = (1..=most).map(|k| 11 * k).sum();
            let said = format!("{mode:?} {x} {y}");
            assert_eq!(ran.stop, Stop::At(HEAD), "{said}");
            assert_eq!(ran.frame[3].repr(), sum.to_string(), "{said}");
            assert_eq!(ran.frame[7].repr(), most.to_string(), "{said}");
        }
    }
}

/// The VM comes in at the loop's head, at any turn: one that the list still has, the first one
/// that it hasn't, and one further on. There the body leaves before it did anything.
#[test]
fn a_run_that_comes_in_at_the_head_stops_there_too() {
    for mode in MODES {
        for (at, stop, sum) in [(1, END, "5"), (2, END, "3"), (3, HEAD, "0"), (7, HEAD, "0")] {
            let n = if stop == END { 3 } else { 9 };
            let xs = list_of(ints(&[1, 2, 3]));
            let mut frame = entering(&xs, n, &Value::Null);
            frame[3] = Value::Int(0);
            for (r, v) in [(4, at), (5, n), (6, 1), (7, at)] {
                frame[r] = Value::Int(v);
            }
            let ran = run(&sums(0, &[]), mode, HEAD, frame);
            let said = format!("{mode:?} from {at} to {n}");
            assert_eq!(ran.stop, Stop::At(stop), "{said}");
            assert_eq!(ran.frame[3].repr(), sum, "{said}");
            if stop == HEAD {
                assert_eq!(ran.left, 100, "{said}");
                assert_eq!(ran.frame[7].repr(), at.to_string(), "{said}");
            }
        }
    }
}

/// `if i == ys { break }` in front of the read: some turns don't read, and the ones that do ask.
#[test]
fn what_only_some_turns_read_stops_nobody() {
    // It leaves the loop, for its last instruction.
    let work = [
        Instr::abc(Op::EQ, 9, 7, 2),
        Instr::abx(Op::TESTN, 9, 1),
        Instr::asbx(Op::JMP, 0, 3),
    ];
    let m = sums(0, &work);
    for mode in MODES {
        let xs = list_of(ints(&[1, 2, 3]));
        // It leaves where the list ends, and in the turn behind that one.
        for (at, stop, sum) in [(3, END + 3, "6"), (4, READS + 3, "6")] {
            let ran = run(&m, mode, 0, entering(&xs, 9, &Value::Int(at)));
            assert_eq!(ran.stop, Stop::At(stop), "{mode:?} {at}");
            assert_eq!(ran.frame[3].repr(), sum, "{mode:?} {at}");
        }
    }
}

/// `s += ys[i]` in every turn, and `if i < at { s += xs[i] }` behind it. That `ys` has such an item
/// says nothing of `xs`.
#[test]
fn an_index_inside_of_one_list_may_be_outside_of_another() {
    let work = |at: i16| {
        [
            Instr::abc(Op::GETINDEX, 9, 2, 7),
            Instr::abc(Op::ADD, 3, 3, 9),
            Instr::asbx(Op::LOADINT, 8, at),
            Instr::abc(Op::LT, 9, 7, 8),
            Instr::abx(Op::TESTN, 9, 2),
        ]
    };
    for mode in MODES {
        for (at, stop, sum) in [(2, END + 5, "153"), (3, READS + 5, "63")] {
            // Behind the end of the short one lies what it had there.
            let xs = list_of(ints(&[1, 2, 3, 4, 5]));
            if let Value::List(items) = &xs {
                items.borrow_mut().truncate(2);
            }
            let ys = list_of(ints(&[10, 20, 30, 40, 50]));
            let ran = run(&sums(0, &work(at)), mode, 0, entering(&xs, 5, &ys));
            assert_eq!(ran.stop, Stop::At(stop), "{mode:?} {at}");
            assert_eq!(ran.frame[3].repr(), sum, "{mode:?} {at}");
        }
    }
}

/// `s = 0; for i in 0..n { s += xs[i]; if i == at { xs.remove(0) }; behind }; return s`.
fn removes(at: i16, behind: &[Instr]) -> (Module, Profile) {
    let far = behind.len() as i16 + 7;
    let first = [
        Instr::asbx(Op::LOADINT, 3, 0),
        Instr::asbx(Op::LOADINT, 4, 0),
        Instr::abc(Op::MOV, 5, 1, 0),
        Instr::asbx(Op::LOADINT, 6, 1),
        Instr::asbx(Op::FORPREP, 4, far),
        steps(1, 1),
        Instr::abc(Op::GETINDEX, 8, 0, 7),
        Instr::abc(Op::ADD, 3, 3, 8),
        Instr::asbx(Op::LOADINT, 9, at),
        Instr::abc(Op::NEJ, 7, 9, 1),
        Instr::abc(Op::CALLM_L, 8, 0, 0),
    ];
    let ends = [
        Instr::asbx(Op::FORLOOP, 4, -far),
        Instr::abc(Op::RET, 3, 0, 0),
    ];
    let mut main = function(10, 3, [&first[..], behind, &ends].concat());
    main.constants = vec![Constant::Str("remove".into()), Constant::Int(0)];
    main.lists = vec![vec![Operand::Reg(0), Operand::Const(1)]];
    let seen = profile_of(0, vec![(6, operands(TagSet::LIST, TagSet::INT))]);
    (module(main), seen)
}

/// The runtime makes the list shorter in the second turn, and that one asks for it once more before
/// the next one begins. So the loop stops where the list ends by then, with nothing read behind its
/// end. The other turns ask for nothing.
#[test]
fn a_list_that_a_turn_makes_shorter_stops_the_loop_sooner() {
    let (m, seen) = removes(1, &[]);
    for mode in MODES {
        let (code, rows) = load_from(&m, Rule::Every, mode, Some(&seen));
        // As long as the loop goes, longer by one, and by two.
        for (len, stop, sum) in [(4, HEAD, 60), (5, 12, 100), (6, 12, 100)] {
            let items: Vec<i64> = (1..=len).map(|k| 10 * k).collect();
            let xs = list_of(ints(&items));
            let mut frame = entering(&xs, 4, &Value::Null);
            let mut host = Recording {
                builtin_returns: vec![Came::Back(Value::Int(0))],
                builtin_shortens: Some(xs.clone()),
                ..Recording::default()
            };
            let (came, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let said = format!("{mode:?}: {len} items");
            let wanted = (Stop::At(stop), &*sum.to_string());
            assert_eq!((came, &*frame[3].repr()), wanted, "{said}");
            assert_eq!(host.builtin_calls.len(), 1, "{said}");
            assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0, "{said}");
            drop(host);
            // Behind the loop nobody reads the register that had it.
            let left = if stop == HEAD { 2 } else { 1 };
            assert_eq!(holders(&xs), left, "{said}");
        }
    }
}

/// `xs[i] = s` behind it: a turn begins with an index that the list has, and where that turn has made
/// it shorter it may have it no longer.
#[test]
fn a_turn_that_made_its_list_shorter_asks_for_its_own_index_again() {
    let (m, seen) = removes(3, &[Instr::abc(Op::SETINDEX, 0, 7, 3)]);
    const WRITES: u32 = 11;
    for mode in MODES {
        let (code, rows) = load_from(&m, Rule::Every, mode, Some(&seen));
        for (len, stop, items) in [(4, WRITES, "[10, 30, 60]"), (5, 13, "[10, 30, 60, 100]")] {
            let xs = list_of(ints(&(1..=len).map(|k| 10 * k).collect::<Vec<i64>>()));
            let mut frame = entering(&xs, 4, &Value::Null);
            let mut host = Recording {
                builtin_returns: vec![Came::Back(Value::Int(0))],
                builtin_shortens: Some(xs.clone()),
                ..Recording::default()
            };
            let (came, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let said = format!("{mode:?}: {len} items");
            assert_eq!((came, &*xs.repr()), (Stop::At(stop), items), "{said}");
        }
    }
}
