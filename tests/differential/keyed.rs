// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs that look into maps by texts.
//!
//! Machine code asks once where the value under a key lies, and reads and writes it there
//! until some map may have got a key or lost one. So the programs here have loops that do
//! many things to the same few maps: `m[k]`, `m[k] = v`, `m[k] += 1`, `m.has(k)`,
//! `m.get(k, v)`, `m.inc(k)`, and the same fields by their names. Two variables may have one
//! map, and two texts the same letters in two blocks. In between a map gets a key or loses
//! one, a function does that that the loop calls, another map comes in its place, and some
//! maps grow until they are tables.
//!
//! In most programs the values are numbers. In the others some are texts and lists, and then
//! somebody else may have one that a write puts out of its place.
//!
//! In one program of three some keys are fields: `m[r.k]`. What `r.k` is stays known behind a
//! write by a key, if that goes to another map. So `r` may be the very map that is written, under
//! the name `k` too, and get another key that moves what lies in it.
//!
//! `DIFF_KEYED_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

const NAMES: [&str; 5] = ["a", "b", "c", "d", "e"];

const CAUGHT: &str = "ashtray e {\nexhale e.kind, e.message, e.line\n}";

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x5CA1_AB1E),
        touches: 0,
        works: 0,
        plain: false,
        // By the seed and not by chance: the other programs stay what they were.
        by_field: seed.is_multiple_of(3),
    };
    g.plain = g.rng.chance(70);
    // The same letters come in one block for all, or in a new one each time.
    let mut out = vec![
        format!("stick NAMES = [\"{}\"]", NAMES.join("\", \"")),
        "pull key(i) {\nsnuff \"${NAMES[i % 5]}\"\n}".to_string(),
    ];
    for k in 0..1 + g.rng.below(2) {
        out.push(g.touch(k));
        g.touches = k + 1;
    }
    for k in 0..2 + g.rng.below(2) {
        out.push(g.work(k));
        g.works = k + 1;
    }
    out.push(format!("roll m = {}", g.literal()));
    out.push(format!("roll o = {}", g.literal()));
    if g.by_field {
        out.push("stick f = {k: \"a\", j: \"b\"}".to_string());
    }
    if g.rng.chance(30) {
        let n = 5 + g.rng.below(60);
        out.push(format!("for i in 0..{n} {{\nm[\"x${{i}}\"] = i\n}}"));
    }
    for _ in 0..3 + g.rng.below(4) {
        let one = g.at_the_top();
        out.push(one);
    }
    out.push(
        if g.by_field {
            "exhale m, o, f"
        } else {
            "exhale m, o"
        }
        .to_string(),
    );
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("keyed-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// How many functions of each sort there are.
    touches: u64,
    works: u64,
    /// The maps hold numbers only.
    plain: bool,
    /// Some keys are the fields `k` and `j` of `r`, and every map has two of that name.
    by_field: bool,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    fn name(&mut self) -> &'static str {
        NAMES[self.rng.below(5).min(self.rng.below(6)) as usize]
    }

    /// A map with some of the names, and numbers in most of them.
    fn literal(&mut self) -> String {
        let n = 2 + self.rng.below(4) as usize;
        let fields: Vec<String> = NAMES[..n]
            .iter()
            .map(|name| {
                let v = match self.rng.below(8) {
                    0 if !self.plain => "[1, \"two\"]".to_string(),
                    1 if !self.plain => "\"t\"".to_string(),
                    2 => "0.5".to_string(),
                    _ => self.rng.below(90).to_string(),
                };
                format!("{name}: {v}")
            })
            .collect();
        let more = if self.by_field {
            ", k: \"b\", j: \"a\""
        } else {
            ""
        };
        format!("{{{}{more}}}", fields.join(", "))
    }

    /// One of the maps that a loop has.
    fn map(&mut self) -> &'static str {
        self.one_of(&["p", "p", "p", "q"])
    }

    /// A key that a loop has, as an expression.
    fn key(&mut self) -> String {
        if self.by_field && self.rng.chance(40) {
            return self.one_of(&["r.k", "r.k", "r.j"]).to_string();
        }
        match self.rng.below(12) {
            0..=4 => "k".to_string(),
            5..=7 => "j".to_string(),
            8 => format!("\"{}\"", self.name()),
            9 => "(k + \"\")".to_string(),
            10 => "key(i)".to_string(),
            _ => "\"${j}\"".to_string(),
        }
    }

    /// A number, as an expression.
    fn number(&mut self) -> String {
        match self.rng.below(6) {
            0 | 1 => "i".to_string(),
            2 => "t".to_string(),
            3 => "len(p)".to_string(),
            _ => self.rng.below(9).to_string(),
        }
    }

    /// Something to put under a key.
    fn value(&mut self) -> String {
        match self.rng.below(12) {
            0 if !self.plain => "[i, k]".to_string(),
            1 if !self.plain => "\"${i}\"".to_string(),
            2 if !self.plain => "last".to_string(),
            3 if !self.plain => "null".to_string(),
            4 => "t * 0.5".to_string(),
            _ => self.number(),
        }
    }

    /// What a loop does with a key that is a field.
    fn by_a_field(&mut self) -> String {
        let (m, k) = (self.map(), self.one_of(&["r.k", "r.k", "r.j"]));
        let v = self.value();
        match self.rng.below(12) {
            0..=3 => format!("if not {m}.has({k}) {{\n{m}[{k}] = {v}\n}}\nlast = {m}[{k}]"),
            4 => format!("{m}[{k}] = {v}\nlast = {k}\nt += num({m}.get({k}))"),
            5 => format!("{m}.inc(\"z${{i}}\")\nr.n = {k}\nlast = [{k}, r.n]"),
            6 => {
                let one = self.one_of(&["k", "k", "j", "a", "z"]);
                let other = self.name();
                format!("r.k = \"{one}\"\n{m}[r.k] = \"{other}\"\nlast = [r.k, {m}.get(r.k)]")
            }
            7 => format!("{m}[\"k\"] = \"{}\"\nlast = r.k", self.name()),
            8 => {
                let other = self.map();
                format!("if {m}.has({k}) {{\n{other}[{k}] = {v}\n}}\nlast = [{m}.get({k}), {k}]")
            }
            9 => self
                .one_of(&["r = p", "r = q", "r = {k: k, j: j}", "r.k = k", "r.j = r.k"])
                .to_string(),
            10 => format!(
                "if i % 2 == 0 {{\n{m}[{k}] = {v}\n}}\nif {m}.has({k}) {{\nlast = {m}[{k}]\n}}"
            ),
            _ => format!("{m}.remove({k})\nlast = {m}.get({k}, {k})"),
        }
    }

    /// One statement of a loop. `t` is a number whatever comes, and `last` is anything.
    fn step(&mut self, deep: u64) -> String {
        if self.by_field && self.rng.chance(35) {
            return self.by_a_field();
        }
        let (m, k) = (self.map(), self.key());
        let v = self.value();
        match self.rng.below(30) {
            0..=2 => format!("if {m}.has({k}) {{\nlast = {m}[{k}]\n}}"),
            3 | 4 => format!("t += num({m}.get({k}, {}))", self.number()),
            5..=7 => format!("{m}[{k}] = {v}"),
            8 => format!("last = {m}[{k}]"),
            9 | 10 => format!("t += num({m}.get({k}))"),
            11 => format!("if {m}.has({k}) {{\n{m}[{k}] += {}\n}}", self.number()),
            12 => {
                let n = self.number();
                format!("if {m}.has({k}) {{\n{m}[{k}] += 1\n}} else {{\n{m}[{k}] = {n}\n}}")
            }
            13 | 14 => match self.plain {
                true => format!("t += {m}.inc({k}, {})", self.number()),
                false => format!("try {{\nt += {m}.inc({k})\n}} ashtray {{\nt += 1\n}}"),
            },
            15 => format!("{m}.{} = {v}", self.name()),
            16 => {
                let name = self.name();
                format!("t += num({m}?.{name})\n{m}[{k}] = {v}\nt += num({m}?.{name})")
            }
            17 => format!("{m}.remove({k})"),
            18 => format!("{m}[\"x${{i}}\"] = {v}"),
            19 => format!("t += len({m})"),
            20 => format!("touch{}({m}, {k})", self.rng.below(self.touches)),
            21 => self
                .one_of(&["p = q", "q = p", "k = j", "j = \"${k}\"", "k = key(i + 1)"])
                .to_string(),
            22 => format!("q = {}", self.literal()),
            23 | 24 if deep < 2 => {
                let (one, other) = (self.step(deep + 1), self.step(deep + 1));
                let no = self.rng.below(3);
                format!("if i % 3 == {no} {{\n{one}\n}} else {{\n{other}\n}}")
            }
            25 if deep < 2 => {
                let (one, other) = (self.step(deep + 1), self.step(deep + 1));
                format!("if {m}.has({k}) {{\n{one}\n{other}\n}}")
            }
            26 if deep < 1 => {
                let one = self.step(2);
                format!("for h in 0..{} {{\n{one}\n}}", 1 + self.rng.below(4))
            }
            27 if !self.plain => {
                format!("if type_of({m}.get({k})) == \"list\" {{\n{m}[{k}].push(i)\n}}")
            }
            _ => format!("t += num(last)\n{m}[{k}] = {}", self.number()),
        }
    }

    /// A function that a loop calls: it writes, or takes a key away.
    fn touch(&mut self, k: u64) -> String {
        let what = match self.rng.below(5) {
            0 => "p.remove(k)".to_string(),
            1 => format!("p[k] = {}", self.rng.below(9)),
            2 => "p[\"${k}y\"] = 1".to_string(),
            3 => format!("p.{} = 3", self.name()),
            _ => "if p.has(k) {\np.remove(k)\n} else {\np[k] = 7\n}".to_string(),
        };
        format!("pull touch{k}(p, k) {{\n{what}\n}}")
    }

    fn work(&mut self, k: u64) -> String {
        let r = if self.by_field { ", r" } else { "" };
        let mut out = vec![
            format!("pull work{k}(p, q, n{r}) {{"),
            "pull num(x) {\nif type_of(x) == \"int\" or type_of(x) == \"float\" {\nsnuff x\n}\nsnuff 1\n}"
                .to_string(),
            "roll t = 0\nroll last = 0\nroll k = \"a\"\nroll j = \"b\"".to_string(),
            "for i in 0..n {".to_string(),
        ];
        out.push(
            self.one_of(&[
                "k = NAMES[i % 5]\nj = key(i)",
                "k = key(i * 3)\nj = NAMES[i % 5]",
                "k = NAMES[i * 2 % 5]\nj = NAMES[i % 2]",
                "j = key(i % 3)",
            ])
            .to_string(),
        );
        if self.by_field {
            // Whatever the turn before has put there: these are texts again.
            out.push("r.k = NAMES[i % 5]\nr.j = key(i + 2)".to_string());
        }
        for _ in 0..3 + self.rng.below(6) {
            out.push(self.step(0));
        }
        out.push("t = t % 100003\n}\nsnuff [t, last, len(p), p, q]\n}".to_string());
        out.join("\n")
    }

    fn at_the_top(&mut self) -> String {
        let k = self.rng.below(self.works);
        let n = [3, 7, 40, 200][self.rng.below(4) as usize];
        let (p, q) = match self.rng.below(5) {
            0 => ("m", "m"),
            1 => ("o", "m"),
            2 => ("m", "o.copy()"),
            _ => ("m", "o"),
        };
        let r = match self.by_field {
            true => self.one_of(&[", f", ", f", ", m", ", o"]),
            false => "",
        };
        match self.rng.below(8) {
            0 => format!("m = {}", self.literal()),
            1 => {
                let work = format!("work{k}(m, o, r * 5{r})[0]");
                format!("for r in 0..6 {{\ntry {{\nexhale {work}\n}} {CAUGHT}\n}}")
            }
            _ => format!("try {{\nexhale work{k}({p}, {q}, {n}{r})\n}} {CAUGHT}"),
        }
    }
}
