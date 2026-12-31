// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What machine code changes where it lies: a text that only its variable holds is made longer
//! there, and a list's last item is taken out. The runtime makes a text longer that somebody
//! else holds too, or whose block has no room.

use super::*;
use cig_native::text::Text;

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
        quick_returns: vec![(1, Some((0, Value::str(&whole))))],
        ..Recording::default()
    };
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    let said = format!("{mode:?} {s:?} {more:?} {kept}");
    assert_eq!(stop, Stop::At(2), "{said}");
    assert!(
        host.run_calls.is_empty() && host.again_calls.is_empty(),
        "{said}"
    );
    let by_the_runtime = host.quick_calls.len();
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
