// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What machine code changes where it lies: a text that only its variable holds is made longer
//! there, a list gets an item, and a list's last item is taken out. The runtime makes a text
//! longer that somebody else holds too, or whose block has no room, and gives a list room. It
//! needs no frame for either.

use super::*;
use cig_native::text::Text;
use cigscript::stdlib::Alone;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// The texts' bytes go on to a multiple of so many.
const APART: usize = 16;

/// `fn(s, c) { s = s + c; return s }`, where `c` is this text of the program, or an argument
/// that was held against one in front of that, so that it's known to be a text.
fn grows(known: Option<&str>) -> Module {
    let add = match known {
        Some(_) => Instr::abc(Op::ADDK, 0, 0, 1),
        None => Instr::abc(Op::ADD, 0, 0, 1),
    };
    let asked = Instr::abc(Op::LTK, 2, 1, 0);
    let mut f = function(3, 2, vec![asked, add, Instr::abc(Op::RET, 0, 0, 0)]);
    f.constants = ["x", known.unwrap_or("?")]
        .map(|text| Constant::Str(text.into()))
        .into();
    module(f)
}

/// Where the bytes of a text lie.
fn at(value: &Value) -> usize {
    match value {
        Value::Str(text) => text.as_ptr() as usize,
        other => panic!("{} is no text", other.repr()),
    }
}

/// `s` and then `more`, by the body and by nobody else, or by the runtime. What the body gave
/// has to be the text, with one holder, known to be one of single bytes only if it is.
fn made_longer(m: &Module, mode: Mode, (s, more): (&str, &str), kept: bool) -> bool {
    let (code, rows) = load(m, Rule::Every, mode);
    let whole = format!("{s}{more}");
    let mut frame = vec![Value::str(s), Value::str(more), Value::Null];
    for text in &frame[..2] {
        if let Value::Str(text) = text {
            let _ = Text::is_one_byte(text);
        }
    }
    let somebody = kept.then(|| frame[0].clone());
    let before = at(&frame[0]);
    let mut host = Recording {
        grown: vec![Value::str(&whole)],
        ..Recording::default()
    };
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    let said = format!("{mode:?} {s:?} {more:?} {kept}");
    assert_eq!(stop, Stop::At(2), "{said}");
    assert!(
        host.run_calls.is_empty() && host.again_calls.is_empty(),
        "{said}"
    );
    let by_the_runtime = host.grow_calls.len();
    assert!(
        host.quick_calls.is_empty(),
        "{said}: no frame stands for it"
    );
    assert!(by_the_runtime < 2, "{said}: it was asked once");
    assert_eq!(frame[0].repr(), Value::str(&whole).repr(), "{said}");
    assert_eq!(holders(&frame[0]), 1, "{said}");
    if let Value::Str(text) = &frame[0] {
        assert_eq!(Text::is_one_byte(text), whole.is_ascii(), "{said}");
    }
    if let Some(somebody) = somebody {
        assert_eq!(
            somebody.repr(),
            Value::str(s).repr(),
            "{said}: it keeps what it was"
        );
    }
    assert_eq!(at(&frame[0]) == before, by_the_runtime == 0, "{said}");
    by_the_runtime == 0
}

#[test]
fn a_text_that_nobody_else_holds_is_made_longer_where_it_lies() {
    let long = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let others = ["é", "日", "aé", "ééé", "日本 é"];
    let given = grows(None);
    for mode in MODES {
        for had in 0..=40 {
            let s = &long[..had];
            let mut all: Vec<&str> = (0..=20).map(|n| &long[40..40 + n]).collect();
            all.extend(others);
            for more in all {
                // Of the text's block nobody knows more than that it goes on so far.
                let room = had.next_multiple_of(APART) - had;
                let fits = !more.is_empty() && more.len() <= room;
                assert_eq!(made_longer(&given, mode, (s, more), false), fits);
                assert!(!made_longer(&given, mode, (s, more), true));
                if had % 5 == 0 || had > 30 {
                    let known = grows(Some(more));
                    assert_eq!(made_longer(&known, mode, (s, more), false), fits);
                }
            }
        }
        // Behind a text that isn't of single bytes.
        for s in others {
            assert!(made_longer(&given, mode, (s, "xy"), false));
        }
    }
}

/// `fn(s, a, b) { s += "${a}${7}${b}"; return s }`, where the text that goes behind `s` is read
/// again if it `stays`.
fn goes_behind(stays: bool) -> Module {
    let asked = Instr::abc(Op::LTK, 4, 0, 0);
    let text = Instr::abc(Op::INTERP_L, 3, 0, 0);
    let add = Instr::abc(Op::ADD, 0, 0, 3);
    let mut code = vec![asked, text, add];
    if stays {
        code.push(Instr::abc(Op::MOV, 4, 3, 0));
    }
    code.push(Instr::abc(Op::RET, 0, 0, 0));
    let mut f = function(5, 3, code);
    f.constants = vec![Constant::Str("x".into()), Constant::Int(7)];
    f.lists = vec![vec![Operand::Reg(1), Operand::Const(1), Operand::Reg(2)]];
    module(f)
}

/// The parts of a text in quotes go behind the one that it's added to, and no text is made of
/// them between. The runtime is given that one with its holder, and what comes back is in its
/// place. Where somebody reads the text in quotes again it's made, and then added.
#[test]
fn a_text_in_quotes_goes_straight_behind_the_one_it_is_added_to() {
    let which = Alone::text(0, 0).expect("a number");
    let behind = which.behind_another().expect("a text").number();
    for mode in MODES {
        let (code, rows) = load(&goes_behind(false), Rule::Every, mode);
        for kept in [false, true] {
            let said = format!("{mode:?}, kept: {kept}");
            let list = list_of(ints(&[1, 2]));
            let mut frame = vec![Value::str("page "), list.clone(), Value::float(0.5)];
            frame.resize(5, Value::Null);
            let somebody = kept.then(|| frame[0].clone());
            let made = Value::str("page [1, 2]70.5");
            let mut host = Recording {
                grown: vec![made.clone()],
                ..Recording::default()
            };
            let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(3), "{said}");
            let given = ["\"page \"", "[1, 2]", "0.5"].map(str::to_string).to_vec();
            assert_eq!(host.grow_calls, [(behind, given)], "{said}");
            assert!(
                host.builtin_calls.is_empty() && host.quick_calls.is_empty(),
                "{said}"
            );
            assert_eq!((ctx.steps_left, ctx.flags), (100, 0), "{said}");
            assert_eq!(frame[0].repr(), made.repr(), "{said}");
            assert_eq!([holders(&made), holders(&list)], [2, 2], "{said}");
            // The text's own place is as it was: nobody made one.
            assert_eq!(frame[3].repr(), "null", "{said}");
            if let Some(somebody) = somebody {
                assert_eq!(
                    (&*somebody.repr(), holders(&somebody)),
                    ("\"page \"", 1),
                    "{said}"
                );
            }
        }
        let (code, rows) = load(&goes_behind(true), Rule::Every, mode);
        let mut frame = vec![Value::str("page "), Value::Int(1), Value::Int(2)];
        frame.resize(5, Value::Null);
        let mut host = Recording {
            builtin_returns: vec![Came::Back(Value::str("172"))],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!(stop, Stop::At(4), "{mode:?}");
        // There is room for so little, and nobody is asked.
        let asked = (host.builtin_calls.len(), host.grow_calls.len());
        assert_eq!(asked, (1, 0), "{mode:?}");
        assert_eq!(frame[0].repr(), "\"page 172\"", "{mode:?}");
    }
}

/// `fn(s, a, b, t) { CODE; return s }`, where `s` and `t` are texts for sure, and the list of the
/// text in quotes is `"${a}${7}${b}"`.
fn beside_a_sum(code: &[Instr]) -> Module {
    let mut all = vec![Instr::abc(Op::LTK, 5, 0, 0), Instr::abc(Op::LTK, 5, 3, 0)];
    all.extend_from_slice(code);
    all.push(Instr::abc(Op::RET, 0, 0, 0));
    let mut f = function(7, 4, all);
    f.constants = vec![Constant::Str("x".into()), Constant::Int(7)];
    f.lists = vec![vec![Operand::Reg(1), Operand::Const(1), Operand::Reg(2)]];
    module(f)
}

/// A text in quotes goes behind another one only if it's what is added there, and if nobody
/// comes to that sum with something else.
#[test]
fn a_text_in_quotes_stays_by_itself_where_the_sum_is_another_ones_too() {
    let text = Instr::abc(Op::INTERP_L, 4, 0, 0);
    let of_another = beside_a_sum(&[text, Instr::abc(Op::ADD, 0, 0, 3)]);
    // `u = t; if a < b { u = "${a}${7}${b}" }; s += u`
    let two_ways = beside_a_sum(&[
        Instr::abc(Op::MOV, 4, 3, 0),
        Instr::abc(Op::LTJ, 1, 2, 1),
        Instr::asbx(Op::JMP, 0, 1),
        text,
        Instr::abc(Op::ADD, 0, 0, 4),
    ]);
    for mode in MODES {
        for (m, a, b, want) in [
            (&of_another, 1, 2, "page t"),
            (&two_ways, 1, 2, "page 172"),
            (&two_ways, 2, 1, "page t"),
        ] {
            let (code, rows) = load(m, Rule::Every, mode);
            let mut frame = vec![Value::str("page "), Value::Int(a), Value::Int(b)];
            frame.push(Value::str("t"));
            frame.resize(7, Value::Null);
            for text in [&frame[0], &frame[3]] {
                if let Value::Str(text) = text {
                    let _ = Text::is_one_byte(text);
                }
            }
            let mut host = Recording {
                builtin_returns: vec![Came::Back(Value::str("172"))],
                ..Recording::default()
            };
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            let said = format!("{mode:?} {a} {b} {want}");
            let Stop::At(_) = stop else {
                panic!("{said}: {stop:?}");
            };
            assert!(host.grow_calls.is_empty(), "{said}: nothing goes behind it");
            assert_eq!(frame[0].repr(), Value::str(want).repr(), "{said}");
        }
    }
}

/// `was = s; s += "${a}${7}${b}"; return s`, and `was` is read by whoever goes on. It holds the
/// text by itself when the runtime gets it, or that would be made longer under its feet.
#[test]
fn whoever_was_lent_the_text_holds_it_before_it_gets_longer() {
    let m = beside_a_sum(&[
        Instr::abc(Op::MOV, 6, 0, 0),
        Instr::abc(Op::INTERP_L, 4, 0, 0),
        Instr::abc(Op::ADD, 0, 0, 4),
        Instr::abc(Op::LTK, 5, 6, 0),
    ]);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        let mut frame = vec![Value::str("page "), Value::Int(1), Value::Int(2)];
        frame.push(Value::str("t"));
        frame.resize(7, Value::Null);
        let mut host = Recording {
            grown: vec![Value::str("page 172")],
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert!(matches!(stop, Stop::At(_)), "{mode:?}: {stop:?}");
        assert_eq!(host.grow_calls.len(), 1, "{mode:?}");
        assert_eq!(host.grow_holders, [2], "{mode:?}: its place, and `was`");
        assert_eq!(frame[0].repr(), "\"page 172\"", "{mode:?}");
    }
}

/// `fn(xs) { x = xs; x = x.pop(); return x }`
fn pops() -> Module {
    let mut f = function(
        2,
        1,
        vec![
            Instr::abc(Op::MOV, 1, 0, 0),
            Instr::abc(Op::CALLM, 1, 0, 0),
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.constants = vec![Constant::Str("pop".into())];
    module(f)
}

#[test]
fn the_last_item_goes_with_the_holder_that_it_had() {
    let m = pops();
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for item in of_each_kind() {
            for before in 0..3 {
                let owns = matches!(item, Value::Str(_) | Value::List(_) | Value::Map(_));
                let had = if owns { holders(&item) } else { 0 };
                let mut all = vec![Value::Int(7); before];
                all.push(item.clone());
                let list = Value::list(all);
                let mut frame = vec![list.clone(), Value::Null];
                let mut host = Recording::default();
                let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                let said = format!("{mode:?} {} behind {before}", item.repr());
                assert_eq!(stop, Stop::At(2), "{said}");
                assert!(host.quick_calls.is_empty(), "{said}: nobody is asked");
                assert_eq!(frame[1].repr(), item.repr(), "{said}");
                assert_eq!(list.repr(), Value::list(vec![Value::Int(7); before]).repr());
                assert_eq!(holders(&list), 2, "{said}");
                if owns {
                    assert_eq!(holders(&item), had + 1, "{said}");
                }
            }
        }
        // A list of nothing has none to give.
        let list = Value::list(Vec::new());
        let mut frame = vec![list.clone(), Value::Int(1)];
        let mut host = Recording::default();
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert_eq!((stop, frame[1].repr()), (Stop::At(2), "null".to_string()));
        assert_eq!((list.repr(), holders(&list)), ("[]".to_string(), 2));
    }
}

/// `fn(xs, v) { xs.push(v); xs.push(v); return len(xs) }`, and the list stays in R0.
fn pushes() -> Module {
    let push = || {
        [
            Instr::abc(Op::MOV, 2, 0, 0),
            Instr::abc(Op::MOV, 3, 1, 0),
            Instr::abc(Op::CALLM, 2, 0, 1),
        ]
    };
    let mut code = vec![steps(0, 1)];
    code.extend(push());
    code.extend(push());
    code.push(Instr::abc(Op::RET, 0, 0, 0));
    let mut f = function(4, 2, code);
    f.constants = vec![Constant::Str("push".into())];
    module(f)
}

/// A list without room gets some, once, and the item goes to where the items lie then. The body
/// puts it there: nothing else is asked of the runtime, and no register goes to the frame for it.
/// (Nobody can say what such a list has. So it's a list of values, or is made one there.)
#[test]
fn a_list_gets_an_item_whether_there_is_room_or_not() {
    let m = pushes();
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        for n in [0usize, 1, 2, 3, 4, 5, 8, 100] {
            for spare in [0usize, 1, 2, 7] {
                for v in [
                    Value::Int(-1),
                    Value::float(0.5),
                    Value::str("a text"),
                    Value::list(vec![Value::Int(7)]),
                ] {
                    let mut items = cigscript::held::New::with_room(n + spare);
                    (0..n).for_each(|i| items.push(Value::str(format!("item {i}"))));
                    let room = items.capacity();
                    let xs = Value::List(items.into());
                    let said = format!("{mode:?}, {n} items, room for {room}, {}", v.repr());
                    let was = elements(&xs);
                    let held = holders_of(&v);
                    let mut frame = vec![xs.clone(), v.clone(), Value::Null, Value::Null];
                    let mut host = Recording::default();
                    MADE_PLAIN.with_borrow_mut(Vec::clear);
                    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
                    assert_eq!(stop, Stop::At(7), "{said}");
                    assert!(
                        host.quick_calls.is_empty()
                            && host.push_calls.is_empty()
                            && host.run_calls.is_empty()
                            && host.again_calls.is_empty(),
                        "{said}"
                    );
                    // There's room for four at the least, or for as many again. (Of one that
                    // has none nobody knows what its memory is for.)
                    let asked = match (n, room - n) {
                        (0, 1) => 2,
                        (0, _) | (_, 0 | 1) => 1,
                        _ => 0,
                    };
                    let made = MADE_PLAIN.with_borrow(Clone::clone);
                    assert_eq!(made, vec![1; asked], "{said}");
                    let now = elements(&xs);
                    assert_eq!(now[..n], was[..], "{said}");
                    assert_eq!(now[n..], [v.repr(), v.repr()], "{said}");
                    // The two items hold it, and nobody else does more than before.
                    drop(frame);
                    if let Some(held) = held {
                        assert_eq!(holders_of(&v), Some(held + 2), "{said}");
                    }
                    drop(xs);
                    assert_eq!(holders_of(&v), held, "{said}");
                }
            }
        }
        // The list itself is an item like any other.
        let xs = Value::list(vec![Value::Int(1)]);
        let mut frame = vec![xs.clone(), xs.clone(), Value::Null, Value::Null];
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut Recording::default());
        assert_eq!(stop, Stop::At(7), "{mode:?}");
        drop(frame);
        assert_eq!(holders_of(&xs), Some(3), "{mode:?}");
        let Value::List(list) = &xs else { panic!() };
        assert_eq!(list.borrow().len(), 3);
        list.borrow_mut().clear();
        assert_eq!(holders_of(&xs), Some(1), "{mode:?}");
    }
}

/// How many holders the block of a value has, if it has one.
fn holders_of(v: &Value) -> Option<usize> {
    matches!(v, Value::Str(_) | Value::List(_)).then(|| holders(v))
}
