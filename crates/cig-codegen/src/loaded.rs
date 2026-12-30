// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What stands in front of a loop: the constants that registers hold wherever it begins.
//!
//! A body that the VM enters at a loop finds the function's registers in the frame, and has
//! seen nobody load them. So it is with a loop of a function that runs once, and with every
//! script's own: the `comma` that stands in front of it is a text like any other there. The
//! bytecode says which one it is, if every way to the loop loads that one and no turn writes
//! another.
//!
//! It is known and no guess, so nobody asks for it when the code runs.

use std::collections::BTreeMap;

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::opcode::Op;

use crate::flow::Flow;
use crate::plan;
use crate::types;

/// What an instruction loads into a register that is the same whenever it runs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Loaded {
    Null,
    Bool(bool),
    Int(i64),
    /// The function's constant of this number.
    Constant(u32),
}

/// What is known of some registers.
pub(crate) type Known = BTreeMap<u32, Loaded>;

/// What registers hold where each loop of a function begins, by the loops' heads.
///
/// Going through the code once is enough: a way back leads to a loop's first instruction,
/// where whatever a turn writes is not known.
pub(crate) fn loaded(code: &[Option<DecodedInstr>], flow: &Flow) -> BTreeMap<u32, Known> {
    let spans = plan::loop_spans(code);
    let turn = |head: u32| {
        let own = spans.iter().filter(move |(start, _)| *start == head);
        let end = own.map(|(_, end)| *end).max().unwrap_or(head);
        let own = code.get(head as usize..end as usize);
        own.unwrap_or_default().iter().flatten()
    };
    let mut heads = BTreeMap::new();
    // What each way brings to where it leads. An error may bring anything to its handler.
    let mut ahead = BTreeMap::from([(0, Known::new())]);
    for h in &flow.handler_entries {
        ahead.extend([h.handler_pc, h.finally_pc].map(|pc| (pc, Known::new())));
    }
    for d in code.iter().flatten() {
        let Some(mut has) = ahead.remove(&d.pc) else {
            continue;
        };
        if flow.loop_heads.contains(&d.pc) {
            turn(d.pc).for_each(|own| forget(&mut has, own));
            heads.insert(d.pc, has.clone());
        }
        let loads = match d.op {
            Op::LOADNULL => Some(Loaded::Null),
            Op::LOADBOOL => Some(Loaded::Bool(d.b_u != 0)),
            Op::LOADINT => Some(Loaded::Int(i64::from(d.b_s))),
            Op::LOADK => Some(Loaded::Constant(d.b_u)),
            Op::MOV => has.get(&d.b_u).copied(),
            _ => None,
        };
        forget(&mut has, d);
        // A variable that a function inside shares is written where nobody sees it here.
        if let Some(what) = loads.filter(|_| !flow.cells.contains(&d.a)) {
            has.insert(d.a, what);
        }
        for to in flow.succs.get(&d.pc).into_iter().flatten() {
            match ahead.get_mut(to) {
                _ if *to <= d.pc => {}
                Some(there) => there.retain(|r, what| has.get(r) == Some(what)),
                None => {
                    ahead.insert(*to, has.clone());
                }
            }
        }
    }
    heads
}

/// `d` has run: what it writes on any of its ways is something else, and what lies above a
/// call may be.
fn forget(has: &mut Known, d: &DecodedInstr) {
    let its = types::writes(d);
    has.retain(|r, _| its.above.is_none_or(|above| *r < above));
    for (r, _) in its.regs {
        has.remove(&r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cigscript::cig_bytecode::instr::{decode_table, Instr};
    use cigscript::cig_bytecode::module::Constant;
    use cigscript::cig_bytecode::parse_module;

    /// For each loop of the script's own code: the values its first variables hold where it
    /// begins, by their names. A `?` is one that isn't known.
    fn known(source: &str, names: &[&str]) -> Vec<String> {
        let program = cigscript::syntax::parse(source).expect("parses");
        let bytes = cigscript::lower::module_bytes(&program, "t.cig").expect("lowers");
        let module = parse_module(&bytes).expect("reads");
        let f = &module.main;
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let all = loaded(&code, &crate::flow::flow(f).expect("flows"));
        let said = |has: &Known, r: u32| match has.get(&r) {
            None => "?".to_string(),
            Some(Loaded::Null) => "null".to_string(),
            Some(Loaded::Bool(is)) => is.to_string(),
            Some(Loaded::Int(n)) => n.to_string(),
            Some(Loaded::Constant(k)) => match &f.constants[*k as usize] {
                Constant::Str(text) => format!("\"{text}\""),
                Constant::Float(n) => n.to_string(),
                other => format!("{other:?}"),
            },
        };
        let of = |has: &Known| {
            let each = (0u32..).zip(names);
            let each = each.map(|(r, name)| format!("{name} {}", said(has, r)));
            each.collect::<Vec<_>>().join(", ")
        };
        all.values().map(of).collect()
    }

    #[test]
    fn what_every_way_loads_is_known_where_a_loop_begins() {
        let source = "stick a = 1\nstick b = \"text\"\nstick c = null\nstick d = true\nstick e = -0.5\nstick f = args\nwhile f { exhale a, b, c, d, e }\n";
        let names = ["a", "b", "c", "d", "e", "f"];
        let all = known(source, &names);
        assert_eq!(all, ["a 1, b \"text\", c null, d true, e -0.5, f ?"]);
        // By two ways: the same on both of them, another, and none on one.
        let source = "roll a = 1\nroll b = 2\nroll c = 3\nif args { a = 5; b = 7; c = args } else { a = 5; b = 8 }\nwhile args { exhale a, b, c }\n";
        assert_eq!(known(source, &["a", "b", "c"]), ["a 5, b ?, c ?"]);
        // Of another variable.
        let source = "stick a = 4\nroll b = a\nwhile args { exhale b }\n";
        assert_eq!(known(source, &["a", "b"]), ["a 4, b 4"]);
    }

    #[test]
    fn what_a_turn_writes_is_not_known() {
        let source = "roll a = 1\nroll b = 2\nstick c = 3\nwhile args {\n  exhale a\n  while args { exhale a, b, c; b = 5 }\n  a = 7\n}\nwhile args { exhale a, b, c }\n";
        // The inner loop begins again in each turn of the outer one, which writes `a` behind
        // it. Behind both nobody knows how often they turned.
        let names = ["a", "b", "c"];
        assert_eq!(known(source, &names), ["a ?, b ?, c 3"; 3]);
        // In front of the one that writes it, it is known.
        let source = "roll a = 1\nwhile args { exhale a }\nwhile args { a = 2 }\n";
        assert_eq!(known(source, &["a"]), ["a 1", "a ?"]);
        // The first loop has its range in the first two registers, and counts in the third.
        // `a` gets the first one behind it, and the second loop's range stands beside that.
        let source = "for i in 0..3 { exhale i }\nstick a = 6\nfor i in 1..4 { exhale a }\n";
        let known = known(source, &["a", "b", "c"]);
        assert_eq!(known, ["a 0, b 3, c ?", "a 6, b 1, c 4"]);
    }

    #[test]
    fn an_error_brings_anything_to_its_catch() {
        let source = "roll a = 1\nroll b = 2\ntry {\n  a = 5\n  exhale args.nothing.there\n} ashtray e {\n  while args { exhale a, b }\n  a = 5\n}\nwhile args { exhale a, b }\n";
        assert_eq!(known(source, &["a", "b"]), ["a ?, b ?", "a 5, b ?"]);
    }

    #[test]
    fn a_variable_that_a_function_shares_is_not_known() {
        let source = "roll a = 1\nstick b = 2\nstick f = pack() { a = 9 }\nf()\nwhile args { exhale a, b }\n";
        let all = known(source, &["a", "b"]);
        assert!(all[0].starts_with("a ?"), "{all:?}");
    }

    /// A call leaves its callee's registers behind, above its window. An `or` writes its
    /// register if it jumps, and what is loaded on the other way may be what was there. No
    /// script gets these from the lowering.
    #[test]
    fn what_may_be_written_is_not_known() {
        let source = "pull f() { snuff 1 }\nexhale f()\n";
        let program = cigscript::syntax::parse(source).expect("parses");
        let bytes = cigscript::lower::module_bytes(&program, "t.cig").expect("lowers");
        let mut f = parse_module(&bytes).expect("reads").main;
        f.reg_count = 8;
        f.instrs = vec![
            Instr::asbx(Op::LOADINT, 1, 10),
            Instr::asbx(Op::LOADINT, 2, 20),
            Instr::asbx(Op::LOADINT, 6, 60),
            Instr::abc(Op::TESTSET, 2, 0, 1),
            Instr::asbx(Op::LOADINT, 2, 20),
            Instr::abc(Op::CALLF, 3, 0, 0),
            Instr::abc(Op::STEPS, 0, 1, 0),
            Instr::asbx(Op::JMP, 0, -2),
        ];
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let all = loaded(&code, &crate::flow::flow(&f).expect("flows"));
        let known = Known::from([(1, Loaded::Int(10))]);
        assert_eq!(all, BTreeMap::from([(6, known)]));
    }
}
