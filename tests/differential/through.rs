// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs whose loops call functions through values: a function a loop
//! is given, one read from a list, one that lies in a map and is called by its
//! name there, closures that read and write what they captured.
//!
//! Machine code of such a call is written for each function a run was seen to
//! call there, behind a question whether the value is that one
//! (`crates/cig-codegen/src/splice.rs`; cig-script's decision 0019). What the
//! programs look for is the question's answer kept too long, a variable read in
//! another closure than the one that is called, a frame without its closure,
//! and what one function wrote to a variable that another one, or the loop
//! itself, has in view.
//!
//! So the values come in families, each of functions that take the same: some
//! have a name, some are written where the family is, and some were made by a
//! function that gave them variables of their own, now and then two on one
//! variable. A family has one to six of them, since a run remembers four. The
//! loops call one that stays, one that changes, and one read from the family in
//! every turn; a loop may be in a closure itself, on the variable its callees
//! write; and once in a while the value is no function, or is given an argument
//! too many. The map that has one under a name (`o.go(x)`) gets another there
//! while the loop runs, or is replaced by a map whose keys lie elsewhere.
//!
//! One in five of a family's functions gives back what a walk of `map` or `filter`
//! makes, whose function calls another one by its name. It wasn't so until
//! 2027: functions were handed on, and lists were walked, and never the one
//! inside of the other. That hid a frame with somebody else's function in it.
//!
//! A loop makes new ones as well, by a function that is written in place when
//! what the new one captures are its registers. The programs call what was made
//! at once, later, or in another loop, when those registers are another call's.
//!
//! `DIFF_THROUGH_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`,
//! shrunk like `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed::{self, Gen, Kind, Names, HELD};
use super::Case;

/// What the functions of a family take, and what they give.
const TAKES: [(&[Kind], Kind); 6] = [
    (&[Kind::List, Kind::Number], Kind::Number),
    (&[Kind::Map, Kind::Number], Kind::Number),
    (&[Kind::Number], Kind::Number),
    (&[Kind::Number, Kind::Number], Kind::Number),
    (&[Kind::Map], Kind::Any),
    (&[Kind::Any, Kind::List], Kind::Any),
];

/// The variables a maker gives the functions it makes, each with what it is.
const KEPT: [(&str, Kind); 4] = [
    ("c0", Kind::Number),
    ("c1", Kind::List),
    ("c2", Kind::Map),
    ("w", Kind::Number),
];

/// What a function that is called in a loop to make one takes.
const MAKES: [(&str, Kind); 3] = [("x0", Kind::Number), ("x1", Kind::List), ("x2", Kind::Map)];

/// The statements of program `seed`: dropping any of the last ones leaves a
/// program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x7B0C_3A11),
        functions: Vec::new(),
        locals: 0,
    };
    let mut out = Vec::new();
    for _ in 0..1 + g.rng.below(3) {
        out.push(g.function());
    }
    for k in 0..1 + g.rng.below(2) {
        let (takes, gives) = TAKES[g.rng.below(TAKES.len() as u64) as usize];
        family(&mut g, &mut out, k, takes, gives);
        let caught = g.rng.chance(40);
        let around = g.rng.chance(25);
        out.push(work(&mut g, k, takes, gives, caught, around));
        if around {
            let (n, l) = (g.rng.below(5), g.list());
            out.push(format!("stick work{k} = scope{k}({n}, {l})"));
        }
        for _ in 0..1 + g.rng.below(3) {
            let (l, m, n) = (g.list(), g.map(), 1 + g.rng.below(30));
            out.push(format!(
                "try {{\nexhale work{k}(fam{k}, {l}, {m}, {n})\n}} ashtray e {{\nexhale \"work{k}\", e.kind, e.message, e.line\n}}"
            ));
        }
    }
    if g.rng.chance(50) {
        let (l, m) = (g.list(), g.map());
        let (takes, gives) = TAKES[g.rng.below(TAKES.len() as u64) as usize];
        family(&mut g, &mut out, 2, takes, gives);
        out.push(format!("roll l = {l}"));
        out.push(format!("roll m = {m}"));
        out.extend(HELD.map(str::to_string));
        out.extend(
            ["stick fs = fam2", "stick h = fs[0]", "roll k = h", OBJECT].map(str::to_string),
        );
        let n = 1 + g.rng.below(25);
        let caught = g.rng.chance(70);
        out.push(turns(&mut g, &n.to_string(), takes, gives, caught));
        out.push("exhale t, s, g, v, l, m".to_string());
    }
    // In one program of three the map has its function under the name of a builtin
    // method. The runtime makes such a call.
    if g.rng.below(3) == 0 {
        let name = ["get", "set", "count", "find", "inc"][g.rng.below(5) as usize];
        for stmt in &mut out {
            *stmt = stmt
                .replace(".go", &format!(".{name}"))
                .replace("go: ", &format!("{name}: "))
                .replace("\"go\"", &format!("\"{name}\""));
        }
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("through-random/{seed}"), stmts)
}

/// The map whose function `go` the loops call.
const OBJECT: &str = "roll o = {n: 0, go: k, a: 1}";

/// The parameters of a function that takes `takes`.
fn params(takes: &[Kind]) -> (Names, String) {
    let named = takes.iter().enumerate();
    let names: Names = named.map(|(p, kind)| (format!("p{p}"), *kind)).collect();
    let listed: Vec<String> = names.iter().map(|(name, _)| name.clone()).collect();
    (names, listed.join(", "))
}

/// What is between the braces of a function with `names` in reach.
fn body(g: &mut Gen, mut names: Names, gives: Kind, kept: bool) -> String {
    let mut lines = Vec::new();
    for _ in 0..g.rng.below(4) {
        lines.push(match kept && g.rng.chance(50) {
            true => {
                let by = g.value(Kind::Number, &names, 1);
                match g.rng.below(6) {
                    0 => format!("c0 = {by}"),
                    1 => "c1 = [w, c0, 1]".to_string(),
                    2 => format!("c2 = {{a: {by}, b: 1, l: c1, s: \"c\"}}"),
                    3 => format!("w = w * 2 % 1000 + {by}"),
                    _ => format!("w = w + {by}"),
                }
            }
            false => g.step(&mut names, gives),
        });
    }
    if !g.rng.chance(10) {
        lines.push(format!("snuff {}", given_back(g, &names, gives)));
    }
    lines.join("\n")
}

/// What a function of a family gives back: a value like any other, or what a walk makes.
fn given_back(g: &mut Gen, names: &Names, gives: Kind) -> String {
    match matches!(gives, Kind::Number | Kind::Any) && g.rng.chance(20) {
        true => walked(g, names, gives),
        false => g.value(gives, names, 2),
    }
}

/// A walk of `map` or `filter` over a list in reach, whose function calls one of the program's small
/// functions by its name. It goes in place, in a function that is in place at a call through a
/// value. Where the small one stops in the middle, for another kind or an error, each call around
/// it gets a frame, and each frame its own function.
fn walked(g: &mut Gen, names: &Names, gives: Kind) -> String {
    let over = match g.rng.below(3) {
        0 => format!("[{}, {}]", g.whole(names), g.whole(names)),
        _ => g.value(Kind::List, names, 1),
    };
    let mut inside = names.clone();
    inside.push(("q".to_string(), Kind::Number));
    let at = g.rng.below(g.functions.len() as u64) as usize;
    let call = g.call_of(at, &inside, 0);
    match (g.rng.below(4), gives) {
        (0, Kind::Number) => format!("{over}.filter(pack(q) => {call} != q).len()"),
        (_, Kind::Number) => format!("{over}.map(pack(q) => {call})[0]"),
        (0, _) => format!("{over}.filter(pack(q) => {call} != q)"),
        _ => format!("{over}.map(pack(q) => {call})"),
    }
}

/// The family `k`: a list of functions that take the same, as `fam{k}`.
fn family(g: &mut Gen, out: &mut Vec<String>, k: u64, takes: &[Kind], gives: Kind) {
    let (names, listed) = params(takes);
    let mut values = Vec::new();
    let many = match g.rng.below(10) {
        0..=3 => 1,
        4..=6 => 2,
        7 => 3,
        8 => 4,
        _ => 6,
    };
    while values.len() < many {
        let at = values.len();
        match g.rng.below(6) {
            0 => {
                let own = body(g, names.clone(), gives, false);
                out.push(format!("pull h{k}x{at}({listed}) {{\n{own}\n}}"));
                values.push(format!("h{k}x{at}"));
            }
            1 => {
                let gives = given_back(g, &names, gives);
                values.push(format!("pack({listed}) => {gives}"));
            }
            // One maker's: on variables of its own, or two of them on the same.
            n => {
                let kept = KEPT.map(|(name, kind)| (name.to_string(), kind));
                let reach: Names = names.iter().cloned().chain(kept).collect();
                let (one, two) = (n == 2, n == 5);
                let first = match one {
                    true => {
                        let gives = given_back(g, &reach, gives);
                        format!("pack({listed}) => {gives}")
                    }
                    false => {
                        let own = body(g, reach.clone(), gives, true);
                        format!("pack({listed}) {{\n{own}\n}}")
                    }
                };
                let second = match two {
                    true => {
                        let own = body(g, reach, gives, true);
                        format!("pack({listed}) {{\n{own}\n}}")
                    }
                    false => "null".to_string(),
                };
                out.push(format!(
                    "pull made{k}x{at}(x0, x1, x2) {{\nroll c0 = x0\nroll c1 = x1\nroll c2 = x2\nroll w = 0\nstick one = {first}\nstick two = {second}\nsnuff [one, two]\n}}"
                ));
                let (n, l, m) = (g.number_text(), g.list(), g.map());
                out.push(format!("stick got{k}x{at} = made{k}x{at}({n}, {l}, {m})"));
                values.push(format!("got{k}x{at}[0]"));
                if two {
                    values.push(format!("got{k}x{at}[1]"));
                }
            }
        }
    }
    out.push(format!("stick fam{k} = [{}]", values.join(", ")));
    // A function that calls what it is given, in the same places.
    out.push(format!(
        "pull with{k}(f, {listed}) {{\nsnuff f({listed})\n}}"
    ));
    out.push(format!(
        "pull does{k}(o, {listed}) {{\nsnuff o.go({listed})\n}}"
    ));
    out.push(maker(g, k, takes, gives));
}

/// The function `make{k}`, which makes one that takes what the family's do, for
/// a loop to call. Most often nobody writes again what the new one captures.
fn maker(g: &mut Gen, k: u64, takes: &[Kind], gives: Kind) -> String {
    let (names, listed) = params(takes);
    let mut own: Names = MAKES.map(|(name, kind)| (name.to_string(), kind)).to_vec();
    let mut lines = Vec::new();
    for _ in 0..g.rng.below(4) {
        lines.push(match g.rng.below(6) {
            0 => g.step(&mut own, Kind::Any),
            1 => g.change(&own, 1),
            n => {
                g.locals += 1;
                let name = format!("v{}", g.locals);
                let kind = [Kind::Number, Kind::Number, Kind::Text, Kind::Any][n as usize - 2];
                let line = format!("stick {name} = {}", g.value(kind, &own, 2));
                own.push((name, kind));
                line
            }
        });
    }
    let reach: Names = names.iter().cloned().chain(own.clone()).collect();
    let made = |g: &mut Gen| format!("pack({listed}) => {}", g.value(gives, &reach, 2));
    lines.push(match g.rng.below(8) {
        // One on each of two ways, and one whose captured variable changes.
        0 => {
            let (one, two) = (made(g), made(g));
            format!("if {} {{\nsnuff {one}\n}}\nsnuff {two}", g.truth(&own, 1))
        }
        1 => {
            let gives = g.value(gives, &reach, 1);
            format!("snuff pack({listed}) {{\nx0 = x0 + 1\nsnuff {gives}\n}}")
        }
        2 => {
            let own = body(g, reach.clone(), gives, false);
            format!("snuff pack({listed}) {{\n{own}\n}}")
        }
        _ => format!("snuff {}", made(g)),
    });
    format!("pull make{k}(x0, x1, x2) {{\n{}\n}}", lines.join("\n"))
}

/// A function that takes a family, a list, a map and a number of turns, and
/// calls the family's in its loop. With `around` it is a closure, on a variable
/// that one of the functions it calls writes.
fn work(g: &mut Gen, k: u64, takes: &[Kind], gives: Kind, caught: bool, around: bool) -> String {
    let held = HELD.join("\n");
    let loops = turns(g, "n", takes, gives, caught)
        .replace("with2(", &format!("with{k}("))
        .replace("does2(", &format!("does{k}("))
        .replace("make2(", &format!("make{k}("));
    let first = format!("stick h = fs[0]\nroll k = fs[fs.len() - 1]\n{OBJECT}");
    match around {
        false => format!(
            "pull work{k}(fs, l, m, n) {{\n{held}\n{first}\n{loops}\nsnuff [t, s, g, v, l, m]\n}}"
        ),
        true => format!(
            "pull scope{k}(x0, x1) {{\nroll w = x0\nroll c1 = x1\nstick note = pack(x) {{\nw = w + x\nc1.push(w)\nif w % 5 == 0 {{\nc1 = [w]\n}}\nsnuff w\n}}\nsnuff pack(fs, l, m, n) {{\n{held}\n{first}\n{}\nsnuff [t, s, g, v, l, m, w, c1]\n}}\n}}",
            loops.replacen("{\n", "{\nnote(i)\nt = t + w + c1[c1.len() - 1]\n", 1)
        ),
    }
}

/// A loop of `n` turns, with `h`, `k` and `fs` to call; with `caught`, what a
/// turn raises is caught in it.
fn turns(g: &mut Gen, n: &str, takes: &[Kind], gives: Kind, caught: bool) -> String {
    let mut lines = vec![format!("for i in 0..{n} {{")];
    if caught {
        lines.push("try {".to_string());
    }
    for _ in 0..2 + g.rng.below(4) {
        lines.push(statement(g, takes, gives, 1));
    }
    if caught {
        lines.push("} ashtray e {\nexhale i, e.message, e.line\n}".to_string());
    }
    lines.push("}".to_string());
    lines.join("\n")
}

/// A statement of a loop, most often around a call through a value.
fn statement(g: &mut Gen, takes: &[Kind], gives: Kind, depth: u32) -> String {
    let names: Names = [
        ("l", Kind::List),
        ("m", Kind::Map),
        ("g", Kind::Grid),
        ("i", Kind::Number),
        ("t", Kind::Number),
        ("s", Kind::Text),
        ("v", Kind::Any),
    ]
    .map(|(name, kind)| (name.to_string(), kind))
    .to_vec();
    let call = call(g, &names, takes);
    match g.rng.below(28) {
        0..=8 => match gives {
            Kind::Number => format!("t = {call}"),
            _ => format!("v = {call}"),
        },
        9 | 10 => call,
        11 if gives == Kind::Number => format!("if {call} > 2 {{\nt = t + 1\n}}"),
        11 | 12 => format!("v = [{call}, i]"),
        13 if depth > 0 => format!(
            "for j in 0..{} {{\n{}\n{}\n}}",
            1 + g.rng.below(4),
            statement(g, takes, gives, depth - 1),
            g.change(&names, 0)
        ),
        // Another function from here on, or none.
        14 | 15 => {
            let other = g.one_of(&[
                "fs[i % fs.len()]",
                "fs[0]",
                "h",
                "5",
                "null",
                "fs[i % fs.len()]",
            ]);
            match g.rng.below(3) {
                0 => format!("k = {other}"),
                _ => format!("if i == {} {{\nk = {other}\n}}", g.rng.below(20)),
            }
        }
        16 => {
            let (turn, name) = (g.rng.below(20), g.one_of(&["t", "l", "m", "v"]));
            let other = match name {
                "l" => g.list(),
                "m" => g.map(),
                _ => g.one_of(&["0.5", "7", "null", "\"o\"", "[2]"]).to_string(),
            };
            format!("if i == {turn} {{\n{name} = {other}\n}}")
        }
        17 => format!(
            "if {} {{\n{}\n}}",
            g.truth(&names, 1),
            g.one_of(&["break", "continue"])
        ),
        18 | 19 => format!("k = {}", made(g, &names)),
        20 => format!("fs[i % fs.len()] = {}", made(g, &names)),
        21 | 22 => {
            let args = args(g, &names, takes);
            format!("v = {}({args})", made(g, &names))
        }
        // The map has another function under the name, or is another map.
        23..=25 => {
            let made = made(g, &names);
            let other = g.one_of(&[
                "o.go = k",
                "o.go = fs[i % fs.len()]",
                "o[\"go\"] = h",
                "o = {go: k, n: i}",
                "o = {n: i, go: h, a: 1}",
                "o.go = null",
                "o.go = MADE",
                "o = {n: i, b: 2, a: 1, go: MADE}",
            ]);
            let other = other.replace("MADE", &made);
            match g.rng.below(3) {
                0 => other,
                _ => format!("if i == {} {{\n{other}\n}}", g.rng.below(20)),
            }
        }
        _ => g.change(&names, 1),
    }
}

/// A function that is made here.
fn made(g: &mut Gen, names: &Names) -> String {
    let takes = MAKES.map(|(_, kind)| match (g.rng.below(25), kind) {
        (0, _) => g.value(Kind::Any, names, 1),
        (1..=13, Kind::Number) => g.whole(names),
        _ => g.value(kind, names, 1),
    });
    format!("make2({})", takes.join(", "))
}

/// A call through a value, with arguments of the kinds its functions take, or
/// now and then others, or one too many: of a variable, an item of a list, or a
/// map's function, there or in a small function that is given it.
fn call(g: &mut Gen, names: &Names, takes: &[Kind]) -> String {
    let args = args(g, names, takes);
    match g.rng.below(17) {
        0..=4 => format!("h({args})"),
        5 | 6 => format!("k({args})"),
        7 | 8 => format!("fs[i % fs.len()]({args})"),
        9 => format!("with2(h, {args})"),
        10 | 11 => format!("with2(fs[i % fs.len()], {args})"),
        12..=14 => format!("o.go({args})"),
        15 => format!("[o, {{go: k, n: i}}][i % 2].go({args})"),
        _ => format!("does2(o, {args})"),
    }
}

fn args(g: &mut Gen, names: &Names, takes: &[Kind]) -> String {
    let mut args: Vec<String> = takes
        .iter()
        .map(|kind| match (g.rng.below(25), kind) {
            (0, _) => g.value(Kind::Any, names, 1),
            (1..=13, Kind::Number) => g.whole(names),
            _ => g.value(*kind, names, 1),
        })
        .collect();
    if g.rng.chance(2) {
        args.push("1".to_string());
    }
    args.join(", ")
}
