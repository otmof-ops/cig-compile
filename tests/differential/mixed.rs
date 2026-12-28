// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs whose values are of any kind, one after another at the same place.
//!
//! Machine code is made for the kinds that a program's text or a profile lets one
//! expect. Where another kind comes it asks, and goes on aside or hands over to the
//! bytecode (`crates/cig-codegen/src/body/walk.rs`). The other random programs keep a
//! variable to one kind, or to numbers, so those ways seldom run in them.
//!
//! Here the values come from lists that hold ints, floats, texts, bools, null, lists
//! and maps by turns, and from `json.parse`, of which the program's text says nothing.
//! There are two sorts of functions. One reckons with numbers of both kinds, at their
//! edges too, and most errors in it are the ones that numbers raise. The other does
//! what can be done with a value of any kind: it compares, asks what counts as true,
//! asks the kind and goes by that, writes it into a text, and moves it through lists,
//! maps and the script's own variables. Each is called with one value after another,
//! and an error is caught where the call is.
//!
//! Each function is given a map as well. The program's text puts ints and texts under
//! its names, so machine code expects those there, and half of the maps come from
//! `json.parse` with something else under the same names. Some have the names among
//! forty others: a map with that many keeps its entries where machine code can't look.
//!
//! `DIFF_MIXED_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk
//! like `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// Where the values come from.
const FIRST: [&str; 13] = [
    "stick wide = {}",
    "stick broad = {n: 4, t: \"w\", l: [9, 8]}",
    "for i in 0..40 {\nwide[\"k${i}\"] = i\nbroad[\"k${i}\"] = i\n}",
    "stick numbers = [1, 2.5, 0, -3, 0.5, 7, -0.0, 100, 1e10, -1, 2.0, 3]",
    "stick edges = [9223372036854775807, 1, -9223372036854775807, 0.1, 1e308, -1, 4503599627370497, 2, 0, -0.0, 9007199254740993.0]",
    "stick any = [1, \"a\", 2.5, true, null, [1, 2], {n: 1}, \"\", 0, false, wide, \"12\", -0.0, [], {}, \"abc\", 1.0]",
    "stick read = json.parse(\"[1, \\\"a\\\", 2.5, true, null, [1, 2.5], {\\\"n\\\": 3}, 0, \\\"b\\\", false, 7, [\\\"x\\\"]]\")",
    "stick maps = [{n: 1, t: \"a\", l: [1, 2]}, {n: 2, t: \"b\", l: [3]}, {n: 3, t: \"ab\", l: [4, 5, 6]}, broad]",
    "stick numbers_there = json.parse(\"[{\\\"n\\\": 1.5, \\\"t\\\": \\\"a\\\", \\\"l\\\": [1.5]}, {\\\"n\\\": 2, \\\"t\\\": \\\"c\\\", \\\"l\\\": [2, 0.5]}, {\\\"l\\\": [7], \\\"n\\\": -3.25, \\\"t\\\": \\\"\\\"}]\")",
    "stick any_there = json.parse(\"[{\\\"n\\\": \\\"x\\\", \\\"t\\\": 1, \\\"l\\\": [\\\"a\\\"]}, {\\\"n\\\": null, \\\"t\\\": \\\"b\\\", \\\"l\\\": [null, 1]}, {\\\"n\\\": 2.5, \\\"t\\\": true, \\\"l\\\": [[1]]}, {\\\"t\\\": 0, \\\"n\\\": [1], \\\"l\\\": [2]}]\")",
    "roll last = 0",
    "roll sum = 0",
    "roll seen = {}",
];

/// The variables of a function, in the order of their registers.
const OWN: [&str; 6] = ["u", "v", "w", "x", "y", "z"];

/// The statements of program `seed`: dropping any of the last ones leaves a
/// program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x6D1C_E551),
        left: 0,
        used: 6,
        numbers: true,
    };
    let mut out: Vec<String> = FIRST.map(str::to_string).to_vec();
    let functions = 2 + g.rng.below(3);
    for k in 0..functions {
        g.numbers = k % 2 == 0;
        out.push(g.function(k));
    }
    for k in 0..functions {
        let lists: &[&str] = match k % 2 == 0 {
            true => &["numbers", "numbers", "edges", "[1, 2, 3]", "[0.5, 1.5]"],
            false => &["any", "any", "read", "numbers", "[\"a\", \"b\", \"a\"]"],
        };
        for _ in 0..1 + g.rng.below(3) {
            let (a, b) = (g.one_of(lists), g.one_of(lists));
            let (turns, by) = (6 + g.rng.below(20), 1 + g.rng.below(5));
            let maps: &[&str] = match k % 2 == 0 {
                true => &["maps", "numbers_there"],
                false => &["maps", "any_there", "numbers_there"],
            };
            let maps = g.one_of(maps);
            out.push(format!(
                "roll a{k} = {a}\nroll b{k} = {b}\nfor i in 0..{turns} {{\ntry {{\nexhale work{k}(a{k}[i % len(a{k})], b{k}[(i * {by} + 1) % len(b{k})], i, a{k}, {maps}[i % len({maps})])\n}} ashtray e {{\nexhale e.kind, e.message, e.line\n}}\n}}"
            ));
            // One of a name to a script.
            let again = out.len() - 1;
            if out[..again]
                .iter()
                .any(|s| s.starts_with(&format!("roll a{k} = ")))
            {
                out[again] = out[again]
                    .replacen(&format!("roll a{k} = "), &format!("a{k} = "), 1)
                    .replacen(&format!("roll b{k} = "), &format!("b{k} = "), 1);
            }
        }
        out.push(
            "exhale last, sum, len(seen), maps, numbers_there, any_there, len(wide)".to_string(),
        );
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("mixed-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// How many statements the function may still have.
    left: u64,
    used: usize,
    /// The function reckons with numbers alone.
    numbers: bool,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    fn function(&mut self, k: u64) -> String {
        self.left = 6 + self.rng.below(16);
        self.used = 2 + self.rng.below(5) as usize;
        let mut out = vec![format!("pull work{k}(a, b, n, l, m) {{")];
        for (i, name) in OWN[..self.used].iter().enumerate() {
            let first = ["a", "b", "0", "n", "l[0]", "0.5"][i];
            out.push(format!("roll {name} = {first}"));
        }
        out.push("roll own = [a, 1, b]".to_string());
        out.push("roll s = \"\"".to_string());
        while self.left > 0 {
            let one = self.step(0);
            out.push(one);
        }
        let all = OWN[..self.used].join(", ");
        out.push(format!("snuff [{all}, own, s]\n}}"));
        out.join("\n")
    }

    fn var(&mut self) -> &'static str {
        OWN[self.rng.below(self.used as u64) as usize]
    }

    /// A value that is there: of a number's kind in a function that reckons.
    fn value(&mut self) -> String {
        match self.rng.below(16) {
            0 => "a".to_string(),
            1 => "b".to_string(),
            2 => "n".to_string(),
            3 => "l[n % len(l)]".to_string(),
            4 => "own[0]".to_string(),
            5 => "own[-1]".to_string(),
            6 => {
                let of: &[&str] = match self.numbers {
                    true => &["0", "1", "2", "-1", "0.5", "3.0", "-0.0", "10"],
                    false => &["0", "1", "\"a\"", "null", "true", "2.5", "\"\"", "false"],
                };
                self.one_of(of).to_string()
            }
            7 if self.numbers => "sum".to_string(),
            7 => "last".to_string(),
            8 | 9 => "m.n".to_string(),
            10 => "m.l[0]".to_string(),
            11 if !self.numbers => "m.t".to_string(),
            _ => self.var().to_string(),
        }
    }

    fn reckoned(&mut self) -> String {
        let (a, b) = (self.value(), self.value());
        match self.rng.below(20) {
            0..=3 => format!("{a} + {b}"),
            4..=6 => format!("{a} - {b}"),
            7 | 8 => format!("{a} * {b}"),
            9 | 10 => format!("{a} / {b}"),
            11 => format!("{a} % {b}"),
            12 => format!("{a} % 7"),
            13 => format!("math.min({a}, {b})"),
            14 => format!("math.max({a}, {b})"),
            15 => format!("math.abs({a})"),
            16 => format!("math.{}({a})", self.one_of(&["floor", "ceil", "round"])),
            17 => format!("-{}", self.var()),
            18 => format!("math.clamp({a}, 0, {})", self.one_of(&["10", "2.5", "n"])),
            _ => format!("math.floor({a} / {})", self.one_of(&["2", "3", "0.5", "7"])),
        }
    }

    fn condition(&mut self) -> String {
        let (a, b) = (self.value(), self.value());
        match self.rng.below(if self.numbers { 14 } else { 11 }) {
            0..=2 => format!("{a} == {b}"),
            3 => format!("{a} != {b}"),
            4 | 5 => self.var().to_string(),
            6 => format!("not {}", self.var()),
            7 => format!("{a} and {b}"),
            8 => format!("{a} or {b}"),
            9 => format!("{} == null", self.var()),
            10 => "n % 2 == 0".to_string(),
            11 => format!("{a} < {b}"),
            12 => format!("{a} >= {b}"),
            _ => format!("{a} <= {b}"),
        }
    }

    /// Two to four statements, or fewer where the function has no more.
    fn some(&mut self, deep: u64) -> String {
        let n = 1 + self.rng.below(3);
        let all: Vec<String> = (0..n).map(|_| self.step(deep + 1)).collect();
        all.join("\n")
    }

    fn step(&mut self, deep: u64) -> String {
        self.left = self.left.saturating_sub(1);
        let nests = deep < 3 && self.left > 0;
        let to = self.var();
        match self.rng.below(100) {
            0..=29 if self.numbers => format!("{to} = {}", self.reckoned()),
            30..=35 if self.numbers => {
                let by = self.one_of(&["+", "-", "*"]);
                format!("{to} {by}= {}", self.value())
            }
            0..=9 => format!("{to} = {}", self.value()),
            10..=14 => format!("{to} = {} or {}", self.value(), self.value()),
            15..=18 => format!("{to} = {} and {}", self.value(), self.value()),
            19..=22 => format!("{to} = not {}", self.value()),
            // Of one kind, as far as the question in front of it says.
            23..=29 => {
                let v = self.var();
                let (kind, does) = match self.rng.below(5) {
                    0 => ("int", format!("{to} = {v} + 1")),
                    1 => ("float", format!("{to} = {v} * 2")),
                    2 => ("string", format!("{to} = {v} + \"!\"")),
                    3 => ("list", format!("{to} = len({v})")),
                    _ => ("map", format!("{to} = {v}.n")),
                };
                format!("if type_of({v}) == \"{kind}\" {{\n{does}\n}}")
            }
            30..=35 => format!("{to} = [{}, {}]", self.value(), self.value()),
            36..=39 => format!("{to} = \"${{{}}}\"", self.var()),
            40..=46 => format!("{to} = {}", self.value()),
            47..=52 => format!("{to} = {} == {}", self.value(), self.value()),
            53..=56 => format!("own[{}] = {}", self.one_of(&["0", "1", "-1"]), self.value()),
            57 | 58 => format!("own.push({})", self.value()),
            59 | 60 => format!("{to} = own[n % 3]"),
            61 | 62 => format!("s = s + \"${{{}}},\"", self.value()),
            63 => {
                let at = match self.numbers {
                    true => self.one_of(&["m.n", "m.k", "m.l[0]"]),
                    false => self.one_of(&["m.n", "m.t", "m.k", "m.l[0]", "m[\"n\"]"]),
                };
                format!("{at} = {}", self.value())
            }
            64 | 65 => format!("last = {}", self.value()),
            66 | 67 => format!("seen[\"${{{}}}\"] = {}", self.var(), self.value()),
            68 | 69 if self.numbers => format!("sum = {}", self.value()),
            70..=77 if nests => {
                let condition = self.condition();
                format!("if {condition} {{\n{}\n}}", self.some(deep))
            }
            78..=84 if nests => {
                let condition = self.condition();
                let (yes, no) = (self.some(deep), self.some(deep));
                format!("if {condition} {{\n{yes}\n}} else {{\n{no}\n}}")
            }
            85..=90 if nests => {
                let times = 1 + self.rng.below(4);
                format!("for i{deep} in 0..{times} {{\n{}\n}}", self.some(deep))
            }
            91..=95 if nests => {
                let of = self.one_of(&["l", "own.slice(0, 3)", "[a, b, n]"]);
                format!(
                    "for e{deep} in {of} {{\n{to} = e{deep}\n{}\n}}",
                    self.some(deep)
                )
            }
            96 if deep > 0 => format!("if {} {{\nsnuff {to}\n}}", self.condition()),
            _ => format!("{to} = {}", self.value()),
        }
    }
}
