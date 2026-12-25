// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Programs nobody wrote, left to choose for themselves (`DIFF_ALONE`).
//!
//! What a user gets is neither the bytecode nor native code but what cig
//! picks: a run asks a compiler where one pays, the next ones are timed with
//! what it made and without it, and one of the two stays (cig-script's
//! decisions 0009, 0012 and 0015). `bench/compute` is left to do that, twenty
//! programs somebody wrote. The generated ones are over in some hundred steps,
//! and nothing would ever be asked about them. So here each of their calls is
//! made some thousand times before the one whose result they print: the same
//! work, for long enough to be worth a question.
//!
//! The kinds are the ones whose calls make what they work on: a call that is
//! made again finds what it found the first time. And one more puts a program of
//! each into one script. That is longer than what cig lowers in a script's first
//! run, so it begins on the tree-walker, and starts over on the VM when it goes
//! on (cig-script's decision 0016).

use super::{called, gen, placed, through, Case};

/// How often a call is made ahead of the one that is printed.
const TIMES: u32 = 4_000;

/// What makes a program's statements of a seed.
type Makes = fn(u64) -> Vec<String>;

/// The kinds of programs, each with what makes one of it.
const KINDS: [(&str, Makes); 4] = [
    ("typed", gen::typed_program),
    ("called", called::program),
    ("placed", placed::program),
    ("through", through::program),
];

/// `count` programs of each kind, and as many of all of them together, from the
/// seed `first` on.
pub fn cases(first: u64, count: u64) -> Vec<Case> {
    let mut out = Vec::new();
    for seed in (0..count).map(|k| first.wrapping_add(k)) {
        for (kind, program) in KINDS {
            let stmts = again(&program(seed));
            out.push(placed::case(format!("alone-random/{kind}/{seed}"), &stmts));
        }
        let name = format!("alone-random/together/{seed}");
        out.push(placed::case(name, &together(seed)));
    }
    out
}

/// A program of each kind in one script, each in a function of its own. What
/// one of them raises ends that one.
fn together(seed: u64) -> Vec<String> {
    let mut out = Vec::new();
    for (kind, program) in KINDS {
        let lines = again(&program(seed)).join("\n");
        out.push(format!("pull {kind}_part() {{\n{lines}\n}}"));
        out.push(format!(
            "try {{\n{kind}_part()\n}} ashtray e {{\nexhale \"{kind}\", e.kind, e.message\n}}"
        ));
    }
    out
}

/// The statements, with each `try` that prints what one call gives behind a
/// loop that makes the call [`TIMES`] times and prints nothing of its own.
fn again(stmts: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for stmt in stmts {
        if stmt.starts_with("try {") {
            let lines = stmt.lines().map(|line| {
                let line = line.trim_start();
                match line.strip_prefix("exhale ") {
                    Some(said) => format!("stick said = [{said}]"),
                    None => line.to_string(),
                }
            });
            let lines: Vec<String> = lines.collect();
            let turn = lines.join("\n");
            out.push(format!("for again in 0..{TIMES} {{\n{turn}\n}}"));
        }
        out.push(stmt.clone());
    }
    out
}

/// The suite's own check that a call is made again, and says nothing then.
pub fn knows_a_call_that_is_made_again() {
    let call = "try {\nexhale work0([1], 3)\n} ashtray e {\nexhale \"work0\", e.kind\n}";
    let program = ["pull work0(l, n) {\nexhale n\n}", call].map(str::to_string);
    let [pull, repeated, last] = &again(&program)[..] else {
        panic!("three statements");
    };
    assert_eq!((pull, last), (&program[0], &program[1]));
    assert_eq!(
        repeated,
        "for again in 0..4000 {\ntry {\nstick said = [work0([1], 3)]\n} ashtray e {\nstick said = [\"work0\", e.kind]\n}\n}"
    );
    // Each kind has such calls.
    for case in cases(1, 3) {
        let text = case.inline.expect("its text");
        assert!(text.contains("for again in 0..4000"), "{}", case.script);
    }
}
