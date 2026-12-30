// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Programs of the other random modes with parts of them in a `try`, and with variables
//! that a function inside shares: the random cases of `DIFF_WRAPPED_RANDOM`.
//!
//! A generator writes what somebody thought of. None of the others puts a loop's statements
//! into a `try`, or has a function that writes the variable its loop counts with, and
//! everyday scripts do both. So these programs are the others' own, changed:
//!
//! - **Runs of statements stand in a `try`.** Most have a statement among them that raises
//!   now and then, in one of eleven ways. The catch shows some of the variables as it finds
//!   them. One `try` may lie in another, and some have a `finally`.
//! - **Variables are shared.** Behind a declaration stand functions that read the variable
//!   and write it, and calls of them stand here and there. Some of the functions are kept
//!   somewhere, and are called again when the one that made them is long over.
//!
//! `DIFF_WRAPPED_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk
//! as the other random cases are when one differs.

use std::iter::Peekable;
use std::str::Lines;

use super::gen::{self, Rng};
use super::{called, fields, held, mixed, nested, objects, placed, shared, through, Case};

/// What the changed parts use.
const FIRST: [&str; 3] = [
    "stick z_ = {n: 0, l: [1, 2], none: null, one: 1}",
    "pull show_(v) {\nstick s = str(v)\nif len(s) > 60 {\nsnuff [len(s), s.slice(0, 40)]\n}\nsnuff s\n}",
    "pull raise_(n) {\nif n > 0 {\ncough \"from a function\"\n}\nsnuff n\n}",
];

/// The functions that were kept, called at the end.
const LAST: &str = "for kept_ in z_.l {\nif type_of(kept_) == \"function\" {\nexhale \"kept\", show_(kept_())\n}\n}";

const RAISES: [&str; 11] = [
    "cough \"here\"",
    "cough {kind: \"own\", message: \"a map\"}",
    "z_.one = z_.l[z_.n + 7]",
    "z_.one = 5 % (z_.n - z_.n)",
    "z_.one = z_.l - 1",
    "z_.one = z_.none.nope",
    "z_.one = 9223372036854775807 + z_.n",
    "z_.one = raise_(z_.n)",
    "z_.l.nope()",
    "z_.one = math.sqrt(0 - z_.n)",
    "z_.l[9] = z_.n",
];

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    const OTHERS: [fn(u64) -> Vec<String>; 10] = [
        held::program,
        shared::program,
        mixed::program,
        objects::program,
        nested::program,
        called::program,
        gen::typed_program,
        fields::program,
        placed::program,
        through::program,
    ];
    let mut rng = Rng::new(seed ^ 0x57A9_11ED);
    let other = OTHERS[(seed % OTHERS.len() as u64) as usize];
    let source = other(seed).join("\n");
    let mut stmts = tree(&mut source.lines().peekable());
    let changes = rng.below(3);
    let mut wraps = Wraps { rng, count: 0 };
    if changes != 0 {
        wraps.share(&mut stmts, 0, &[]);
    }
    if changes != 1 {
        wraps.functions(&mut stmts);
        wraps.wrap(&mut stmts, 0, &[]);
    }
    let first = FIRST.iter().map(|stmt| stmt.to_string());
    let changed = stmts.iter().map(|stmt| {
        let mut lines = Vec::new();
        stmt.write(&mut lines);
        lines.join("\n")
    });
    first.chain(changed).chain([LAST.to_string()]).collect()
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("wrapped-random/{seed}"), stmts)
}

/// A statement: a line, or one with blocks.
enum Stmt {
    Line(String),
    Block {
        head: String,
        body: Vec<Stmt>,
        /// What follows on a closing brace, `} else {`, with what is in there.
        more: Vec<(String, Vec<Stmt>)>,
    },
}

/// The statements from here on, up to a closing brace that is none of theirs. The other
/// modes write one statement a line.
fn tree(lines: &mut Peekable<Lines>) -> Vec<Stmt> {
    let mut stmts = Vec::new();
    while let Some(line) = lines.next_if(|line| !line.trim().starts_with('}')) {
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        if !line.ends_with('{') {
            stmts.push(Stmt::Line(line));
            continue;
        }
        let body = tree(lines);
        let mut more = Vec::new();
        while let Some(head) = lines.next().filter(|line| line.trim().ends_with('{')) {
            more.push((head.trim().to_string(), tree(lines)));
        }
        let head = line;
        stmts.push(Stmt::Block { head, body, more });
    }
    stmts
}

impl Stmt {
    fn line(line: impl Into<String>) -> Stmt {
        Stmt::Line(line.into())
    }

    fn block(head: impl Into<String>, body: Vec<Stmt>) -> Stmt {
        Stmt::Block {
            head: head.into(),
            body,
            more: Vec::new(),
        }
    }

    fn write(&self, lines: &mut Vec<String>) {
        let (head, body, more) = match self {
            Stmt::Line(line) => return lines.push(line.clone()),
            Stmt::Block { head, body, more } => (head, body, more),
        };
        lines.push(head.clone());
        body.iter().for_each(|stmt| stmt.write(lines));
        for (head, body) in more {
            lines.push(head.clone());
            body.iter().for_each(|stmt| stmt.write(lines));
        }
        lines.push("}".to_string());
    }

    fn head(&self) -> &str {
        match self {
            Stmt::Line(line) => line,
            Stmt::Block { head, .. } => head,
        }
    }

    fn starts(&self, with: &str) -> bool {
        let rest = self.head().strip_prefix(with);
        rest.is_some_and(|rest| rest.starts_with(' '))
    }

    /// Whether what follows may use a name that this gives.
    fn declares(&self) -> bool {
        ["roll", "stick", "pull"].iter().any(|k| self.starts(k))
    }

    /// The variable that this declares, by `kind`.
    fn variable(&self, kind: &str) -> Option<String> {
        let rest = self.head().strip_prefix(kind)?.strip_prefix(' ')?;
        let name = rest.split(|c: char| !c.is_alphanumeric() && c != '_');
        let is_line = matches!(self, Stmt::Line(_));
        name.map(str::to_string).next().filter(|_| is_line)
    }
}

/// A variable that functions share, and their number: one reads it, and there may be one
/// that writes it.
#[derive(Clone)]
struct Shared {
    name: String,
    number: u32,
    is_written: bool,
}

struct Wraps {
    rng: Rng,
    /// How many names were given so far.
    count: u32,
}

impl Wraps {
    fn one_of<'s, T: ?Sized>(&mut self, of: &[&'s T]) -> &'s T {
        of[self.rng.below(of.len() as u64) as usize]
    }

    fn number(&mut self) -> u32 {
        self.count += 1;
        self.count
    }

    /// Most functions among `stmts` get a `try` here and there, and those in them.
    fn functions(&mut self, stmts: &mut [Stmt]) {
        for stmt in stmts {
            if !stmt.starts("pull") {
                continue;
            }
            if let Stmt::Block { head, body, .. } = stmt {
                self.functions(body);
                if self.rng.chance(70) {
                    let takes = head.split(['(', ')']).nth(1).unwrap_or_default();
                    let takes = takes.split(',').map(str::trim);
                    let takes: Vec<String> = takes
                        .filter(|name| !name.is_empty())
                        .map(str::to_string)
                        .collect();
                    self.wrap(body, 1, &takes);
                }
            }
        }
    }

    /// Some runs of `stmts` go into a `try`, and some of what is in their blocks. `names` are
    /// the variables there are.
    fn wrap(&mut self, stmts: &mut Vec<Stmt>, deep: u32, names: &[String]) {
        let mut names = names.to_vec();
        let mut i = 0;
        while i < stmts.len() {
            let kinds = ["roll", "stick"];
            names.extend(kinds.iter().find_map(|kind| stmts[i].variable(kind)));
            let is_other = !stmts[i].starts("pull") && !stmts[i].starts("try");
            if let (true, Stmt::Block { head, body, more }) = (is_other, &mut stmts[i]) {
                let mut inner = names.clone();
                let counts = head
                    .strip_prefix("for ")
                    .and_then(|of| of.split(' ').next());
                inner.extend(counts.map(str::to_string));
                self.wrap(body, deep + 1, &inner);
                for (_, body) in more {
                    self.wrap(body, deep + 1, &names);
                }
            }
            let often = if deep > 0 { 16 } else { 10 };
            if !stmts[i].declares() && self.rng.chance(often) {
                let most = *self.one_of(&[&1, &2, &3, &4, &6, &9]);
                let run = stmts[i..].iter().take(most);
                let run = run.take_while(|stmt| !stmt.declares()).count();
                let body = stmts.splice(i..i + run, []).collect();
                let tried = self.tried(body, &names);
                stmts.insert(i, tried);
            }
            i += 1;
        }
    }

    /// `body` in a `try`, with what may raise among its statements.
    fn tried(&mut self, mut body: Vec<Stmt>, names: &[String]) -> Stmt {
        let number = self.number();
        for _ in 0..*self.one_of(&[&0, &1, &1, &1, &2]) {
            let at = self.rng.below(body.len() as u64 + 1) as usize;
            let every = *self.one_of(&[&2, &3, &5, &7, &11]);
            let which = self.rng.below(2);
            let raises = self.one_of(&RAISES);
            let now_and_then = format!("if z_.n % {every} == {which} {{");
            let raises = Stmt::block(now_and_then, vec![Stmt::line(raises)]);
            body.splice(at..at, [Stmt::line("z_.n += 1"), raises]);
        }
        if body.len() > 1 && self.rng.chance(20) {
            let from = self.rng.below(body.len() as u64) as usize;
            let to = from + 1 + self.rng.below((body.len() - from) as u64) as usize;
            let inner: Vec<Stmt> = body.splice(from..to, []).collect();
            let caught = [
                format!("cough f{number}_"),
                format!("z_.one = f{number}_.kind"),
                format!("exhale \"in\", f{number}_.kind"),
            ];
            let caught = self.one_of(&caught.each_ref()).clone();
            let caught = vec![(
                format!("}} ashtray f{number}_ {{"),
                vec![Stmt::Line(caught)],
            )];
            let head = "try {".to_string();
            let inner = Stmt::Block {
                head,
                body: inner,
                more: caught,
            };
            body.insert(from, inner);
        }
        let mut says = format!("exhale \"c{number}\", e{number}_.kind");
        for _ in 0..self.rng.below(4) {
            let name = names.get(self.rng.below(names.len() as u64) as usize);
            says.extend(name.map(|name| format!(", show_({name})")));
        }
        let mut caught = vec![Stmt::Line(says)];
        if self.rng.chance(30) {
            caught.push(Stmt::line("z_.n += 1"));
        }
        let mut more = vec![(format!("}} ashtray e{number}_ {{"), caught)];
        if self.rng.chance(15) {
            let mut last = vec![Stmt::line("z_.n += 2")];
            let name = names.get(self.rng.below(names.len() as u64) as usize);
            if let Some(name) = name.filter(|_| self.rng.chance(60)) {
                last.push(Stmt::Line(format!("exhale \"f{number}\", show_({name})")));
            }
            more.push(("} finally {".to_string(), last));
        }
        let head = "try {".to_string();
        Stmt::Block { head, body, more }
    }

    /// Some of the variables that `stmts` declare are shared with functions behind them, and
    /// those of `around` too: here and there one of the functions is called.
    fn share(&mut self, stmts: &mut Vec<Stmt>, deep: u32, around: &[Shared]) {
        let mut all = around.to_vec();
        let mut i = 0;
        while i < stmts.len() {
            let is_function = stmts[i].starts("pull");
            if let Stmt::Block { body, more, .. } = &mut stmts[i] {
                let around = if is_function { &[][..] } else { &all };
                let deep = if is_function { 0 } else { deep + 1 };
                self.share(body, deep, around);
                for (_, body) in more {
                    self.share(body, deep, around);
                }
            }
            let often = if deep > 0 { 30 } else { 22 };
            let name = stmts[i].variable("roll");
            if let Some(name) = name.filter(|_| self.rng.chance(often)) {
                let functions = self.sharing(&name, &mut all);
                let many = functions.len();
                stmts.splice(i + 1..i + 1, functions);
                i += many;
            } else if !all.is_empty() && !stmts[i].declares() && self.rng.chance(22) {
                let of = all[self.rng.below(all.len() as u64) as usize].clone();
                let call = self.call_of(&of);
                stmts.insert(i, call);
                i += 1;
            }
            i += 1;
        }
    }

    /// The functions that share the variable `name`, which is one of `all` then.
    fn sharing(&mut self, name: &str, all: &mut Vec<Shared>) -> Vec<Stmt> {
        let number = self.number();
        let gives = vec![Stmt::Line(format!("snuff {name}"))];
        let mut functions = vec![Stmt::block(format!("pull get{number}_() {{"), gives)];
        let is_written = self.rng.chance(70);
        if is_written {
            let puts = vec![Stmt::Line(format!("{name} = x")), Stmt::line("snuff x")];
            functions.push(Stmt::block(format!("pull put{number}_(x) {{"), puts));
        }
        if self.rng.chance(25) {
            functions.push(Stmt::Line(format!("z_.l.push(get{number}_)")));
        }
        all.push(Shared {
            name: name.to_string(),
            number,
            is_written,
        });
        functions
    }

    fn call_of(&mut self, of: &Shared) -> Stmt {
        let Shared { name, number, .. } = of;
        let calls = [
            format!("exhale \"s{number}\", show_(get{number}_())"),
            format!("z_.one = get{number}_()"),
            format!("{name} = get{number}_()"),
            format!("put{number}_({name})"),
            format!("put{number}_(z_.n)"),
            format!("put{number}_([z_.n])"),
            format!("{name} = put{number}_({name})"),
        ];
        let many = if of.is_written { calls.len() } else { 3 };
        let call = &calls[self.rng.below(many as u64) as usize];
        Stmt::Line(call.clone())
    }
}
