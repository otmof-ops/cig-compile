// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs about who holds a value for whom.
//!
//! Variables are copies of each other. A field or an item has the same value now and then,
//! and a function that is called takes it out of there. What a variable has in front of a loop
//! that doesn't write it may come from another variable, which the loop writes over, from an
//! argument, or from a text: a character of one byte is a text that the runtime has for good,
//! and one of two bytes is a new one that nobody else has. Errors are caught in between, and
//! behind one every value lies in its variable's own place.
//!
//! What the programs look for is a value that goes while a variable has it, because somebody
//! else was taken for its holder. Only `len` and `==` look at one before the function ends:
//! machine code does these by itself, and brings nothing home for them.
//!
//! `DIFF_LENDERS_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// Who takes a value away from where it is, raises, or makes something. The last three have no
/// loop, so that a caller has them in place.
const FUNCTIONS: [&str; 10] = [
    "pull clears(o, k) {\no.x = \"x\"\nif k % 2 == 0 { o.y = [k] }\nroll all = []\nfor i in 0..3 { all.push([k, i]) }\nsnuff all.len()\n}",
    "pull takes(o, l, k) {\nl[0] = \"l\"\no.x = [k]\nroll text = \"n${k}\"\nfor i in 0..2 { text = text + \"mm\" }\nsnuff len(text)\n}",
    "pull drops(o, k) {\no.x = \"x\"\no.y = \"y${k}\"\nroll sum = k\nfor i in 0..3 { sum += i }\nsnuff sum\n}",
    "pull reads(v, o, l, k) {\no.x = \"x\"\nl[1] = [k, k]\nroll text = \"r${k}\"\nfor i in 0..2 { text = text + \"s\" }\nsnuff len(v) * 10 + len(text)\n}",
    "pull raises(o, l, k) {\no.y = \"y\"\nl[0] = [k]\nroll sum = 0\nfor i in 0..3 { sum += i }\nif k % 3 == 1 { cough \"no ${k}\" }\nsnuff sum\n}",
    "pull makes(k) {\nroll all = [k]\nfor i in 0..k % 3 { all.push(i) }\nsnuff all\n}",
    "pull same(v) {\nfor i in 0..1 { }\nsnuff v\n}",
    "pull puts(o, v) {\nstick was = o.x\no.x = v\nsnuff was\n}",
    "pull either(k, v, w) {\nif k % 2 == 0 { snuff v }\nsnuff w\n}",
    "pull checks(v, k) {\nif k % 4 == 3 { cough \"no ${k}\" }\nsnuff len(v)\n}",
];

/// The texts whose characters the functions take: of one byte, of more, and of both.
const TEXTS: [&str; 5] = ["abc", "éa", "ñoño", "b日", "zz"];

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x1E4D_E125),
        many: 0,
    };
    let mut out: Vec<String> = FUNCTIONS.iter().map(|f| f.to_string()).collect();
    for k in 0..1 + g.rng.below(2) {
        out.push(g.work(k));
        let call = format!(
            "exhale work_{k}(s, makes(turn), {{x: [1], y: \"yy\"}}, [[turn], \"ll\"], turn % 5)"
        );
        let texts: Vec<String> = TEXTS.iter().map(|text| format!("\"{text}\"")).collect();
        out.push(format!(
            "for turn in 0..14 {{\nstick s = [{}][turn % 5]\n{call}\n}}",
            texts.join(", ")
        ));
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("lenders-random/{seed}"), stmts)
}

/// Where a statement stands: the counter of its loop, how deep it is, and which of the
/// variables that loop writes. Only of the others does its head say who lends them.
#[derive(Clone, Copy)]
struct At<'a> {
    counter: &'a str,
    deep: u64,
    writes: &'a [u64],
}

struct Gen {
    rng: Rng,
    /// How many variables there are.
    many: u64,
}

impl Gen {
    fn one<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.rng.below(all.len() as u64) as usize]
    }

    fn any(&mut self) -> String {
        format!("v{}", self.rng.below(self.many))
    }

    /// A variable that the loop doesn't write, as a rule.
    fn kept(&mut self, at: At) -> String {
        let kept: Vec<u64> = (0..self.many).filter(|v| !at.writes.contains(v)).collect();
        match !kept.is_empty() && self.rng.chance(65) {
            true => format!("v{}", kept[self.rng.below(kept.len() as u64) as usize]),
            false => self.any(),
        }
    }

    /// `v = what` for a variable that the loop writes. If it writes none, something is read.
    fn write(&mut self, at: At, what: String) -> String {
        match at.writes.len() as u64 {
            0 => format!("said += len({})", self.any()),
            n => format!("v{} = {what}", at.writes[self.rng.below(n) as usize]),
        }
    }

    /// What a variable gets.
    fn value(&mut self, i: &str) -> String {
        match self.rng.below(100) {
            0..=13 => "s[0]".to_string(),
            14..=20 => "s[1]".to_string(),
            21..=27 => format!("[{i}, 1]"),
            28..=34 => format!("makes({i})"),
            35..=41 => format!("\"t${{{i}}}\""),
            42..=69 => self.one(&["o.x", "o.y", "l[0]", "l[1]", "s"]).to_string(),
            70..=84 => self.any(),
            85..=88 => format!("same({})", self.any()),
            89..=93 => format!("puts(o, {})", self.any()),
            _ => format!("either({i}, {}, {})", self.any(), self.any()),
        }
    }

    /// A call of a function that takes a value out of a field, or out of an item.
    fn call(&mut self, i: &str, item: bool) -> String {
        match self.rng.below(3) {
            0 if !item => format!("clears(o, {i})"),
            1 if !item => format!("reads({}, o, l, {i})", self.any()),
            _ => format!("takes(o, l, {i})"),
        }
    }

    /// One statement, or a few that belong together.
    fn step(&mut self, at: At) -> String {
        let (i, v) = (at.counter, self.kept(at));
        match self.rng.below(100) {
            // Something else has the variable's value too, and a function takes it out of there.
            0..=29 => {
                let put = self.one(&["o.x", "o.x", "l[0]"]);
                let mut out = vec![format!("{put} = {v}")];
                if self.rng.chance(50) {
                    let what = self.value(i);
                    out.push(self.write(at, what));
                }
                out.push(format!("said += {}", self.call(i, put == "l[0]")));
                if self.rng.chance(70) {
                    out.push(format!("said += len({v})"));
                }
                out.join("\n")
            }
            30..=41 => {
                let what = self.value(i);
                self.write(at, what)
            }
            42..=49 => self.write(at, v),
            50..=55 => format!("{} = {v}", self.one(&["o.x", "o.y", "l[0]", "l[1]"])),
            56..=65 => format!("said += len({v})"),
            66..=73 => format!("said += {}", self.call(i, false)),
            74..=76 => {
                let other = self.any();
                let to = self.one(&["\"é\"", "\"a\"", &other]).to_string();
                format!("if {v} == {to} {{ said += 1 }}")
            }
            77..=81 => {
                let more = match self.rng.chance(40) {
                    true => self.step(At { deep: 9, ..at }),
                    false => String::new(),
                };
                let raises = match self.rng.chance(50) {
                    true => format!("raises(o, l, {i})"),
                    false => format!("checks({v}, {i})"),
                };
                format!("try {{\nsaid += {raises}\n{more}\n}} ashtray {{\nsaid += len({v})\n}}")
            }
            82..=88 if at.deep < 2 => {
                let of = match self.rng.chance(60) {
                    true => v,
                    false => self.one(&["o.x", "l[0]", "s"]).to_string(),
                };
                let steps: Vec<String> = (0..1 + self.rng.below(4))
                    .map(|_| self.at_an_item(at, &of))
                    .collect();
                format!("for x in {of} {{\n{}\n}}", steps.join("\n"))
            }
            89..=94 if at.deep < 2 => {
                let test = self.one(&["% 2 == 0", "% 2 == 1", "% 3 == 0"]);
                let inner = At {
                    deep: at.deep + 1,
                    ..at
                };
                let (yes, no) = (self.steps(1, 3, inner), self.steps(1, 2, inner));
                format!("if {i} {test} {{\n{yes}\n}} else {{\n{no}\n}}")
            }
            _ if at.deep < 2 => {
                let counter = if i == "i" { "j" } else { "k" };
                let turns = match self.rng.below(3) {
                    0 => format!("{i} % 3"),
                    n => (n + 1).to_string(),
                };
                let writes: Vec<u64> = at.writes.to_vec();
                let writes: Vec<u64> = writes.into_iter().filter(|_| self.rng.chance(70)).collect();
                let inner = At {
                    counter,
                    deep: at.deep + 1,
                    writes: &writes,
                };
                let steps = self.steps(1, 4, inner);
                format!("for {counter} in 0..{turns} {{\n{steps}\n}}")
            }
            _ => format!("said += len({v})"),
        }
    }

    /// One statement of a loop over the items of a list or the characters of a text, `of`.
    /// None of them writes to a list, so that machine code walks that one and no copy.
    fn at_an_item(&mut self, at: At, of: &str) -> String {
        let (i, w) = (at.counter, self.any());
        match self.rng.below(7) {
            0 | 1 => format!("o.x = {w}\nsaid += drops(o, {i})"),
            2 => format!("said += drops(o, {i})\nif x == {w} {{ said += 1 }}"),
            3 => format!("o.y = x\nsaid += len({w})"),
            4 => format!("if x == {w} {{ said += len({of}) }}"),
            5 => self.write(at, "s[0]".to_string()),
            _ => self.write(at, w),
        }
    }

    fn steps(&mut self, least: u64, most: u64, at: At) -> String {
        let n = least + self.rng.below(most - least + 1);
        let all: Vec<String> = (0..n).map(|_| self.step(at)).collect();
        all.join("\n")
    }

    /// What the loop doesn't write gets its value right in front of it, mostly over something
    /// older and from another variable.
    fn in_front(&mut self, writes: &[u64], out: &mut Vec<String>) {
        for v in (0..self.many).filter(|v| !writes.contains(v)) {
            let from = (v + 1 + self.rng.below(self.many - 1)) % self.many;
            let lender = self.one(&[
                "s[0]", "s[0]", "given", "[1, n]", "makes(n)", "o.x", "l[0]", "s",
            ]);
            if self.rng.chance(60) {
                out.push(format!("said += len(v{from}) + len(v{v})"));
            }
            if self.rng.chance(70) {
                out.push(format!("v{from} = {lender}"));
            }
            match self.rng.chance(70) {
                true => out.push(format!("v{v} = v{from}")),
                false => out.push(format!("v{v} = {lender}")),
            }
            if self.rng.chance(30) {
                out.push(format!("o.x = v{v}"));
            }
        }
    }

    /// A function with a loop or two.
    fn work(&mut self, k: u64) -> String {
        self.many = 2 + self.rng.below(3);
        let all: Vec<u64> = (0..self.many).collect();
        let straight = At {
            counter: "n",
            deep: 1,
            writes: &all,
        };
        let mut out = vec![
            format!("pull work_{k}(s, given, o, l, n) {{"),
            "roll said = 0".to_string(),
        ];
        for v in &all {
            let first = self.one(&["given", "s[0]", "s[0]", "[7, 7]", "s", "\"older\"", "o.x"]);
            out.push(format!("roll v{v} = {first}"));
        }
        let sizes: Vec<String> = all.iter().map(|v| format!("len(v{v})")).collect();
        for _ in 0..1 + self.rng.below(5) / 3 {
            out.push(self.steps(0, 2, straight));
            let writes = 1 + self.rng.below(self.many - 1);
            let first = self.rng.below(self.many);
            let writes: Vec<u64> = (0..writes).map(|n| (first + n) % self.many).collect();
            self.in_front(&writes, &mut out);
            let body = At {
                counter: "i",
                deep: 0,
                writes: &writes,
            };
            out.push(format!("for i in 0..n {{\n{}\n}}", self.steps(2, 6, body)));
        }
        out.push(self.steps(0, 3, straight));
        out.push(format!("said += {}", sizes.join(" + ")));
        let values: Vec<String> = all.iter().map(|v| format!("v{v}")).collect();
        out.push(format!("snuff [said, {}, o, l]", values.join(", ")));
        out.push("}".to_string());
        out.join("\n")
    }
}
