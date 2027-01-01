// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random programs whose functions walk a list with a function that they're handed: `each`,
//! `fold`, `first` and what else scripts write for themselves, called with `pack(x) { .. }`.
//!
//! Machine code has such a call in place with the function that is written in it
//! (`crates/cig-codegen/src/splice.rs`), and three things follow from that. The function isn't
//! asked for, since it's known. No value of it is made where nobody would read that: whoever goes
//! on with the bytecode in there makes it first. And the loop walks the list itself where that
//! function writes to none. What the programs look for is each of them taken for granted: a walk
//! that gives its function away, compares it, keeps it, puts another in its place or calls it by
//! a field; a function that writes to the list, or to a variable that the walk's caller reads; an
//! error out of any of the calls, caught there, in the walk, or around it.
//!
//! The functions read and write the variables around, call the program's other functions, walk
//! another list, and end early. One of those others is never in place, and may stop in the middle.
//! Now and then a function captures more variables than machine code can make one over. Some are
//! named, and now and then what is handed is no function.
//!
//! Some are in the function that a list's own method is given, and go over what that one is given:
//! `rows.map(pack(row) => fold(row, pack(a, x) => a + x))`. `map` and `filter` go in place as well, on
//! registers that no function has in its bytecode, and the others call the function's body. Now and then
//! there is one more method between the two.
//!
//! One lies in a variable, and the generator goes back from the call to find which one it is. So
//! that variable gets another function in every place where a script can write to it: on one side
//! of an `if`, in a loop, behind a `break` or a `continue`, in a `try` in front of an error and
//! behind it, in its `ashtray` and in its `finally`, and in a function that captured it.
//!
//! `DIFF_WALKERS_RANDOM=<seed>:<count>` adds `count` of them from seed `seed`, shrunk like
//! `DIFF_RANDOM`'s when one differs.

use super::gen::Rng;
use super::placed::{self, Gen, Kind, Names, HELD};
use super::Case;

/// A function that calls what it's handed.
struct Walk {
    /// Its text, with `NAME`, and with `CALL` where it calls one of the program's own.
    text: &'static str,
    /// Its name, and those that it calls.
    names: &'static [&'static str],
    /// A call of it: with `L` for a list, `M` for a map, `N` for a number and `F` and `G` for what
    /// is handed.
    call: &'static str,
    /// What each function that it's handed takes, and what it gives.
    hands: &'static [(&'static [Kind], Kind)],
    /// What the call gives.
    gives: Kind,
}

const ONE: &[Kind] = &[Kind::Number];
const TWO: &[Kind] = &[Kind::Number, Kind::Number];
const ANY: &[Kind] = &[Kind::Any];

const WALKS: [Walk; 32] = [
    Walk {
        text: "pull each(xs, f) {\nfor x in xs {\nf(x)\n}\n}",
        names: &["each"],
        call: "each(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Any,
    },
    Walk {
        text: "pull each_at(xs, f) {\nfor i in 0..xs.len() {\nf(xs[i], i)\n}\n}",
        names: &["each_at"],
        call: "each_at(L, F)",
        hands: &[(TWO, Kind::Any)],
        gives: Kind::Any,
    },
    Walk {
        text: "pull fold(xs, t, f) {\nfor x in xs {\nt = f(t, x)\n}\nsnuff t\n}",
        names: &["fold"],
        call: "fold(L, N, F)",
        hands: &[(TWO, Kind::Number)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull total(xs, f) {\nroll t = 0\nfor x in xs {\nt += f(x)\n}\nsnuff t\n}",
        names: &["total"],
        call: "total(L, F)",
        hands: &[(ONE, Kind::Number)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull made(xs, f) {\nroll all = []\nfor x in xs {\nall.push(f(x))\n}\nsnuff all\n}",
        names: &["made"],
        call: "made(L, F)",
        hands: &[(ONE, Kind::Number)],
        gives: Kind::List,
    },
    Walk {
        text: "pull grown(xs, f) {\nroll all = []\nfor x in xs {\nall = all + [f(x)]\n}\nsnuff all\n}",
        names: &["grown"],
        call: "grown(L, F)",
        hands: &[(ANY, Kind::Any)],
        gives: Kind::List,
    },
    Walk {
        text: "pull picks(xs, f) {\nroll all = []\nfor x in xs {\nif f(x) {\nall.push(x)\n}\n}\nsnuff all\n}",
        names: &["picks"],
        call: "picks(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::List,
    },
    Walk {
        text: "pull first(xs, f) {\nfor x in xs {\nif f(x) {\nsnuff x\n}\n}\nsnuff null\n}",
        names: &["first"],
        call: "first(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Any,
    },
    // This one goes on behind an error, with the function that it was handed.
    Walk {
        text: "pull safe(xs, f) {\nroll bad = 0\nfor x in xs {\ntry {\nf(x)\n} ashtray e {\nbad += 1\n}\n}\nsnuff bad\n}",
        names: &["safe"],
        call: "safe(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull ends(xs, f) {\nroll n = 0\nfor x in xs {\ntry {\nf(x)\n} finally {\nn += 1\n}\n}\nsnuff n\n}",
        names: &["ends"],
        call: "ends(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull both(xs, f, g) {\nroll t = 0\nfor x in xs {\nt += f(g(x))\n}\nsnuff t\n}",
        names: &["both"],
        call: "both(L, F, G)",
        hands: &[(ONE, Kind::Number), (ONE, Kind::Number)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull pairs(xs, f) {\nroll t = 0\nfor x in xs {\nfor y in xs {\nt += f(x, y)\n}\n}\nsnuff t\n}",
        names: &["pairs"],
        call: "pairs(L, F)",
        hands: &[(TWO, Kind::Number)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull twice(x, f) {\nsnuff f(f(x))\n}",
        names: &["twice"],
        call: "twice(N, F)",
        hands: &[(ONE, Kind::Number)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull until(xs, f) {\nroll i = 0\nwhile i < xs.len() and i < 9 {\nif f(xs[i]) == null {\nbreak\n}\ni += 1\n}\nsnuff i\n}",
        names: &["until"],
        call: "until(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Number,
    },
    // These hand it on.
    Walk {
        text: "pull each_of(o, f) {\neach(o.l, f)\n}",
        names: &["each_of", "each"],
        call: "each_of(M, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Any,
    },
    Walk {
        text: "pull again(xs, f) {\neach(xs, f)\nsnuff total(xs, f)\n}",
        names: &["again", "each", "total"],
        call: "again(L, F)",
        hands: &[(ONE, Kind::Number)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull some_of(xs, n, f) {\nif n > 2 {\nsnuff null\n}\nsnuff safe(xs, f)\n}",
        names: &["some_of", "safe"],
        call: "some_of(L, N, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Any,
    },
    // This one calls another function, which knows nothing of the one that is handed.
    Walk {
        text: "pull busy(xs, f) {\nfor x in xs {\nf(x)\nCALL\n}\n}",
        names: &["busy"],
        call: "busy(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Any,
    },
    // And these do something else with it, so somebody wants its value.
    Walk {
        text: "pull keeps(xs, f) {\nfor x in xs {\nf(x)\n}\nsnuff f\n}",
        names: &["keeps"],
        call: "keeps(L, F)(N)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Any,
    },
    Walk {
        text: "pull asks(xs, f) {\nroll n = 0\nfor x in xs {\nif f != null and type_of(f) == \"function\" {\nn += 1\nf(x)\n}\n}\nsnuff n\n}",
        names: &["asks"],
        call: "asks(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull fielded(xs, f) {\nstick o = {go: f, n: 0}\nfor x in xs {\no.go(x)\no.n += 1\n}\nsnuff o.n\n}",
        names: &["fielded"],
        call: "fielded(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull inside(xs, f) {\nroll n = 0\nstick g = pack(x) {\nn += 1\nsnuff f(x)\n}\nfor x in xs {\ng(x)\n}\nsnuff n\n}",
        names: &["inside"],
        call: "inside(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Number,
    },
    Walk {
        text: "pull others(xs, f) {\nroll n = 0\nfor x in xs {\nf(x)\nn += 1\nif n == 2 {\nf = pack(y) => y\n}\n}\nsnuff n\n}",
        names: &["others"],
        call: "others(L, F)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Number,
    },
    // The walk itself writes to its list.
    Walk {
        text: "pull writes(xs, f) {\nroll n = 0\nfor x in xs {\nxs[n] = f(x)\nn += 1\n}\nsnuff n\n}",
        names: &["writes"],
        call: "writes(L, F)",
        hands: &[(ONE, Kind::Number)],
        gives: Kind::Number,
    },
    // These are handed it first, and what stands behind it in a call may be a call itself.
    Walk {
        text: "pull by(f, xs) {\nfor x in xs {\nf(x)\n}\n}",
        names: &["by"],
        call: "by(F, L)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Any,
    },
    Walk {
        text: "pull mapped(f, xs) {\nroll all = []\nfor x in xs {\nall.push(f(x))\n}\nsnuff all\n}",
        names: &["mapped"],
        call: "mapped(F, L)",
        hands: &[(ONE, Kind::Number)],
        gives: Kind::List,
    },
    Walk {
        text: "pull through(f, x, g) {\nsnuff g(f(x))\n}",
        names: &["through"],
        call: "through(F, N, G)",
        hands: &[(ONE, Kind::Number), (ONE, Kind::Number)],
        gives: Kind::Number,
    },
    // Of two one is called, and the other one is given back: that one is made, and lies in front of
    // the call beside one that isn't.
    Walk {
        text: "pull gives_that(xs, f, g) {\nfor x in xs {\nf(x)\n}\nsnuff g\n}",
        names: &["gives_that"],
        call: "gives_that(L, F, G)",
        hands: &[(ONE, Kind::Any), (ONE, Kind::Any)],
        gives: Kind::Any,
    },
    Walk {
        text: "pull gives_this(f, xs, g) {\nfor x in xs {\ng(x)\n}\nsnuff f\n}",
        names: &["gives_this"],
        call: "gives_this(F, L, G)",
        hands: &[(ONE, Kind::Any), (ONE, Kind::Any)],
        gives: Kind::Any,
    },
    // These call it twice, and the first call may be the one that stops.
    Walk {
        text: "pull tried(x, f, y) {\nroll a = null\ntry {\na = f(x)\n} ashtray e {\na = e.message\n}\nsnuff [a, f(y)]\n}",
        names: &["tried"],
        call: "tried(N, F, N)",
        hands: &[(ONE, Kind::Any)],
        gives: Kind::Any,
    },
    Walk {
        text: "pull added(f, xs) {\nroll t = 0\nfor x in xs {\nt += f(x) + f(x)\n}\nsnuff t\n}",
        names: &["added"],
        call: "added(F, L)",
        hands: &[(ONE, Kind::Number)],
        gives: Kind::Number,
    },
    // And one takes a list of functions.
    Walk {
        text: "pull all_of(xs, f, g) {\nroll n = 0\nfor h in [f, g, f] {\nfor x in xs {\nh(x)\nn += 1\n}\n}\nsnuff n\n}",
        names: &["all_of"],
        call: "all_of(L, F, G)",
        hands: &[(ONE, Kind::Any), (ONE, Kind::Any)],
        gives: Kind::Number,
    },
];

/// A function that is never in place: it has a loop, and calls one that calls itself. It stops in the
/// middle for one number, and gives something else for another.
const STOPS: [&str; 2] = [
    "pull deep(n) {\nif n < 1 {\nsnuff 1\n}\nsnuff deep(n - 1) + 1\n}",
    "pull stops(x) {\nroll n = 0\nfor j in 0..3 {\nn += j\n}\nif x == 5 {\ncough \"five\"\n}\nif x == 2 {\nsnuff \"two\"\n}\nsnuff n + deep(x % 3)\n}",
];

/// What the statements of a loop do with the variable `k`, which has a function.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    /// There is none.
    None,
    /// It's handed over now and then.
    Reads,
    /// And it gets another one.
    Changes,
    /// It just got one, and is handed over wherever it can be.
    IsNew,
}

/// The statements of program `seed`: dropping any of the last ones leaves a program.
pub fn program(seed: u64) -> Vec<String> {
    let mut g = Gen {
        rng: Rng::new(seed ^ 0x3A1C_77E5),
        functions: Vec::new(),
        locals: 0,
    };
    let mut out = Vec::new();
    for _ in 0..1 + g.rng.below(3) {
        out.push(g.function());
    }
    // Some of the walks, with those that they call. The first ones are what most scripts have.
    let mut here: Vec<usize> = Vec::new();
    for _ in 0..2 + g.rng.below(4) {
        let one = match g.rng.chance(40) {
            true => g.rng.below(8),
            false => g.rng.below(WALKS.len() as u64),
        };
        here.push(one as usize);
    }
    for (at, walk) in WALKS.iter().enumerate() {
        let is_called = |other: &&usize| WALKS[**other].names.contains(&walk.names[0]);
        if here.iter().any(|one| is_called(&one)) {
            let at_hand: Names = vec![
                ("xs".to_string(), Kind::List),
                ("x".to_string(), Kind::Number),
            ];
            let one = g.rng.below(g.functions.len() as u64) as usize;
            let call = g.call_of(one, &at_hand, 0);
            out.push(walk.text.replace("CALL", &call));
            debug_assert!(WALKS[at].names[0] == walk.names[0]);
        }
    }
    let named = named(&mut g, &mut out);
    out.extend(STOPS.map(str::to_string));
    for k in 0..1 + g.rng.below(2) {
        let caught = g.rng.chance(40);
        let body = turns(&mut g, &here, &named, "n", caught);
        out.push(format!(
            "pull work{k}(l, m, n) {{\n{}\nroll w = null\n{body}\nsnuff [t, s, g, v, w, l, m]\n}}",
            HELD.join("\n")
        ));
        for _ in 0..1 + g.rng.below(3) {
            let (l, m, n) = (g.list(), g.map(), 1 + g.rng.below(25));
            out.push(format!(
                "try {{\nexhale work{k}({l}, {m}, {n})\n}} ashtray e {{\nexhale \"work{k}\", e.kind, e.message, e.line\n}}"
            ));
        }
    }
    if g.rng.chance(50) {
        let (l, m) = (g.list(), g.map());
        out.push(format!("roll l = {l}"));
        out.push(format!("roll m = {m}"));
        out.extend(HELD.map(str::to_string));
        out.push("roll w = null".to_string());
        let (n, caught) = (1 + g.rng.below(20), g.rng.chance(70));
        out.push(turns(&mut g, &here, &named, &n.to_string(), caught));
        out.push("exhale t, s, g, v, w, l, m".to_string());
    }
    out
}

/// A random program as a case of the suite.
pub fn random_case(seed: u64, stmts: &[String]) -> Case {
    placed::case(format!("walkers-random/{seed}"), stmts)
}

/// Functions with a name, of one argument and of two, for a walk to be handed.
fn named(g: &mut Gen, out: &mut Vec<String>) -> [&'static str; 2] {
    let names = |many: usize| -> Names {
        let both = [("x", Kind::Number), ("y", Kind::Number)];
        let its = both.into_iter().take(many);
        its.map(|(name, kind)| (name.to_string(), kind)).collect()
    };
    for (name, listed, many) in [("known1", "x", 1), ("known2", "x, y", 2)] {
        let gives = g.value(Kind::Number, &names(many), 2);
        let raises = match g.rng.chance(25) {
            true => "if x == 3 {\ncough \"three\"\n}\n",
            false => "",
        };
        out.push(format!(
            "pull {name}({listed}) {{\n{raises}snuff {gives}\n}}"
        ));
    }
    ["known1", "known2"]
}

/// A loop of `n` turns that calls the walks over what [`HELD`] declares, `l` and `m`; with
/// `caught`, what a turn raises is caught in it.
fn turns(g: &mut Gen, here: &[usize], named: &[&str; 2], n: &str, caught: bool) -> String {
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
    let mut lines = Vec::new();
    // A function in a variable, made in front of the loop or in each turn.
    let held = g.rng.below(3);
    let k = match held {
        0 => Held::None,
        _ if g.rng.chance(60) => Held::Changes,
        _ => Held::Reads,
    };
    let kept = format!(
        "{} k = {}",
        if k == Held::Changes { "roll" } else { "stick" },
        handed(g, here, named, &names, (ONE, Kind::Any), 0, Held::None)
    );
    if held == 1 {
        lines.push(
            kept.replace("(i ", "(0 ")
                .replace(" i)", " 0)")
                .replace("i %", "1 %"),
        );
    }
    lines.push(format!("for i in 0..{n} {{"));
    if held == 2 {
        lines.push(kept);
    }
    if caught {
        lines.push("try {".to_string());
    }
    for _ in 0..1 + g.rng.below(4) {
        lines.push(statement(g, here, named, &names, 1, k));
    }
    if caught {
        lines.push("} ashtray e {\nexhale i, e.message, e.line\n}".to_string());
    }
    lines.push("}".to_string());
    if held == 1 {
        // (The loop's number isn't there in front of the loop.)
        lines.insert(0, "stick i = 0".to_string());
    }
    lines.join("\n")
}

/// A statement of a loop, or of a function that is handed over, most often around a walk.
fn statement(
    g: &mut Gen,
    here: &[usize],
    named: &[&str; 2],
    names: &Names,
    depth: u32,
    k: Held,
) -> String {
    if g.rng.chance(25) {
        return change(g, names);
    }
    if depth > 0 && ["g", "l", "i"].iter().all(|name| has(names, name)) && g.rng.chance(14) {
        return by_a_method(g, here, named, names, k);
    }
    let (before, k) = match k == Held::Changes && g.rng.chance(40) {
        true => (another(g, here, named, names) + "\n", Held::IsNew),
        false => (String::new(), k),
    };
    let walk = &WALKS[here[g.rng.below(here.len() as u64) as usize]];
    let call = call(g, here, named, names, depth, k, walk);
    let own = |kind: Kind| names.iter().any(|(_, its)| *its == kind);
    let to = match (walk.gives, g.rng.below(6)) {
        (Kind::Number, 0..=3) if own(Kind::Number) && has(names, "t") => "t = ",
        (Kind::Number, 4) if has(names, "t") => "t += ",
        // Nobody reads this one. A function could give back the list that the last turn made of what
        // it gave, three times over, and thirty turns of that are more than a machine has.
        (Kind::List, 0..=4) => "w = ",
        (_, 0..=4) if has(names, "v") => "v = ",
        _ => "",
    };
    format!("{before}{to}{call}")
}

/// The methods of a list that are given a function of one item, each with what stands in front of that
/// argument, and behind the function.
const METHODS: [(&str, &str, &str); 11] = [
    ("map", "", ""),
    ("map", "", ""),
    ("map", "", ""),
    ("filter", "", ""),
    ("filter", "", ""),
    ("each", "", ""),
    ("any", "", ""),
    ("all", "", ""),
    ("find", "", ""),
    ("sort_by", "", ""),
    ("reduce", "a, ", ", 0"),
];

/// A list of lists that one of its own methods goes over, with a function in which there's a walk of the
/// script's. One in three times that's in the function of another method.
fn by_a_method(g: &mut Gen, here: &[usize], named: &[&str; 2], names: &Names, k: Held) -> String {
    const ROWS: [&str; 5] = [
        "g",
        "g",
        "[l, g[0]]",
        "[l, [i, 2], []]",
        "[[1, 2], [3], [i]]",
    ];
    let (method, in_front, behind) = METHODS[g.rng.below(METHODS.len() as u64) as usize];
    let function = over_a_row(g, here, named, names, k, (in_front, 0));
    let call = format!("{method}({function}{behind})");
    let rows = g.one_of(&ROWS);
    // (Nobody reads `w`, as in [`statement`].)
    match g.rng.chance(33) {
        true => {
            let outer = g.one_of(&["map", "map", "filter", "each"]);
            let more = g.one_of(&ROWS);
            format!("w = [{rows}, {more}].{outer}(pack(rows) => rows.{call})")
        }
        false => format!("w = {rows}.{call}"),
    }
}

/// The function that such a method is given: it has one item, a list, and walks that, most often.
fn over_a_row(
    g: &mut Gen,
    here: &[usize],
    named: &[&str; 2],
    names: &Names,
    k: Held,
    (in_front, level): (&str, u32),
) -> String {
    let row = format!("row{level}");
    let mut reach = names.clone();
    if g.rng.chance(75) {
        reach.retain(|(_, kind)| *kind != Kind::List);
    }
    reach.push((row.clone(), Kind::List));
    let walk = |g: &mut Gen| {
        let walk = &WALKS[here[g.rng.below(here.len() as u64) as usize]];
        (call(g, here, named, &reach, 0, k, walk), walk.gives)
    };
    let (first, gives) = walk(g);
    if g.rng.chance(40) {
        return format!("pack({in_front}{row}) => {first}");
    }
    let mut lines = Vec::new();
    if g.rng.chance(25) {
        lines.push(change(g, &reach));
    }
    let to = match gives {
        Kind::Number if has(names, "t") => g.one_of(&["t = ", "t += ", "stick own = "]),
        _ => "w = ",
    };
    lines.push(format!("{to}{first}"));
    if level == 0 && g.rng.chance(25) {
        let inner = over_a_row(g, here, named, &reach, k, ("", 1));
        let method = g.one_of(&["map", "filter"]);
        lines.push(format!("w = [{row}, [2]].{method}({inner})"));
    }
    if g.rng.chance(30) {
        lines.push(format!("w = {}", walk(g).0));
    }
    lines.push(match to == "stick own = " {
        true => "snuff own".to_string(),
        false => format!("snuff {}", g.value(Kind::Number, &reach, 1)),
    });
    format!("pack({in_front}{row}) {{\n{}\n}}", lines.join("\n"))
}

/// A call of `walk`. The list that it's over, or its number, comes from another one now and then.
fn call(
    g: &mut Gen,
    here: &[usize],
    named: &[&str; 2],
    names: &Names,
    depth: u32,
    k: Held,
    walk: &Walk,
) -> String {
    let mut hands = walk.hands.iter();
    let mut out = String::new();
    for slot in walk.call.chars() {
        let kind = match slot {
            'L' => Kind::List,
            'M' => Kind::Map,
            'N' => Kind::Number,
            'F' | 'G' => {
                let (takes, gives) = *hands.next().expect("a slot has what it's handed");
                let often = match k {
                    Held::None => 0,
                    Held::Reads | Held::Changes => 20,
                    Held::IsNew => 90,
                };
                let is_plain = takes.len() == 1 && g.rng.chance(often);
                out += &match is_plain {
                    true => "k".to_string(),
                    false => handed(g, here, named, names, (takes, gives), depth, k),
                };
                continue;
            }
            _ => {
                out.push(slot);
                continue;
            }
        };
        let gives_one = |one: &&usize| WALKS[**one].gives == kind;
        let others: Vec<usize> = here.iter().filter(gives_one).copied().collect();
        out += &match kind {
            Kind::List | Kind::Number if depth > 0 && !others.is_empty() && g.rng.chance(15) => {
                let other = others[g.rng.below(others.len() as u64) as usize];
                call(g, here, named, names, 0, k, &WALKS[other])
            }
            Kind::Number => g.whole(names),
            _ => g.value(kind, names, 1),
        };
    }
    out
}

/// `k` gets another function, in one of the places where a script can write to a variable. Whatever
/// that is, the function doesn't call `k`: it could be itself.
fn another(g: &mut Gen, here: &[usize], named: &[&str; 2], names: &Names) -> String {
    let mut one = || {
        let one = handed(g, here, named, names, (ONE, Kind::Any), 0, Held::None);
        format!("k = {one}")
    };
    let (first, second) = (one(), one());
    let is_so = g.truth(names, 1);
    let raises = format!("if {is_so} {{\ncough \"no\"\n}}");
    match g.rng.below(14) {
        0 | 1 => first,
        2 => format!("if {is_so} {{\n{first}\n}}"),
        3 => format!("if {is_so} {{\n{first}\n}} else {{\n{second}\n}}"),
        4 => format!("if {is_so} {{\nt += 1\n}} else {{\n{first}\n}}"),
        5 => format!("for j in 0..2 {{\n{first}\n}}"),
        6 => format!("for j in 0..3 {{\nif {is_so} {{\nbreak\n}}\n{first}\n}}"),
        7 => format!("for j in 0..3 {{\nif {is_so} {{\ncontinue\n}}\n{first}\n}}"),
        // In front of an error, behind one, and where one is caught.
        8 => format!("try {{\n{raises}\n{first}\n}} ashtray e {{\nt += 1\n}}"),
        9 => format!("try {{\n{first}\n{raises}\n{second}\n}} ashtray e {{\nt += 1\n}}"),
        10 => format!("try {{\n{raises}\n}} ashtray e {{\n{first}\n}}"),
        11 => format!("try {{\ntry {{\n{raises}\nt += 1\n}} finally {{\n{first}\n}}\n}} ashtray e {{\n}}"),
        // A `finally` with a function in it is one block for all who come into it, and goes on
        // behind them.
        12 => format!("while true {{\ntry {{\nif {is_so} {{\nbreak\n}}\nt += 1\n}} finally {{\n{first}\n}}\nbreak\n}}"),
        // And by a function that captured it.
        _ => {
            g.locals += 1;
            let gives = format!("gives{}", g.locals);
            format!("stick {gives} = pack() {{\n{first}\n}}\n{gives}()")
        }
    }
}

fn has(names: &Names, name: &str) -> bool {
    names.iter().any(|(its, _)| its == name)
}

/// What is handed to a walk: most often a function that is written there.
fn handed(
    g: &mut Gen,
    here: &[usize],
    named: &[&str; 2],
    names: &Names,
    (takes, gives): (&[Kind], Kind),
    depth: u32,
    k: Held,
) -> String {
    match g.rng.below(30) {
        0 | 1 => return named[takes.len() - 1].to_string(),
        2 => return g.one_of(&["null", "5", "known1", "len"]).to_string(),
        _ => {}
    }
    // Its arguments have names that nobody around has.
    let own = ["x", "y", "z", "w"];
    let used = own.iter().filter(|name| has(names, name)).count();
    let its = own.iter().cycle().skip(used).take(takes.len());
    let mut reach = names.clone();
    let mut params = Vec::new();
    for (name, kind) in its.zip(takes) {
        reach.retain(|(before, _)| before != name);
        reach.push((name.to_string(), *kind));
        params.push(*name);
    }
    let params = params.join(", ");
    if g.rng.chance(35) {
        return format!("pack({params}) => {}", g.value(gives, &reach, 2));
    }
    let mut lines = Vec::new();
    // Machine code makes a function by itself that captures a few variables. One with more of them is
    // the interpreter's to make.
    if g.rng.chance(20) {
        let many: Vec<&str> = ["t", "s", "v", "i", "g", "m", "l"]
            .into_iter()
            .filter(|name| has(names, name) && g.rng.chance(80))
            .collect();
        lines.push(format!(
            "if [{}].len() == 9 {{\ncough \"never\"\n}}",
            many.join(", ")
        ));
    }
    for _ in 0..1 + g.rng.below(3) {
        lines.push(match g.rng.below(14) {
            0..=2 if has(names, "t") => {
                let x = g.name(&reach, takes[0]).unwrap_or_else(|| "1".to_string());
                format!("t = t + {x}")
            }
            3 if has(names, "s") => "s = s + \"-\"".to_string(),
            4 if has(names, "v") => format!("v = {}", g.value(Kind::Any, &reach, 1)),
            5 => {
                let gives = g.value(gives, &reach, 1);
                format!("if {} {{\nsnuff {gives}\n}}", g.truth(&reach, 1))
            }
            6 => format!("if {} {{\ncough \"no ${{{}}}\"\n}}", g.truth(&reach, 1), {
                g.whole(&reach)
            }),
            // (With `k` in it that one is captured.)
            7 if depth > 0 => {
                let k = if g.rng.chance(30) { k } else { Held::None };
                statement(g, here, named, &reach, depth - 1, k)
            }
            8 => {
                g.locals += 1;
                let name = format!("v{}", g.locals);
                let line = format!("roll {name} = {}", g.value(Kind::Number, &reach, 1));
                reach.push((name, Kind::Number));
                line
            }
            // One that the program calls by its name, and that may stop: from here, and out of a list's
            // own walk.
            12 => format!("w = stops({})", g.whole(&reach)),
            13 => {
                let of = g.whole(&reach);
                let walk = g.one_of(&[
                    "map(pack(q) => stops(q))",
                    "filter(pack(q) => stops(q) != 4)",
                    "map(stops)",
                ]);
                format!("w = [{of}, 1].{walk}")
            }
            _ => change(g, &reach),
        });
    }
    if g.rng.chance(80) {
        lines.push(format!("snuff {}", g.value(gives, &reach, 1)));
    }
    format!("pack({params}) {{\n{}\n}}", lines.join("\n"))
}

/// A statement that changes something. A list that is walked in each turn gets longer by as much as
/// it has, so it's only pushed to as long as it's short.
fn change(g: &mut Gen, names: &Names) -> String {
    let line = g.change(names, 1);
    match line.split_once(".push(") {
        Some((list, _)) => format!("if {list}.len() < 12 {{\n{line}\n}}"),
        None => line,
    }
}
