// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! How many of a run's steps machine code counts, and how many ways into it are
//! closed for the rest of the run, held to a table (`tests/steps.tsv`).
//!
//! A body whose guesses fail too often is given up, and the run goes on as bytecode.
//! What it prints is right, so nothing that compares output sees it: once a change
//! that made most programs faster had a loop of NBody left at every turn, and only a
//! clock said so. But a run has the same steps whoever makes its machine code. So how
//! many of them machine code counts is a number, the same one in every run, and it
//! moves only where a change moved work to the bytecode or away from it.
//!
//! The programs are the scripts of `tests/corpus/walk`, and CigScript's: its ports of Are
//! We Fast Yet and `bench/compute`, from the checkout that `CIGSCRIPT_SRC` names, which is
//! of the version this pins. Without one the test says so and asks its own scripts alone.
//! Some of those are for this test: their functions run some thousand turns, enough for a
//! guess that fails in each of them to matter. CI runs it optimized: these are whole
//! programs.
//!
//! `CIG_STEPS=write` writes the table anew, for a change that means to move a number.
//!
//! And there are loops that do one thing each (`tests/loops.txt`), some hundred things to
//! every kind of value. They have no table: machine code counts at least one step a turn,
//! and closes no way.

#![cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const COMPILER: &str = env!("CARGO_BIN_EXE_cigcompile");
const RUNTIME: &str = env!("CARGO_BIN_EXE_cig-runtime");
const TABLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/steps.tsv");

/// The ports, by file: what each calls itself and how much it is asked to do, a size
/// that it knows the right result of.
const PORTS: [(&str, &str, &str); 12] = [
    ("bounce", "Bounce", "200"),
    ("cd", "CD", "10"),
    ("havlak", "Havlak", "1"),
    ("json", "Json", "5"),
    ("list", "List", "100"),
    ("mandelbrot", "Mandelbrot", "50"),
    ("nbody", "NBody", "6000"),
    ("permute", "Permute", "100"),
    ("queens", "Queens", "200"),
    ("sieve", "Sieve", "100"),
    ("storage", "Storage", "20"),
    ("towers", "Towers", "50"),
];

/// What a program is called, where it lies, and what it is given.
struct Program {
    name: String,
    file: PathBuf,
    args: Vec<&'static str>,
}

/// The scripts of a folder, each called by its name behind `what`.
fn scripts(folder: &Path, what: &str) -> Vec<Program> {
    let entries = std::fs::read_dir(folder).expect("a folder of scripts");
    let files = entries.map(|entry| entry.expect("an entry").path());
    let files = files.filter(|file| file.extension().is_some_and(|x| x == "cig"));
    let program = |file: PathBuf| {
        let stem = file.file_stem().expect("a name").to_string_lossy();
        Program {
            name: format!("{what}/{stem}"),
            args: Vec::new(),
            file,
        }
    };
    files.map(program).collect()
}

/// The ports, and `bench/compute`, of the checkout of CigScript at `cig`.
fn cigs(cig: &Path) -> Vec<Program> {
    let ports = cig.join("bench/field/programs/awfy/cig");
    let ports = PORTS.iter().map(|(file, name, size)| Program {
        name: format!("awfy/{file}"),
        file: ports.join(format!("{file}.cig")),
        args: vec![name, size],
    });
    let compute = scripts(&cig.join("bench/compute"), "compute");
    ports.chain(compute).collect()
}

/// The list of the loops that do one thing.
const LOOPS: &str = include_str!("loops.txt");

/// How many turns each of them takes: a way in is closed after 64 guesses that failed.
const TURNS: u64 = 2_000;

/// Five values of each kind. They are read as JSON, so nobody knows them before the
/// program runs.
const KINDS: [(&str, &str); 10] = [
    ("ints", "[1, 2, 3, 4, 5]"),
    ("floats", "[1.5, 2.5, 3.5, 4.5, 5.5]"),
    ("both", "[1, 2.5, 3, 4.5, 5]"),
    ("texts", r#"["a", "bc", "a", "d", "bc"]"#),
    (
        "words",
        r#"["one two", "three", "12", "four five six", "7"]"#,
    ),
    ("bools", "[true, false, true, true, false]"),
    ("nulls", "[1, null, 3, null, 5]"),
    (
        "lists",
        "[[1, 2, 3], [4, 5, 6], [7, 8, 9], [1, 1, 1], [2, 2, 2]]",
    ),
    (
        "maps",
        r#"[{"n": 1, "t": "a", "l": [1, 2]}, {"n": 2, "t": "b", "l": [3, 4]},
            {"n": 3, "t": "c", "l": [5, 6]}, {"n": 4, "t": "d", "l": [7, 8]},
            {"n": 5, "t": "e", "l": [9, 1]}]"#,
    ),
    (
        "fmaps",
        r#"[{"n": 1.5, "t": "a"}, {"n": 2.5, "t": "b"}, {"n": 3.5, "t": "c"},
            {"n": 4.5, "t": "d"}, {"n": 5.5, "t": "e"}]"#,
    ),
];

/// The functions that some of the loops call.
const CALLED: &str = "pull two(a, b) { snuff a }
pull plus(a, b) { snuff a + b }
pull square(x) { snuff x * x }
pull down(n) { if n < 1 { snuff 0 }; snuff n + down(n - 1) }
pull maybe(x) { if x > 3 { snuff null }; snuff x }
roll seen = null
pull count(x) { seen = x }
pull refuse(x) { cough x }
pull over(a, b) { snuff a / b }
pull tried(a, b) { try { snuff a / b } ashtray { snuff 1 } }
";

/// The loops, written into `folder`: a program for each kind of value that one is for.
fn loops(folder: &Path) -> Vec<Program> {
    let mut programs = Vec::new();
    let text: Vec<&str> = LOOPS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    for one in text
        .split(|line| line.is_empty())
        .filter(|one| !one.is_empty())
    {
        let (name, kinds) = one[0].split_once(": ").expect("a name and its kinds");
        let (mut before, mut gives, mut turn) = (String::new(), "s", String::new());
        for line in &one[1..] {
            match (
                line.strip_prefix("  before "),
                line.strip_prefix("  gives "),
            ) {
                (Some(first), _) => before += &format!("  {first}\n"),
                (_, Some(shown)) => gives = shown,
                _ => turn += &format!("{line}\n"),
            }
        }
        for kind in kinds.split(' ') {
            let (_, values) = KINDS.iter().find(|(is, _)| *is == kind).expect("a kind");
            let values = values.replace('"', "\\\"").replace('\n', " ");
            let script = format!(
                "{CALLED}pull work(d, n) {{\n  roll s = 0\n{before}  for i in 0..n {{\n{turn}  }}\n  \
                 snuff [s, {gives}]\n}}\nexhale work(json.parse(\"{values}\"), {TURNS})\n"
            );
            let name = format!("{name}, {kind}");
            let file = folder.join(format!("{}.cig", name.replace([' ', ','], "-")));
            std::fs::write(&file, script).expect("the script is written");
            programs.push(Program {
                name,
                file,
                args: Vec::new(),
            });
        }
    }
    programs
}

/// Which functions of a program get machine code.
#[derive(Clone, Copy, PartialEq)]
enum Bodies {
    /// Those that the plan chooses, as in anybody's build.
    Planned,
    /// Each of them.
    Every,
}

/// The steps that the program's machine code counted in one run, and the ways into it
/// that the run closed.
fn counted(program: &Program, bodies: Bodies) -> (u64, u64) {
    let dir = tempfile::tempdir().expect("a folder");
    let (made, stats) = (dir.path().join("program"), dir.path().join("stats"));
    let from = program.file.parent().expect("a folder");
    let run = |what: &Path, args: &[&std::ffi::OsStr]| {
        let mut c = Command::new(what);
        c.args(args)
            .current_dir(from)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.path())
            .env("CIGSCRIPT_HOME", dir.path().join("cig"))
            .env("CIG_SEAL_KEY", "file")
            .env("CIG_WARM", "off")
            .env("CIG_MAX_STEPS", "0")
            .env("CIG_INTERNAL_NATIVE_STATS", &stats)
            .stdin(Stdio::null());
        if bodies == Bodies::Every {
            c.env("CIGCOMPILE_BODIES", "every");
        }
        let out = c.output().expect("it runs");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "{}: {said}{}",
            program.name,
            String::from_utf8_lossy(&out.stdout)
        );
    };
    let args = [
        "build".as_ref(),
        program.file.as_os_str(),
        "-o".as_ref(),
        made.as_os_str(),
        "--runtime".as_ref(),
        RUNTIME.as_ref(),
    ];
    run(Path::new(COMPILER), &args);
    let args: Vec<&std::ffi::OsStr> = program.args.iter().map(AsRef::as_ref).collect();
    run(&made, &args);
    // A program without machine code says nothing of it.
    let said = std::fs::read_to_string(&stats).unwrap_or_default();
    let sum = |name: &str| {
        let words = said.split_whitespace();
        let of = words.filter_map(|word| word.strip_prefix(name)?.strip_prefix('='));
        of.map(|n| n.parse::<u64>().expect("a number")).sum()
    };
    (sum("steps"), sum("closed"))
}

/// Each of them, four at a time.
fn all_counted(programs: &[Program], bodies: Bodies) -> Vec<(u64, u64)> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let take = || {
        let mut some = Vec::new();
        loop {
            let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            match programs.get(n) {
                Some(program) => some.push((n, counted(program, bodies))),
                None => return some,
            }
        }
    };
    let mut all: Vec<(usize, (u64, u64))> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4).map(|_| scope.spawn(take)).collect();
        let each = threads.into_iter().map(|t| t.join().expect("a thread"));
        each.flatten().collect()
    });
    all.sort_unstable();
    all.into_iter().map(|(_, counted)| counted).collect()
}

#[test]
fn machine_code_counts_the_steps_it_did() {
    let own = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/corpus/walk");
    let mut programs = scripts(Path::new(own), "walk");
    let cig = std::env::var_os("CIGSCRIPT_SRC").map(PathBuf::from);
    match &cig {
        Some(cig) => programs.extend(cigs(cig)),
        None => eprintln!(
            "note: the scripts of tests/corpus/walk alone; \
             CIGSCRIPT_SRC does not name a checkout of CigScript"
        ),
    }
    programs.sort_by(|a, b| a.name.cmp(&b.name));
    let least = if cig.is_some() { 60 } else { 30 };
    assert!(programs.len() >= least, "{} programs", programs.len());
    let now = all_counted(&programs, Bodies::Planned);

    let mut table = String::from("program\tsteps\tclosed\n");
    for (program, (steps, closed)) in programs.iter().zip(&now) {
        let _ = writeln!(table, "{}\t{steps}\t{closed}", program.name);
    }
    if std::env::var_os("CIG_STEPS").is_some_and(|is| is == "write") {
        assert!(cig.is_some(), "the table has CigScript's programs too");
        std::fs::write(TABLE, table).expect("the table is written");
        return;
    }
    let was = std::fs::read_to_string(TABLE).expect("the table");
    let of = |name: &str| {
        let row = was.lines().map(|line| line.split('\t').collect::<Vec<_>>());
        let row = row.into_iter().find(|row| row[0] == name)?;
        Some((row[1].parse::<u64>().ok()?, row[2].parse::<u64>().ok()?))
    };
    let mut moved = Vec::new();
    for (program, (steps, closed)) in programs.iter().zip(&now) {
        let name = &program.name;
        match of(name) {
            None => moved.push(format!("{name} isn't in the table")),
            // A trial or a clock moves none of them: a hundredth is for a change that
            // moves an instruction from one block to the next, and a hundred steps for
            // the scripts that count few.
            Some((s, c)) if steps.abs_diff(s) > (s / 100).max(100) || *closed != c => {
                let is = format!("{steps} steps in machine code and {closed} ways closed");
                moved.push(format!("{name}: {is}, not {s} and {c}"));
            }
            Some(_) => {}
        }
    }
    let rows = was.lines().skip(1);
    let rows = rows.filter(|row| cig.is_some() || row.starts_with("walk/"));
    let rows = rows.count();
    if rows != programs.len() {
        moved.push(format!("{rows} rows, and {} programs", programs.len()));
    }
    assert!(
        moved.is_empty(),
        "fewer steps are work that went back to the bytecode. Is it meant, or are there more? \
         Then `CIG_STEPS=write` puts the new numbers in:\n{}",
        moved.join("\n")
    );
}

/// Loops that the plan leaves to the bytecode, and machine code would take as long: the
/// runtime does nearly all that they do, or each turn opens a `try` with a `finally`, or
/// ends in an error.
const LEFT: [&str; 15] = [
    "concat, texts",
    "filter, ints",
    "first and last, ints",
    "in a text, ints",
    "in a text, texts",
    "join, texts",
    "map of items, ints",
    "method sum, both",
    "method sum, floats",
    "method sum, ints",
    "reduce, ints",
    "sorted, ints",
    "try and finally, ints",
    "try that calls what only raises, ints",
    "upper, words",
];

/// Whatever a loop does and whichever kind of value it does it to: it stays in machine
/// code. A comparison of two lists closed the way in after 64 turns once, since it counted
/// as a guess that failed, and so did one of two texts.
#[test]
fn a_loop_that_does_one_thing_stays_in_machine_code() {
    let folder = tempfile::tempdir().expect("a folder");
    let programs = loops(folder.path());
    assert!(programs.len() >= 270, "{} programs", programs.len());
    let mut left = Vec::new();
    for (program, (steps, closed)) in programs.iter().zip(all_counted(&programs, Bodies::Every)) {
        if steps < TURNS || closed > 0 {
            let name = &program.name;
            left.push(format!(
                "{name}: {steps} steps in machine code, {closed} ways closed"
            ));
        }
    }
    let all = programs.len();
    let some = left.join("\n");
    assert!(
        left.is_empty(),
        "{} of {all} loops go on as bytecode:\n{some}",
        left.len()
    );
    // And in a build as anybody's, but for the ones it's as well to leave.
    let planned = programs.iter().zip(all_counted(&programs, Bodies::Planned));
    let planned = planned.filter(|(_, (steps, _))| *steps == 0);
    let mut planned: Vec<&str> = planned.map(|(program, _)| program.name.as_str()).collect();
    planned.sort_unstable();
    assert_eq!(
        planned, LEFT,
        "what the plan makes no machine code for: is it as well?"
    );
}

/// Each turn of this loop calls a function that divides by zero, and catches the error.
/// Nothing in the code says so, and no guess of the loop's fails. The runtime counts such
/// an error as one that did (cig-script's decision 0008), so the way in is closed after a
/// while, and the rest of the turns is bytecode. The function goes on as machine code.
#[test]
fn a_loop_that_calls_what_raises_each_time_goes_on_as_bytecode() {
    let folder = tempfile::tempdir().expect("a folder");
    let programs = loops(folder.path());
    let mut programs = programs.iter();
    let program = programs.find(|p| p.name == "try that calls what raises, ints");
    let (steps, closed) = counted(program.expect("the loop"), Bodies::Planned);
    assert!(steps > 0 && closed > 0, "{steps} steps, {closed} closed");
    // The loop has four steps a turn, and the function one.
    assert!(steps < 2 * TURNS, "{steps} steps in {TURNS} turns");
}

/// An error that a loop catches itself ends its machine code, which is entered again at the
/// catch. That costs more than any form saves in such a turn. So it counts as a guess that
/// failed, whether an instruction of the loop's raised it, the runtime or a `cough`, and the
/// ways in are closed after 64 of them. A loop that raises once in a thousand turns keeps its machine
/// code.
#[test]
fn a_loop_that_raises_in_each_turn_goes_on_as_bytecode() {
    let folder = tempfile::tempdir().expect("a folder");
    let counted = |name: &str, tries: &str, turns: u64| {
        let turn = format!("    try {{\n      {tries}\n    }} ashtray {{\n      s += 1\n    }}\n");
        let script = format!(
            "pull work(d, n) {{\n  roll s = 0\n  for i in 0..n {{\n{turn}  }}\n  snuff s\n}}\n\
             exhale work(json.parse(\"[1, 2, 3]\"), {turns})\n"
        );
        let file = folder.path().join(format!("{name}.cig"));
        std::fs::write(&file, script).expect("the script is written");
        let program = Program {
            name: name.to_string(),
            file,
            args: Vec::new(),
        };
        counted(&program, Bodies::Planned)
    };
    let raises = [
        ("index", "s += d[i + 3]"),
        ("division", "s += i / (i - i)"),
        // With enough in front of it for the plan to want machine code.
        ("runtime", "s += i * 3 + i % 7\n      s += int(\"no\")"),
        (
            "cough",
            "if i >= 0 {\n        cough i\n      }\n      s += 1",
        ),
    ];
    for (name, tries) in raises {
        let (steps, closed) = counted(name, tries, TURNS);
        assert!(
            steps > 0 && closed > 0,
            "{name}: {steps} steps, {closed} closed"
        );
        assert!(steps < TURNS, "{name}: {steps} steps in {TURNS} turns");
    }
    // Two hundred errors, and some four thousand steps between two of them.
    let seldom = "if i % 1000 == 7 {\n        s += d[3]\n      }\n      s += d[i % 3]";
    let (steps, closed) = counted("seldom", seldom, 200_000);
    assert_eq!(closed, 0, "{steps} steps");
    assert!(steps > 3 * 200_000, "{steps} steps");
}
