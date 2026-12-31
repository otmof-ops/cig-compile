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
//!
//! Most `finally`s are written out: each way out of the `try` closes it (`try.leave 1`) and has
//! a copy of its own behind that. Then only an error comes into the `finally`, and nobody goes
//! on behind it.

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
    /// Where each of them begins. The others say by its place here which one they mean.
    pub(crate) all: Vec<u32>,
    /// A `try.leave` that leads into a `finally`: into which, and where that goes on for it.
    /// Any other goes on to the next instruction, or stands at the end of one.
    pub(crate) into: BTreeMap<u32, (usize, u32)>,
    /// A `try.leave` at the end of a `finally`: of which, and where it goes on for all who
    /// came into it by a `try.leave`.
    pub(crate) ends: BTreeMap<u32, (usize, Vec<u32>)>,
    /// The `finally`s that an error at an instruction may come to. The script may be asked to
    /// end there (`exit`), which no catch takes, so those of a `try` with a catch are among
    /// them.
    pub(crate) by_error: BTreeMap<u32, Vec<usize>>,
}

/// The ways of the `finally`s in `code`. `None` where a way comes to an instruction with other
/// tries open than another way does, which the lowering doesn't write.
pub(crate) fn finallys(code: &[Option<DecodedInstr>], flow: &Flow) -> Option<Finallys> {
    let mut all = Finallys::default();
    // Which one each handler has.
    let mut which: Vec<Option<usize>> = Vec::new();
    for h in &flow.handler_entries {
        let has = h.finally_pc != RESERVED_U32;
        which.push(has.then_some(all.all.len()));
        all.all.extend(has.then_some(h.finally_pc));
    }
    let which = |h: u32| which.get(h as usize).copied().flatten();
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
                match part {
                    // One that is left by a `break` of its own leads into nothing.
                    Part::Finally if d.a == 0 => ends.push((pc, h)),
                    Part::Finally => ways.push((next, now)),
                    _ => {
                        if let Some(which) = which(h).filter(|_| d.a == 0) {
                            behind.entry(h).or_default().insert(next);
                            all.into.insert(pc, (which, next));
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
        all.ends.insert(pc, (which(h)?, to.collect()));
    }
    for (pc, now) in open {
        let around = now.iter().filter(|(_, part)| *part != Part::Finally);
        let to: Vec<usize> = around.filter_map(|(h, _)| which(*h)).collect();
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

    /// `f(x)` with this body. `LAST` stands for a statement with a function in it: a `finally`
    /// that has one isn't written out.
    fn lowered(body: &str) -> Function {
        let body = body.replace("LAST", "exhale [1].map(pack(y) => y)");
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
        let to = leaves.map(|d| match (all.into.get(&d.pc), all.ends.get(&d.pc)) {
            (Some((which, behind)), _) => {
                assert_eq!(*behind, d.pc + d.width);
                name(&all.all[*which])
            }
            (None, Some((_, to))) => to.iter().map(name).collect::<Vec<_>>().join(", "),
            (None, None) => "on".to_string(),
        });
        to.collect()
    }

    #[test]
    fn a_finally_goes_on_behind_whoever_came_into_it() {
        let one = goes_on("try { exhale x } finally { LAST }\nsnuff x");
        assert_eq!(one.len(), 2, "{one:?}");
        assert!(one[0].starts_with("steps"), "into it: {one:?}");
        assert_eq!(one[1], "jmp", "behind the `try`: {one:?}");
        // Out of the loop, into its next turn, out of the function, and on behind the `try`
        // and behind its catch.
        let ways = "for i in 0..3 {\n  try {\n    if x == 1 { break }\n    if x == 2 { continue }\n    if x == 3 { snuff i }\n    exhale x\n  } ashtray e { exhale e } finally { LAST }\n}\nsnuff x";
        let all = goes_on(ways);
        assert_eq!(all.len(), 6, "{all:?}");
        assert!(all[..5].iter().all(|to| *to == all[0]), "into it: {all:?}");
        assert_eq!(all[5], "jmp, jmp, ret, jmp, jmp", "{all:?}");
        // One in another, and a `snuff` in the inner one comes through both. No way leads to
        // the end of the outer one's body.
        let two = "try {\n  try { snuff x } finally { LAST }\n} finally { LAST }";
        let two = goes_on(two);
        assert_eq!(two.len(), 5, "{two:?}");
        assert!(two[..2].iter().all(|to| to.starts_with("steps")), "{two:?}");
        assert_eq!(two[2..], ["try.leave", "on", "ret"], "{two:?}");
        // One without a `finally`, and a `finally` that leaves by a way of its own.
        assert_eq!(
            goes_on("try { exhale x } ashtray e { exhale e }"),
            ["on", "on"]
        );
        let own = "for i in 0..3 { try { exhale x } finally { if x == 1 { break }; LAST } }";
        let own = goes_on(own);
        assert_eq!((own.len(), own[1].as_str()), (3, "on"), "{own:?}");
    }

    #[test]
    fn nobody_goes_on_behind_a_finally_that_is_written_out() {
        // The body's end closes the `try`, and so does its `snuff`. The third one is at the end
        // of the errors' own.
        let one = goes_on("try { if x == 1 { snuff x } } finally { exhale 1 }\nsnuff 2");
        assert_eq!(one, ["on", "on", ""]);
        // One that is, in one that isn't: each way out of the inner one is behind it when it
        // comes into the outer one's.
        let two = "try {\n  try { snuff x } finally { exhale 1 }\n} finally { LAST }";
        let two = goes_on(two);
        assert_eq!([&two[0], &two[2]], ["on", ""], "{two:?}");
        assert!(two[1].starts_with("steps") && two[4] == "ret", "{two:?}");
    }

    /// A function keeps records for one `finally` that isn't written out. Behind another one
    /// that is, still nobody goes on: its end raises the error again. The flow had a way from
    /// there to whatever stands behind it, and what that reads nobody had there.
    #[test]
    fn nobody_goes_on_behind_one_for_errors_beside_one_for_all() {
        let one = "try { exhale 1 } finally { exhale 2 }";
        let all = "try { exhale 3 } finally { exhale x; LAST }";
        for (body, for_errors) in [
            (format!("{one}\n{all}"), 1),
            (format!("{all}\n{one}\n{one}"), 2),
            (format!("try {{ {one} }} finally {{ exhale x; LAST }}"), 1),
            (all.to_string(), 0),
        ] {
            let f = lowered(&body);
            let flow = crate::flow::flow(&f).expect("flows");
            assert!(flow.goes_on_unseen(), "{body}");
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            let ends = of(&f).expect("the lowering's tries").ends;
            let mut raises = 0;
            for (pc, (_, behind)) in &ends {
                let d = code[*pc as usize].expect("an instruction");
                assert_eq!(flow.only_raises(&d), behind.is_empty(), "{body}: {pc}");
                assert_eq!(flow.succs[pc].is_empty(), behind.is_empty(), "{body}: {pc}");
                raises += usize::from(behind.is_empty());
            }
            assert_eq!((raises, ends.len()), (for_errors, for_errors + 1), "{body}");
        }
    }

    /// The flow knows of each way into a `finally`: from the end of the `try` and from the end of
    /// its catch, and from whatever leaves either of them. One that is written out has none.
    #[test]
    fn a_catch_leads_into_the_finally_as_its_try_does() {
        let one = "try { exhale x } ashtray e { exhale e } finally { LAST }";
        let out = "try { if x == 1 { snuff x } } ashtray e { if x == 2 { snuff e }; exhale e } finally { LAST }";
        let within = "try { exhale x } ashtray e { try { exhale e } ashtray e { exhale 1 } finally { LAST } } finally { LAST }";
        for (body, ways) in [
            (one.to_string(), 2),
            (format!("{out}\nsnuff 3"), 4),
            (within.to_string(), 4),
            (format!("{one}\n{}", one.replace("LAST", "exhale 2")), 2),
        ] {
            let f = lowered(&body);
            let flow = crate::flow::flow(&f).expect("flows");
            let all = of(&f).expect("the lowering's tries");
            for (pc, (which, behind)) in &all.into {
                assert_eq!(flow.succs[pc], [*behind, all.all[*which]], "{body}: {pc}");
            }
            assert_eq!(all.into.len(), ways, "{body}");
            let leads = |(pc, to): (&u32, &Vec<u32>)| {
                to.iter().any(|to| flow.begins_a_finally(*to)) && !all.into.contains_key(pc)
            };
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            let is_leave = |pc: u32| code[pc as usize].is_some_and(|d| d.op == Op::TRY_LEAVE);
            let mut others = flow.succs.iter().filter(|way| leads(*way));
            assert!(others.all(|(pc, _)| !is_leave(*pc)), "{body}");
        }
    }

    #[test]
    fn an_error_comes_to_every_finally_around_it() {
        let f = lowered(
            "try {\n  try { exhale x } ashtray e { exhale 2 }\n} finally { LAST }\nsnuff x",
        );
        let all = of(&f).expect("the lowering's tries");
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        assert_eq!(all.all, [f.handlers[0].finally_pc], "one has one");
        let said = code.iter().flatten().filter(|d| d.op == Op::EXHALE);
        let said: Vec<bool> = said.map(|d| all.by_error.contains_key(&d.pc)).collect();
        // From the inner `try` and from its catch, and not from the `finally` itself.
        assert_eq!(said, [true, true, false]);
        assert!(all.by_error.values().all(|to| *to == [0]));
        // One that is written out: each copy is behind the `try`.
        let f = lowered("try { exhale x } ashtray e { exhale 2 } finally { exhale 3 }");
        let to = of(&f).expect("the lowering's tries").by_error;
        let (_, code) = decode_table(&f.instrs).expect("decodes");
        let said = code.iter().flatten().filter(|d| d.op == Op::EXHALE);
        let said: Vec<bool> = said.map(|d| to.contains_key(&d.pc)).collect();
        assert_eq!(said, [true, false, true, false, false]);
        let within = "try { exhale 1 } ashtray e { exhale 2 } finally { LAST }";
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
        let mut f = lowered("try { exhale x } finally { LAST }");
        let at = f.instrs.iter().position(|i| i.op() == Some(Op::TRY_LEAVE));
        f.instrs[at.expect("a `try.leave`")] = Instr::abc(Op::NOP, 0, 0, 0);
        assert_eq!(of(&f), None);
    }
}
