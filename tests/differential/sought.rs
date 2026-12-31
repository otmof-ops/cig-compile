// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs that look for something in texts.
//!
//! Machine code looks for one character by itself, eight bytes at a time, and says how a text
//! begins and ends. A `replace` that finds nothing gives the very text it was given. So the
//! programs here do that to texts of every length about a few words, with characters that
//! take several bytes, and with the few that the code can't tell from a text's length. The
//! text is a variable's, an item's, a field's or one that was just made. What comes back is
//! written over it, kept beside it, made longer, or given to a function that does the same
//! again. So whoever has the old one, and whoever the new one, has to have a holder of his own.
//! And a text in quotes goes behind another one, which is made longer where it lies if nobody
//! else has it.
//!
//! In some programs what is called on is no text now and then, or what is to be put in is
//! none, and that error is caught.
//!
//! `DIFF_SOUGHT_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// What texts are made of, as a script writes it, and what is looked for. The first ones come
/// most often.
const OF: [&str; 18] = [
    "a",
    "b",
    ",",
    "&",
    " ",
    "<",
    "c",
    "=",
    "\\n",
    "\\\"",
    "é",
    "語",
    "~",
    "\\u{7f}",
    "\\u{2}",
    "\\u{1}",
    "\\u{0}",
    "\\u{2c2c}",
];

const CAUGHT: &str = "ashtray e {\nexhale e.kind, e.message, e.line\n}";

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x7E47_50C6),
        escapes: 0,
        works: 0,
        names: 0,
        errors: false,
    };
    g.errors = g.rng.chance(30);
    let mut out = Vec::new();
    for k in 0..1 + g.rng.below(3) {
        out.push(g.escape(k));
        g.escapes = k + 1;
    }
    // Now a text, now a list that has one, and now something that has no such method.
    let others = [
        "i",
        "null",
        "{replace: pack(a, b) => \"own\", contains: pack(a) => 7}",
    ];
    let other = match g.errors {
        true => others[g.rng.below(3) as usize],
        false => "[s, \",\"]",
    };
    out.push(format!(
        "pull any(i, s) {{\nif i % 7 == 3 {{\nsnuff {other}\n}}\nif i % 2 == 0 {{\nsnuff [s, \"a\"]\n}}\nsnuff s\n}}"
    ));
    out.push(
        "roll page = \"\"\npull adds(x) {\npage += x\nif len(page) > 90 {\npage = page.slice(0, 5)\n}\nsnuff page\n}"
            .to_string(),
    );
    for k in 0..1 + g.rng.below(3) {
        out.push(g.work(k));
        g.works = k + 1;
    }
    for _ in 0..3 + g.rng.below(4) {
        let one = g.at_the_top();
        out.push(one);
    }
    out.push("exhale repr(page)".to_string());
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("sought-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// How many functions of each sort there are.
    escapes: u64,
    works: u64,
    /// How many variables were declared in the loops so far.
    names: u64,
    /// Some calls are of what has no such method, or are given what they don't take.
    errors: bool,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    fn character(&mut self) -> &'static str {
        let n = OF.len() as u64;
        OF[self.rng.below(n).min(self.rng.below(n)) as usize]
    }

    fn some(&mut self, n: u64) -> String {
        (0..n).map(|_| self.character()).collect()
    }

    /// A text as it stands in a program.
    fn text(&mut self) -> String {
        let n = match self.rng.below(10) {
            0 => 0,
            1..=5 => self.rng.below(10),
            6..=8 => 7 + self.rng.below(12),
            _ => 20 + self.rng.below(25),
        };
        let text = format!("\"{}\"", self.some(n));
        match self.rng.below(25) {
            0 => format!("{text}.repeat(40)"),
            _ => text,
        }
    }

    /// What is looked for: one character most often.
    fn what(&mut self) -> String {
        let n = match self.rng.below(20) {
            0 => 0,
            1 | 2 => 2,
            3 => 3 + self.rng.below(8),
            4 => return "u".to_string(),
            _ => 1,
        };
        format!("\"{}\"", self.some(n))
    }

    /// What a text may begin or end with.
    fn edge(&mut self) -> String {
        let n = match self.rng.below(12) {
            0..=5 => 1,
            6..=8 => 2,
            9 => 3 + self.rng.below(8),
            10 => 0,
            _ => return "u".to_string(),
        };
        format!("\"{}\"", self.some(n))
    }

    /// What is put there.
    fn with(&mut self) -> String {
        match self.rng.below(12) {
            0 | 1 => "\"\"".to_string(),
            2 => "u".to_string(),
            3 if self.errors => self.one_of(&["i", "null", "l"]).to_string(),
            4 => "\"${i}\"".to_string(),
            5 | 6 => "\"&amp;\"".to_string(),
            _ => {
                let n = 1 + self.rng.below(3);
                format!("\"{}\"", self.some(n))
            }
        }
    }

    /// `.replace(what, with)`, now and then with another one behind it.
    fn replaced(&mut self) -> String {
        let one = format!(".replace({}, {})", self.what(), self.with());
        match self.rng.chance(35) {
            true => one + &self.replaced(),
            false => one,
        }
    }

    /// A text that a loop has.
    fn of(&mut self) -> &'static str {
        self.one_of(&[
            "s", "s", "s", "s", "u", "l[i % 3]", "m.name", "last", "(s + u)", "page",
        ])
    }

    /// A place that takes one.
    fn place(&mut self) -> &'static str {
        self.one_of(&["s", "s", "s", "u", "l[i % 3]", "m.name", "last"])
    }

    /// One statement of a loop. `s`, `u`, `last`, `m.name` and the items of `l` are texts, and
    /// `t` is a number.
    fn step(&mut self, deep: u64) -> String {
        let (of, to) = (self.of(), self.place());
        match self.rng.below(38) {
            0..=4 => format!("{to} = {of}{}", self.replaced()),
            5 | 6 => {
                self.names += 1;
                let x = format!("x{}", self.names);
                let after = self.one_of(&["s", "u", "last"]).to_string();
                format!(
                    "roll {x} = {of}{}\n{after} = {x}\n{x} += \"!\"\nt += len({x})",
                    self.replaced()
                )
            }
            7 | 8 => format!("{to} = esc{}({of})", self.rng.below(self.escapes)),
            9 => format!("if {of}.contains({}) {{\nt += 1\n}}", self.what()),
            10 | 11 => format!("t += {of}.find({})", self.what()),
            12 => format!("if {of}.starts_with({}) {{\nt += 3\n}}", self.edge()),
            13 => format!("if {of}.ends_with({}) {{\nt += 5\n}}", self.edge()),
            14 => format!("kept.push({of}{})", self.replaced()),
            15 => format!("{to} = {of}"),
            16 => format!("{to} = {}", self.text()),
            17 | 18 => self
                .one_of(&[
                    "s += u",
                    "s += \",\"",
                    "s = \"${s}${i}\"",
                    "u = \"${i}\" + u",
                    "last += s",
                ])
                .to_string(),
            19 => format!("l = l.map(esc{})", self.rng.below(self.escapes)),
            20 => format!("for x in l {{\nx = x{}\nt += len(x)\n}}", self.replaced()),
            21 => format!("t += {of}.count({}) + len({of}.split(\",\"))", self.what()),
            22 => format!("{to} = {of}.slice(i % 3)"),
            23 => format!("if any(i, {of}).contains({}) {{\nt += 7\n}}", self.what()),
            24 if self.errors => {
                let how = match self.rng.below(5) {
                    0..=2 => self.replaced(),
                    3 => format!(".starts_with({})", self.edge()),
                    _ => format!(".find({})", self.what()),
                };
                format!("try {{\nother = any(i, {of}){how}\n}} ashtray {{\nt += 1\n}}")
            }
            25 => format!("t += len(adds({of}))"),
            26 | 27 if deep < 2 => {
                let (one, other) = (self.step(deep + 1), self.step(deep + 1));
                let what = self.what();
                format!("if {of}.contains({what}) {{\n{one}\n}} else {{\n{other}\n}}")
            }
            28 if deep < 2 => {
                let (one, other) = (self.step(deep + 1), self.step(deep + 1));
                let no = self.rng.below(3);
                format!("if i % 3 == {no} {{\n{one}\n}} else {{\n{other}\n}}")
            }
            29 if deep < 1 => {
                let one = self.step(2);
                format!("for h in 0..{} {{\n{one}\n}}", 1 + self.rng.below(4))
            }
            // A text goes behind another with its parts, and somebody may have that one.
            34..=36 => {
                let mut part = || {
                    let part = self.one_of(&["${i}", "${u}", "${s}", "${t}", "${other}", ",", "é"]);
                    part.to_string()
                };
                let parts: String = [part(), part(), part()].concat();
                let kept = self.one_of(&["", "", "kept.push(s)\n", "last = s\n", "m.name = s\n"]);
                let to = self.one_of(&["s", "s", "s", "u", "last", "m.name"]);
                // More than one of these in a turn, and each may double it.
                format!("if len(s) + len(str(other)) < 700 {{\n{kept}{to} += \"{parts}\"\n}}")
            }
            _ => {
                let what = self.what();
                format!("other = [{of}.find({what}), {of}.contains({what}), {of}.replace({what}, \"\")]")
            }
        }
    }

    /// A function that puts one thing after another in place of what may not stand there.
    fn escape(&mut self, k: u64) -> String {
        let mut all = String::new();
        for _ in 0..1 + self.rng.below(4) {
            let n = 1 + self.rng.below(4);
            let (what, with) = (self.some(1), self.some(n));
            all += &format!(".replace(\"{what}\", \"{with}\")");
        }
        match self.rng.below(4) {
            0 => format!("pull esc{k}(x) {{\nx = x{all}\nsnuff x\n}}"),
            1 => {
                let c = self.some(1);
                format!("pull esc{k}(x) {{\nif not x.contains(\"{c}\") {{\nsnuff x\n}}\nsnuff x{all}\n}}")
            }
            _ => format!("pull esc{k}(x) {{\nsnuff x{all}\n}}"),
        }
    }

    fn work(&mut self, k: u64) -> String {
        let mut out = vec![
            format!("pull work{k}(s, u, l, n) {{"),
            "roll t = 0\nroll last = \"\"\nroll other = null\nroll m = {name: s}\nroll kept = []"
                .to_string(),
            "for i in 0..n {".to_string(),
        ];
        for _ in 0..3 + self.rng.below(6) {
            out.push(self.step(0));
        }
        // None grows without an end.
        out.push(
            "if len(s) > 300 {\ns = s.slice(0, 7)\n}\nif len(u) > 50 {\nu = \",\"\n}".to_string(),
        );
        out.push(
            "if len(last) > 300 {\nlast = s\n}\nif len(m.name) > 300 {\nm.name = u\n}".to_string(),
        );
        out.push("for h in 0..3 {\nif len(l[h]) > 300 {\nl[h] = \"a,b\"\n}\n}".to_string());
        out.push("if len(kept) > 9 {\nkept = kept.slice(5)\n}\nt = t % 100003\n}".to_string());
        out.push("snuff [t, last, other, s, u, l, m, kept]\n}".to_string());
        out.join("\n")
    }

    fn at_the_top(&mut self) -> String {
        let k = self.rng.below(self.works);
        let n = [2, 9, 40, 150][self.rng.below(4) as usize];
        let (s, u) = (self.text(), self.text());
        let (x, y, z) = (self.text(), self.text(), self.text());
        format!("try {{\nexhale repr(work{k}({s}, {u}, [{x}, {y}, {z}], {n}))\n}} {CAUGHT}")
    }
}
