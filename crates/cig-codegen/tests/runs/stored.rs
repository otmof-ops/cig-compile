// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A list or a map is put into one that was there. That may have closed a ring, and the runtime has
//! to hear of it: a ring that nobody told it of is never let go of. Mostly the two blocks say that
//! nothing comes of it, and the body asks them by itself.

use super::*;
use cig_native::block::{CLOSED, INSIDE, LEADS, LEAF, STATE, WRITTEN};

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// The block of a list or a map says this of itself from here on, and what it said of its room.
fn says(value: &Value, bits: u16) {
    let state = laid_as(value).1 as usize + STATE;
    // SAFETY: somebody holds the block, nobody reads or changes it just now, and its state are
    // these two bytes.
    unsafe {
        let state = state as *mut u16;
        let said = LEADS | INSIDE;
        state.write(state.read() & !said | bits);
    }
}

/// What a block says of itself: where it leads, and whether something counts on that.
fn said_by(value: &Value) -> u16 {
    let state = laid_as(value).1 as usize + STATE;
    // SAFETY: as above.
    unsafe { (state as *const u16).read() & (LEADS | INSIDE) }
}

/// `R0[R2] = R1; R3 = R0; R4 = R1; R3.push(R4); return R0`.
fn puts() -> Module {
    let mut f = function(
        5,
        3,
        vec![
            Instr::abc(Op::SETINDEX, 0, 2, 1),
            Instr::abc(Op::MOV, 3, 0, 0),
            Instr::abc(Op::MOV, 4, 1, 0),
            Instr::abc(Op::CALLM, 3, 0, 1),
            Instr::abc(Op::RET, 0, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("push".into())];
    module(f)
}

/// What the runtime heard, and what the body did besides is what it does with anything.
fn heard(m: &Module, mode: Mode, frame: &mut [Value]) -> Vec<(u64, (u8, u64))> {
    let (code, rows) = load(m, Rule::Every, mode);
    let last = every_function(m).next().map_or(0, |f| f.instrs.len()) as u32 - 1;
    let mut host = Recording::default();
    TOLD.with_borrow_mut(Vec::clear);
    let (stop, _) = enter(&code, &rows, 0, frame, 1000, &mut host);
    assert_eq!(stop, Stop::At(last), "{mode:?}");
    assert!(host.run_calls.is_empty() && host.quick_calls.is_empty());
    TOLD.with_borrow_mut(std::mem::take)
        .into_iter()
        .map(|(receiver, given, ..)| (receiver.1, given))
        .collect()
}

#[test]
fn the_runtime_hears_of_a_store_that_may_close_a_ring() {
    for mode in MODES {
        let told = |to: u16, given: &Value| {
            let xs = list_of(vec![Value::Null; 3]);
            says(&xs, to);
            let mut frame = vec![
                xs.clone(),
                given.clone(),
                Value::Int(1),
                Value::Null,
                Value::Null,
            ];
            let heard = heard(&puts(), mode, &mut frame);
            let once = (laid_as(&xs).1, laid_as(given));
            assert!(heard.iter().all(|told| *told == once), "{mode:?}");
            (heard.len(), said_by(&xs))
        };
        for plain in [
            Value::Int(5),
            Value::float(1.5),
            Value::str("a"),
            Value::Null,
        ] {
            for to in [0, LEAF, CLOSED | INSIDE, WRITTEN] {
                assert_eq!(told(to, &plain), (0, to), "{mode:?} {}", plain.repr());
            }
        }
        for given in [list_of(ints(&[1])), record(&[("a", Value::Null)])] {
            for its in [0, LEAF, LEAF | INSIDE, CLOSED, CLOSED | INSIDE, WRITTEN] {
                says(&given, its);
                let by = format!("{mode:?} {} {its:#x}", given.repr());
                // Of a receiver that says nothing it hears if the given doesn't either. One that says
                // that it leads nowhere says so no more, if nothing counts on it.
                for to in [0, LEAF, CLOSED] {
                    assert_eq!(told(to, &given), (if its == 0 { 2 } else { 0 }, 0), "{by}");
                }
                // If something does the runtime has to find out what's to be said.
                for to in [LEAF | INSIDE, CLOSED | INSIDE] {
                    assert_eq!(told(to, &given), (2, to), "{by}");
                }
                // One that's on the list needn't be asked about ever again.
                assert_eq!(told(WRITTEN, &given), (0, WRITTEN), "{by}");
            }
        }
        // A ring that goes through a function is known from the function. But what the receiver
        // says has to be put right.
        for (to, heard) in [
            (0, (0, 0)),
            (WRITTEN, (0, WRITTEN)),
            (LEAF, (0, 0)),
            (CLOSED | INSIDE, (2, CLOSED | INSIDE)),
        ] {
            assert_eq!(told(to, &a_function()), heard, "{mode:?} {to:#x}");
        }
    }
}

/// Nobody else has the list, and no function captured it: whatever goes into it closes no ring. What
/// it says of where it leads is so no more.
#[test]
fn a_store_into_what_nobody_else_has_closes_no_ring() {
    for mode in MODES {
        for given in [list_of(ints(&[1])), a_function()] {
            for (to, says_then) in [(0, 0), (LEAF, 0), (CLOSED | INSIDE, 0), (WRITTEN, WRITTEN)] {
                let xs = list_of(vec![Value::Null; 3]);
                says(&xs, to);
                let mut frame = vec![xs, given.clone(), Value::Int(1), Value::Null, Value::Null];
                let mut once = puts();
                once.main.instrs.truncate(1);
                once.main.instrs.push(Instr::abc(Op::RET, 0, 0, 0));
                assert_eq!(heard(&once, mode, &mut frame), [], "{mode:?} {to:#x}");
                assert_eq!(said_by(&frame[0]), says_then, "{mode:?} {to:#x}");
            }
        }
    }
}

/// `fn(node, given, 0, other) { stick kids = node.kids; <between> kids[0] = given; return node }`, where
/// `node` is being put together: nobody else has it, and nobody but `node` has the list. Nothing
/// leads to either then. The body asks that where it would ask the runtime, and it asks `node`
/// whether the list still lies there.
#[test]
fn a_store_into_what_is_being_put_together_closes_no_ring() {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Else {
        Nobody,
        HasTheNode,
        HasTheList,
        /// The node goes into its own list.
        IsGiven,
    }
    let told = |mode: Mode, who: Else, between: Option<Instr>| {
        let mut code = vec![Instr::abc(Op::GETFIELD, 4, 0, 0)];
        code.extend(between);
        code.push(Instr::abc(Op::SETINDEX, 4, 2, 1));
        code.push(Instr::abc(Op::RET, 0, 0, 0));
        let end = code.len() as u32 - 1;
        let mut f = function(5, 4, code);
        f.constants = vec![Constant::Str("kids".into())];
        let (code, rows) = load(&module(f), Rule::Every, mode);
        let kids = list_of(vec![Value::Null]);
        let node = whole(&record(&[("n", Value::Int(1)), ("kids", kids.clone())]));
        let has = match who {
            Else::Nobody | Else::IsGiven => Value::Null,
            Else::HasTheNode => node.clone(),
            Else::HasTheList => kids.clone(),
        };
        drop(kids);
        let given = match who {
            Else::IsGiven => node.clone(),
            _ => list_of(ints(&[1])),
        };
        let mut sites = vec![0; 256];
        (sites[0], sites[1]) = (found(shape_of(&node), 1), found(shape_of(&node), 1));
        let mut host = Recording {
            sites,
            ..Recording::default()
        };
        let other = list_of(ints(&[2]));
        let mut frame = vec![node, given, Value::Int(0), other, Value::Null];
        TOLD.with_borrow_mut(Vec::clear);
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 1000, &mut host);
        assert_eq!(stop, Stop::At(end), "{mode:?} {who:?}");
        drop(has);
        TOLD.with_borrow_mut(std::mem::take).len()
    };
    for mode in MODES {
        for (who, times) in [
            (Else::Nobody, 0),
            (Else::HasTheNode, 1),
            (Else::HasTheList, 1),
            (Else::IsGiven, 1),
        ] {
            assert_eq!(told(mode, who, None), times, "{mode:?} {who:?}");
        }
        // `node.kids = other` lies between. The list has as many holders as before if somebody
        // else has it, and `node` isn't one of them.
        let taken_out = Some(Instr::abc(Op::SETFIELD, 0, 0, 3));
        assert_eq!(told(mode, Else::Nobody, taken_out), 0, "{mode:?}");
        assert_eq!(told(mode, Else::HasTheList, taken_out), 1, "{mode:?}");
    }
}

/// `fn(tree, given) { stick part = tree.v; part.back = given; <the rest> }`. The runtime may look for what
/// holds itself when it hears of the store, and doesn't know that a register is lent `part`. If nobody
/// reads `tree` again its place may have something else, behind a way aside. So `part` has a holder more
/// meanwhile, unless nobody reads it either, or `tree` is read again.
#[test]
fn what_a_register_is_lent_is_held_while_the_runtime_hears_of_a_store() {
    let again = Instr::abc(Op::GETFIELD, 3, 0, 0);
    for mode in MODES {
        for (rest, gives, more) in [(None, 2, 1), (None, 1, 0), (Some(again), 2, 0)] {
            let mut code = vec![
                Instr::abc(Op::GETFIELD, 2, 0, 0),
                Instr::abc(Op::SETFIELD, 2, 1, 1),
            ];
            code.extend(rest);
            code.push(Instr::abc(Op::RET, gives, 0, 0));
            let end = code.len() as u32 - 1;
            let mut f = function(4, 2, code);
            f.constants = ["v", "back"].map(|k| Constant::Str(k.into())).to_vec();
            let (code, rows) = load(&module(f), Rule::Every, mode);
            let part = whole(&record(&[("n", Value::Int(1)), ("back", Value::Null)]));
            let tree = whole(&record(&[("v", part.clone())]));
            let mut sites = vec![0; 256];
            (sites[0], sites[2]) = (found(shape_of(&tree), 0), found(shape_of(&tree), 0));
            sites[1] = found(shape_of(&part), 1);
            let mut host = Recording {
                sites,
                ..Recording::default()
            };
            let given = list_of(ints(&[2]));
            let mut frame = vec![tree, given.clone(), Value::Null, Value::Null];
            TOLD.with_borrow_mut(Vec::clear);
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(end), "{mode:?}");
            assert_eq!(ctx.flags & Context::LEFT_ON_A_GUESS, 0);
            let told = TOLD.with_borrow_mut(std::mem::take);
            let told: Vec<_> = told.iter().map(|(to, given, ..)| (*to, *given)).collect();
            assert_eq!(told, [(laid_as(&part), laid_as(&given))], "{mode:?}");
            // The tree has it, and this test.
            assert_eq!(HAD.get(), 2 + more, "{mode:?} gives R{gives}");
            drop(frame);
            assert_eq!(holders(&part), 1, "{mode:?} gives R{gives}");
        }
    }
}

/// `fn(xs, of, 0, other) { stick v = of.v; xs[0] = v; of.v = other; return xs }`. The field's holder goes
/// along with `v`. So behind the first store two places have the list with one holder between them,
/// and whoever let go of one of the places would take it from the other. The runtime hears that
/// it's so. Where the field keeps the list it isn't.
#[test]
fn the_runtime_hears_that_a_value_is_on_its_way() {
    let taken_out = Instr::abc(Op::SETFIELD, 1, 0, 3);
    for mode in MODES {
        for (rest, on_the_way) in [(None, false), (Some(taken_out), true)] {
            let mut code = vec![
                Instr::abc(Op::GETFIELD, 4, 1, 0),
                Instr::abc(Op::SETINDEX, 0, 2, 4),
            ];
            code.extend(rest);
            code.push(Instr::abc(Op::RET, 0, 0, 0));
            let end = code.len() as u32 - 1;
            let mut f = function(5, 4, code);
            f.constants = vec![Constant::Str("v".into())];
            let (code, rows) = load(&module(f), Rule::Every, mode);
            let (xs, v) = (list_of(vec![Value::Null]), list_of(ints(&[1])));
            let of = whole(&record(&[("n", Value::Int(1)), ("v", v.clone())]));
            let mut sites = vec![0; 256];
            (sites[0], sites[2]) = (found(shape_of(&of), 1), found(shape_of(&of), 1));
            let mut host = Recording {
                sites,
                ..Recording::default()
            };
            let mut frame = vec![xs.clone(), of, Value::Int(0), Value::Null, Value::Null];
            TOLD.with_borrow_mut(Vec::clear);
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(end), "{mode:?}");
            let told = TOLD.with_borrow_mut(std::mem::take);
            let told = told.iter().map(|(to, given, _, way)| (*to, *given, *way));
            let want = (laid_as(&xs), laid_as(&v), on_the_way);
            assert_eq!(told.collect::<Vec<_>>(), [want], "{mode:?}");
            drop(frame);
            // The list has it, and this test.
            assert_eq!(holders(&v), 2, "{mode:?} {on_the_way}");
        }
    }
}

/// `fn() { snuff [kind, 7] }`, where `kind` is a captured variable: what is made of it says that it
/// leads nowhere, if `kind` does and something counts on that already.
#[test]
fn what_names_its_class_says_where_it_leads() {
    let mut f = function(
        2,
        0,
        vec![
            Instr::abc(Op::GETUP, 0, 0, 0),
            Instr::abc(Op::GETFIELD, 1, 0, 1),
            Instr::abc(Op::LISTOF, 1, 0, 0),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.lists = vec![vec![Operand::Reg(0), Operand::Const(0)]];
    f.constants = vec![Constant::Int(7), Constant::Str("a".into())];
    f.upvalues = vec![captured_local(0)];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for (its, says_then) in [
            (0, 0),
            (LEAF, 0),
            (CLOSED, 0),
            (LEAF | INSIDE, CLOSED),
            (CLOSED | INSIDE, CLOSED),
            (WRITTEN, 0),
        ] {
            let kind = whole(&record(&[("a", Value::Int(1))]));
            says(&kind, its);
            let mut sites = vec![0; 256];
            sites[1] = found(shape_of(&kind), 0);
            let mut host = Recording {
                captures: vec![kind.clone()],
                sites,
                ..Recording::default()
            };
            let mut frame = vec![Value::Null; 2];
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 1000, &mut host);
            assert_eq!(stop, Stop::At(3), "{mode:?}");
            assert_eq!(frame[1].repr(), "[{a: 1}, 7]");
            assert_eq!(said_by(&frame[1]), says_then, "{mode:?} {its:#x}");
            assert_eq!(said_by(&kind), its, "nobody writes to it");
        }
    }
}

/// `fn(xs, ys, 0) { stick a = [7]; <these> return xs }`, with `a` in R3.
fn makes_one(these: Vec<Instr>) -> Module {
    let mut code = vec![Instr::abc(Op::LISTOF, 3, 0, 0)];
    code.extend(these);
    code.push(Instr::abc(Op::RET, 0, 0, 0));
    let mut f = function(6, 3, code);
    f.lists = vec![
        vec![Operand::Const(0)],
        vec![Operand::Reg(3), Operand::Const(0)],
    ];
    f.constants = vec![Constant::Int(7)];
    module(f)
}

/// A list that was made here of numbers leads nowhere, and nobody has to ask it. As soon as
/// something was put into it that isn't so any more, by whichever name.
#[test]
fn what_is_made_here_leads_nowhere_until_it_gets_something() {
    let put = |to: u8, what: u8| Instr::abc(Op::SETINDEX, to, 2, what);
    let two = || (list_of(vec![Value::Null]), list_of(vec![Value::Null]));
    for mode in MODES {
        let told = |these: Vec<Instr>, to: u16| {
            let (xs, ys) = two();
            says(&xs, to);
            let mut frame = vec![xs.clone(), ys.clone(), Value::Int(0)];
            frame.resize(6, Value::Null);
            let heard = heard(&makes_one(these), mode, &mut frame);
            let name = |bits: u64| match bits {
                bits if bits == laid_as(&xs).1 => "xs",
                bits if bits == laid_as(&ys).1 => "ys",
                _ => "a",
            };
            let each = heard.iter().map(|(to, given)| (name(*to), name(given.1)));
            each.collect::<Vec<_>>()
        };
        assert_eq!(told(vec![put(0, 3)], 0), [], "{mode:?}");
        assert_eq!(told(vec![put(0, 3)], WRITTEN), [], "{mode:?}");
        // The other says that it leads nowhere, and something may count on it.
        assert_eq!(told(vec![put(0, 3)], CLOSED), [], "{mode:?}");
        let counted_on = CLOSED | INSIDE;
        assert_eq!(told(vec![put(0, 3)], counted_on), [("xs", "a")], "{mode:?}");
        // It goes into itself.
        assert_eq!(told(vec![put(3, 3)], 0), [("a", "a")], "{mode:?}");
        // It gets one that nobody knows. Nobody else has it so far, but then it goes into the other.
        let these = vec![put(3, 1), put(0, 3)];
        assert_eq!(told(these, 0), [("xs", "a")], "{mode:?}");
        // By the name that it has in another list.
        let read = Instr::abc(Op::GETINDEX, 4, 0, 2);
        let by_another = vec![put(0, 3), read, put(4, 1), put(1, 3)];
        let both = [("a", "ys"), ("ys", "a")];
        assert_eq!(told(by_another, 0), both, "{mode:?}");
        // Of several that were made here none has to be asked about, as long as nobody else has a
        // name for one and none goes into a part of itself.
        let around = Instr::abc(Op::LISTOF, 4, 1, 0);
        let another = Instr::abc(Op::LISTOF, 5, 0, 0);
        assert_eq!(told(vec![around, another, put(3, 5)], 0), [], "{mode:?}");
        assert_eq!(
            told(vec![around, another, put(5, 4), put(0, 5)], 0),
            [],
            "{mode:?}"
        );
        assert_eq!(told(vec![around, put(3, 4)], 0).len(), 1, "{mode:?}");
        assert_eq!(
            told(vec![around, another, put(5, 4), put(3, 5)], 0).len(),
            1
        );
        let into_itself = vec![put(0, 3), read, put(4, 3)];
        assert_eq!(told(into_itself, 0), [("a", "a")], "{mode:?}");
    }
}
