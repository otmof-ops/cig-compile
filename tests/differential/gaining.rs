// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs whose maps gain keys.
//!
//! `o.x = 1` puts the value behind the last one of a map that has no `x` yet, and machine code
//! does that by itself. Where the map was made in the same function it knows all of its keys, so
//! it knows that this one is new and where the value goes. Elsewhere the place in the code has met
//! such a map before. From there on the map has another shape and one value more, and whatever
//! was known of it by another name is old.
//!
//! So these programs make objects field by field: from `{}`, from a literal, from one that a
//! function gave back or that came with data. The fields come in any order and some of them
//! twice, on every way through a turn or on one of two. In between the map goes by a second
//! name, into a list, into a function that gives it a key or takes one from it. It's asked for a
//! key, for how many it has and for all of them. Some get more than the four or the eight there
//! is room for, and their values move. A key can hold a text, a list or a map, and a function
//! under the name of a method.
//!
//! `DIFF_GAINING_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

const NAMES: [&str; 11] = ["a", "b", "c", "d", "e", "f", "g", "h", "x", "y", "z"];

/// What every program has: functions that give a map a key, take one from it, make one, and say
/// what is in it.
const HELPERS: [&str; 6] = [
    "pull gets(m, i) {\nm.z = i\nsnuff m\n}",
    "pull at_times(m, i) {\nif i % 3 == 1 {\nm.y = \"y${i}\"\n}\nsnuff i\n}",
    "pull loses(m, i) {\nif i % 4 == 2 {\nm.remove(\"b\")\n}\nsnuff m\n}",
    "pull fresh(i) {\nroll o = {}\no.a = i\no.b = \"b${i}\"\nsnuff o\n}",
    "pull larger(i, s) {\nroll o = {b: s}\no.c = [i]\nif i % 2 == 0 {\no.d = i\n}\no.a = s\no.e = 1.5\nsnuff o\n}",
    "pull told(m) {\nroll all = []\nfor k in m {\nall.push(\"${k}=${m[k]}\")\n}\nsnuff all.join(\" \")\n}",
];

const CAUGHT: &str = "ashtray e {\nexhale e.kind, e.message, e.line\n}";

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x6A12_0B5D),
        order: NAMES.to_vec(),
    };
    let mut out: Vec<String> = HELPERS.map(str::to_string).into();
    for k in 0..1 + g.rng.below(3) {
        out.push(g.work(k));
        for _ in 0..1 + g.rng.below(3) {
            let n = [2, 7, 40, 150][g.rng.below(4) as usize];
            let (s, one, two) = (g.word(), g.outside(), g.outside());
            out.push(format!(
                "try {{\nexhale repr(work{k}({s}, [{one}, {two}, {{a: 1}}], {n}))\n}} {CAUGHT}"
            ));
        }
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("gaining-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// The names in the order in which this function's objects mostly get them.
    order: Vec<&'static str>,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    /// A text as it stands in a program.
    fn word(&mut self) -> String {
        let text = self.one_of(&["", "s", "a word", "é", "longer than sixteen bytes"]);
        format!("\"{text}\"")
    }

    /// One of the names, the first ones oftener.
    fn name(&mut self) -> &'static str {
        let n = self.rng.below(11).min(self.rng.below(13));
        self.order[n as usize]
    }

    /// A map that wasn't made by the function that gives it a key.
    fn outside(&mut self) -> String {
        let (a, b) = (self.name(), self.name());
        match self.rng.below(6) {
            0 => "{}".to_string(),
            1 => format!("{{{a}: 1}}"),
            2 => format!("fresh({})", self.rng.below(9)),
            3 => format!("larger({}, \"w\")", self.rng.below(9)),
            4 => format!("json.parse(\"{{\\\"{a}\\\": 2, \\\"{b}\\\": \\\"t\\\"}}\")"),
            _ => format!("json.parse(\"{{\\\"{a}\\\": [1]}}\")"),
        }
    }

    /// A variable that has a map. Most often it is the one that the turn made.
    fn map(&mut self) -> &'static str {
        self.one_of(&["o", "o", "o", "o", "p", "p", "last", "all[i % 3]"])
    }

    fn value(&mut self) -> String {
        match self.rng.below(16) {
            0..=3 => "i".to_string(),
            4 => "i * 2 + t".to_string(),
            5 | 6 => "\"x${i}\"".to_string(),
            7 => "s".to_string(),
            8 => "[i, s]".to_string(),
            9 => "{v: i}".to_string(),
            10 => "null".to_string(),
            11 => "i / 4".to_string(),
            12 => "i % 2 == 0".to_string(),
            13 => format!("fresh(i).{}", self.one_of(&["a", "b"])),
            _ => format!("str({}?.{})", self.map(), self.name()),
        }
    }

    fn asks(&mut self) -> String {
        match self.rng.below(7) {
            0..=2 => format!("i % 3 == {}", self.rng.below(3)),
            3 => format!("i % 7 == {}", self.rng.below(7)),
            4 => format!("{}.has(\"{}\")", self.map(), self.name()),
            5 => format!("len({}) > {}", self.map(), 1 + self.rng.below(6)),
            _ => format!("{}?.{} == null", self.map(), self.name()),
        }
    }

    /// Somebody writes a field, which the map may have or not.
    fn write(&mut self) -> String {
        let (to, name, value) = (self.map(), self.name(), self.value());
        format!("{to}.{name} = {value}")
    }

    /// Somebody looks at a map.
    fn read(&mut self) -> String {
        let (of, name) = (self.map(), self.name());
        match self.rng.below(10) {
            0 => format!("t += len({of})"),
            1 => format!("t += {of}.len()"),
            2 => format!("if {of}.has(\"{name}\") {{\nt += 1\n}}"),
            3 => format!("t += len(told({of}))"),
            4 => format!("if {of}?.{name} == i {{\nt += 3\n}}"),
            5 => format!("keep.push({of}?.{name})"),
            6 => format!("t += len(str({of}))"),
            7 => format!("for k in {of} {{\nt += len(k)\n}}"),
            _ => format!("t += len(str({of}?.{name}))"),
        }
    }

    /// Something else than a write by a name that changes which keys a map has, or which map a
    /// variable has.
    fn other(&mut self) -> String {
        let (of, name) = (self.map(), self.name());
        let var = self.one_of(&["o", "p", "p", "last"]);
        match self.rng.below(17) {
            0 | 1 => "p = o".to_string(),
            // One of the two, and no code can tell which.
            15 | 16 => format!("{var} = [o, {of}][i % 2]"),
            2 => "last = p".to_string(),
            3 => format!("{of}[\"{name}\"] = i"),
            4 => format!("{of}[\"k${{i % 3}}\"] = s"),
            5 => format!("{of}.remove(\"{name}\")"),
            6 | 7 => format!("gets({of}, i)"),
            8 => format!("t += at_times({of}, i)"),
            9 => format!("loses({of}, i)"),
            10 => format!(
                "{var} = {}",
                self.one_of(&["fresh(i)", "larger(i, s)", "{}"])
            ),
            11 => format!("{var} = {of}.copy()"),
            12 => format!("{var} = {of}.merge({{{name}: i}})"),
            13 => format!("{var} = all[i % 3]"),
            _ => "all[i % 3] = {a: i, b: s}".to_string(),
        }
    }

    fn step(&mut self, deep: u64) -> String {
        match self.rng.below(30) {
            0..=9 => self.write(),
            10..=15 => self.read(),
            16..=20 => self.other(),
            21..=24 if deep < 2 => {
                let (asks, one) = (self.asks(), self.step(deep + 1));
                format!("if {asks} {{\n{one}\n}}")
            }
            25 if deep < 2 => {
                let (asks, one, two) = (self.asks(), self.step(deep + 1), self.step(deep + 1));
                format!("if {asks} {{\n{one}\n}} else {{\n{two}\n}}")
            }
            26 if deep < 1 => {
                let (one, many) = (self.write(), 1 + self.rng.below(3));
                format!("for h in 0..{many} {{\n{one}\n}}")
            }
            27 if deep < 1 => {
                let of = self.map();
                format!("for k in {of} {{\n{of}.{} = k\n}}", self.name())
            }
            28 if deep < 2 => {
                let (one, two, name) = (self.write(), self.step(deep + 1), self.name());
                format!(
                    "try {{\n{one}\nt += {}.{name}\n}} ashtray {{\n{two}\n}}",
                    self.map()
                )
            }
            _ => self.write(),
        }
    }

    /// The turn's own object: how it begins, and the fields that it gets one after the other, with
    /// something in between now and then.
    fn made(&mut self) -> Vec<String> {
        let (a, b) = (self.order[0], self.order[1]);
        let begins = match self.rng.below(9) {
            0..=4 => "{}".to_string(),
            5 => format!("{{{a}: i}}"),
            6 => format!("{{{b}: s, {a}: i}}"),
            7 => "fresh(i)".to_string(),
            _ => "all[i % 3]".to_string(),
        };
        let mut all = vec![format!("roll o = {begins}")];
        let many = [1, 2, 3, 3, 4, 5, 8, 11][self.rng.below(8) as usize];
        for n in 0..many {
            let (name, value) = (self.order[n], self.value());
            let write = format!("o.{name} = {value}");
            all.push(match self.rng.below(12) {
                0 => format!("if {} {{\n{write}\n}}", self.asks()),
                1 => format!("{write}\n{}", self.read()),
                2 => format!("{write}\n{}", self.step(1)),
                3 => {
                    let had = self.order[self.rng.below(n as u64 + 1) as usize];
                    format!("{write}\nt += len(str(o.{had}))")
                }
                _ => write,
            });
        }
        all
    }

    fn work(&mut self, k: u64) -> String {
        for i in (1..self.order.len()).rev() {
            if self.rng.chance(40) {
                self.order.swap(i, self.rng.below(i as u64 + 1) as usize);
            }
        }
        let mut out = vec![
            format!("pull work{k}(s, all, n) {{"),
            "roll t = 0\nroll last = {b: 0}\nroll p = last\nroll keep = []".to_string(),
        ];
        for _ in 0..1 + self.rng.below(2) {
            out.push("for i in 0..n {".to_string());
            let mut made = self.made();
            // A quotient that is an int every other time: the loop goes on in its general version.
            if self.rng.chance(15) {
                let at = 1 + self.rng.below(made.len() as u64) as usize;
                made.insert(at, "t += i / 2".to_string());
            }
            out.extend(made);
            // A function under the name of a method is called in its place.
            if self.rng.chance(8) {
                out.push("o.len = pack() => 1000\nt += o.len()\no.remove(\"len\")".to_string());
            }
            for _ in 0..self.rng.below(4) {
                out.push(self.step(0));
            }
            out.push(
                self.one_of(&[
                    "last = o",
                    "p = o",
                    "keep.push(o)",
                    "all[i % 3] = o",
                    "t += 1",
                ])
                .to_string(),
            );
            // Nothing may grow for as long as the loop runs.
            out.push("if len(keep) > 6 {\nkeep = keep.slice(4)\n}\nt = t % 100003".to_string());
            out.push("}".to_string());
        }
        let all = ["last", "p", "keep", "all"];
        let read: Vec<&str> = all.into_iter().filter(|_| self.rng.chance(60)).collect();
        out.push(format!("snuff [t, {}]\n}}", read.join(", ")));
        out.join("\n")
    }
}
