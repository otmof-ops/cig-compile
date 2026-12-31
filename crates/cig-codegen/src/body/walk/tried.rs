// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! For tests that look into a body: what the walk makes of a function of a script.

use super::*;
use crate::ir::{Function, Op as Does, Step};
use cigscript::cig_bytecode::parse_module;

/// The body of `name`, a function of the script `src`, which the VM may come into where `rule` says.
/// No other script of the tests has a function of that name.
pub(super) fn walked(src: &str, name: &str, rule: Rule) -> Function {
    let program = cigscript::syntax::parse(src).expect("the script parses");
    let bytes = cigscript::lower::module_bytes(&program, "t.cig").expect("it lowers");
    let module = parse_module(&bytes).expect("a module");
    for mode in [Mode::WalkedAudited, Mode::Walked] {
        crate::body::bodies_as(&module, rule, cig_native::Arch::X86_64, mode).expect("bodies");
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
