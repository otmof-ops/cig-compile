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
//!   them. One `try` may lie in another.
//! - **Some have a `finally`,** and some of those no catch. It counts and shows, and some
//!   write a variable, raise an error, leave by a way of their own, or have a `try` or a loop
//!   in them. Such a `try` is left by a `break`, a `continue` and a `snuff` now and then, too.
//! - **Variables are shared.** Behind a declaration stand functions that read the variable
//!   and write it, and calls of them stand here and there. They are small, so most are in
//!   place where they are called. One is given the variable itself and writes it before it
//!   reads what it was given; others give what it had, or add to the list in it. One writes
//!   it in a `try` and has it as it was in a `finally`, and raises now and then. One goes
//!   round a loop with a `finally` in each turn, so machine code calls it. And who calls them
//!   has had the variable before, reads it right behind the call, or walks the list in it at
//!   the time. Some of the functions are kept somewhere, and are called again when the one
//!   that made them is long over.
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
        wraps.wrap(&mut stmts, 0, &Inside::default());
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

/// What the statements stand in.
#[derive(Clone, Default)]
struct Inside {
    function: bool,
    /// The ways out of the turn of a loop. A `continue` in a `while` could go past what counts
    /// its turns.
    turns: &'static [&'static str],
    /// The variables there are, and those of them that may be written.
    names: Vec<String>,
    rolls: Vec<String>,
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
                    let inside = Inside {
                        function: true,
                        turns: &[],
                        rolls: takes.clone(),
                        names: takes,
                    };
                    self.wrap(body, 1, &inside);
                }
            }
        }
    }

    /// Some runs of `stmts` go into a `try`, and some of what is in their blocks.
    fn wrap(&mut self, stmts: &mut Vec<Stmt>, deep: u32, inside: &Inside) {
        let mut inside = inside.clone();
        let mut i = 0;
        while i < stmts.len() {
            inside.names.extend(stmts[i].variable("stick"));
            let roll = stmts[i].variable("roll");
            inside.names.extend(roll.clone());
            inside.rolls.extend(roll);
            let is_other = !stmts[i].starts("pull") && !stmts[i].starts("try");
            let turns: &[&str] = match () {
                () if stmts[i].starts("for") => &["break", "continue"],
                () if stmts[i].starts("while") => &["break"],
                () => inside.turns,
            };
            if let (true, Stmt::Block { head, body, more }) = (is_other, &mut stmts[i]) {
                let mut within = inside.clone();
                within.turns = turns;
                let counts = head
                    .strip_prefix("for ")
                    .and_then(|of| of.split(' ').next());
                within.names.extend(counts.map(str::to_string));
                self.wrap(body, deep + 1, &within);
                for (_, body) in more {
                    self.wrap(body, deep + 1, &inside);
                }
            }
            let often = if deep > 0 { 16 } else { 10 };
            if !stmts[i].declares() && self.rng.chance(often) {
                let most = *self.one_of(&[&1, &2, &3, &4, &6, &9]);
                let run = stmts[i..].iter().take(most);
                let run = run.take_while(|stmt| !stmt.declares()).count();
                let body = stmts.splice(i..i + run, []).collect();
                let tried = self.tried(body, &inside);
                stmts.insert(i, tried);
            }
            i += 1;
        }
    }

    /// `what` in some turns, by a number that goes up in each.
    fn now_and_then(&mut self, what: impl Into<String>) -> [Stmt; 2] {
        let every = *self.one_of(&[&2, &3, &5, &7, &11]);
        let which = self.rng.below(2);
        let now = format!("if z_.n % {every} == {which} {{");
        let what = Stmt::block(now, vec![Stmt::line(what)]);
        [Stmt::line("z_.n += 1"), what]
    }

    /// The same somewhere among these.
    fn put(&mut self, what: impl Into<String>, among: &mut Vec<Stmt>) {
        let at = self.rng.below(among.len() as u64 + 1) as usize;
        let what = self.now_and_then(what);
        among.splice(at..at, what);
    }

    fn name(&mut self, of: &[String]) -> Option<String> {
        of.get(self.rng.below(of.len() as u64) as usize).cloned()
    }

    /// A way out of where these statements stand, if there is any.
    fn way_out(&mut self, inside: &Inside) -> Option<String> {
        let name = self.name(&inside.names);
        let gives = name.unwrap_or_else(|| "z_.n".to_string());
        let mut ways: Vec<String> = inside.turns.iter().map(|way| way.to_string()).collect();
        if inside.function {
            ways.push(format!("snuff {gives}"));
        }
        let which = self.rng.below(ways.len().max(1) as u64) as usize;
        ways.into_iter().nth(which)
    }

    /// The statements of a `finally`.
    fn last(&mut self, number: u32, inside: &Inside) -> Vec<Stmt> {
        let mut last = vec![Stmt::line("z_.n += 2")];
        if self.rng.chance(60) {
            let name = self.name(&inside.names);
            last.extend(
                name.map(|name| Stmt::Line(format!("exhale \"f{number}\", show_({name})"))),
            );
        }
        for _ in 0..self.rng.below(3) {
            match self.rng.below(8) {
                0 | 1 => {
                    let gives = ["z_.n", "[z_.n, 7]", "\"last\"", "z_.one"];
                    let gives = self.one_of(&gives);
                    let name = self.name(&inside.rolls);
                    if let Some(name) = name {
                        self.put(format!("{name} = {gives}"), &mut last);
                    }
                }
                2 => {
                    let raises = self.one_of(&RAISES);
                    self.put(raises, &mut last);
                }
                3 | 4 => {
                    if let Some(way) = self.way_out(inside) {
                        self.put(way, &mut last);
                    }
                }
                5 => {
                    // A `try` of its own, whose error waits beside the one that came here.
                    let raises = self.one_of(&RAISES);
                    let body = self.now_and_then(raises).into_iter().collect();
                    let mut more = Vec::new();
                    let has_a_catch = self.rng.chance(70);
                    if has_a_catch {
                        let says = Stmt::Line(format!("exhale \"i{number}\", i{number}_.kind"));
                        more.push((format!("}} ashtray i{number}_ {{"), vec![says]));
                    }
                    if !has_a_catch || self.rng.chance(30) {
                        more.push(("} finally {".to_string(), vec![Stmt::line("z_.n += 1")]));
                    }
                    let head = "try {".to_string();
                    last.push(Stmt::Block { head, body, more });
                }
                6 => {
                    // A loop, whose ways out are its own.
                    let turns = format!("for q{number}_ in 0..4 {{");
                    let own = format!("if q{number}_ == z_.n % 4 {{");
                    let way = self.one_of(&["break", "continue"]);
                    let body = vec![
                        Stmt::block(own, vec![Stmt::line(way)]),
                        Stmt::line("z_.one = z_.n"),
                    ];
                    last.push(Stmt::block(turns, body));
                }
                _ => {
                    let what = ["raise_(z_.n % 5)", "z_.one = [z_.n].map(pack(v_) => v_)[0]"];
                    let what = self.one_of(&what);
                    last.push(Stmt::line(what));
                }
            }
        }
        last
    }

    /// `body` in a `try`, with what may raise among its statements.
    fn tried(&mut self, mut body: Vec<Stmt>, inside: &Inside) -> Stmt {
        let number = self.number();
        for _ in 0..*self.one_of(&[&0, &1, &1, &1, &2]) {
            let raises = self.one_of(&RAISES);
            self.put(raises, &mut body);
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
            let name = self.name(&inside.names);
            says.extend(name.map(|name| format!(", show_({name})")));
        }
        let mut caught = vec![Stmt::Line(says)];
        if self.rng.chance(30) {
            caught.push(Stmt::line("z_.n += 1"));
        }
        let has_a_finally = self.rng.chance(40);
        let mut more = Vec::new();
        if has_a_finally {
            if self.rng.chance(50) {
                if let Some(way) = self.way_out(inside) {
                    self.put(way, &mut body);
                }
            }
            if self.rng.chance(25) {
                if let Some(way) = self.way_out(inside) {
                    self.put(way, &mut caught);
                }
            }
        }
        if !has_a_finally || self.rng.chance(60) {
            more.push((format!("}} ashtray e{number}_ {{"), caught));
        }
        if has_a_finally {
            let last = self.last(number, inside);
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
            let mut writes = |does: &str, lines: &[String]| {
                let body = lines.iter().map(Stmt::line).collect();
                functions.push(Stmt::block(format!("pull {does}{number}_(x) {{"), body));
            };
            let puts = format!("{name} = x");
            writes("put", &[puts.clone(), "snuff x".to_string()]);
            let had = format!("stick o_ = {name}");
            writes("was", &[had, puts, "snuff o_".to_string()]);
            let gives = format!("snuff [x, {name}]");
            writes("late", &[format!("{name} = z_.n"), gives]);
            let adds = format!("{name}.push(x)");
            let lists = format!("if type_of({name}) == \"list\" {{");
            let body = vec![
                Stmt::block(lists, vec![Stmt::Line(adds)]),
                Stmt::Line(format!("snuff {name}")),
            ];
            functions.push(Stmt::block(format!("pull adds{number}_(x) {{"), body));
            let ends = |head: String, body: Vec<Stmt>, last: Vec<Stmt>| Stmt::Block {
                head,
                body,
                more: vec![("} finally {".to_string(), last)],
            };
            let raises = Stmt::Line(format!("cough \"safe{number}\""));
            let tried = vec![
                Stmt::Line(format!("{name} = x")),
                Stmt::block("if z_.n % 5 == 4 {", vec![raises]),
                Stmt::Line(format!("snuff [z_.n, {name}]")),
            ];
            let back = vec![Stmt::Line(format!("{name} = o_"))];
            let body = vec![
                Stmt::Line(format!("stick o_ = {name}")),
                ends("try {".to_string(), tried, back),
            ];
            functions.push(Stmt::block(format!("pull safe{number}_(x) {{"), body));
            let turn = vec![
                Stmt::block("if w_ == 3 {", vec![Stmt::line("continue")]),
                Stmt::Line(format!("{name} = w_")),
                Stmt::block(
                    "if z_.n % 7 == 6 {",
                    vec![Stmt::Line(format!("snuff {name}"))],
                ),
            ];
            let counts = vec![Stmt::line("s_ += 1"), Stmt::line("z_.n += 1")];
            let turns = vec![ends("try {".to_string(), turn, counts)];
            let body = vec![
                Stmt::line("roll s_ = 0"),
                Stmt::block(format!("for w_ in [x, {name}, 3] {{"), turns),
                Stmt::line("snuff s_"),
            ];
            functions.push(Stmt::block(format!("pull goes{number}_(x) {{"), body));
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
        let shows = |what: &str| {
            format!("exhale \"s{number}\", show_({name}), show_({what}), show_({name})")
        };
        let calls = [
            format!("exhale \"s{number}\", show_(get{number}_())"),
            format!("z_.one = get{number}_()"),
            format!("{name} = get{number}_()"),
            format!("put{number}_({name})"),
            format!("put{number}_(z_.n)"),
            format!("put{number}_([z_.n])"),
            format!("{name} = put{number}_({name})"),
            format!("{name} = was{number}_({name})"),
            format!("z_.one = was{number}_([z_.n, 1])"),
            shows(&format!("was{number}_([z_.n])")),
            shows(&format!("late{number}_({name})")),
            shows(&format!("adds{number}_(z_.n)")),
            shows(&format!("goes{number}_({name})")),
        ];
        if of.is_written && self.rng.chance(40) {
            return self.call_beside(of);
        }
        let many = if of.is_written { calls.len() } else { 3 };
        let call = &calls[self.rng.below(many as u64) as usize];
        Stmt::Line(call.clone())
    }

    /// A call that writes the variable `of` while its caller has what it held from before,
    /// or walks the list in it.
    fn call_beside(&mut self, of: &Shared) -> Stmt {
        let Shared { name, number, .. } = of;
        let walks = self.rng.chance(40);
        let what = self.one_of(match walks {
            true => &["e_", "[e_]", "z_.n"],
            false => &["b_", "[b_]", "z_.n", "[z_.n, 2]"],
        });
        // No list gets one that may have it.
        let every = ["put", "was", "late", "adds", "safe", "safe", "goes"];
        let (does, what) = match self.one_of(&every) {
            "adds" => ("adds", "z_.n"),
            does => (does, what),
        };
        let calls = format!("{does}{number}_({what})");
        // That one raises now and then.
        let made = |call: String| match does {
            "safe" => Stmt::Block {
                head: "try {".to_string(),
                body: vec![Stmt::Line(call)],
                more: vec![(
                    "} ashtray c_ {".to_string(),
                    vec![Stmt::line("exhale c_.message, c_.line")],
                )],
            },
            _ => Stmt::Line(call),
        };
        let shows = |had: &str| format!("exhale \"s{number}\", show_({had}), show_({name})");
        if !walks {
            let mut body = vec![Stmt::Line(format!("stick b_ = {name}"))];
            match self.rng.below(3) {
                0 => body.push(made(calls)),
                1 => body.push(made(format!("{name} = {calls}"))),
                _ => body.push(made(format!("exhale show_({calls}), show_(b_)"))),
            }
            body.push(Stmt::Line(shows("b_")));
            return Stmt::block("if z_.n >= 0 {", body);
        }
        // Each walk may double the list, so a long one is left.
        let is_long = format!("if type_of({name}) == \"list\" and len({name}) > 9 {{");
        let body = vec![
            made(calls),
            Stmt::Line(shows("e_")),
            Stmt::block(is_long, vec![Stmt::line("break")]),
        ];
        let turns = Stmt::block(format!("for e_ in {name} {{"), body);
        Stmt::block(format!("if type_of({name}) == \"list\" {{"), vec![turns])
    }
}
