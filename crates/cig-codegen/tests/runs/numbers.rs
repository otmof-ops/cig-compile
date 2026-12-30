// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The builtins on numbers as machine code has them, each held to the runtime's
//! own function: what that gives of the same numbers, or that it is asked.

use super::*;
use cigscript::burn::{Kernel, Mode as Burning};
use cigscript::interp::Interp;
use cigscript::syntax::span::Span;

const MODES: [Mode; 6] = [
    Mode::Promoted,
    Mode::Audited,
    Mode::Frame,
    Mode::Checked,
    Mode::Walked,
    Mode::WalkedAudited,
];

const EACH: [(&str, usize); 10] = [
    ("float", 1),
    ("int", 1),
    ("math.floor", 1),
    ("math.ceil", 1),
    ("math.round", 1),
    ("math.sqrt", 1),
    ("math.abs", 1),
    ("math.min", 2),
    ("math.max", 2),
    ("math.clamp", 3),
];

/// 2^63, which no int is, and which the least int is below zero.
const PAST: f64 = 9_223_372_036_854_775_808.0;

/// Where a rounding, a sign or an end can go wrong.
fn numbers() -> Vec<Value> {
    let ints = [0, 1, -1, 7, i64::MAX, i64::MIN, i64::MIN + 1, (1 << 53) + 1];
    let floats = [
        0.0,
        0.5,
        1.5,
        2.5,
        0.75,
        7.0,
        0.499_999_999_999_999_94,
        5e-324,
        // Halves up to where there are none, and ints past that.
        4_503_599_627_370_495.5,
        4_503_599_627_370_497.0,
        9_007_199_254_740_993.0,
        // The last float below 2^63.
        9_223_372_036_854_774_784.0,
        PAST,
        1e300,
        f64::INFINITY,
        f64::NAN,
    ];
    let floats = floats.into_iter().flat_map(|f| [f, -f]);
    ints.map(Value::Int)
        .into_iter()
        .chain(floats.map(Value::float))
        .collect()
}

/// `R3 = ` the builtin of so many arguments: of the ones in `R0` on, whose types
/// nobody knows, in a window and by a list; of constants; and of registers that
/// were loaded with constants. And the pc of the call.
fn ways(builtin_at: u8, args: &[Value]) -> Vec<(&'static str, Module, u32)> {
    let n = args.len() as u8;
    let copies = (0..n).map(|r| Instr::abc(Op::MOV, 4 + r, r, 0));
    let loads = (0..n).map(|r| Instr::abx(Op::LOADK, 4 + r, u16::from(r)));
    let window = |before: Vec<Instr>| {
        let mut code = before;
        code.push(Instr::abc(Op::CALLB, 3, builtin_at, n));
        code.push(Instr::abc(Op::RET, 3, 0, 0));
        code
    };
    let by_list = vec![
        Instr::abc(Op::CALLB_L, 3, builtin_at, 0),
        Instr::abc(Op::RET, 3, 0, 0),
    ];
    let constants = args.iter().map(|arg| match arg {
        Value::Int(n) => Constant::Int(*n),
        Value::Float(f) => Constant::Float(f.get()),
        other => panic!("{} is no number", other.repr()),
    });
    let constants: Vec<Constant> = constants.collect();
    let of = |code: Vec<Instr>, list: Vec<Operand>| {
        let mut f = function(8, 3, code);
        f.constants.clone_from(&constants);
        f.lists = vec![list];
        module(f)
    };
    let registers = || (0..u16::from(n)).map(Operand::Reg).collect::<Vec<_>>();
    let known = || (0..u16::from(n)).map(Operand::Const).collect::<Vec<_>>();
    // The last one is known, and so says which the others have to be.
    let mut mixed = registers();
    mixed[usize::from(n) - 1] = Operand::Const(u16::from(n) - 1);
    let n = u32::from(n);
    vec![
        ("a window", of(window(copies.collect()), Vec::new()), n),
        ("a list", of(by_list.clone(), registers()), 0),
        ("constants", of(by_list.clone(), known()), 0),
        ("loaded", of(window(loads.collect()), Vec::new()), n),
        ("one constant", of(by_list, mixed), 0),
    ]
}

/// Two numbers are one: of one type and the same bits, or both a NaN.
fn is_same(x: &Value, y: &Value) -> bool {
    match (x, y) {
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => {
            let (x, y) = (x.get(), y.get());
            x.to_bits() == y.to_bits() || x.is_nan() && y.is_nan()
        }
        _ => false,
    }
}

/// A way to call it, compiled in a mode.
struct Compiled {
    way: &'static str,
    mode: Mode,
    pc: u32,
    code: cig_native::Code,
    rows: Vec<cig_native::Body>,
}

/// The ways `which` takes of the builtin with these arguments, in every mode.
fn compiled(builtin_at: u8, args: &[Value], which: fn(usize) -> bool) -> Vec<Compiled> {
    let ways = ways(builtin_at, args).into_iter().enumerate();
    let ways = ways.filter(|(n, _)| which(*n));
    let each = ways.flat_map(|(_, (way, m, pc))| {
        MODES.map(|mode| {
            let (code, rows) = load(&m, Rule::Every, mode);
            Compiled {
                way,
                mode,
                pc,
                code,
                rows,
            }
        })
    });
    each.collect()
}

/// `q = x / y; f = math.floor(q); return [q, f]`: somebody else reads the quotient too, so it's
/// made as it is.
#[test]
fn a_quotient_that_somebody_else_reads_is_not_rounded() {
    let mut f = function(
        5,
        2,
        vec![
            Instr::abc(Op::DIV, 2, 0, 1),
            Instr::abc(Op::CALLB_L, 3, builtin("math.floor"), 0),
            Instr::abc(Op::LISTOF, 4, 1, 0),
            Instr::abc(Op::RET, 4, 0, 0),
        ],
    );
    f.lists = vec![
        vec![Operand::Reg(2)],
        vec![Operand::Reg(2), Operand::Reg(3)],
    ];
    let m = module(f);
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (x, y, both) in [(7, 2, "[3.5, 3]"), (8, 2, "[4, 4]"), (-7, 2, "[-3.5, -4]")] {
            let mut frame = vec![Value::Null; 5];
            (frame[0], frame[1]) = (Value::Int(x), Value::Int(y));
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 9, &mut host);
            let said = format!("{mode:?} {x} / {y}");
            assert_eq!(
                (stop, frame[4].repr()),
                (Stop::At(3), both.into()),
                "{said}"
            );
        }
    }
}

/// `x / y` goes to the function behind it and to nobody else: a quotient of two ints is rounded
/// where it is made, and is what the function makes of the float that the program says it is.
#[test]
fn a_quotient_that_is_rounded_is_what_the_runtime_makes_of_it() {
    let edge = 1 << 53;
    let mut xs = vec![0, 1, 2, 3, 6, 7, 8, 9, 10, 99, 100, 101, 1 << 31, edge / 3];
    xs.extend([
        edge / 2 - 1,
        edge / 2,
        edge / 2 + 1,
        edge - 2,
        edge - 1,
        edge,
        edge + 1,
    ]);
    xs.extend([i64::MAX - 1, i64::MAX]);
    xs.extend(xs.clone().iter().map(|x| -x));
    xs.push(i64::MIN);
    let mut ys = vec![1, 2, 3, 7, 8, 10, 1 << 31, i64::MAX, -1, -2, -3];
    ys.extend([
        edge / 2 - 1,
        edge / 2,
        edge / 2 + 1,
        edge - 1,
        edge,
        edge + 1,
    ]);
    for (name, down) in [("math.floor", true), ("int", false)] {
        for by_constant in [false, true] {
            for y in &ys {
                let y = *y;
                let divides = match by_constant {
                    true => Instr::abc(Op::DIVK, 2, 0, 0),
                    false => Instr::abc(Op::DIV, 2, 0, 1),
                };
                let mut f = function(
                    4,
                    2,
                    vec![
                        divides,
                        Instr::abc(Op::CALLB_L, 3, builtin(name), 0),
                        Instr::abc(Op::RET, 3, 0, 0),
                    ],
                );
                f.constants = vec![Constant::Int(y)];
                f.lists = vec![vec![Operand::Reg(2)]];
                let m = module(f);
                for mode in [Mode::Walked, Mode::WalkedAudited] {
                    let (code, rows) = load(&m, Rule::Every, mode);
                    for x in &xs {
                        let said = format!("{name}({x} / {y}), {by_constant}, {mode:?}");
                        let mut frame = vec![Value::Null; 4];
                        (frame[0], frame[1]) = (Value::Int(*x), Value::Int(y));
                        let mut host = Recording::default();
                        let (stop, _) = enter(&code, &rows, 0, &mut frame, 9, &mut host);
                        if (*x, y) == (i64::MIN, -1) {
                            assert_eq!(stop, Stop::At(0), "{said}: an error");
                            continue;
                        }
                        assert_eq!(stop, Stop::At(2), "{said}");
                        let part = *x as f64 / y as f64;
                        let part = if down { part.floor() } else { part.trunc() };
                        let want = match x % y {
                            0 => x / y,
                            _ => part as i64,
                        };
                        assert_eq!(frame[3].repr(), want.to_string(), "{said}");
                        assert!(host.quick_calls.is_empty(), "{said}");
                    }
                }
            }
        }
    }
}

/// Machine code gives `args` to the builtin called `name`, and either has what the
/// runtime's function gives or asks for it, which it may only where that raises,
/// or the numbers are ones it leaves alone. How often it had the answer.
fn check(interp: &mut Interp, name: &str, args: &[Value], each: &[Compiled]) -> usize {
    let catalogue = cigscript::stdlib::builtin_catalogue();
    let at = usize::from(builtin(name));
    let want = (catalogue[at].func)(interp, args, Span::default());
    let floats = args.iter().filter(|arg| matches!(arg, Value::Float(_)));
    let floats = floats.count();
    let is_mixed = floats != 0 && floats != args.len();
    let is_an_end = |arg: &Value| matches!(arg, Value::Float(f) if f.get().abs() == PAST);
    // What the runtime gives here when it is asked: of the type the builtin has
    // for these, since machine code goes on with that.
    let is_int = match name {
        "float" | "math.sqrt" => false,
        "math.abs" | "math.min" | "math.max" | "math.clamp" => floats == 0,
        _ => true,
    };
    let asked = match is_int {
        true => Value::Int(-77),
        false => Value::float(-77.5),
    };
    let mut had = 0;
    for of in each {
        let said = || {
            let args: Vec<String> = args.iter().map(Value::repr).collect();
            format!("{name}({}), {}, {:?}", args.join(", "), of.way, of.mode)
        };
        let mut frame = args.to_vec();
        frame.resize(8, Value::Null);
        let mut host = Recording {
            quick_returns: vec![(1, Some((3, asked.clone())))],
            ..Recording::default()
        };
        let (stop, _) = enter(&of.code, &of.rows, 0, &mut frame, 100, &mut host);
        assert!(matches!(stop, Stop::At(_)), "{}: {stop:?}", said());
        let nobody_else = host.again_calls.is_empty() && host.run_calls.is_empty();
        assert!(nobody_else, "{}", said());
        let leaves = is_mixed && name != "float" || args.iter().any(is_an_end);
        // A body made from a picture leaves in front of a call that raises.
        let is_walked = matches!(of.mode, Mode::Walked | Mode::WalkedAudited);
        if is_walked && stop == Stop::At(of.pc) {
            assert!(host.quick_calls.is_empty(), "{}", said());
            assert!(want.is_err() || leaves, "{}: it has an answer", said());
        } else if host.quick_calls.is_empty() {
            let want = want.as_ref();
            let want = want.unwrap_or_else(|e| panic!("{}: {}", said(), e.message));
            let (got, want) = (&frame[3], want);
            assert!(
                is_same(got, want),
                "{}: {}, and not {}",
                said(),
                got.repr(),
                want.repr()
            );
            had += 1;
        } else {
            assert_eq!(host.quick_calls, [of.pc], "{}", said());
            assert!(is_same(&frame[3], &asked), "{}", said());
            assert!(want.is_err() || leaves, "{}: it has an answer", said());
        }
    }
    had
}

#[test]
fn a_builtin_on_numbers_gives_what_the_runtimes_does() {
    let mut interp = Interp::new(Kernel::ephemeral(Burning::Run));
    let all = numbers();
    let few: Vec<Value> = [0, 1, 4, 5, 8, 9, 10, 16, 32, 38, 39]
        .map(|n| all[n].clone())
        .into();
    for (name, takes) in EACH {
        let mut tuples: Vec<Vec<Value>> = vec![Vec::new()];
        for _ in 0..takes {
            let of = if takes == 3 { &few } else { &all };
            let longer = |tuple: &Vec<Value>| {
                let tuple = tuple.clone();
                let with = move |x: &Value| [&tuple[..], std::slice::from_ref(x)].concat();
                of.iter().map(with).collect::<Vec<_>>()
            };
            tuples = tuples.iter().flat_map(longer).collect();
        }
        // The arguments are in registers in the first two ways, so one body is
        // for all of them. The others have them in it.
        let any = compiled(builtin(name), &tuples[0], |way| way < 2);
        let (mut had, mut calls) = (0, 0);
        for (n, args) in tuples.iter().enumerate() {
            had += check(&mut interp, name, args, &any);
            calls += any.len();
            if takes == 1 || n % 19 == 0 {
                let own = compiled(builtin(name), args, |way| way >= 2);
                had += check(&mut interp, name, args, &own);
                calls += own.len();
            }
        }
        // Most of three numbers are no range, or of both types.
        assert!(
            had * 10 > calls,
            "{name}: machine code had {had} of {calls}"
        );
    }
}

/// What is no number, or too few or too many of them, is the runtime's.
#[test]
fn a_builtin_on_numbers_leaves_any_other_value_to_the_runtime() {
    let others = [
        Value::Null,
        Value::bool(true),
        Value::Str("3".into()),
        list_of(ints(&[1])),
    ];
    for (name, takes) in EACH {
        for other in &others {
            for at in 0..takes {
                let mut args = vec![Value::Int(1); takes];
                let (_, m, pc) = ways(builtin(name), &args).swap_remove(1);
                args[at] = other.clone();
                for mode in MODES {
                    let (code, rows) = load(&m, Rule::Every, mode);
                    let mut frame = args.clone();
                    frame.resize(8, Value::Null);
                    let mut host = Recording {
                        quick_returns: vec![(1, Some((3, Value::Null)))],
                        ..Recording::default()
                    };
                    let _ = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                    assert_eq!(
                        host.quick_calls,
                        [pc],
                        "{name} of {} {mode:?}",
                        other.repr()
                    );
                }
            }
        }
    }
    // `math.round` to so many places, `math.min` of one list, and of three.
    for (name, takes) in [("math.round", 2), ("math.min", 1), ("math.max", 3)] {
        let args = vec![Value::Int(1); takes];
        for (way, m, pc) in ways(builtin(name), &args) {
            let (code, rows) = load(&m, Rule::Every, Mode::Promoted);
            let mut frame = args.clone();
            frame.resize(8, Value::Null);
            let mut host = Recording {
                quick_returns: vec![(1, Some((3, Value::Null)))],
                ..Recording::default()
            };
            let _ = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(host.quick_calls, [pc], "{name}, {way}");
        }
    }
}
