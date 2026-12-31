// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs that ask one thing after the other.
//!
//! `if a and (b or not c)` asks again for what it was just told, and so does a small function that
//! gives a bool to an `if`, a `while` or another function. Machine code goes on where the answer
//! leads (cig-compile's decision 0055). Each way there makes for itself what stands in front of the
//! question, and takes its own steps.
//!
//! What is asked about is a variable, an item, a field or what a function gives: a bool, a number, a
//! null, a text, a list. Most of all it's which character a text is, by several in a row, and the
//! text may be empty, longer, of two bytes a character, or no text. An answer is kept in a variable
//! now and then, printed, and asked again behind something that changes what it was about. A part of a
//! condition may raise, or change a field that the next part reads.
//!
//! `DIFF_TOLD_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// Characters that a script asks for, as it writes them.
const LETTERS: [&str; 9] = [
    "\" \"", "\"\\t\"", "\"\\n\"", "\"a\"", "\"b\"", "\"0\"", "\"é\"", "\"\"", "\"ab\"",
];

/// What the variables and fields have at the beginning of a turn, by its number.
const VALUES: &str = "[\" \", \"a\", \"b\", \"\\t\", \"\\n\", \"0\", \"é\", \"\", \"ab\", null, 0, 1, true, false, 1.5, [], [1], \"語\"]";

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x701D_0A5E),
        functions: 0,
        kept: 0,
    };
    let mut out = vec![
        "pull notes(o, is) {\no.asked += 1\nsnuff is\n}".to_string(),
        "pull next(o) {\no.at += 1\no.c = o.all[o.at % o.all.len()]\nsnuff o.at\n}".to_string(),
    ];
    for _ in 0..2 + g.rng.below(3) {
        out.push(g.predicate());
    }
    out.push(format!("stick values = {VALUES}"));
    for k in 0..1 + g.rng.below(2) {
        out.push(g.work(k));
        out.push(format!(
            "for turn in 0..{} {{\n\
             stick o = {{c: values[turn % 18], d: values[(turn * 5 + 1) % 18], n: turn % 4, is: turn % 3 == 0, all: \"a \\tb\\né0\", at: turn, asked: 0}}\n\
             try {{ exhale work_{k}(o, [values[(turn * 7) % 18], turn, \"a\"], turn % 3 == 1, turn % 5) }} ashtray e {{ exhale e.message }}\n\
             exhale o\n\
             }}",
            20 + g.rng.below(17)
        ));
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("told-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// How many functions there are that say yes or no.
    functions: u64,
    /// How many answers have a variable so far.
    kept: u64,
}

impl Gen {
    fn one<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.rng.below(all.len() as u64) as usize]
    }

    /// What is held against a character: mostly the same one all through a condition.
    fn text(&mut self) -> &'static str {
        self.one(&["o.c", "o.c", "o.c", "o.d", "l[0]", "l[2]", "c"])
    }

    /// One question, of no more parts.
    fn question(&mut self, text: &str, deep: u64) -> String {
        match self.rng.below(24) {
            0..=8 => {
                let letter = self.one(&LETTERS);
                match self.rng.chance(50) {
                    true => format!("{letter} == {text}"),
                    false => format!("{text} == {letter}"),
                }
            }
            9 | 10 => format!("{text} != {}", self.one(&LETTERS)),
            11 | 12 => self.one(&["b", "not b", "o.is", "not o.is"]).to_string(),
            13 | 14 => self
                .one(&["n > 1", "n == 2", "o.n < 3", "o.n == n", "n >= 0"])
                .to_string(),
            15 => format!("{} == null", self.text()),
            16 => format!("notes(o, {})", self.one(&["b", "o.is", "n > 1"])),
            17 => "next(o) % 2 == 0".to_string(),
            18 => self.text().to_string(),
            19 => "l.len() > 2".to_string(),
            20 => "o.c < \"b\"".to_string(),
            _ if self.functions > 0 && deep < 3 => {
                let f = self.rng.below(self.functions);
                let text = self.text();
                format!(
                    "says_{f}(o, l, {text}, {}, n)",
                    self.one(&["b", "o.is", "not b"])
                )
            }
            _ => "true".to_string(),
        }
    }

    /// A condition of several.
    fn condition(&mut self, text: &str, deep: u64) -> String {
        let n = 1 + self.rng.below(5);
        let all: Vec<String> = (0..n)
            .map(|_| match self.rng.below(8) {
                0 if deep < 2 => format!("({})", self.condition(text, deep + 1)),
                1 if deep < 2 => format!("not ({})", self.condition(text, deep + 1)),
                _ => self.question(text, deep),
            })
            .collect();
        let by = match self.rng.below(3) {
            0 => " and ",
            _ => " or ",
        };
        all.join(by)
    }

    /// A small function that says yes or no, which a caller has in place.
    fn predicate(&mut self) -> String {
        let text = self.text();
        let is = self.condition(text, 1);
        let f = self.functions;
        self.functions += 1;
        let body = match self.rng.below(5) {
            0 => format!("if {is} {{ snuff true }}\nsnuff {}", self.question(text, 3)),
            1 => format!("if n == 3 {{ snuff null }}\nsnuff {is}"),
            2 => format!("stick is = {is}\nsnuff not is"),
            _ => format!("snuff {is}"),
        };
        format!("pull says_{f}(o, l, c, b, n) {{\n{body}\n}}")
    }

    /// What is done where an answer leads.
    fn deed(&mut self, deep: u64) -> String {
        match self.rng.below(12) {
            0..=2 => format!("said += {}", 1 + self.rng.below(9)),
            3 => "next(o)".to_string(),
            4 => format!("o.c = {}", self.one(&LETTERS)),
            5 => "o.is = not o.is".to_string(),
            6 => "c = o.d".to_string(),
            7 => "said += o.n".to_string(),
            8 => "cough \"told\"".to_string(),
            9 => "l[0] = o.c".to_string(),
            _ if deep < 3 => self.step(deep + 1),
            _ => "said += 1".to_string(),
        }
    }

    fn step(&mut self, deep: u64) -> String {
        let text = self.text();
        let is = self.condition(text, 0);
        let yes = self.deed(deep);
        match self.rng.below(12) {
            0..=3 => format!("if {is} {{\n{yes}\n}}"),
            4 | 5 => {
                let no = self.deed(deep);
                format!("if {is} {{\n{yes}\n}} else {{\n{no}\n}}")
            }
            6 | 7 => {
                self.kept += 1;
                let kept = format!("is{}", self.kept);
                let no = self.deed(deep);
                let more = self.question(text, 2);
                format!(
                    "stick {kept} = {is}\n{no}\nif {kept} or {more} {{\n{yes}\n}}\nsaid += len(str({kept}))"
                )
            }
            8 => format!(
                "if {is} {{\n{yes}\n}} else if {} {{\nsaid -= 1\n}}",
                self.condition(text, 1)
            ),
            9 | 10 if deep < 2 => {
                self.kept += 1;
                let left = format!("left{}", self.kept);
                format!("roll {left} = 6\nwhile {left} > 0 and ({is}) {{\n{left} -= 1\n{yes}\nnext(o)\n}}")
            }
            _ => format!("try {{\nif {is} {{\n{yes}\n}}\n}} ashtray {{\nsaid += 100\n}}"),
        }
    }

    /// A function with a loop whose turns ask.
    fn work(&mut self, number: u64) -> String {
        let mut steps = |least: u64, most: u64, deep: u64| {
            let n = least + self.rng.below(most - least + 1);
            let all: Vec<String> = (0..n).map(|_| self.step(deep)).collect();
            all.join("\n")
        };
        let (before, body, behind) = (steps(0, 1, 1), steps(1, 4, 1), steps(0, 2, 1));
        format!(
            "pull work_{number}(o, l, b, n) {{\nroll said = 0\nroll c = o.c\n{before}\nfor i in 0..n + 2 {{\nnext(o)\nc = o.c\n{body}\n}}\n{behind}\nsnuff [said, c, l]\n}}"
        )
    }
}
