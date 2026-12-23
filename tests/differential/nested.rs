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
//! value, or read memory that was freed.
//!
//! So these programs do nothing but read and write inside a few lists and
//! records that name one another, in short loops, with one of those things
//! among every few statements. Each has the same loops in a function (whose
//! parameters no pass knows the type of) and, half of the time, at the top
//! level. They print everything they hold at the end. A run may end in an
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
        "pull work(g0, rows0, m, by) {{\nroll g = g0\nroll rows = rows0\n{}\nsnuff [t, s, k, g, rows, r, h]\n}}",
        g.loops(turns)
    ));
    // Each call is caught: what it did before it failed stays done.
    for by in 0..2 + g.rng.below(2) {
        out.push(format!(
            "pull call{by}() {{\ntry {{\nexhale work(g, rows, m, {by})\n}} ashtray e {{\nexhale e.message\n}}\n}}"
        ));
        out.push(format!("call{by}()"));
        out.push("exhale g, rows, m".to_string());
    }
    if g.rng.chance(50) {
        out.push("roll by = 1".to_string());
        let turns = 4 + g.rng.below(5);
        out.extend(g.loops(turns).split("\n\n").map(str::to_string));
        out.push("exhale t, s, k, r, h".to_string());
        out.push("exhale g, rows, m".to_string());
    }
    out
}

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
        let at = self.number_at();
        match self.rng.below(14) {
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
            12 => {
                let i = self.index();
                format!("s = s + {}[{i}].s", self.rows())
            }
            _ => format!("t = {at}"),
        }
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

    /// A few loops over the three containers, with what they work on
    /// declared ahead of them. An empty line stands between two statements
    /// of the program's own level.
    fn loops(&mut self, turns: u64) -> String {
        let mut out = vec![
            "roll t = 0".to_string(),
            "roll s = \"\"".to_string(),
            "roll k = 1".to_string(),
            "roll r = rows[0]".to_string(),
            "roll h = g[0]".to_string(),
        ];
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
                lines.push("t += meddle(g, rows, m, i % 3)".to_string());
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
                true => self.change(),
                false => self.use_one(),
            })
            .collect();
        lines.join("\n")
    }
}
