// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A field that every turn of a loop reads is read once, in front of it, and so is the head of a
//! list that lies in it. What isn't as it was expected is found there, before the first turn.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// The loop's first instruction, and the one that reads the field where nothing stands in front of it.
const HEAD: u32 = 10;
const READS: u32 = 11;

/// `o = [{of: [1], by: 1}][0]; s = 0; for i in 0..n { work; s += o.of[i]; behind }; return s`, with `o`
/// in `R0`, `n` in `R1`, `s` in `R3` and `i` in `R7`. The tests come in at the loop, as the VM does, with
/// a record of their own: the literal says what the body expects there.
fn sums(work: &[Instr], behind: &[Instr]) -> Module {
    let far = (work.len() + behind.len()) as i16 + 5;
    let first = [
        Instr::abc(Op::LISTOF, 8, 0, 0),
        Instr::abc(Op::MAPOF, 9, 1, 0),
        Instr::abc(Op::LISTOF, 10, 2, 0),
        Instr::asbx(Op::LOADINT, 2, 0),
        Instr::abc(Op::GETINDEX, 0, 10, 2),
        Instr::asbx(Op::LOADINT, 3, 0),
        Instr::asbx(Op::LOADINT, 4, 0),
        Instr::abc(Op::MOV, 5, 1, 0),
        Instr::asbx(Op::LOADINT, 6, 1),
        Instr::asbx(Op::FORPREP, 4, far),
        steps(1, 1),
    ];
    let reads = [
        Instr::abc(Op::GETFIELD, 8, 0, 0),
        Instr::abc(Op::GETINDEX, 8, 8, 7),
        Instr::abc(Op::ADD, 3, 3, 8),
    ];
    let ends = [
        Instr::asbx(Op::FORLOOP, 4, -far),
        Instr::abc(Op::RET, 3, 0, 0),
    ];
    let mut f = function(12, 2, [&first[..], work, &reads, behind, &ends].concat());
    let names = ["of", "by"].map(|name| Constant::Str(name.to_string()));
    f.constants = names.into_iter().chain([Constant::Int(1)]).collect();
    let pairs = [
        Operand::Const(0),
        Operand::Reg(8),
        Operand::Const(1),
        Operand::Const(2),
    ];
    f.lists = vec![
        vec![Operand::Const(2)],
        pairs.to_vec(),
        vec![Operand::Reg(9)],
    ];
    module(f)
}

/// A list like the literal's, whose whole numbers lie as such.
fn numbers(items: &[i64]) -> Value {
    Value::list(ints(items))
}

/// Such a record, all in one block.
fn holding(of: Value) -> Value {
    whole(&record(&[("of", of), ("by", Value::Int(1))]))
}

struct Ran {
    stop: Stop,
    sum: String,
    /// How many steps are left of a hundred.
    left: i64,
}

/// The loop at its first turn of `n`.
fn run(m: &Module, mode: Mode, o: &Value, n: i64, other: &Value) -> Ran {
    run_on(m, mode, o, n, other, &mut Recording::default())
}

fn run_on(m: &Module, mode: Mode, o: &Value, n: i64, other: &Value, host: &mut Recording) -> Ran {
    let (code, rows) = load(m, Rule::Every, mode);
    let mut frame = vec![Value::Null; 12];
    (frame[0], frame[1], frame[11]) = (o.clone(), Value::Int(n), other.clone());
    for (r, k) in [(3, 0), (4, 0), (5, n), (6, 1), (7, 0)] {
        frame[r] = Value::Int(k);
    }
    host.sites = vec![0; m.main.instrs.len()];
    host.sites[1] = u64::from(shape_of(&holding(Value::Null)));
    let (stop, ctx) = enter(&code, &rows, HEAD, &mut frame, 100, host);
    Ran {
        stop,
        sum: frame[3].repr(),
        left: ctx.steps_left,
    }
}

/// As many turns as there are items, fewer, and more: where the list ends first the body stops at
/// the turn that has none, as it does with a list in a register.
#[test]
fn a_list_in_a_field_is_read_to_its_end() {
    let m = sums(&[], &[]);
    let end = m.main.instrs.len() as u32 - 1;
    for mode in MODES {
        for (len, n) in [(3, 3), (5, 3), (2, 3), (0, 3), (1, 1)] {
            let said = format!("{mode:?}: {n} of {len}");
            let items: Vec<i64> = (0..len).map(|k| 10 + k).collect();
            let xs = numbers(&items);
            let o = holding(xs.clone());
            let ran = run(&m, mode, &o, n, &Value::Null);
            let most = n.min(len);
            let sum: i64 = (0..most).map(|k| 10 + k).sum();
            let stop = if most < n { HEAD } else { end };
            assert_eq!(ran.stop, Stop::At(stop), "{said}");
            assert_eq!(ran.sum, sum.to_string(), "{said}");
            assert_eq!(ran.left, 100 - most, "{said}");
            assert_eq!((holders(&xs), holders(&o)), (2, 1), "{said}");
        }
    }
}

/// The field has something else, or the record is another one: the body leaves in front of the first
/// turn, and has taken no step of it.
#[test]
fn what_isnt_as_expected_is_found_in_front_of_the_loop() {
    let m = sums(&[], &[]);
    let other = record(&[("by", Value::Int(1)), ("of", numbers(&[1]))]);
    for mode in MODES {
        let odd = [Value::Null, Value::Int(3), Value::Str("text".into())];
        let odd = odd.into_iter().map(holding).chain([whole(&other)]);
        for o in odd {
            let said = format!("{mode:?}: {}", o.repr());
            let ran = run(&m, mode, &o, 2, &Value::Null);
            assert_eq!((ran.stop, ran.left), (Stop::At(HEAD), 100), "{said}");
            assert_eq!(holders(&o), 1, "{said}");
        }
    }
}

/// `if i == 1 { o.of = other }` in front of it: the loop writes a field of that name, so each turn
/// reads it, and the new list has its say in the same turn.
#[test]
fn a_field_that_the_loop_writes_is_read_in_every_turn() {
    let work = [
        Instr::asbx(Op::LOADINT, 9, 1),
        Instr::abc(Op::NEJ, 7, 9, 1),
        Instr::abc(Op::SETFIELD, 0, 0, 11),
    ];
    let m = sums(&work, &[]);
    let end = m.main.instrs.len() as u32 - 1;
    for mode in MODES {
        let (xs, ys) = (numbers(&[1, 20, 300]), numbers(&[4000, 5000, 6000]));
        let o = holding(xs.clone());
        let ran = run(&m, mode, &o, 3, &ys);
        assert_eq!(
            (ran.stop, &ran.sum[..]),
            (Stop::At(end), "11001"),
            "{mode:?}"
        );
        assert_eq!((holders(&xs), holders(&ys)), (1, 2), "{mode:?}");
        // One that is no list is found where it's read.
        let o = holding(xs.clone());
        let ran = run(&m, mode, &o, 3, &Value::Int(7));
        let reads = READS + work.len() as u32;
        assert!(matches!(ran.stop, Stop::At(at) if at >= reads), "{mode:?}");
        assert_eq!(ran.sum, "1", "{mode:?}");
    }
}

/// `if i == 1 { o.of.remove(0) }` behind it, and the same as with a list in a register: the turn that
/// made it shorter asks how long it is by then.
#[test]
fn a_list_in_a_field_that_a_turn_makes_shorter_stops_the_loop_sooner() {
    let behind = [
        Instr::asbx(Op::LOADINT, 9, 1),
        Instr::abc(Op::NEJ, 7, 9, 2),
        Instr::abc(Op::GETFIELD, 9, 0, 0),
        Instr::abc(Op::CALLM_L, 9, 3, 3),
    ];
    let mut m = sums(&[], &behind);
    m.main.constants.push(Constant::Str("remove".into()));
    m.main.lists.push(vec![Operand::Reg(9), Operand::Const(2)]);
    let end = m.main.instrs.len() as u32 - 1;
    for mode in MODES {
        for (len, stop, sum) in [(4, HEAD, 60), (5, end, 100)] {
            let items: Vec<i64> = (1..=len).map(|k| 10 * k).collect();
            let xs = numbers(&items);
            let o = holding(xs.clone());
            let mut host = Recording {
                builtin_returns: vec![Came::Back(Value::Int(0))],
                builtin_shortens: Some(xs.clone()),
                ..Recording::default()
            };
            let ran = run_on(&m, mode, &o, 4, &Value::Null, &mut host);
            let said = format!("{mode:?}: {len} items");
            assert_eq!(
                (ran.stop, &*ran.sum),
                (Stop::At(stop), &*sum.to_string()),
                "{said}"
            );
            assert_eq!(host.builtin_calls.len(), 1, "{said}");
        }
    }
}

/// `o.by = o.by + 1; s = 0; for i in 0..n { s = s + o.of + o.by }; return s`, in a program whose records
/// have a whole number or a float there. In front of the loop the number is taken for a float, and a
/// whole one goes on beside that. Both come to the loop, and neither leaves there.
#[test]
fn a_number_in_a_field_comes_to_a_loop_as_either_kind() {
    const END: u32 = 14;
    let mut f = function(
        9,
        2,
        vec![
            Instr::abc(Op::GETFIELD, 2, 0, 1),
            Instr::abc(Op::ADDK, 2, 2, 2),
            Instr::abc(Op::SETFIELD, 0, 1, 2),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::asbx(Op::LOADINT, 4, 0),
            Instr::abc(Op::MOV, 5, 1, 0),
            Instr::asbx(Op::LOADINT, 6, 1),
            Instr::asbx(Op::FORPREP, 4, 6),
            steps(1, 1),
            Instr::abc(Op::GETFIELD, 8, 0, 0),
            Instr::abc(Op::ADD, 3, 3, 8),
            Instr::abc(Op::GETFIELD, 8, 0, 1),
            Instr::abc(Op::ADD, 3, 3, 8),
            Instr::asbx(Op::FORLOOP, 4, -6),
            Instr::abc(Op::RET, 3, 0, 0),
        ],
    );
    let names = ["of", "by"].map(|name| Constant::Str(name.to_string()));
    f.constants = names.iter().cloned().chain([Constant::Int(1)]).collect();
    let mut makes = function(
        2,
        0,
        vec![
            Instr::abc(Op::MAPOF, 0, 0, 0),
            Instr::abc(Op::MAPOF, 1, 1, 0),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    );
    let numbers = [Constant::Int(1), Constant::Float(0.5)];
    makes.constants = names.into_iter().chain(numbers).collect();
    makes.lists = [2, 3]
        .map(|by| [0, 2, 1, by].map(Operand::Const).to_vec())
        .to_vec();
    f.children = vec![makes];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (by, sum) in [(Value::Int(1), "9"), (Value::float(1.5), "10.5")] {
            let said = format!("{mode:?}: {}", by.repr());
            let o = whole(&record(&[("of", Value::Int(1)), ("by", by)]));
            let mut frame = vec![Value::Null; 9];
            (frame[0], frame[1]) = (o.clone(), Value::Int(3));
            let mut host = Recording {
                sites: vec![0; END as usize + 1],
                ..Recording::default()
            };
            for (pc, place) in [(0, 1), (2, 1), (9, 0), (11, 1)] {
                host.sites[pc] = found(shape_of(&o), place);
            }
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let is = (stop, frame[3].repr(), ctx.steps_left);
            assert_eq!(is, (Stop::At(END), sum.to_string(), 97), "{said}");
            super::called::was_left_alone(&host, &said);
        }
    }
}
