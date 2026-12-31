// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What is looked for in a text where the program says what: a body does it by itself, and
//! asks the runtime for a new text, for the place behind characters of several bytes, and for
//! what is too long.

use cigscript::stdlib::Alone;
use cigscript::value::Text;

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// `main(t) { snuff t.name(words...) }`, in each way the lowering writes it, and where the
/// call is. The result goes to R3.
fn ways(name: &str, words: &[&str]) -> Vec<(&'static str, Module, u32)> {
    let n = words.len() as u8;
    let loads = |from: u8| (1..=n).map(move |k| Instr::abx(Op::LOADK, from + k, u16::from(k)));
    let mut window = vec![steps(0, 1), Instr::abc(Op::MOV, 3, 0, 0)];
    window.extend(loads(3));
    window.push(Instr::abc(Op::CALLM, 3, 0, n));
    let mut other = vec![steps(0, 1)];
    other.extend(loads(4));
    other.push(Instr::abc(Op::CALLM_L, 3, 0, 0));
    let own = vec![steps(0, 1), Instr::abc(Op::CALLM_L, 3, 0, 1)];
    let of = |mut code: Vec<Instr>| {
        let pc = code.len() as u32 - 1;
        code.push(Instr::abc(Op::RET, 3, 0, 0));
        let mut main = function(8, 1, code);
        main.constants = [name]
            .iter()
            .chain(words)
            .map(|w| Constant::Str((*w).into()))
            .collect();
        let first = [Operand::Reg(0)].into_iter();
        let n = u16::from(n);
        main.lists = vec![
            first.clone().chain((5..5 + n).map(Operand::Reg)).collect(),
            first.chain((1..=n).map(Operand::Const)).collect(),
        ];
        (module(main), pc)
    };
    [("a window", window), ("a list", other), ("constants", own)]
        .into_iter()
        .map(|(way, code)| {
            let (m, pc) = of(code);
            (way, m, pc)
        })
        .collect()
}

/// `main(t) { snuff t.replace("\u{2}", "").name(word) }`: what the first call gives is a text
/// for certain. The second one's pc is 6.
fn of_a_text(name: &str, word: &str) -> Module {
    let mut main = function(
        8,
        1,
        vec![
            steps(0, 1),
            Instr::abc(Op::MOV, 3, 0, 0),
            Instr::abx(Op::LOADK, 4, 2),
            Instr::abx(Op::LOADK, 5, 3),
            Instr::abc(Op::CALLM, 3, 1, 2),
            Instr::abx(Op::LOADK, 4, 4),
            Instr::abc(Op::CALLM, 3, 0, 1),
            Instr::abc(Op::RET, 3, 0, 0),
        ],
    );
    let texts = [name, "replace", "\u{2}", "", word];
    main.constants = texts
        .iter()
        .map(|text| Constant::Str((*text).into()))
        .collect();
    module(main)
}

/// How a run of a body went: where it left, R3, and the host.
type Went = (Stop, Value, Recording, Context);

/// A body, to be run as often as somebody wants.
fn body(m: &Module, mode: Mode) -> impl Fn(&[Value], Recording) -> Went {
    let (code, rows) = load(m, Rule::Every, mode);
    move |args, mut host| {
        let mut frame = args.to_vec();
        frame.resize(8, Value::Null);
        let (stop, ctx) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        (stop, frame[3].clone(), host, ctx)
    }
}

/// Texts of every length about a word's and two words', and some with longer characters.
fn texts() -> Vec<String> {
    let mut all = Vec::new();
    for len in [0, 1, 2, 7, 8, 9, 15, 16, 17, 24, 25, 40] {
        let plain = "no, such; thing. ".repeat(3)[..len].to_string();
        for at in [0, len / 2, len.saturating_sub(1)] {
            let mut with = plain.clone();
            with.replace_range(at..(at + 1).min(len), "&");
            all.push(with);
        }
        all.push(plain);
    }
    let others = [
        "é",
        "é&",
        "&é",
        "日本語 & 日本語",
        "日本語日本語日本語",
        "\u{2c2c}\u{ac}",
    ];
    all.extend(others.map(str::to_string));
    all
}

/// Whose text it is, and whether somebody has read that each character is a byte.
fn given(text: &str, known: bool) -> Value {
    let text = Text::new(text);
    if known {
        let _ = Text::is_one_byte(&text);
    }
    Value::Str(text)
}

#[test]
fn a_body_says_by_itself_whether_a_text_has_a_character_and_where() {
    for mode in MODES {
        let [contains, find] = ["contains", "find"].map(|name| body(&of_a_text(name, "&"), mode));
        for text in texts() {
            for known in [false, true] {
                let said = format!("{mode:?} {text:?}, known: {known}");
                let given = given(&text, known);
                let run = |body: &dyn Fn(&[Value], Recording) -> Went| {
                    let host = Recording {
                        builtin_returns: vec![Came::Back(Value::Int(-7))],
                        ..Recording::default()
                    };
                    let (stop, got, host, _) = body(std::slice::from_ref(&given), host);
                    assert_eq!(stop, Stop::At(7), "{said}");
                    (got.repr(), host.builtin_calls.len())
                };
                assert_eq!(
                    run(&contains),
                    (text.contains('&').to_string(), 0),
                    "{said}"
                );
                let place = text.chars().position(|c| c == '&');
                let answer = match place {
                    // Nobody knows how many characters are in front of it.
                    Some(at) if at > 0 && !(known && text.is_ascii()) => ("-7".to_string(), 1),
                    Some(at) => (at.to_string(), 0),
                    None => ("-1".to_string(), 0),
                };
                assert_eq!(run(&find), answer, "{said}");
                assert_eq!(holders(&given), 1, "{said}");
            }
        }
    }
}

/// How long a text has to be for the runtime to look through it, and the ends that the code
/// can't tell from a length: the runtime is asked, whatever it says.
#[test]
fn a_long_text_and_an_odd_character_are_the_runtimes() {
    let long = |n: usize| "x".repeat(n);
    let asked = [
        ("contains", "&", long(385), true),
        ("contains", "&", long(384), false),
        ("contains", "&", "&".to_string() + &long(600), true),
        ("find", "&", long(385), true),
        ("find", "&", long(384), false),
        ("contains", "\u{0}", String::new(), false),
        ("contains", "\u{1}", String::new(), false),
        ("contains", "\u{2}", String::new(), false),
        ("contains", "\u{7f}", String::new(), false),
        ("contains", "\u{80}", String::new(), true),
        ("contains", "", String::new(), true),
        ("contains", "&&", "a & b".to_string(), true),
        ("ends_with", "\u{1}", String::new(), true),
        ("ends_with", "a\u{0}", String::new(), true),
        ("ends_with", "123456789", String::new(), true),
        ("ends_with", "", String::new(), true),
        ("starts_with", "", String::new(), true),
        ("starts_with", "\u{0}\u{1}", String::new(), false),
    ];
    for mode in MODES {
        for (name, word, text, is_asked) in &asked {
            let said = format!("{mode:?} {name} {word:?} of {}", text.len());
            let given = given(text, true);
            let gives = match *name {
                "find" => Value::Int(77),
                _ => Value::bool(true),
            };
            // The `replace` in front of it goes through such a one no more than this does.
            let mut first = vec![Came::Back(given.clone())];
            first.retain(|_| text.len() > 384);
            let before = first.len();
            first.push(Came::Back(gives.clone()));
            let host = Recording {
                builtin_returns: first,
                ..Recording::default()
            };
            let (stop, got, host, _) = body(&of_a_text(name, word), mode)(&[given], host);
            assert_eq!(stop, Stop::At(7), "{said}");
            assert_eq!(
                host.builtin_calls.len() - before,
                usize::from(*is_asked),
                "{said}"
            );
            if *is_asked {
                assert_eq!(got.repr(), gives.repr(), "{said}");
            }
        }
    }
}

#[test]
fn a_body_says_by_itself_how_a_text_begins_and_ends() {
    let whole = "abcdefghijklmnopqrstuvwxyz0123456789é";
    let mut ends: Vec<&str> = (1..=8)
        .map(|n| &whole[whole.len() - n - 2..whole.len() - 2])
        .collect();
    ends.extend(["é", "9é", "6789é", "\u{7f}"]);
    let begins: Vec<&str> = [1, 2, 3, 4, 5, 7, 8, 9, 12, 16, 31, 32]
        .map(|n| &whole[..n])
        .into();
    let cut = |from: usize, to: usize| whole.get(from..to).map(str::to_string);
    let mut all: Vec<String> = (0..=whole.len()).filter_map(|n| cut(0, n)).collect();
    all.extend((0..=whole.len()).filter_map(|n| cut(n, whole.len())));
    all.extend((0..=whole.len() - 2).filter_map(|n| cut(n, whole.len() - 2)));
    // One that differs in one place alone.
    all.extend((0..32).map(|n| whole[..32].replace(&whole[n..=n], "_")));
    // Each lies where one with more of the same has just been: behind its end is what would fit.
    let again = |text: &str| {
        let room = text.len().max(1).next_multiple_of(16);
        let longer: String = whole
            .chars()
            .filter(char::is_ascii)
            .cycle()
            .take(room)
            .collect();
        drop(Text::new(&longer));
        given(text, false)
    };
    for mode in MODES {
        for (name, words) in [("starts_with", &begins), ("ends_with", &ends)] {
            for word in words {
                for (way, m, pc) in ways(name, &[word]) {
                    let run = body(&m, mode);
                    for text in &all {
                        let said = format!("{mode:?}, {way}: {text:?}.{name}({word:?})");
                        let is = match name {
                            "starts_with" => text.starts_with(word),
                            _ => text.ends_with(word),
                        };
                        let host = Recording::default();
                        let (stop, got, host, _) = run(&[again(text)], host);
                        assert_eq!(
                            (stop, got.repr()),
                            (Stop::At(pc + 1), is.to_string()),
                            "{said}"
                        );
                        assert!(host.builtin_calls.is_empty(), "{said}");
                    }
                }
            }
        }
    }
}

/// A `replace` that finds nothing gives the block that it was given, with a holder more: the
/// register's. The runtime hears nothing of it.
#[test]
fn a_replace_that_finds_nothing_gives_the_same_text() {
    for (way, m, pc) in ways("replace", &["&", "&amp;"]) {
        for mode in MODES {
            let run = body(&m, mode);
            for text in texts().into_iter().filter(|text| !text.contains('&')) {
                let said = format!("{mode:?}, {way}: {text:?}");
                let given = given(&text, false);
                let (stop, got, host, ctx) =
                    run(std::slice::from_ref(&given), Recording::default());
                assert_eq!(stop, Stop::At(pc + 1), "{said}");
                let (Value::Str(one), Value::Str(other)) = (&got, &given) else {
                    panic!("{said}: {}", got.repr());
                };
                assert!(Text::ptr_eq(one, other), "{said}");
                assert_eq!((ctx.steps_left, ctx.flags), (99, 0), "{said}");
                let others = [&host.quick_calls, &host.again_calls, &host.clear_calls];
                assert!(others.iter().all(|calls| calls.is_empty()), "{said}");
                assert!(host.builtin_calls.is_empty() && host.run_calls.is_empty());
                drop((got, host));
                assert_eq!(holders(&given), 1, "{said}");
            }
        }
    }
}

/// Of one that finds something the runtime makes the text, which has one holder, and the one
/// that it was made from has those that it had.
#[test]
fn a_replace_that_finds_something_gives_what_the_runtime_made() {
    let which = Alone::method("replace", 3).expect("a text's").number();
    for (way, m, pc) in ways("replace", &["&", "&amp;"]) {
        for mode in MODES {
            let run = body(&m, mode);
            for text in texts().into_iter().filter(|text| text.contains('&')) {
                let said = format!("{mode:?}, {way}: {text:?}");
                let (given, made) = (given(&text, false), Value::str("made"));
                let host = Recording {
                    builtin_returns: vec![Came::Back(made.clone())],
                    ..Recording::default()
                };
                let (stop, got, host, ctx) = run(std::slice::from_ref(&given), host);
                assert_eq!(
                    (stop, &*got.repr()),
                    (Stop::At(pc + 1), "\"made\""),
                    "{said}"
                );
                let args = [text.as_str(), "&", "&amp;"].map(|arg| Value::str(arg).repr());
                assert_eq!(host.builtin_calls, [(which, args.to_vec())], "{said}");
                assert_eq!((ctx.steps_left, ctx.flags), (99, 0), "{said}");
                drop((got, host));
                assert_eq!((holders(&given), holders(&made)), (1, 1), "{said}");
            }
        }
    }
}

/// An error of the runtime's is raised where the call is, and what isn't called on a text the
/// bytecode does: nothing was done by then.
#[test]
fn a_replace_that_fails_leaves_everything_as_it_was() {
    for (way, m, pc) in ways("replace", &["&", "&amp;"]) {
        for mode in MODES {
            let said = format!("{mode:?}, {way}");
            let run = body(&m, mode);
            let text = given("a & b", false);
            let host = Recording {
                builtin_returns: vec![Came::Raised],
                ..Recording::default()
            };
            let (stop, _, host, ctx) = run(std::slice::from_ref(&text), host);
            assert_eq!((stop, ctx.flags), (Stop::Raised(pc), 0), "{said}");
            assert_eq!(host.builtin_calls.len(), 1, "{said}");
            assert_eq!(holders(&text), 1, "{said}");
            for other in [
                Value::Null,
                Value::Int(3),
                list_of(ints(&[1])),
                Value::bool(true),
            ] {
                let (stop, _, host, ctx) = run(std::slice::from_ref(&other), Recording::default());
                assert_eq!(stop, Stop::At(pc), "{said}: {}", other.repr());
                assert_eq!(ctx.flags, Context::LEFT_ON_A_GUESS, "{said}");
                assert!(host.builtin_calls.is_empty(), "{said}");
            }
        }
    }
}

/// `main(t, w) { snuff t.replace("&", w) }`: what is no text is an error though nothing is to be
/// replaced, so the runtime is asked for as long as nobody knows what `w` is. And a list has a
/// `contains` as well: where nobody knows what it's called on the runtime looks.
#[test]
fn what_may_be_no_text_is_the_runtimes_to_ask() {
    let of = |name: &str, args: &[Operand]| {
        let code = vec![
            steps(0, 1),
            Instr::abc(Op::CALLM_L, 3, 0, 0),
            Instr::abc(Op::RET, 3, 0, 0),
        ];
        let mut main = function(8, 2, code);
        main.constants = vec![Constant::Str(name.into()), Constant::Str("&".into())];
        main.lists = vec![args.to_vec()];
        module(main)
    };
    let (t, w, k) = (Operand::Reg(0), Operand::Reg(1), Operand::Const(1));
    for mode in MODES {
        for (name, args) in [
            ("replace", &[t, k, w][..]),
            ("contains", &[t, k]),
            ("find", &[t, k]),
        ] {
            let given = [given("nothing", true), Value::str("w")];
            let host = Recording {
                builtin_returns: vec![Came::Back(Value::Int(1))],
                ..Recording::default()
            };
            let (stop, _, host, _) = body(&of(name, args), mode)(&given, host);
            assert_eq!(
                (stop, host.builtin_calls.len()),
                (Stop::At(2), 1),
                "{mode:?} {name}"
            );
        }
    }
}

/// The program puts a function of its own under the name in some map, on a way that isn't taken
/// here. So whatever it's called on may be that map, and the runtime looks. A text of the
/// program is none.
#[test]
fn what_some_map_may_have_a_function_under_is_the_runtimes_to_look_at() {
    let of = |name: &str, on: Operand| {
        let code = vec![
            steps(0, 1),
            Instr::abx(Op::TESTN, 1, 2),
            Instr::abx(Op::CLOSURE, 4, 0),
            Instr::abc(Op::SETFIELD, 1, 0, 4),
            Instr::abc(Op::CALLM_L, 3, 0, 0),
            Instr::abc(Op::RET, 3, 0, 0),
        ];
        let mut main = function(8, 2, code);
        main.constants = [name, "a", "a text"]
            .map(|text| Constant::Str(text.into()))
            .into();
        let (what, with) = (Operand::Const(1), Operand::Const(2));
        main.lists = vec![match name {
            "replace" => vec![on, what, with],
            _ => vec![on, what],
        }];
        main.children = vec![add()];
        module(main)
    };
    let args = [Value::Int(0), Value::map(Default::default())];
    for mode in MODES {
        for name in ["replace", "contains", "find", "starts_with", "ends_with"] {
            for (on, asked) in [(Operand::Reg(1), 1), (Operand::Const(2), 0)] {
                let said = format!("{mode:?} {name} of {on:?}");
                let host = Recording {
                    quick_returns: vec![(1, Some((3, Value::Int(7))))],
                    builtin_returns: vec![Came::Back(Value::str("made"))],
                    ..Recording::default()
                };
                let (stop, _, host, _) = body(&of(name, on), mode)(&args, host);
                assert_eq!(
                    (stop, host.quick_calls.len()),
                    (Stop::At(5), asked),
                    "{said}"
                );
            }
        }
    }
}

/// `x = t.replace("&", "+"); y = x; x = x.replace("<", "-"); return y`: whoever was lent the text
/// from the place that gets the new one has it for himself before anybody looks, whether
/// something is found then or not.
#[test]
fn who_has_the_text_beside_it_keeps_it() {
    let mut main = function(
        8,
        1,
        vec![
            steps(0, 1),
            Instr::abc(Op::CALLM_L, 3, 0, 0),
            Instr::abc(Op::MOV, 5, 3, 0),
            Instr::abc(Op::CALLM_L, 3, 0, 1),
            Instr::abc(Op::RET, 5, 0, 0),
        ],
    );
    let texts = ["replace", "&", "+", "<", "-"];
    main.constants = texts.map(|text| Constant::Str(text.into())).into();
    let list = |on, k| vec![Operand::Reg(on), Operand::Const(k), Operand::Const(k + 1)];
    main.lists = vec![list(0, 1), list(3, 3)];
    let m = module(main);
    for mode in MODES {
        let run = body(&m, mode);
        for (first, second) in [
            ("a & b", "c < d"),
            ("a & b", "c"),
            ("a", "a"),
            ("a <", "a <"),
        ] {
            let said = format!("{mode:?} {first:?}, {second:?}");
            let given = given(first, false);
            let (one, two) = (Value::str(second), Value::str("the last"));
            let mut returns = vec![Came::Back(one.clone()), Came::Back(two.clone())];
            if !first.contains('&') {
                returns.remove(0);
            }
            let host = Recording {
                builtin_returns: returns,
                ..Recording::default()
            };
            let (stop, _, host, _) = run(std::slice::from_ref(&given), host);
            assert_eq!(stop, Stop::At(4), "{said}");
            let asked = usize::from(first.contains('&')) + usize::from(second.contains('<'));
            assert_eq!(host.builtin_calls.len(), asked, "{said}");
            drop(host);
            // The frame is gone by now, and with it whatever it held.
            let left = [&given, &one, &two].map(holders);
            assert_eq!(left, [1, 1, 1], "{said}");
        }
    }
}
