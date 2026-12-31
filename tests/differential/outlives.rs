// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs where a value outlives the place it came from.
//!
//! `last = s` copies nothing, and machine code counts nobody for it: `last` is lent what lies
//! in the place of `s` for as long as it lies there. Then `s` gets something new, on one way
//! through a turn and not on the other, and `last` alone has the old one from there on. Where
//! the two ways meet the code has to know that, and so has the next turn.
//!
//! So these programs have a few texts, lists and maps that get their values from one another,
//! from the items of a list and the fields of a map. They write the place that a value came
//! from on one way out of two: with something made right there, with what comes out of a call
//! and is put there afterwards, with a constant, or by making longer what it has. What was
//! kept is read in the same turn, in the next one, behind the loop, or by nobody.
//!
//! `DIFF_OUTLIVES_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// What every program has: functions that give back what they were given, or something else,
/// and one that keeps it in a variable of the top level.
const HELPERS: [&str; 5] = [
    "pull pick(x, y, i) {\nif i % 2 == 0 {\nsnuff x\n}\nsnuff y\n}",
    "pull other(i, x) {\nif i % 5 == 3 {\nsnuff \"o${i}\"\n}\nsnuff x\n}",
    "pull fresh(i, x, y) {\nsnuff {v: x, l: y, n: i}\n}",
    "pull late(x, i) {\nroll z = x\nif i % 3 == 1 {\nz = z.slice(0, 4)\n}\nsnuff z\n}",
    "roll page = \"page\"\npull notes(x, i) {\nstick had = page\nif i % 3 != 2 {\npage = x\n}\nsnuff had\n}",
];

const CAUGHT: &str = "ashtray e {\nexhale e.kind, e.message, e.line\n}";

/// What a variable is, and what may be put where.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    List,
    Map,
}

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x0A75_11FE),
        kinds: Vec::new(),
        i: "i",
    };
    let mut out: Vec<String> = HELPERS.map(str::to_string).into();
    let works = 1 + g.rng.below(3);
    for k in 0..works {
        out.push(g.work(k));
        for _ in 0..1 + g.rng.below(3) {
            let n = [2, 9, 40, 150][g.rng.below(4) as usize];
            let (s, u) = (g.literal(), g.literal());
            let (x, y, z) = (g.literal(), g.literal(), g.literal());
            out.push(format!(
                "try {{\nexhale repr(work{k}({s}, {u}, [{x}, {y}, \"c\"], {{v: {z}, l: [{x}, \"e\"], n: 0}}, {n}))\n}} {CAUGHT}"
            ));
        }
    }
    out.push("exhale repr(page)".to_string());
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("outlives-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// The kinds that the function which is being written goes about.
    kinds: Vec<Kind>,
    /// What counts the turns where the next statement stands.
    i: &'static str,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    /// A text as it stands in a program.
    fn literal(&mut self) -> String {
        let n = [0, 1, 3, 8, 21][self.rng.below(5) as usize];
        let text: String = (0..n)
            .map(|_| self.one_of(&["a", "b", ",", "c", " ", "é", "x", "語"]))
            .collect();
        format!("\"{text}\"")
    }

    fn kind(&mut self) -> Kind {
        self.kinds[self.rng.below(self.kinds.len() as u64) as usize]
    }

    /// A variable of this kind.
    fn var(&mut self, kind: Kind) -> &'static str {
        match kind {
            Kind::Text => self.one_of(&["s", "s", "s", "last", "last", "was"]),
            Kind::List => self.one_of(&["a", "a", "a", "had", "had", "b"]),
            Kind::Map => self.one_of(&["m", "m", "m", "old", "old", "o"]),
        }
    }

    /// Where a value of this kind may lie: in a variable most often, or inside of a list or
    /// a map if the function goes about those too.
    fn place(&mut self, kind: Kind) -> String {
        let inside = self.kinds.len() > 1 && self.rng.chance(35);
        if !inside {
            return self.var(kind).to_string();
        }
        let i = self.i;
        match kind {
            Kind::Text if self.kinds.contains(&Kind::Map) && self.rng.chance(50) => {
                format!("{}.v", self.var(Kind::Map))
            }
            Kind::Text if self.kinds.contains(&Kind::List) => {
                let list = self.var(Kind::List);
                match self.rng.chance(50) {
                    true => format!("{list}[0]"),
                    false => format!("{list}[{i} % 2]"),
                }
            }
            Kind::List if self.kinds.contains(&Kind::Map) => {
                format!("{}.l", self.var(Kind::Map))
            }
            _ => self.var(kind).to_string(),
        }
    }

    /// Something new that is made where it is put, or stands in the program.
    fn made(&mut self, kind: Kind) -> String {
        let (i, x) = (self.i, self.place(Kind::Text));
        match kind {
            Kind::Text => match self.rng.below(7) {
                0 | 1 => format!("\"${{{i}}}x\""),
                2 => format!("\"${{u}}${{{i}}}\""),
                3 => format!("{x} + u"),
                4 => format!("\"${{{x}}}!\""),
                5 => "\"k\"".to_string(),
                _ => "\"\"".to_string(),
            },
            Kind::List => match self.rng.below(5) {
                0 | 1 => format!("[{x}, \"${{{i}}}\"]"),
                2 => "[\"a\", \"b\"]".to_string(),
                3 => format!("[u, {x}, u]"),
                _ => format!("[\"${{{i}}}\", \"y\"]"),
            },
            Kind::Map => {
                let l = self.place(Kind::List);
                match self.rng.below(4) {
                    0 | 1 => format!("{{v: {x}, l: {l}, n: {i}}}"),
                    2 => format!("{{v: \"${{{i}}}\", l: [\"c\", \"d\"], n: 1}}"),
                    _ => format!("{{v: \"v\", l: {l}, n: 2}}"),
                }
            }
        }
    }

    /// Something that comes out of a call or from somewhere else, and is put there afterwards.
    fn brought(&mut self, kind: Kind) -> String {
        let i = self.i;
        let (x, y) = (self.place(kind), self.place(kind));
        // Now and then somebody has it already.
        if self.rng.chance(20) {
            return match kind {
                Kind::Text => self.one_of(&["u", "\"k\"", "a[0]", "m.v"]).to_string(),
                Kind::List => self.one_of(&["b", "m.l"]).to_string(),
                Kind::Map => "o".to_string(),
            };
        }
        match kind {
            Kind::Text => match self.rng.below(13) {
                0..=2 => format!("{x}.slice(0, 5)"),
                3 => format!("{x}.upper()"),
                4 => format!("str({i})"),
                5 => format!("{x}.replace(\"a\", \"b\")"),
                6 => format!("{x}.trim()"),
                7 => format!("other({i}, {x})"),
                8 => format!("late({x}, {i})"),
                9 => format!("notes({x}, {i})"),
                10 => format!("{}.join(\"-\").slice(0, 9)", self.place(Kind::List)),
                _ => format!("pick({x}, {y}, {i})"),
            },
            Kind::List => match self.rng.below(7) {
                0..=2 => format!("{x}.slice(0, 2)"),
                3 => format!("{x} + [u]"),
                4 => format!("{x}.map(pack(q) => q)"),
                5 => format!("fresh({i}, u, {x}).l"),
                _ => format!("pick({x}, {y}, {i})"),
            },
            Kind::Map => match self.rng.below(5) {
                0 | 1 => {
                    let (x, l) = (self.place(Kind::Text), self.place(Kind::List));
                    format!("fresh({i}, {x}, {l})")
                }
                _ => format!("pick({x}, {y}, {i})"),
            },
        }
    }

    /// What a variable has gets longer, or something in it is written over.
    fn longer(&mut self, kind: Kind) -> String {
        let (i, x) = (self.i, self.var(kind));
        let text = self.place(Kind::Text);
        match kind {
            Kind::Text => match self.rng.below(4) {
                0 | 1 => format!("{x} += u"),
                2 => format!("{x} += \",\""),
                _ => format!("{x} += \"${{{i}}}${{u}}\""),
            },
            Kind::List => match self.rng.below(5) {
                0 | 1 => format!("{x}.push({text})"),
                2 => format!("{x} += [u]"),
                3 => {
                    let to = self.place(Kind::Text);
                    format!("if len({x}) > 3 {{\n{to} = {x}.pop()\n}}")
                }
                _ => format!("{x}[{i} % 2] = {text}"),
            },
            Kind::Map => match self.rng.below(4) {
                0 | 1 => format!("{x}.v = {text}"),
                2 => format!("{x}.l = {}", self.place(Kind::List)),
                _ => format!("{x}[\"k${{{i} % 3}}\"] = {text}"),
            },
        }
    }

    /// Somebody looks at it.
    fn read(&mut self, kind: Kind) -> String {
        let (x, y) = (self.place(kind), self.place(kind));
        match self.rng.below(9) {
            0..=2 => format!("t += len({x})"),
            3 => format!("kept.push({x})"),
            4 => format!("if {x} == {y} {{\nt += 1\n}}"),
            5 => format!("t += len(str({x}))"),
            _ => match kind {
                Kind::Text => format!("if {x}.contains(\"a\") {{\nt += 2\n}}"),
                Kind::List => format!("for q in {x} {{\nt += q.len()\n}}"),
                Kind::Map => format!("t += {x}.v.len() + {x}.l.len()"),
            },
        }
    }

    fn asks(&mut self) -> String {
        let i = self.i;
        match self.rng.below(8) {
            0..=3 => format!("{i} % 3 == {}", self.rng.below(3)),
            4 => format!("{i} % 7 == 4"),
            5 => {
                let kind = self.kind();
                format!("len({}) > {}", self.place(kind), 1 + self.rng.below(9))
            }
            6 => {
                let kind = self.kind();
                format!("{} == {}", self.var(kind), self.var(kind))
            }
            _ => "t % 2 == 0".to_string(),
        }
    }

    /// One statement or two for a way of their own.
    fn way(&mut self, deep: u64) -> String {
        let kind = self.kind();
        let to = self.place(kind);
        let one = match self.rng.below(8) {
            0..=3 => format!("{to} = {}", self.brought(kind)),
            4 | 5 => format!("{to} = {}", self.made(kind)),
            _ => self.step(deep + 1),
        };
        match self.rng.chance(25) {
            true => one + "\n" + &self.step(deep + 1),
            false => one,
        }
    }

    /// One variable gets something, another one takes that from it, and then the first one is
    /// written again on a way of its own. What was kept is read when the next turn begins: most
    /// often for the last time, by somebody who keeps it. Then its own place has nothing.
    ///
    /// Two ways mostly come together in between. Behind that nobody knows any more by its name
    /// what lies in the place of the first one, only that it's lent from there.
    fn what_it_is_about(&mut self) -> Vec<String> {
        let kind = self.kind();
        let x = self.var(kind);
        let y = loop {
            let y = self.var(kind);
            if y != x {
                break y;
            }
        };
        let first = match self.rng.below(10) {
            0..=5 => match kind {
                Kind::Text => format!("{x} += u"),
                Kind::List => format!("{x}.push(u)"),
                Kind::Map => format!("{x}.v = u"),
            },
            6 | 7 => format!("{x} = {}", self.made(kind)),
            8 => format!("{x} = {}", self.brought(kind)),
            _ => self.longer(kind),
        };
        let new = match self.rng.chance(70) {
            true => self.brought(kind),
            false => self.made(kind),
        };
        let asks = self.asks();
        let way = match self.rng.below(6) {
            0 => format!("if {asks} {{\n{x} = {new}\n}} else {{\n{}\n}}", self.way(1)),
            1 => format!("if {asks} {{\nif {} {{\n{x} = {new}\n}}\n}}", self.asks()),
            _ => format!("if {asks} {{\n{x} = {new}\n}}"),
        };
        let mut all = vec![first, format!("{y} = {x}")];
        if self.rng.chance(70) {
            let asks = self.asks();
            all.push(match self.rng.below(3) {
                0 => format!("if {asks} {{\n}}"),
                1 => format!("if {asks} {{\nt += 1\n}}"),
                _ => format!("if {asks} {{\n{}\n}}", self.read(kind)),
            });
        }
        all.push(way);
        let i = self.i;
        let read = match (self.rng.below(9), kind) {
            (0, _) => return all,
            (1 | 2, _) => format!("{} = {y}", self.place(kind)),
            (3, _) => format!("t += len({y})"),
            (4 | 5, Kind::Text) => format!("a[{i} % 2] = {y}"),
            (6, Kind::Text) => format!("m.v = {y}"),
            (4..=6, Kind::List) => format!("m.l = {y}"),
            _ => format!("kept.push({y})"),
        };
        all.insert(0, read);
        all
    }

    fn step(&mut self, deep: u64) -> String {
        let kind = self.kind();
        let (to, from) = (self.place(kind), self.place(kind));
        match self.rng.below(40) {
            0..=9 => format!("{to} = {from}"),
            10..=12 => format!("{to} = {}", self.made(kind)),
            13..=15 => format!("{to} = {}", self.brought(kind)),
            16..=19 => self.longer(kind),
            20..=23 => self.read(kind),
            24..=30 if deep < 2 => {
                let (asks, way) = (self.asks(), self.way(deep));
                format!("if {asks} {{\n{way}\n}}")
            }
            31 | 32 if deep < 2 => {
                let (asks, one, other) = (self.asks(), self.way(deep), self.way(deep));
                format!("if {asks} {{\n{one}\n}} else {{\n{other}\n}}")
            }
            33 if deep < 1 => {
                let one = self.way(1);
                format!("for h in 0..{} {{\n{one}\n}}", 1 + self.rng.below(3))
            }
            34 if deep < 2 => {
                let (asks, way) = (self.asks(), self.way(deep));
                format!("while {asks} {{\n{way}\nbreak\n}}")
            }
            35 | 36 if deep < 2 => {
                let (first, asks) = (self.way(deep), self.asks());
                let (caught, last) = (self.way(deep), self.way(deep));
                let raises = format!("if {asks} {{\ncough \"no\"\n}}");
                match self.rng.below(3) {
                    0 => format!("try {{\n{first}\n{raises}\n}} ashtray {{\n{caught}\n}}"),
                    1 => format!("try {{\n{first}\n}} finally {{\n{last}\n}}"),
                    _ => format!(
                        "try {{\n{first}\n{raises}\n}} ashtray e {{\n{caught}\n}} finally {{\n{last}\n}}"
                    ),
                }
            }
            _ => {
                let more = self.kind();
                format!("{to} = {from}\n{}", self.read(more))
            }
        }
    }

    /// The end of a turn, where nothing may have grown without an end. That is a way of its own
    /// for each, now with something from a call and now with something made there.
    fn ends(&mut self) -> Vec<String> {
        let mut all = Vec::new();
        for x in ["s", "last", "was"] {
            let new = self.one_of(&["${x}.slice(0, 7)", "\"cut\"", "\"${i}c\"", "u"]);
            all.push(format!(
                "if len({x}) > 60 {{\n{x} = {}\n}}",
                new.replace("${x}", x)
            ));
        }
        for x in ["a", "had", "b"] {
            let new = self.one_of(&["${x}.slice(0, 3)", "[\"g\", u]"]);
            all.push(format!(
                "if len({x}) > 8 {{\n{x} = {}\n}}",
                new.replace("${x}", x)
            ));
        }
        let of = |kind: Kind| match kind {
            Kind::Text => 0..3,
            _ => 3..6,
        };
        let mut picked: Vec<String> = Vec::new();
        for kind in [Kind::Text, Kind::List] {
            if self.kinds.contains(&kind) || self.kinds.contains(&Kind::Map) {
                picked.extend(all[of(kind)].iter().cloned());
            }
        }
        for x in ["m", "old", "o"] {
            if self.kinds.contains(&Kind::Map) {
                picked.push(format!(
                    "if len({x}.v) > 60 {{\n{x}.v = \"cut\"\n}}\nif len({x}.l) > 8 {{\n{x}.l = {x}.l.slice(0, 3)\n}}"
                ));
            }
        }
        let first = self.rng.below(picked.len() as u64) as usize;
        picked.rotate_left(first);
        picked.push("if len(kept) > 9 {\nkept = kept.slice(5)\n}\nt = t % 100003".to_string());
        picked
    }

    fn work(&mut self, k: u64) -> String {
        self.kinds = match self.rng.below(10) {
            0..=4 => vec![Kind::Text],
            5 => vec![Kind::List],
            6 => vec![Kind::List, Kind::Text],
            7 => vec![Kind::Map, Kind::Text],
            8 => vec![Kind::Map],
            _ => vec![Kind::Text, Kind::List, Kind::Map],
        };
        let mut out = vec![
            format!("pull work{k}(s, u, a, m, n) {{"),
            "roll t = 0\nroll last = \"\"\nroll was = s\nroll had = a\nroll b = [\"p\", \"q\"]"
                .to_string(),
            "roll old = m\nroll o = {v: \"w\", l: [\"r\", \"t\"], n: 5}\nroll kept = []\nroll c = 0"
                .to_string(),
        ];
        for _ in 0..1 + self.rng.below(2) {
            // Some count their turns themselves, and have ways that begin the next one early.
            let counts = self.rng.chance(25);
            match counts {
                true => out.push("c = 0\nwhile c < n {\nstick i = c\nc += 1".to_string()),
                false => out.push("for i in 0..n {".to_string()),
            }
            let mut of_a_turn = match self.rng.chance(75) {
                true => self.what_it_is_about(),
                false => vec![self.step(0), self.step(0)],
            };
            for _ in 0..self.rng.below(4).min(self.rng.below(5)) {
                let at = self.rng.below(of_a_turn.len() as u64 + 1) as usize;
                of_a_turn.insert(at, self.step(0));
            }
            out.extend(of_a_turn);
            if self.rng.chance(20) {
                let (asks, way) = (self.asks(), self.way(1));
                let how = self.one_of(&["continue", "continue", "break"]);
                // What grows is cut in every turn, so this way may not grow anything for long.
                out.push(format!("if {asks} and len(s) + len(last) + len(was) < 60 and len(a) + len(b) + len(had) < 12 {{\n{way}\n{how}\n}}"));
            }
            out.extend(self.ends());
            out.push("}".to_string());
        }
        // What is read behind the loops, and what isn't.
        if self.rng.chance(60) {
            self.i = "n";
            for _ in 0..1 + self.rng.below(3) {
                out.push(self.step(1));
            }
            self.i = "i";
        }
        let all = ["last", "was", "s", "a", "had", "b", "m", "old", "o", "kept"];
        let read: Vec<&str> = all.into_iter().filter(|_| self.rng.chance(45)).collect();
        out.push(format!("snuff [t, {}]\n}}", read.join(", ")));
        out.join("\n")
    }
}
