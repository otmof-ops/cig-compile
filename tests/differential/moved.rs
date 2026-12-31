// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs in which values change places.
//!
//! Records hang on each other in the items of a list and in fields. A program swaps two items,
//! takes the first record of a chain away and puts it in front of another, turns three items
//! round, moves all of a list up by one, or lets one sink in a heap. Machine code takes the holder
//! along with such a value (cig-compile's decision 0054), and counts nothing.
//!
//! What the programs look for is a value with a holder too few, which goes while somebody has it,
//! and one with a holder too many, which never goes. So between the two halves of a move there is
//! something now and then: a number of another kind, on which machine code leaves; an error, which
//! somebody catches; a read of the value that moves, or of what hangs on it; and a write that takes
//! it from one of its two places. The two places may be the same one. Not all records have their
//! fields in the same order, so where one lies may have to be looked for. A text of two bytes a
//! character and a list are what nobody else has.
//!
//! `DIFF_MOVED_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// What a move is made of where a function does a part of it. The ones without a loop lie in place
/// where they are called.
const FUNCTIONS: [&str; 11] = [
    "pull node(v, next) {\nsnuff {v: v, next: next}\n}",
    "pull odd_one(v, next) {\nif v % 2 == 0 { snuff {next: next, v: v} }\nsnuff {w: v, v: v, next: next}\n}",
    "pull take(l, i) {\nstick top = l[i]\nif top == null { cough \"none\" }\nl[i] = top.next\ntop.next = null\nsnuff top\n}",
    "pull put(l, i, one) {\nstick top = l[i]\nif top != null and one.v == top.v { cough \"twice\" }\none.next = top\nl[i] = one\n}",
    "pull swap(l, i, j) {\nstick was = l[i]\nl[i] = l[j]\nl[j] = was\n}",
    "pull turn_round(one) {\nroll last = null\nroll at = one\nfor k in 0..4 {\nif at == null { break }\nstick next = at.next\nat.next = last\nlast = at\nat = next\n}\nsnuff last\n}",
    "pull sink(l, one) {\nroll i = 0\nwhile true {\nroll child = 2 * i + 1\nif child >= l.len() { break }\nif child + 1 < l.len() and l[child + 1].v < l[child].v { child += 1 }\nif l[child].v >= one.v { break }\nl[i] = l[child]\ni = child\n}\nl[i] = one\n}",
    "pull rise(l, one) {\nroll i = l.len() - 1\nwhile i > 0 {\nstick up = math.floor((i - 1) / 2)\nif l[up].v <= one.v { break }\nl[i] = l[up]\ni = up\n}\nl[i] = one\n}",
    "pull weighs(v) {\nif v == null { snuff 1 }\nsnuff len(v)\n}",
    "pull clears(o, l, k) {\no.x = \"x\"\nl[k % 3] = {v: k, next: null}\nroll sum = 0\nfor i in 0..3 { sum += i }\nsnuff sum\n}",
    "pull hands(o, v) {\nstick was = o.x\no.x = v\nsnuff was\n}",
];

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x3070_ED5E),
        many: 0,
        loops: 0,
    };
    let mut out: Vec<String> = FUNCTIONS.iter().map(|f| f.to_string()).collect();
    for k in 0..1 + g.rng.below(2) {
        out.push(g.work(k));
        out.push(format!(
            "for turn in 0..14 {{\n\
             stick xs = [node(turn, node(1, null)), odd_one(turn, node(2, null)), null, node(\"é${{turn}}\", node(4, node([5], null)))]\n\
             stick ys = [\"ä${{turn}}\", [turn], node(6, null), \"y\"]\n\
             stick heap = [node(1, null), node(3, null), node(2, null), node(7, null), node(4, null), node(9, null)]\n\
             stick o = {{x: node(8, null), y: \"ö${{turn}}\", n: 1, m: 2}}\n\
             try {{ exhale work_{k}(xs, ys, heap, o, turn % 5) }} ashtray e {{ exhale e.message }}\n\
             exhale [xs, ys, heap, o]\n\
             }}"
        ));
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("moved-random/{seed}"), stmts)
}

/// Where a statement stands: the counter of its loop, and how deep it is.
#[derive(Clone, Copy)]
struct At<'a> {
    counter: &'a str,
    deep: u64,
}

struct Gen {
    rng: Rng,
    /// How many variables there are.
    many: u64,
    /// How many loops so far have a counter of their own.
    loops: u64,
}

impl Gen {
    fn one<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.rng.below(all.len() as u64) as usize]
    }

    fn any(&mut self) -> String {
        format!("v{}", self.rng.below(self.many))
    }

    /// The index of an item. All lists have four at the least.
    fn index(&mut self, i: &str) -> String {
        match self.rng.below(10) {
            0..=2 => "0".to_string(),
            3 | 4 => "1".to_string(),
            5 => "3".to_string(),
            6 | 7 => format!("{i} % 4"),
            8 => format!("({i} + 1) % 4"),
            _ => "k".to_string(),
        }
    }

    /// A place, which has a record as a rule.
    fn place(&mut self, i: &str) -> String {
        match self.rng.below(10) {
            0..=3 => format!("xs[{}]", self.index(i)),
            4 => format!("ys[{}]", self.index(i)),
            5 | 6 => "o.x".to_string(),
            7 => "o.y".to_string(),
            _ => format!("{}.next", self.any()),
        }
    }

    /// What nobody else has, but for the last one.
    fn made(&mut self, i: &str) -> String {
        match self.rng.below(7) {
            6 => format!("odd_one({i}, {})", self.any()),
            0 | 1 => format!("node({i}, null)"),
            2 => format!("{{v: {i}, next: {}}}", self.any()),
            3 => format!("\"ü${{{i}}}\""),
            4 => format!("[{i}, {}]", self.any()),
            _ => "null".to_string(),
        }
    }

    /// What stands between the two halves of a move: mostly nothing.
    fn between(&mut self, i: &str, moves: &str) -> String {
        let said = match self.rng.below(20) {
            0 => "said += o.n".to_string(),
            1 => "said = said + o.m * 2".to_string(),
            2 => format!("o.m = {i}"),
            3 => format!("said += xs[{}].v", self.index(i)),
            4 => format!("{} = {moves}", self.any()),
            5 => format!("said += weighs({moves})"),
            6 => format!("{} = {moves}.next", self.any()),
            7 => format!("if {i} % 2 == 0 {{ said += 1 }}"),
            8 => format!("{} = {}", self.place(i), self.made(i)),
            9 => format!("if {i} == 3 {{ cough \"between\" }}"),
            10 => format!("o.n = {}", self.one(&["1.5", "2", "\"s\""])),
            _ => return String::new(),
        };
        format!("{said}\n")
    }

    /// One statement, or the few that a move takes.
    fn step(&mut self, at: At) -> String {
        let (i, v, w) = (at.counter, self.any(), self.any());
        let l = self.one(&["xs", "xs", "ys", "heap"]);
        let (p, q) = (self.index(i), self.index(i));
        match self.rng.below(100) {
            0..=13 => {
                let between = self.between(i, &v);
                format!("{v} = {l}[{p}]\n{l}[{p}] = {l}[{q}]\n{between}{l}[{q}] = {v}")
            }
            14..=23 => {
                let between = self.between(i, &v);
                let last = self.one(&["null", "null", "null", &w, "o.x"]).to_string();
                format!(
                    "{v} = xs[{p}]\nif {v} != null {{\nxs[{p}] = {v}.next\n{between}{v}.next = {last}\n}}"
                )
            }
            24..=31 => {
                let between = self.between(i, &w);
                format!("{w} = node({i}, null)\n{w}.next = xs[{p}]\n{between}xs[{p}] = {w}")
            }
            32..=39 => {
                let (one, other) = (self.place(i), self.place(i));
                let between = self.between(i, &v);
                format!("{v} = {one}\n{one} = {other}\n{between}{other} = {v}")
            }
            40..=42 => {
                let between = self.between(i, &v);
                format!("{v} = {l}[0]\n{l}[0] = {l}[1]\n{l}[1] = {l}[3]\n{between}{l}[3] = {v}")
            }
            // Two neighbors, whose index is worked out for each half.
            43 | 44 => {
                let between = self.between(i, &v);
                self.loops += 1;
                let at = format!("at{}", self.loops);
                let far = format!("{at} + {}", self.one(&["1", "1", "2"]));
                let (x, y) = match self.rng.chance(50) {
                    true => (&at, &far),
                    false => (&far, &at),
                };
                format!(
                    "stick {at} = {i} % 2\n{v} = {l}[{x}]\n{l}[{x}] = {l}[{y}]\n{between}{l}[{y}] = {v}"
                )
            }
            45..=49 => {
                let between = self.between("j", &v);
                format!(
                    "{v} = {l}[0]\nfor j in 0..3 {{\n{l}[j] = {l}[j + 1]\n{between}}}\n{l}[3] = {v}"
                )
            }
            50..=54 => {
                let between = self.between("j", &v);
                self.loops += 1;
                let at = format!("at{}", self.loops);
                format!(
                    "{v} = {l}[3]\nroll {at} = 3\nwhile {at} > 0 {{\nstick j = {at}\n{l}[j] = {l}[j - 1]\n{between}{at} = j - 1\n}}\n{l}[0] = {v}"
                )
            }
            55..=59 => {
                let (one, other) = (self.place(i), self.place(i));
                format!("{one} = {other}\n{}{other} = null", self.between(i, &v))
            }
            60..=68 => match self.rng.below(6) {
                0 => format!("put(xs, {p}, take(xs, {q}))"),
                1 => format!("swap({l}, {p}, {q})"),
                2 => format!("xs[{p}] = turn_round(xs[{p}])"),
                3 => format!("sink(heap, node({i} + 3, null))"),
                4 => format!("rise(heap, node({i}, null))"),
                _ => format!("{v} = hands(o, {w})"),
            },
            69..=72 => format!("said += clears(o, {l}, {i})"),
            73..=78 => format!("{v} = {}", self.place(i)),
            79..=81 => format!("{} = {v}", self.place(i)),
            82..=85 => format!("{v} = {}", self.made(i)),
            86..=88 => format!("said += weighs({v})"),
            89 => format!("if {v} == {w} {{ said += 1 }}"),
            90..=93 if at.deep < 3 => {
                let inner = At {
                    deep: at.deep + 1,
                    ..at
                };
                let steps = self.steps(1, 3, inner);
                format!("try {{\n{steps}\n}} ashtray {{\nsaid += 1\n}}")
            }
            94..=96 if at.deep < 3 => {
                let test = self.one(&["% 2 == 0", "% 2 == 1", "% 3 == 0"]);
                let inner = At {
                    deep: at.deep + 1,
                    ..at
                };
                let (yes, no) = (self.steps(1, 2, inner), self.steps(1, 2, inner));
                format!("if {i} {test} {{\n{yes}\n}} else {{\n{no}\n}}")
            }
            _ if at.deep < 2 && i != "g" => {
                let counter = if i == "i" { "h" } else { "g" };
                let inner = At {
                    counter,
                    deep: at.deep + 1,
                };
                let steps = self.steps(1, 3, inner);
                format!(
                    "for {counter} in 0..{} {{\n{steps}\n}}",
                    2 + self.rng.below(3)
                )
            }
            _ => "said += o.m".to_string(),
        }
    }

    fn steps(&mut self, least: u64, most: u64, at: At) -> String {
        let n = least + self.rng.below(most - least + 1);
        let all: Vec<String> = (0..n).map(|_| self.step(at)).collect();
        all.join("\n")
    }

    /// A function with moves in a loop, and beside it.
    fn work(&mut self, number: u64) -> String {
        self.many = 2 + self.rng.below(3);
        let mut out = vec![
            format!("pull work_{number}(xs, ys, heap, o, n) {{"),
            "roll said = 0\nstick k = n % 4".to_string(),
        ];
        for v in 0..self.many {
            let first = self.one(&["xs[0]", "xs[1]", "o.x", "node(n, null)", "null", "ys[1]"]);
            out.push(format!("roll v{v} = {first}"));
        }
        let straight = At {
            counter: "n",
            deep: 1,
        };
        for _ in 0..1 + self.rng.below(5) / 3 {
            out.push(self.steps(0, 3, straight));
            let body = At {
                counter: "i",
                deep: 0,
            };
            out.push(format!("for i in 0..n {{\n{}\n}}", self.steps(1, 5, body)));
        }
        out.push(self.steps(0, 2, straight));
        let values: Vec<String> = (0..self.many).map(|v| format!("v{v}")).collect();
        out.push(format!("snuff [said, {}]", values.join(", ")));
        out.push("}".to_string());
        out.join("\n")
    }
}
