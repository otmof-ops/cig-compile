// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs in which the last holder of something goes.
//!
//! Machine code counts a value that owns memory only where it has to: what a
//! register got from a field, an item or another register is lent, and somebody
//! else holds it (`crates/cig-codegen/src/body/walk.rs`). That is right as long as
//! whoever holds it stays, and has to be put right in the moment they go: a
//! variable that held the only map with a list in it gets another value, a field
//! is written over, an item popped, a loop begins its next turn, a function comes
//! back. The programs of [`super::shared`] seldom get there, since the script's own
//! variables hold all of their objects as well.
//!
//! So here every list and map is made for one call, nothing but the function's
//! variables, and each other, hold them, and most statements only move values
//! about: read out of the middle of something, put into something else, or let go
//! of. The kind of every variable is known where a statement is made, so that
//! nearly all of them do something: nested lists and maps have four kinds, none of
//! which can lie in itself. What the function has in the end is printed, with what
//! it was given.
//!
//! `DIFF_HELD_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk
//! like `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// Small functions that give back what they were lent, or let go of something.
const FIRST: [&str; 11] = [
    "roll gs = [0]",
    "roll gm = {p: gs, n: 0, x: null}",
    "pull part(d) {\nsnuff d.o.p\n}",
    "pull first(rows) {\nsnuff rows[0]\n}",
    "pull traded(c, a) {\nstick was = c.p\nc.p = a\nsnuff was\n}",
    "pull swapped(rows, a) {\nstick was = rows[0]\nrows[0] = a\nsnuff was\n}",
    "pull either(a, b, n) {\nif n % 2 == 0 {\nsnuff a\n}\nsnuff b\n}",
    "pull made(a, n) {\nsnuff {p: a, n: n, x: null}\n}",
    "pull emptied(d, n) {\nd.l = [[n]]\nd.o = {p: [n, 1], n: n, x: d.p}\nsnuff d.p\n}",
    "pull taken(rows) {\nif len(rows) > 1 {\nsnuff rows.pop()\n}\nsnuff [0]\n}",
    "pull over(c, a) {\nc.x = c.p\nc.p = a\nsnuff c\n}",
];

/// The variables of a function that change, in the order of their registers.
const OWN: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];

/// The statements of program `seed`: dropping any of the last ones leaves a
/// program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x3E1D_77A5),
        left: 0,
        is: [Is::Number; 8],
        stays: [false; 8],
        used: 8,
    };
    let mut out: Vec<String> = FIRST.map(str::to_string).to_vec();
    let functions = 1 + g.rng.below(3);
    for k in 0..functions {
        out.push(g.function(k));
    }
    for _ in 0..2 + g.rng.below(3) {
        let which = g.rng.below(functions);
        let times = 1 + g.rng.below(4);
        // The call is all that holds what it is given, or the script's variables are.
        let call = match g.rng.below(3) {
            0 => format!("roll big = {}\nroll rows = {}\nexhale work{which}(big, rows, {{p: [turn], n: 1, x: big.p}}, turn), big, rows", BIG, ROWS),
            _ => format!("exhale work{which}({BIG}, {ROWS}, {{p: [turn, 9], n: turn, x: null}}, turn)"),
        };
        out.push(format!(
            "for turn in 0..{times} {{\ntry {{\n{call}\n}} ashtray e {{\nexhale e.kind, e.message, e.line\n}}\n}}"
        ));
        out.push("exhale gs, gm".to_string());
    }
    out
}

/// What the calls are given.
const BIG: &str =
    "{l: [[turn, 1], [2]], o: {p: [turn, 3], n: 4, x: null}, p: [turn + 5], n: 6, x: null}";
const ROWS: &str = "[[turn, 7], [8], [turn, 9, 10]]";

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("held-random/{seed}"), stmts)
}

/// What a variable has.
#[derive(Clone, Copy, PartialEq)]
enum Is {
    Number,
    /// A list of numbers.
    Numbers,
    /// A list of those: `rows`.
    Rows,
    /// `{p: numbers, n: number, x: anything}`
    Small,
    /// `{l: rows, o: small, p: numbers, n: number, x: anything}`
    Big,
    /// Any of them, or null.
    Any,
}

struct Gen {
    rng: Rng,
    /// How many statements the function may still have.
    left: u64,
    is: [Is; 8],
    /// Whether a variable has to stay of its kind: the ways around a statement
    /// count on it.
    stays: [bool; 8],
    /// How many variables the function has.
    used: usize,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    fn function(&mut self, k: u64) -> String {
        self.left = 6 + self.rng.below(18);
        self.used = 3 + self.rng.below(6) as usize;
        self.is = [Is::Number; 8];
        self.stays = [false; 8];
        let mut out = vec![format!("pull work{k}(big, rows, small, n) {{")];
        for name in &OWN[..self.used] {
            out.push(format!("roll {name} = 0"));
        }
        out.push("roll i = 0".to_string());
        // A call of the runtime: every place in the frame has its number now.
        if self.rng.chance(70) {
            out.push("roll seen = [n]".to_string());
        } else {
            out.push("roll seen = null".to_string());
        }
        for _ in 0..1 + self.rng.below(3) {
            let one = self.gets(true);
            out.push(one);
        }
        if self.rng.chance(50) {
            let first = self.scene();
            out.push(first);
        }
        while self.left > 0 {
            let one = self.step(0);
            out.push(one);
        }
        let all = OWN[..self.used].join(", ");
        out.push(format!("snuff [{all}, seen]\n}}"));
        out.join("\n")
    }

    /// A variable of this kind.
    fn var(&mut self, is: Is) -> Option<&'static str> {
        let all: Vec<usize> = (0..self.used).filter(|v| self.is[*v] == is).collect();
        if all.is_empty() {
            return None;
        }
        Some(OWN[all[self.rng.below(all.len() as u64) as usize]])
    }

    fn number(&mut self, deep: u64) -> String {
        match self.rng.below(10) {
            0 if deep < 2 => format!("{}[0]", self.numbers(deep + 1)),
            1 if deep < 2 => format!("{}.n", self.small(deep + 1)),
            2 if deep < 2 => format!("len({})", self.numbers(deep + 1)),
            3 => format!("{}", self.rng.below(9)),
            4 => "0.5".to_string(),
            5 => "i".to_string(),
            6 => self.var(Is::Number).unwrap_or("n").to_string(),
            _ => "n".to_string(),
        }
    }

    fn numbers(&mut self, deep: u64) -> String {
        if self.rng.chance(35) || deep >= 3 {
            if let Some(name) = self.var(Is::Numbers) {
                return name.to_string();
            }
        }
        match self.rng.below(22) {
            0..=4 if deep < 3 => format!("{}.p", self.small(deep + 1)),
            5..=9 if deep < 3 => format!("{}[0]", self.rows(deep + 1)),
            10 | 11 if deep < 3 => {
                let rows = self.rows(3);
                format!("{rows}[len({rows}) - 1]")
            }
            12 if deep < 3 => format!("{}[-1]", self.rows(deep + 1)),
            13 | 14 if deep < 3 => format!("{}.p", self.big()),
            15 if deep < 2 => format!("part({})", self.big()),
            16 if deep < 2 => format!("first({})", self.rows(deep + 1)),
            17 if deep < 2 => {
                let (small, a) = (self.small(deep + 1), self.numbers(deep + 1));
                format!("traded({small}, {a})")
            }
            18 if deep < 2 => {
                let (rows, a) = (self.rows(deep + 1), self.numbers(deep + 1));
                format!("swapped({rows}, {a})")
            }
            19 if deep < 2 => {
                let (a, b) = (self.numbers(deep + 1), self.numbers(deep + 1));
                format!("either({a}, {b}, {})", self.number(2))
            }
            20 if deep < 2 => format!("taken({})", self.rows(deep + 1)),
            21 if deep < 2 => format!("emptied({}, n)", self.big()),
            _ => match self.rng.below(4) {
                0 => "small.p".to_string(),
                1 => "rows[0]".to_string(),
                2 => "gs".to_string(),
                _ => format!("[n, {}]", self.rng.below(5)),
            },
        }
    }

    fn rows(&mut self, deep: u64) -> String {
        if self.rng.chance(40) {
            if let Some(name) = self.var(Is::Rows) {
                return name.to_string();
            }
        }
        match self.rng.below(5) {
            0..=2 if deep < 4 => format!("{}.l", self.big()),
            _ => "rows".to_string(),
        }
    }

    fn small(&mut self, deep: u64) -> String {
        if self.rng.chance(40) {
            if let Some(name) = self.var(Is::Small) {
                return name.to_string();
            }
        }
        match self.rng.below(12) {
            0..=6 if deep < 4 => format!("{}.o", self.big()),
            7 if deep < 2 => format!("made({}, n)", self.numbers(deep + 1)),
            8 if deep < 2 => {
                let (small, a) = (self.small(deep + 1), self.numbers(deep + 1));
                format!("over({small}, {a})")
            }
            9 => "gm".to_string(),
            _ => "small".to_string(),
        }
    }

    fn big(&mut self) -> String {
        match self.var(Is::Big) {
            Some(name) if self.rng.chance(80) => name.to_string(),
            _ => "big".to_string(),
        }
    }

    /// Something new, which nobody holds yet.
    fn new_one(&mut self, is: Is) -> String {
        match is {
            Is::Number | Is::Any => self.number(0),
            Is::Numbers => format!("[n, {}]", self.number(1)),
            Is::Rows => match self.rng.below(3) {
                0 => format!("[{}, [n]]", self.numbers(1)),
                _ => format!("[[n, 1], [{}]]", self.number(1)),
            },
            Is::Small => match self.rng.below(3) {
                0 => format!("{{p: {}, n: n, x: null}}", self.numbers(1)),
                _ => format!("{{p: [n, {}], n: 1, x: null}}", self.number(1)),
            },
            Is::Big => {
                let l = match self.rng.below(3) {
                    0 => self.rows(1),
                    _ => format!("[[n, {}], [n]]", self.number(1)),
                };
                let o = match self.rng.below(3) {
                    0 => self.small(1),
                    _ => "{p: [n, 2], n: n, x: null}".to_string(),
                };
                let p = match self.rng.below(3) {
                    0 => self.numbers(1),
                    _ => "[n, 3]".to_string(),
                };
                format!("{{l: {l}, o: {o}, p: {p}, n: n, x: null}}")
            }
        }
    }

    /// Something that is there already.
    fn there(&mut self, is: Is) -> String {
        match is {
            Is::Number => self.number(0),
            Is::Numbers => self.numbers(0),
            Is::Rows => self.rows(0),
            Is::Small => self.small(0),
            Is::Big => self.big(),
            Is::Any => match self.rng.below(4) {
                0 => "null".to_string(),
                1 => format!("{}.x", self.small(1)),
                2 => format!("{}.x", self.big()),
                _ => OWN[self.rng.below(self.used as u64) as usize].to_string(),
            },
        }
    }

    /// A variable gets something, of its own kind where it has to stay of that.
    fn gets(&mut self, new: bool) -> String {
        let v = self.rng.below(self.used as u64) as usize;
        let is = match self.stays[v] {
            true => self.is[v],
            false => match self.rng.below(16) {
                0 | 1 => Is::Number,
                2..=6 => Is::Numbers,
                7..=9 => Is::Rows,
                10..=12 => Is::Small,
                13 | 14 => Is::Big,
                _ => Is::Any,
            },
        };
        let what = match new && is != Is::Any {
            true => self.new_one(is),
            false => self.there(is),
        };
        self.is[v] = is;
        format!("{} = {what}", OWN[v])
    }

    /// What this is all about, in a row: a variable has something new, and nobody else
    /// does; another one is lent what lies in it; the first one is lent something else;
    /// and that is written over.
    fn scene(&mut self) -> String {
        let mut free: Vec<usize> = (0..self.used).filter(|v| !self.stays[*v]).collect();
        if free.len() < 2 {
            return self.gets(true);
        }
        let holder = free.swap_remove(self.rng.below(free.len() as u64) as usize);
        let reader = free[self.rng.below(free.len() as u64) as usize];
        let (h, r) = (OWN[holder], OWN[reader]);
        let mut out = Vec::new();
        let (is, path, part) = match self.rng.below(9) {
            0 | 1 => (Is::Big, ".l[0]", Is::Numbers),
            2 => (Is::Big, ".o.p", Is::Numbers),
            3 => (Is::Big, ".o", Is::Small),
            4 => (Is::Big, ".l", Is::Rows),
            5 => (Is::Big, ".p", Is::Numbers),
            6 => (Is::Rows, "[0]", Is::Numbers),
            7 => (Is::Rows, "[-1]", Is::Numbers),
            _ => (Is::Small, ".p", Is::Numbers),
        };
        out.push(format!("{h} = {}", self.new_one(is)));
        self.is[holder] = is;
        out.push(format!("{r} = {h}{path}"));
        self.is[reader] = part;
        if self.rng.chance(20) {
            out.push(format!("i = {}", self.number(1)));
        }
        let (from, is) = match self.rng.below(9) {
            0 => (format!("{}.p", self.small(2)), Is::Numbers),
            1 => (format!("{}.p", self.big()), Is::Numbers),
            2 => (format!("{}[0]", self.rows(2)), Is::Numbers),
            3 => (format!("{}.l", self.big()), Is::Rows),
            4 | 5 => (format!("{}.o", self.big()), Is::Small),
            6 => (format!("{}.x", self.small(2)), Is::Any),
            7 => (format!("{}.x", self.big()), Is::Any),
            // Nobody lends it.
            _ => (
                (if self.rng.chance(50) { "n" } else { "null" }).to_string(),
                Is::Any,
            ),
        };
        out.push(format!("{h} = {from}"));
        self.is[holder] = is;
        if self.rng.chance(20) {
            out.push(format!("i = {}", self.number(1)));
        }
        // The place may hang on what is gone: it is named anew by what it was.
        if from.contains('.') || from.contains('[') {
            let to = match (self.rng.below(5), is) {
                (0, _) => None,
                (_, Is::Any) => Some(match self.rng.below(4) {
                    0 => r.to_string(),
                    1 => "null".to_string(),
                    _ => self.number(2),
                }),
                (1 | 2, is) if is == part => Some(r.to_string()),
                (3, is) => Some(self.new_one(is)),
                (_, is) => Some(self.there(is)),
            };
            if let Some(to) = to {
                if !from.starts_with(h) {
                    out.push(format!("{from} = {to}"));
                }
            }
        }
        out.join("\n")
    }

    /// Two to four statements, or fewer where the function has no more.
    fn some(&mut self, deep: u64) -> String {
        let n = 1 + self.rng.below(4);
        let all: Vec<String> = (0..n).map(|_| self.step(deep + 1)).collect();
        all.join("\n")
    }

    /// What `inner` makes runs any number of times, or not at all: some variables
    /// stay of their kind in it, and the others may be anything behind it.
    fn apart<T>(&mut self, turns: bool, inner: impl FnOnce(&mut Self) -> T) -> T {
        let (stays, is) = (self.stays, self.is);
        for v in 0..self.used {
            if !self.stays[v] && self.rng.chance(60) {
                self.stays[v] = true;
            }
            if turns && !self.stays[v] {
                self.is[v] = Is::Any;
            }
        }
        let made = inner(self);
        for (v, before) in is.iter().enumerate() {
            if !self.stays[v] || turns && !stays[v] && self.is[v] != *before {
                self.is[v] = Is::Any;
            }
        }
        self.stays = stays;
        made
    }

    fn condition(&mut self) -> String {
        match self.rng.below(5) {
            0 => format!("{} > 2", self.number(1)),
            1 => "n % 2 == 0".to_string(),
            2 => "i > 1".to_string(),
            3 => format!("{} == {}", self.numbers(2), self.numbers(2)),
            _ => format!("{} != null", OWN[self.rng.below(self.used as u64) as usize]),
        }
    }

    fn step(&mut self, deep: u64) -> String {
        self.left = self.left.saturating_sub(1);
        let nests = deep < 3 && self.left > 0;
        match self.rng.below(100) {
            0..=17 => self.scene(),
            18..=31 => self.gets(false),
            32..=39 => self.gets(true),
            // Something is put into something, and what was there goes.
            40..=46 => {
                let (at, a) = (self.small(2), self.numbers(1));
                format!("{at}.p = {a}")
            }
            47..=51 => {
                let (at, a) = (self.rows(1), self.numbers(1));
                format!("{at}[0] = {a}")
            }
            52..=55 => {
                let (at, a) = (self.big(), self.numbers(1));
                format!("{at}.p = {a}")
            }
            56..=59 => {
                let (at, a) = (self.big(), self.rows(1));
                format!("{at}.l = {a}")
            }
            60..=63 => {
                let (at, a) = (self.big(), self.small(1));
                format!("{at}.o = {a}")
            }
            64..=66 => format!("{}.n = {}", self.small(2), self.number(0)),
            67 | 68 => {
                let at = match self.rng.below(4) {
                    0 => format!("{}.p", self.small(2)),
                    1 => format!("{}[0]", self.rows(2)),
                    2 => format!("{}.p", self.big()),
                    _ => self.var(Is::Numbers).unwrap_or("small.p").to_string(),
                };
                format!("{at}[0] = {}", self.number(0))
            }
            // A field that may have anything.
            69 | 70 => {
                let at = self.small(2);
                let what = match self.rng.below(3) {
                    0 => "null".to_string(),
                    1 => self.number(1),
                    _ => self.numbers(1),
                };
                format!("{at}.x = {what}")
            }
            71 | 72 => {
                let (at, is) = (self.big(), [Is::Numbers, Is::Rows, Is::Small, Is::Number]);
                let is = is[self.rng.below(4) as usize];
                format!("{at}.x = {}", self.there(is))
            }
            73 | 74 => {
                let (at, a) = (self.rows(1), self.numbers(1));
                format!("if len({at}) < 6 {{\n{at}.push({a})\n}}")
            }
            75 => format!("gs = {}", self.numbers(0)),
            76 => format!("gm = {}", self.small(0)),
            77 => format!("i = {}", self.number(0)),
            // Let go of.
            78..=81 => {
                let v = self.rng.below(self.used as u64) as usize;
                if self.stays[v] && self.is[v] != Is::Number {
                    return self.gets(true);
                }
                self.is[v] = Is::Number;
                format!("{} = {}", OWN[v], self.one_of(&["0", "n", "0.5"]))
            }
            82 => format!("seen = [{}, n]", self.numbers(1)),
            83..=88 if nests => {
                let condition = self.condition();
                let inner = self.apart(false, |g| g.some(deep));
                format!("if {condition} {{\n{inner}\n}}")
            }
            89..=91 if nests => {
                let condition = self.condition();
                let (yes, no) = self.apart(false, |g| {
                    let is = g.is;
                    let yes = g.some(deep);
                    g.is = is;
                    (yes, g.some(deep))
                });
                format!("if {condition} {{\n{yes}\n}} else {{\n{no}\n}}")
            }
            92..=96 if nests => {
                let times = 1 + self.rng.below(4);
                let inner = self.apart(true, |g| g.some(deep));
                format!("for i{deep} in 0..{times} {{\ni = i{deep}\n{inner}\n}}")
            }
            97 | 98 if nests => {
                let rows = self.rows(1);
                let v = self.rng.below(self.used as u64) as usize;
                let inner = self.apart(true, |g| {
                    let first = match g.stays[v] && g.is[v] != Is::Numbers {
                        true => format!("i = len(e{deep})"),
                        false => {
                            g.is[v] = Is::Numbers;
                            format!("{} = e{deep}", OWN[v])
                        }
                    };
                    format!("{first}\n{}", g.some(deep))
                });
                format!("for e{deep} in {rows} {{\ni += 1\n{inner}\nif i > 9 {{\nbreak\n}}\n}}")
            }
            99 if deep > 0 => {
                let condition = self.condition();
                let what = self.there(Is::Any);
                format!("if {condition} {{\nsnuff {what}\n}}")
            }
            _ => self.gets(false),
        }
    }
}
