// SPDX-FileCopyrightText: 2027 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A loop that keeps the largest of a list, or the smallest. On most turns the variable stays what
//! it was, and nobody writes it then (decision 0060, section 6). So what it has at the end are the
//! very bits of one of those that it was given: which of two zeros, and the int or the float. What
//! isn't a number has no order with any, which is the bytecode's to say. It finds the variable as it
//! was before that turn.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// Where the loop compares, and where it comes back.
const ASKS: u32 = 6;
const BACK: u32 = 9;

/// By what the loop passes over an item, and whether that is on the left of it. The variable has the
/// first of the largest, the first of the smallest, and the last of each.
const LOOPS: [(Op, bool); 4] = [
    (Op::LEJ, true),
    (Op::LEJ, false),
    (Op::LTJ, true),
    (Op::LTJ, false),
];

/// `fn(xs, m) { for i in 0..n { if not (xs[i] op m) { m = xs[i] } }; return m }`, or `m op xs[i]`.
fn keeps((op, item_is_left): (Op, bool), n: usize) -> Module {
    let (x, y) = if item_is_left { (6, 1) } else { (1, 6) };
    module(function(
        7,
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::asbx(Op::LOADINT, 3, n as i16),
            Instr::asbx(Op::LOADINT, 4, 1),
            Instr::asbx(Op::FORPREP, 2, 5),
            steps(1, 1),
            Instr::abc(Op::GETINDEX, 6, 0, 5),
            Instr::abc(op, x, y, 1),
            Instr::abc(Op::MOV, 1, 6, 0),
            Instr::asbx(Op::FORLOOP, 2, -5),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    ))
}

/// A number by its kind and its bits.
fn bits(v: &Value) -> (bool, u64) {
    match v {
        Value::Int(n) => (false, *n as u64),
        Value::Float(f) => (true, f.get().to_bits()),
        other => panic!("no number: {}", other.repr()),
    }
}

/// What the variable has at the end, and in which turn two are in no order, if they are in one.
fn by_hand((op, item_is_left): (Op, bool), xs: &[Value], from: &Value) -> (Value, Option<usize>) {
    let float = |v: &Value| match v {
        Value::Int(n) => *n as f64,
        Value::Float(f) => f.get(),
        other => panic!("no number: {}", other.repr()),
    };
    let mut m = from.clone();
    for (turn, x) in xs.iter().enumerate() {
        let (a, b) = if item_is_left { (x, &m) } else { (&m, x) };
        let order = match (a, b) {
            (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
            _ => float(a).partial_cmp(&float(b)),
        };
        let Some(order) = order else {
            return (m, Some(turn));
        };
        let passes = match op {
            Op::LEJ => order.is_le(),
            _ => order.is_lt(),
        };
        if !passes {
            m = x.clone();
        }
    }
    (m, None)
}

/// All rows of so many of these.
fn rows_of(all: &[Value], n: usize) -> Vec<Vec<Value>> {
    let mut rows = vec![Vec::new()];
    for _ in 0..n {
        let longer = |row: &Vec<Value>| {
            let with = |v: &Value| [&row[..], std::slice::from_ref(v)].concat();
            all.iter().map(with).collect::<Vec<_>>()
        };
        rows = rows.iter().flat_map(longer).collect();
    }
    rows
}

/// Each loop over every row of up to three of these, with any of them in the variable, does what it
/// does by hand.
fn hold(all: &[Value]) {
    for how in LOOPS {
        for (mode, n) in MODES
            .iter()
            .flat_map(|mode| (0..4).map(move |n| (*mode, n)))
        {
            let (code, bodies) = load(&keeps(how, n), Rule::Every, mode);
            for (xs, from) in rows_of(all, n)
                .iter()
                .flat_map(|xs| all.iter().map(move |m| (xs, m)))
            {
                let (want, stops) = by_hand(how, xs, from);
                let row: Vec<String> = xs.iter().map(Value::repr).collect();
                let said = format!("{how:?} {mode:?}: {row:?} from {}", from.repr());
                let mut frame = vec![Value::Null; 7];
                (frame[0], frame[1]) = (Value::list(xs.to_vec()), from.clone());
                let mut host = Recording::default();
                let (stop, _) = enter(&code, &bodies, 0, &mut frame, 1_000, &mut host);
                assert_eq!(stop, Stop::At(stops.map_or(BACK, |_| ASKS)), "{said}");
                assert_eq!(bits(&frame[1]), bits(&want), "{said}");
                // The bytecode compares the two once more.
                if let Some(turn) = stops {
                    assert_eq!(bits(&frame[6]), bits(&xs[turn]), "{said}");
                }
            }
        }
    }
}

#[test]
fn of_two_zeros_it_keeps_the_one_that_it_has() {
    let floats = [0.0, -0.0, 1.5].map(Value::float);
    hold(&[&floats[..], &[Value::Int(0)]].concat());
}

#[test]
fn what_is_no_number_leaves_it_as_it_was() {
    // There are many of these, by their bits, and some have a sign.
    let none = [0x7ff8_0000_0000_0000, 0xfff8_0000_0000_beef].map(f64::from_bits);
    let floats = [none[0], none[1], 2.5].map(Value::float);
    hold(&[&floats[..], &[Value::Int(2)]].concat());
}

#[test]
fn an_int_and_the_float_beside_it_are_one_to_it() {
    // The first one is no float, and the next one is the nearest.
    hold(&[
        Value::Int(9_007_199_254_740_993),
        Value::float(9_007_199_254_740_992.0),
        Value::Int(9_007_199_254_740_992),
        Value::float(-1.0),
    ]);
}
