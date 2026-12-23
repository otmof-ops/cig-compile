// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs over lists and maps that lie in one another.
//!
//! Machine code looks at `grid[y][x]` and `rows[i].x` where they lie, and
//! keeps what it learned of the row for the next statement that names it
//! (`crates/cig-codegen/src/paths.rs`). What ends that knowledge is a
//! script's to do at any time and by any name: a row is replaced, grown,
//! shrunk or given another field, a list is put in the place of another, one
//! row lies in two places, a variable holds a row, a call does any of it out
//! of sight. A read that goes on with what it knew would then give an old
//! value, or read memory that was freed. And a row that is read more than
//! once stays where it lies, until something wants it in its register: any of
//! those things, between two uses of it.
//!
//! So these programs do nothing but read and write inside a few lists and
//! records that name one another, in short loops, with one of those things
//! among every few statements. Each has such loops in a function (whose
//! parameters no pass knows the type of), half of the time in one that takes
//! nothing and works on what it captured, which another function writes too,
//! and half of the time at the top level. They print everything they hold at
//! the end. A run may end in an
//! error (an index past a row that shrank): then it is the same error at the
//! same place.
//!
//! `DIFF_NESTED_RANDOM=<seed>:<count>` adds `count` of them from seed
//! `seed`, shrunk like `DIFF_RANDOM`'s when one differs. The suite's step
//! budgets are not swept over them (`DIFF_BUDGETS=all` does).

use super::gen::Rng;
use super::{words, Case, Run, Step};
use std::collections::BTreeMap;

/// The statements of program `seed`: dropping any of the last ones leaves a
/// program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed),
        named: 0,
    };
    let mut out = vec![
        "roll g = [[1, 2, 3], [4, 5, 6], [7, 8, 9]]".to_string(),
        "roll rows = [{a: 1, b: 2, s: \"x\", l: [1, 2, 3]}, {a: 3, b: 4.5, s: \"y\", l: [4, 5, 6]}, {a: 5, b: 6, s: \"z\", l: [7, 8, 9]}]".to_string(),
        "roll m = {g: g, rows: rows, n: 3, deep: {g: [[1, 0, 2], [2, 1, 0], [0, 2, 1]]}}".to_string(),
    ];
    // Something a call does out of sight of the loop that makes it.
    out.push(format!(
        "pull meddle(g0, rows0, m, i) {{\nroll g = g0\nroll rows = rows0\nroll by = 1\nroll t = 0\nroll s = \"\"\nroll k = 1\nroll j = 1\nroll r = rows[0]\nroll h = g[0]\n{}\nsnuff t\n}}",
        g.change()
    ));
    let turns = 4 + g.rng.below(5);
    out.push(format!(
        "pull work(g0, rows0, m, by) {{\nroll g = g0\nroll rows = rows0\n{}\n{}\nsnuff [t, s, k, g, rows, r, h]\n}}",
        WORKED_ON.join("\n"),
        g.loops(turns, "meddle(g, rows, m, i % 3)")
    ));
    // Each call is caught: what it did before it failed stays done.
    for by in 0..2 + g.rng.below(2) {
        out.push(format!(
            "pull call{by}() {{\ntry {{\nexhale work(g, rows, m, {by})\n}} ashtray e {{\nexhale e.message\n}}\n}}"
        ));
        out.push(format!("call{by}()"));
        out.push("exhale g, rows, m".to_string());
    }
    let (captured, at_the_top) = (g.rng.chance(50), g.rng.chance(50));
    if captured || at_the_top {
        out.push("roll by = 1".to_string());
        out.extend(WORKED_ON.map(str::to_string));
    }
    if captured {
        out.push(format!(
            "pull swap(i) {{\nroll j = 1\n{}\n{}\nsnuff k\n}}",
            g.change(),
            g.written()
        ));
        let turns = 4 + g.rng.below(5);
        out.push(format!(
            "pull reach() {{\n{}\nsnuff t\n}}",
            g.loops(turns, "swap(i % 3)")
        ));
        out.push(
            "pull reached() {\ntry {\nexhale reach()\n} ashtray e {\nexhale e.message\n}\n}"
                .to_string(),
        );
        for _ in 0..1 + g.rng.below(2) {
            out.push("reached()".to_string());
            out.push("exhale t, s, k, by, r, h".to_string());
            out.push("exhale g, rows, m".to_string());
        }
    }
    if at_the_top {
        let turns = 4 + g.rng.below(5);
        let loops = g.loops(turns, "meddle(g, rows, m, i % 3)");
        out.extend(loops.split("\n\n").map(str::to_string));
        out.push("exhale t, s, k, r, h".to_string());
        out.push("exhale g, rows, m".to_string());
    }
    out
}

/// What the loops work on beside the three containers.
const WORKED_ON: [&str; 5] = [
    "roll t = 0",
    "roll s = \"\"",
    "roll k = 1",
    "roll r = rows[0]",
    "roll h = g[0]",
];

/// Whether `case` is one of these programs.
pub fn is_one(case: &Case) -> bool {
    case.script.starts_with("nested-random/")
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    Case {
        script: format!("nested-random/{seed}"),
        inline: Some(format!("{}\n", stmts.join("\n"))),
        files: BTreeMap::new(),
        setup: Vec::new(),
        needs: Vec::new(),
        env: BTreeMap::new(),
        runs: vec![Run {
            steps: vec![Step::default()],
            modes: words(&["run"]),
        }],
        expect_stdout: None,
    }
}

struct Gen {
    rng: Rng,
    /// How many rows and lists were given a name of their own.
    named: u32,
}

impl Gen {
    fn one_of<'s>(&mut self, of: &[&'s str]) -> &'s str {
        of[self.rng.below(of.len() as u64) as usize]
    }

    /// An index. Most are inside a row of three, by a name or by a
    /// computation that names the same row in every turn; one from the end,
    /// one past it and one that is no int are rare.
    fn index(&mut self) -> String {
        match self.rng.below(24) {
            0..=4 => "i % 3",
            5..=8 => "j",
            9..=12 => "k",
            13 | 14 => "(i + 1) % 3",
            15 => "(j + by) % 3",
            16 => "k * 2 % 3",
            17 => "m.n - 2",
            18 => "2 - j",
            19 => "1",
            20 => "0",
            21 => "j - 1",
            22 => "rows[j].a % 3",
            _ if self.rng.chance(70) => "2",
            _ => self.one_of(&["i", "m.n", "\"a\"", "1.0"]),
        }
        .to_string()
    }

    fn grid(&mut self) -> &'static str {
        self.one_of(&["g", "g", "g", "m.g", "m.deep.g"])
    }

    fn rows(&mut self) -> &'static str {
        self.one_of(&["rows", "rows", "rows", "m.rows"])
    }

    /// The place of a number, two steps or more from a variable.
    fn number_at(&mut self) -> String {
        let (i, n) = (self.index(), self.index());
        match self.rng.below(12) {
            0..=4 => format!("{}[{i}][{n}]", self.grid()),
            5..=8 => {
                let field = self.one_of(&["a", "a", "b"]);
                format!("{}[{i}].{field}", self.rows())
            }
            9 | 10 => format!("{}[{i}].l[{n}]", self.rows()),
            _ => self
                .one_of(&["r.a", "r.b", "h[0]", "h[j]", "r.l[j]"])
                .to_string(),
        }
    }

    fn number(&mut self) -> String {
        match self.rng.below(8) {
            0..=2 => self.number_at(),
            3 => format!("{} + 1", self.number_at()),
            4 => "i".to_string(),
            5 => "t % 10".to_string(),
            6 => format!("{}", self.rng.below(9)),
            _ => self.one_of(&["j", "k", "0.5", "by"]).to_string(),
        }
    }

    fn list(&mut self) -> String {
        let n = 3 + self.rng.below(2);
        let items: Vec<String> = (0..n).map(|_| self.number()).collect();
        format!("[{}]", items.join(", "))
    }

    /// A record, with its fields in one of three orders: three shapes.
    fn record(&mut self) -> String {
        let (a, b, l) = (self.number(), self.number(), self.list());
        match self.rng.below(5) {
            0..=2 => format!("{{a: {a}, b: {b}, s: \"n\", l: {l}}}"),
            3 => format!("{{b: {b}, a: {a}, s: \"o\", l: {l}}}"),
            _ => format!("{{a: {a}, b: {b}, s: \"p\", l: {l}, c: 1}}"),
        }
    }

    /// A statement that reads or stores a value inside another.
    fn use_one(&mut self) -> String {
        if self.rng.chance(20) {
            return self.named_one();
        }
        let at = self.number_at();
        match self.rng.below(17) {
            0..=4 => format!("t += {at}"),
            5 => format!("t = t + {at} * {}", self.number_at()),
            6 => {
                let i = self.index();
                format!("s = {}[{i}].s", self.rows())
            }
            7 => format!("if {at} > {} {{\nk = {}\n}}", self.number(), {
                self.one_of(&["0", "1", "2", "j", "i % 3"])
            }),
            8..=10 => format!("{at} = {}", self.number()),
            11 => format!("{at} += 1"),
            13 => format!("{at} += {}", self.number()),
            14 => format!("{at} -= {}", self.number()),
            15 => format!("{at} *= {}", self.one_of(&["2", "0.5", "i", "by"])),
            16 => {
                let i = self.index();
                let field = self.one_of(&["a", "b", "c", "none"]);
                format!("t += {}[{i}]?.{field} ?? 1", self.rows())
            }
            12 => {
                let i = self.index();
                format!("s = s + {}[{i}].s", self.rows())
            }
            _ => format!("t = {at}"),
        }
    }

    /// A row or a list with a name of its own, used a few times, with
    /// something in between, one time in six, after which it is another one
    /// that lies there.
    fn named_one(&mut self) -> String {
        self.named += 1;
        let q = format!("q{}", self.named);
        let row = self.rng.chance(60);
        let of = match row {
            true => self.rows(),
            false => self.grid(),
        };
        let mut out = vec![format!("roll {q} = {of}[{}]", self.index())];
        for _ in 0..2 + self.rng.below(4) {
            if self.rng.chance(17) {
                out.push(self.change());
                continue;
            }
            let (i, n) = (self.index(), self.number());
            let by = self.one_of(&["=", "+=", "-=", "*="]);
            out.push(match (row, self.rng.below(8)) {
                (true, 0) => format!("t += {q}.a"),
                (true, 1) => format!("{q}.a {by} {n}"),
                (true, 2) => format!("{q}.b {by} {q}.a"),
                (true, 3) => format!("{q}.l[{i}] {by} {n}"),
                (true, 4) => format!("t += {q}.l[{i}]"),
                (true, 5) => format!("s = {q}.s"),
                (true, 6) if self.rng.chance(50) => format!("{q}.c = {n}"),
                (true, 6) => format!("r = {q}"),
                (true, _) => format!("if {q}.a > {n} {{\nt += {q}?.b ?? 0\n}}"),
                (false, 0 | 1) => format!("t += {q}[{i}]"),
                (false, 2 | 3) => format!("{q}[{i}] {by} {n}"),
                (false, 4) => format!("{q}[{i}] {by} {q}[0]"),
                (false, 5) => format!("{q}.push({n})"),
                (false, 6) => format!("h = {q}"),
                (false, _) => format!("if {q}[{i}] > {n} {{\nt += {q}[1]\n}}"),
            });
        }
        out.join("\n")
    }

    /// A statement after which something is not where it was, or is known by
    /// another name.
    fn change(&mut self) -> String {
        let (grid, rows, i) = (self.grid(), self.rows(), self.index());
        match self.rng.below(22) {
            0 | 1 => format!("{grid}[{i}] = {}", self.list()),
            2 | 3 => format!("{rows}[{i}] = {}", self.record()),
            4 => format!("{grid}[{i}].push({})", self.number()),
            5 => format!("{rows}[{i}].l.push({})", self.number()),
            6 => format!("{rows}.push({})", self.record()),
            7 => format!("{rows}[{i}].s = \"w\" + {rows}[{i}].s"),
            8 => format!("{rows}[{i}].l = {}", self.list()),
            9 => format!("{rows}[{i}].c = {}", self.number()),
            10 => format!("m.g = [{}, {}, {}]", self.list(), self.list(), self.list()),
            11 => "m.rows = rows".to_string(),
            12 => "g = m.g".to_string(),
            13 => "rows = m.rows".to_string(),
            14 => format!("{rows}[{i}] = {rows}[{}]", self.index()),
            15 => format!("{grid}[{i}] = {grid}[{}]", self.index()),
            16 => format!("r = {rows}[{i}]"),
            17 => format!("h = {grid}[{i}]"),
            18 => format!("h.push({})", self.number()),
            19 => format!("{grid}[{i}].pop()"),
            20 => format!("r.a = {}", self.number()),
            _ => format!("m.deep = {{g: [{}, {}, {}]}}", self.list(), self.list(), {
                self.list()
            }),
        }
    }

    /// A variable an index may come from, written.
    fn written(&mut self) -> String {
        self.one_of(&[
            "k = (k + 1) % 3",
            "k = i % 3",
            "by = 2 - by",
            "by = (by + 1) % 3",
            "t += 1",
            "s = \"\"",
        ])
        .to_string()
    }

    /// A few loops over the three containers and what is declared beside
    /// them ([`WORKED_ON`]), which make the call `call` now and then. An
    /// empty line stands between two statements of the program's own level.
    fn loops(&mut self, turns: u64, call: &str) -> String {
        let mut out = Vec::new();
        for _ in 0..1 + self.rng.below(2) {
            let n = 1 + self.rng.below(3);
            let before = self.block(n, 20);
            let n = 2 + self.rng.below(4);
            let inner = self.block(n, 25);
            // The loop's own number stands for `j` outside the inner loop.
            let mut lines = vec![
                format!("for i in 0..{turns} {{\nroll j = i % 3"),
                before,
                format!("for j in 0..3 {{\n{inner}\n}}"),
            ];
            let n = self.rng.below(3);
            if n > 0 {
                lines.push(self.block(n, 40));
            }
            if self.rng.chance(35) {
                lines.push(format!("t += {call}"));
            }
            lines.push("}".to_string());
            out.push(lines.join("\n"));
        }
        out.join("\n\n")
    }

    /// `n` statements, each a change with this chance in a hundred.
    fn block(&mut self, n: u64, changes: u64) -> String {
        let lines: Vec<String> = (0..n)
            .map(|_| match self.rng.chance(changes) {
                true if self.rng.chance(20) => self.written(),
                true => self.change(),
                false => self.use_one(),
            })
            .collect();
        lines.join("\n")
    }
}
