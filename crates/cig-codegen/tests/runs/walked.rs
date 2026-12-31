// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Loops over a list that machine code begins by itself. The loop's register has the list
//! itself, whatever becomes of the register it came from.

use super::called::{regs, was_left_alone, Bodies, Closure, PLENTY};
use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `for x in xs { work; s += x }`, with `xs` in `R0`, the loop's registers from `R1` on and
/// `s` in `R5`. If the kind of `xs` is known, an item of it was read in front of the loop.
struct Walk {
    m: Module,
    is_known: bool,
    /// The pc of the `iterprep`. Behind it is the `iternext`, and what is done behind the
    /// loop six further.
    at: u32,
}

impl Walk {
    fn both(work: Instr, after: &[Instr]) -> [Walk; 2] {
        [true, false].map(|is_known| {
            let first = [Instr::asbx(Op::LOADINT, 5, 0)];
            let asks = [Instr::abc(Op::GETINDEX, 6, 0, 5)];
            let asks = match is_known {
                true => &asks[..],
                false => &[],
            };
            let all = [
                Instr::abc(Op::MOV, 1, 0, 0),
                Instr::abc(Op::ITERPREP, 1, 0, 0),
                Instr::asbx(Op::ITERNEXT, 1, 4),
                steps(1, 1),
                work,
                Instr::abc(Op::ADD, 5, 5, 4),
                Instr::asbx(Op::LOOP, 0, -5),
            ];
            let end = [Instr::abc(Op::RET, 5, 0, 0)];
            let code = [&first[..], asks, &all, after, &end].concat();
            Walk {
                m: module(function(8, 1, code)),
                is_known,
                at: 2 + asks.len() as u32,
            }
        })
    }

    fn end(&self) -> u32 {
        self.at + 6
    }
}

fn nothing() -> Instr {
    Instr::abc(Op::NOP, 0, 0, 0)
}

fn frame_with(xs: &Value) -> Vec<Value> {
    let mut frame = vec![Value::Null; 8];
    frame[0] = xs.clone();
    frame
}

/// The runtime's part of an `iterprep`: a list of what there is to visit, and the index.
fn prepared(items: Value) -> Vec<(u32, Value)> {
    vec![(2, items), (3, Value::Int(0))]
}

fn is_the_same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::List(a), Value::List(b)) => cigscript::held::Held::ptr_eq(a, b),
        _ => false,
    }
}

#[test]
fn a_loop_that_writes_to_no_list_begins_with_nobodys_help() {
    for walk in Walk::both(nothing(), &[]) {
        for mode in MODES {
            for n in [0, 1, 3, 40] {
                if n == 0 && walk.is_known {
                    continue;
                }
                let (code, rows) = load(&walk.m, Rule::Every, mode);
                let items: Vec<i64> = (1..=n).collect();
                let xs = list_of(ints(&items));
                let mut frame = frame_with(&xs);
                let mut host = Recording::default();
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
                let sum = (n * (n + 1) / 2).to_string();
                assert_eq!(
                    (stop, frame[5].repr()),
                    (Stop::At(walk.end()), sum),
                    "{mode:?}"
                );
                was_left_alone(&host, &format!("{mode:?} {n}"));
                drop(frame);
                assert_eq!(holders(&xs), 1, "{mode:?} {n}: nobody else has it");
            }
        }
    }
}

/// `xs = null` in each turn: the loop has the list still, and gives it back.
#[test]
fn a_list_that_only_the_loop_has_is_there_until_its_end() {
    // Somebody reads the register behind the loop, so the null comes to its place.
    let reads = Instr::abc(Op::MOV, 6, 0, 0);
    for walk in Walk::both(Instr::abc(Op::LOADNULL, 0, 0, 0), &[reads]) {
        for mode in MODES {
            let (code, rows) = load(&walk.m, Rule::Every, mode);
            let xs = list_of(ints(&[5, 6, 7]));
            let mut frame = frame_with(&xs);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            let sum = (stop, frame[5].repr());
            assert_eq!(sum, (Stop::At(walk.end() + 1), "18".into()), "{mode:?}");
            assert_eq!(frame[0].repr(), "null", "{mode:?}");
            drop(frame);
            assert_eq!(holders(&xs), 1, "{mode:?}");
        }
    }
}

/// The body ends in the middle of the loop, for want of steps: the bytecode finds the list in
/// the loop's register, with a holder for it, and the index. It writes to no list either.
#[test]
fn the_bytecode_goes_on_with_the_list_itself() {
    for walk in Walk::both(nothing(), &[]) {
        for mode in MODES {
            let (code, rows) = load(&walk.m, Rule::Every, mode);
            let xs = list_of(ints(&[5, 6, 7]));
            let mut frame = frame_with(&xs);
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 2, &mut host);
            assert_eq!(stop, Stop::At(walk.at + 2), "{mode:?}: no third step");
            assert!(is_the_same(&frame[2], &xs), "{mode:?}: {}", frame[2].repr());
            let said = [3, 4, 5].map(|r: usize| frame[r].repr());
            assert_eq!(said, ["3", "7", "11"], "{mode:?}");
            // The test's, and one for each register that has it.
            let own = frame.iter().filter(|v| is_the_same(v, &xs)).count();
            assert_eq!(holders(&xs), 1 + own, "{mode:?}");
            // The VM comes back at the `iternext` with whatever list it has there.
            let next = walk.at + 1;
            let (stop, _) = enter(&code, &rows, next, &mut frame, 1_000, &mut host);
            let sum = (stop, frame[5].repr());
            assert_eq!(sum, (Stop::At(walk.end()), "11".into()), "{mode:?}");
            drop(frame);
            assert_eq!(holders(&xs), 1, "{mode:?}");
        }
    }
}

/// `for x in xs { ys[n] = x; s += x }; return s`, with `xs` in `R0`, the loop's registers from `R1`
/// on, `s` in `R5`, `ys` in `R6` and `n` in `R7`.
fn writes_to_another() -> Module {
    module(function(
        8,
        8,
        vec![
            Instr::asbx(Op::LOADINT, 5, 0),
            Instr::abc(Op::MOV, 1, 0, 0),
            Instr::abc(Op::ITERPREP, 1, 0, 0),
            Instr::asbx(Op::ITERNEXT, 1, 4),
            steps(1, 1),
            Instr::abc(Op::SETINDEX, 6, 7, 4),
            Instr::abc(Op::ADD, 5, 5, 4),
            Instr::asbx(Op::LOOP, 0, -5),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    ))
}

/// Where the other one is another list, nobody's help is asked for. Where it's the same one the
/// runtime makes the copy, and the loop sees none of what it writes. So it does where nobody ever
/// looked at the register: machine code looks when the loop begins.
#[test]
fn a_loop_that_writes_to_a_list_looks_whether_it_walks_that_one() {
    for mode in MODES {
        let (code, rows) = load(&writes_to_another(), Rule::Every, mode);
        let (xs, ys) = (list_of(ints(&[5, 6, 7])), list_of(ints(&[0, 0])));
        for is_another in [true, false] {
            let written = if is_another { &ys } else { &xs };
            let mut frame = frame_with(&xs);
            (frame[6], frame[7]) = (written.clone(), Value::Int(1));
            let copy = list_of(ints(&[5, 6, 7]));
            let mut host = Recording::default();
            if !is_another {
                host.run_returns = vec![Stop::At(3)];
                host.run_writes = vec![prepared(copy.clone())];
            }
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
            let said = format!("{mode:?} {is_another}");
            assert_eq!(
                (stop, frame[5].repr()),
                (Stop::At(8), "18".into()),
                "{said}"
            );
            if is_another {
                was_left_alone(&host, &said);
            }
            drop(frame);
            let all = [&xs, &ys, &copy].map(holders);
            assert_eq!(all, [1; 3], "{said}");
        }
        assert_eq!(
            (xs.repr(), ys.repr()),
            ("[5, 7, 7]".into(), "[0, 7]".into())
        );
    }
}

/// The bytecode goes on in the middle of such a loop with the list itself, which it doesn't write
/// to either.
#[test]
fn the_bytecode_goes_on_with_the_list_that_a_loop_does_not_write_to() {
    for mode in MODES {
        let (code, rows) = load(&writes_to_another(), Rule::Every, mode);
        let (xs, ys) = (list_of(ints(&[5, 6, 7])), list_of(ints(&[0, 0])));
        let mut frame = frame_with(&xs);
        (frame[6], frame[7]) = (ys.clone(), Value::Int(0));
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 2, &mut host);
        assert_eq!(stop, Stop::At(4), "{mode:?}: no third step");
        assert!(is_the_same(&frame[2], &xs), "{mode:?}");
        assert_eq!((frame[5].repr(), ys.repr()), ("11".into(), "[6, 0]".into()));
        let (stop, _) = enter(&code, &rows, 3, &mut frame, 1_000, &mut host);
        assert_eq!(
            (stop, frame[5].repr()),
            (Stop::At(8), "11".into()),
            "{mode:?}"
        );
        drop(frame);
        assert_eq!([&xs, &ys].map(holders), [1; 2], "{mode:?}");
    }
}

/// A text is the runtime's to take apart, and the loop goes on in its machine code with the
/// list that it left. Whatever it is that a loop can't walk is an error of the `iterprep`.
#[test]
fn what_is_no_list_is_the_runtimes_to_begin() {
    let [_, walk] = Walk::both(nothing(), &[]);
    for mode in MODES {
        let (code, rows) = load(&walk.m, Rule::Every, mode);
        let made = list_of(ints(&[8, 9]));
        let mut frame = frame_with(&Value::str("whatever"));
        let mut host = Recording {
            run_returns: vec![Stop::At(walk.at + 1)],
            run_writes: vec![prepared(made.clone())],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        let sum = (stop, frame[5].repr());
        assert_eq!(sum, (Stop::At(walk.end()), "17".into()), "{mode:?}");
        drop(frame);
        assert_eq!(holders(&made), 1, "{mode:?}");
        let mut frame = frame_with(&Value::Int(3));
        let mut host = Recording {
            run_returns: vec![Stop::Raised(walk.at)],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::Raised(walk.at), "{mode:?}");
    }
}

/// `v = m[0]; [0][0]; for x in xs { s += x }; return [s, v]`, where the list `[0]` lies in the
/// place that the loop has its index in. It goes there, and that may be the end of what `v` is
/// lent: a body that has to leave for that leaves in front of the `iterprep`. Behind it the
/// bytecode would look for a list in a register that has none yet.
#[test]
fn what_lies_in_the_place_of_the_index_goes_before_the_loop_begins() {
    let mut f = function(
        9,
        2,
        vec![
            Instr::asbx(Op::LOADINT, 6, 0),
            Instr::abc(Op::GETINDEX, 7, 1, 6),
            Instr::abc(Op::LISTOF, 4, 0, 0),
            Instr::abc(Op::GETINDEX, 8, 4, 6),
            Instr::abc(Op::MOV, 2, 0, 0),
            Instr::abc(Op::ITERPREP, 2, 0, 0),
            Instr::asbx(Op::ITERNEXT, 2, 3),
            steps(1, 1),
            Instr::abc(Op::ADD, 6, 6, 5),
            Instr::asbx(Op::LOOP, 0, -4),
            Instr::abc(Op::LISTOF, 2, 1, 0),
            Instr::abc(Op::RET, 2, 0, 0),
        ],
    );
    f.lists = vec![
        vec![Operand::Reg(6)],
        vec![Operand::Reg(6), Operand::Reg(7)],
    ];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let (xs, v) = (list_of(ints(&[5, 6, 7])), list_of(ints(&[1])));
        let mut frame = vec![Value::Null; 9];
        (frame[0], frame[1]) = (xs.clone(), list_of(vec![v.clone()]));
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        let made = (stop, frame[2].repr());
        assert_eq!(made, (Stop::At(11), "[18, [1]]".into()), "{mode:?}");
        assert!(host.run_calls.is_empty(), "{mode:?}: {:?}", host.run_calls);
        drop(frame);
        assert_eq!((holders(&xs), holders(&v)), (1, 1), "{mode:?}");
    }
}

/// Which loops of these are begun so, by the bytecode alone.
#[test]
fn a_loop_that_may_write_to_a_list_is_the_runtimes_to_begin() {
    let setindex = Instr::abc(Op::SETINDEX, 0, 6, 4);
    let append = Instr::abc(Op::APPENDLIST, 0, 4, 0);
    for (work, asked) in [(nothing(), 0), (setindex, 1), (append, 1)] {
        let [_, walk] = Walk::both(work, &[]);
        let (code, rows) = load(&walk.m, Rule::Every, Mode::Walked);
        let mut frame = frame_with(&list_of(Vec::new()));
        let mut host = Recording {
            run_returns: vec![Stop::At(walk.at + 1)],
            run_writes: vec![prepared(list_of(Vec::new()))],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1_000, &mut host);
        assert_eq!(stop, Stop::At(walk.end()), "{work:?}");
        assert_eq!(host.run_calls.len(), asked, "{work:?}");
    }
}

/// `f = g; for i in 0..1 { out = xs.map(f) }; snuff out`: `xs` is in `R0`, `f` in `R1`, and the call
/// has its registers from `R2` on. `g` doubles what it's given. Function 2 squares it, and nobody
/// hands that over. The loop begins at pc 6, and the call is at pc 9.
fn maps_by_a_name() -> Module {
    let of_one = |op| {
        let work = [Instr::abc(op, 1, 0, 0), Instr::abc(Op::RET, 1, 0, 0)];
        let mut f = function(2, 1, [&[steps(0, 1)], &work[..]].concat());
        f.kind = FuncKind::Pull;
        f
    };
    let work = vec![
        steps(0, 1),
        Instr::abx(Op::CLOSURE, 1, 0),
        Instr::asbx(Op::LOADINT, 4, 0),
        Instr::asbx(Op::LOADINT, 5, 1),
        Instr::asbx(Op::LOADINT, 6, 1),
        Instr::asbx(Op::FORPREP, 4, 5),
        steps(1, 1),
        Instr::abc(Op::MOV, 3, 1, 0),
        Instr::abc(Op::MOV, 2, 0, 0),
        Instr::abc(Op::CALLM, 2, 0, 1),
        Instr::asbx(Op::FORLOOP, 4, -5),
        Instr::abc(Op::RET, 2, 0, 0),
    ];
    let mut main = function(8, 1, work);
    main.constants = vec![Constant::Str("map".into())];
    main.children = vec![of_one(Op::ADD), of_one(Op::MUL)];
    module(main)
}

/// The function's register is written at one place alone, so the compiler takes it for that one.
/// The body asks all the same. Where another is there the call is the bytecode's. (That takes a
/// frame made by hand: no script has bytecode that brings one there.)
#[test]
fn a_walk_asks_which_function_its_register_has() {
    let m = maps_by_a_name();
    for mode in MODES {
        let bodies = Bodies::of(&m, mode, &[1, 1, 1]);
        let walk = cig_native::Placed {
            within: 0,
            pc: 9,
            func: 1,
        };
        assert_eq!(bodies.rows[0].calls, [walk], "{mode:?}: it is in place");
        for (func, stop, gave) in [(1, 11, "[2, 4, 6]"), (2, 9, "[1, 2, 3]")] {
            let said = format!("{mode:?}, function {func}");
            let mut f = Closure::of(&bodies, func, Vec::new());
            let mut own = vec![
                list_of(ints(&[1, 2, 3])),
                f.value(),
                Value::Null,
                Value::Null,
            ];
            own.extend(ints(&[0, 1, 1, 0]));
            let mut regs = regs(own);
            let mut host = Recording::default();
            let came = bodies.enter(6, &mut regs, PLENTY, &mut host);
            let gives = regs[2].repr();
            assert_eq!((came.stop, &*gives), (Stop::At(stop), gave), "{said}");
            was_left_alone(&host, &said);
        }
    }
}
