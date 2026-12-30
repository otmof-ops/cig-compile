// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs whose objects are made of functions over variables they share.
//!
//! A maker has variables of its own and a few functions that read and write them. It
//! gives a map that has the functions under their names: a channel, a counter, a stack.
//! Small functions take such an object and call what lies in it. They are written where
//! they are called, and what they were given stays in the caller's register. Only the
//! machine code knows that (`crates/cig-codegen/src/splice.rs`, "lent"). Whoever else
//! runs an instruction of theirs has to find it where the call has it: the runtime, which
//! makes the first call of each function, and the interpreter behind a way out or an
//! error.
//!
//! So a maker's functions take nothing, one argument or two, call each other, grow a
//! list, change a field, or fail. Their names are fields of what they share as well, and
//! there a number or a bool lies under them. The small functions call one or two of them,
//! hand the object on, read it again behind the call or never, and put another in its
//! place. An object comes out of a variable, a list or straight from its maker, and one
//! small function gets objects of several makers. Now and then an object lacks a name, or
//! a call has an argument too many.
//!
//! In half of the programs the functions lie under the names of methods that every list or
//! text has (`len`, `push`), and change the object itself: a field that whoever calls them
//! has read already, or a new key, which moves all the others.
//!
//! `DIFF_OBJECTS_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk
//! like `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// The names of an object's functions, and how many arguments each takes.
const NAMES: [(&str, u64); 6] = [
    ("size", 0),
    ("take", 0),
    ("shut", 0),
    ("put", 1),
    ("next", 1),
    ("swap", 2),
];

/// The names of methods that they lie under in every other program, in the same order.
const METHODS: [&str; 6] = ["len", "pop", "keys", "push", "has", "replace"];

const CAUGHT: &str = "ashtray e {\nexhale e.kind, e.message, e.line\n}";

/// The statements of program `seed`: dropping any of the last ones leaves a
/// program.
pub fn program(seed: u64) -> Vec<String> {
    let mut itself = Rng::new(seed ^ 0x5E1F_0B1E);
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x0B1E_C75A),
        helpers: 0,
        itself: itself.chance(50).then_some(itself),
    };
    let mut out = Vec::new();
    let makers = 1 + g.rng.below(3);
    for k in 0..makers {
        out.push(g.maker(k));
    }
    let of: Vec<String> = (0..2 + g.rng.below(2))
        .map(|k| g.made(k % makers))
        .collect();
    out.push(format!("roll all = [{}]", of.join(", ")));
    for k in 0..2 + g.rng.below(3) {
        out.push(g.helper(k));
        g.helpers = k + 1;
    }
    out.push("roll o = all[0]".to_string());
    out.push("roll v = 0".to_string());
    if g.rng.chance(60) {
        out.push(g.work());
        for _ in 0..1 + g.rng.below(3) {
            let (from, n) = (g.object(), g.rng.below(6));
            out.push(format!("try {{\nexhale work({from}, {n})\n}} {CAUGHT}"));
        }
    }
    for _ in 0..3 + g.rng.below(5) {
        let one = g.at_the_top(makers);
        out.push(one);
    }
    let (size, shut) = (g.under("size"), g.under("shut"));
    out.push(format!(
        "for a in all {{\ntry {{\nexhale a.n, a.{size}(), a.{shut}()\n}} {CAUGHT}\n}}"
    ));
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("objects-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// How many small functions there are, which one that comes later may call.
    helpers: u64,
    /// The objects' functions have the names of methods and change the object itself: what
    /// says how. It's drawn apart, so that the other programs are what they were.
    itself: Option<Rng>,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    /// The name that the function `name` lies under in an object.
    fn under(&self, name: &'static str) -> &'static str {
        let at = NAMES.iter().position(|(one, _)| *one == name);
        match (&self.itself, at) {
            (Some(_), Some(at)) => METHODS[at],
            _ => name,
        }
    }

    fn made(&mut self, k: u64) -> String {
        let l = self.one_of(&["[]", "[1, 2]", "[3]", "[4, 0.5, 6]"]);
        format!("make{k}({}, {l})", self.rng.below(5))
    }

    /// A function that makes an object, with what the object's functions share.
    fn maker(&mut self, k: u64) -> String {
        let mut out = vec![
            format!("pull make{k}(n0, l0) {{"),
            "roll n = n0".to_string(),
            "roll l = l0".to_string(),
        ];
        if self.itself.is_some() {
            out.push("roll me = null".to_string());
        }
        let shared: Vec<String> = self
            .names(3)
            .into_iter()
            .map(|(name, _)| format!("{name}: {}", self.one_of(&["false", "n0", "2", "\"s\""])))
            .collect();
        out.push(format!("roll state = {{{}}}", shared.join(", ")));
        let all = self.names(5);
        let mut before: Vec<(&str, u64)> = Vec::new();
        for (name, takes) in &all {
            out.push(self.function(name, *takes, &before));
            before.push((name, *takes));
        }
        let mut under: Vec<String> = Vec::new();
        for (name, _) in &all {
            if !self.rng.chance(7) {
                under.push(format!("{}: {name}", self.under(name)));
            }
        }
        let at = self.rng.below(under.len() as u64 + 1) as usize;
        under.insert(at, "n: n0".to_string());
        out.push(match self.itself {
            Some(_) => format!("me = {{{}}}\nsnuff me\n}}", under.join(", ")),
            None => format!("snuff {{{}}}\n}}", under.join(", ")),
        });
        out.join("\n")
    }

    /// So many of the names, or more, in any order.
    fn names(&mut self, least: u64) -> Vec<(&'static str, u64)> {
        let mut all = NAMES.to_vec();
        for i in (1..all.len()).rev() {
            all.swap(i, self.rng.below(i as u64 + 1) as usize);
        }
        let n = least + self.rng.below(NAMES.len() as u64 - least + 1);
        all.truncate(n as usize);
        all
    }

    /// One of an object's functions: it reads and writes what the maker has.
    fn function(&mut self, name: &str, takes: u64, before: &[(&str, u64)]) -> String {
        let params = ["", "x", "x, y"][takes as usize];
        let mut out = vec![format!("pull {name}({params}) {{")];
        if let Some(itself) = &mut self.itself {
            out.extend(match itself.below(7) {
                0 | 1 => Some("me.n = me.n + 1".to_string()),
                2 => Some("me.n = [n]".to_string()),
                3 => Some("me[\"k${n}\"] = n\nme.n = n".to_string()),
                4 => Some("me = {n: me.n}".to_string()),
                _ => None,
            });
        }
        for _ in 0..self.rng.below(3) {
            let to = self.one_of(&["size", "take", "shut", "put", "next"]);
            let v = self.inner(takes);
            out.push(match self.rng.below(12) {
                0 | 1 => format!("n = (n + {v}) % 40"),
                2 | 3 => format!("l.push({v})"),
                4 | 5 => format!("state.{to} = {v}"),
                6 => {
                    let also = if to == "shut" { "size" } else { "shut" };
                    format!("state = {{{to}: {v}, {also}: n > 3}}")
                }
                7 => format!("if state?.{to} == true {{\ncough \"{to}\"\n}}"),
                8 => "if n > 30 {\ncough {code: \"E1\", message: \"n is ${n}\"}\n}".to_string(),
                9 => format!("l = [{v}, n]"),
                10 => format!("if len(l) > {} {{\nl.pop()\n}}", self.rng.below(4)),
                _ => format!("state.{to} = true"),
            });
        }
        let gives = match self.rng.below(10) {
            0..=2 => format!(
                "state?.{}",
                self.one_of(&["size", "take", "shut", "put", "next"])
            ),
            3 => "len(l)".to_string(),
            4 => "l".to_string(),
            5 => "l[0]".to_string(),
            6 | 7 if !before.is_empty() => {
                let (other, takes) = before[self.rng.below(before.len() as u64) as usize];
                let args: Vec<String> = (0..takes).map(|_| self.inner(0)).collect();
                format!("{other}({})", args.join(", "))
            }
            _ => self.inner(takes),
        };
        if !self.rng.chance(8) {
            out.push(format!("snuff {gives}"));
        }
        out.push("}".to_string());
        out.join("\n")
    }

    /// A value inside a maker's function that takes so many arguments.
    fn inner(&mut self, takes: u64) -> String {
        match self.rng.below(8) {
            0 | 1 => "n".to_string(),
            2 | 3 if takes > 0 => "x".to_string(),
            4 if takes > 1 => "y".to_string(),
            5 => "len(l)".to_string(),
            _ => self.rng.below(7).to_string(),
        }
    }

    /// A call of one of the functions in `o`.
    fn call(&mut self, o: &str, x: &str) -> String {
        let (name, takes) = NAMES[self.rng.below(NAMES.len() as u64) as usize];
        let name = self.under(name);
        let takes = match self.rng.chance(3) {
            true => (takes + 1) % 3,
            false => takes,
        };
        let args: Vec<String> = (0..takes)
            .map(|_| match self.rng.chance(60) {
                true => x.to_string(),
                false => self.rng.below(5).to_string(),
            })
            .collect();
        format!("{o}.{name}({})", args.join(", "))
    }

    /// Something of the object `o` or of `x`, or what a small function makes of them.
    fn asked(&mut self, o: &str, x: &str) -> String {
        if self.itself.as_mut().is_some_and(|itself| itself.chance(35)) {
            // What it has in front of a call and behind it, where one place reads both.
            return format!("[{o}.n, {}, {o}.n]", self.call(o, x));
        }
        match self.rng.below(12) {
            0..=6 => self.call(o, x),
            7 | 8 if self.helpers > 0 => {
                format!("ask{}({o}, {x})", self.rng.below(self.helpers))
            }
            9 => format!("{o}.n"),
            10 => format!("[{}, {}]", self.call(o, x), self.call(o, x)),
            _ => x.to_string(),
        }
    }

    /// A small function: it takes an object and a value.
    fn helper(&mut self, k: u64) -> String {
        let mut out = vec![format!("pull ask{k}(o, x) {{")];
        for _ in 0..self.rng.below(3) {
            let what = self.asked("o", "x");
            out.push(match self.rng.below(9) {
                0 | 1 => format!("if {what} {{\nsnuff {}\n}}", self.asked("o", "x")),
                2 => format!("if {what} == 1 {{\ncough \"one\"\n}}"),
                3 => format!("x = {what}"),
                4 => "o = all[x % len(all)]".to_string(),
                5 => format!("if o?.{} == null {{\nsnuff 0\n}}", self.name()),
                6 => format!("for i in 0..2 {{\n{}\n}}", self.call("o", "i")),
                _ => self.call("o", "x"),
            });
        }
        out.push(format!("snuff {}\n}}", self.asked("o", "x")));
        out.join("\n")
    }

    fn name(&mut self) -> &'static str {
        let name = NAMES[self.rng.below(NAMES.len() as u64) as usize].0;
        self.under(name)
    }

    /// An object, where the program's own variables are in reach.
    fn object(&mut self) -> String {
        match self.rng.below(5) {
            0 => "all[0]".to_string(),
            1 => "all[len(all) - 1]".to_string(),
            _ => "o".to_string(),
        }
    }

    /// A larger function with a loop.
    fn work(&mut self) -> String {
        let mut out = vec![
            "pull work(o, n) {".to_string(),
            "roll seen = []".to_string(),
            "for i in 0..n {".to_string(),
            "stick p = all[i % len(all)]".to_string(),
        ];
        for _ in 0..1 + self.rng.below(4) {
            let of = self.one_of(&["o", "o", "p"]);
            let what = self.asked(of, "i");
            out.push(match self.rng.below(5) {
                0 => format!("if {what} == null {{\nseen.push(i)\n}}"),
                1 => {
                    format!("try {{\nseen.push({what})\n}} ashtray e {{\nseen.push(e.message)\n}}")
                }
                2 => "o = p".to_string(),
                _ => format!("seen.push({what})"),
            });
        }
        out.push("}\nsnuff seen\n}".to_string());
        out.join("\n")
    }

    fn at_the_top(&mut self, makers: u64) -> String {
        let o = self.object();
        match self.rng.below(12) {
            0 => format!("o = all[{}]", self.rng.below(2)),
            1 => {
                let k = self.rng.below(makers);
                format!("o = {}", self.made(k))
            }
            2 => {
                let k = self.rng.below(makers);
                let made = self.made(k);
                format!("try {{\nexhale {}\n}} {CAUGHT}", self.asked(&made, "2"))
            }
            3..=5 => {
                let what = self.asked("all[i % len(all)]", "i");
                let n = 1 + self.rng.below(4);
                format!("for i in 0..{n} {{\ntry {{\nexhale {what}\n}} {CAUGHT}\n}}")
            }
            6 => {
                let what = self.asked(&o, "3");
                format!("try {{\nv = {what}\nexhale v\n}} {CAUGHT}")
            }
            _ => {
                let what = self.asked(&o, "1");
                format!("try {{\nexhale {what}\n}} {CAUGHT}")
            }
        }
    }
}
