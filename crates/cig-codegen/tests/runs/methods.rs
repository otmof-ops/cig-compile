// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! `o.go(x)`, where `o` is a map with a function under that name, as a body calls
//! it by itself: the function is found through the site's cell, and lies above
//! every register of its caller with what it is called with.

use cig_native::frames::IN_PLACE;

use super::called::*;
use super::*;

/// How many registers `main` has: the call lies from the one after them on.
const OWN: usize = 6;

/// A name that no value of the runtime's has a method of, one that texts and lists have, and
/// one that a body has a way of its own for where a list comes.
const NAMES: [&str; 3] = ["go", "contains", "push"];

/// `main(o, x) { snuff o.go(..) }` in each way the lowering writes it, and under each name:
/// the pc of the call, and what `R2` gets of a function that gives back its first argument.
fn ways(f: &Function) -> Vec<(String, Module, u32, &'static str)> {
    NAMES.iter().flat_map(|name| ways_under(f, name)).collect()
}

/// Whether that name is one of the runtime's too.
fn is_shared(way: &str) -> bool {
    !way.ends_with("`go`")
}

/// Under a name of the runtime's nobody can tell whose method that is but by what comes
/// there, and by whether any map has a function under it. So `main` begins with `o = {}` and
/// `o.contains = f`, say, which it jumps over, and [`bodies_of`] has a record of runs in which
/// nothing but maps came.
fn ways_under(f: &Function, name: &str) -> Vec<(String, Module, u32, &'static str)> {
    let is_shared = name != NAMES[0];
    let of = |mut code: Vec<Instr>, list: Vec<Operand>| {
        if is_shared {
            let before = [
                Instr::asbx(Op::JMP, 0, 3),
                Instr::abc(Op::CLOSURE, 2, 0, 0),
                Instr::abx(Op::MAPOF, 0, 1),
                Instr::abc(Op::SETFIELD, 0, 0, 2),
            ];
            code.splice(..0, before);
        }
        let mut main = function(OWN as u32, 2, code);
        main.constants = vec![
            Constant::Str(name.into()),
            Constant::Int(7),
            Constant::Str("a text".into()),
        ];
        main.lists = vec![list, vec![]];
        main.children = vec![f.clone()];
        module(main)
    };
    let shift = if is_shared { 4 } else { 0 };
    let (copy, ret) = (
        |to: u8, from: u8| Instr::abc(Op::MOV, to, from, 0),
        || Instr::abc(Op::RET, 2, 0, 0),
    );
    let window = vec![
        steps(0, 1),
        copy(2, 0),
        copy(3, 1),
        Instr::abc(Op::CALLM, 2, 0, 1),
        ret(),
    ];
    let listed = || vec![steps(0, 1), Instr::abc(Op::CALLM_L, 2, 0, 0), ret()];
    let with = |arg: Operand| vec![Operand::Reg(0), arg];
    let window = ("a window", of(window, Vec::new()), 3, "[8]");
    let one = |way, arg, gives| (way, of(listed(), with(arg)), 1, gives);
    let mut all = vec![
        window,
        one("a list", Operand::Reg(1), "[8]"),
        one("a number", Operand::Const(1), "7"),
        one("a text", Operand::Const(2), "\"a text\""),
    ];
    all.iter_mut().for_each(|(_, _, pc, _)| *pc += shift);
    let said = |way| format!("{way}, `{name}`");
    let all = all.into_iter();
    all.map(|(way, m, pc, gives)| (said(way), m, pc, gives))
        .collect()
}

/// The map `o`, with something in front of its function.
fn object(go: Value) -> Value {
    record(&[("first", Value::Int(1)), ("go", go)])
}

/// A host whose site at `pc` has found the function of such a map before.
fn knows(pc: u32, o: &Value) -> Recording {
    let mut host = Recording {
        called_at: OWN + 1,
        ..Recording::default()
    };
    host.sites.resize(256, 0);
    host.sites[pc as usize] = found(shape_of(o), 1);
    host
}

/// The bodies of a module of [`ways`], whose call is at `pc`.
fn bodies_of(it: (&str, &Module, u32), mode: Mode, arities: &[u32]) -> Bodies {
    bodies_after(0, it, mode, arities)
}

/// The same, where machine code of `main` has lost so often.
fn bodies_after(
    lost: u8,
    (way, m, pc): (&str, &Module, u32),
    mode: Mode,
    arities: &[u32],
) -> Bodies {
    let maps = Seen::Method {
        receiver: TagSet::MAP,
    };
    let mut record = profile_of(0, vec![(pc, maps)]);
    record.functions[0].lost = lost;
    let record = is_shared(way).then_some(&record);
    Bodies::from_a_record(m, mode, arities, record)
}

#[test]
fn a_maps_function_is_called_above_every_register_of_its_caller() {
    // It gives back what it was called with.
    let f = apart(1, vec![Instr::abc(Op::NOP, 0, 0, 0)], (1, 0));
    for (way, m, pc, gives) in ways(&f) {
        for mode in ONE_BY_ONE_CALLING {
            let said = format!("{way}, {mode:?}");
            let bodies = bodies_of((&way, &m, pc), mode, &[0, 1]);
            let mut go = Closure::of(&bodies, 1, vec![words(&Value::Null)]);
            let o = object(go.value());
            let x = list_of(ints(&[8]));
            let mut regs = regs(vec![o.clone(), x.clone()]);
            let mut host = knows(pc, &o);
            let came = bodies.enter(0, &mut regs, PLENTY, &mut host);
            assert_eq!(
                (came.stop, came.calls),
                (Stop::At(pc + 1), vec![0, 1]),
                "{said}"
            );
            assert_eq!(came.steps, 998, "{said}");
            assert_eq!(regs[2].repr(), gives, "{said}");
            was_left_alone(&host, &said);
            // The caller's registers above the result are what they were, but for
            // the window's own argument. A body made from a picture lets go of that.
            for (r, v) in regs.iter().enumerate().take(OWN).skip(3) {
                let want = match r == 3 && way.starts_with("a window") && !is_walked(mode) {
                    true => "[8]",
                    false => "null",
                };
                assert_eq!(v.repr(), want, "{said}: R{r}");
            }
            // The function's place is empty, and it is held by the map alone.
            assert_eq!(regs[OWN].repr(), "null", "{said}");
            assert_eq!(go.holders(), 1, "{said}");
            is_accounted_for(&x, &regs, 0, &said);
            drop((regs, o));
            assert_eq!(go.holders(), 0, "{said}");
        }
    }
}

#[test]
fn a_maps_closure_has_what_it_captured() {
    // (Where `main` made the closure itself, a body would know what it can have captured.)
    for (way, m, pc, _) in ways_under(&gives_what_it_captured(1), NAMES[0]) {
        for mode in CALLING {
            let said = format!("{way}, {mode:?}");
            let bodies = bodies_of((&way, &m, pc), mode, &[0, 1]);
            let kept = list_of(ints(&[9]));
            let mut go = Closure::of(&bodies, 1, vec![words(&kept)]);
            let o = object(go.value());
            let mut regs = regs(vec![o.clone(), Value::Int(1)]);
            let mut host = Recording {
                captured_at: go.variables(),
                ..knows(pc, &o)
            };
            let came = bodies.enter(0, &mut regs, PLENTY, &mut host);
            assert_eq!(
                (came.stop, came.calls),
                (Stop::At(pc + 1), vec![0, 1]),
                "{said}"
            );
            assert_eq!(regs[2].repr(), "[9]", "{said}");
            is_accounted_for(&kept, &regs, 0, &said);
        }
    }
}

/// Whatever machine code can not make a call of is the runtime's to look at, with
/// nothing changed.
#[test]
fn what_is_no_such_call_is_the_runtimes() {
    let f = apart(1, vec![Instr::abc(Op::NOP, 0, 0, 0)], (1, 0));
    for (way, m, pc, _) in ways(&f) {
        for mode in ONE_BY_ONE_CALLING {
            let bodies = bodies_of((&way, &m, pc), mode, &[0, 1]);
            let of_two = bodies_of((&way, &m, pc), mode, &[0, 2]);
            let elsewhere = bodies_of((&way, &m, pc), mode, &[0, 1]);
            let shut = bodies_of((&way, &m, pc), mode, &[0, 1]);
            shut.functions.shut(1);
            let nothing = || vec![words(&Value::Null)];
            let mut go = Closure::of(&bodies, 1, nothing());
            let mut theirs = Closure::of(&elsewhere, 1, nothing());
            let mut two = Closure::of(&of_two, 1, nothing());
            let mut closed = Closure::of(&shut, 1, nothing());
            let o = object(go.value());
            let other_way = record(&[("go", go.value()), ("last", Value::Null)]);
            let roomy = PLENTY;
            // No register above the caller's, one for the function alone, and all
            // but one of those it needs.
            let tight = |regs: usize| Room { regs, ..PLENTY };
            let cases = [
                (
                    "a site that has found nothing",
                    &bodies,
                    o.clone(),
                    roomy,
                    false,
                ),
                ("a map of another shape", &bodies, other_way, roomy, true),
                ("no function", &bodies, object(Value::Int(3)), roomy, true),
                (
                    "another program's",
                    &bodies,
                    object(theirs.value()),
                    roomy,
                    true,
                ),
                (
                    "another number of arguments",
                    &of_two,
                    object(two.value()),
                    roomy,
                    true,
                ),
                (
                    "one that is shut",
                    &shut,
                    object(closed.value()),
                    roomy,
                    true,
                ),
                ("a list", &bodies, list_of(vec![]), roomy, true),
                ("a number", &bodies, Value::Int(1), roomy, true),
                ("no registers", &bodies, o.clone(), tight(OWN), true),
                ("one register", &bodies, o.clone(), tight(OWN + 1), true),
                (
                    "too few registers",
                    &bodies,
                    o.clone(),
                    tight(OWN + 5),
                    true,
                ),
            ];
            for (what, bodies, receiver, room, known) in cases {
                let said = format!("{what}, {way}, {mode:?}");
                let x = list_of(ints(&[8]));
                let mut regs = regs(vec![receiver, x]);
                let mut host = match known {
                    true => knows(pc, &o),
                    false => Recording::default(),
                };
                host.run_returns = vec![Stop::At(pc + 1)];
                host.run_writes = vec![vec![(2, Value::Int(5))]];
                let came = bodies.enter(0, &mut regs, room, &mut host);
                assert_eq!(
                    (came.stop, came.calls),
                    (Stop::At(pc + 1), vec![0, 0]),
                    "{said}"
                );
                assert_eq!(host.run_calls, [(pc, pc + 1)], "{said}: the call");
                // Under a name that the runtime has a method of too, that is asked first.
                let asked: &[u32] = match is_shared(&way) && is_walked(mode) {
                    true => &[pc],
                    false => &[],
                };
                assert_eq!(host.quick_calls, asked, "{said}");
                assert_eq!(regs[2].repr(), "5", "{said}");
                assert_eq!(came.steps, 999, "{said}: the caller's own step");
                // What lies past the machine's registers is not written.
                for (r, v) in regs.iter().enumerate().skip(room.regs) {
                    assert_eq!(v.repr(), "null", "{said}: R{r}");
                }
            }
        }
    }
}

/// The walk calls a map's function by itself under each of the names, and asks nobody. Not
/// under `push` either, where it has a way of its own for lists.
#[test]
fn a_maps_function_is_called_under_a_name_of_the_runtimes_too() {
    let f = apart(1, vec![Instr::abc(Op::NOP, 0, 0, 0)], (1, 0));
    for (way, m, pc, gives) in ways(&f) {
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let said = format!("{way}, {mode:?}");
            let bodies = bodies_of((&way, &m, pc), mode, &[0, 1]);
            let mut go = Closure::of(&bodies, 1, vec![words(&Value::Null)]);
            let o = object(go.value());
            let x = list_of(ints(&[8]));
            let mut its = regs(vec![o.clone(), x.clone()]);
            let mut host = knows(pc, &o);
            let came = bodies.enter(0, &mut its, PLENTY, &mut host);
            let ends = (Stop::At(pc + 1), vec![0, 1]);
            assert_eq!((came.stop, came.calls), ends, "{said}");
            assert_eq!(its[2].repr(), gives, "{said}");
            was_left_alone(&host, &said);
            assert_eq!(go.holders(), 1, "{said}");
            is_accounted_for(&x, &its, 0, &said);
        }
    }
}

/// A map that has no function under the name, a list, a text: there the runtime has a method
/// of its own under it, and runs that where the frame stands. The body goes on with what it
/// gives, and with what it had: whoever comes is no guess that failed, once one has. Null and a
/// number have no methods, and no block that anybody could look into: the error is the
/// interpreter's. Until then a body whose runs met nothing but maps leaves with any other.
#[test]
fn a_method_of_the_runtimes_own_is_called_where_no_map_has_a_function_for_it() {
    let f = apart(1, vec![Instr::abc(Op::NOP, 0, 0, 0)], (1, 0));
    let shared = ways(&f).into_iter().filter(|(way, ..)| is_shared(way));
    for (way, m, pc, _) in shared {
        for mode in [Mode::Walked, Mode::WalkedAudited] {
            let lean = bodies_of((&way, &m, pc), mode, &[0, 1]);
            for other in [list_of(ints(&[1, 2])), Value::str("a text"), Value::Null] {
                let said = format!("{way}, {mode:?}, lean: {}", other.repr());
                let x = list_of(ints(&[8]));
                let mut its = regs(vec![other, x.clone()]);
                let mut host = knows(pc, &object(Value::Null));
                let came = lean.enter(0, &mut its, PLENTY, &mut host);
                assert_eq!((came.stop, came.steps), (Stop::At(pc), 999), "{said}");
                was_left_alone(&host, &said);
                is_accounted_for(&x, &its, 0, &said);
            }
            let bodies = bodies_after(1, (&way, &m, pc), mode, &[0, 1]);
            let none = record(&[("first", Value::Int(1))]);
            let all = [
                (none, Some(Value::Null)),
                (list_of(ints(&[1, 2])), Some(Value::bool(true))),
                (Value::str("a text"), Some(Value::str("t"))),
                (Value::Null, None),
                (Value::Int(3), None),
                (Value::float(0.5), None),
                (Value::bool(true), None),
            ];
            for (receiver, gives) in all {
                let said = format!("{way}, {mode:?}: {}", receiver.repr());
                let x = list_of(ints(&[8]));
                let mut its = regs(vec![receiver, x.clone()]);
                let answer = match &gives {
                    Some(gives) => (1, Some((2, gives.clone()))),
                    None => (0, None),
                };
                let mut host = Recording {
                    quick_returns: vec![answer],
                    run_returns: vec![Stop::Raised(pc)],
                    ..knows(pc, &object(Value::Null))
                };
                let came = bodies.enter(0, &mut its, PLENTY, &mut host);
                let (stop, ran) = match gives {
                    Some(_) => (Stop::At(pc + 1), vec![]),
                    None => (Stop::Raised(pc), vec![(pc, pc + 1)]),
                };
                assert_eq!((came.stop, came.calls), (stop, vec![0, 0]), "{said}");
                assert_eq!(came.steps, 999, "{said}");
                assert_eq!(host.quick_calls, [pc], "{said}");
                assert_eq!(host.run_calls, ran, "{said}");
                if let Some(gives) = gives {
                    assert_eq!(its[2].repr(), gives.repr(), "{said}");
                }
                is_accounted_for(&x, &its, 0, &said);
            }
        }
    }
}

/// `for i in 0..10 { total = does(total, i) }`, where `does(o, i) { o.go(i); snuff
/// o }` is written in the loop and `total` may be anything. `does` has registers
/// R6 to R9 there, and reads both of its arguments where the loop has them.
fn loop_of_methods(go: Function) -> Module {
    let work = vec![
        Instr::abc(Op::CALLM_L, 3, 0, 0),
        Instr::abc(Op::MOV, 2, 0, 0),
    ];
    let mut does = small(work, vec![Constant::Str("go".into())]);
    does.lists = vec![vec![Operand::Reg(0), Operand::Reg(1)]];
    does.children = vec![go];
    let mut m = loop_that_calls(does);
    m.main.arity = 1;
    m.main.instrs[0] = Instr::asbx(Op::LOADINT, 5, 0);
    m
}

/// A function in place has registers of its own, and goes on with them after such
/// a call: what it called lies above those too.
#[test]
fn a_method_of_a_call_in_place_leaves_that_ones_registers_alone() {
    let m = loop_of_methods(apart(1, vec![Instr::abc(Op::NOP, 0, 0, 0)], (1, 0)));
    for mode in CALLING {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2, 1]);
        assert_eq!(bodies.rows[0].calls.len(), 1, "{said}: `does` is in place");
        let mut go = Closure::of(&bodies, 2, vec![words(&Value::Null)]);
        let o = object(go.value());
        let mut its = at_the_call(0, 9);
        its[0] = o.clone();
        let mut its = regs(its);
        let mut host = Recording {
            called_at: 11,
            ..knows(1, &o)
        };
        let came = bodies.enter(5, &mut its, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::At(11), vec![0, 0, 1]),
            "{said}"
        );
        assert_eq!(words(&its[0])[1], words(&o)[1], "{said}: what it was given");
        was_left_alone(&host, &said);
        assert_eq!(go.holders(), 1, "{said}");
    }
}

/// The arguments of the function in place are in the loop's registers. Where what
/// it called stops part of the way and the bytecode goes on inside, it finds them
/// in the function's own.
#[test]
fn a_method_that_stops_finds_the_arguments_of_the_call_in_place_around_it() {
    // `go(x) { snuff x + null }`: the sum is the runtime's, which stops there.
    let m = loop_of_methods(apart(1, vec![Instr::abc(Op::ADD, 1, 0, 2)], (3, 1)));
    for mode in CALLING {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 2, 1]);
        let mut go = Closure::of(&bodies, 2, vec![words(&Value::Null)]);
        let o = object(go.value());
        // The function returns after all, and the loop goes on; or it does not.
        for (says, ends, given) in [
            (Stop::At(2), Stop::At(11), false),
            (Stop::At(1), Stop::At(1), true),
        ] {
            let mut its = at_the_call(0, 9);
            its[0] = o.clone();
            let mut its = regs(its);
            let mut host = Recording {
                called_at: 11,
                again_returns: vec![Stop::At(1)],
                // A body made from a picture knows that there is no form for it.
                run_returns: vec![Stop::At(1)],
                carry_returns: vec![(says, None)],
                ..knows(1, &o)
            };
            let came = bodies.enter(5, &mut its, PLENTY, &mut host);
            assert_eq!(came.stop, ends, "{said}");
            assert_eq!(host.carry_calls, [(Stop::At(1), 2)], "{said}");
            assert_eq!(host.stood, [[NEW | IN_PLACE | 8, NEW | 1]], "{said}");
            assert_eq!(words(&its[0])[1], words(&o)[1], "{said}");
            let lent = match given {
                true => o.repr(),
                false => "null".to_string(),
            };
            assert_eq!(its[6].repr(), lent, "{said}, {says:?}");
        }
    }
}

/// The map goes to the register that gets the result, and what the last call gave lies
/// there. That goes before the function is called.
#[test]
fn what_the_last_call_gave_goes_before_a_maps_function_is_called() {
    // `r = same(x); r[0]; r = o.go(a); snuff r`, and `go(a) { snuff a + a }`.
    let go = apart(1, vec![Instr::abc(Op::ADD, 1, 0, 0)], (2, 1));
    let same = apart(1, vec![Instr::abc(Op::NOP, 0, 0, 0)], (1, 0));
    let copy = |to: u8, from: u8| Instr::abc(Op::MOV, to, from, 0);
    let code = vec![
        steps(0, 1),
        copy(4, 1),
        Instr::abc(Op::CALLF, 3, 1, 0),
        Instr::asbx(Op::LOADINT, 4, 0),
        Instr::abc(Op::GETINDEX, 4, 3, 4),
        copy(3, 0),
        copy(4, 2),
        Instr::abc(Op::CALLM, 3, 0, 1),
        Instr::abc(Op::RET, 3, 0, 0),
    ];
    let mut main = function(OWN as u32, 3, code);
    main.constants = vec![Constant::Str("go".into())];
    main.children = vec![go, same];
    main.callees = vec![2];
    let m = module(main);
    for mode in [Mode::Walked, Mode::WalkedAudited] {
        let said = format!("{mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 1, 1]);
        let mut go = Closure::of(&bodies, 1, vec![words(&Value::Null)]);
        let o = object(go.value());
        let x = list_of(ints(&[1]));
        let mut regs = regs(vec![o.clone(), x.clone(), Value::str("a")]);
        let mut host = Recording {
            quick_returns: vec![(1, Some((1, Value::str("aa"))))],
            watched: Some(x.clone()),
            ..knows(7, &o)
        };
        let came = bodies.enter(0, &mut regs, PLENTY, &mut host);
        let calls = vec![0, 1, 1];
        assert_eq!((came.stop, came.calls), (Stop::At(8), calls), "{said}");
        // This test has it twice, and no register any more.
        assert_eq!(host.held_at_quick, [2], "{said}");
        assert_eq!(regs[3].repr(), "\"aa\"", "{said}");
        assert_eq!(go.holders(), 1, "{said}");
    }
}

/// One that stops part of the way is the runtime's to go on with: its record says
/// where it was called, and the caller goes on behind the call.
#[test]
fn a_method_that_stops_part_way_is_carried_on() {
    // `go(x) { snuff x + x }`: the sum of two lists is the runtime's, and what it
    // answers says that the function stops there.
    let f = apart(1, vec![Instr::abc(Op::ADD, 1, 0, 0)], (2, 1));
    let (way, m, pc, _) = ways(&f).swap_remove(1);
    for mode in CALLING {
        let said = format!("{way}, {mode:?}");
        let bodies = Bodies::of(&m, mode, &[0, 1]);
        let mut go = Closure::of(&bodies, 1, vec![words(&Value::Null)]);
        let o = object(go.value());
        let x = list_of(ints(&[8]));
        let mut regs = regs(vec![o.clone(), x.clone()]);
        let mut host = Recording {
            again_returns: vec![Stop::At(1)],
            carry_returns: vec![(Stop::At(pc + 1), Some((2, Value::Int(5))))],
            ..knows(pc, &o)
        };
        let came = bodies.enter(0, &mut regs, PLENTY, &mut host);
        assert_eq!(
            (came.stop, came.calls),
            (Stop::At(pc + 1), vec![0, 1]),
            "{said}"
        );
        assert_eq!(host.carry_calls.len(), 1, "{said}");
        // It was asked in the function's own record, which names the call.
        assert_eq!(host.stood, [[NEW | pc]], "{said}");
        assert!(host.run_calls.is_empty(), "{said}");
    }
}
