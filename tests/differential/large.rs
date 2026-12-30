// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs whose variables get large lists from calls, one after the other.
//!
//! A call makes a list of a hundred rows. A variable gets it and hands it on to another
//! one, is written over with something small, is given to a function that makes as many
//! rows, and gets the next one, in the turns of a loop. The lists come from a function by
//! name, from an object's and through a value. They lie in a field now and then, and some
//! functions give back what they were given.
//!
//! What the programs look for is a list that stays too long: in a register's place after
//! the register was written over, or where the next call's result goes. Nothing that one
//! prints says so. In a build that counts values ([`super::alive`]) a list more at a time
//! is a hundred and one values more, where [`super::alive::LONGER`] may be. The other
//! kinds of random programs have lists too small for that.
//!
//! `DIFF_LARGE_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed;
use super::Case;

/// Who makes the lists, and who takes them.
const FUNCTIONS: [&str; 6] = [
    "pull rows(n) {\nroll all = []\nfor i in 0..n { all.push([i]) }\nsnuff all\n}",
    "pull made(self, n) {\nself.times += 1\nsnuff rows(n)\n}",
    "pull size(some, n) {\nroll all = rows(n)\nsnuff all.len() + some.len()\n}",
    "pull first(some) {\nroll sum = 0\nfor i in 0..2 { sum += some[i % some.len()].len() }\nsnuff sum\n}",
    "pull same(some) {\nroll it = some\nfor i in 0..1 { it = some }\nsnuff it\n}",
    "pull kept(o, some) {\nroll was = o.items\nfor i in 0..1 { o.items = some }\nsnuff was\n}",
];

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x1A26_E115),
        many: 0,
    };
    let mut out: Vec<String> = FUNCTIONS.iter().map(|f| f.to_string()).collect();
    out.push(g.work());
    for _ in 0..1 + g.rng.below(2) {
        let n = 2 + g.rng.below(5);
        out.push(format!(
            "exhale work({{times: 0, made: made, items: [[7]]}}, [[1], [2], [3]], rows, {n})"
        ));
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("large-random/{seed}"), stmts)
}

struct Gen {
    rng: Rng,
    /// How many variables there are for the lists.
    many: u64,
}

impl Gen {
    fn variable(&mut self) -> String {
        format!("v{}", self.rng.below(self.many))
    }

    /// One of those, or the small list that is there all the time.
    fn some(&mut self) -> String {
        match self.rng.chance(30) {
            true => "few".to_string(),
            false => self.variable(),
        }
    }

    /// What a variable gets.
    fn value(&mut self) -> String {
        match self.rng.below(100) {
            0..=21 => "rows(100)".to_string(),
            22..=33 => "o.made(o, 100)".to_string(),
            34..=41 => "f(100)".to_string(),
            42..=61 => "few".to_string(),
            62..=71 => self.variable(),
            72..=79 => "o.items".to_string(),
            80..=86 => format!("same({})", self.variable()),
            87..=92 => format!("kept(o, {})", self.some()),
            _ => "[[1], [2]]".to_string(),
        }
    }

    /// One statement, in so many blocks of the function.
    fn step(&mut self, deep: u64) -> String {
        match self.rng.below(100) {
            0..=44 => format!("{} = {}", self.variable(), self.value()),
            45..=59 => format!("sum += {}.len()", self.variable()),
            60..=71 => format!("sum += size({}, 100)", self.some()),
            72..=79 => format!("sum += first({})", self.variable()),
            80..=85 => format!("o.items = {}", self.some()),
            86..=89 => "exhale sum".to_string(),
            90..=95 if deep < 2 => {
                let test = ["sum % 2 == 0", "sum % 3 == 1"][self.rng.below(2) as usize];
                format!("if {test} {{\n{}\n}}", self.steps(1, 3, deep + 1))
            }
            _ if deep < 1 => {
                let turns = 1 + self.rng.below(3);
                format!("for k in 0..{turns} {{\n{}\n}}", self.steps(1, 3, deep + 1))
            }
            _ => "sum += 1".to_string(),
        }
    }

    fn steps(&mut self, least: u64, most: u64, deep: u64) -> String {
        let n = least + self.rng.below(most - least + 1);
        let all: Vec<String> = (0..n).map(|_| self.step(deep)).collect();
        all.join("\n")
    }

    /// The function with the loop, whose variables have something small or a large list to
    /// begin with.
    fn work(&mut self) -> String {
        self.many = 2 + self.rng.below(3);
        let mut out = vec![
            "pull work(o, few, f, n) {".to_string(),
            "roll sum = 0".to_string(),
        ];
        for k in 0..self.many {
            let first = match self.rng.chance(20) {
                true => "rows(100)",
                false => "few",
            };
            out.push(format!("roll v{k} = {first}"));
        }
        if self.rng.chance(50) {
            out.push(self.steps(1, 2, 1));
        }
        out.push(format!("for i in 0..n {{\n{}\n}}", self.steps(3, 9, 0)));
        let sizes: Vec<String> = (0..self.many).map(|k| format!("v{k}.len()")).collect();
        out.push(format!(
            "snuff [sum, o.times, o.items.len(), {}]",
            sizes.join(", ")
        ));
        out.push("}".to_string());
        out.join("\n")
    }
}
