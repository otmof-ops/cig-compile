// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! How many of a run's steps machine code counts, how many ways into it are closed for the
//! rest of the run, and how many bytes it has, held to a table (`tests/steps.tsv`).
//!
//! A body whose guesses fail too often is given up, and the run goes on as bytecode.
//! What it prints is right, so nothing that compares output sees it: once a change
//! that made most programs faster had a loop of NBody left at every turn, and only a
//! clock said so. But a run has the same steps whoever makes its machine code. So how
//! many of them machine code counts is a number, the same one in every run, and it
//! moves only where a change moved work to the bytecode or away from it.
//!
//! Its size is as quiet. A limit on what goes in place of a call was once raised a little, and
//! Havlak had twice the machine code, which took twice as long to compile and ran no faster. So
//! a program may have a tenth more or less than the table says, and all of them together a
//! twentieth. The table has each program's largest functions, too, so that whoever goes over
//! that reads which one grew most. The bytes are those for x86-64. On other machines nobody
//! asks for them.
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
//!
//! **A script's own runs have a table, too** (`tests/runs.tsv`), and so are the loops held to
//! theirs. A compiled program is made once. A script gets its machine code from what its runs
//! have recorded, and the next build from what that one lost. A body that leaves for something
//! which nobody guessed leaves there in the next build as well, and after the second one that
//! lost the function has no machine code any more. A loop over records that were read from JSON
//! was such a one, in every script's second run, while the compiled programs were as fast as
//! ever. So each program runs four times here, and what the fourth run does in machine code is a
//! number.
//!
//! A call that machine code leaves to the VM is as quiet: the function that is called has
//! its machine code all the same, so not a step is missing. The run says how many calls it
//! was, and one program is held to a number here, compiled and by a warmed `cig run`.
//!
//! And as quiet is a function that the compiler makes a plainer way than the others, since the
//! usual one had no room for it or was refused. It does the same steps in machine code, and more slowly.
//! None of the suite's is made so but for those that are named here ([`LONG`]).

#![cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use cig_native::Section;
use cigscript::cig_bytecode::module::Function;
use cigscript::cig_bytecode::parse_module;

const COMPILER: &str = env!("CARGO_BIN_EXE_cigcompile");
const RUNTIME: &str = env!("CARGO_BIN_EXE_cig-runtime");
const CHERRY: &str = env!("CARGO_BIN_EXE_cig-cherry");
const TABLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/steps.tsv");

/// The table's bytes are of machine code for x86-64.
fn asks_for_bytes() -> bool {
    cfg!(target_arch = "x86_64")
}

/// The first lines of the table: how it's written anew, and what its columns are.
const HEAD: &str = "\
# To write this anew, on x86-64 and with a checkout of CigScript at the version that is pinned:
# CIG_STEPS=write CIGSCRIPT_SRC=... cargo test --release --test steps machine_code_counts
# More bytes are work for whoever compiles and starts a program. So before you write them down
# look at the function that grew, which the test names, and at what it buys.
program\tsteps\tclosed\tbytes\tlargest functions
";

/// So many of a program's functions the table has, the largest.
const LARGEST: usize = 8;

/// What stands there where no function has machine code.
const NONE: &str = "-";

/// The table of what a script's own runs come to, and its first lines.
const RUNS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/runs.tsv");
const RUNS_HEAD: &str = "\
# To write this anew, with a checkout of CigScript at the version that is pinned:
# CIG_STEPS=write CIGSCRIPT_SRC=... cargo test --release --test steps a_scripts_own_runs
# `run` is how many steps the script's fourth run does in machine code, and `compiled` how many its
# compiled program does (tests/steps.tsv). What is missing stays on the bytecode in each run.
program\tcompiled\trun\tclosed
";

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

/// How many of them a run takes to keep a profile, whatever the loop does. In a shorter one a guess
/// that fails leaves no mark, and no build learns anything from it.
const TURNS_OF_A_RUN: u64 = 60_000;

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
pull each(xs, f) { for x in xs { f(x) } }
pull fold(xs, t, f) { for x in xs { t = f(t, x) }; snuff t }
pull each_of(o, f) { each(o.all, f) }
pull until(xs, f) { for x in xs { if f(x) { snuff x } }; snuff null }
pull kept(xs, f) { roll all = []; for x in xs { all.push(f(x)) }; snuff all }
pull added(xs) { roll t = 0; each(xs, pack(x) { t += x }); snuff t }
";

/// The loops, with so many turns each, written into `folder`: a program for each kind of value that
/// one is for.
fn loops(folder: &Path, turns: u64) -> Vec<Program> {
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
                 snuff [s, {gives}]\n}}\nexhale work(json.parse(\"{values}\"), {turns})\n"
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

/// Runs `what` with `args` where the program lies, with `home` for a home. What it says of its
/// machine code goes into the file `stats` there.
fn run(what: &Path, args: &[&OsStr], program: &Program, home: &Path, bodies: Bodies) {
    run_with(what, args, program, home, bodies, &[]);
}

/// [`run`], with these in its environment, too: what it printed.
fn run_with(
    what: &Path,
    args: &[&OsStr],
    program: &Program,
    home: &Path,
    bodies: Bodies,
    more: &[(&str, &str)],
) -> String {
    let mut c = Command::new(what);
    c.args(args)
        .current_dir(program.file.parent().expect("a folder"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("CIGSCRIPT_HOME", home.join("cig"))
        .env("CIG_SEAL_KEY", "file")
        .env("CIG_WARM", "off")
        .env("CIG_MAX_STEPS", "0")
        .env("CIG_INTERNAL_NATIVE_STATS", home.join("stats"))
        // A function that the compiler gives up is made a plainer way, right and slower. Here it's
        // an error.
        .env("CIGCOMPILE_REFUSED", "error")
        .envs(more.iter().copied())
        .stdin(Stdio::null());
    if bodies == Bodies::Every {
        c.env("CIGCOMPILE_BODIES", "every");
    }
    let out = output_of(&mut c);
    let said = String::from_utf8_lossy(&out.stderr);
    let printed = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{}: {said}{printed}", program.name);
    assert!(!said.contains("is refused: "), "{}: {said}", program.name);
    printed
}

/// What `c` says once it has run. A file that was written a moment ago can't be started while
/// anybody has it open to write, and a child that another thread of this test forked meanwhile
/// has it, up to where that child starts its own program. So such a start is tried again.
fn output_of(c: &mut Command) -> Output {
    let begun = Instant::now();
    loop {
        match c.output() {
            Err(e) if e.kind() == ErrorKind::ExecutableFileBusy && begun.elapsed() < PATIENCE => {
                std::thread::sleep(Duration::from_millis(5));
            }
            out => return out.expect("it runs"),
        }
    }
}

/// So long at the most: a fork is over in milliseconds, on a busy machine too.
const PATIENCE: Duration = Duration::from_secs(5);

/// The sum of what a run said in `home` under this name. A program without machine code says
/// nothing of it.
fn sum(home: &Path, name: &str) -> u64 {
    let said = std::fs::read_to_string(home.join("stats")).unwrap_or_default();
    let words = said.split_whitespace();
    let of = words.filter_map(|word| word.strip_prefix(name)?.strip_prefix('='));
    of.map(|n| n.parse::<u64>().expect("a number")).sum()
}

/// The program is compiled, and has run in `home`.
fn runs_compiled(program: &Program, home: &Path, bodies: Bodies) {
    let made = home.join("program");
    let args = [
        "build".as_ref(),
        program.file.as_os_str(),
        "-o".as_ref(),
        made.as_os_str(),
        "--runtime".as_ref(),
        RUNTIME.as_ref(),
    ];
    run(Path::new(COMPILER), &args, program, home, bodies);
    let args: Vec<&OsStr> = program.args.iter().map(AsRef::as_ref).collect();
    run(&made, &args, program, home, bodies);
}

/// A `cig` in `home`, which finds its compiler beside itself.
fn cig_in(home: &Path) -> PathBuf {
    let cig = home.join("cig-of-its-own");
    std::fs::create_dir(&cig).expect("a folder");
    std::fs::copy(CHERRY, cig.join("cig-cherry")).expect("its compiler");
    let cig = cig.join("cig");
    std::fs::copy(RUNTIME, &cig).expect("a cig");
    cig
}

/// `cig run` has run the program in `home`, with what `cig cherry warm` compiled from the
/// profile of two runs.
fn runs_warmed(program: &Program, home: &Path) {
    let cig = cig_in(home);
    let runs = ["run".as_ref(), program.file.as_os_str()];
    let warms = ["cherry".as_ref(), "warm".as_ref(), program.file.as_os_str()];
    for args in [&runs[..], &runs, &warms, &runs] {
        run(&cig, args, program, home, Bodies::Planned);
    }
}

/// What a program's machine code did in one run, and how much of it there is.
struct Made {
    steps: u64,
    /// The ways into it that the run closed.
    closed: u64,
    bytes: u64,
    /// The bytes of each function that has some, the largest first.
    functions: Vec<(String, u64)>,
}

/// The names of a module's functions in the order of their numbers: one, and then those that
/// are written in it.
fn names(of: &Function, all: &mut Vec<String>) {
    // A `pack` has no name. Those are told apart by their numbers, and so are two of a name.
    let name = of.name.as_str();
    all.push(match all.len() {
        0 => "the-top-level".to_string(),
        n if name.is_empty() => format!("pack/{n}"),
        n if all.iter().any(|other| other == name) => format!("{name}/{n}"),
        _ => name.to_string(),
    });
    of.children.iter().for_each(|child| names(child, all));
}

/// The bytes of machine code that the program has which was compiled in `home`, and those of
/// each function, the largest first.
fn bytes_of(home: &Path) -> (u64, Vec<(String, u64)>) {
    let mut file = std::fs::File::open(home.join("program")).expect("the program");
    let program = cigscript::program::read(&mut file).expect("it reads");
    let sections = program.and_then(|program| {
        let native = program.body(&mut file, "native").ok()?;
        Some((program.bytecode(&mut file).ok()?, native))
    });
    let Some((module, native)) = sections else {
        return (0, Vec::new());
    };
    let section = Section::parse(&native).expect("a section");
    let mut called = Vec::new();
    names(&parse_module(&module).expect("a module").main, &mut called);
    // The section has no lengths: what begins somewhere ends where the next one does.
    let bodies = section.bodies.iter().map(|body| (body.offset, body.func));
    let entries = section
        .entries
        .iter()
        .map(|entry| (entry.offset, entry.func));
    let mut begins: Vec<(u32, u32)> = bodies.chain(entries).collect();
    begins.sort_unstable();
    let ends = begins.iter().skip(1).map(|(at, _)| *at);
    let ends = ends.chain([section.code.len() as u32]);
    let mut each: BTreeMap<u32, u64> = BTreeMap::new();
    for ((at, func), end) in begins.iter().zip(ends) {
        *each.entry(*func).or_default() += u64::from(end - at);
    }
    let named = each.into_iter().map(|(func, bytes)| {
        let name = called.get(func as usize).expect("a function of the module");
        (name.clone(), bytes)
    });
    let mut functions: Vec<(String, u64)> = named.collect();
    functions.sort_by_key(|(_, bytes)| Reverse(*bytes));
    (section.code.len() as u64, functions)
}

/// The steps that the program's machine code counted in one run, and the ways into it
/// that the run closed.
fn counted(program: &Program, bodies: Bodies) -> (u64, u64) {
    let made = made(program, bodies);
    (made.steps, made.closed)
}

fn made(program: &Program, bodies: Bodies) -> Made {
    let home = tempfile::tempdir().expect("a folder");
    runs_compiled(program, home.path(), bodies);
    let (bytes, functions) = bytes_of(home.path());
    Made {
        steps: sum(home.path(), "steps"),
        closed: sum(home.path(), "closed"),
        bytes,
        functions,
    }
}

fn all_made(programs: &[Program], bodies: Bodies) -> Vec<Made> {
    of_each(programs, |program| made(program, bodies))
}

/// What a program's fourth run in a home of its own does.
struct Fourth {
    /// The steps that its machine code counts.
    steps: u64,
    /// The ways into it that are closed.
    closed: u64,
    /// The runs before it have kept a profile.
    kept: bool,
}

/// The program's fourth run with this `cig`. Behind each run before that the compiler is asked,
/// with what they have recorded, and with what machine code has lost.
fn fourth_run(program: &Program, cig: &Path) -> Fourth {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a folder");
    let home = home.path();
    let script = program.file.as_os_str();
    let mut runs: Vec<&OsStr> = vec!["run".as_ref(), script, "--".as_ref()];
    runs.extend(program.args.iter().map(AsRef::<OsStr>::as_ref));
    let warms = ["cherry".as_ref(), "warm".as_ref(), script];
    for _ in 1..4 {
        run(cig, &runs, program, home, Bodies::Planned);
        run(cig, &warms, program, home, Bodies::Planned);
    }
    std::fs::write(home.join("stats"), "").expect("written over");
    run(cig, &runs, program, home, Bodies::Planned);
    let profiles = std::fs::read_dir(home.join("cig/tin/profiles"));
    Fourth {
        steps: sum(home, "steps"),
        closed: sum(home, "closed"),
        kept: profiles.is_ok_and(|mut all| all.next().is_some()),
    }
}

/// The fourth run of each program, all with one `cig`. A copy of it and of its compiler for each
/// was 66 MB, and some hundred of those had a hosted machine's disk stand still for longer than
/// `cig` waits for its compiler to say who it is. The compiler may be `misled` by a number, in
/// every build alike.
fn fourth_runs(programs: &[Program], misled: Option<u64>) -> Vec<Fourth> {
    let own = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a folder");
    let cig = cig_in(own.path());
    if let Some(seed) = misled {
        mislead(&cig.with_file_name("cig-cherry"), seed);
    }
    of_each(programs, |program| fourth_run(program, &cig))
}

/// A compiler that is misled about what it reads in a program's text (`cig_codegen::misled`), in the
/// place of the one that lies there. `cig` starts it with nothing in its environment.
fn mislead(compiler: &Path, seed: u64) {
    use std::os::unix::fs::PermissionsExt;
    let itself = compiler.with_file_name("cig-cherry-itself");
    std::fs::rename(compiler, &itself).expect("it goes aside");
    let itself = itself.display();
    let starts = format!("#!/bin/sh\nCIGCOMPILE_MISLED={seed} exec '{itself}' \"$@\"\n");
    std::fs::write(compiler, starts).expect("the script is written");
    let may = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(compiler, may).expect("it may be started");
}

/// What `of` says of each program, four at a time.
fn of_each<T: Send>(programs: &[Program], of: impl Fn(&Program) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let take = || {
        let mut some = Vec::new();
        loop {
            let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            match programs.get(n) {
                Some(program) => some.push((n, of(program))),
                None => return some,
            }
        }
    };
    let mut all: Vec<(usize, T)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4).map(|_| scope.spawn(take)).collect();
        let each = threads.into_iter().map(|t| t.join().expect("a thread"));
        each.flatten().collect()
    });
    all.sort_unstable_by_key(|(n, _)| *n);
    all.into_iter().map(|(_, made)| made).collect()
}

/// The programs that both tables have: the scripts of `tests/corpus/walk`, and those of `cig`
/// where the environment names a checkout.
fn all_programs(cig: Option<&Path>) -> Vec<Program> {
    let own = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/corpus/walk");
    let mut programs = scripts(Path::new(own), "walk");
    match cig {
        Some(cig) => programs.extend(cigs(cig)),
        None => eprintln!(
            "note: the scripts of tests/corpus/walk alone; \
             CIGSCRIPT_SRC does not name a checkout of CigScript"
        ),
    }
    programs.sort_by(|a, b| a.name.cmp(&b.name));
    let least = if cig.is_some() { 60 } else { 30 };
    assert!(programs.len() >= least, "{} programs", programs.len());
    programs
}

/// The functions that are longer than a body of the usual sort may be, where each function of their
/// program gets one: `fn0` is the top level. The plan gives them none, so in no build that ships.
const LONG: [&str; 3] = [
    "cig-orchestrator/orchestrate fn0 Every",
    "cig-orchestrator/run fn0 Every",
    "walk/a-value-that-moves fn0 Every",
];

/// A function that the compiler gives up is made a plainer way: right, and slower wherever it goes.
/// No output shows it, and no count of steps. The function's line in a report says so. In builds as they
/// ship, and with a body for every function, for both machines that machine code is made for, none of the
/// suite's programs has such a function but those of [`LONG`], and those do.
#[test]
fn a_function_is_made_a_plainer_way_only_if_it_is_named() {
    use cig_codegen::{
        script_section_from, BackEnd, For, Mode, Rule, ALONE_WAY, OLDER_WAY, SECOND_WAY,
    };
    let cig = std::env::var_os("CIGSCRIPT_SRC").map(PathBuf::from);
    let own = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a folder");
    let corpus = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/corpus"));
    let mut programs = all_programs(cig.as_deref());
    programs.extend(scripts(corpus, "corpus"));
    for entry in std::fs::read_dir(corpus).expect("the scripts") {
        let folder = entry.expect("an entry").path();
        let name = folder.file_name().expect("a name").to_string_lossy();
        if folder.is_dir() && name != "walk" {
            programs.extend(scripts(&folder, &name));
        }
    }
    programs.extend(loops(own.path(), TURNS));
    let made = of_each(&programs, |program| {
        let source = std::fs::read_to_string(&program.file).expect("a script");
        let parsed = cigscript::syntax::parse(&source).ok()?;
        if !cigscript::check::check(&parsed, &[]).errors.is_empty() {
            return None;
        }
        let level = cigscript::lower::DEFAULT_LEVEL;
        let lowered = cigscript::lower::lowered_with_cir(&parsed, "", level).ok()?;
        let (mut plain, mut bodies) = (BTreeMap::new(), 0);
        for arch in [cig_native::Arch::X86_64, cig_native::Arch::Aarch64] {
            let to = For {
                arch,
                by: BackEnd::Flint,
            };
            for rule in [Rule::Loops, Rule::Every] {
                let made = script_section_from(&lowered, to, rule, Mode::SHIPS, None);
                let made = made.unwrap_or_else(|e| panic!("{}: {e}", program.name));
                for one in made.bodies.iter().filter(|one| one.compiled) {
                    bodies += 1;
                    let is_plain = |said: &&String| {
                        let plainer = [OLDER_WAY, SECOND_WAY, ALONE_WAY];
                        plainer.iter().any(|way| said.starts_with(way))
                    };
                    if let Some(said) = one.narrowed.iter().find(is_plain) {
                        let which = format!("{} fn{} {rule:?}", program.name, one.func);
                        plain.insert(which, format!("{arch:?}: {said}"));
                    }
                }
            }
        }
        Some((plain, bodies))
    });
    let mut plain = BTreeMap::new();
    let mut bodies = 0;
    for (its, n) in made.into_iter().flatten() {
        plain.extend(its);
        bodies += n;
    }
    let named = BTreeSet::from(LONG.map(str::to_string));
    let found: BTreeSet<String> = plain.keys().cloned().collect();
    assert_eq!(found, named, "{plain:#?}");
    println!("{bodies} bodies");
    assert!(bodies > 5_000, "{bodies}");
}

/// A program's row of the table.
struct Row<'t> {
    steps: u64,
    closed: u64,
    bytes: u64,
    /// Its largest functions, at most [`LARGEST`].
    functions: Vec<(&'t str, u64)>,
}

impl<'t> Row<'t> {
    /// The row that `line` is, with the program's name.
    fn of(line: &'t str) -> Option<(&'t str, Row<'t>)> {
        let mut columns = line.split('\t');
        let name = columns.next()?;
        let mut number = || columns.next()?.parse::<u64>().ok();
        let (steps, closed, bytes) = (number()?, number()?, number()?);
        let functions = columns.next()?.split_whitespace();
        let functions = functions
            .filter(|function| *function != NONE)
            .map(|function| {
                let (name, bytes) = function.rsplit_once(':')?;
                Some((name, bytes.parse().ok()?))
            });
        let functions = functions.collect::<Option<_>>()?;
        let row = Row {
            steps,
            closed,
            bytes,
            functions,
        };
        Some((name, row))
    }

    /// The function of `now` that grew most since this was written, by how many bytes, and what
    /// there is to say of it. One that the row doesn't have was no larger than the least one it
    /// has.
    fn grew_most(&self, now: &Made) -> Option<(u64, String)> {
        let had = |name: &str| self.functions.iter().find(|(is, _)| *is == name);
        let least = match self.functions.len() < LARGEST {
            true => 0,
            false => self.functions.iter().map(|(_, bytes)| *bytes).min()?,
        };
        let grew = now.functions.iter().map(|(name, bytes)| {
            let (before, most) = match had(name) {
                Some((_, bytes)) => (*bytes, ""),
                None => (least, "at most "),
            };
            let said = format!("{name} has {bytes} bytes and had {most}{before}");
            (bytes.saturating_sub(before), said)
        });
        grew.max_by_key(|(more, _)| *more)
            .filter(|(more, _)| *more > 0)
    }
}

#[test]
fn machine_code_counts_the_steps_it_did() {
    let cig = std::env::var_os("CIGSCRIPT_SRC").map(PathBuf::from);
    let programs = all_programs(cig.as_deref());
    let now = all_made(&programs, Bodies::Planned);

    let mut table = String::from(HEAD);
    for (program, made) in programs.iter().zip(&now) {
        let (steps, closed, bytes) = (made.steps, made.closed, made.bytes);
        let largest = made.functions.iter().take(LARGEST);
        let largest: Vec<String> = largest.map(|(name, n)| format!("{name}:{n}")).collect();
        let (name, mut largest) = (&program.name, largest.join(" "));
        if largest.is_empty() {
            largest.push_str(NONE);
        }
        let _ = writeln!(table, "{name}\t{steps}\t{closed}\t{bytes}\t{largest}");
    }
    if std::env::var_os("CIG_STEPS").is_some_and(|is| is == "write") {
        assert!(cig.is_some(), "the table has CigScript's programs too");
        assert!(asks_for_bytes(), "the table has the bytes for x86-64");
        std::fs::write(TABLE, table).expect("the table is written");
        return;
    }
    let was = std::fs::read_to_string(TABLE).expect("the table");
    let rows: BTreeMap<&str, Row> = was.lines().filter_map(Row::of).collect();
    let mut moved = Vec::new();
    let (mut all, mut all_before) = (0, 0);
    let mut grew_most = None;
    for (program, made) in programs.iter().zip(&now) {
        let name = &program.name;
        let Some(row) = rows.get(name.as_str()) else {
            moved.push(format!("{name} isn't in the table"));
            continue;
        };
        // A trial or a clock moves none of them: a hundredth is for a change that
        // moves an instruction from one block to the next, and a hundred steps for
        // the scripts that count few.
        let (steps, closed) = (made.steps, made.closed);
        if steps.abs_diff(row.steps) > (row.steps / 100).max(100) || closed != row.closed {
            let is = format!("{steps} steps in machine code and {closed} ways closed");
            moved.push(format!(
                "{name}: {is}, not {} and {}",
                row.steps, row.closed
            ));
        }
        let grew = row.grew_most(made).filter(|_| made.bytes > row.bytes);
        // A small one has a kilobyte to move in.
        if asks_for_bytes() && made.bytes.abs_diff(row.bytes) > (row.bytes / 10).max(1024) {
            let is = format!("{} bytes of machine code, not {}", made.bytes, row.bytes);
            let who = grew.as_ref().map(|(_, said)| format!(" ({said})"));
            moved.push(format!("{name}: {is}{}", who.unwrap_or_default()));
        }
        let grew = grew.map(|(more, said)| (more, format!("in {name}: {said}")));
        grew_most = grew.max(grew_most);
        (all, all_before) = (all + made.bytes, all_before + row.bytes);
    }
    if asks_for_bytes() && all.abs_diff(all_before) > all_before / 20 {
        let who = grew_most.map_or(String::new(), |(_, said)| format!(", most of all {said}"));
        moved.push(format!(
            "all together: {all} bytes of machine code, not {all_before}{who}"
        ));
    }
    let rows = rows.keys();
    let rows = rows.filter(|name| cig.is_some() || name.starts_with("walk/"));
    let rows = rows.count();
    if rows != programs.len() {
        moved.push(format!("{rows} rows, and {} programs", programs.len()));
    }
    assert!(
        moved.is_empty(),
        "fewer steps are work that went back to the bytecode, and more bytes are work for whoever \
         compiles and starts a program. What do they buy? If it's meant, or if it's better now, \
         `CIG_STEPS=write` puts the new numbers in:\n{}",
        moved.join("\n")
    );
}

/// What a script's runs come to by themselves: from what they have recorded comes machine code,
/// and from what that lost the next. The fourth run is as good as any later one. It may do more
/// in machine code than the table says, and not less, but for what a clock or a sample moves.
#[test]
fn a_scripts_own_runs_come_to_machine_code() {
    let cig = std::env::var_os("CIGSCRIPT_SRC").map(PathBuf::from);
    let programs = all_programs(cig.as_deref());
    let now = fourth_runs(&programs, None);
    if std::env::var_os("CIG_STEPS").is_some_and(|is| is == "write") {
        assert!(cig.is_some(), "the table has CigScript's programs too");
        let compiled = std::fs::read_to_string(TABLE).expect("the table of steps");
        let compiled: BTreeMap<&str, Row> = compiled.lines().filter_map(Row::of).collect();
        let mut table = String::from(RUNS_HEAD);
        for (program, Fourth { steps, closed, .. }) in programs.iter().zip(&now) {
            let name = program.name.as_str();
            let compiled = compiled.get(name).map_or(0, |row| row.steps);
            let _ = writeln!(table, "{name}\t{compiled}\t{steps}\t{closed}");
        }
        std::fs::write(RUNS, table).expect("the table is written");
        return;
    }
    let was = std::fs::read_to_string(RUNS).expect("the table");
    let row = |line| {
        let mut columns = str::split(line, '\t');
        let name = columns.next()?;
        let mut number = || columns.next()?.parse::<u64>().ok();
        let _compiled = number()?;
        Some((name, (number()?, number()?)))
    };
    let rows: BTreeMap<&str, (u64, u64)> = was.lines().filter_map(row).collect();
    let mut moved = Vec::new();
    for (program, Fourth { steps, closed, .. }) in programs.iter().zip(&now) {
        let name = program.name.as_str();
        let Some((before, closed_before)) = rows.get(name) else {
            moved.push(format!("{name} isn't in the table"));
            continue;
        };
        let least = before - (before / 100).max(100).min(*before);
        if *steps < least || closed > closed_before {
            moved.push(format!(
                "{name}: {steps} steps in machine code and {closed} ways closed, not {before} and \
                 {closed_before}"
            ));
        }
    }
    let rows = rows.keys();
    let rows = rows.filter(|name| cig.is_some() || name.starts_with("walk/"));
    let rows = rows.count();
    if rows != programs.len() {
        moved.push(format!("{rows} rows, and {} programs", programs.len()));
    }
    assert!(
        moved.is_empty(),
        "a script does less in machine code by its fourth run than it did. Where a function loses \
         build after build, nothing brings it back. If it's meant, `CIG_STEPS=write` puts the new \
         numbers in:\n{}",
        moved.join("\n")
    );
}

/// The loops that a script's own runs leave to the bytecode, and it's as well: in those of [`LEFT`]
/// and in two more a turn is little else than one call of the runtime's, and four raise an error in
/// each turn.
const LEFT_BY_RUNS: [&str; 9] = [
    "concat, texts",
    "lists added, lists",
    "loop in a catch, ints",
    "reduce, ints",
    "texts added, words",
    "try that calls what only raises, ints",
    "try that calls what raises, ints",
    "try that catches, ints",
    "try with what it caught, ints",
];

/// Whatever a loop does, a script that has it comes to machine code for it, and stays there. If
/// a body leaves in each turn for something that no record of the profile is behind, and no mark
/// takes away, the function has none by its fourth run.
#[test]
fn a_loop_that_does_one_thing_comes_to_machine_code_by_itself() {
    let folder = tempfile::tempdir().expect("a folder");
    let programs = loops(folder.path(), TURNS_OF_A_RUN);
    assert_eq!(
        left_by_runs(&programs, None),
        LEFT_BY_RUNS,
        "loops whose fourth run goes on as bytecode"
    );
}

/// The programs whose fourth run does less in machine code than a step a turn, or closes a way in.
/// Each has kept a profile. The compiler is `misled` about what the text says.
fn left_by_runs(programs: &[Program], misled: Option<u64>) -> Vec<&str> {
    let fourth = fourth_runs(programs, misled);
    let mut left = Vec::new();
    for (program, run) in programs.iter().zip(fourth) {
        assert!(run.kept, "{}: no run has kept a profile", program.name);
        if run.steps < TURNS_OF_A_RUN || run.closed > 0 {
            left.push(program.name.as_str());
        }
    }
    left.sort_unstable();
    left
}

/// Which kinds of value lie where is read in the program's text, too, and that's an estimate. Here
/// most of what it says is wrong, and in each build the same. A loop may lose its machine code by
/// that once. The next build goes by what the runs have met.
#[test]
fn a_loop_comes_to_machine_code_whatever_is_read_in_its_text() {
    let folder = tempfile::tempdir().expect("a folder");
    let mut programs = loops(folder.path(), TURNS_OF_A_RUN);
    // One kind of value for each loop.
    programs.dedup_by_key(|program| program.name.split(", ").next().map(str::to_string));
    // Half of the loops for each of two ways to be wrong.
    let other = programs.split_off(programs.len() / 2);
    for (seed, programs) in [(1, programs), (2, other)] {
        let mut left = left_by_runs(&programs, Some(seed));
        left.retain(|name| !LEFT_BY_RUNS.contains(name));
        assert!(
            left.is_empty(),
            "misled by {seed}, on the bytecode: {left:?}"
        );
    }
}

/// A shape has room for 1,024 children, and all literals of a program that begin with names of their
/// own are the root's. The next one's first map has no shape, and the body that made it left behind
/// it. The mark says so, and the runtime makes that literal's maps from the next build on.
#[test]
fn a_literal_that_gets_no_shape_is_made_by_the_runtime_from_the_next_build_on() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("many-literals.cig");
    let all: Vec<String> = (0..1_100).map(|n| format!("{{k{n}: {n}}}")).collect();
    let script = format!(
        "stick all = [{}]\npull work(n) {{\n  roll s = 0\n  stick kept = [null, null]\n  \
         for i in 0..n {{\n    stick p = {{left: i, right: 1}}\n    kept[i % 2] = p\n    \
         s += p.left + p.right\n  }}\n  snuff [s, kept]\n}}\n\
         exhale all.len(), work({TURNS_OF_A_RUN})\n",
        all.join(", ")
    );
    std::fs::write(&file, script).expect("the script is written");
    let name = "many literals".to_string();
    let args = Vec::new();
    let all = fourth_runs(&[Program { name, file, args }], None);
    let run = &all[0];
    assert!(run.kept && run.closed == 0, "{} ways closed", run.closed);
    assert!(run.steps > 3 * TURNS_OF_A_RUN, "{} steps", run.steps);
}

/// The first call of a function is the VM's, which finds its machine code then. A program that
/// calls through values has some ten thousand more of them here, most from inside of a function
/// that is in place. Each that is left to the VM costs ten times what it costs otherwise, and
/// neither what the program prints nor its steps say so.
#[test]
fn readers_that_call_each_other_through_a_map_leave_no_call_to_the_vm() {
    let own = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/corpus/walk/who-reads-what-comes-next.cig"
    );
    let program = Program {
        name: "walk/who-reads-what-comes-next".to_string(),
        file: PathBuf::from(own),
        args: Vec::new(),
    };
    const FUNCTIONS: u64 = 10;
    for warmed in [false, true] {
        // Where a program may be started from.
        let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a folder");
        match warmed {
            false => runs_compiled(&program, home.path(), Bodies::Planned),
            true => runs_warmed(&program, home.path()),
        }
        let (steps, carried) = (sum(home.path(), "steps"), sum(home.path(), "carried"));
        assert!(steps > 200_000, "{steps} steps in machine code: {warmed}");
        assert!(carried <= FUNCTIONS, "{carried} calls by the VM: {warmed}");
    }
}

/// A run leaves its machine code now and then, wherever that is, and looks what is due. Nobody
/// gets back into a loop of a call in place, so the function's own machine code goes on there.
#[test]
fn a_loop_of_a_call_in_place_that_is_left_goes_on_as_machine_code() {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a folder");
    let file = home.path().join("turns.cig");
    // It reads a list, or it would have a typed entry. That one can't be left in the middle.
    let source = "pull work(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t = (t * 31 + xs[i % 4]) % 1009\n  }\n  \
                  snuff t\n}\nstick xs = [3, 1, 4, 1]\nroll all = 0\nfor k in 0..60 {\n  \
                  all += work(xs, 5000)\n}\nexhale all\n";
    std::fs::write(&file, source).expect("the script is written");
    let program = Program {
        name: "turns".to_string(),
        file,
        args: Vec::new(),
    };
    runs_warmed(&program, home.path());
    let (whole, stats) = (sum(home.path(), "steps"), home.path().join("stats"));
    assert!(whole > 550_000, "{whole} steps in machine code");
    // Once more, with a stop in each of the calls.
    std::fs::write(&stats, "").expect("written over");
    let cig = home.path().join("cig-of-its-own").join("cig");
    let slices = [("CIG_INTERNAL_SLICE", "3000")];
    let args = ["run".as_ref(), program.file.as_os_str()];
    run_with(&cig, &args, &program, home.path(), Bodies::Planned, &slices);
    let steps = sum(home.path(), "steps");
    assert!(steps > whole / 100 * 98, "{steps} steps of {whole}");
}

/// And it does so from a loop that has the runtime run something in every turn, which counts
/// steps of its own. Such a run never came by once.
#[test]
fn a_loop_that_has_the_runtime_call_a_function_in_each_turn_is_left_all_the_same() {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a folder");
    let file = home.path().join("maps.cig");
    let source = "pull work(d, n) {\n  roll s = 0\n  for i in 0..n {\n    roll t = i\n    for k in 0..40 {\n      \
                  t = (t * 31 + k) % 1009\n    }\n    s += t + d.map(len).len()\n  }\n  snuff s\n}\n\
                  exhale work([\"a\", \"bc\"], 5000)\n";
    std::fs::write(&file, source).expect("the script is written");
    let program = Program {
        name: "maps".to_string(),
        file,
        args: Vec::new(),
    };
    runs_warmed(&program, home.path());
    let (whole, stats) = (sum(home.path(), "steps"), home.path().join("stats"));
    assert!(whole > 200_000, "{whole} steps in machine code");
    // Its machine code is off and on in turns of 5,000 steps, from the first ones on.
    std::fs::write(&stats, "").expect("written over");
    let cig = home.path().join("cig-of-its-own").join("cig");
    let turns = [("CIG_INTERNAL_TRYING", "5000:5000:whole")];
    let args = ["run".as_ref(), program.file.as_os_str()];
    run_with(&cig, &args, &program, home.path(), Bodies::Planned, &turns);
    let off = sum(home.path(), "off");
    assert!(off >= 5, "off {off} times");
}

/// Functions of two values that give a number, and two pairs of values for each: what every run
/// meets, until one meets both of them in turns.
const TO_AND_FRO: [(&str, &str, &str, &str); 8] = [
    ("two numbers", "snuff a + b", "[1, 2]", "[0.5, 0.25]"),
    (
        "a place in a list",
        "snuff a[b]",
        "[[4, 5, 6], 1]",
        "[[4, 5, 6], -1]",
    ),
    (
        "a field",
        "snuff a.n + b",
        "[{n: 4}, 1]",
        "[{of: 1, n: 4.5}, 1]",
    ),
    (
        "an order",
        "if a < b { snuff 1 }\n  snuff 2",
        "[1, 2]",
        "[\"b\", \"a\"]",
    ),
    (
        "a method",
        "if a.contains(b) { snuff 1 }\n  snuff 2",
        "[{contains: pack(x) => x > 0}, 5]",
        "[[4, 5, 6], 5]",
    ),
    // A map of so many keys has no shape. Nobody can say where its field lies, or how many keys
    // it has, but the runtime.
    (
        "a field that is read and written",
        "a.n = a.n + b\n  snuff a.n % 7",
        "[{n: 4}, 1]",
        "[{n: 4}.merge(many), 1]",
    ),
    ("a length", "snuff a.len() + b", "[[4, 5], 1]", "[many, 1]"),
    (
        "whether there's anything",
        "if a { snuff b }\n  snuff 2",
        "[[4, 5], 1]",
        "[many, 1]",
    ),
];

/// Machine code is for the kinds of things that the runs met. Where a site begins to go to and
/// fro between two of them it loses once, and says where. The next build takes both. It loses
/// nothing any more, so what it's made from stays as it is, and so does it.
#[test]
fn a_site_that_goes_to_and_fro_between_two_kinds_comes_to_rest_with_the_second_build() {
    for (what, work, one, other) in TO_AND_FRO {
        let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a folder");
        let home = home.path();
        let file = home.join("to-and-fro.cig");
        let source = format!(
            "pull work(a, b) {{\n  {work}\n}}\nstick many = {{}}\n\
             for k in 0..40 {{ many[\"k${{k}}\"] = k }}\nstick kinds = [{one}, {other}]\n\
             stick alike = int(args[0])\nstick turns = int(args[1])\nroll sum = 0\n\
             for round in 0..alike + turns {{\n  roll kind = 0\n  \
             if round >= alike {{ kind = round % 2 }}\n  stick pair = kinds[kind]\n  \
             for i in 0..1000 {{\n    sum = (sum + work(pair[0], pair[1])) % 1000\n  }}\n}}\n\
             exhale sum\n"
        );
        std::fs::write(&file, source).expect("the script is written");
        let program = Program {
            name: what.to_string(),
            file,
            args: Vec::new(),
        };
        let (cig, script) = (cig_in(home), program.file.as_os_str());
        let does = |args: &[&OsStr]| run_with(&cig, args, &program, home, Bodies::Planned, &[]);
        // The steps in machine code, and the ways into it that were closed.
        let runs = |alike: &str, turns: &str| {
            std::fs::write(home.join("stats"), "").expect("written over");
            does(&[
                "run".as_ref(),
                script,
                "--".as_ref(),
                alike.as_ref(),
                turns.as_ref(),
            ]);
            (sum(home, "steps"), sum(home, "closed"))
        };
        let warms = || does(&["cherry".as_ref(), "warm".as_ref(), script]);
        // What the kept profile says that machine code lost, and where.
        let marks = || {
            let kept = does(&["__feedback".as_ref(), "--kept".as_ref(), script]);
            let is_one = |line: &&str| {
                ["lost=", " left ", " closed"]
                    .iter()
                    .any(|mark| line.contains(mark))
            };
            let lines = kept.lines().filter(is_one).map(str::to_string);
            lines.collect::<Vec<String>>()
        };
        runs("400", "0");
        warms();
        let (steps, closed) = runs("400", "0");
        assert_eq!((closed, marks()), (0, Vec::new()), "{what}: one kind");
        // As many rounds, and nearly each of them in machine code.
        let most = steps / 100 * 97;
        let (steps, _) = runs("10", "390");
        let lost = marks();
        assert!(
            steps < most && !lost.is_empty(),
            "{what}: {steps} steps, {lost:?}"
        );
        let second = warms();
        for again in 0..3 {
            let (steps, closed) = runs("10", "390");
            assert!(steps > most, "{what}, {again}: {steps} steps of {most}");
            assert_eq!((closed, marks()), (0, lost.clone()), "{what}, {again}");
            assert_eq!(warms(), second, "{what}, {again}: the same build");
        }
    }
}

/// Loops that the plan leaves to the bytecode, and machine code would take as long: the
/// runtime does nearly all that they do, or each turn opens a `try` with a `finally`, or
/// ends in an error.
const LEFT: [&str; 3] = [
    "concat, texts",
    "reduce, ints",
    "try that calls what only raises, ints",
];

/// Whatever a loop does and whichever kind of value it does it to: it stays in machine
/// code. A comparison of two lists closed the way in after 64 turns once, since it counted
/// as a guess that failed, and so did one of two texts.
#[test]
fn a_loop_that_does_one_thing_stays_in_machine_code() {
    let folder = tempfile::tempdir().expect("a folder");
    let programs = loops(folder.path(), TURNS);
    assert!(programs.len() >= 270, "{} programs", programs.len());
    let mut left = Vec::new();
    for (program, made) in programs.iter().zip(all_made(&programs, Bodies::Every)) {
        let (steps, closed) = (made.steps, made.closed);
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
    let planned = programs.iter().zip(all_made(&programs, Bodies::Planned));
    let planned = planned.filter(|(_, made)| made.steps == 0);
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
    let programs = loops(folder.path(), TURNS);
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
