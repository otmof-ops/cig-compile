// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs over tables of numbers.
//!
//! Lists of numbers, and lists of such lists, under several names, so that two of them are one
//! list now and then. An item is read and written by a constant, by a loop's variable or by what
//! comes of some sum, and two indexes are one now and then as well. Items and rows change places,
//! rows get longer and shorter, and one is put for another in the loop that reads it. Of two items
//! the smaller one is taken, by whichever index that has, or their order says what a number or two
//! get, and so does an item that is true or false. A loop walks a row and writes to one, itself
//! or by a function, and that may be its own. Another one counts, and reads one row or two by that,
//! up to their end, past it, or not as far. In one of its turns that row gets shorter or longer, by
//! the loop itself or by a function that is given it, or another one takes its place. (Some of
//! those functions are called by a value, so that nobody writes them in the loop.) Two records
//! hold a row, a table, a number and a text, and may be one. A loop reads such a field in every
//! turn, and one turn writes it, by this record's name or by the other's. The numbers are of both
//! kinds, and so are their quotients, some of which are rounded. What raises is caught in between,
//! or ends the function.
//!
//! What the programs look for is an item or a field that machine code takes for what it was when it
//! looked last, or for one that is there, and a number that it takes for one of the other kind.
//! Every table is printed at the end.
//!
//! `DIFF_GRIDS_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// Numbers of both kinds, and one past which a float has no halves any more.
const NUMBERS: [&str; 14] = [
    "0",
    "1",
    "2",
    "3",
    "7",
    "10",
    "-1",
    "-4",
    "0.0",
    "0.5",
    "2.5",
    "-1.5",
    "1e10",
    "4503599627370497",
];

/// The variables of a program: tables, rows and numbers.
const TABLES: [&str; 3] = ["a", "b", "c"];
const ROWS: [&str; 2] = ["p", "q"];
const PLAIN: [&str; 3] = ["x", "y", "z"];
const RECORDS: [&str; 2] = ["o", "w"];

/// How a list gets shorter: machine code takes the last item itself, and asks the runtime for the
/// first.
const GOES: [&str; 2] = ["pop()", "remove(0)"];

/// What makes the records, one that writes to a record now and then, and one that does nothing.
const HOLDERS: &str = "pull spares(it, how) {\nsnuff 0\n}\npull holds(xs, rows, by) {\nsnuff {xs: xs, rows: rows, by: by, left: 3, name: \"ab\"}\n}\npull alters(r, how) {\nif how == 1 { r.left = r.left + 1 }\nif how == 2 { r.xs = [4, 3, 2, 1] }\nif how == 3 { r.by = 2.5 }\nif how == 4 { if r.xs.len() > 1 { r.xs.pop() } }\nif how == 5 { r.name = r.name + \"c\" }\nif how == 6 { if r.xs.len() > 1 { r.xs.remove(0) } }\nsnuff how\n}";

/// Whoever raises is over, and what it did to the tables is there.
const TRIED: &str = "pull tried(a, b, given, n) {\ntry { snuff work(a, b, given, n) } ashtray e { snuff [e.message, a, b, given] }\n}";

/// Those that write to the list they are given, and one that has others do it. No row gets long.
const WRITERS: &str = "pull cuts(l, how) {\nif l.len() > 1 { if how == 1 { l.pop() } else { l.remove(0) } }\nsnuff l.len()\n}\npull puts(l, v) {\nif l.len() < 7 { l.push(v) }\n}\npull sets(l, i, v) {\nif l.len() > 0 { l[i % l.len()] = v }\n}\npull both(v, l) {\nputs(l, v)\nsets(l, 1, v)\nsnuff l.len()\n}";

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x7AB1_E5E5),
        counters: Vec::new(),
        kept: 0,
    };
    let made = [WRITERS, HOLDERS].map(str::to_string);
    let mut out: Vec<String> = made
        .into_iter()
        .chain([g.work(), TRIED.to_string()])
        .collect();
    for k in 0..2 + g.rng.below(2) {
        out.push(format!("stick t{k} = {}", g.table()));
        let other = match g.rng.chance(50) {
            true => format!("t{k}"),
            false => g.table(),
        };
        let (given, turns) = (g.row(), g.one(&["1", "3", "30"]));
        out.push(format!("exhale tried(t{k}, {other}, {given}, {turns})"));
        out.push(format!("exhale t{k}"));
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("grids-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// What counts the loops around a statement, the innermost last.
    counters: Vec<&'static str>,
    /// How many items were put aside so far, each under a name of its own.
    kept: u64,
}

impl Gen {
    fn one<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.rng.below(all.len() as u64) as usize]
    }

    fn row(&mut self) -> String {
        let all = [(); 3].map(|()| self.one(&NUMBERS));
        format!("[{}]", all.join(", "))
    }

    fn table(&mut self) -> String {
        let all = [(); 3].map(|()| self.row());
        format!("[{}]", all.join(", "))
    }

    /// Mostly one that a list of three has.
    fn index(&mut self) -> String {
        match self.rng.below(8) {
            0..=4 if !self.counters.is_empty() => {
                let counters = self.counters.clone();
                let counter = self.one(&counters);
                match self.rng.chance(60) {
                    true => counter.to_string(),
                    false => format!("({counter} + {}) % 3", 1 + self.rng.below(3)),
                }
            }
            5 => format!("math.floor({} / 2) % 3", self.one(&NUMBERS)),
            6 => format!("int({} / 3) % 3", self.one(&PLAIN)),
            _ => self.one(&["0", "1", "2", "-1"]).to_string(),
        }
    }

    /// A row of a table.
    fn row_of_one(&mut self) -> String {
        format!("{}[{}]", self.one(&TABLES), self.index())
    }

    fn item(&mut self) -> String {
        match self.rng.below(10) {
            0..=4 => format!("{}[{}]", self.row_of_one(), self.index()),
            5..=7 => format!("{}[{}]", self.one(&ROWS), self.index()),
            _ => self.one(&PLAIN).to_string(),
        }
    }

    /// A number, or what comes of some.
    fn number(&mut self, deep: u64) -> String {
        if deep > 2 || self.rng.chance(25) {
            return match self.rng.chance(35) {
                true => self.one(&NUMBERS).to_string(),
                false => self.item(),
            };
        }
        let x = self.number(deep + 1);
        match self.rng.below(9) {
            0..=4 => {
                let op = self.one(&["+", "-", "*", "+", "-", "*", "/", "%"]);
                let y = match "/%".contains(op) && self.rng.chance(85) {
                    true => self.one(&["2", "3", "7", "10", "0.5", "-3"]).to_string(),
                    false => self.number(deep + 1),
                };
                format!("({x} {op} {y})")
            }
            5 => {
                let by = self.one(&["2", "2", "3", "3", "10", "1024", "0.5", "-2", "y"]);
                format!("math.floor({x} / {by})")
            }
            6 => format!("int({x} / {})", self.one(&["2", "2", "4", "7", "8", "z"])),
            7 => format!("math.{}({x})", self.one(&["abs", "floor", "ceil"])),
            _ => {
                let of = self.one(&["min", "max"]);
                format!("math.{of}({x}, {})", self.number(deep + 1))
            }
        }
    }

    /// The same, and mostly one that doesn't grow from turn to turn.
    fn small(&mut self) -> String {
        let x = self.number(0);
        match self.rng.chance(70) {
            true => format!("({x}) % 1000"),
            false => x,
        }
    }

    fn test(&mut self) -> String {
        match self.rng.below(7) {
            6 => format!("{}.by > {}", self.one(&RECORDS), self.rng.below(4)),
            0..=2 => {
                let is = self.one(&["<", "<=", "==", "!=", ">"]);
                format!("{} {is} {}", self.number(1), self.number(1))
            }
            3 => format!("{} == {}", self.row_of_one(), self.one(&ROWS)),
            4 => {
                let (by, left) = (2 + self.rng.below(4), self.rng.below(3));
                format!("{} % {by} == {left}", self.one(&PLAIN))
            }
            _ => format!("{}.len() > {}", self.one(&ROWS), 2 + self.rng.below(4)),
        }
    }

    /// `to` gets a number, or one more or less.
    fn write(&mut self, to: &str) -> String {
        let how = self.one(&["=", "+=", "+=", "-=", "*="]);
        format!("{to} {how} {}", self.small())
    }

    /// One statement, or a few that belong together.
    fn step(&mut self, deep: u64) -> String {
        match self.rng.below(52) {
            0..=4 => {
                let to = self.one(&PLAIN);
                self.write(to)
            }
            5..=8 => {
                let to = format!("{}[{}]", self.row_of_one(), self.index());
                self.write(&to)
            }
            9 | 10 => {
                let to = format!("{}[{}]", self.one(&ROWS), self.index());
                self.write(&to)
            }
            // Two items change places, or one with itself.
            11 => {
                let j = self.index();
                let x = format!("{}[{j}]", self.row_of_one());
                let y = format!("{}[{j}]", self.row_of_one());
                self.kept += 1;
                let kept = format!("kept_{}", self.kept);
                format!("stick {kept} = {x}\n{x} = {y}\n{y} = {kept}")
            }
            12 => format!("{} = {}", self.one(&ROWS), self.row_of_one()),
            13 => {
                let to = self.row_of_one();
                let row = match self.rng.below(3) {
                    0 => self.one(&ROWS).to_string(),
                    1 => format!("[{}, 1, 2.5]", self.number(2)),
                    _ => self.row_of_one(),
                };
                format!("{to} = {row}")
            }
            14 => format!("{} = {}", self.one(&TABLES), self.one(&TABLES)),
            15 => {
                let row = match self.rng.chance(60) {
                    true => self.one(&ROWS).to_string(),
                    false => self.row_of_one(),
                };
                format!("{row}.push({})", self.number(1))
            }
            16 => {
                let (row, goes) = (self.one(&ROWS), self.one(&GOES));
                format!("if {row}.len() > 3 {{ {row}.{goes} }}")
            }
            17 if deep < 3 => {
                let test = self.test();
                format!("if {test} {{\n{}\n}}", self.steps(2, deep + 1))
            }
            18..=20 if deep < 3 && self.counters.len() < 3 => {
                let counter = ["i", "j"][self.counters.len() - 1];
                let turns = self.one(&["2", "3", "3", "3", "4"]);
                self.counters.push(counter);
                let steps = self.steps(3, deep + 1);
                self.counters.pop();
                format!("for {counter} in 0..{turns} {{\n{steps}\n}}")
            }
            21 => {
                let row = match self.rng.chance(60) {
                    true => self.one(&ROWS).to_string(),
                    false => self.row_of_one(),
                };
                format!("for v in {row} {{ {} += v }}", self.one(&PLAIN))
            }
            22 if deep < 3 => {
                let steps = self.steps(2, deep + 1);
                format!("try {{\n{steps}\n}} ashtray e {{ x = len(e.message) }}")
            }
            24..=26 => self.pick(),
            27..=29 => self.walk(),
            30..=33 | 43..=47 if deep < 3 && self.counters.len() < 3 => self.count(deep),
            34..=37 => self.choose(),
            38..=42 | 48..=51 if deep < 3 && self.counters.len() < 3 => self.held(deep),
            _ => {
                let (to, row) = (self.one(&PLAIN), self.one(&ROWS));
                format!("{to} = {row}.len() + {}", self.one(&NUMBERS))
            }
        }
    }

    /// The smaller one of two items is taken, or so: whichever that is, somebody has just looked at
    /// it. But not where a question before that ends it, or where somebody writes in between.
    fn pick(&mut self) -> String {
        self.kept += 1;
        let at = format!("at_{}", self.kept);
        let (mine, other) = (self.index(), self.index());
        let behind = match self.rng.chance(50) {
            true => format!("[{}]", self.index()),
            false => String::new(),
        };
        let of = match behind.is_empty() {
            true => self.one(&ROWS),
            false => self.one(&TABLES),
        };
        let is = self.one(&["<", "<=", ">", "!="]);
        let also = match self.rng.below(3) {
            0 => format!("{} and ", self.test()),
            _ => String::new(),
        };
        let writes = match self.rng.below(4) {
            0 => format!("{of}[{other}]{behind} = {}\n", self.number(2)),
            _ => String::new(),
        };
        let to = self.one(&PLAIN);
        format!("roll {at} = {mine}\nif {also}{of}[{other}]{behind} {is} {of}[{at}]{behind} {{\n{writes}{at} = {other}\n}}\n{to} += {of}[{at}]{behind}")
    }

    /// The order of two items, or an item that is true or false, says what a number gets, or two
    /// do, and nothing else.
    fn choose(&mut self) -> String {
        let of = [(); 2].map(|()| match self.rng.chance(75) {
            true => self.one(&ROWS).to_string(),
            false => self.row_of_one(),
        });
        let [x, y] = of.map(|of| format!("{of}[{}]", self.index()));
        let [to, other] = [(); 2].map(|()| self.one(&PLAIN));
        let mut before = String::new();
        let test = match self.rng.chance(20) {
            true => {
                self.kept += 1;
                let is = format!("is_{}", self.kept);
                let all = [(); 3].map(|()| self.one(&["true", "false", "x > 1", "z < y"]));
                before = format!("stick {is} = [{}]\n", all.join(", "));
                format!("{is}[{}]", self.index())
            }
            false => format!("{x} {} {y}", self.one(&["<", "<=", ">", ">=", "<"])),
        };
        let gets = [(); 2].map(|()| match self.rng.below(8) {
            0..=2 => format!("{to} += 1"),
            3 => format!("{to} = {x}"),
            4 => format!("{to} = {y}"),
            5 => format!("{to} = {}\n{other} += 1", self.one(&PLAIN)),
            6 => format!("{to} = {}", self.one(&NUMBERS)),
            _ => format!("{other} -= 1\n{to} = {other} + 2"),
        });
        let [then, otherwise] = gets;
        match self.rng.chance(60) {
            true => format!("{before}if {test} {{\n{then}\n}}"),
            false => format!("{before}if {test} {{\n{then}\n}} else {{\n{otherwise}\n}}"),
        }
    }

    /// A loop over a row or a table that writes to a row meanwhile. It sees its list as that was
    /// when it began.
    fn walk(&mut self) -> String {
        let to = self.one(&ROWS);
        let of = match self.rng.below(4) {
            0 => self.row_of_one(),
            _ => self.one(&ROWS).to_string(),
        };
        let sum = self.one(&PLAIN);
        let turn = match self.rng.below(8) {
            0 | 1 => format!("if {to}.len() < 7 {{ {to}.push(v) }}"),
            2 => format!("puts({to}, v)"),
            3 => format!("{sum} += both(v, {to})"),
            4 => format!("sets({to}, {}, v + 1)", self.one(&["0", "1", "2"])),
            5 => format!("{to}[0] = v"),
            6 => format!("if {to}.len() > 1 {{ {to}.pop() }}"),
            _ => {
                let other = self.one(&ROWS);
                format!("puts({to}, v)\nif v == 1 {{ {to} = {other} }}")
            }
        };
        format!("for v in {of} {{\n{turn}\n{sum} += v\n}}")
    }

    /// A loop whose every turn reads a row at its index, and often a second one. It begins at the
    /// row's first item or further on, or below zero, which counts from the end. Some end where
    /// the row does, and some know nothing of that. What else a turn does may change the row.
    fn count(&mut self, deep: u64) -> String {
        let counter = ["i", "j"][self.counters.len() - 1];
        let row = match self.rng.chance(60) {
            true => self.one(&ROWS).to_string(),
            false => self.row_of_one(),
        };
        let first = match self.rng.below(10) {
            0..=4 => "0".to_string(),
            5 => "1".to_string(),
            6 => self.one(&["-1", "-2", "-3"]).to_string(),
            7 => format!("{} % 3", self.one(&PLAIN)),
            _ => format!("({}) + 1", self.counters[self.counters.len() - 1]),
        };
        let end = match self.rng.below(6) {
            0 | 1 => format!("{row}.len()"),
            2 => format!("{row}.len() + 1"),
            _ => self.one(&["2", "3", "3", "4"]).to_string(),
        };
        let sum = self.one(&PLAIN);
        let reads = match self.rng.below(5) {
            0 => format!("{sum} += {}[{counter}] * {row}[{counter}]", self.one(&ROWS)),
            1 => format!("{row}[{counter}] = {row}[{counter}] % 100 + 1"),
            2 => format!(
                "{row}[{counter}] = {sum} % 100\n{sum} += {}[{counter}]",
                self.one(&ROWS)
            ),
            _ => format!("{sum} += {row}[{counter}]"),
        };
        self.counters.push(counter);
        let more = match self.rng.below(8) {
            0 | 1 => String::new(),
            2 => format!("\nif {} {{ break }}", self.test()),
            3..=5 => {
                let when = self.when(counter);
                format!("\nif {when} {{ {} }}", self.other_length(&row))
            }
            _ => format!("\n{}", self.steps(2, deep + 1)),
        };
        self.counters.pop();
        // Behind whatever changed the row: that may have no such item by then.
        let again = match self.rng.below(6) {
            0 => format!("\n{sum} += {row}[{counter}]"),
            1 => format!("\n{row}[{counter}] = {sum} % 100"),
            _ => String::new(),
        };
        format!("for {counter} in {first}..{end} {{\n{reads}{more}{again}\n}}")
    }

    /// A loop whose every turn reads fields of a record. What else a turn does may write one.
    fn held(&mut self, deep: u64) -> String {
        let of = self.one(&RECORDS);
        let counted = self.rng.chance(75);
        self.kept += u64::from(!counted);
        let at = match counted {
            true => ["i", "j"][self.counters.len() - 1].to_string(),
            false => format!("k_{}", self.kept),
        };
        let sum = self.one(&PLAIN);
        let reads = match self.rng.below(8) {
            0..=2 => format!("{sum} += {of}.xs[{at}]"),
            3 => format!("{sum} += {of}.xs[{at}] * {of}.left"),
            4 => format!("{sum} += {of}.left + len({of}.name)"),
            5 => format!("{sum} += {of}.rows[{at}][{}]", self.index()),
            6 => format!("{sum} += {of}.xs[{at}] + {}[{at}]", self.one(&ROWS)),
            _ => format!("{of}.xs[{at}] = {of}.xs[{at}] % 100 + {of}.by"),
        };
        let writes = self.alters();
        let more = match self.rng.below(9) {
            0..=2 => String::new(),
            3 => format!("\nif {} {{ break }}", self.test()),
            4..=6 => format!("\nif {} {{\n{writes}\n}}", self.when(&at)),
            7 => format!("\n{writes}"),
            _ if counted => {
                self.counters.push(["i", "j"][self.counters.len() - 1]);
                let steps = self.steps(2, deep + 1);
                self.counters.pop();
                format!("\n{steps}")
            }
            _ => String::new(),
        };
        if !counted {
            return format!("roll {at} = 0\nwhile {at} < {of}.xs.len() {{\n{reads}\n{at} += 1{more}\nif {at} > 5 {{ break }}\n}}");
        }
        let end = match self.rng.below(4) {
            0 | 1 => format!("{of}.xs.len()"),
            _ => self.one(&["2", "3", "4"]).to_string(),
        };
        let again = match self.rng.below(6) {
            0 => format!("\n{sum} += {of}.xs[{at}]"),
            1 => format!("\n{of}.xs[{at}] = {sum} % 100"),
            2 => format!("\n{sum} += {of}.left"),
            _ => String::new(),
        };
        format!("for {at} in 0..{end} {{\n{reads}{more}{again}\n}}")
    }

    /// One field of a record gets another value, or its list another length, or the name gets
    /// another record.
    fn alters(&mut self) -> String {
        let of = self.one(&RECORDS);
        match self.rng.below(12) {
            0 => format!("{of}.by = {}", self.one(&NUMBERS)),
            1 => format!("{of}.left += 1"),
            2 | 3 => format!("{of}.xs = {}", self.one(&ROWS)),
            4 => format!("{of}.xs = {}", self.row_of_one()),
            5 | 6 => self.other_length(&format!("{of}.xs")),
            7 => format!("{of} = {}", self.one(&RECORDS)),
            8 => format!("{of}.rows = {}", self.one(&TABLES)),
            9 => format!("{of}.xs = {}", self.one(&["null", "7", "[2.5, 1, 0]"])),
            _ => {
                let how = match self.rng.chance(50) {
                    true => self.one(&PLAIN).to_string(),
                    false => (1 + self.rng.below(6)).to_string(),
                };
                let does = self.called("alters");
                format!("{} += {does}({of}, {how})", self.one(&PLAIN))
            }
        }
    }

    /// Which turn of the loop that counts by `at` it is, or something else that is so now and then.
    fn when(&mut self, at: &str) -> String {
        match self.rng.below(4) {
            0 | 1 => format!("{at} == {}", self.rng.below(3)),
            2 => format!("{at} % 2 == {}", self.rng.below(2)),
            _ => self.test(),
        }
    }

    /// The function `name`, or one of two by the turn: that one nobody can write in its place.
    fn called(&mut self, name: &str) -> String {
        match self.rng.chance(60) {
            true => name.to_string(),
            false => format!("[{name}, spares][turn % 2]"),
        }
    }

    /// The list `of` gets longer or shorter, mostly shorter, or another one is put in its place.
    fn other_length(&mut self, of: &str) -> String {
        match self.rng.below(10) {
            0 | 1 => format!("{of}.remove(0)"),
            2 => format!("{of}.pop()"),
            3 | 4 => {
                let (does, how) = (self.called("cuts"), self.one(&["1", "2", "x"]));
                format!("{} += {does}({of}, {how})", self.one(&PLAIN))
            }
            5 | 6 => format!("{of} = {of}.slice({})", self.one(&["1", "0, 2", "0"])),
            7 => {
                let v = self.one(&NUMBERS);
                format!("if {of}.len() < 7 {{ {of}.push({v}) }}")
            }
            8 => format!("puts({of}, {})", self.one(&NUMBERS)),
            _ => format!("{of} = {}", self.one(&ROWS)),
        }
    }

    fn steps(&mut self, most: u64, deep: u64) -> String {
        let all: Vec<String> = (0..1 + self.rng.below(most + 1))
            .map(|_| self.step(deep))
            .collect();
        all.join("\n")
    }

    /// The function that does it all, in a loop of `n` turns.
    fn work(&mut self) -> String {
        let last = match self.rng.chance(50) {
            true => "a0[0]".to_string(),
            false => self.row(),
        };
        let table = format!("[{}, given, {last}]", self.row());
        let by = self.one(&["2", "2", "2.5"]);
        let other = match self.rng.chance(40) {
            true => "o".to_string(),
            false => format!("holds({}, b, 1)", self.one(&["q", "q", "p", "a[1]"])),
        };
        self.counters.push("turn % 3");
        let steps: Vec<String> = (0..4 + self.rng.below(5)).map(|_| self.step(1)).collect();
        self.counters.pop();
        [
            "pull work(a0, b0, given, n) {",
            "roll a = a0\nroll b = b0",
            &format!("roll c = {table}"),
            "roll p = a[0]\nroll q = given",
            "roll x = 1\nroll y = 2.5\nroll z = n",
            &format!("roll o = holds(p, a, {by})\nroll w = {other}"),
            "for turn in 0..n {",
            &steps.join("\n"),
            "if p.len() > 6 { p = [x, 1, 2] }\nif q.len() > 6 { q = [1, y, 2] }",
            "}\nsnuff [a, b, c, p, q, x, y, z, o, w]\n}",
        ]
        .join("\n")
    }
}
