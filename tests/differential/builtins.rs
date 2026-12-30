// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs that call builtins as values.
//!
//! `len` is a value like any function. A program keeps it in a variable, a list or a
//! map, gives it to a function, captures it, maps a list with it, and calls it from
//! there. Machine code doesn't know whom such a call calls. A function of the script's
//! takes over what it is given and lets go of it. A builtin reads that where it lies and
//! leaves it there, and the runtime makes the call. What the programs look for is a body
//! that goes on behind the one as behind the other: with a list in a register that it
//! takes for empty, or with nothing where it looks for one.
//!
//! So each call may be of a builtin, of a function of the script's or of a closure over
//! either, and in a loop it is now the one and now the other. They are given lists, maps
//! and texts that were just made, that a variable has, or that a field or an item lends.
//! Behind the calls the program makes new lists and maps for other variables, whose
//! registers lie where the arguments lay, and calls functions that have many registers.
//! Once in a while a call gives one argument too many or one of a wrong kind, and that
//! error is caught where it comes up, further out, or nowhere.
//!
//! `DIFF_BUILTINS_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk
//! like `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// The builtins that take a list, a map or a text, whichever it is.
const ANY: [&str; 6] = ["len", "str", "repr", "bool", "type_of", "json.stringify"];
/// The ones that take a map alone.
const OF_MAPS: [&str; 3] = ["keys", "values", "entries"];
/// Functions of the script's that take the same as [`ANY`]: small ones, one that has a
/// loop, one that keeps what it is given, and one that calls a builtin itself.
const OWN: [&str; 6] = [
    "pull own0(x) {\nsnuff len(x)\n}",
    "pull own1(x) {\nsnuff [type_of(x), 1]\n}",
    "pull own2(x) {\nroll n = 0\nfor k in 0..2 {\nroll a = [k, x]\nn += len(a)\n}\nsnuff n\n}",
    "pull own3(x) {\nlast = [x]\nsnuff len(last)\n}",
    "pull own4(x) {\nstick f = len\nstick a = [x, x]\nsnuff f(a) + f(x)\n}",
    "pull own5(x) {\nx = {was: type_of(x)}\nsnuff x\n}",
];
/// A function that fills more registers than most have.
const WIDE: &str = "pull wide(i) {\nroll n = 0\nfor k in 0..2 {\nroll a = [i]\nroll b = [a, k]\nroll c = {b: b}\nroll d = [c, a]\nroll e = \"${i} ${k}\"\nroll f = [d, e]\nroll g = {f: f, a: a}\nroll h = [g]\nn += len(a) + len(b) + len(c) + len(d) + len(e) + len(f) + len(g) + len(h)\n}\nsnuff n\n}";
/// Functions that call what they are given: in the last place, with more behind it,
/// twice, and one inside of the other.
const BY: [&str; 4] = [
    "pull by0(f, x) {\nsnuff f(x)\n}",
    "pull by1(f, x) {\nstick r = f(x)\nstick a = [x, 1]\nstick b = [a]\nsnuff [len(b), type_of(r)]\n}",
    "pull by2(f, x) {\nstick a = f(x)\nstick b = f([x])\nsnuff [type_of(a), type_of(b)]\n}",
    "pull by3(f, x) {\nsnuff type_of(f([f(x), x]))\n}",
];

const CAUGHT: &str = "ashtray e {\nexhale e.kind, e.message, e.line\n}";

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x3C91_B71E),
        errors: false,
        names: 0,
    };
    g.errors = g.rng.chance(30);
    let mut out = vec!["roll last = null".to_string()];
    out.extend(OWN.iter().chain(&BY).chain([&WIDE]).map(|f| f.to_string()));
    out.push(format!(
        "pull pick(i) {{\nif i % 2 == 0 {{\nsnuff {}\n}}\nsnuff {}\n}}",
        g.function(),
        g.function()
    ));
    out.push(
        "pull keeps(f) {\nroll n = 0\nsnuff pack(x) {\nn += 1\nstick r = f(x)\nsnuff [n, r]\n}\n}"
            .to_string(),
    );
    out.push(format!("stick kept = keeps({})", g.function()));
    let many = 1 + g.rng.below(3);
    for k in 0..many {
        out.push(g.work(k));
    }
    for _ in 0..2 + g.rng.below(4) {
        let one = g.at_the_top(many);
        out.push(one);
    }
    out.push("exhale last".to_string());
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("builtins-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// Some calls are given what they don't take.
    errors: bool,
    /// How many variables were declared in the loops so far.
    names: u64,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    /// The name of a function that takes a list, a map or a text.
    fn function(&mut self) -> String {
        match self.rng.below(10) {
            0..=5 => self.one_of(&ANY).to_string(),
            _ => format!("own{}", self.rng.below(OWN.len() as u64)),
        }
    }

    /// The same as a value: one that a name has, or one that lies somewhere.
    fn value(&mut self) -> String {
        match self.rng.below(9) {
            0 | 1 => "f".to_string(),
            2 => "g".to_string(),
            3 => "fs[i % 3]".to_string(),
            4 => "o.go".to_string(),
            5 => "pick(i)".to_string(),
            6 => "kept".to_string(),
            _ => self.function(),
        }
    }

    /// Something to give a function: just made, of a variable, or of what one has.
    fn given(&mut self) -> String {
        match self.rng.below(16) {
            0..=2 => "[i, t]".to_string(),
            3 => "[[i], a]".to_string(),
            4 | 5 => "a".to_string(),
            6 => "m".to_string(),
            7 => "m.v".to_string(),
            8 => "s".to_string(),
            9 => "\"x${i}\"".to_string(),
            10 => "{k: i, v: [i]}".to_string(),
            11 => "l[i % 2]".to_string(),
            12 => "[r]".to_string(),
            13 => "l".to_string(),
            14 if self.errors => self.one_of(&["i", "null", "len"]).to_string(),
            _ => "[i]".to_string(),
        }
    }

    /// A call, with another one in it now and then.
    fn call(&mut self, deep: u64) -> String {
        let x = match deep < 2 && self.rng.chance(20) {
            true => format!("[{}]", self.call(deep + 1)),
            false => self.given(),
        };
        match self.rng.below(16) {
            0..=3 => format!("f({x})"),
            4 | 5 => format!("g({x})"),
            6 | 7 => format!("fs[i % 3]({x})"),
            8 => format!("o.go({x})"),
            9..=11 => {
                let (by, f) = (self.rng.below(BY.len() as u64), self.value());
                format!("by{by}({f}, {x})")
            }
            12 => format!("pick(i)({x})"),
            13 => format!("kept({x})"),
            14 if self.errors => format!("f({x}, i)"),
            _ => {
                let of = self.one_of(&OF_MAPS);
                format!("by0({of}, {{k: {x}, i: i}})")
            }
        }
    }

    /// One statement of a loop's turn, over the list `a`, the map `m`, the text `s`,
    /// the number `t`, the functions `f`, `g`, `fs` and `o.go`, and `r`, which has what
    /// the last call gave.
    fn step(&mut self, deep: u64) -> String {
        let call = self.call(0);
        match self.rng.below(26) {
            0..=3 => format!("r = {call}"),
            4 | 5 => format!("t += len(str({call}))"),
            6 => format!("out.push({call})"),
            7 => format!("a = [i, type_of({call})]"),
            8 => format!("a = [i]\nr = {call}\na = [a, i]"),
            9 => format!(
                "s = \"${{{}}}\"",
                call.replace('"', "'").replace("'x${i}'", "s")
            ),
            10 => format!("m = {{k: {call}, v: [i]}}"),
            11 => call,
            12 => format!("f = {}", self.value()),
            13 => format!("o.go = {}", self.function()),
            14 => "t += wide(i)".to_string(),
            15 | 16 => {
                let f = self.value();
                let how = self.one_of(&["map", "filter", "sort_by"]);
                format!("r = [[i, 2], [1], a].{how}({f})")
            }
            17 => format!(
                "for x in [[i], a, l].map({}) {{\nout.push(x)\n}}",
                self.value()
            ),
            18 if deep < 2 => {
                let (one, other) = (self.step(deep + 1), self.step(deep + 1));
                format!("if i % 2 == 0 {{\n{one}\n}} else {{\n{other}\n}}")
            }
            19 if deep < 2 => {
                let one = self.step(deep + 1);
                format!("for j in 0..2 {{\n{one}\n}}")
            }
            20 | 21 if self.errors && deep < 2 => {
                let one = self.step(deep + 1);
                format!("try {{\n{one}\n}} ashtray e {{\nout.push(e.kind)\n}}")
            }
            22 => {
                self.names += 1;
                let (b, c) = (format!("b{}", self.names), format!("c{}", self.names));
                format!("r = {call}\nstick {b} = [r, i]\nstick {c} = [{b}, {b}]\nt += len({c}) + len({b})")
            }
            23 => format!("l = [{call}, a]"),
            _ => format!("r = {call}\nt += 1"),
        }
    }

    /// A function with a loop that calls all of it. What it has grown to is cut off at the
    /// end of a turn.
    fn work(&mut self, k: u64) -> String {
        let of = [(); 6].map(|()| self.function());
        let mut out = vec![
            format!("pull work{k}(n, a, m) {{"),
            "roll t = 0\nroll r = null\nroll s = \"s\"\nroll l = [[1], \"b\"]\nroll out = []"
                .into(),
            format!("roll f = {}\nstick g = {}", of[0], of[1]),
            format!("stick fs = [{}, {}, {}]", of[2], of[3], of[4]),
            format!("stick o = {{n: 1, go: {}}}", of[5]),
            "for i in 0..n {".to_string(),
        ];
        for _ in 0..2 + self.rng.below(5) {
            out.push(self.step(0));
        }
        out.push("if len(str([a, m, r, s, l])) > 400 {\na = [i]\nm = {k: i, v: [i]}\nr = null\ns = \"s\"\nl = [[1], \"b\"]\n}".to_string());
        out.push("}".to_string());
        out.push("stick i = n".to_string());
        if self.rng.chance(40) {
            out.push(self.step(1));
        }
        out.push(match self.rng.below(4) {
            0 => format!("snuff {}", self.call(1)),
            _ => "snuff [t, str(r), s, str(a), str(m), str(l), str(out)]".to_string(),
        });
        out.push("}".to_string());
        out.join("\n")
    }

    fn at_the_top(&mut self, many: u64) -> String {
        let (k, n) = (self.rng.below(many), 1 + self.rng.below(12));
        let work = format!("work{k}({n}, [{n}], {{k: 1, v: [2]}})");
        match self.rng.below(8) {
            0 => format!("exhale {work}"),
            1 => {
                let f = self.function();
                format!("for x in [[1], \"ab\", {{k: 1}}] {{\ntry {{\nexhale {f}(x), by1({f}, x)\n}} {CAUGHT}\n}}")
            }
            _ => format!("try {{\nexhale {work}\n}} {CAUGHT}"),
        }
    }
}
