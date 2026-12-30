// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which loops machine code begins by itself.
//!
//! `for x in xs` sees each item as it was when the loop began, so `iterprep` takes a copy of
//! the list. Where nothing in the loop writes to a list, the list is its own copy, and the
//! loop can hold the list itself (CigScript's decision 0039). Then there is nothing to make:
//! a `mov` of the list and a zero for the index.
//!
//! The bytecode may go on in the middle of such a loop, and the VM may have begun it. That's
//! right because the rule is about the bytecode: whoever runs the rest of it, no instruction
//! writes to a list, nor runs a function of the script's that might. So nothing is left to do
//! where machine code ends. The VM has the same rule, and looks into the functions that are
//! called by name too. A loop with a call that isn't written in its place is the VM's to
//! begin.

use std::collections::BTreeSet;
use std::ops::Range;

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::RESERVED_U32;
use cigscript::cig_bytecode::opcode::Op;

use crate::flow::{target_of, HandlerFlow};

/// The `iterprep`s in `code` whose loops write to no list.
pub(crate) fn by_themselves(
    code: &[Option<DecodedInstr>],
    handlers: &[HandlerFlow],
) -> BTreeSet<u32> {
    let begins = code.iter().flatten().filter(|d| d.op == Op::ITERPREP);
    let own = begins.filter(|d| {
        turns(code, d).is_some_and(|turns| {
            let mut all = code[turns.clone()].iter().flatten();
            all.all(writes_no_list) && is_entered_at_its_beginning(code, handlers, d, &turns)
        })
    });
    own.map(|d| d.pc).collect()
}

/// The instructions of the loop that the `iterprep` `d` begins: from behind it up to where its
/// `iternext` goes when there are no more items.
fn turns(code: &[Option<DecodedInstr>], d: &DecodedInstr) -> Option<Range<usize>> {
    let from = (d.pc + d.width) as usize;
    let mut behind = code.get(from..)?.iter().flatten();
    let next = behind.find(|next| !matches!(next.op, Op::STEPS | Op::NOP))?;
    let end = target_of(next).filter(|end| *end > next.pc)? as usize;
    (next.op == Op::ITERNEXT && next.a == d.a && end <= code.len()).then_some(from..end)
}

/// Whether nobody comes into the instructions `turns` but from the `iterprep` `d`. Whoever
/// comes from elsewhere may have written to the list there. The lowering writes no such loop.
fn is_entered_at_its_beginning(
    code: &[Option<DecodedInstr>],
    handlers: &[HandlerFlow],
    d: &DecodedInstr,
    turns: &Range<usize>,
) -> bool {
    let is_in = |pc: u32| pc != RESERVED_U32 && turns.contains(&(pc as usize));
    let others = code[..d.pc as usize].iter().chain(&code[turns.end..]);
    !others.flatten().any(|d| target_of(d).is_some_and(is_in))
        && handlers.iter().all(|h| {
            // An error goes to these from anywhere in its `try`.
            !(is_in(h.handler_pc) || is_in(h.finally_pc))
                || turns.start <= h.pc_start as usize && h.pc_end as usize <= turns.end
        })
}

/// Whether the instruction `d` writes to no list and calls none of the script's functions.
///
/// What may do either counts as doing it: `setindex`, whatever it finds in its register, a
/// method, which may be a function that a map has under that name, a call, a burn.
fn writes_no_list(d: &DecodedInstr) -> bool {
    match d.op {
        Op::NOP | Op::MOV | Op::LOADK | Op::LOADNULL | Op::LOADBOOL | Op::LOADINT => true,
        Op::LOADG | Op::GETUP | Op::SETUP | Op::CELLNEW | Op::CELLGET | Op::CELLSET => true,
        Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD | Op::POW | Op::NEG => true,
        Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK | Op::POWK => true,
        Op::EQ | Op::LT | Op::LE | Op::NOT | Op::EQK | Op::LTK | Op::LEK => true,
        Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ => true,
        Op::JMP | Op::LOOP | Op::TEST | Op::TESTN | Op::TESTSET | Op::STEPS => true,
        Op::FORPREP | Op::FORLOOP | Op::ITERPREP | Op::ITERNEXT => true,
        Op::NEWLIST | Op::NEWMAP | Op::LISTOF | Op::MAPOF | Op::INSERTMAP => true,
        Op::GETFIELD | Op::SETFIELD | Op::GETINDEX => true,
        Op::INTERP | Op::INTERP_L | Op::EXHALE | Op::CLOSURE | Op::RET => true,
        Op::TRY_ENTER | Op::TRY_LEAVE | Op::THROW => true,
        Op::CALLB | Op::CALLB_L => {
            let builtin = cigscript::stdlib::builtin_catalogue().get(d.b_u as usize);
            builtin.is_some_and(|b| !b.calls_back)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cigscript::cig_bytecode::instr::Instr;
    use cigscript::cig_bytecode::module::{Function, HandlerEntry, Module};

    fn module(source: &str) -> Module {
        let program = cigscript::syntax::parse(source).expect("parses");
        let bytes = cigscript::lower::module_bytes(&program, "").expect("lowers");
        cigscript::cig_bytecode::parse_module(&bytes).expect("reads")
    }

    fn begins(f: &Function) -> Vec<u32> {
        let begins = crate::flow::flow(f).expect("flows").begins;
        begins.into_iter().collect()
    }

    /// How many of the loops of a function begin by themselves: `f(xs, o)`, whose loop over
    /// `xs` has this in it.
    fn begun(turn: &str) -> usize {
        let source = format!("pull f(xs, o) {{\n  roll s = 0\n  for x in xs {{\n    {turn}\n  }}\n  snuff s\n}}\nexhale f([1], {{}})\n");
        begins(&module(&source).main.children[0]).len()
    }

    #[test]
    fn a_loop_is_begun_here_if_nothing_in_it_writes_to_a_list() {
        for turn in [
            "s += x",
            "s = s * 2 - x / 3; if x > 1 and s < 5 { s = -x } else { break }",
            "s = o.a; o.b = x; o.c = [x, {d: x}]; s = o[x]; s = xs[0]",
            "s = \"${x} and ${s}\"; exhale s; s = len(s) + len(str(x))",
            "try { cough x } ashtray e { s = e.message } finally { s = x }",
            "try { if x > 1 { continue } } finally { s = [x] + [s] }",
            "s = pack(a) => xs.push(a)",
            "if x > 1 { snuff x }",
        ] {
            assert_eq!(begun(turn), 1, "{turn}");
        }
        assert_eq!(begun("for y in xs { for z in y { s += z } }"), 3);
    }

    #[test]
    fn whatever_may_write_to_a_list_counts_as_doing_it() {
        for turn in [
            "xs[0] = x",
            // It may be a map, and nobody says so.
            "o[x] = x",
            "xs.push(x)",
            "s = xs.len()",
            "s = f(xs, o)",
            "s = o.g(x)",
            "s = o(x)",
            "[x].each(o)",
            "s = xs.map(o)",
            "s = light([o])",
        ] {
            assert_eq!(begun(turn), 0, "{turn}");
        }
        // The inner loop writes to one, so both have it in them; or only the outer one.
        assert_eq!(begun("for y in xs { xs.push(y) }"), 0);
        assert_eq!(begun("for y in xs { s += y }\n    xs.push(s)"), 1);
    }

    /// Whoever comes into a loop from elsewhere may have written to its list there.
    #[test]
    fn a_loop_that_somebody_comes_into_is_the_runtimes_to_begin() {
        let mut f = module("exhale 1\n").main;
        f.reg_count = 8;
        let with = |jump: Instr, handlers: Vec<HandlerEntry>| Function {
            instrs: vec![
                jump,
                Instr::abc(Op::ITERPREP, 1, 0, 0),
                Instr::asbx(Op::ITERNEXT, 1, 3), // pc 2 -> 6
                Instr::abc(Op::STEPS, 1, 1, 0),
                Instr::abc(Op::ADD, 5, 5, 4),
                Instr::asbx(Op::LOOP, 0, -4), // pc 5 -> 2
                Instr::abc(Op::RET, 5, 0, 0),
            ],
            handlers,
            ..f.clone()
        };
        let nothing = Instr::abc(Op::NOP, 0, 0, 0);
        assert_eq!(begins(&with(nothing, vec![])), [1]);
        for to in 1..=6 {
            let jump = Instr::asbx(Op::TEST, 6, to - 1);
            let own: &[u32] = if (2..=5).contains(&to) { &[] } else { &[1] };
            assert_eq!(begins(&with(jump, vec![])), own, "to {to}");
        }
        // An error leads to its handler from anywhere in the `try`.
        let caught = |from, to| HandlerEntry {
            pc_start: from,
            pc_end: to,
            handler_pc: 5,
            catch_reg: 6,
            finally_pc: RESERVED_U32,
        };
        assert_eq!(begins(&with(nothing, vec![caught(3, 5)])), [1]);
        assert!(begins(&with(nothing, vec![caught(0, 5)])).is_empty());
    }
}
