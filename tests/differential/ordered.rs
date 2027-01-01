// SPDX-FileCopyrightText: 2027 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs that compare the same things again.
//!
//! `if a == b { .. } if a < b { .. } if a > b { .. }` are three questions about two values, and the
//! first answer says of which kind they are. Machine code sends two ints and two floats ways of their
//! own through such comparisons, and nobody is asked twice (cig-compile's decision 0060). Nor is a way
//! that brings the number which the next comparison is about, as out of a function that gives -1, 0 or 1.
//!
//! The values are ints, floats, and the ones that are the same as another of the other kind; seldom a
//! text, a bool, a null, a list, or something that is in no order. Between two comparisons a side may
//! become another value or one of another kind, get another name, change places with the other, be a
//! field that a call writes, or a variable that functions share. What the small functions give is
//! compared again behind them. And a loop keeps one of many: each is held against the one that it has
//! so far, which mostly stays.
//!
//! `DIFF_ORDERED_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// What is compared, as a script writes it. The first ones are numbers.
const VALUES: &str = "[0, 1, 2, 3, -1, 1.5, 0.5, 2.0, -0.0, 1.0, 9007199254740993, 9007199254740992.0, \"a\", \"\", null, true, [1], nan]";
const NUMBERS: u64 = 12;
const ALL: u64 = 18;

/// The comparisons.
const HOW: [&str; 6] = ["==", "!=", "<", "<=", ">", ">="];

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x0D_E2ED),
        functions: 0,
        names: 0,
    };
    let mut out = vec![
        "stick nan = 1e308 * 10.0 - 1e308 * 10.0".to_string(),
        "pull sets(o, x) {\no.x = x\no.n += 1\nsnuff o.n\n}".to_string(),
    ];
    for _ in 0..2 + g.rng.below(3) {
        out.push(g.order());
    }
    out.push(format!("stick values = {VALUES}"));
    for k in 0..1 + g.rng.below(2) {
        out.push(g.work(k));
        // Mostly numbers, and in some programs nothing else.
        let of = if g.rng.chance(40) { NUMBERS } else { ALL };
        let (by, on) = (1 + 2 * g.rng.below(4), g.rng.below(of));
        out.push(format!(
            "for turn in 0..{} {{\n\
             stick a = values[turn % {of}]\n\
             stick b = values[(turn * {by} + {on}) % {of}]\n\
             stick o = {{x: a, y: b, n: turn % 3}}\n\
             try {{ exhale work_{k}(a, b, o, [b, a, values[turn % {NUMBERS}], turn]) }} ashtray e {{ exhale e.message }}\n\
             exhale o\n\
             }}",
            18 + g.rng.below(19)
        ));
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("ordered-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// How many functions there are that put two values in order.
    functions: u64,
    /// How many names have been given so far.
    names: u64,
}

impl Gen {
    fn one<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.rng.below(all.len() as u64) as usize]
    }

    /// A comparison of these two, either way round.
    fn compares(&mut self, x: &str, y: &str) -> String {
        let how = self.one(&HOW);
        match self.rng.chance(70) {
            true => format!("{x} {how} {y}"),
            false => format!("{y} {how} {x}"),
        }
    }

    /// What is done to one of two values, so that the next comparison is of something else.
    fn changes(&mut self, x: &str, y: &str) -> String {
        match self.rng.below(12) {
            0 | 1 => format!("{x} = {x} + 1"),
            2 => format!("{x} = {x} * 0.5"),
            3 => format!("{x} = {y}"),
            4 => format!("{x} = {}", self.one(&["0", "1.5", "\"b\"", "null", "2"])),
            5 => {
                self.names += 1;
                let t = format!("t{}", self.names);
                format!("stick {t} = {x}\n{x} = {y}\n{y} = {t}")
            }
            6 => format!("{y} = {y} - {x}"),
            _ => String::new(),
        }
    }

    /// Some comparisons of the same two, one behind another or one in another. `gives` says what stands
    /// where one of them leads.
    fn chain(
        &mut self,
        (x, y): (&str, &str),
        deep: u64,
        gives: &mut dyn FnMut(&mut Gen) -> String,
    ) -> String {
        let mut out = Vec::new();
        for _ in 0..1 + self.rng.below(4) {
            let is = self.compares(x, y);
            let is = match self.rng.below(10) {
                0 => format!("{is} or {}", self.compares(x, y)),
                1 => format!("{is} and {}", self.compares(x, y)),
                2 => format!("not ({is})"),
                _ => is,
            };
            let then = match self.rng.below(6) {
                0 if deep < 2 => self.chain((x, y), deep + 1, gives),
                1 => self.changes(x, y),
                _ => gives(self),
            };
            out.push(match self.rng.below(5) {
                0 => {
                    let other = match self.rng.chance(50) {
                        true => self.changes(x, y),
                        false => gives(self),
                    };
                    format!("if {is} {{\n{then}\n}} else {{\n{other}\n}}")
                }
                1 => {
                    let (more, other) = (self.compares(x, y), gives(self));
                    format!("if {is} {{\n{then}\n}} else if {more} {{\n{other}\n}}")
                }
                _ => format!("if {is} {{\n{then}\n}}"),
            });
            if self.rng.chance(30) {
                out.push(self.changes(x, y));
            }
        }
        out.join("\n")
    }

    /// A small function that says which of two comes first, in numbers.
    fn order(&mut self) -> String {
        let f = self.functions;
        self.functions += 1;
        let mut gives = |g: &mut Gen| {
            let n = g.one(&["-1", "0", "1", "0", "2", "1.0", "a", "null"]);
            format!("snuff {n}")
        };
        // The same two under other names, now and then.
        let (first, x) = match self.rng.below(4) {
            0 => ("roll c = a\n", "c"),
            _ => ("", "a"),
        };
        let chain = self.chain((x, "b"), 0, &mut gives);
        let last = self.one(&["0", "1", "-1", "b"]);
        format!("pull order_{f}(a, b) {{\n{first}{chain}\nsnuff {last}\n}}")
    }

    /// Two values that a step of a larger function compares.
    fn two(&mut self) -> (&'static str, &'static str) {
        let all = [
            ("x", "y"),
            ("x", "y"),
            ("x", "y"),
            ("o.x", "o.y"),
            ("o.x", "y"),
            ("l[0]", "l[1]"),
            ("x", "l[2]"),
            ("x", "x"),
            ("kept", "y"),
        ];
        all[self.rng.below(all.len() as u64) as usize]
    }

    /// What is done where an answer leads, in a larger function.
    fn deed(&mut self) -> String {
        match self.rng.below(8) {
            0..=3 => format!("said += {}", 1 + self.rng.below(9)),
            4 => "sets(o, y)".to_string(),
            5 => "keeps(x)".to_string(),
            6 => "l[1] = x".to_string(),
            _ => "said = said * 2".to_string(),
        }
    }

    /// One of many is kept, the largest or whichever it is, and on most turns it stays.
    fn keeps_one(&mut self) -> String {
        self.names += 1;
        let m = format!("m{}", self.names);
        let from = self.one(&["x", "y", "l[0]", "l[2]", "0", "1.5", "null"]);
        let many = self.one(&[
            "l",
            "l",
            "[x, y, l[2], 2.5, 1, x]",
            "[l[2], 1, 0.5, y, 2.0]",
        ]);
        let (is, gets) = (
            self.compares("v", &m),
            self.one(&["v", "v", "v", "y", "v + 1"]),
        );
        let other = match self.rng.below(4) {
            0 => {
                let (more, does) = (self.compares("v", "y"), self.deed());
                format!(" else if {more} {{ {does} }}")
            }
            1 => format!(" else {{ {} }}", self.deed()),
            _ => String::new(),
        };
        let behind = self.one(&["x = ", "y = ", "l[1] = ", "kept = "]);
        format!("roll {m} = {from}\nfor v in {many} {{\nif {is} {{ {m} = {gets} }}{other}\n}}\n{behind}{m}")
    }

    fn step(&mut self) -> String {
        match self.rng.below(10) {
            // What a small function gives is asked for behind its call.
            0..=3 => {
                let (f, (x, y)) = (self.rng.below(self.functions), self.two());
                self.names += 1;
                let is = format!("is{}", self.names);
                let n = self.one(&["0", "1", "-1", "0", "2", "0.0"]);
                let (one, other) = (self.compares(&is, n), self.compares(&is, "1"));
                let (yes, no) = (self.deed(), self.deed());
                format!(
                    "stick {is} = order_{f}({x}, {y})\nif {one} {{\n{yes}\n}} else if {other} {{\n{no}\n}}"
                )
            }
            4 => {
                let (f, (x, y)) = (self.rng.below(self.functions), self.two());
                let is = self.compares(&format!("order_{f}({x}, {y})"), "0");
                let yes = self.deed();
                format!("if {is} {{\n{yes}\n}}")
            }
            5 | 6 => self.keeps_one(),
            _ => {
                let of = self.two();
                // (An item and a field are given other values, and nobody changes places there.)
                let mut gives = |g: &mut Gen| g.deed();
                self.chain(of, 1, &mut gives)
            }
        }
    }

    /// A function with a loop whose turns compare, each with what the last one left.
    fn work(&mut self, number: u64) -> String {
        let steps = |g: &mut Gen, least: u64, most: u64| {
            let n = least + g.rng.below(most - least + 1);
            let all: Vec<String> = (0..n).map(|_| g.step()).collect();
            all.join("\n")
        };
        let (before, body, behind) = (steps(self, 0, 1), steps(self, 1, 3), steps(self, 0, 1));
        let next = self.one(&["x = l[i % 4]", "y = l[(i + 1) % 4]", "x = x + 1", "x = y"]);
        format!(
            "pull work_{number}(a, b, o, l) {{\nroll said = 0\nroll x = a\nroll y = b\nroll kept = a\n\
             pull keeps(v) {{ kept = v }}\n{before}\nfor i in 0..{} {{\n{body}\n{next}\n}}\n{behind}\n\
             snuff [said, x, y, kept, l]\n}}",
            2 + self.rng.below(4)
        )
    }
}
