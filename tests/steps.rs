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

/// The steps that the program's machine code counted in one run, and the ways into it
/// that the run closed.
fn counted(program: &Program) -> (u64, u64) {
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
fn all_counted(programs: &[Program]) -> Vec<(u64, u64)> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let take = || {
        let mut some = Vec::new();
        loop {
            let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            match programs.get(n) {
                Some(program) => some.push((n, counted(program))),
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
    let now = all_counted(&programs);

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
