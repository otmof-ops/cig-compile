// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs of functions that call themselves twice or more, and soon end for some
//! arguments.
//!
//! Each begins with a test of its arguments, or does something in front of it. The short
//! side writes to an object, raises or gives something back, and the long one calls the
//! function again, with values that go down as they are, are swapped or made anew. A call
//! goes by index, inside of others, and in a `try` around the whole or in none.
//!
//! What they look for is a short way that is taken in the caller's place
//! (`crates/cig-codegen/src/splice.rs`) and does more, less or something else than the
//! function would: something in front of the test done twice, a step that counts twice, an
//! error that comes from the wrong place, a value that goes on the way.
//!
//! `DIFF_TREES_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// What the functions write to, and what they call.
const FIRST: [&str; 3] = [
    "stick o = {n: 0, last: null, all: []}",
    "pull notes(o, x) {\no.n += 1\no.last = x\n}",
    "pull adds(a, b) { snuff a + b }",
];

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x7EE5_0FE1),
    };
    let mut out: Vec<String> = FIRST.iter().map(|line| line.to_string()).collect();
    for f in 0..1 + g.rng.below(4) / 3 {
        out.push(g.function(f));
        let top = 6 + g.rng.below(4);
        let text = g.one(&["\"text\"", "[3]", "[1, 2, 3]"]);
        let n = g.one(&["n", "n", "n", "n + 0.5"]);
        out.push(format!(
            "for n in 0..{top} {{\ntry {{\nexhale f{f}({n}, n % 5, [n, 2], {text}), o.n, o.last\n}} ashtray e {{\nexhale e.message, o.n\n}}\n}}"
        ));
        if g.rng.chance(35) {
            let n = g.one(&["3", "4", "5"]);
            let k = g.one(&["1", "2", "null", "4"]);
            let v = g.one(&["[1, 2]", "[]", "null"]);
            out.push(format!("exhale f{f}({n}, {k}, {v}, [0])"));
        }
    }
    out.push("exhale o.n, o.last, len(o.all)".to_string());
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("trees-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
}

impl Gen {
    fn one<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.rng.below(all.len() as u64) as usize]
    }

    /// `pull f(n, k, v, w)`: `n` goes down, `k` is another number, and `v` and `w` are values
    /// that own memory.
    fn function(&mut self, f: u64) -> String {
        let mut out = vec![format!("pull f{f}(n, k, v, w) {{")];
        // Every call does this, whichever way it goes.
        for n in 0..self.rng.below(4) / 2 {
            let first = [
                "o.n += 1",
                "o.last = n",
                &format!("stick a{n} = k + 1"),
                "notes(o, k)",
                "k = k % 7",
                "o.last = v",
            ];
            out.push(self.one(&first).to_string());
        }
        let least = self.one(&["0", "1", "1", "1", "0", "k", "1.5"]);
        let test = self
            .one(&["n <= {}", "n < {} + 1", "n <= {}", "{} >= n"])
            .replace("{}", least);
        let (short, long) = (self.short(), self.long(f));
        out.push(match self.rng.below(10) {
            0..=5 => format!("if {test} {{\n{short}\n}}\n{long}"),
            6 | 7 => format!("if {test} {{\n{short}\n}} else {{\n{long}\n}}"),
            _ => format!("if not ({test}) {{\n{long}\n}}\n{short}"),
        });
        out.push("}".to_string());
        out.join("\n")
    }

    /// The side on which it ends.
    fn short(&mut self) -> String {
        let mut out = Vec::new();
        for n in 0..self.rng.below(5) / 2 {
            let made = format!("stick b{n} = [n, k]\no.last = b{n}");
            let does = [
                "o.n += 1",
                "notes(o, v)",
                "notes(o, n)",
                "o.last = w",
                "if k > 3 { cough \"at ${n}\" }",
                "o.n += n",
                "o.last = [v, n]",
                &made,
            ];
            out.push(self.one(&does).to_string());
        }
        let gives = [
            "1",
            "n",
            "k",
            "v[0]",
            "len(w)",
            "adds(n, k)",
            "n + k",
            "0",
            "o.n",
            "len(v) + n",
            "v[1] * 2",
        ];
        out.push(format!("snuff {}", self.one(&gives)));
        out.join("\n")
    }

    /// The side on which it calls itself, `f` by number.
    fn long(&mut self, f: u64) -> String {
        let (mut out, mut sum) = (Vec::new(), Vec::new());
        for c in 0..2 + self.rng.below(5) / 4 {
            if self.rng.chance(35) {
                let made = format!("stick c{c} = [n, {c}]\no.last = c{c}");
                let between = [
                    "o.n += 1",
                    "notes(o, w)",
                    "o.all.push(n)",
                    "o.last = v",
                    &made,
                ];
                out.push(self.one(&between).to_string());
            }
            if self.rng.chance(30) {
                out.push(format!("if k % 2 == {} {{ o.n += 1 }}", c % 2));
            }
            let args = [
                self.one(&["n - 1", "n - 1", "n - 2"]),
                self.one(&["k", "k + 1", "n", "k % 3", "k"]),
                self.one(&["v", "v", "w", "[n, k]"]),
                self.one(&["w", "v", "w", "[k]", "\"t${n}\""]),
            ];
            out.push(format!("stick r{c} = f{f}({})", args.join(", ")));
            sum.push(format!("r{c}"));
        }
        let sum = sum.join(" + ");
        let gives = [
            sum.clone(),
            format!("{sum} + len(v)"),
            format!("({sum}) % 1000003"),
            format!("{sum} + v[0]"),
        ];
        let gives: Vec<&str> = gives.iter().map(String::as_str).collect();
        out.push(format!("snuff {}", self.one(&gives)));
        out.join("\n")
    }
}
