// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! In a function that is quiet (`cigscript::cig_bytecode::quiet`) the VM keeps no record
//! of the tries it is in, so a `try.enter` and a `try.leave` are no instructions: machine
//! code asks nobody for them. What is raised in one leaves the body with the pc it was
//! raised at, and by that the VM finds the handler.

use super::*;
use cigscript::cig_bytecode::module::{HandlerEntry, RESERVED_U32};

const MODES: [Mode; 6] = [
    Mode::Frame,
    Mode::Checked,
    Mode::Promoted,
    Mode::Audited,
    Mode::Walked,
    Mode::WalkedAudited,
];

/// `fn(a, b) { try { c = b + b + a } ashtray { c = b }; snuff c }`. With a `finally`, which
/// is the catch here, the VM waits for both ends of the `try`.
fn a_try(finally: bool) -> Module {
    let mut f = function(
        4,
        2,
        vec![
            Instr::abx(Op::TRY_ENTER, 0, 0), // pc 0
            Instr::abc(Op::ADD, 2, 1, 1),
            Instr::abc(Op::ADD, 2, 2, 0),
            Instr::abx(Op::TRY_LEAVE, 0, 0), // pc 3
            Instr::asbx(Op::JMP, 0, 2),
            Instr::abc(Op::MOV, 2, 1, 0), // pc 5: the catch
            Instr::abx(Op::TRY_LEAVE, 0, 0),
            Instr::abc(Op::RET, 2, 0, 0), // pc 7
        ],
    );
    f.handlers = vec![HandlerEntry {
        pc_start: 1,
        pc_end: 4,
        handler_pc: 5,
        catch_reg: 3,
        finally_pc: if finally { 5 } else { RESERVED_U32 },
    }];
    module(f)
}

/// What `c` is when the body of `m`, entered at `pc` with `a`, came back, how it came
/// back, and what it asked the runtime to run.
fn run(m: &Module, mode: Mode, pc: u32, a: Value, host: &mut Recording) -> (String, Stop) {
    let (code, rows) = load(m, Rule::Every, mode);
    let mut frame = vec![a, Value::Int(4), Value::Null, Value::Null];
    let (stop, _) = enter(&code, &rows, pc, &mut frame, 100, host);
    (frame[2].repr(), stop)
}

#[test]
fn a_try_that_the_vm_keeps_no_record_of_is_no_instruction() {
    for mode in MODES {
        let mut host = Recording::default();
        let (c, stop) = run(&a_try(false), mode, 0, Value::Int(1), &mut host);
        assert_eq!((c.as_str(), stop), ("9", Stop::At(7)), "{mode:?}");
        assert!(host.run_calls.is_empty(), "{mode:?}: {:?}", host.run_calls);
        let others = [host.quick_calls, host.again_calls];
        assert!(others.concat().is_empty(), "{mode:?}");
    }
}

#[test]
fn an_error_in_one_leaves_the_body_where_it_was_raised() {
    for mode in MODES {
        // `8 + null`: the interpreter raises it.
        let mut host = Recording {
            again_returns: vec![Stop::Raised(2)],
            ..Recording::default()
        };
        let (_, stop) = run(&a_try(false), mode, 0, Value::Null, &mut host);
        // At its own pc. The older way asks for the sum there, by the short way first. The
        // walk sees that no number has come, and leaves the instruction to the interpreter.
        let (at, asked) = match mode {
            Mode::Walked | Mode::WalkedAudited => (Stop::At(2), vec![]),
            _ => (Stop::Raised(2), vec![2]),
        };
        assert_eq!(stop, at, "{mode:?}");
        assert_eq!(host.quick_calls, asked, "{mode:?}");
        assert_eq!(host.again_calls, asked, "{mode:?}");
        assert!(host.run_calls.is_empty(), "{mode:?}: {:?}", host.run_calls);
        // The body is entered again in the catch, and goes on behind it.
        let mut host = Recording::default();
        let (c, stop) = run(&a_try(false), mode, 5, Value::Int(1), &mut host);
        assert_eq!((c.as_str(), stop), ("4", Stop::At(7)), "{mode:?}");
        assert!(host.run_calls.is_empty(), "{mode:?}: {:?}", host.run_calls);
    }
}

#[test]
fn a_try_with_a_finally_is_the_interpreters_to_open_and_to_close() {
    for mode in MODES {
        // The end of the body leads into the `finally`, and the end of that to where
        // the body went on.
        let mut host = Recording {
            run_returns: vec![Stop::At(1), Stop::At(5), Stop::At(4)],
            ..Recording::default()
        };
        run(&a_try(true), mode, 0, Value::Int(1), &mut host);
        assert_eq!(host.run_calls, [(0, 1), (3, 4), (6, 7)], "{mode:?}");
    }
}

/// Whether the top level of a script has machine code as anybody's build plans it, where
/// each turn of its loop calls the function `f` in a `try`.
fn has_a_body(f: &str) -> bool {
    let turn = "try {\n    t += i * 3 + i % 7\n    t += f(i)\n  } ashtray e {\n    t += 1\n  }";
    let src = format!("{f}\nroll t = 0\nfor i in 0..100 {{\n  {turn}\n}}\nexhale t\n");
    let program = cigscript::syntax::parse(&src).expect("parses");
    let bytes = cigscript::lower::module_bytes(&program, "").expect("lowers");
    let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
    let out = bodies(&module, Rule::Loops, Arch::X86_64).expect("bodies");
    out.bodies.iter().any(|b| b.func == 0)
}

#[test]
fn a_loop_whose_turns_all_call_what_only_raises_is_left_to_the_interpreter() {
    assert!(has_a_body("pull f(x) { snuff x + 1 }"));
    // It may raise, and mostly doesn't. The plan can't tell from the code how often.
    let some = "pull f(x) {\n  if x > 3 {\n    cough \"no ${x}\"\n  }\n  snuff x\n}";
    assert!(has_a_body(some));
    let all = "pull f(x) {\n  if x > 3 {\n    cough \"no ${x}\"\n  }\n  cough {of: x}\n}";
    assert!(!has_a_body(all));
}
