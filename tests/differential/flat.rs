// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs whose lists have items of one kind, until something else comes.
//!
//! A list whose items are all whole numbers, all floats or all bools has them as such (cig-script's
//! decision 0056), and an item of another kind makes it a list of values. Machine code expects one
//! of the four forms where it reads or writes an item (cig-compile's decision 0057), asks that
//! together with the index, and keeps where the items lie over whatever changes nothing.
//!
//! So a list here is read and written in loops under all kinds of indexes, gets longer, runs empty and
//! is chosen anew, and has two names, one of which gets the item that makes it another list. The
//! functions are given lists of each kind by turns, so what a place in the code has seen is seldom what
//! comes next. A list of lists has rows of different kinds. What is out of range is caught.
//!
//! In half of the programs every list has items of one kind, for all that anybody can tell: whole
//! numbers, floats, bools, or quotients, which are ints now and then. Machine code expects that kind
//! there, and in some of them one list gets something else. Quotients by a thousand or more pass for
//! floats, and where a program does nothing with them but to reckon their lists lie as floats
//! until a whole one comes. So there are programs that do nothing else.
//!
//! In a third of the programs some lists come out of a JSON text, and nobody can tell what is in
//! those. They go to a function that takes every list for one of values, and makes it one. Lists of
//! the program's own go there now and then, and in half of these programs the loops themselves are
//! given such a list every other time.
//!
//! Builtins make small lists of what is in others, in each turn of a loop, and those lie as values
//! whatever they have. And `map` and `filter` go over a list with a function that writes to it, or to
//! another one: then the walk is over a copy, which lies as the list does.
//!
//! And while a list is walked somebody reads it, in place or in a function that is too long for that.
//! If nobody writes to it, the loop has the list itself. Where no run came to the one who reads
//! (`DIFF_PROFILE=part`), that one takes every list for one of values, and makes it one under the loop.
//!
//! In a third of the programs a function gets lists of every kind, out of data or made by the program of
//! what was in some, and looks for numbers in some of them alone: behind a part that can't tell, and may
//! have made the list one of values by then. So what the runs saw there isn't what machine code finds.
//!
//! What the program makes itself for somebody who can't tell has values from the beginning. But code that
//! runs once is the bytecode's, and that goes by the items alone. So some programs have lists from there,
//! and hand over copies. And an index may be a whole number or a float, for all that anybody knows.
//!
//! A list chooses how its items lie when it gets its first memory, and the bytecode may be the one that
//! puts the first one in. So lists begin empty now and then, as `[]`, out of a text, or as what a walk
//! has found nothing for, and a function that isn't in place puts something into them behind an error.
//!
//! A third of the programs have small lists of their own, of which an item is read or written that the program
//! names, or the last one goes: pairs, a stack, and what a walk makes of another list. Some are the
//! bytecode's, which goes by the items. And now and then a loop goes over one of them.
//!
//! `DIFF_FLAT_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// Small functions that lie in place where they are called, three that have a loop, and two that are
/// too long ([`TOO_LONG`]) to lie anywhere but by themselves. One of those does what it's for behind an
/// error, where the bytecode goes on.
const FUNCTIONS: [&str; 12] = [
    "pull about(l, i) {\nstick n = l.len()\nif n == 0 { snuff 0 }\nstick a = l[i % n]\nstick m = l.len()\nl[i % l.len()] = a\nsnuff n * 100 + m * 10 + l.len() + weighs(l[-1])\n}",
    "pull puts_late(l, v) {\nroll sum = 0\nif l.len() > 900 {\nTOO_LONG}\ntry { cough \"no\" } ashtray { l.push(v) }\nsnuff l.len()\n}",
    "pull at(l, i) {\nsnuff l[i]\n}",
    "pull puts(l, i, v) {\nl[i] = v\nsnuff l.len()\n}",
    "pull swap(l, i, j) {\nstick was = l[i]\nl[i] = l[j]\nl[j] = was\n}",
    "pull adds(l, v) {\nl.push(v)\nsnuff v\n}",
    "pull weighs(v) {\nif v == true { snuff 1 }\nif v == false or v == null { snuff 0 }\nif v == \"t\" { snuff 5 }\nsnuff v\n}",
    "pull total(l) {\nroll sum = 0\nfor x in l { sum += weighs(x) }\nsnuff sum\n}",
    "pull fills(l, v) {\nfor j in 0..l.len() { l[j] = v }\nsnuff l\n}",
    "pull sums(l) {\nroll sum = 0\nfor j in 0..l.len() { sum += weighs(l[j]) }\nif sum > 9 { l[-1] = l[0] }\nsnuff sum\n}",
    "pull later(l) {\nroll sum = 0\nif l.len() > 900 {\nTOO_LONG}\nfor j in 0..l.len() { sum += weighs(l[j]) }\nsnuff sum\n}",
    "pull made(k, n) {\nif k == 0 { snuff [n, n + 1, 3, 4] }\nif k == 1 { snuff [n * 0.5, 1.5, -0.0, 2.0] }\nif k == 2 { snuff [n == 1, true, false, true] }\nif k == 3 { snuff [n, 0.5, true, null] }\nif k == 4 { snuff [\"t\", n, n, n] }\nsnuff [1.0, 2, 3, 4]\n}",
];

/// What is done with small lists that no loop goes over, and a loop that does so now and then.
const SMALL: [&str; 4] = [
    "pull apart(p) {\nsnuff weighs(p[0]) * 10 + weighs(p[-1]) + p.len()\n}",
    "pull trades(p, v) {\nstick was = p[0]\np[0] = v\np[1] = was\nsnuff p\n}",
    "pull unwinds(n, v) {\nstick todo = [n]\nroll count = 0\nwhile todo.len() > 0 {\nstick x = todo.pop()\ncount += 1\n\
     if x == 3 { todo.push(v) } else if type_of(x) == \"int\" and x > 1 {\ntodo.push(x - 1)\ntodo.push(x / 2)\n}\n}\nsnuff count\n}",
    "pull adds_up(p) {\nroll sum = 0\nfor x in p { sum += weighs(x) }\nsnuff sum\n}",
];

/// Small lists that are made once, outside of any loop.
const PAIRS: &str = "[[1, 2], [0.5, 1.5], [true, false], [1, 0.5], [\"t\", 1]]";

/// What nobody ever runs, so many times.
const TOO_LONG: (&str, usize) = ("sum = sum * 3 - l.len()\n", 24);

/// The same `made` where all lists have one kind of item.
const MADE: [&str; 5] = [
    "pull made(k, n) {\nif k < 3 { snuff [n, n + 1, 3, 4] }\nsnuff [k].repeat(4)\n}",
    "pull made(k, n) {\nif k < 3 { snuff [n * 0.5, 1.5, -0.0, 2.0] }\nsnuff [k * 1.5].repeat(4)\n}",
    "pull made(k, n) {\nif k < 3 { snuff [n == 1, true, false, true] }\nsnuff [k == 4].repeat(4)\n}",
    "pull made(k, n) {\nif k < 3 { snuff [n / 4, (n + 1) / 4, (n + 2) / 4, (n + 3) / 4] }\nsnuff [k / 2].repeat(4)\n}",
    "pull made(k, n) {\nif k == 0 { snuff [n * 64 / 1024, 1 / 1024, 3 / 1024, n / 1024] }\nif k < 3 { snuff [n * 256 / 1024, 5 / 1024, (n + 1) * 256 / 1024, 1024 / 1024] }\nsnuff [k * 512 / 1024].repeat(4)\n}",
];

/// The functions with a loop where the program does nothing with an item but to reckon with it.
const RECKONS: [(&str, &str); 3] = [
    (
        "pull total(",
        "pull total(l) {\nroll sum = 0\nfor x in l { sum += x }\nsnuff sum\n}",
    ),
    (
        "pull later(",
        "pull later(l) {\nroll sum = 0\nif l.len() > 900 {\nTOO_LONG}\nfor j in 0..l.len() { sum += l[j] }\nsnuff sum\n}",
    ),
    (
        "pull sums(",
        "pull sums(l) {\nroll sum = 0\nfor j in 0..l.len() { sum += l[j] }\nif l.len() > 5 { l[-1] = sum / 2048 }\nsnuff sum\n}",
    ),
];

/// Lists that are made once, outside of any loop: of each kind, and with one item, or none.
const AT_FIRST: &str = "[[1, 2, 3, 4], [0.5, 1.5, -2.5, 3.0], [true, false, true, true], [1, 0.5, true, null], [7], [], [4, 3, 2, 1, 0]]";

/// Lists out of data.
const TEXTS: [&str; 7] = [
    "json.parse(\"[3,1,2,5]\")",
    "json.parse(\"[4,-1,0,7,9]\")",
    "json.parse(\"[0.5,1.5,-2.25,4.0]\")",
    "json.parse(\"[true,false,true,false]\")",
    "json.parse(\"[1,0.5,true,null]\")",
    "json.parse(\"[1,2,3,4.5]\")",
    "json.parse(\"[]\")",
];

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0xF1A7_1157),
        names: 0,
        kind: None,
        others: 0,
        data: 0,
        reckons: false,
        first: false,
        small: 0,
    };
    if g.rng.below(2) == 0 {
        g.kind = Some(g.rng.below(MADE.len() as u64) as usize);
        g.others = [0, 0, 3][g.rng.below(3) as usize];
    }
    g.reckons = g.kind == Some(MADE.len() - 1) && g.rng.below(4) > 0;
    g.data = match g.reckons {
        true => 0,
        false => [0, 0, 0, 0, 1, 2][g.rng.below(6) as usize],
    };
    let mut out: Vec<String> = FUNCTIONS.iter().map(|f| f.to_string()).collect();
    if let (Some(kind), Some(made)) = (g.kind, out.last_mut()) {
        *made = MADE[kind].to_string();
    }
    for (name, now) in RECKONS.iter().filter(|_| g.reckons) {
        let its = out.iter_mut().find(|f| f.starts_with(name));
        its.into_iter().for_each(|f| *f = now.to_string());
    }
    let (line, times) = TOO_LONG;
    for f in &mut out {
        *f = f.replace("TOO_LONG", &line.repeat(times));
    }
    if !g.reckons && g.rng.below(3) == 0 {
        out.push(g.looks_twice());
        let numbers = match g.rng.below(3) {
            0 => g.one(&TEXTS[..3]),
            _ => g.one(&[
                "[d[0][turn % 3], d[0][1], turn]",
                "[d[1][0], d[1][1], d[1][2], 0.5]",
            ]),
        };
        let any = match g.rng.below(2) {
            0 => g.text(),
            _ => g.one(&["[d[0][0], d[1][0], d[2]]", "[d[2], d[3]]", "[]"]),
        };
        out.push(format!(
            "stick d = json.parse(\"[[3,1,2],[0.5,1.5,-2.25],true,\\\"t\\\"]\")\n\
             for turn in 0..16 {{\n\
             stick l = [{numbers}, {any}][turn % 2]\n\
             try {{ exhale looks_twice(l, turn % 2 == 0) }} ashtray e {{ exhale e.message }}\n\
             }}"
        ));
    }
    g.first = g.kind.is_none() && g.rng.below(3) > 0;
    if g.first {
        out.push(format!("stick at_first = {AT_FIRST}"));
    }
    if !g.reckons && g.rng.below(3) == 0 {
        g.small = 1 + g.rng.below(3);
        out.extend(SMALL.map(str::to_string));
        out.push(format!("stick pairs = {PAIRS}"));
    }
    for k in 0..1 + g.rng.below(2) {
        out.push(g.work(k));
        // Mostly each list is what it was the turn before.
        let kinds = ["0", "0", "1", "2", "turn % 3", "turn % 6"];
        let of: Vec<&str> = (0..5).map(|_| g.one(&kinds)).collect();
        let row = match g.kind {
            None => "[turn, 5, 6, 7]",
            Some(_) => "made(2, turn)",
        };
        let ys = match g.data {
            2 => format!("[made(if_odd(turn, {}), 1), {}][turn % 2]", of[1], g.text()),
            _ => format!("made(if_odd(turn, {}), 1)", of[1]),
        };
        let xs = format!("made(if_odd(turn, {}), turn)", of[0]);
        let xs = match g.first {
            true => format!("[{xs}, at_first[turn % 7].slice(0)][turn % 3 % 2]"),
            false => xs,
        };
        out.push(format!(
            "for turn in 0..16 {{\n\
             stick xs = {xs}\n\
             stick ys = {ys}\n\
             stick rows = [made({}, turn), made({}, 2), {row}]\n\
             stick o = {{l: made({}, turn), n: turn % 4}}\n\
             try {{ exhale work_{k}(xs, ys, rows, o, turn % 5) }} ashtray e {{ exhale e.message }}\n\
             exhale [xs, ys, rows, o]\n\
             }}",
            of[2], of[3], of[4]
        ));
    }
    out.insert(
        0,
        "pull if_odd(turn, k) {\nif turn > 11 { snuff (k + turn) % 6 }\nsnuff k\n}".to_string(),
    );
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("flat-random/{seed}"), stmts)
}

/// Where a statement stands: the counter of its loop, and how deep it is.
#[derive(Clone, Copy)]
struct At<'a> {
    counter: &'a str,
    deep: u64,
}

struct Gen {
    rng: Rng,
    /// How many names of its own the program has so far.
    names: u64,
    /// Which of [`MADE`] all its lists are like, if they are of one kind.
    kind: Option<usize>,
    /// So many of a hundred items that are written are of another one all the same.
    others: u64,
    /// Whether some lists come out of data: 1 where those go to functions alone.
    data: u64,
    /// Whether the program does nothing with an item but to reckon with it.
    reckons: bool,
    /// Whether some lists are made outside of any loop ([`AT_FIRST`]).
    first: bool,
    /// Whether it has small lists of their own ([`SMALL`]): 1 where a loop goes over one of them.
    small: u64,
}

impl Gen {
    fn one<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.rng.below(all.len() as u64) as usize]
    }

    fn name(&mut self, of: &str) -> String {
        self.names += 1;
        format!("{of}{}", self.names)
    }

    /// A list out of a text.
    fn text(&mut self) -> &'static str {
        self.one(&TEXTS)
    }

    /// A list. All have four items at the beginning.
    fn list(&mut self) -> &'static str {
        self.one(&[
            "xs",
            "xs",
            "xs",
            "ys",
            "ys",
            "zs",
            "zs",
            "o.l",
            "rows[0]",
            "rows[k % 3]",
        ])
    }

    /// The index of an item, which mostly is there.
    fn index(&mut self, l: &str, i: &str) -> String {
        match self.rng.below(44) {
            // (Nobody can tell that this is a whole number.)
            40..=43 => format!("({i} % 4 * 2) / 2"),
            0..=5 => "0".to_string(),
            6..=8 => "3".to_string(),
            9..=13 => "-1".to_string(),
            14..=27 => format!("{i} % 4"),
            28..=31 => format!("({i} + 1) % 4"),
            32..=36 => format!("{l}.len() - 1"),
            37 => "k".to_string(),
            38 => i.to_string(),
            _ => format!("{i} + 1"),
        }
    }

    /// An item of the one kind that the program's lists have, if they do.
    fn own(&mut self, l: &str, i: &str) -> Option<String> {
        let kind = self.kind?;
        if self.rng.below(100) < self.others {
            return None;
        }
        if self.rng.below(4) == 0 {
            let more = match self.reckons {
                true => self.one(&[" * 2", " - 1", " * 0.5", " + 1"]),
                false => "",
            };
            return Some(format!("{l}[{}]{more}", self.index(l, i)));
        }
        let all: [&str; 4] = match kind {
            4 => [
                "I * 256 / 1024",
                "I * 341 / 1024",
                "L.len() * 512 / 1024",
                "I / 1024",
            ],
            0 => ["I", "I * 3 - 1", "L.len()", "9223372036854775807"],
            1 => ["I * 0.5", "I * 1.0", "-0.0", "L.len() + 0.5"],
            2 => ["I % 2 == 0", "I > L.len()", "true", "false"],
            _ => ["I / 4", "(I + 1) / 2", "L.len() / 3", "I / 4"],
        };
        Some(self.one(&all).replace('I', i).replace('L', l))
    }

    /// What is put into a list: a number of some kind as a rule.
    fn value(&mut self, l: &str, i: &str) -> String {
        if let Some(own) = self.own(l, i) {
            return own;
        }
        match self.rng.below(24) {
            0..=4 => i.to_string(),
            5 | 6 => format!("{i} * 3 - 1"),
            7..=9 => format!("{i} * 0.5"),
            10 => "-0.0".to_string(),
            11 | 12 => format!("{i} % 2 == 0"),
            13 => "true".to_string(),
            14..=17 => format!("{l}[{}]", self.index(l, i)),
            18 => format!("at({}, {i} % 4)", self.list()),
            19 => "\"t\"".to_string(),
            20 => "null".to_string(),
            21 => "9223372036854775807".to_string(),
            22 => "s".to_string(),
            _ => format!("weighs({l}[{i} % 4]) + 1"),
        }
    }

    /// One statement, or the few that go together.
    fn step(&mut self, at: At) -> String {
        let i = at.counter;
        let l = self.list();
        let (p, q) = (self.index(l, i), self.index(l, i));
        let v = self.value(l, i);
        if self.small > 0 && self.rng.below(5) == 0 {
            return self.has_small_ones(l, i);
        }
        if self.rng.below(12) == 0 {
            return self.gathers((l, &p, &v), i);
        }
        if !self.reckons && self.rng.below(20) == 0 {
            return self.begins_empty(&v);
        }
        if !self.reckons && self.rng.below(16) == 0 {
            if self.first && self.rng.below(2) == 0 {
                let (at, x) = (self.name("at"), self.name("x"));
                return format!(
                    "stick {at} = [{i}, 1, 0.5, 2][{i} % 4]\nfor {x} in at_first {{\ntry {{ s += about({x}.slice(0), {at}) }} ashtray {{ s += 1 }}\n}}"
                );
            }
            let more = self.one(&["", " * 1.0", " * 2 / 2", " + 0"]);
            let l = match self.first {
                true => format!("at_first[({i} + k) % 7].slice(0)"),
                false => l.to_string(),
            };
            return format!("s += about({l}, {i}{more})");
        }
        let one_in_a_hundred = match self.data > 0 && self.rng.below(8) == 0 {
            true => 70,
            false => self.rng.below(100),
        };
        match one_in_a_hundred {
            n @ 0..=85 if self.reckons => self.reckon(n, (l, &p, &q, &v), i),
            0..=13 => format!("s += weighs({l}[{p}])"),
            14..=25 => format!("{l}[{p}] = {v}"),
            26..=30 => {
                let t = self.name("t");
                format!("stick {t} = {l}[{p}]\n{l}[{p}] = {l}[{q}]\n{l}[{q}] = {t}")
            }
            31..=33 => format!("swap({l}, {p}, {q})"),
            34..=39 => format!("{l}.push({v})"),
            // (They have four items to begin with. One that gets another for it stays as long.)
            40 => format!("if {l}.len() > 4 {{ s += weighs({l}.pop()) }}"),
            41 | 42 => format!("if {l}.len() > 1 {{ s += weighs({l}.pop())\n{l}.push({v}) }}"),
            43..=47 => {
                let j = self.name("j");
                let body = match self.rng.below(5) {
                    0 | 1 => format!("s += weighs({l}[{j}])"),
                    2 => format!("{l}[{j}] = {}", self.own(l, &j).unwrap_or(j.clone())),
                    3 => format!("if {j} > 0 {{ {l}[{j}] = {l}[{j} - 1] }}"),
                    _ => format!("s += weighs({l}[{j}]) * weighs(ys[{j} % 4])"),
                };
                format!("for {j} in 0..{l}.len() {{\n{body}\n}}")
            }
            48..=51 => {
                let (x, more) = (
                    self.name("x"),
                    match self.own("ys", i) {
                        None => self.one(&["", "", "zs = xs\n", "ys[0] = s\n"]).to_string(),
                        Some(own) => {
                            let writes = format!("ys[0] = {own}\n");
                            self.one(&["", "", "zs = xs\n", &writes]).to_string()
                        }
                    },
                );
                let more = self.reads(l).unwrap_or(more);
                format!("for {x} in {l} {{\n{more}s += weighs({x})\n}}")
            }
            52..=55 => {
                let j = self.name("j");
                let writes = match self.own("zs", &j) {
                    None => self.one(&["s", "at * 0.5"]).replace("at", &j),
                    Some(own) => own,
                };
                let writes = format!("zs[{j}] = {writes}");
                let reads = format!("s += weighs(zs[{j}])");
                let step = self.one(&[&reads, &writes, &writes]).to_string();
                format!("roll {j} = 0\nwhile {j} < zs.len() {{\n{step}\n{j} += 1\n}}")
            }
            56..=60 => {
                let (a, c) = (self.name("a"), self.name("c"));
                let writes = match self.own("ys", &c) {
                    None => self.one(&["A * C", "weighs(rows[A][C]) + 0.5"]).to_string(),
                    Some(own) => own,
                };
                let writes = format!("rows[A][C] = {writes}");
                let body = self.one(&[
                    "rows[A][C] = rows[C][A]",
                    "s += weighs(rows[A][C]) * weighs(ys[C])",
                    &writes,
                    &writes,
                ]);
                let body = body.replace('A', &a).replace('C', &c);
                format!("for {a} in 0..3 {{\nfor {c} in 0..3 {{\n{body}\n}}\n}}")
            }
            61..=65 => {
                let own = self.own("ys", "n");
                let made = own.map(|own| format!("[{own}].repeat(n + 4)"));
                let made = made.unwrap_or("[0].repeat(n + 4)".to_string());
                let other = self.others > 0 || self.kind.is_none();
                let more = match other {
                    true => self.one(&[
                        "[0].repeat(n + 4)",
                        "[0.0].repeat(4)",
                        "[false].repeat(n + 5)",
                        "[1, 2, 3, 4]",
                        "[0.5, s, s, s]",
                        "xs.slice(0)",
                        "xs + ys",
                        "ys.map(pack(x) => weighs(x) * 2)",
                        "ys.map(pack(x) => weighs(x) > 1)",
                        "range(0, 6)",
                        "xs",
                        "fills([null].repeat(5), s)",
                    ]),
                    false => self.one(&[
                        &made,
                        &made,
                        "xs.slice(0)",
                        "xs + ys",
                        "ys.filter(pack(x) => weighs(x) > 1)",
                        "xs",
                        "made(k % 6, n)",
                        "fills(ys.slice(1), xs[0])",
                    ]),
                };
                format!("zs = {more}")
            }
            66..=68 => format!(
                "o.l = {}",
                match self.kind {
                    None => self.one(&["xs", "ys", "zs", "[1.5, 2.5, 3.5, 4.5]"]),
                    Some(_) => self.one(&["xs", "ys", "zs", "made(1, 2)"]),
                }
            ),
            69..=71 => match (self.data, self.rng.below(4)) {
                (0, _) | (1, 0) => format!("s += total({l})"),
                (_, 1) => format!("s += sums({l})"),
                (_, 2) => format!("s += sums({})", self.text()),
                _ => {
                    let (t, text) = (self.name("t"), self.text());
                    format!("stick {t} = {text}\ns += total({t}) + sums({t}) * total({t})")
                }
            },
            72..=74 => format!("s += puts({l}, {p}, {v})"),
            75 | 76 => format!("s += weighs(adds({l}, {v}))"),
            77..=79 => {
                // It runs empty, and something else comes.
                let more: Vec<String> = (0..4).map(|_| self.value("xs", i)).collect();
                format!(
                    "while zs.len() > 0 {{ zs.pop() }}\nif zs {{ s += 1000 }}\nzs.push({})\nzs.push({})\nzs.push({})\nzs.push({})",
                    more[0], more[1], more[2], more[3]
                )
            }
            80 | 81 => format!("if {l} == {} {{ s += 7 }}", self.list()),
            82 | 83 => format!("if {l}[{p}] == {l}[{q}] {{ s += 3 }}"),
            84 | 85 => format!("if weighs({l}[{p}]) < weighs({l}[{q}]) {{ s += 2 }}"),
            86..=90 if at.deep < 3 => {
                let inner = At {
                    deep: at.deep + 1,
                    ..at
                };
                let steps = self.steps(1, 3, inner);
                format!("try {{\n{steps}\n}} ashtray {{\ns += 1\n}}")
            }
            91..=94 if at.deep < 3 => {
                let test = self.one(&["% 2 == 0", "% 3 == 1", "== 2", "> 1"]);
                let inner = At {
                    deep: at.deep + 1,
                    ..at
                };
                let (yes, no) = (self.steps(1, 2, inner), self.steps(1, 2, inner));
                format!("if {i} {test} {{\n{yes}\n}} else {{\n{no}\n}}")
            }
            _ if at.deep < 2 => {
                let counter = self.name("g");
                let inner = At {
                    counter: &counter,
                    deep: at.deep + 1,
                };
                let steps = self.steps(1, 3, inner);
                format!(
                    "for {counter} in 0..{} {{\n{steps}\n}}",
                    2 + self.rng.below(4)
                )
            }
            _ => "s += o.n".to_string(),
        }
    }

    /// Now and then, for a loop over `l`: whoever reads that list too.
    fn reads(&mut self, l: &str) -> Option<String> {
        let first = match self.reckons {
            true => format!("at({l}, 0)"),
            false => format!("weighs(at({l}, 0))"),
        };
        let of = [&first, &format!("total({l})"), &format!("later({l})")];
        let is_one = self.rng.below(5) < 2;
        is_one.then(|| format!("s += {}\n", of[self.rng.below(3) as usize]))
    }

    /// A list with nothing in it, of which nobody can tell what comes. It's looked at, somebody else puts
    /// `v` in, and it's looked at again.
    fn begins_empty(&mut self, v: &str) -> String {
        let (e, j) = (self.name("e"), self.name("j"));
        let none = self.one(&[
            "[]",
            "json.parse(\"[]\")",
            "xs.filter(pack(x) => x == \"none\")",
            "[].map(pack(x) => x)",
            "json.parse(\"[]\").map(pack(x) => x)",
        ]);
        let looks = self.one(&[
            "s += E.len()",
            "for x in E { s += weighs(x) }",
            "if E.len() > 1 { s += weighs(E[0]) + weighs(E[-1]) }",
            "s += E.map(pack(x) => weighs(x)).len()",
            "s += weighs(E.pop())",
        ]);
        let looks = looks.replace('E', &e);
        format!(
            "stick {e} = {none}\nfor {j} in 0..3 {{\n{looks}\nputs_late({e}, {v})\n}}\ns += weighs({e}[0]) + {e}.len()"
        )
    }

    /// Something with a small list that nobody else has: a pair, one that the bytecode made, a stack, or
    /// what a walk over `l` makes.
    fn has_small_ones(&mut self, l: &str, i: &str) -> String {
        let (one, other) = (self.value(l, i), self.value(l, i));
        let pair = match self.rng.below(7) {
            0 | 1 => format!("[{one}, {other}]"),
            2 => format!("[{i}, {i} + 1]"),
            3 => format!("[{i} * 0.5, {i}]"),
            4 => format!("pairs[({i} + k) % 5].slice(0)"),
            5 => format!("{l}.map(pack(x) => weighs(x) * 2)"),
            _ => format!("{l}.map(pack(x) => x == {one})"),
        };
        match self.rng.below(8) {
            0 | 1 => format!("s += apart({pair})"),
            2 | 3 => format!("s += apart(trades({pair}, {other}))"),
            4 => format!("s += unwinds({i} % 6, {other})"),
            5 => format!("s += apart(pairs[({i} + k) % 5])"),
            6 => {
                let p = self.name("p");
                format!(
                    "stick {p} = {pair}\n{p}.push({other})\ns += weighs({p}.pop()) + {p}.len()\ns += apart({p})"
                )
            }
            _ if self.small == 1 => format!("s += adds_up({pair})"),
            _ => format!("s += {l}.filter(pack(x) => weighs(x) > 1).len()"),
        }
    }

    /// A builtin that takes items out of `l` and other places, or goes over it with a function that
    /// writes to a list, or reads this one. `v` is a value for `l`.
    fn gathers(&mut self, (l, at, v): (&str, &str, &str), i: &str) -> String {
        let (p, x, m) = (self.name("p"), self.name("x"), self.list());
        let w = self.value(m, i);
        let weighs = |of: &str| match self.reckons {
            true => of.to_string(),
            false => format!("weighs({of})"),
        };
        let (first, last) = (weighs(&format!("{p}[0]")), weighs(&format!("{p}[-1]")));
        let (second, one) = (weighs(&format!("{p}[1]")), weighs(&x));
        let writes = match self.rng.below(5) {
            0 => format!("if {m}.len() < 9 {{ {m}.push({w}) }}"),
            1 | 2 => format!("if later({l}) == -99.5 {{ snuff {v} }}"),
            _ => format!("{m}[0] = {w}"),
        };
        match self.rng.below(9) {
            0 => format!("for {p} in {l}.enumerate() {{\ns += {p}[0] + {second}\n}}"),
            1 => format!("for {p} in {l}.zip({m}) {{\ns += {first} * {last}\n}}"),
            2 => {
                format!("for {p} in {l}.chunks(2) {{\ns += {last}\n{p}[0] = {v}\ns -= {first}\n}}")
            }
            3 => format!("for {p} in {l}.chunks(3) {{\nfor {x} in {p} {{\ns += {one}\n}}\n}}"),
            4 => format!("for {p} in {{a: {v}, b: {l}[{at}]}}.entries() {{\ns += {second}\n}}"),
            5 => format!("s += total({{a: {v}, b: {l}[{at}]}}.values())"),
            // (Not twice the same one, which would get twice as long each time.)
            6 => format!("zs = [ys, {m}].flatten()"),
            7 => format!("zs = {l}.map(pack({x}) {{\n{writes}\nsnuff {x}\n}})"),
            _ => format!("zs = {l}.filter(pack({x}) {{\n{writes}\nsnuff {one} > 1\n}})"),
        }
    }

    /// [`Gen::step`] where the program does nothing with an item but to reckon with it.
    fn reckon(&mut self, n: u64, (l, p, q, v): (&str, &str, &str, &str), i: &str) -> String {
        let (j, more) = (self.name("j"), self.list());
        let own = |g: &mut Self, l: &str, i: &str| g.own(l, i).unwrap_or(format!("{i} * 0.25"));
        match n {
            0..=11 => format!("s += {l}[{p}]"),
            12..=17 => format!("s += {l}[{p}] * {more}[{q}]"),
            18..=29 => format!("{l}[{p}] = {v}"),
            30..=33 => format!("{l}[{p}] += {more}[{q}]"),
            34..=41 => format!("{l}.push({v})"),
            42..=44 => format!("if {l}.len() > 4 {{ s += {l}.pop() }}"),
            45 | 46 => format!("if {l}.len() > 1 {{ s += {l}.pop()\n{l}.push({v}) }}"),
            47..=55 => {
                let writes = own(self, l, &j);
                let body = match self.rng.below(5) {
                    0 | 1 => format!("s += {l}[{j}]"),
                    2 => format!("{l}[{j}] = {writes}"),
                    3 => format!("{l}[{j}] = {l}[{j}] * 2 - {more}[0]"),
                    _ => format!("s += {l}[{j}] * ys[{j} % 4]"),
                };
                format!("for {j} in 0..{l}.len() {{\n{body}\n}}")
            }
            56..=61 => {
                let writes = own(self, "ys", i);
                let more = ["", "", "zs = xs\n", &format!("ys[0] = {writes}\n")]
                    [self.rng.below(4) as usize]
                    .to_string();
                let more = self.reads(l).unwrap_or(more);
                format!("for {j} in {l} {{\n{more}s += {j}\n}}")
            }
            62..=67 => {
                let c = self.name("c");
                let writes = own(self, "ys", &c);
                let body = match self.rng.below(3) {
                    0 => format!("rows[{j}][{c}] = rows[{c}][{j}] * 0.5"),
                    1 => format!("s += rows[{j}][{c}] * ys[{c}]"),
                    _ => format!("rows[{j}][{c}] = {writes}"),
                };
                format!("for {j} in 0..3 {{\nfor {c} in 0..3 {{\n{body}\n}}\n}}")
            }
            68..=73 => {
                let made = own(self, "ys", "n");
                let made = format!("[{made}].repeat(n + 4)");
                let all = [
                    &made,
                    &made,
                    "xs.slice(0)",
                    "xs + ys",
                    "xs",
                    "made(k % 6, n)",
                ];
                format!("zs = {}", self.one(&all))
            }
            74 | 75 => format!("o.l = {}", self.one(&["xs", "ys", "zs", "made(1, 2)"])),
            76..=78 => format!("s += {}({l})", self.one(&["total", "sums"])),
            79..=81 => format!("s += puts({l}, {p}, {v})"),
            _ => {
                let more: Vec<String> = (0..4).map(|_| own(self, "xs", i)).collect();
                let more = more.join(")\nzs.push(");
                format!("while zs.len() > 0 {{ zs.pop() }}\nif zs {{ s += 1000 }}\nzs.push({more})")
            }
        }
    }

    /// A function that takes a list of any kind, and then the numbers out of one that has them.
    fn looks_twice(&mut self) -> String {
        let first = self.one(&[
            "for x in l { n += 1 }",
            "for x in l { sum += weighs(x) }",
            "for j in 0..l.len() { sum += weighs(l[j]) }",
            "if l.len() > 0 { sum += weighs(l[-1]) }",
            "for j in 0..3 {\nfor x in l { if x == j { n += 1 } }\n}",
        ]);
        let uses = [
            "for y in l { sum += y * 2 }",
            "for j in 0..l.len() {\nsum += l[j]\nl[j] = l[j] + 1\n}",
            "for y in l.map(pack(v) => v * 2) { sum += y }",
            "out = l.filter(pack(v) => v > 1)",
            "out = l.map(pack(v) => v - l[0])",
            "sum += l.pop() * 2",
            "l.push(l[0])",
            "sum += l.len() * 3 + l[-1]",
            "for y in l {\nfor x in l { if x == y { n += 1 } }\nsum += y\n}",
        ];
        let then: Vec<&str> = (0..1 + self.rng.below(3))
            .map(|_| self.one(&uses))
            .collect();
        let then = then.join("\n");
        format!(
            "pull looks_twice(l, c) {{\nroll n = 0\nroll sum = 0\nroll out = null\n{first}\nif c {{\n{then}\n}}\nsnuff [n, sum, out, l]\n}}"
        )
    }

    fn steps(&mut self, least: u64, most: u64, at: At) -> String {
        let n = least + self.rng.below(most - least + 1);
        let all: Vec<String> = (0..n).map(|_| self.step(at)).collect();
        all.join("\n")
    }

    /// A function with a loop, and something in front of it and behind.
    fn work(&mut self, number: u64) -> String {
        let outside = At {
            counter: "k",
            deep: 1,
        };
        let inside = At {
            counter: "i",
            deep: 1,
        };
        let zs = match self.kind {
            None => self.one(&[
                "[]",
                "[0].repeat(6)",
                "[0.5, 1.5, 2.5, 3.5]",
                "[true, false, true, true]",
                "xs",
            ]),
            Some(_) => self.one(&["[]", "[]", "made(4, n)", "xs"]),
        };
        let (before, body, behind) = (
            self.steps(0, 2, outside),
            self.steps(2, 5, inside),
            self.steps(0, 2, outside),
        );
        let turns = 3 + self.rng.below(6);
        format!(
            "pull work_{number}(xs, ys, rows, o, k) {{\nroll s = 0\nstick n = o.n\nroll zs = {zs}\n{before}\nfor i in 0..{turns} {{\n{body}\n}}\n{behind}\nsnuff [s, zs]\n}}"
        )
    }
}
