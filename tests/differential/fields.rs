// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs that ask maps for names they may not have.
//!
//! Machine code remembers where a field of a map lies and what it holds, and a later
//! read takes it from there. Whether it may depends on who asked before: `m?.a` gives
//! null where a map has no such name, and `m.a` is an error there. It depends on what
//! has happened since, too. So a program here has a few makers with one literal or two,
//! over five names in any order: the same names, or in another order, one name more or one
//! less. Their maps go through variables, lists, fields, parameters, results and
//! variables that functions capture. Small functions read and write them: behind one of
//! two ways, in a loop, after another map was put in their place, and behind a call that
//! may have given the map a name more or taken one from it, by its name or by a computed
//! one.
//!
//! Half of the programs have nobody who changes the names of a map. In the others the
//! changes are far from the reads. In most programs the maps hold only numbers and no
//! list holds a null, so that machine code knows a map where it comes out of a list.
//!
//! `DIFF_FIELDS_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk
//! like `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

const NAMES: [&str; 5] = ["a", "b", "c", "d", "e"];

const CAUGHT: &str = "ashtray e {\nexhale e.kind, e.message, e.line\n}";

/// The statements of program `seed`: dropping any of the last ones leaves a
/// program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x11F7_EA8D),
        makers: 0,
        changers: 0,
        readers: 0,
        plain: false,
        lists: Vec::new(),
        picks: 0,
    };
    g.plain = g.rng.chance(70);
    let mut out = Vec::new();
    for k in 0..2 + g.rng.below(3) {
        out.push(g.maker(k));
        g.makers = k + 1;
    }
    if g.rng.chance(50) {
        for k in 0..1 + g.rng.below(2) {
            out.push(g.changer(k));
            g.changers = k + 1;
        }
    }
    for k in 0..2 + g.rng.below(3) {
        out.push(g.reader(k));
        g.readers = k + 1;
    }
    if g.rng.chance(40) {
        out.push(g.keeper());
        out.push("stick kept = keeper(2)".to_string());
        for _ in 0..2 {
            out.push(format!("try {{\nexhale kept(1), kept(2)\n}} {CAUGHT}"));
        }
    }
    let all: Vec<String> = (0..3 + g.rng.below(3)).map(|_| g.made("3")).collect();
    out.push(format!("roll all = [{}]", all.join(", ")));
    out.push("roll o = all[0]".to_string());
    for _ in 0..3 + g.rng.below(5) {
        let one = g.at_the_top();
        out.push(one);
    }
    out.push("exhale all".to_string());
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("fields-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// How many functions of each sort there are, which a later one may call.
    makers: u64,
    changers: u64,
    readers: u64,
    /// The maps hold numbers only, and no list holds anything but maps.
    plain: bool,
    /// The names of each literal so far, in its order.
    lists: Vec<Vec<&'static str>>,
    /// How many functions picked one of two.
    picks: u64,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    fn name(&mut self) -> &'static str {
        // The first ones oftener, so that most maps have what is asked for.
        NAMES[self.rng.below(5).min(self.rng.below(6)) as usize]
    }

    /// A map of one of the makers.
    fn made(&mut self, x: &str) -> String {
        let k = self.rng.below(self.makers);
        format!("make{k}({}, {x})", self.rng.below(6))
    }

    /// A literal over at least three of the names, in any order.
    fn literal(&mut self) -> String {
        let mut names = NAMES.to_vec();
        for i in (1..names.len()).rev() {
            if self.rng.chance(50) {
                names.swap(i, self.rng.below(i as u64 + 1) as usize);
            }
        }
        names.truncate(3 + self.rng.below(3) as usize);
        // Two literals with the same names in the same order make maps of one shape.
        if !self.lists.is_empty() && self.rng.chance(40) {
            names = self.lists[self.rng.below(self.lists.len() as u64) as usize].clone();
        }
        self.lists.push(names.clone());
        let fields: Vec<String> = names
            .into_iter()
            .map(|name| {
                let v = match self.rng.below(14) {
                    0..=3 => "x".to_string(),
                    4..=6 => "y".to_string(),
                    7..=9 => self.rng.below(9).to_string(),
                    10 => "x + y".to_string(),
                    11 if self.makers > 0 && !self.plain => self.made("y"),
                    _ if self.plain => (10 + self.rng.below(90)).to_string(),
                    _ => self
                        .one_of(&["0.5", "\"s\"", "null", "[x, 2]", "true"])
                        .to_string(),
                };
                format!("{name}: {v}")
            })
            .collect();
        format!("{{{}}}", fields.join(", "))
    }

    fn maker(&mut self, k: u64) -> String {
        let last = self.literal();
        let first = match self.rng.below(4) {
            0 => format!("if x % 2 == 1 {{\nsnuff {}\n}}\n", self.literal()),
            1 if self.makers > 0 => {
                format!("if x == 4 {{\nsnuff {}\n}}\n", self.made("y"))
            }
            _ => String::new(),
        };
        format!("pull make{k}(x, y) {{\n{first}snuff {last}\n}}")
    }

    /// A function that gives a map a name more or takes one from it.
    fn changer(&mut self, k: u64) -> String {
        let (one, other) = (self.name(), self.name());
        let what = match self.rng.below(6) {
            0 | 1 => format!("p.remove(\"{one}\")"),
            2 => format!("if p?.{one} == 3 {{\np.remove(\"{one}\")\n}}"),
            3 => format!("p.{one} = {}", self.rng.below(9)),
            4 => format!("p[\"${{\"{one}\"}}\"] = 8"),
            _ => format!("p.remove(\"{one}\")\np.{other} = 4\np.{one} = 5"),
        };
        format!("pull change{k}(p) {{\n{what}\n}}")
    }

    /// A value of the maps `p` and `q`, the number `x` and the sum `t`.
    fn value(&mut self) -> String {
        let of = self.one_of(&["p", "p", "q"]);
        match self.rng.below(10) {
            0..=4 => format!("{of}.{}", self.name()),
            5 | 6 => format!("{of}?.{}", self.name()),
            7 => "x".to_string(),
            8 => format!("len({of})"),
            _ => self.rng.below(5).to_string(),
        }
    }

    /// One statement of a function that reads.
    fn step(&mut self, deep: u64) -> String {
        let of = self.one_of(&["p", "p", "q"]);
        let v = self.value();
        match self.rng.below(20) {
            0..=2 => format!("t = t * 3 + {v}"),
            3 => format!("t = {v}"),
            4 | 5 => format!("{of}.{} = {v}", self.name()),
            6 => format!("{of}.{} += 1", self.name()),
            7 | 8 if deep < 2 => {
                let (one, other) = (self.step(deep + 1), self.step(deep + 1));
                let no = self.rng.below(3);
                format!("if x > {no} {{\n{one}\n}} else {{\n{other}\n}}")
            }
            9 if deep < 2 => {
                let one = self.step(deep + 1);
                format!("if {of}?.{} == null {{\n{one}\n}}", self.name())
            }
            10 if deep == 0 => {
                let (one, other) = (self.step(1), self.step(2));
                let turns = 1 + self.rng.below(5);
                format!("for i in 0..{turns} {{\n{one}\n{other}\nt = t % 1000\n}}")
            }
            11 | 12 if self.changers > 0 => {
                format!("change{}({of})", self.rng.below(self.changers))
            }
            13 => "p = q".to_string(),
            // Asked with the question mark, and then without.
            17 => {
                let name = self.name();
                format!("t = {of}?.{name}\nt = {v}\nt += {of}.{name}")
            }
            18 if deep < 2 => {
                let (name, one) = (self.name(), self.step(deep + 1));
                format!("if {of}?.{name} == null {{\n{one}\n}}\nt = {of}.{name}")
            }
            14 => format!("q = {}", self.made("x")),
            15 if self.readers > 0 => {
                format!("t = read{}(q, p, x - 1)", self.rng.below(self.readers))
            }
            // The one of two that has less of something, by its name or by its place in a list.
            16 => {
                let (by, name) = (self.name(), self.name());
                format!("if q.{by} < p.{by} {{\np = q\n}}\nt += p.{by} - p.{name}")
            }
            19 => {
                self.picks += 1;
                let (by, name) = (self.name(), self.name());
                let (two, at) = (format!("two_{}", self.picks), format!("at_{}", self.picks));
                let also = self.one_of(&["", "", "x > 1 and "]);
                format!("stick {two} = [p, q]\nroll {at} = 0\nif {also}{two}[1].{by} < {two}[{at}].{by} {{\n{at} = 1\n}}\nt += {two}[{at}].{by} - {two}[{at}].{name}")
            }
            _ => format!("t += {v}"),
        }
    }

    fn reader(&mut self, k: u64) -> String {
        let mut out = vec![
            format!("pull read{k}(p, q, x) {{"),
            "roll t = 0".to_string(),
        ];
        for _ in 0..2 + self.rng.below(4) {
            out.push(self.step(0));
        }
        let gives = match self.rng.below(4) {
            0 if self.plain => format!("p.{} - q.{}", self.name(), self.name()),
            0 => format!("[t, p.{}, q.{}]", self.name(), self.name()),
            1 => format!("p.{}", self.name()),
            _ => "t".to_string(),
        };
        out.push(format!("snuff {gives}\n}}"));
        out.join("\n")
    }

    /// A function over a map that it alone has.
    fn keeper(&mut self) -> String {
        let (one, other) = (self.name(), self.name());
        let also = match self.rng.below(3) {
            0 if self.changers > 0 => {
                format!(
                    "if by == 2 {{\nchange{}(state)\n}}\n",
                    self.rng.below(self.changers)
                )
            }
            1 => format!("state = {}\n", self.made("by")),
            _ => String::new(),
        };
        let gives = match self.plain {
            true => format!("state.{one} * 100 + state.{other}"),
            false => format!("[state.{one}, state.{other}]"),
        };
        format!(
            "pull keeper(x) {{\nroll state = {}\npull more(by) {{\nstate.{one} += by\n{also}snuff {gives}\n}}\nsnuff more\n}}",
            self.made("x")
        )
    }

    fn at_the_top(&mut self) -> String {
        let k = self.rng.below(self.readers);
        let from = self.one_of(&["o", "o", "all[1]", "all[len(all) - 1]"]);
        match self.rng.below(10) {
            0 => format!("o = {}", self.made("4")),
            1 if self.changers > 0 => {
                format!("change{}({from})", self.rng.below(self.changers))
            }
            2 => format!("try {{\nexhale o.{}, {from}.{}\n}} {CAUGHT}", self.name(), self.name()),
            3..=5 => format!(
                "for i in 0..{} {{\ntry {{\nexhale read{k}(all[i % len(all)], {from}, i)\n}} {CAUGHT}\n}}",
                1 + self.rng.below(6)
            ),
            _ => {
                let x = self.rng.below(4);
                let other = match self.rng.chance(50) {
                    true => self.made("5"),
                    false => "all[0]".to_string(),
                };
                format!("try {{\nexhale read{k}({from}, {other}, {x}), {from}\n}} {CAUGHT}")
            }
        }
    }
}
