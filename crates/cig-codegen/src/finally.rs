// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Where a `finally` goes on to when it's through.
//!
//! No instruction names it. A `try.leave` in a `try` or in its catch goes into the `finally`,
//! and the one at the end of that goes on behind whichever came into it: behind the `try`, or
//! with the jump of a `break`, a `continue` or a `snuff`. If an error led into it, that error
//! is raised again there.
//!
//! The lowering opens and closes tries like brackets, so going through the code with the
//! open ones in hand says for each `try.leave` whose it is.

use std::collections::{BTreeMap, BTreeSet};

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::RESERVED_U32;
use cigscript::cig_bytecode::opcode::Op;

use crate::flow::Flow;

/// The part of a `try` that an instruction is in.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Body,
    Catch,
    Finally,
}

/// The ways in and out of the `finally`s of a function.
#[derive(Clone, Default, PartialEq, Debug)]
pub(crate) struct Finallys {
    /// Where a `try.leave` goes on to that leads into a `finally` or stands at the end of
    /// one. Any other goes on to the next instruction.
    pub(crate) leaves: BTreeMap<u32, Vec<u32>>,
    /// The `finally`s that an error at an instruction may come to. The script may be asked to
    /// end there (`exit`), which no catch takes, so those of a `try` with a catch are among
    /// them.
    pub(crate) by_error: BTreeMap<u32, Vec<u32>>,
}

/// The ways of the `finally`s in `code`. `None` where a way comes to an instruction with other
/// tries open than another way does, which the lowering doesn't write.
pub(crate) fn finallys(code: &[Option<DecodedInstr>], flow: &Flow) -> Option<Finallys> {
    let mut all = Finallys::default();
    // The tries that are open at each instruction, the innermost last, by their handlers.
    let mut open: BTreeMap<u32, Vec<(u32, Part)>> = BTreeMap::new();
    // Behind the leaves that lead into each `finally`, and the ones at its end.
    let mut behind: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut ends: Vec<(u32, u32)> = Vec::new();
    let mut ways = vec![(0, Vec::new())];
    while let Some((pc, now)) = ways.pop() {
        match open.get(&pc) {
            Some(had) if *had == now => continue,
            Some(_) => return None,
            None => {}
        }
        open.insert(pc, now.clone());
        let d = code.get(pc as usize).copied().flatten()?;
        let next = d.pc + d.width;
        match d.op {
            Op::TRY_ENTER => {
                let h = d.b_u;
                let of = flow.handler_entries.get(h as usize)?;
                if now.iter().any(|(open, _)| *open == h) {
                    return None;
                }
                let mut into = |pc: u32, part: Part| {
                    let mut now = now.clone();
                    now.push((h, part));
                    ways.push((pc, now));
                };
                into(next, Part::Body);
                if of.handler_pc != of.finally_pc {
                    into(of.handler_pc, Part::Catch);
                }
                if of.finally_pc != RESERVED_U32 {
                    into(of.finally_pc, Part::Finally);
                }
            }
            Op::TRY_LEAVE => {
                let mut now = now;
                let (h, part) = now.pop()?;
                let last = flow.handler_entries.get(h as usize)?.finally_pc;
                match part {
                    // One that is left by a `break` of its own leads into nothing.
                    Part::Finally if d.a == 0 => ends.push((pc, h)),
                    Part::Finally => ways.push((next, now)),
                    _ => {
                        if d.a == 0 && last != RESERVED_U32 {
                            behind.entry(h).or_default().insert(next);
                            all.leaves.insert(pc, vec![last]);
                        }
                        ways.push((next, now));
                    }
                }
            }
            // Whoever returns has left them all.
            Op::RET | Op::TAILCALL if !now.is_empty() => return None,
            _ => {
                let to = flow.succs.get(&pc).into_iter().flatten();
                ways.extend(to.map(|to| (*to, now.clone())));
            }
        }
    }
    for (pc, h) in ends {
        let to = behind.get(&h).into_iter().flatten().copied();
        all.leaves.insert(pc, to.collect());
    }
    for (pc, now) in open {
        let of = |h: u32| flow.handler_entries.get(h as usize).map(|h| h.finally_pc);
        let around = now.iter().filter(|(_, part)| *part != Part::Finally);
        let to = around.filter_map(|(h, _)| of(*h).filter(|pc| *pc != RESERVED_U32));
        let to: Vec<u32> = to.collect();
        if !to.is_empty() {
            all.by_error.insert(pc, to);
        }
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cigscript::cig_bytecode::instr::{decode_table, Instr};
    use cigscript::cig_bytecode::module::Function;
    use cigscript::cig_bytecode::parse_module;

    fn lowered(body: &str) -> Function {
        let source = format!("pull f(x) {{\n{body}\n}}\nexhale f(1)\n");
        let program = cigscript::syntax::parse(&source).expect("parses");
        let bytes = cigscript::lower::module_bytes(&program, "t.cig").expect("lowers");
        let module = parse_module(&bytes).expect("reads");
        module.main.children[0].clone()
    }

    fn of(f: &Function) -> Option<Finallys> {
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        finallys(&code, &crate::flow::flow(f).expect("flows"))
    }

    /// For each `try.leave` of such a function: what stands where it goes on to.
    fn goes_on(body: &str) -> Vec<String> {
        let f = lowered(body);
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let all = of(&f).expect("the lowering's tries");
        let name = |pc: &u32| match code[*pc as usize].expect("an instruction") {
            d if d.op == Op::STEPS => format!("steps {pc}"),
            d => d.op.mnemonic().to_string(),
        };
        let leaves = code.iter().flatten().filter(|d| d.op == Op::TRY_LEAVE);
        let to = leaves.map(|d| match all.leaves.get(&d.pc) {
            None => "on".to_string(),
            Some(to) => to.iter().map(name).collect::<Vec<_>>().join(", "),
        });
        to.collect()
    }

    #[test]
    fn a_finally_goes_on_behind_whoever_came_into_it() {
        let one = goes_on("try { exhale x } finally { exhale 1 }\nsnuff x");
        assert_eq!(one.len(), 2, "{one:?}");
        assert!(one[0].starts_with("steps"), "into it: {one:?}");
        assert_eq!(one[1], "jmp", "behind the `try`: {one:?}");
        // Out of the loop, into its next turn, out of the function, and on behind the `try`
        // and behind its catch.
        let ways = "for i in 0..3 {\n  try {\n    if x == 1 { break }\n    if x == 2 { continue }\n    if x == 3 { snuff i }\n    exhale x\n  } ashtray e { exhale e } finally { exhale 1 }\n}\nsnuff x";
        let all = goes_on(ways);
        assert_eq!(all.len(), 6, "{all:?}");
        assert!(all[..5].iter().all(|to| *to == all[0]), "into it: {all:?}");
        assert_eq!(all[5], "jmp, jmp, ret, jmp, jmp", "{all:?}");
        // One in another, and a `snuff` in the inner one comes through both. No way leads to
        // the end of the outer one's body.
        let two = "try {\n  try { snuff x } finally { exhale 1 }\n} finally { exhale 2 }";
        let two = goes_on(two);
        assert_eq!(two.len(), 5, "{two:?}");
        assert!(two[..2].iter().all(|to| to.starts_with("steps")), "{two:?}");
        assert_eq!(two[2..], ["try.leave", "on", "ret"], "{two:?}");
        // One without a `finally`, and a `finally` that leaves by a way of its own.
        assert_eq!(
            goes_on("try { exhale x } ashtray e { exhale e }"),
            ["on", "on"]
        );
        let own = "for i in 0..3 { try { exhale x } finally { if x == 1 { break } } }";
        let own = goes_on(own);
        assert_eq!((own.len(), own[1].as_str()), (3, "on"), "{own:?}");
    }

    #[test]
    fn an_error_comes_to_every_finally_around_it() {
        let f = lowered(
            "try {\n  try { exhale x } ashtray e { exhale 2 }\n} finally { exhale 3 }\nsnuff x",
        );
        let all = of(&f).expect("the lowering's tries");
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let last = f.handlers[0].finally_pc;
        let said = code.iter().flatten().filter(|d| d.op == Op::EXHALE);
        let said: Vec<bool> = said.map(|d| all.by_error.contains_key(&d.pc)).collect();
        // From the inner `try` and from its catch, and not from the `finally` itself.
        assert_eq!(said, [true, true, false]);
        assert!(all.by_error.values().all(|to| *to == [last]));
        let within = "try { exhale 1 } ashtray e { exhale 2 } finally { exhale 3 }";
        let f = lowered(within);
        let to = of(&f).expect("the lowering's tries").by_error;
        assert!(
            to.keys().any(|pc| *pc > f.handlers[0].handler_pc),
            "its catch"
        );
        assert!(to.keys().all(|pc| *pc < f.handlers[0].finally_pc));
    }

    #[test]
    fn tries_that_are_no_brackets_are_not_understood() {
        let mut f = lowered("try { exhale x } finally { exhale 1 }");
        let at = f.instrs.iter().position(|i| i.op() == Some(Op::TRY_LEAVE));
        f.instrs[at.expect("a `try.leave`")] = Instr::abc(Op::NOP, 0, 0, 0);
        assert_eq!(of(&f), None);
    }
}
