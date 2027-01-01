// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Programs whose loops call small functions: a corpus written by hand, one
//! script for each edge such a call has (`tests/corpus/calls/`,
//! `tests/corpus/placed/` and `tests/corpus/through/`, in every run of the
//! suite), and random ones. Two more folders beside them have what loops ask
//! the runtime for most (`tests/corpus/pushes/`, `tests/corpus/shapes/`), and
//! one the names that functions have for constants (`tests/corpus/constants/`).
//! In `tests/corpus/methods/` the functions are in maps, and called by their names,
//! and `tests/corpus/walk/` is about what machine code knows from one instruction to
//! the next.
//!
//! Machine code does what a small function does in the place of a call of it
//! (`crates/cig-codegen/src/calls.rs`), with the types the arguments have
//! there. Where it cannot go on (an overflow, a zero divisor, an argument of
//! another type, a budget that does not hold the call), the runtime makes the
//! whole call from its first instruction, and nothing the function did by then
//! may show: no step, no write, no value left behind.
//!
//! So the random programs have a few small functions on numbers that call one
//! another, and loops that call them with whatever a loop has: its number,
//! what it adds up, an element of a list, what another call gave. The numbers
//! come from the edges often enough that calls fail in the middle, and a
//! variable or an element changes its type now and then. The loops are in a
//! function that takes a list, which has machine code on the VM's frame and no
//! typed entry, and half of the time at the top level too. Every call of one is
//! caught, so what it did before it failed is printed.
//!
//! `DIFF_CALLED_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`,
//! shrunk like `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::{words, Case, Run, Step};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The corpus, by the scripts' names under `tests/corpus/`.
macro_rules! corpus {
    ($($name:literal)*) => {
        &[$(($name, include_str!(concat!("../corpus/", $name, ".cig")))),*]
    };
}

/// `calls/` is of functions on numbers, which are begun again when machine
/// code cannot go on in one, and `placed/` of the others, whose frame is made
/// where it stands. In `through/` the function called is a value, and two
/// scripts there ask values for their types by name (`type_of(x) == "int"`,
/// which machine code answers from the tag), with cig's `type_of` and with one
/// of the script's own. `pushes/` adds
/// to lists, `shapes/` has fields of maps that differ in their keys, and in
/// `constants/` functions read names that stand for constants. `walk/` has a
/// script for each road that a body made from a picture of its frame can take
/// (decision 0030).
const CORPUS: &[(&str, &str)] = corpus![
    "calls/ints"
    "calls/floats"
    "calls/truths"
    "calls/division"
    "calls/one-in-another"
    "calls/deeper-than-a-start-has-places-for"
    "calls/depth"
    "calls/other-types"
    "calls/types-by-turns"
    "calls/beside-lists"
    "calls/captured"
    "calls/steps"
    "calls/back-to-itself"
    "calls/many-params"
    "calls/uncaught"
    "calls/uncaught-through-a-try"
    "placed/lists"
    "placed/maps"
    "placed/texts"
    "placed/one-in-another"
    "placed/errors"
    "placed/uncaught"
    "placed/calls-out"
    "placed/ways"
    "placed/other-types"
    "placed/depth"
    "placed/steps"
    "placed/nulls"
    "placed/one-turn"
    "through/given"
    "through/captured"
    "through/by-turns"
    "through/tables"
    "through/errors"
    "through/uncaught"
    "through/calls-out"
    "through/steps"
    "through/depth"
    "through/made"
    "through/type-names"
    "through/type-names-own"
    "methods/objects"
    "methods/errors"
    "methods/shapes"
    "methods/uncaught"
    "methods/what-a-method-leaves"
    "pushes/loops"
    "pushes/beside-a-loop"
    "pushes/not-a-list"
    "pushes/errors"
    "pushes/in-functions"
    "shapes/several"
    "shapes/in-functions"
    "constants/named"
    "walk/a-bet-on-floats"
    "walk/a-body-that-stops-at-the-call"
    "walk/a-builtin-is-a-value"
    "walk/a-builtin-walks-in-place"
    "walk/a-builtin-walks-what-is-no-list"
    "walk/a-called-function-with-a-try"
    "walk/a-caller-that-shares-a-variable"
    "walk/a-character-from-two-ways"
    "walk/a-closure-in-place"
    "walk/a-copy-of-a-copy"
    "walk/a-field-that-stays"
    "walk/a-finally-on-every-way-out"
    "walk/a-finally-for-errors-beside-one-for-all"
    "walk/a-finally-that-a-snuff-comes-through"
    "walk/a-frame-of-another-function"
    "walk/a-function-by-its-own-name"
    "walk/a-function-in-a-walk-stops"
    "walk/a-function-nobody-made"
    "walk/a-function-walks-by-its-name"
    "walk/a-function-with-a-loop-in-place"
    "walk/a-function-with-a-loop-walks"
    "walk/a-list-from-data-with-two-holders"
    "walk/a-list-of-any-kind"
    "walk/a-list-of-one-kind"
    "walk/a-list-of-quotients"
    "walk/a-list-or-a-map"
    "walk/a-list-that-begins-further-on"
    "walk/a-list-ends-before-its-loop"
    "walk/a-list-that-gets-shorter"
    "walk/a-list-that-is-walked"
    "walk/a-list-that-is-looked-at-twice"
    "walk/a-list-that-nobody-can-tell-about"
    "walk/a-list-that-the-bytecode-made"
    "walk/a-loop-and-a-try-in-place"
    "walk/a-loop-that-counts"
    "walk/a-loop-that-writes-elsewhere"
    "walk/a-map-gains-a-key"
    "walk/a-map-has-its-own-len"
    "walk/a-map-has-its-own-len-in-a-try"
    "walk/a-map-of-its-own-keeps-the-function"
    "walk/a-new-key-and-the-old-places"
    "walk/a-key-for-whose-map"
    "walk/a-key-is-known-where-ways-meet"
    "walk/a-key-more-and-a-loop"
    "walk/a-key-that-is-not-there"
    "walk/a-large-map-is-true"
    "walk/a-map-with-keys-and-fields"
    "walk/a-catch-and-its-finally"
    "walk/a-list-as-long-as-it-is-to-be"
    "walk/a-method-of-both"
    "walk/a-method-of-its-own"
    "walk/a-method-that-calls-itself"
    "walk/a-new-key-aside"
    "walk/a-number-in-a-field"
    "walk/a-place-that-moves"
    "walk/a-question-that-only-chooses"
    "walk/a-quotient-that-is-rounded"
    "walk/a-rest-in-front-of-a-loop"
    "walk/a-text-grows-by-a-little"
    "walk/a-try-in-each-turn"
    "walk/a-walk-in-the-function-of-a-map"
    "walk/a-way-aside-gives-it-back"
    "walk/a-way-that-knows-the-answer"
    "walk/an-item-is-known"
    "walk/a-turn-ends-behind-a-catch"
    "walk/a-value-that-moves"
    "walk/a-value-too-large-is-an-error"
    "walk/a-variable-that-a-maps-own-walk-shares"
    "walk/a-variable-that-gets-another-function"
    "walk/a-variable-that-nobody-shares"
    "walk/a-walk-fills-a-list-of-numbers"
    "walk/a-walk-of-ones-own"
    "walk/a-walk-of-ones-own-over-other-kinds"
    "walk/another-is-made-beside-it"
    "walk/a-walk-in-a-function-that-was-handed"
    "walk/an-empty-list-may-become-any-other"
    "walk/an-empty-list-that-stays-empty"
    "walk/an-index-of-either-kind"
    "walk/an-item-from-the-end"
    "walk/an-item-of-any-list"
    "walk/an-item-read-ahead"
    "walk/asked-on-one-way"
    "walk/asked-with-a-question-mark"
    "walk/called-twice-and-the-first-stops"
    "walk/captured-by-two"
    "walk/equal-numbers"
    "walk/equal-things"
    "walk/functions-made-on-the-way"
    "walk/in-order-with-a-text"
    "walk/into-itself"
    "walk/lent-by-what-goes"
    "walk/lists-of-a-few-items"
    "walk/literals-with-the-same-keys"
    "walk/made-in-front-of-the-call"
    "walk/more-shapes-than-there-are"
    "walk/nothing-under-that-name"
    "walk/numbers-at-their-edges"
    "walk/numbers-that-a-function-holds"
    "walk/one-character-of-a-text"
    "walk/one-large-list-around-a-loop"
    "walk/one-large-list-by-an-object"
    "walk/one-large-list-from-turn-to-turn"
    "walk/one-large-list-now-and-then"
    "walk/one-list-two-names"
    "walk/one-map-two-names"
    "walk/one-thing-so-many-times"
    "walk/one-value-comes-apart-aside"
    "walk/one-variable-two-numbers"
    "walk/order-and-numbers"
    "walk/places-that-share-a-row"
    "walk/quotients-in-lists-of-their-own"
    "walk/quotients-that-are-moved"
    "walk/quotients-that-come-out-whole"
    "walk/read-for-the-last-time"
    "walk/records-come-one-by-one"
    "walk/taken-from-the-front"
    "walk/two-that-were-one"
    "walk/the-last-item-goes"
    "walk/the-size-of-a-map"
    "walk/two-numbers-are-asked-once"
    "walk/walks-inside-walks"
    "walk/ways-out-of-a-try"
    "walk/what-a-call-is-given"
    "walk/what-a-call-in-place-leaves-behind"
    "walk/what-a-call-in-place-was-lent"
    "walk/what-a-call-leaves"
    "walk/what-a-call-that-raises-leaves"
    "walk/the-short-way-of-a-call"
    "walk/what-a-called-function-raises"
    "walk/what-a-captured-variable-gets"
    "walk/a-text-in-quotes"
    "walk/back-to-a-call-of-a-value"
    "walk/what-a-head-asks-again"
    "walk/what-a-map-has-under-a-text"
    "walk/what-comes-now-and-then"
    "walk/what-is-looked-for-in-a-text"
    "walk/a-text-goes-behind-another"
    "walk/what-a-catch-finds"
    "walk/what-a-finally-for-all-has-changed"
    "walk/what-a-literal-made"
    "walk/what-a-place-lets-go-of"
    "walk/what-a-raise-takes-along"
    "walk/what-a-small-function-is-given"
    "walk/what-a-turn-leaves"
    "walk/what-a-turn-manages-alone"
    "walk/what-a-variable-has-in-hand"
    "walk/what-each-way-knows"
    "walk/what-functions-share"
    "walk/what-goes-as-another-comes"
    "walk/what-goes-in-front-of-a-loop"
    "walk/what-goes-in-front-of-a-walk"
    "walk/what-goes-in-front-of-a-walk-of-ones-own"
    "walk/what-grows-in-its-place"
    "walk/what-hangs-on-what-holds-itself"
    "walk/what-is-expected-is-no-proof"
    "walk/what-is-held-before-it-goes"
    "walk/what-is-loaded-before-a-loop"
    "walk/what-is-made-in-place"
    "walk/what-lies-above-a-call"
    "walk/what-stays-is-not-written"
    "walk/what-the-last-turn-gave"
    "walk/what-was-read-out-of-two"
    "walk/who-has-it-by-now"
    "walk/who-reads-what-comes-next"
    "walk/what-the-runtime-compares"
    "walk/what-an-argument-is-put-over"
    "walk/what-outlives-its-place"
    "walk/what-was-lent-before-a-loop"
    "walk/what-waits-in-a-place"
    "walk/where-the-fields-lie"
];

/// Every script of the corpus as a case of the suite.
pub fn cases() -> Vec<Case> {
    let case = |(name, text): &(&str, &str)| {
        let mut env = BTreeMap::new();
        env.insert("CIG_MAX_STEPS".to_string(), "1000000".to_string());
        if *name == "walk/a-value-too-large-is-an-error" {
            env.insert("CIG_MAX_ALLOC".to_string(), "100000".to_string());
        }
        Case {
            script: format!("tests/corpus/{name}.cig"),
            inline: Some(text.to_string()),
            files: BTreeMap::new(),
            setup: Vec::new(),
            needs: Vec::new(),
            env,
            runs: vec![Run {
                steps: vec![Step::default()],
                modes: words(&["run", "run json", "run plain"]),
            }],
            expect_stdout: None,
        }
    };
    CORPUS.iter().map(case).collect()
}

/// Every script in the folders of `tests/corpus/` is one of the suite's `cases`: they
/// are named one by one, and one that nobody names would never run.
pub fn no_script_is_left_out(cases: &BTreeSet<String>) {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus");
    let entries = |folder: &Path| {
        let read = std::fs::read_dir(folder).expect("a folder of the corpus");
        read.map(|entry| entry.expect("an entry").path())
    };
    for folder in entries(&corpus).filter(|path| path.is_dir()) {
        for script in entries(&folder).filter(|path| path.extension().is_some_and(|x| x == "cig")) {
            let of = |path: &Path| path.file_name().map(|n| n.to_string_lossy().into_owned());
            let (folder, script) = (of(&folder), of(&script));
            let name = format!(
                "tests/corpus/{}/{}",
                folder.unwrap_or_default(),
                script.unwrap_or_default()
            );
            assert!(cases.contains(&name), "{name} is in no list of the suite's");
        }
    }
}

/// The statements of program `seed`: dropping any of the last ones leaves a
/// program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x5A17_C0DE),
        functions: Vec::new(),
        locals: 0,
    };
    let mut out = Vec::new();
    for _ in 0..2 + g.rng.below(4) {
        out.push(g.function());
    }
    for k in 0..1 + g.rng.below(2) {
        out.push(g.work(&format!("work{k}")));
        for _ in 0..1 + g.rng.below(3) {
            let (items, n, by) = (g.items(), 1 + g.rng.below(40), g.constant());
            out.push(format!(
                "try {{\nexhale work{k}([{items}], {n}, {by})\n}} ashtray e {{\nexhale \"work{k}\", e.kind, e.message, e.line\n}}"
            ));
        }
    }
    if g.rng.chance(50) {
        out.extend(HELD.map(str::to_string));
        let items = g.items();
        out.push(format!("roll xs = [{items}]"));
        out.push("roll by = 3".to_string());
        let n = 1 + g.rng.below(30);
        out.push(g.turns(&n.to_string()));
        out.push("exhale t, u, c, k, xs".to_string());
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    Case {
        script: format!("called-random/{seed}"),
        inline: Some(format!("{}\n", stmts.join("\n"))),
        files: BTreeMap::new(),
        setup: Vec::new(),
        needs: Vec::new(),
        env: BTreeMap::new(),
        runs: vec![Run {
            steps: vec![Step::default()],
            modes: words(&["run"]),
        }],
        expect_stdout: None,
    }
}

/// What a loop holds beside its number and the element it took.
const HELD: [&str; 4] = ["roll t = 0", "roll u = 1.5", "roll c = 0", "roll k = 1"];

/// The names a loop's statements read.
const NAMES: [&str; 7] = ["i", "x", "t", "u", "c", "k", "by"];

/// What a function gives, whichever way it returns.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gives {
    Number,
    Truth,
    Null,
    /// A number one way and something else another.
    Either,
}

struct Function {
    name: String,
    arity: u64,
    gives: Gives,
}

struct Gen {
    rng: Rng,
    functions: Vec<Function>,
    locals: u32,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    /// A number: most small, one in five from an edge.
    fn constant(&mut self) -> String {
        match self.rng.below(20) {
            0..=9 => self.rng.below(10).to_string(),
            10 | 11 => format!("(-{})", 1 + self.rng.below(9)),
            12..=15 => self
                .one_of(&["0.5", "2.0", "(-1.5)", "0.25", "3.75"])
                .to_string(),
            _ => self
                .one_of(&[
                    "9223372036854775807",
                    "(-9223372036854775807 - 1)",
                    "4611686018427387904",
                    "1e308",
                    "0.0",
                    "(-0.0)",
                    "1e-300",
                ])
                .to_string(),
        }
    }

    /// A list's elements: all of one kind, or not.
    fn items(&mut self) -> String {
        let kind = self.rng.below(10);
        let n = 1 + self.rng.below(5);
        let items: Vec<String> = (0..n)
            .map(|at| match kind {
                0..=3 => self.rng.below(12).to_string(),
                4..=6 => self
                    .one_of(&["0.5", "1.25", "(-2.0)", "4.0", "0.0"])
                    .to_string(),
                7 => self.constant(),
                8 if at + 1 == n => self.one_of(&["\"s\"", "null", "true"]).to_string(),
                8 => self.rng.below(6).to_string(),
                _ => self.one_of(&["true", "false"]).to_string(),
            })
            .collect();
        items.join(", ")
    }

    /// A call of a function that gives `gives`, where there is one, with
    /// arguments made of `names`.
    fn call(&mut self, gives: Gives, names: &[&str], depth: u32) -> Option<String> {
        let these: Vec<usize> = (0..self.functions.len())
            .filter(|f| self.functions[*f].gives == gives)
            .collect();
        let at = *these.get(self.rng.below(these.len() as u64) as usize)?;
        let (name, arity) = (self.functions[at].name.clone(), self.functions[at].arity);
        let args: Vec<String> = (0..arity).map(|_| self.argument(names, depth)).collect();
        Some(format!("{name}({})", args.join(", ")))
    }

    fn argument(&mut self, names: &[&str], depth: u32) -> String {
        match self.rng.below(10) {
            0..=6 => self.one_of(names).to_string(),
            7 => self.constant(),
            _ => self.number(names, depth.saturating_sub(1)),
        }
    }

    /// A number made of `names`.
    fn number(&mut self, names: &[&str], depth: u32) -> String {
        if depth == 0 {
            return match self.rng.below(4) {
                0 => self.constant(),
                _ => self.one_of(names).to_string(),
            };
        }
        let d = depth - 1;
        match self.rng.below(16) {
            0..=6 => {
                let op = self.one_of(&["+", "+", "-", "-", "*"]);
                format!("({} {op} {})", self.number(names, d), self.number(names, d))
            }
            // Exact always, exact now and then, and any divisor.
            7 => format!("({} * 2 / 2)", self.one_of(names)),
            8 => format!("({} / 2)", self.number(names, d)),
            9 => format!("({} / {})", self.number(names, d), self.number(names, d)),
            10 | 11 => {
                let by = self.one_of(&["7", "1000003", "3", "(-1)", "0"]);
                format!("({} % {by})", self.number(names, d))
            }
            12 => format!("(-{})", self.one_of(names)),
            13 => format!("math.sqrt({})", self.number(names, d)),
            _ => self
                .call(Gives::Number, names, d)
                .unwrap_or_else(|| self.one_of(names).to_string()),
        }
    }

    fn truth(&mut self, names: &[&str], depth: u32) -> String {
        let d = depth.saturating_sub(1);
        match self.rng.below(12) {
            0..=6 => {
                let op = self.one_of(&["<", "<=", ">", ">=", "==", "!="]);
                format!("{} {op} {}", self.number(names, d), self.number(names, d))
            }
            7 if depth > 0 => format!("({}) and ({})", self.truth(names, d), self.truth(names, d)),
            8 if depth > 0 => format!("({}) or ({})", self.truth(names, d), self.truth(names, d)),
            9 if depth > 0 => format!("not ({})", self.truth(names, d)),
            10 => self.one_of(names).to_string(),
            _ => self
                .call(Gives::Truth, names, d)
                .unwrap_or_else(|| format!("{} > 2", self.one_of(names))),
        }
    }

    /// What `snuff` gives in a function that gives `gives`.
    fn given(&mut self, gives: Gives, names: &[&str]) -> String {
        match gives {
            Gives::Number => self.number(names, 2),
            Gives::Truth => self.truth(names, 1),
            Gives::Null => "null".to_string(),
            Gives::Either => match self.rng.below(3) {
                0 => self.truth(names, 1),
                1 => "null".to_string(),
                _ => self.number(names, 1),
            },
        }
    }

    /// A small function on numbers, which may call the ones before it.
    fn function(&mut self) -> String {
        let name = format!("f{}", self.functions.len() + 1);
        let arity = 1 + self.rng.below(4);
        let gives = match self.rng.below(10) {
            0..=5 => Gives::Number,
            6 | 7 => Gives::Truth,
            8 => Gives::Either,
            _ => Gives::Null,
        };
        let params: Vec<String> = (0..arity).map(|p| format!("p{p}")).collect();
        let mut names = params.clone();
        let mut lines = Vec::new();
        for _ in 0..self.rng.below(3) {
            self.locals += 1;
            let l = format!("l{}", self.locals);
            let known: Vec<&str> = names.iter().map(String::as_str).collect();
            lines.push(format!("roll {l} = {}", self.number(&known, 1)));
            names.push(l);
        }
        let known: Vec<&str> = names.iter().map(String::as_str).collect();
        for _ in 0..self.rng.below(3) {
            let written = self.one_of(&known).to_string();
            let line = match self.rng.below(5) {
                0 | 1 => format!(
                    "if {} {{\nsnuff {}\n}}",
                    self.truth(&known, 1),
                    self.given(gives, &known)
                ),
                // A parameter is not written: it is the caller's word.
                _ if written.starts_with('p') => continue,
                2 => format!(
                    "if {} {{\n{written} = {}\n}} else {{\n{written} = {}\n}}",
                    self.truth(&known, 1),
                    self.number(&known, 1),
                    self.number(&known, 1)
                ),
                3 => format!("{written} += {}", self.number(&known, 1)),
                _ => format!("{written} = {}", self.number(&known, 1)),
            };
            lines.push(line);
        }
        lines.push(format!("snuff {}", self.given(gives, &known)));
        self.functions.push(Function {
            name: name.clone(),
            arity,
            gives,
        });
        format!(
            "pull {name}({}) {{\n{}\n}}",
            params.join(", "),
            lines.join("\n")
        )
    }

    /// A function that takes a list and calls the small ones in its loops.
    fn work(&mut self, name: &str) -> String {
        format!(
            "pull {name}(items, n, by) {{\nroll xs = items\n{}\n{}\nsnuff [t, u, c, k, xs]\n}}",
            HELD.join("\n"),
            self.turns("n")
        )
    }

    /// A loop of `n` turns over what [`HELD`] declares, `xs` and `by`.
    fn turns(&mut self, n: &str) -> String {
        let mut lines = vec![format!("for i in 0..{n} {{\nroll x = xs[i % xs.len()]")];
        for _ in 0..2 + self.rng.below(4) {
            lines.push(self.statement(1));
        }
        lines.push("}".to_string());
        lines.join("\n")
    }

    /// A statement of a loop, most often around a call.
    fn statement(&mut self, depth: u32) -> String {
        let names = &NAMES;
        let call = self
            .call(Gives::Number, names, 1)
            .unwrap_or_else(|| "i".to_string());
        match self.rng.below(24) {
            0..=3 => format!("t = (t + {call}) % 1000003"),
            4 | 5 => format!("t += {call}"),
            6 | 7 => format!("u = u * 0.5 + {call}"),
            8 => format!("t = {call}"),
            9 | 10 => format!("k = {call}"),
            11..=13 => format!(
                "if {} {{\nc += 1\n}}",
                self.call(Gives::Truth, names, 1)
                    .unwrap_or_else(|| format!("{call} > 1"))
            ),
            14 => format!("if {call} < {} {{\nc += 1\n}} else {{\nk = i\n}}", {
                self.number(names, 1)
            }),
            // Its result is nobody's.
            15 => call,
            16 => {
                let any = self.call(Gives::Either, names, 1);
                let any = any.or_else(|| self.call(Gives::Null, names, 1));
                format!("exhale {}", any.unwrap_or(call))
            }
            17 => format!("xs[i % xs.len()] = {call}"),
            18 | 19 if depth > 0 => format!(
                "for j in 0..{} {{\nt = (t + j) % 1000003\n{}\n}}",
                1 + self.rng.below(4),
                self.statement(depth - 1)
            ),
            20 if depth > 0 => {
                // There may be more than one in a block.
                self.locals += 1;
                let w = format!("w{}", self.locals);
                format!(
                    "roll {w} = 0\nwhile {w} < {} {{\n{w} += 1\n{}\n}}",
                    1 + self.rng.below(4),
                    self.statement(depth - 1)
                )
            }
            21 => {
                let way = self.one_of(&["break", "continue"]);
                format!("if {} {{\n{way}\n}}", self.truth(names, 1))
            }
            // What had one type has another from here on.
            22 => {
                let (at, name) = (self.rng.below(30), self.one_of(&["k", "u", "t"]));
                let other = self.one_of(&["0.5", "7", "true", "null", "\"s\""]);
                format!("if i == {at} {{\n{name} = {other}\n}}")
            }
            _ => format!("c = (c + {call}) % 7"),
        }
    }
}
