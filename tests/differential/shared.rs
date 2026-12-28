// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs in which one list, map or variable goes by several names.
//!
//! Machine code remembers what it learned of a value: where a list's items lie
//! and how many there are, where a map has a field and what is in it, that a
//! variable holds a number, that somebody else holds a value and nobody need
//! count it (`crates/cig-codegen/src/body/walk.rs`). All of that is known of a
//! name, and ends when the value changes under another one: a list grows and its
//! items move, a field is written through a second name of its map, a map gets a
//! key and its values move, a variable is written by the function that a loop
//! calls, the last holder of a list that is being read lets go of it.
//!
//! So each function here is given a few lists and maps, some of which are the
//! same or lie in one another, gives them more names, and reads, writes, grows,
//! shrinks, replaces and drops them in any order: in straight code, in branches
//! that meet again, in loops, through small functions that are written in place
//! and larger ones that are called, and on variables of the script's that every
//! function has in reach. What it saw is printed, and then every object is. An
//! error is caught where the call is, and what was done before it stays done.
//!
//! No map ends up in itself: an inner one (`o`) holds no map. In one program of four an
//! object has forty keys more: it keeps its entries where machine code can't look. The
//! key `g` comes and goes: who reads it may find none, and who writes it may add one.
//!
//! `DIFF_SHARED_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`,
//! shrunk like `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// What every program begins with: the objects, and the small functions.
const FIRST: [&str; 11] = [
    "roll gl = [1, 2, 3]",
    "roll gr = {n: 1, t: \"a\", l: gl, o: {n: 2, l: [4, 5]}}",
    "roll gn = 0",
    "roll other = {n: 5, t: \"b\", l: [7, 8, 9], o: {n: 3, l: gl}}",
    "roll all = [gr, other, {o: {l: [6], n: 1}, l: gl, t: \"\", n: 2.5}]",
    "pull more(l, n) {\nl.push(n)\nsnuff len(l)\n}",
    "pull last(l) {\nif len(l) == 0 {\nsnuff 0\n}\nsnuff l[len(l) - 1]\n}",
    "pull put(r, n) {\nr.n = n\nsnuff r\n}",
    "pull swapped(r, l) {\nstick was = r.l\nr.l = l\nsnuff was\n}",
    "pull less(l) {\nif len(l) > 1 {\nsnuff l.pop()\n}\nsnuff 0\n}",
    "pull count(by) {\ngn = gn + by\nif gn > 50 {\ngl = [gn, 1]\ngn = 0\n}\nsnuff gn\n}",
];

/// What the functions print of what they saw, beside the program's own objects.
const SEEN: &str = "exhale gl, gr, gn, other, all";

/// The statements of program `seed`: dropping any of the last ones leaves a
/// program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x51A2_ED01),
        left: 0,
        made: 0,
    };
    let mut out: Vec<String> = FIRST.map(str::to_string).to_vec();
    if g.rng.below(4) == 0 {
        let which = g.one_of(&["other", "gr", "gr.o", "all[2]"]);
        out.push(format!(
            "for i in 0..40 {{\n{which}[\"k${{i}}\"] = i % 7\n}}"
        ));
    }
    let functions = 1 + g.rng.below(3);
    for k in 0..functions {
        out.push(g.function(k));
        g.made = k + 1;
    }
    for _ in 0..2 + g.rng.below(3) {
        let which = g.rng.below(functions);
        let call = g.work(
            which,
            &["gr", "other", "all[0]", "all[2]"],
            &["gl", "gr.l", "[1]"],
        );
        let times = 1 + g.rng.below(4);
        out.push(format!(
            "for turn in 0..{times} {{\ntry {{\nexhale {call}\n}} ashtray e {{\nexhale e.kind, e.message, e.line\n}}\n}}"
        ));
        out.push(SEEN.to_string());
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("shared-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// How many statements the function may still have.
    left: u64,
    /// How many functions there are already, which it may call.
    made: u64,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    /// The call of `work{which}`, with what is to be had there: two maps, two
    /// lists, a number and the list of all maps.
    fn work(&mut self, which: u64, maps: &[&str], lists: &[&str]) -> String {
        let (r, q) = (self.one_of(maps), self.one_of(maps));
        let (x, y) = (self.one_of(lists), self.one_of(lists));
        let n = self.rng.below(9);
        format!("work{which}({r}, {q}, {x}, {y}, {n})")
    }

    fn function(&mut self, k: u64) -> String {
        self.left = 10 + self.rng.below(22);
        let mut out = vec![
            format!("pull work{k}(r, q, x0, y0, n0) {{"),
            "roll x = x0".to_string(),
            "roll y = y0".to_string(),
            "roll n = n0".to_string(),
            "roll s = q".to_string(),
            "roll z = r.l".to_string(),
            "roll o = r.o".to_string(),
            "roll u = n".to_string(),
            "roll v = 0".to_string(),
            "roll t = r.t".to_string(),
            "roll h = null".to_string(),
        ];
        while self.left > 0 {
            let one = self.step(0);
            out.push(one);
        }
        out.push("snuff [u, v, t, len(x), len(y), len(z), h, z, o]\n}".to_string());
        out.join("\n")
    }

    /// Two to four statements, or fewer where the function has no more.
    fn some(&mut self, deep: u64) -> String {
        let n = 1 + self.rng.below(4);
        let all: Vec<String> = (0..n).map(|_| self.step(deep + 1)).collect();
        all.join("\n")
    }

    fn list(&mut self) -> &'static str {
        self.one_of(&[
            "x", "x", "y", "y", "z", "z", "r.l", "q.l", "s.l", "o.l", "gl", "r[\"l\"]", "s.o.l",
        ])
    }

    /// A list by a name of its own.
    fn named_list(&mut self) -> &'static str {
        self.one_of(&["x", "y", "z"])
    }

    fn map(&mut self) -> &'static str {
        self.one_of(&["r", "r", "q", "q", "s", "s", "o", "gr", "r.o", "all[u % 3]"])
    }

    fn outer(&mut self) -> &'static str {
        self.one_of(&["r", "q", "s", "gr", "all[0]", "all[v % 3]"])
    }

    fn number(&mut self) -> String {
        match self.rng.below(18) {
            0..=2 => self.one_of(&["u", "v", "n"]).to_string(),
            3 | 4 => format!("{}.n", self.map()),
            5 | 6 => format!("len({})", self.list()),
            7 => format!("{}[0]", self.list()),
            8 => {
                let l = self.named_list();
                format!("{l}[len({l}) - 1]")
            }
            9 => format!("last({})", self.list()),
            10 => format!("{}[u % 3]", self.list()),
            11 => format!("{}[\"n\"]", self.map()),
            12 => "gn".to_string(),
            13 => self.one_of(&["0.5", "7", "-1", "3.0"]).to_string(),
            14 | 15 => format!("({}?.g ?? {})", self.map(), self.rng.below(4)),
            _ => format!("{}", self.rng.below(6)),
        }
    }

    /// A number that stays small, whatever it is made of.
    fn sum(&mut self) -> String {
        let (a, b) = (self.number(), self.number());
        match self.rng.below(8) {
            0 => format!("{a} * {b} % 97"),
            1 => format!("({a} - {b}) % 50"),
            2 => format!("math.min({a}, {b})"),
            3 => format!("math.abs({a})"),
            4 => a,
            _ => format!("({a} + {b}) % 89"),
        }
    }

    fn condition(&mut self) -> String {
        match self.rng.below(14) {
            0 | 1 => format!("{} < {}", self.number(), self.number()),
            2 => format!("{} == {}", self.number(), self.number()),
            3 => format!("{} == {}", self.list(), self.list()),
            4 => format!("{} == {}", self.map(), self.map()),
            5 => self.list().to_string(),
            6 => format!("{} != null", self.one_of(&["h", "r.o", "s.t"])),
            7 => format!("t == \"{}\"", self.one_of(&["a", "ab", "", "b"])),
            8 => format!("{}.t == t", self.outer()),
            9 => "h".to_string(),
            10 => format!("{} % 2 == 0", self.one_of(&["u", "v", "n", "len(x)"])),
            11 => self.map().to_string(),
            12 => format!("not {} or {} > 3", self.map(), self.number()),
            _ => format!("u > 3 and {} < 20", self.one_of(&["v", "n", "len(y)"])),
        }
    }

    fn step(&mut self, deep: u64) -> String {
        self.left = self.left.saturating_sub(1);
        let nests = deep < 3 && self.left > 0;
        match self.rng.below(106) {
            // A key that comes and goes.
            100 | 101 => format!("{}.g = {}", self.map(), self.sum()),
            102 => {
                let map = self.map();
                format!("{map}.g = ({map}?.g ?? 1) + 1")
            }
            103 => format!("{}.remove(\"g\")", self.map()),
            104 => format!("h = {}?.g", self.map()),
            105 => format!("if {}?.g == null {{\nu = u + 1\n}}", self.map()),
            // Another name for something.
            0..=11 => {
                let to = self.named_list();
                match self.rng.below(5) {
                    0 => format!("{to} = [{}, {}]", self.sum(), self.number()),
                    _ => format!("{to} = {}", self.list()),
                }
            }
            12..=16 => format!("s = {}", self.outer()),
            17 | 18 => format!("o = {}.o", self.outer()),
            19 | 20 => format!("h = {}", self.one_of(&["x", "z", "r.l", "s", "null", "t", "u"])),
            // A list grows, shrinks, or gets another item.
            21..=30 => format!("{}.push({})", self.list(), self.sum()),
            31..=33 => format!("u = more({}, {})", self.list(), self.number()),
            34 | 35 => format!("v = less({})", self.list()),
            36 => {
                let l = self.named_list();
                format!("if len({l}) > 2 {{\nh = {l}.pop()\n}}")
            }
            37..=40 => format!("{}[0] = {}", self.list(), self.sum()),
            41 | 42 => {
                let l = self.named_list();
                format!("{l}[len({l}) - 1] = {}", self.number())
            }
            // A map gets another value, by a name or by a text, or one key more.
            43..=48 => format!("{}.n = {}", self.map(), self.sum()),
            49..=52 => format!("{}.l = {}", self.map(), self.list()),
            53 => format!("{}.l = [{}, 1]", self.map(), self.number()),
            54 | 55 => format!("{}.o = {{n: {}, l: {}}}", self.outer(), self.number(), {
                self.list()
            }),
            56 => format!("{}.t = t", self.outer()),
            57 | 58 => format!("{}[\"n\"] = {}", self.map(), self.number()),
            59 | 60 => format!("{}[\"k\" + str({})] = 1", self.map(), self.rng.below(9)),
            61 => format!("{}.n += {}", self.map(), self.number()),
            62 => format!("z = swapped({}, {})", self.map(), self.list()),
            63 => format!("h = put({}, {}).n", self.map(), self.number()),
            // What it saw.
            64..=71 => format!("u = {}", self.sum()),
            72..=77 => format!("v = {}", self.sum()),
            78 => format!("t = {}.t", self.outer()),
            79 => "t = \"a\"".to_string(),
            80 => format!("t = {}.t + \"b\"", self.outer()),
            // The script's own variables.
            81 | 82 => format!("gn = {}", self.sum()),
            83 => format!("v = count({})", self.rng.below(20)),
            84 => format!("gl = {}", self.list()),
            85 => format!("z = {}", self.one_of(&["gl", "gr.l"])),
            86 if self.made > 0 => {
                let which = self.rng.below(self.made);
                let maps = ["r", "q", "s", "gr"];
                let call = self.work(which, &maps, &["x", "y", "z", "gl"]);
                format!("h = {call}")
            }
            87..=91 if nests => format!("if {} {{\n{}\n}}", self.condition(), self.some(deep)),
            92 | 93 if nests => format!(
                "if {} {{\n{}\n}} else {{\n{}\n}}",
                self.condition(),
                self.some(deep),
                self.some(deep)
            ),
            94..=96 if nests => format!(
                "for i{deep} in 0..{} {{\nu = (u + i{deep}) % 40\n{}\n}}",
                1 + self.rng.below(4),
                self.some(deep)
            ),
            97 if nests => format!(
                "for e{deep} in {} {{\nv = (v + e{deep}) % 60\n{}\nif len(x) + len(y) + len(z) > 60 {{\nbreak\n}}\n}}",
                self.list(),
                self.some(deep)
            ),
            98 if nests => {
                let l = self.named_list();
                format!(
                    "while len({l}) < {} {{\n{l}.push(v)\n{}\nn = n + 1\nif n > 30 {{\nbreak\n}}\n}}",
                    2 + self.rng.below(5),
                    self.some(deep)
                )
            }
            99 if deep > 0 => format!("if {} {{\nsnuff [u, v, z]\n}}", self.condition()),
            _ => format!("u = {}", self.number()),
        }
    }
}
