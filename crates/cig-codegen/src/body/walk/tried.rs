// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! For tests that look into a body: what the walk makes of a function of a script.

use super::*;
use crate::ir::{Function, Op as Does, Step};
use cig_native::profile::{self, Profile, Seen as Met};
use cig_native::tagset::Lists;
use cigscript::cig_bytecode::{decode, parse_module, Module};

fn module_of(src: &str) -> Module {
    let program = cigscript::syntax::parse(src).expect("the script parses");
    let bytes = cigscript::lower::module_bytes(&program, "t.cig").expect("it lowers");
    parse_module(&bytes).expect("a module")
}

/// The body of `name`, a function of the script `src`, which the VM may come into where `rule` says.
/// No other script of the tests has a function of that name.
pub(super) fn walked(src: &str, name: &str, rule: Rule) -> Function {
    made(&module_of(src), name, rule, None)
}

/// The same after runs in which that function reckoned with such values, on either side. The script
/// has no function inside of another.
pub(super) fn walked_after(met: TagSet, src: &str, name: &str, rule: Rule) -> Function {
    let module = module_of(src);
    let all = &module.main.children;
    let at = all.iter().position(|f| f.name == name);
    let at = at.expect("the script has the function");
    // (The top level is the first one.)
    let (code, func) = (&all[at].instrs, at as u32 + 1);
    let each = (0..code.len() as u32).filter_map(|pc| decode(code, pc).ok());
    let reckons = |d: &DecodedInstr| {
        let both = matches!(d.op, Op::ADD | Op::SUB | Op::MUL | Op::DIV);
        both || matches!(d.op, Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK)
    };
    let (left, right, lists) = (met, met, Lists::NONE);
    let sites = each.filter(reckons).map(|d| profile::Site {
        pc: d.pc,
        seen: Met::Operands { left, right, lists },
    });
    let of = profile::Function {
        sites: sites.collect(),
        ..profile::Function::new(func, profile::Bucket::Reached)
    };
    let record = Profile {
        functions: vec![of],
        ..Profile::new([0; 32], 0, 0, 0)
    };
    made(&module, name, rule, Some(&record))
}

fn made(module: &Module, name: &str, rule: Rule, record: Option<&Profile>) -> Function {
    let arch = cig_native::Arch::X86_64;
    for mode in [Mode::WalkedAudited, Mode::Walked] {
        crate::body::bodies_from(module, rule, arch, mode, record).expect("bodies");
    }
    let all = WALKED.lock().expect("nobody failed while it had this");
    let f = all.iter().rev().find(|(of, _)| of == name);
    f.expect("the function has a body").1.clone()
}

/// The steps on the ways that mostly run.
pub(super) fn on_the_way(f: &Function) -> impl Iterator<Item = &Step> {
    let runs = f.filled().filter(|block| !f.is_cold(*block));
    runs.flat_map(|block| f.steps_of(block))
        .map(|at| f.step(at).0)
}

/// The same as somebody reads it who wants to know why a test failed.
pub(super) fn shown(f: &Function) -> String {
    let runs = f.filled().filter(|block| !f.is_cold(*block));
    let line = |at: usize| {
        let (step, gives) = f.step(at);
        format!("  {gives:?} {step:?}\n")
    };
    let of = |block: Block| -> String { f.steps_of(block).map(line).collect() };
    runs.map(|block| format!("{block:?}\n{}", of(block)))
        .collect()
}

/// The step that gives the value `v`.
pub(super) fn given_by(f: &Function, v: Value) -> &Step {
    let mut all = f.steps();
    let is = |all: &std::ops::Range<u32>| all.contains(&(v.index() as u32));
    all.find(|(_, all)| is(all)).expect("it's made somewhere").0
}

/// The operation that gives it, if one does.
pub(super) fn made_by(f: &Function, v: Value) -> Option<&Does> {
    match given_by(f, v) {
        Step::Op(op) => Some(op),
        _ => None,
    }
}
