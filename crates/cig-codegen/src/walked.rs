// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which loops machine code begins by itself.
//!
//! `for x in xs` sees each item as it was when the loop began, so `iterprep` takes a copy of
//! the list. Where nobody writes to that list before the loop is over, it is its own copy, and
//! the loop can hold the list itself (CigScript's decision 0039). Then there is nothing to make:
//! a `mov` of the list and a zero for the index.
//!
//! **The rule is CigScript's** ([`cigscript::walks`]), and it's about the bytecode. That goes on in
//! the middle of such a loop where machine code ends, and the VM may have begun it. Whoever
//! runs the rest of it, no instruction writes to the list in the loop's register. So nothing is
//! left to do where machine code ends.
//!
//! Some loops write to a list that certain registers hold all the time. There whoever begins the
//! loop looks whether it's the one that is walked, machine code as the VM does.
//!
//! **A call in place knows more than its function does.** `pull each(xs, f) { for x in xs { f(x) } }`
//! has to take a copy, since `f` may write to the list. Where it's in place with a function that it's
//! handed, that one is known, and so is what it writes to ([`with`]). The VM goes on in the middle of
//! such a loop with the same function in the same register, so it's as safe as any other.

use std::cell::OnceCell;
use std::collections::BTreeMap;

use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::module::{Constant, Function};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::cig_bytecode::Operand;
use cigscript::walks::{of_a_loop, of_a_loop_with, writes_to_none, Code, Program, Through, Writes};

/// The loops of a function that may walk a list itself, by the pcs of their `iterprep`s: each with
/// the registers that mustn't hold that list when it begins.
pub(crate) type Begins = BTreeMap<u32, Vec<Through>>;

/// Those of every function of a module, by their numbers.
#[derive(Debug, Default)]
pub(crate) struct Walks(BTreeMap<u32, Begins>);

impl Walks {
    pub(crate) fn of(functions: &[&Function]) -> Walks {
        let module = Module::of(functions);
        let begins = |func: u32| {
            let is_one = |d: &&DecodedInstr| d.op == Op::ITERPREP;
            let all = module.instrs(func)?.iter().flatten().filter(is_one);
            let all = all.filter_map(|d| match of_a_loop(&module, func, d) {
                Writes::Nothing => Some((d.pc, Vec::new())),
                Writes::Only(through) => Some((d.pc, through)),
                Writes::Anything => None,
            });
            Some(all.collect::<Begins>())
        };
        // Most functions have no loop, and nobody has to take those apart.
        let has_one = |f: &Function| f.instrs.iter().any(|i| i.op() == Some(Op::ITERPREP));
        let all = (0u32..).zip(functions).filter(|(_, f)| has_one(f));
        Walks(
            all.filter_map(|(func, _)| Some((func, begins(func)?)))
                .collect(),
        )
    }

    /// Those of function `func`.
    pub(crate) fn of_function(&self, func: u32) -> Begins {
        self.0.get(&func).cloned().unwrap_or_default()
    }

    /// The registers of the loop that the `iterprep` at `pc` of `func` begins, if it may walk its list
    /// itself.
    pub(crate) fn at(&self, (func, pc): (u32, u32)) -> Option<&[Through]> {
        self.0.get(&func)?.get(&pc).map(Vec::as_slice)
    }
}

/// The registers of the loop that the `iterprep` at `pc` of `func` begins, if it may walk its list
/// itself where these registers of `func` hold these functions from the first instruction to the
/// last.
pub(crate) fn with(
    functions: &[&Function],
    (func, pc): (u32, u32),
    hold: &BTreeMap<u32, u32>,
) -> Option<Vec<Through>> {
    let module = Module::of(functions);
    let d = module.instrs(func)?.get(pc as usize)?.as_ref()?;
    match of_a_loop_with(&module, func, d, hold) {
        Writes::Nothing => Some(Vec::new()),
        Writes::Only(through) => Some(through),
        Writes::Anything => None,
    }
}

/// Whether each of `these`, by its number, writes to no list that was there before it is called.
/// A builtin that calls one for each item can walk the list itself.
pub(crate) fn sparing(
    functions: &[&Function],
    these: impl Iterator<Item = u32>,
) -> BTreeMap<u32, bool> {
    let module = Module::of(functions);
    let spares = |func: u32| {
        let of = functions.get(func as usize);
        of.is_some_and(|f| writes_to_none(&module, func, usize::from(f.arity)))
    };
    these.map(|func| (func, spares(func))).collect()
}

/// A module, for the rule to read.
struct Module<'a> {
    functions: &'a [&'a Function],
    /// The instructions of each, for whoever looks into it first.
    code: Vec<OnceCell<Option<Vec<Option<DecodedInstr>>>>>,
}

impl<'a> Module<'a> {
    fn of(functions: &'a [&'a Function]) -> Module<'a> {
        let code = functions.iter().map(|_| OnceCell::new()).collect();
        Module { functions, code }
    }

    fn instrs(&self, func: u32) -> Option<&[Option<DecodedInstr>]> {
        let f = self.functions.get(func as usize)?;
        let made = || decode_table(&f.instrs).ok().map(|(_, code)| code);
        self.code.get(func as usize)?.get_or_init(made).as_deref()
    }
}

impl Program for Module<'_> {
    fn code(&self, func: u32) -> Option<Code<'_>> {
        Some(Code {
            instrs: self.instrs(func)?,
            handlers: &self.functions.get(func as usize)?.handlers,
        })
    }

    fn callee(&self, func: u32, d: &DecodedInstr) -> Option<u32> {
        let f = self.functions.get(func as usize)?;
        f.callees.get(d.c as usize).copied()
    }

    fn method(&self, func: u32, d: &DecodedInstr) -> Option<&str> {
        let f = self.functions.get(func as usize)?;
        match f.constants.get(d.b_u as usize)? {
            Constant::Str(name) => Some(name),
            _ => None,
        }
    }

    fn operands(&self, func: u32, d: &DecodedInstr) -> &[Operand] {
        let f = self.functions.get(func as usize);
        let list = f.and_then(|f| f.lists.get(d.c as usize));
        list.map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is said of the loops of a script's functions, one after the other, its own first: a
    /// `-` for one that has a copy, and else the registers that are asked, with a `w` for one that
    /// is written through and an `m` for one whose methods are called.
    fn said(source: &str) -> String {
        let program = cigscript::syntax::parse(source).expect("parses");
        let bytes = cigscript::lower::module_bytes(&program, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let walks = Walks::of(&functions);
        let mut all = Vec::new();
        for (func, f) in (0u32..).zip(functions.iter()) {
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            for d in code.iter().flatten().filter(|d| d.op == Op::ITERPREP) {
                let flags = |one: &Through| {
                    let (w, m) = (["", "w"], ["", "m"]);
                    format!(
                        "{}{}",
                        w[usize::from(one.writes)],
                        m[usize::from(one.calls)]
                    )
                };
                let through = walks.at((func, d.pc));
                all.push(through.map_or("-".to_string(), |through| {
                    through.iter().map(flags).collect::<Vec<_>>().join(" ")
                }));
            }
        }
        all.join(",")
    }

    /// The rule itself is tested where it's written. Here it's asked of modules: by the callees'
    /// numbers, the constants and the operand lists that they have.
    #[test]
    fn a_module_is_read_as_the_rule_wants_it() {
        for (turn, want) in [
            ("s += x", ""),
            ("ys.push(x)", "wm"),
            ("ys[0] = x", "w"),
            ("s += ys.len()", "m"),
            ("put(ys, x)", "wm"),
            ("put(xs, x)", "wm"),
            ("ys[0].push(x)", "-"),
            ("s = o(x)", "-"),
        ] {
            let source = format!("pull put(l, x) {{ l.push(x) }}\npull f(xs, ys, o) {{\n  roll s = 0\n  for x in xs {{ {turn} }}\n  snuff s\n}}\nexhale f([1], [2], null)\n");
            assert_eq!(said(&source), want, "{turn}");
        }
    }
}
