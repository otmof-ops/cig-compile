// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! One character of a text by its place. Where each character of the text is known to be a
//! byte, machine code takes it from the runtime's row of texts of one character, and asks
//! for nothing. Everything else is the runtime's.

use super::called::{apart, Bodies, PLENTY, REGISTERS};
use super::*;
use cig_native::text::Text;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// The runtime's texts of one character, one for each byte that is one.
fn row() -> Vec<Text> {
    let of = |c: u8| Text::new(char::from(c).to_string().as_str());
    (0u8..128).map(of).collect()
}

/// `R2 = R0[R1]` of a text that stands in the program, with `behind` it.
fn one_of(text: &str, i: i16, behind: &[Instr]) -> Module {
    let mut instrs = vec![
        Instr::abx(Op::LOADK, 0, 0),
        Instr::asbx(Op::LOADINT, 1, i),
        Instr::abc(Op::GETINDEX, 2, 0, 1),
    ];
    instrs.extend(behind);
    let mut f = function(4, 4, instrs);
    f.constants = vec![Constant::Str(text.into())];
    f.lists = vec![vec![Operand::Reg(2), Operand::Reg(2)]];
    module(f)
}

fn ret(r: u8) -> Instr {
    Instr::abc(Op::RET, r, 0, 0)
}

/// A frame that the body runs on, whose `R2` held a list before, and which instructions the
/// runtime ran: each leaves the text `given` there.
fn run(m: &Module, mode: Mode, letters: &[Text], known: bool) -> (Vec<Value>, Vec<u32>) {
    let (code, rows) = load(m, Rule::Every, mode);
    let text = |frame: &[Value]| match &frame[0] {
        Value::Str(text) => Text::clone(text),
        other => panic!("{} is no text", other.repr()),
    };
    // A run before this one, for the constant that it leaves in `R0`.
    let mut before = vec![Value::Null; 4];
    let mut host = Recording {
        quick_returns: vec![(1, Some((2, Value::str("given")))); 2],
        ..Recording::default()
    };
    enter(&code, &rows, 0, &mut before, 100, &mut host);
    if known {
        let _ = Text::is_one_byte(&text(&before));
    }
    let old = list_of(ints(&[1]));
    let mut frame = vec![Value::Null, Value::Null, old.clone(), Value::Null];
    let mut host = Recording {
        letters: letters.to_vec(),
        quick_returns: vec![(1, Some((2, Value::str("given")))); 2],
        ..Recording::default()
    };
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    assert!(matches!(stop, Stop::At(_)), "{mode:?}: {stop:?}");
    // What `R2` had is let go of when another value comes there. Where nobody reads that one
    // it needn't.
    let stays = usize::from(matches!(frame[2], Value::List(_)));
    assert_eq!(holders(&old), 1 + stays, "{mode:?}");
    assert!(host.run_calls.is_empty() && host.again_calls.is_empty());
    (frame, host.quick_calls)
}

#[test]
fn a_character_of_one_byte_is_the_runtimes_own_text_of_it() {
    let row = row();
    let long = "0123456789".repeat(30);
    for mode in MODES {
        for text in ["a", "of a line\n", "\u{0}~\u{7f}", long.as_str()] {
            let len = text.len() as i16;
            for i in [0, len / 2, len - 1] {
                let said = format!("{mode:?} {text:?}[{i}]");
                let m = one_of(text, i, &[ret(2)]);
                let (frame, asked) = run(&m, mode, &row, true);
                assert!(asked.is_empty(), "{said}: {asked:?}");
                let Value::Str(found) = &frame[2] else {
                    panic!("{said}: {}", frame[2].repr());
                };
                let own = &row[usize::from(text.as_bytes()[i as usize])];
                assert!(Text::ptr_eq(found, own), "{said}: {}", frame[2].repr());
                // The row's, and the register's.
                assert_eq!(holders(&frame[2]), 2, "{said}");
            }
        }
    }
}

/// The runtime answers for a text that nobody has looked at, one with other characters, a
/// place that is none or is counted from the end, and as long as it has no such texts.
#[test]
fn any_other_character_is_the_runtimes_to_give() {
    let (row, none) = (row(), Vec::new());
    for mode in MODES {
        for (text, i, letters, known) in [
            ("text", 1, &row, false),
            ("text", 1, &none, true),
            ("text", -1, &row, true),
            ("text", -4, &row, true),
            ("text", 4, &row, true),
            ("text", 32_000, &row, true),
            ("", 0, &row, true),
            ("é", 0, &row, true),
            ("text, é", 1, &row, true),
        ] {
            let said = format!("{mode:?} {text:?}[{i}], known: {known}");
            let (frame, asked) = run(&one_of(text, i, &[ret(2)]), mode, letters, known);
            assert_eq!(asked, [2], "{said}");
            assert_eq!(frame[2].repr(), "\"given\"", "{said}");
        }
    }
}

/// `s[i] += v` is an error at the read, though the character is there: two instructions that
/// do nothing are behind it. One of them alone says nothing.
#[test]
fn what_adds_to_a_character_is_the_runtimes_to_refuse() {
    let (row, nop) = (row(), Instr::abc(Op::NOP, 0, 0, 0));
    for mode in MODES {
        let (_, asked) = run(&one_of("text", 1, &[nop, nop, ret(2)]), mode, &row, true);
        assert_eq!(asked, [2], "{mode:?}");
        let (_, asked) = run(&one_of("text", 1, &[nop, ret(2)]), mode, &row, true);
        assert!(asked.is_empty(), "{mode:?}");
    }
}

/// Nobody has to hold what the row holds. Whoever gets it has a holder of its own.
#[test]
fn a_character_is_held_by_every_place_that_has_it() {
    let row = row();
    for mode in MODES {
        let behind = [
            Instr::abc(Op::LISTOF, 3, 0, 0),
            Instr::asbx(Op::LOADINT, 1, 2),
            Instr::abc(Op::GETINDEX, 2, 0, 1),
            ret(3),
        ];
        let (frame, asked) = run(&one_of("text", 1, &behind), mode, &row, true);
        assert!(asked.is_empty(), "{mode:?}");
        assert_eq!(frame[3].repr(), "[\"e\", \"e\"]", "{mode:?}");
        // The row's, and the list's two. The register has another one by now.
        let held = |c: u8| Text::count(&row[usize::from(c)]);
        assert_eq!(held(b'e'), 3, "{mode:?}");
        drop(frame);
        assert_eq!([held(b'e'), held(b'x')], [1, 1], "{mode:?}");
    }
}

/// The runtime gives a new text for a character of more than a byte, and its register's place
/// is all that holds it: also where the one in front of it was such a one, and the code has
/// gone on aside. So a register that gets a copy holds it once the place has another value.
#[test]
fn a_new_text_goes_with_its_place() {
    let row = row();
    for mode in MODES {
        let behind = [
            Instr::asbx(Op::LOADINT, 1, 1),
            Instr::abc(Op::GETINDEX, 3, 0, 1),
            Instr::abc(Op::MOV, 1, 3, 0),
            Instr::asbx(Op::LOADINT, 3, 7),
            ret(1),
        ];
        let m = one_of("éñ", 0, &behind);
        let (code, rows) = load(&m, Rule::Every, mode);
        let given = ["é", "ñ"].map(Value::str);
        let give = |(r, text): (u32, &Value)| (1, Some((r, text.clone())));
        let mut frame = vec![Value::Null; 4];
        let mut host = Recording {
            letters: row.clone(),
            quick_returns: [2, 3].into_iter().zip(&given).map(give).collect(),
            ..Recording::default()
        };
        let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
        assert!(matches!(stop, Stop::At(_)), "{mode:?}: {stop:?}");
        assert!(host.quick_returns.is_empty(), "{mode:?}");
        assert_eq!(frame[1].repr(), given[1].repr(), "{mode:?}");
        // This test's, and the one register's.
        assert_eq!(holders(&given[1]), 2, "{mode:?}");
        drop(frame);
        assert_eq!(given.each_ref().map(holders), [1, 1], "{mode:?}");
    }
}

/// A character of two bytes is a new text, which its register's place alone has, and the code
/// goes on aside with it. A copy of it comes to a loop whose head is made of the usual way: there
/// the runtime has the text for good. So the way aside gives the copy a holder. What the first
/// register had goes in front of the call, and the called function takes the text out of the
/// list that has it too.
#[test]
fn a_copy_of_a_new_text_has_a_holder_in_a_loop() {
    // `r = [0]; r[0]; r = "é"[0]; t = r; while i < 1 { xs[0] = t; g(xs, s); i += 1 }; snuff t`,
    // and `g(xs, s) { xs[0] = null; snuff s + s }`, whose sum the runtime makes.
    let g = apart(
        2,
        vec![
            Instr::asbx(Op::LOADINT, 2, 0),
            Instr::abc(Op::LOADNULL, 3, 0, 0),
            Instr::abc(Op::SETINDEX, 0, 2, 3),
            Instr::abc(Op::ADD, 4, 1, 1),
        ],
        (5, 4),
    );
    let mut main = function(
        12,
        2,
        vec![
            steps(0, 1),
            Instr::abx(Op::LOADK, 2, 1),
            Instr::asbx(Op::LOADINT, 4, 0),
            Instr::asbx(Op::LOADINT, 5, 1),
            Instr::asbx(Op::LOADINT, 11, 0),
            Instr::abc(Op::LISTOF, 3, 0, 0),
            Instr::abc(Op::GETINDEX, 6, 3, 4),
            Instr::abc(Op::GETINDEX, 3, 2, 4),
            Instr::abc(Op::MOV, 7, 3, 0),
            Instr::abc(Op::LTJ, 4, 5, 1),
            Instr::asbx(Op::JMP, 0, 7),
            steps(1, 1),
            Instr::abc(Op::SETINDEX, 0, 11, 7),
            Instr::abc(Op::MOV, 9, 0, 0),
            Instr::abc(Op::MOV, 10, 1, 0),
            Instr::abc(Op::CALLF, 8, 2, 0),
            Instr::abc(Op::ADDK, 4, 4, 0),
            Instr::asbx(Op::LOOP, 0, -9),
            steps(0, 1),
            ret(7),
        ],
    );
    main.constants = vec![Constant::Int(1), Constant::Str("é".into())];
    main.lists = vec![vec![Operand::Reg(4)]];
    main.children = vec![g];
    main.callees = vec![1];
    let m = module(main);
    for mode in MODES {
        let bodies = Bodies::of(&m, mode, &[0, 2]);
        let given = Value::str("é");
        let mut regs = vec![Value::Null; REGISTERS];
        (regs[0], regs[1]) = (list_of(ints(&[1])), Value::str("a"));
        let mut host = Recording {
            called_at: 9,
            quick_returns: vec![
                (1, Some((3, given.clone()))),
                (1, Some((4, Value::str("aa")))),
            ],
            watched: Some(given.clone()),
            ..Recording::default()
        };
        let came = bodies.enter(0, &mut regs, PLENTY, &mut host);
        let calls = vec![0, 1];
        assert_eq!((came.stop, came.calls), (Stop::At(19), calls), "{mode:?}");
        assert_eq!(regs[7].repr(), given.repr(), "{mode:?}");
        // This test has it twice, and whoever holds it for the call.
        assert_eq!(host.held_at_quick.last(), Some(&3), "{mode:?}");
        host.watched = None;
        drop(regs);
        assert_eq!(holders(&given), 1, "{mode:?}");
    }
}

/// `R2 = R0[i]`, `R3` a text of the program or `R0[j]`, and `R3 = R2 op R3`, or the other way
/// round.
fn held_against(text: &str, i: i16, other: Result<&str, i16>, op: Op, turned: bool) -> Module {
    let (x, y) = if turned { (3, 2) } else { (2, 3) };
    let second = match other {
        Ok(_) => vec![Instr::abx(Op::LOADK, 3, 1)],
        Err(j) => vec![
            Instr::asbx(Op::LOADINT, 1, j),
            Instr::abc(Op::GETINDEX, 3, 0, 1),
        ],
    };
    let mut instrs = vec![
        Instr::abx(Op::LOADK, 0, 0),
        Instr::asbx(Op::LOADINT, 1, i),
        Instr::abc(Op::GETINDEX, 2, 0, 1),
    ];
    instrs.extend(second);
    instrs.extend([Instr::abc(op, 3, x, y), ret(3)]);
    let mut f = function(4, 4, instrs);
    let constants = [text, other.unwrap_or("")];
    f.constants = constants.map(|text| Constant::Str(text.into())).to_vec();
    module(f)
}

/// What such a function says, and how often the runtime was asked of the two texts. The
/// runtime gives both characters: it is the first to look at the text, or finds others than
/// bytes in it. One that is a byte is its own text for that one.
fn says(m: &Module, mode: Mode, row: &[Text], given: &[(u8, char)]) -> (bool, usize) {
    let (code, rows) = load(m, Rule::Every, mode);
    let text = |c: &char| match row.get(*c as usize) {
        Some(own) => Value::Str(Text::clone(own)),
        None => Value::str(c.to_string()),
    };
    let give = |(r, c): &(u8, char)| (1, Some((u32::from(*r), text(c))));
    let mut frame = vec![Value::Null; 4];
    let mut host = Recording {
        letters: row.to_vec(),
        quick_returns: given.iter().map(give).collect(),
        ..Recording::default()
    };
    COMPARED.set(0);
    let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
    assert!(matches!(stop, Stop::At(_)), "{mode:?}: {stop:?}");
    assert!(host.run_calls.is_empty() && host.again_calls.is_empty());
    assert!(
        host.quick_returns.is_empty(),
        "{mode:?}: each was asked for"
    );
    let is = match &frame[3] {
        Value::Bool(is) => is.get(),
        other => panic!("{mode:?}: {}", other.repr()),
    };
    // Each register that has one of the row's texts holds it, and nobody else does by now.
    let is_own = |text: &Text| row.iter().any(|own| Text::ptr_eq(own, text));
    let has_one = |v: &&Value| matches!(v, Value::Str(text) if is_own(text));
    let held = frame.iter().filter(has_one).count();
    drop(host);
    let count: usize = row.iter().map(|own| Text::count(own) - 1).sum();
    assert_eq!(count, held, "{mode:?}: holders of the row's texts");
    (is, COMPARED.get())
}

/// A character is held against one of the program's texts, or against another character, by
/// its byte: whether they are equal, and which comes first. The runtime is asked only of two
/// that both take more than a byte, and of the order with a text that may be longer.
#[test]
fn characters_are_held_against_each_other_by_their_bytes() {
    let row = row();
    let is_so = |op: Op, x: &str, y: &str| match op {
        Op::EQ => x == y,
        Op::LT => x < y,
        _ => x <= y,
    };
    let text = "azé日";
    let all: Vec<char> = text.chars().collect();
    for mode in MODES {
        for op in [Op::EQ, Op::LT, Op::LE] {
            for (i, c) in (0i16..).zip(&all) {
                let one = c.to_string();
                for other in ["a", "m", "z", "\u{7f}", "\u{0}", "", "ab", "é", "日"] {
                    for turned in [false, true] {
                        let m = held_against(text, i, Ok(other), op, turned);
                        let (is, asked) = says(&m, mode, &row, &[(2, *c)]);
                        let (x, y) = if turned {
                            (other, &*one)
                        } else {
                            (&*one, other)
                        };
                        let said = format!("{mode:?} {op:?}: {x:?} {y:?}");
                        assert_eq!(is, is_so(op, x, y), "{said}");
                        // One of the two is a single byte for certain, or both are longer.
                        let long = !c.is_ascii() && other.len() != 1;
                        let by_the_runtime = op != Op::EQ && long;
                        assert_eq!(asked, usize::from(by_the_runtime), "{said}");
                    }
                }
                for (j, d) in (0i16..).zip(&all) {
                    let m = held_against(text, i, Err(j), op, false);
                    let (is, asked) = says(&m, mode, &row, &[(2, *c), (3, *d)]);
                    let said = format!("{mode:?} {op:?}: {c:?} {d:?}");
                    assert_eq!(is, is_so(op, &one, &d.to_string()), "{said}");
                    let long = op != Op::EQ && !c.is_ascii() && !d.is_ascii();
                    assert_eq!(asked, usize::from(long), "{said}");
                }
            }
        }
    }
}

/// `n = 0; k = "x"; for i in i..4 { if a == k { n += 1 } }`: the loop knows the text that it
/// goes on with for the program's own. Whoever comes into the loop with another one there has
/// the bytecode go on.
#[test]
fn a_loop_knows_the_texts_of_the_program_that_it_goes_on_with() {
    let mut f = function(
        8,
        1,
        vec![
            Instr::asbx(Op::LOADINT, 1, 0),
            Instr::abx(Op::LOADK, 2, 0),
            Instr::asbx(Op::LOADINT, 3, 0),
            Instr::asbx(Op::LOADINT, 4, 4),
            Instr::asbx(Op::LOADINT, 5, 1),
            Instr::asbx(Op::FORPREP, 3, 4), // -> 10
            steps(1, 1),
            Instr::abc(Op::NEJ, 0, 2, 1), // -> 9
            Instr::abc(Op::ADDK, 1, 1, 1),
            Instr::asbx(Op::FORLOOP, 3, -4), // -> 6
            Instr::abc(Op::RET, 1, 0, 0),
        ],
    );
    f.constants = vec![
        Constant::Str("a text of the program".into()),
        Constant::Int(1),
    ];
    let m = module(f);
    for mode in MODES {
        let (code, rows) = load(&m, Rule::Every, mode);
        // SAFETY: the constants of what `load` gave last are there for as long as the test
        // runs, and the function has two.
        let ours = unsafe { (*constants_at(&rows, 0)).clone() };
        let own = Value::str("a text of the program");
        for (given, count) in [(own.clone(), "4"), (Value::str("x"), "0")] {
            let mut frame = vec![Value::Null; 8];
            frame[0] = given;
            let mut host = Recording::default();
            let (stop, _) = enter(&code, &rows, 0, &mut frame, 100, &mut host);
            assert_eq!(stop, Stop::At(10), "{mode:?}");
            assert_eq!(frame[1].repr(), count, "{mode:?}");
            // Into the loop's second turn, with the text that the bytecode loads, and with
            // another that says the same.
            for (there, goes) in [(ours.clone(), true), (own.clone(), false)] {
                let mut again = vec![Value::Null; 8];
                again[0] = own.clone();
                again[1] = Value::Int(1);
                again[2] = there;
                (again[3], again[4]) = (Value::Int(1), Value::Int(4));
                (again[5], again[6]) = (Value::Int(1), Value::Int(1));
                let (stop, ctx) = enter(&code, &rows, 6, &mut again, 100, &mut host);
                let guess = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
                let (at, n) = if goes { (10, "4") } else { (6, "1") };
                assert_eq!((stop, guess), (Stop::At(at), !goes), "{mode:?}");
                assert_eq!(again[1].repr(), n, "{mode:?}");
            }
        }
        assert_eq!(holders(&own), 1, "{mode:?}");
    }
}

/// `s = "bats"; n = 0; t = "t"; for i in 0..4 { if s[i] < t { n += 1 } }`, with other
/// instructions for `t = "t"` and what a turn ends with: the function, and the pc of its loop.
/// The texts are the constants 3, 0 and 2.
fn counts_below(front: &[Instr], end: &[Instr]) -> (Module, u32) {
    let mut instrs = vec![Instr::abx(Op::LOADK, 0, 3), Instr::asbx(Op::LOADINT, 1, 0)];
    instrs.extend(front);
    instrs.extend([(3, 0), (4, 4), (5, 1)].map(|(r, n)| Instr::asbx(Op::LOADINT, r, n)));
    let mut turn = vec![
        steps(1, 1),
        Instr::abc(Op::GETINDEX, 7, 0, 6),
        Instr::abc(Op::LTJ, 7, 2, 1),
        Instr::asbx(Op::JMP, 0, 1),
        Instr::abc(Op::ADDK, 1, 1, 1),
    ];
    // Enough for the loop to be worth its machine code.
    turn.extend([Instr::abc(Op::ADDK, 8, 6, 1); 6]);
    turn.extend(end);
    let turns = turn.len() as i16 + 1;
    instrs.push(Instr::asbx(Op::FORPREP, 3, turns));
    let head = instrs.len() as u32;
    instrs.extend(turn);
    instrs.extend([Instr::asbx(Op::FORLOOP, 3, -turns), ret(1)]);
    let mut f = function(9, 0, instrs);
    let [t, b, bats] = ["t", "b", "bats"].map(|text| Constant::Str(text.into()));
    f.constants = vec![t, Constant::Int(1), b, bats];
    (module(f), head)
}

/// Where only a loop is machine code, the bytecode runs what stands in front of it, and the
/// body finds that in the frame. It knows the text there for the program's own if every way to
/// the loop loads that one, and no turn writes another. Then it goes on with that one alone:
/// whoever comes in with another block there leaves, though it says the same.
#[test]
fn a_loop_that_the_vm_enters_knows_what_was_loaded_in_front_of_it() {
    let row = row();
    let text = |k| Instr::abx(Op::LOADK, 2, k);
    let two_roads = [
        Instr::asbx(Op::TEST, 0, 2),
        text(0),
        Instr::asbx(Op::JMP, 0, 1),
        text(2),
    ];
    for mode in MODES {
        // In front of the loop, at a turn's end, which constant the frame has, how many of
        // the characters are below, and whether the loop knows the text.
        for ((front, end, k, below, knows), is_own) in [
            (&[text(0)][..], &[][..], 0, 3, true),
            (&two_roads, &[], 0, 3, false),
            (&two_roads, &[], 2, 1, false),
            (&[text(0)], &[text(2)], 0, 2, false),
        ]
        .into_iter()
        .flat_map(|case| [(case, true), (case, false)])
        {
            let (m, head) = counts_below(front, end);
            let said = format!("{mode:?} {front:?} {end:?} {k} {is_own}");
            let (code, rows) = load(&m, Rule::Loops, mode);
            assert_eq!(rows[0].resumes, [head], "{said}: the loop alone");
            // SAFETY: the constants of what `load` gave last are there for as long as the test
            // runs, and the function has four.
            let constant = |k: usize| unsafe { (*constants_at(&rows, 0).add(k)).clone() };
            let bats = constant(3);
            assert!(matches!(&bats, Value::Str(text) if Text::is_one_byte(text)));
            let mut frame = vec![Value::Null; 9];
            let own = constant(k);
            let text = match (&own, is_own) {
                (Value::Str(text), false) => Value::str(text),
                _ => own,
            };
            (frame[0], frame[1], frame[2]) = (bats, Value::Int(0), text);
            (frame[3], frame[4], frame[5]) = (Value::Int(0), Value::Int(4), Value::Int(1));
            frame[6] = Value::Int(0);
            let mut host = Recording {
                letters: row.clone(),
                ..Recording::default()
            };
            COMPARED.set(0);
            let (stop, ctx) = enter(&code, &rows, head, &mut frame, 100, &mut host);
            let leaves = knows && !is_own;
            let (at, n) = match leaves {
                true => (head, 0),
                false => (m.main.instrs.len() as u32 - 1, below),
            };
            assert_eq!(stop, Stop::At(at), "{said}");
            let guess = ctx.flags & Context::LEFT_ON_A_GUESS != 0;
            assert_eq!(guess, leaves, "{said}");
            // No character is held against it but by its byte.
            let found = (frame[1].repr(), COMPARED.get());
            assert_eq!(found, (n.to_string(), 0), "{said}");
        }
    }
}
