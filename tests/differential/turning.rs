// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs of functions with a loop that call nobody.
//!
//! Each loops over a range, a list, a text or for as long as something holds, now and then
//! with another loop inside. A turn adds up, makes a text or a list, writes to what it was
//! given, goes on early, ends the loop, returns or raises. Who calls them does it in loops,
//! from a function that goes in place itself, through a value, and in a `try` or in none.
//! What a call gave is kept, or the next turn's takes its place.
//!
//! What they look for is such a function in the place of its call
//! (`crates/cig-codegen/src/splice.rs`): a register that has something of the last call's, an
//! argument that is written and lent, a value that waits while a loop makes as much again, and
//! a frame that is made in the middle of a loop, when an error or the end of a run's steps
//! asks for one.
//!
//! `DIFF_TURNING_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// What the functions write to.
const FIRST: &str = "stick o = {n: 0, last: null}";

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x7012_71E5),
    };
    let mut out = vec![FIRST.to_string()];
    let functions = 1 + g.rng.below(3);
    for f in 0..functions {
        out.push(g.function(f));
    }
    // One that goes in place with the call in it.
    let around = g.rng.below(functions);
    out.push(format!(
        "pull around(xs, n) {{\nstick got = f{around}(xs, {{a: n, l: []}}, n, \"ab\")\nsnuff [got, n]\n}}"
    ));
    for part in 0..2 + g.rng.below(3) {
        let calls = g.calls(functions);
        let own = |calls: String, name: &str| named(&calls, name, &format!("{name}{part}"));
        let calls = ["got", "xs", "m"].into_iter().fold(calls, own);
        // In a function the calls are its body's, and at the top level the script's.
        out.push(match g.rng.chance(50) {
            true => format!("pull part{part}() {{\n{calls}\n}}\npart{part}()"),
            false => calls,
        });
    }
    out.push("exhale o.n, o.last".to_string());
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("turning-random/{seed}"), stmts)
}

/// `text` with another name for each `name` that is a word of its own there.
fn named(text: &str, name: &str, now: &str) -> String {
    let words = text.split_inclusive(|c: char| !c.is_ascii_alphanumeric());
    let each = words.map(|word| match word.strip_prefix(name) {
        Some(rest) if !rest.starts_with(|c: char| c.is_ascii_alphanumeric()) => {
            format!("{now}{rest}")
        }
        _ => word.to_string(),
    });
    each.collect()
}

struct Gen {
    rng: Rng,
}

impl Gen {
    fn one<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.rng.below(all.len() as u64) as usize]
    }

    /// `pull f(xs, m, n, s)`: a list, a map with `a` and `l`, a number and a text.
    fn function(&mut self, f: u64) -> String {
        let mut out = vec![format!("pull f{f}(xs, m, n, s) {{")];
        let first = ["roll t = 0", "roll t = 0", "roll t = n", "roll t = 0.5"];
        out.push(self.one(&first).to_string());
        let second = [
            "roll u = \"\"",
            "roll u = []",
            "roll u = null",
            "roll u = s",
            "roll u = xs",
            "roll u = [n]",
        ];
        out.push(self.one(&second).to_string());
        out.push(self.turns(2));
        if self.rng.chance(20) {
            out.push(self.turns(1));
        }
        let gives = [
            "t", "u", "[t, u]", "[u, xs]", "u", "m", "t", "n", "[t, m.a]",
        ];
        out.push(format!("snuff {}", self.one(&gives)));
        out.push("}".to_string());
        out.join("\n")
    }

    /// A loop, with others inside where `deep` allows it.
    fn turns(&mut self, deep: u64) -> String {
        // The variable that counts is this loop's own.
        let i = ["k", "j", "i"][deep.min(2) as usize];
        let (head, first) = match self.rng.below(9) {
            0..=2 => (format!("for {i} in 0..n + 1 {{"), String::new()),
            3 => (format!("for {i} in 0..len(xs) {{"), String::new()),
            4 | 5 => (format!("for {i} in xs {{"), String::new()),
            6 => (
                format!("for c{deep} in s {{"),
                format!("stick {i} = len(c{deep})\n"),
            ),
            7 => (
                format!("roll {i} = 0\nwhile {i} < n {{"),
                format!("{i} = {i} + 1\n"),
            ),
            _ => (
                "while n > 0 {".to_string(),
                format!("n = n - 1\nstick {i} = n\n"),
            ),
        };
        let mut body = String::new();
        for _ in 0..1 + self.rng.below(4) {
            let inside = deep > 0 && self.rng.chance(15);
            body.push_str(&match inside {
                true => self.turns(deep - 1),
                false => self.does(i),
            });
            body.push('\n');
        }
        format!("{head}\n{first}{body}}}")
    }

    /// A statement of a turn whose number is `i`.
    fn does(&mut self, i: &str) -> String {
        let all = [
            "t = t + i",
            "t = t + i",
            "t = (t * 3 + i) % 1009",
            "u = [i, t]",
            "u = [u]",
            "u = \"${i}\"",
            "u = \"${u}${i}\"",
            "m.a = i",
            "m.a = m.a + i",
            "m.l = [i, m.l]",
            "m.l.push(t)",
            "xs[0] = i",
            "t = t + xs[i]",
            "xs = [i, 2]",
            "o.n += 1",
            "o.last = u",
            "t = t + len(s)",
            "s = s + \"x\"",
        ];
        let does = self.one(&all).to_string();
        let test = [
            "i % 2 == 0",
            "i > 1",
            "t > 5",
            "i == n - 1",
            "len(s) > 3",
            "m.a == i",
        ];
        let test = self.one(&test);
        let ends = [
            "continue",
            "break",
            "snuff u",
            "snuff t",
            "continue",
            "cough \"at ${i}\"",
        ];
        let ends = self.one(&ends);
        let said = match self.rng.below(12) {
            0..=6 => does,
            7..=9 => format!("if {test} {{ {ends} }}"),
            10 => format!("if {test} {{ {does} }} else {{ {ends} }}"),
            _ => format!("if {test} {{ {does} }}"),
        };
        named(&said, "i", i)
    }

    /// Calls of the functions, in a loop.
    fn calls(&mut self, functions: u64) -> String {
        let f = self.rng.below(functions);
        let xs = self.one(&[
            "[1, 2, 3]",
            "[n, 1]",
            "xs",
            "xs",
            "[0, 1.5, 2]",
            "[]",
            "[1, \"b\"]",
        ]);
        let n = self.one(&["n", "n % 3", "n", "3", "n + 0.5", "2"]);
        let s = self.one(&["\"abc\"", "\"\"", "\"é-${n}\"", "\"abc\""]);
        let call = format!("f{f}({xs}, m, {n}, {s})");
        let does = match self.rng.below(8) {
            0 | 1 => format!("got = {call}\nexhale got"),
            2 => format!("got = [got == null, {call}]\nexhale got, m.a"),
            3 => format!("got = {call}"),
            4 => format!("exhale around({xs}, {n})"),
            5 => format!("got = around({xs}, {n})\nexhale got[1]"),
            6 => format!(
                "for f in [f{f}, len, f0] {{ got = f == len or f({xs}, m, {n}, {s}) }}\nexhale got"
            ),
            _ => format!("exhale [{n}, 1].map(pack(n) => {call})"),
        };
        let turns = self.one(&["4", "6", "9"]);
        let first = "roll got = null\nroll xs = [4, 5, 6]\nstick m = {a: 1, l: []}";
        match self.rng.below(5) {
            0..=2 => format!(
                "{first}\nfor n in 0..{turns} {{\ntry {{\n{does}\n}} ashtray e {{\nexhale e.message, m.a, xs\n}}\n}}\nexhale got, m, xs"
            ),
            3 => format!(
                "{first}\ntry {{\nfor n in 0..{turns} {{\n{does}\n}}\n}} ashtray e {{\nexhale e.message, got\n}} finally {{\nexhale m, xs\n}}"
            ),
            _ => format!("{first}\nfor n in 0..2 {{\n{does}\n}}\nexhale m"),
        }
    }
}
