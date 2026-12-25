// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs whose loops call small functions on lists, maps and texts.
//!
//! Such a function cannot be begun again: it wrote a field, or pushed an
//! element. So where machine code of one stops in the middle, the bytecode goes
//! on there, in a frame that is made for it
//! (`crates/cig-codegen/src/splice.rs`; cig-script's decision 0018). What the
//! programs look for is a frame that is not what a call would have made: a
//! register that was not written back, an error at another line or caught by
//! another `try`, a step counted twice, a value that is not what it was.
//!
//! So the functions read and write what they are given in every way there is,
//! return early or late, call one another and themselves, and fail in the
//! middle: at an index past the end, a field that is not there, a value that is
//! not a number. The loops hand them lists and maps that change under them, now
//! and then into something else, and print what is left. Errors are caught
//! inside the loop, outside of it, or by nobody.
//!
//! `DIFF_PLACED_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`,
//! shrunk like `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::{words, Case, Run, Step};
use std::collections::BTreeMap;

/// The statements of program `seed`: dropping any of the last ones leaves a
/// program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x0F1A_5CED),
        functions: Vec::new(),
        locals: 0,
    };
    let mut out = Vec::new();
    for _ in 0..3 + g.rng.below(4) {
        out.push(g.function());
    }
    for k in 0..1 + g.rng.below(2) {
        let caught = g.rng.chance(40);
        out.push(g.work(&format!("work{k}"), caught));
        for _ in 0..1 + g.rng.below(3) {
            let (l, m, n) = (g.list(), g.map(), 1 + g.rng.below(30));
            out.push(format!(
                "try {{\nexhale work{k}({l}, {m}, {n})\n}} ashtray e {{\nexhale \"work{k}\", e.kind, e.message, e.line\n}}"
            ));
        }
    }
    if g.rng.chance(50) {
        let (l, m) = (g.list(), g.map());
        out.push(format!("roll l = {l}"));
        out.push(format!("roll m = {m}"));
        out.extend(HELD.map(str::to_string));
        let n = 1 + g.rng.below(25);
        out.push(g.turns(&n.to_string(), true));
        out.push(LEFT.to_string());
        // And once more with nobody to catch what is raised.
        if g.rng.chance(30) {
            out.push(g.turns(&n.to_string(), false));
            out.push(LEFT.to_string());
        }
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    case(format!("placed-random/{seed}"), stmts)
}

/// A program as the case `script`.
pub(super) fn case(script: String, stmts: &[String]) -> Case {
    Case {
        script,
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

/// What a loop holds beside `l`, `m` and its number.
pub(super) const HELD: [&str; 4] = [
    "roll t = 0",
    "roll s = \"\"",
    "roll g = [[1, 2], [3, 4], [5, 6]]",
    "roll v = null",
];

/// What is left of it.
const LEFT: &str = "exhale t, s, g, v, l, m";

/// What a value is, as far as a function's text says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    /// A list of numbers, most often.
    List,
    /// A map with the fields `a`, `b`, `l` and `s`, most often.
    Map,
    /// A list of lists.
    Grid,
    Number,
    Text,
    /// Whatever it is.
    Any,
}

pub(super) struct Function {
    name: String,
    takes: Vec<Kind>,
    gives: Kind,
}

pub(super) struct Gen {
    pub(super) rng: Rng,
    pub(super) functions: Vec<Function>,
    pub(super) locals: u32,
}

/// The names in reach, each with what it is.
pub(super) type Names = Vec<(String, Kind)>;

impl Gen {
    pub(super) fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    pub(super) fn number_text(&mut self) -> String {
        match self.rng.below(14) {
            0..=8 => self.rng.below(8).to_string(),
            9 | 10 => self.one_of(&["0.5", "1.25", "(-2.0)"]).to_string(),
            11 => "(-1)".to_string(),
            _ => self
                .one_of(&["9223372036854775807", "0.0", "1e308"])
                .to_string(),
        }
    }

    /// A list as a program is given it: numbers, and now and then another kind.
    pub(super) fn list(&mut self) -> String {
        let n = 1 + self.rng.below(6);
        let odd = self.rng.chance(25);
        let items: Vec<String> = (0..n)
            .map(|at| match odd && at + 1 == n {
                true => self
                    .one_of(&["\"x\"", "null", "[1]", "{a: 1}", "true"])
                    .to_string(),
                false => self.number_text(),
            })
            .collect();
        format!("[{}]", items.join(", "))
    }

    /// A map as a program is given it: its fields in one order or another, and
    /// now and then without one.
    pub(super) fn map(&mut self) -> String {
        let a = self.number_text();
        let b = self.number_text();
        let l = self.list();
        match self.rng.below(8) {
            0 => format!("{{b: {b}, a: {a}, s: \"m\", l: {l}}}"),
            1 => format!("{{a: {a}, l: {l}, s: \"\"}}"),
            2 => format!("{{a: {a}, b: \"b\", l: {l}, s: \"q\"}}"),
            _ => format!("{{a: {a}, b: {b}, l: {l}, s: \"k\"}}"),
        }
    }

    /// A name of `kind` in reach, or one of any.
    pub(super) fn name(&mut self, names: &Names, kind: Kind) -> Option<String> {
        let these: Vec<&String> = names
            .iter()
            .filter(|(_, k)| *k == kind)
            .map(|(name, _)| name)
            .collect();
        let n = these.len() as u64;
        (n > 0).then(|| these[self.rng.below(n) as usize].clone())
    }

    /// An int: the loop's number where there is one, or a small one.
    pub(super) fn whole(&mut self, names: &Names) -> String {
        let turn = names.iter().any(|(name, _)| name == "i");
        match turn && self.rng.chance(60) {
            true => "i".to_string(),
            false => self.rng.below(5).to_string(),
        }
    }

    /// An index into the list `l`: inside it, or as it comes.
    fn index(&mut self, names: &Names, l: &str) -> String {
        let n = self.number(names, 0);
        match self.rng.below(10) {
            0..=3 => {
                let i = self.name(names, Kind::Number).unwrap_or(n);
                format!("{i} % {l}.len()")
            }
            4..=6 => format!("{} % {l}.len()", self.whole(names)),
            7 => "0".to_string(),
            _ => n,
        }
    }

    fn number(&mut self, names: &Names, depth: u32) -> String {
        let d = depth.saturating_sub(1);
        let own = self.name(names, Kind::Number);
        match self.rng.below(16) {
            0 | 1 => self.number_text(),
            2..=5 if depth > 0 => {
                let op = self.one_of(&["+", "-", "*", "%", "/"]);
                format!("({} {op} {})", self.number(names, d), self.number(names, d))
            }
            6 | 7 => match self.name(names, Kind::Map) {
                Some(m) => format!("{m}.{}", self.one_of(&["a", "b", "a", "b", "l.len()"])),
                None => self.number_text(),
            },
            8 | 9 => match self.name(names, Kind::List) {
                Some(l) => {
                    let i = self.index(names, &l);
                    format!("{l}[{i}]")
                }
                None => self.number_text(),
            },
            10 => match self.name(names, Kind::Grid) {
                Some(g) => format!("{g}[{} % 3][{} % 2]", self.number(names, 0), {
                    self.number(names, 0)
                }),
                None => self.number_text(),
            },
            11 | 12 if depth > 0 => self
                .call(Kind::Number, names, d)
                .unwrap_or_else(|| self.number_text()),
            _ => own.unwrap_or_else(|| self.number_text()),
        }
    }

    pub(super) fn truth(&mut self, names: &Names, depth: u32) -> String {
        let d = depth.saturating_sub(1);
        match self.rng.below(10) {
            0..=5 => {
                let op = self.one_of(&["<", "<=", ">", "==", "!="]);
                format!("{} {op} {}", self.number(names, d), self.number(names, d))
            }
            6 => match self.name(names, Kind::Map) {
                Some(m) => format!("{m}.has(\"{}\")", self.one_of(&["a", "b", "z"])),
                None => format!("{} > 2", self.number(names, d)),
            },
            7 => match self.name(names, Kind::Any) {
                Some(v) => format!("{v} == {}", self.one_of(&["null", "0", "\"k\""])),
                None => format!("{} == 1", self.number(names, d)),
            },
            8 if depth > 0 => format!("({}) and ({})", self.truth(names, d), self.truth(names, d)),
            _ => format!("not ({} < 3)", self.number(names, d)),
        }
    }

    /// A value of `kind`.
    pub(super) fn value(&mut self, kind: Kind, names: &Names, depth: u32) -> String {
        let d = depth.saturating_sub(1);
        let own = self.name(names, kind);
        if depth > 0 && self.rng.chance(20) {
            if let Some(call) = self.call(kind, names, d) {
                return call;
            }
        }
        match kind {
            Kind::Number => self.number(names, depth),
            Kind::List => match (self.rng.below(6), own) {
                (0 | 1, _) => format!("[{}, {}]", self.number(names, d), self.number(names, d)),
                (2, Some(l)) => format!("{l}.slice(0, {})", 1 + self.rng.below(3)),
                (_, Some(l)) => l,
                (_, None) => match self.name(names, Kind::Map) {
                    Some(m) => format!("{m}.l"),
                    None => "[1, 2, 3]".to_string(),
                },
            },
            Kind::Map => match (self.rng.below(5), own) {
                (1.., Some(m)) => m,
                _ => format!(
                    "{{a: {}, b: {}, l: [0], s: \"n\"}}",
                    self.number(names, d),
                    self.number(names, d)
                ),
            },
            Kind::Grid => own.unwrap_or_else(|| "[[1, 2], [3, 4], [5, 6]]".to_string()),
            Kind::Text => match (self.rng.below(5), own) {
                (0 | 1, _) => format!("\"<${{{}}}>\"", self.number(names, d)),
                (2, Some(s)) => format!("{s}.upper()"),
                (3, Some(s)) => format!("({s} + \"+\")"),
                (_, Some(s)) => s,
                (_, None) => "\"t\"".to_string(),
            },
            Kind::Any => match self.rng.below(9) {
                0 => "null".to_string(),
                1 => self.truth(names, d),
                2 => match self.name(names, Kind::List) {
                    Some(l) => {
                        let i = self.index(names, &l);
                        format!("{l}[{i}]")
                    }
                    None => "true".to_string(),
                },
                3 => self.value(Kind::List, names, d),
                4 => self.value(Kind::Map, names, d),
                5 => self.value(Kind::Text, names, d),
                6 => match own {
                    Some(v) => v,
                    None => self.number(names, d),
                },
                _ => self.number(names, d),
            },
        }
    }

    /// A call of a function that gives `kind`, where there is one: with
    /// arguments of the kinds it takes, or now and then another.
    fn call(&mut self, kind: Kind, names: &Names, depth: u32) -> Option<String> {
        let these: Vec<usize> = (0..self.functions.len())
            .filter(|f| self.functions[*f].gives == kind)
            .collect();
        let at = *these.get(self.rng.below(these.len() as u64) as usize)?;
        Some(self.call_of(at, names, depth))
    }

    pub(super) fn call_of(&mut self, at: usize, names: &Names, depth: u32) -> String {
        let (name, takes) = {
            let f = &self.functions[at];
            (f.name.clone(), f.takes.clone())
        };
        let args: Vec<String> = takes
            .iter()
            .map(|kind| match (self.rng.below(25), kind) {
                (0, _) => self.value(Kind::Any, names, depth),
                // A number is an index as often as not.
                (1..=13, Kind::Number) => self.whole(names),
                _ => self.value(*kind, names, depth),
            })
            .collect();
        format!("{name}({})", args.join(", "))
    }

    /// A small function, which may call the ones before it and itself.
    pub(super) fn function(&mut self) -> String {
        const KINDS: [Kind; 8] = [
            Kind::List,
            Kind::List,
            Kind::Map,
            Kind::Map,
            Kind::Grid,
            Kind::Number,
            Kind::Number,
            Kind::Text,
        ];
        let name = format!("f{}", self.functions.len() + 1);
        let arity = 1 + self.rng.below(3) as usize;
        let takes: Vec<Kind> = (0..arity)
            .map(|_| KINDS[self.rng.below(KINDS.len() as u64) as usize])
            .collect();
        let gives = match self.rng.below(12) {
            0..=4 => Kind::Number,
            5 | 6 => Kind::List,
            7 => Kind::Map,
            8 => Kind::Text,
            _ => Kind::Any,
        };
        let mut names: Names = takes
            .iter()
            .enumerate()
            .map(|(p, kind)| (format!("p{p}"), *kind))
            .collect();
        let params: Vec<String> = names.iter().map(|(name, _)| name.clone()).collect();
        let mut lines = Vec::new();
        for _ in 0..1 + self.rng.below(4) {
            lines.push(self.step(&mut names, gives));
        }
        // One that calls itself does so a few times at the most: by a number it
        // takes, which gets smaller.
        let number = takes.iter().position(|kind| *kind == Kind::Number);
        let itself = number.filter(|_| self.rng.chance(25));
        if let Some(p) = itself {
            let args: Vec<String> = (0..arity)
                .map(|at| match at == p {
                    true => format!("p{p} - 1"),
                    false => format!("p{at}"),
                })
                .collect();
            let (low, high) = (format!("p{p} > 0"), format!("p{p} < 5"));
            lines.push(format!(
                "if {low} and {high} {{\nsnuff {name}({})\n}}",
                args.join(", ")
            ));
        }
        lines.push(match self.rng.below(8) {
            // Nothing given is null.
            0 => String::new(),
            _ => format!("snuff {}", self.value(gives, &names, 2)),
        });
        self.functions.push(Function {
            name: name.clone(),
            takes,
            gives,
        });
        format!(
            "pull {name}({}) {{\n{}\n}}",
            params.join(", "),
            lines.join("\n")
        )
    }

    /// A statement of a small function.
    pub(super) fn step(&mut self, names: &mut Names, gives: Kind) -> String {
        match self.rng.below(16) {
            0..=2 => {
                self.locals += 1;
                let l = format!("v{}", self.locals);
                let kind = match self.rng.below(5) {
                    0 => Kind::List,
                    1 => Kind::Any,
                    2 => Kind::Text,
                    _ => Kind::Number,
                };
                let line = format!("roll {l} = {}", self.value(kind, names, 1));
                names.push((l, kind));
                line
            }
            3..=5 => {
                let line = format!("snuff {}", self.value(gives, names, 1));
                format!("if {} {{\n{line}\n}}", self.truth(names, 1))
            }
            _ => self.change(names, 1),
        }
    }

    /// A statement that changes something.
    pub(super) fn change(&mut self, names: &Names, depth: u32) -> String {
        let list = self.name(names, Kind::List);
        let map = self.name(names, Kind::Map);
        let by = self.number(names, depth);
        match (self.rng.below(12), list, map) {
            (0 | 1, Some(l), _) => {
                let i = self.index(names, &l);
                format!("{l}[{i}] = {by}")
            }
            (2, Some(l), _) => format!("{l}.push({by})"),
            (3, Some(l), _) => {
                let i = self.index(names, &l);
                format!("{l}[{i}] += {by}")
            }
            (4 | 5, _, Some(m)) => format!("{m}.{} = {by}", self.one_of(&["a", "b"])),
            (6 | 7, _, Some(m)) => format!("{m}.{} += {by}", self.one_of(&["a", "b"])),
            (8, _, Some(m)) => format!("{m}.l.push({by})"),
            (9, _, Some(m)) => {
                let key = self.one_of(&["a", "z", "s", "l"]);
                let value = self.value(Kind::Any, names, depth);
                format!("{m}[\"{key}\"] = {value}")
            }
            (10, _, Some(m)) => format!("{m}.s = {m}.s + \"${{{by}}}\""),
            _ => match self.name(names, Kind::Grid) {
                Some(g) => format!("{g}[{} % 3][1] = {by}", self.number(names, 0)),
                None => format!("exhale {by}"),
            },
        }
    }

    /// A function that takes a list, a map and a number of turns, and calls
    /// the small ones in its loops.
    fn work(&mut self, name: &str, caught: bool) -> String {
        format!(
            "pull {name}(l, m, n) {{\n{}\n{}\nsnuff [t, s, g, v, l, m]\n}}",
            HELD.join("\n"),
            self.turns("n", caught)
        )
    }

    /// A loop of `n` turns over what [`HELD`] declares, `l` and `m`; with
    /// `caught`, what a turn raises is caught in it.
    fn turns(&mut self, n: &str, caught: bool) -> String {
        let mut lines = vec![format!("for i in 0..{n} {{")];
        if caught {
            lines.push("try {".to_string());
        }
        for _ in 0..2 + self.rng.below(4) {
            lines.push(self.statement(1));
        }
        if caught {
            lines.push("} ashtray e {\nexhale i, e.message, e.line\n}".to_string());
        }
        lines.push("}".to_string());
        lines.join("\n")
    }

    /// A statement of a loop, most often around a call.
    fn statement(&mut self, depth: u32) -> String {
        let names: Names = [
            ("l", Kind::List),
            ("m", Kind::Map),
            ("g", Kind::Grid),
            ("i", Kind::Number),
            ("t", Kind::Number),
            ("s", Kind::Text),
            ("v", Kind::Any),
        ]
        .map(|(name, kind)| (name.to_string(), kind))
        .to_vec();
        let at = self.rng.below(self.functions.len() as u64) as usize;
        let gives = self.functions[at].gives;
        let call = self.call_of(at, &names, 1);
        match self.rng.below(20) {
            0..=9 => match gives {
                Kind::Number => format!("t = {call}"),
                Kind::List => format!("l = {call}"),
                Kind::Map => format!("m = {call}"),
                Kind::Text => format!("s = {call}"),
                Kind::Grid | Kind::Any => format!("v = {call}"),
            },
            // Its result is nobody's.
            10 | 11 => call,
            12 => format!("exhale {call}"),
            13 if gives == Kind::Number => format!("if {call} > 2 {{\nt = t + 1\n}}"),
            13 | 14 => format!("v = [{call}, i]"),
            15 if depth > 0 => format!(
                "for j in 0..{} {{\n{}\n{}\n}}",
                1 + self.rng.below(4),
                self.statement(depth - 1),
                self.change(&names, 0)
            ),
            // What had one type has another from here on.
            16 => {
                let (turn, name) = (self.rng.below(20), self.one_of(&["t", "l", "m", "v"]));
                let other = match name {
                    "l" => self.list(),
                    "m" => self.map(),
                    _ => self
                        .one_of(&["0.5", "7", "null", "\"o\"", "[2]"])
                        .to_string(),
                };
                format!("if i == {turn} {{\n{name} = {other}\n}}")
            }
            17 => format!(
                "if {} {{\n{}\n}}",
                self.truth(&names, 1),
                self.one_of(&["break", "continue"])
            ),
            _ => self.change(&names, 1),
        }
    }
}
