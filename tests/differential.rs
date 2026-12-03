// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The differential suite (#7): the interpreter is the reference. Every
//! script a CigScript checkout carries (its examples, its error corpus,
//! tests/scripts and the `cig` fences in its docs) runs under `cig` and as
//! the program cigcompile makes of it, and the two must say the same, exit
//! the same and leave the same files.
//!
//! `CIGSCRIPT_SRC` names the checkout (the version cigcompile pins; checked).
//! The interpreter is this build's `cig-runtime`: `cig` of that version.
//! `DIFF_FILTER=<text>` runs only the cases whose name holds it.
//! Without `CIGSCRIPT_SRC` the suite says so and passes: CI always sets it.
//! `DIFF_AS=cigar` builds each script as a mild `.cigar` file (the same text,
//! named `.cigar`, cigar-script#7) and holds the program to the same
//! `cig run` of the `.cig`: every CigScript script compiles as mild unchanged.
//! `DIFF_BODIES=<build>[,<build>]` builds each script's stage c program
//! again as each of the compiler's test builds (`CIGCOMPILE_BODIES`:
//! `every`, a body for every function, entered at every resume point;
//! `every-frame`, the same with every register kept in the frame;
//! `every-checked`, that with each type the compiler proved held to the
//! register's real value; `none`, entries alone) and holds each to the
//! same `cig run`, modes and step budgets alike. A build makes bodies
//! only where they pay; these make them everywhere, so every inline
//! form and every way into a body runs on every script.
//! `DIFF_JOBS=<n>` compares `n` cases at once: unset, as many as the
//! machine has cores; `1`, one after another. The log, the counts and
//! the exit status are the same for every `n` ([`log`]).

#[path = "differential/gen.rs"]
mod gen;
#[path = "differential/log.rs"]
mod log;
#[path = "differential/real_world.rs"]
mod real_world;
#[path = "differential/typed.rs"]
mod typed;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Manifest {
    case: Vec<Case>,
}

#[derive(Deserialize, Clone, Default)]
struct Case {
    script: String,
    /// The script's text, for a docs fence; read from the checkout otherwise.
    #[serde(skip)]
    inline: Option<String>,
    #[serde(default)]
    files: BTreeMap<String, String>,
    #[serde(default)]
    setup: Vec<Vec<String>>,
    #[serde(default)]
    needs: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    runs: Vec<Run>,
    /// What stdout must be, besides the same on both sides (tests/scripts' `.out`).
    #[serde(skip)]
    expect_stdout: Option<String>,
}

#[derive(Deserialize, Clone)]
struct Run {
    steps: Vec<Step>,
    #[serde(default = "both_modes")]
    modes: Vec<String>,
}

#[derive(Deserialize, Clone, Default)]
struct Step {
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    light: Option<String>,
}

fn both_modes() -> Vec<String> {
    words(&["run", "dry-run", "json", "plain"])
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| s.to_string()).collect()
}

/// A mode's flags, given the same to `cig run` and to the program: `run`
/// is a real run, `dry-run json` is `--dry-run --json`.
fn mode_flags(mode: &str) -> Vec<String> {
    mode.split_whitespace()
        .filter(|w| *w != "run")
        .map(|w| format!("--{w}"))
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
struct Outcome {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

struct Tools {
    cig: PathBuf,
    cc: PathBuf,
}

#[derive(Default)]
struct Tally {
    passed: usize,
    skipped: Vec<String>,
    failed: Vec<String>,
    /// Cases whose `--stage c` build held native code: the ones a stage c
    /// program is compared for.
    native: usize,
    /// The typed cases (the corpus under `typed/` and the typed random
    /// programs) that were built at stage c, and those of them whose
    /// build held native code.
    typed: usize,
    typed_native: usize,
    /// Cases that were not compared, because the compiler could not write
    /// a program into the suite's own folder (see [`unwritten`]).
    unwritten: Vec<String>,
    /// Where the rows counted here print: the suite's log, and the place
    /// in it of the job they belong to ([`compare`]). A tally without one
    /// (the sum of the jobs' tallies) only counts: it has no turn in the
    /// log, so it must not print.
    lines: Option<(Arc<log::Log>, usize)>,
}

impl Tally {
    /// Prints a line, or several, where this tally's rows go.
    fn say(&self, text: &str) {
        match &self.lines {
            Some((log, place)) => log.say(*place, text),
            None => panic!("a row was reported into a tally that has no place in the log: {text}"),
        }
    }

    /// An empty tally whose rows print where this one's do: what a
    /// shrinker counts each smaller program into.
    fn beside(&self) -> Tally {
        Tally {
            lines: self.lines.clone(),
            ..Tally::default()
        }
    }

    /// Adds what a later job counted, after what is counted here.
    fn add(&mut self, later: Tally) {
        let Tally {
            passed,
            skipped,
            failed,
            native,
            typed,
            typed_native,
            unwritten,
            lines: _,
        } = later;
        self.passed += passed;
        self.skipped.extend(skipped);
        self.failed.extend(failed);
        self.native += native;
        self.typed += typed;
        self.typed_native += typed_native;
        self.unwritten.extend(unwritten);
    }
}

fn main() {
    let Some(src) = std::env::var_os("CIGSCRIPT_SRC").map(PathBuf::from) else {
        println!("differential: CIGSCRIPT_SRC is not set; skipped (set it to a CigScript checkout of the version cigcompile pins)");
        return;
    };
    let tools = Tools {
        cig: PathBuf::from(env!("CARGO_BIN_EXE_cig-runtime")),
        cc: PathBuf::from(env!("CARGO_BIN_EXE_cigcompile")),
    };
    let toml_text =
        std::fs::read_to_string(src.join("Cargo.toml")).expect("the checkout's Cargo.toml");
    let theirs = toml_text
        .lines()
        .find_map(|l| {
            l.strip_prefix("version = \"")
                .and_then(|v| v.strip_suffix('"'))
        })
        .expect("a version in the checkout's Cargo.toml");
    assert_eq!(
        theirs,
        cigscript::VERSION,
        "CIGSCRIPT_SRC is CigScript {theirs}; cigcompile pins {}",
        cigscript::VERSION
    );
    let at_once = jobs_at_once();
    knows_an_unwritten_build(&tools);
    log::keeps_the_order();
    knows_a_stopped_command();
    let filter = std::env::var("DIFF_FILTER").unwrap_or_default();
    // Every job, in the order the log shows them: a job's number in this
    // list is its place in the log, however many are compared at once.
    let mut jobs: Vec<Job> = all_cases(&src)
        .into_iter()
        .filter(|c| c.script.contains(&filter))
        .map(Job::Case)
        .collect();
    if "explain pages".contains(filter.as_str()) {
        jobs.push(Job::ExplainPages);
    }
    // The edges a seed rarely reaches (#39), by hand: float bits, i64's
    // edges and their overflows, text past ASCII.
    for (name, text) in gen::edges() {
        let case = edge_case(name, &text);
        if case.script.contains(&filter) {
            jobs.push(Job::Case(case));
        }
    }
    // A real-world corpus (#39): the cig-orchestrator scripts, run against
    // their side-effect-free entry points. The compile holds the whole
    // 13,000-line program to parity; `cig run` vs the program holds the
    // live entry points (--version, help, toolchains --markdown).
    for case in real_world::cases() {
        if case.script.contains(&filter) {
            jobs.push(Job::Case(case));
        }
    }
    // The typed corpus: small programs whose arithmetic lives
    // inside functions that take and return only ints, floats, bools
    // and null. Each program rides every stage the suite already runs.
    // Stage `c` is one more value in `programs` later; the comparison
    // loop already reads each `(stage, path)` row it finds.
    for case in typed::cases() {
        if case.script.contains(&filter) {
            jobs.push(Job::Case(case));
        }
    }
    // The typed generator's hand-written edges: NaN as a
    // condition, the exact int-vs-float boundary at 2^53, `-0.0`
    // versus `0.0`. Both sides run each one.
    for (name, text) in gen::typed_edges() {
        let case = edge_case(&format!("typed-{name}"), &text);
        if case.script.contains(&filter) {
            jobs.push(Job::Case(case));
        }
    }
    // The typed random mode: DIFF_TYPED_RANDOM=<seed>:<count>
    // makes `count` typed programs from seed `seed` and compares each
    // like the hand-written corpus. A program that differs is shrunk
    // to the fewest statements that still differ, as DIFF_RANDOM does.
    if let Some((seed, count)) = std::env::var("DIFF_TYPED_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::TypedRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs (#7): DIFF_RANDOM=<seed>:<count>. A program that
    // differs is shrunk to the fewest statements that still differ.
    if let Some((seed, count)) = std::env::var("DIFF_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::Random(seed.wrapping_add(k)));
        }
    }
    let started = Instant::now();
    let mut tally = compare(&tools, &src, &filter, &jobs, at_once);
    // A command stopped at the limit differs from everything it is
    // compared with ([`stopped_at_the_limit`]). Where its outcome is read
    // without a comparison (a fence's check, a run's total of steps) it
    // could still pass for an answer, so no run with one passes.
    let stopped = STOPPED.load(Ordering::Relaxed);
    if stopped > 0 {
        tally.failed.push(format!(
            "{stopped} command(s) still ran at the limit of {} seconds and were stopped",
            LIMIT.as_secs()
        ));
    }
    // The typed programs are what holds native code to the tree-walker.
    // A build that stopped making any would leave them comparing stage b
    // twice, and this suite passing: where native code can be had, most
    // of them must have had some.
    let native_here = cfg!(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ));
    if native_here && std::env::var_os("DIFF_AS").is_none() && tally.typed_native * 2 < tally.typed
    {
        tally.failed.push(format!(
            "stage c: {} of the {} typed programs had native code, and most of them should",
            tally.typed_native, tally.typed
        ));
    }
    println!(
        "\ndifferential: {} same, {} skipped, {} differ, in {:.0} s ({} programs with native code at stage c)",
        tally.passed,
        tally.skipped.len(),
        tally.failed.len(),
        started.elapsed().as_secs_f64(),
        tally.native
    );
    for s in &tally.skipped {
        println!("  skipped {s}");
    }
    for f in &tally.failed {
        println!("  DIFFERS {f}");
    }
    for u in &tally.unwritten {
        println!("  not compared {u}");
    }
    if !tally.unwritten.is_empty() {
        println!(
            "differential: {} not compared: the compiler could not write its program into the suite's own folder. That is the machine or the suite, not a difference between a program and cig run.",
            tally.unwritten.len()
        );
    }
    if !tally.failed.is_empty() {
        std::process::exit(1);
    }
    // A run that could not compare everything has not passed, and it has
    // not found a difference either: a status of its own.
    if !tally.unwritten.is_empty() {
        std::process::exit(2);
    }
    // The budget sweep alone (DIFF_BUDGETS=only) is one row a script, and
    // only for scripts with a one-step real run.
    let floor = if std::env::var("DIFF_BUDGETS").is_ok_and(|v| v == "only") {
        20
    } else {
        40
    };
    if filter.is_empty() {
        assert!(
            tally.passed >= floor,
            "only {} cases ran: did a glob come back empty?",
            tally.passed
        );
    }
}

/// `DIFF_JOBS`: how many cases are compared at once. Unset, as many as the
/// machine has cores. Anything but a number of 1 or more stops the suite: a
/// typo must not pass for a choice. So does more than four cases a core:
/// that many only slow each command toward its time limit.
fn jobs_at_once() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let Some(asked) = std::env::var_os("DIFF_JOBS") else {
        return cores;
    };
    match asked.to_str().and_then(|a| a.trim().parse::<usize>().ok()) {
        Some(n) if (1..=4 * cores).contains(&n) => n,
        Some(n) if n > 4 * cores => panic!(
            "DIFF_JOBS is {n}: this machine has {cores} cores, and the most cases compared at once is four a core, {}",
            4 * cores
        ),
        _ => panic!(
            "DIFF_JOBS is `{}`: it is how many cases are compared at once, a number of 1 or more",
            asked.to_string_lossy()
        ),
    }
}

/// One place in the suite's order: what one worker does from start to
/// end, into a tally of its own.
enum Job {
    Case(Case),
    ExplainPages,
    /// `DIFF_TYPED_RANDOM`'s program of this seed.
    TypedRandom(u64),
    /// `DIFF_RANDOM`'s program of this seed.
    Random(u64),
}

/// Whether a job is compared with nothing beside it. A case that needs a
/// program of the machine's own is: the suite made neither that program
/// nor the time the script gives it. Today that is examples/shell-out.cig,
/// which gives `git status` five seconds (`timeout_ms`), so on a machine
/// busy with other cases the clock could decide a row. For every other
/// case the suite starts only `cig`, the compiler and the programs it
/// made, each with the case's own folder for its work and its home, and
/// no script that is run for real reads a clock for anything but a time
/// the comparison masks.
fn runs_alone(job: &Job) -> bool {
    matches!(job, Job::Case(case) if !case.needs.is_empty())
}

fn run_job(tools: &Tools, src: &Path, filter: &str, job: &Job, tally: &mut Tally) {
    match job {
        Job::Case(case) => run_case(tools, src, case, tally),
        Job::ExplainPages => explain_pages(tools, tally),
        // A program that differs is shrunk here, as part of its job: the
        // smaller programs' rows and the smallest program follow its own
        // rows in the log.
        &Job::TypedRandom(seed) => {
            let stmts = gen::typed_program(seed);
            let case = typed::random_case(seed, &stmts);
            if !case.script.contains(filter) {
                return;
            }
            let before = tally.failed.len();
            run_case(tools, src, &case, tally);
            if tally.failed.len() > before {
                let smallest = shrink_typed(tools, src, seed, stmts, tally);
                tally.say(&format!(
                    "the smallest typed program that differs, from seed {seed}:\n{}\n",
                    smallest.join("\n")
                ));
            }
        }
        &Job::Random(seed) => {
            let stmts = gen::program(seed);
            let case = random_case(seed, &stmts);
            if !case.script.contains(filter) {
                return;
            }
            let before = tally.failed.len();
            run_case(tools, src, &case, tally);
            if tally.failed.len() > before {
                let smallest = shrink(tools, src, seed, stmts, tally);
                tally.say(&format!(
                    "the smallest program that differs, from seed {seed}:\n{}\n",
                    smallest.join("\n")
                ));
            }
        }
    }
}

/// Runs every job, `at_once` of them side by side, and gives the tally
/// that running them one after another gives: each job counts into a
/// tally of its own and prints through the log at its place, and the
/// tallies are added up in the jobs' order. With `at_once` 1 nothing is
/// started beside this thread, and every row prints as it is decided.
///
/// The jobs go in stretches, in their order: the jobs up to the next
/// one that runs alone, side by side; then that one, with nothing
/// beside it; then on from there. So no job starts before every job
/// ahead of a job that runs alone has ended.
fn compare(tools: &Tools, src: &Path, filter: &str, jobs: &[Job], at_once: usize) -> Tally {
    let log = Arc::new(log::Log::default());
    let stopped = AtomicBool::new(false);
    // What a worker does: the next place of a stretch, until the stretch
    // is done or a job has panicked (a setup command that failed, a
    // command that would not start). Then no new job starts, the log
    // stops at the last line that job printed, as it does when the cases
    // run one after another, and the panic goes on to `main`.
    let work = |next: &AtomicUsize, end: usize| {
        let mut done: Vec<(usize, Tally)> = Vec::new();
        while !stopped.load(Ordering::Relaxed) {
            let place = next.fetch_add(1, Ordering::Relaxed);
            if place >= end {
                break;
            }
            let mut tally = Tally {
                lines: Some((log.clone(), place)),
                ..Tally::default()
            };
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_job(tools, src, filter, &jobs[place], &mut tally);
            }));
            if let Err(panic) = ran {
                stopped.store(true, Ordering::Relaxed);
                std::panic::resume_unwind(panic);
            }
            log.finish(place);
            done.push((place, tally));
        }
        done
    };
    let alone = |place: usize| at_once > 1 && runs_alone(&jobs[place]);
    let mut done: Vec<(usize, Tally)> = Vec::new();
    let mut from = 0;
    while from < jobs.len() {
        // The stretch from `from`: one job that runs alone, or every job
        // up to the next one that does.
        let (end, workers) = if alone(from) {
            (from + 1, 1)
        } else {
            let end = (from..jobs.len())
                .find(|&place| alone(place))
                .unwrap_or(jobs.len());
            (end, at_once.min(end - from))
        };
        let next = AtomicUsize::new(from);
        std::thread::scope(|s| {
            let others: Vec<_> = (1..workers).map(|_| s.spawn(|| work(&next, end))).collect();
            done.extend(work(&next, end));
            for other in others {
                match other.join() {
                    Ok(theirs) => done.extend(theirs),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
        });
        from = end;
    }
    done.sort_by_key(|(place, _)| *place);
    // Every job came back, once: a job lost here would be rows that
    // were never compared, in a run that says it passed.
    assert!(
        done.iter().map(|(place, _)| *place).eq(0..jobs.len()),
        "{} of the {} jobs came back",
        done.len(),
        jobs.len()
    );
    let mut tally = Tally::default();
    for (_, one) in done {
        tally.add(one);
    }
    tally
}

/// The manifest's cases, then the corpus, tests/scripts and the docs fences
/// found in the checkout. A script in examples/ without a case is a failure.
fn all_cases(src: &Path) -> Vec<Case> {
    let manifest: Manifest =
        toml::from_str(include_str!("differential.toml")).expect("tests/differential.toml");
    let mut cases = manifest.case;
    let named: Vec<String> = cases.iter().map(|c| c.script.clone()).collect();
    for e in cig_files(&src.join("examples")) {
        let rel = format!("examples/{}", e.file_name().unwrap().to_string_lossy());
        assert!(
            named.contains(&rel),
            "{rel} has no case in tests/differential.toml"
        );
    }
    for c in cig_files(&src.join("tests/corpus")) {
        let text = std::fs::read_to_string(&c).unwrap();
        let first = text.lines().next().unwrap_or("");
        // Each error said three ways: as it is, --json and --plain.
        let base = if first.contains("--dry-run") {
            "dry-run"
        } else {
            "run"
        };
        let modes = vec![
            base.to_string(),
            format!("{base} json"),
            format!("{base} plain"),
        ];
        let mut env = BTreeMap::new();
        env.insert("CIG_MAX_STEPS".to_string(), "100000".to_string());
        cases.push(Case {
            script: format!("tests/corpus/{}", c.file_name().unwrap().to_string_lossy()),
            env,
            runs: vec![Run {
                steps: vec![Step::default()],
                modes,
            }],
            ..Case::default()
        });
    }
    for s in cig_files(&src.join("tests/scripts")) {
        let out = s.with_extension("out");
        cases.push(Case {
            script: format!("tests/scripts/{}", s.file_name().unwrap().to_string_lossy()),
            expect_stdout: std::fs::read_to_string(&out).ok(),
            runs: vec![Run {
                steps: vec![Step::default()],
                modes: words(&["run", "json", "plain"]),
            }],
            ..Case::default()
        });
    }
    // The scripts cig's own suite holds its tree-walker to: the ones
    // written to fail, and the ones that read a name the hard way (declared
    // later, declared again further in, named again by an alias). The
    // lowering takes some and declines others; a declined one is refused at
    // stage b, which is a skip here, and still compared at stage a.
    for s in cig_files(&src.join("tests/walker")) {
        let mut env = BTreeMap::new();
        // One of them never ends: the step budget stops it.
        env.insert("CIG_MAX_STEPS".to_string(), "5000".to_string());
        cases.push(Case {
            script: format!("tests/walker/{}", s.file_name().unwrap().to_string_lossy()),
            expect_stdout: std::fs::read_to_string(s.with_extension("out")).ok(),
            env,
            runs: vec![Run {
                steps: vec![Step::default()],
                modes: words(&["run", "json", "plain"]),
            }],
            ..Case::default()
        });
    }
    let mut docs: Vec<PathBuf> = std::fs::read_dir(src.join("docs"))
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "md"))
                .collect()
        })
        .unwrap_or_default();
    docs.push(src.join("README.md"));
    docs.sort();
    for d in docs {
        let text = std::fs::read_to_string(&d).unwrap_or_default();
        for (n, fence) in fences(&text).into_iter().enumerate() {
            let rel = d
                .strip_prefix(src)
                .unwrap_or(&d)
                .to_string_lossy()
                .replace('\\', "/");
            cases.push(Case {
                script: format!("{rel}#{}", n + 1),
                inline: Some(fence),
                // A fence is shown, not run for real: its plan is compared.
                runs: vec![Run {
                    steps: vec![Step::default()],
                    modes: words(&["dry-run", "dry-run json", "dry-run plain"]),
                }],
                ..Case::default()
            });
        }
    }
    cases
}

fn cig_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "cig"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// The ```cig fences of a Markdown file.
fn fences(md: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in md.lines() {
        let t = line.trim_start();
        match &mut cur {
            None if t == "```cig" => cur = Some(String::new()),
            Some(body) if t.starts_with("```") => {
                out.push(std::mem::take(body));
                cur = None;
            }
            Some(body) => {
                body.push_str(line);
                body.push('\n');
            }
            None => {}
        }
    }
    out
}

fn run_case(tools: &Tools, src: &Path, case: &Case, tally: &mut Tally) {
    for n in &case.needs {
        if which(n).is_none() {
            tally.skipped.push(format!("{} (needs {n})", case.script));
            return;
        }
    }
    let sb = tempfile::tempdir().expect("tempdir");
    let base = case
        .script
        .rsplit('/')
        .next()
        .unwrap()
        .replace(['#', '.'], "-")
        .trim_end_matches("-cig")
        .to_string();
    let script_name = format!("{base}.cig");
    // What the compiler is given: the script, or (DIFF_AS=cigar) its text
    // as a `.cigar` file.
    let build_name = if as_cigar() {
        format!("{base}.cigar")
    } else {
        script_name.clone()
    };
    let source = match &case.inline {
        Some(t) => t.clone(),
        None => std::fs::read_to_string(src.join(&case.script)).expect("the script"),
    };
    let work = sb.path().join("work");
    let prog_at = |stage: &str| {
        sb.path()
            .join(format!("prog-{stage}"))
            .join(format!("{base}{}", std::env::consts::EXE_SUFFIX))
    };
    let prog = prog_at("a");
    let lay_out = || {
        let _ = std::fs::remove_dir_all(&work);
        let _ = std::fs::remove_dir_all(sb.path().join("home"));
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join(&script_name), &source).unwrap();
        std::fs::write(work.join(&build_name), &source).unwrap();
        for (p, text) in &case.files {
            let f = work.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        for cmd in &case.setup {
            let ok = Command::new(&cmd[0])
                .args(&cmd[1..])
                .current_dir(&work)
                .env("HOME", sb.path().join("h"))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            assert!(ok, "setup {cmd:?} failed for {}", case.script);
        }
    };
    let env = |c: &mut Command| {
        c.current_dir(&work)
            .env("HOME", sb.path().join("h"))
            .env("CIGSCRIPT_HOME", sb.path().join("home"))
            .env("NO_COLOR", "1")
            .env("CIG_DOCTOR", "0")
            .env("CIG_SEAL_KEY", "file")
            .env("CIG_ENGINE", "tree")
            .env("CIG_REPORTS", "never")
            .env("CIG_INTERNAL_TRACKER_DIR", sb.path().join("tracker"))
            .env("CIG_UPDATE_MANIFEST", sb.path().join("no-releases.json"))
            .env("CIGCOMPILE_RUNTIME", &tools.cig)
            .env("TZ", "UTC")
            .env_remove("CI")
            .env_remove("CIG_MAX_STEPS")
            .stdin(Stdio::null());
        for (k, v) in &case.env {
            c.env(k, v);
        }
    };
    // A fence that is a fragment is shown, not a program: the reference's
    // check decides.
    if case.inline.is_some() {
        lay_out();
        let mut c = Command::new(&tools.cig);
        env(&mut c);
        if !run(c.args(["check", &script_name]))
            .code
            .is_some_and(|c| c == 0)
        {
            tally.skipped.push(format!(
                "{} (a fragment: it does not check alone)",
                case.script
            ));
            return;
        }
    }
    // Compiled at each stage (differential_stage_b_is_identical): stage a
    // runs the script on the tree-walker, stage b its bytecode on the VM,
    // stage c the same with native code for the functions that compile to
    // it, and each is held to `cig run`. A script that does not check is
    // refused by the compiler exactly as `cig run` refuses it.
    lay_out();
    let mut c = Command::new(&tools.cc);
    env(&mut c);
    let built = run(c
        .args(["build", &build_name, "--stage", "a", "-o"])
        .arg(&prog));
    if unwritten(tally, case, &built) {
        return;
    }
    if built.code != Some(0) {
        let mut r = Command::new(&tools.cig);
        env(&mut r);
        let reference = run(r.args(["run", &script_name]));
        let same =
            reference.code == built.code && normal(&reference.stderr) == normal(&built.stderr);
        report(
            tally,
            &format!("{} (refused by both)", case.script),
            same,
            || format!("cig run: {reference:?}\ncigcompile build: {built:?}"),
        );
        return;
    }
    let mut programs = vec![("a", prog.clone())];
    let mut c = Command::new(&tools.cc);
    env(&mut c);
    let prog_b = prog_at("b");
    let built_b = run(c
        .args(["build", &build_name, "--stage", "b", "-o"])
        .arg(&prog_b));
    if unwritten(tally, case, &built_b) {
        return;
    }
    match built_b.code {
        Some(0) => programs.push(("b", prog_b.clone())),
        _ if built_b.stderr.contains("E1010") => tally.skipped.push(format!(
            "{} at stage b ({})",
            case.script,
            built_b
                .stderr
                .lines()
                .find(|l| l.contains("E1010"))
                .unwrap_or("E1010")
        )),
        _ => report(
            tally,
            &format!("{} (built at stage b)", case.script),
            false,
            || format!("built at stage a, and at stage b: {built_b:?}"),
        ),
    }
    // Stage c, where there is one: the build makes the stage b program,
    // with a note, of a script none of whose functions compiles to native
    // code and for a machine that does not load it. That program is the
    // one just compared, so it is not compared twice.
    if programs.len() == 2 {
        let mut c = Command::new(&tools.cc);
        env(&mut c);
        let prog_c = prog_at("c");
        let built_c = run(c
            .args(["build", &build_name, "--stage", "c", "-o"])
            .arg(&prog_c));
        if unwritten(tally, case, &built_c) {
            return;
        }
        let typed = case.script.contains("typed");
        tally.typed += usize::from(typed);
        match built_c.code {
            Some(0) if built_c.stderr.contains("is a stage b program") => {}
            Some(0) => {
                tally.native += 1;
                tally.typed_native += usize::from(typed);
                programs.push(("c", prog_c));
            }
            _ => report(
                tally,
                &format!("{} (built at stage c)", case.script),
                false,
                || format!("built at stage b, and at stage c: {built_c:?}"),
            ),
        }
    }
    // The compiler's test builds of the same stage c program
    // (DIFF_BODIES), each one more program held to the reference.
    if programs.len() >= 2 {
        for (mode, stage) in bodies_builds() {
            let mut c = Command::new(&tools.cc);
            env(&mut c);
            let prog_m = prog_at(&format!("c-{mode}"));
            let built = run(c
                .env("CIGCOMPILE_BODIES", mode)
                .args(["build", &build_name, "--stage", "c", "-o"])
                .arg(&prog_m));
            if unwritten(tally, case, &built) {
                return;
            }
            match built.code {
                Some(0) if built.stderr.contains("is a stage b program") => {}
                Some(0) => programs.push((stage, prog_m)),
                _ => report(
                    tally,
                    &format!("{} (built at stage {stage})", case.script),
                    false,
                    || format!("built at stage b, and at stage {stage}: {built:?}"),
                ),
            }
        }
    }
    // The interpreter against itself, once for each mode.
    let mut controlled: Vec<String> = Vec::new();
    let only_budgets = std::env::var("DIFF_BUDGETS").is_ok_and(|v| v == "only");
    for (i, r) in case.runs.iter().enumerate().filter(|_| !only_budgets) {
        for mode in &r.modes {
            let name = format!("{} run {} {mode}", case.script, i + 1);
            let json = mode.split_whitespace().any(|w| w == "json");
            let side = |program: Option<&Path>| -> (Vec<Outcome>, String, String, Vec<String>) {
                lay_out();
                let home = sb.path().join("home");
                let mut outs = Vec::new();
                let mut order: Vec<String> = Vec::new();
                for step in &r.steps {
                    let mut c = match program {
                        Some(p) => Command::new(p),
                        None => Command::new(&tools.cig),
                    };
                    env(&mut c);
                    if program.is_some() {
                        c.args(mode_flags(mode));
                        if let Some(ch) = &step.light {
                            c.args(["--light", ch]);
                        }
                    } else {
                        c.arg(if step.light.is_some() { "light" } else { "run" });
                        c.args(mode_flags(mode));
                        c.arg(&script_name);
                        if let Some(ch) = &step.light {
                            c.arg(ch);
                        }
                    }
                    c.arg("--").args(&step.args);
                    outs.push(run(&mut c));
                    // The runs this step made, after the earlier steps':
                    // two runs in one millisecond still line up the same
                    // on both sides.
                    for f in run_folders(&home) {
                        if !order.contains(&f) {
                            order.push(f);
                        }
                    }
                }
                (
                    outs,
                    tree(&work),
                    journals(&home, &order),
                    engines(&home, &order),
                )
            };
            let (a, ta, ja, ea) = side(None);
            if !controlled.contains(mode) {
                controlled.push(mode.clone());
                let (a2, ta2, ja2, _) = side(None);
                if canon(&a, false, json) != canon(&a2, false, json) || ta != ta2 || ja != ja2 {
                    report(
                        tally,
                        &format!("{name} (the interpreter against itself)"),
                        false,
                        || {
                            format!("the reference is not deterministic under the normalisation:\n{a:#?}\n{a2:#?}\nfiles:\n{ta}\n{ta2}\njournals:\n{ja}\n=====\n{ja2}")
                        },
                    );
                    continue;
                }
            }
            for (stage, at) in &programs {
                let name = if *stage == "a" {
                    name.clone()
                } else {
                    format!("{name} stage {stage}")
                };
                let (b, tb, jb, eb) = side(Some(at));
                let (ca, cb) = (canon(&a, true, json), canon(&b, false, json));
                let mut same = ca == cb && ta == tb && ja == jb;
                // Each record names the engine that ran it, and each side
                // has one right answer: `cig run` here and a stage a
                // program run on the tree-walker, a stage b or c program
                // on the VM. (The value is left out of the records
                // compared above: it is the one field that differs by
                // design.)
                let want = if *stage == "a" { "tree" } else { "vm" };
                let engines_right = ea.iter().all(|e| e == "tree") && eb.iter().all(|e| e == want);
                same &= engines_right;
                // The .out files are written with Unix paths (CigScript's own
                // tests skip the path-printing ones on Windows too).
                if let Some(want) = case
                    .expect_stdout
                    .as_ref()
                    .filter(|_| cfg!(unix) && mode == "run")
                {
                    same &= b.first().is_some_and(|o| &o.stdout == want);
                }
                report(tally, &name, same, || {
                    let mut s = String::new();
                    for (x, y) in ca.iter().zip(cb.iter()) {
                        if x != y {
                            s += &format!("interpreter: {x:#?}\nprogram:     {y:#?}\n");
                        }
                    }
                    if ta != tb {
                        s += &format!("files differ:\ninterpreter: {ta}\nprogram:     {tb}\n");
                    }
                    if ja != jb {
                        s += &format!("journals differ:\ninterpreter:\n{ja}\nprogram:\n{jb}\n");
                    }
                    if !engines_right {
                        s += &format!(
                            "the records name the wrong engine: the interpreter's say {ea:?} (tree is right), the program's {eb:?} ({want} is right)\n"
                        );
                    }
                    if s.is_empty() {
                        s = "stdout differs from the .out file".to_string();
                    }
                    s
                });
            }
        }
    }
    if std::env::var("DIFF_BUDGETS").map_or(true, |v| v != "0") {
        for (stage, at) in programs.iter().filter(|(stage, _)| *stage != "a") {
            the_step_budget_stops_on_the_same_line(tools, case, stage, at, &lay_out, &env, tally);
        }
    }
}

/// The compiler's test builds `DIFF_BODIES` names: what
/// `CIGCOMPILE_BODIES` is set to, and what the program is called in a
/// row. A name it does not know stops the suite: a typo must not pass
/// for a run.
fn bodies_builds() -> Vec<(&'static str, &'static str)> {
    let Ok(asked) = std::env::var("DIFF_BODIES") else {
        return Vec::new();
    };
    asked
        .split(',')
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(|m| match m {
            "every" => ("every", "c (a body for every function)"),
            "every-frame" => ("every-frame", "c (every body on the frame)"),
            "every-checked" => ("every-checked", "c (every body checked)"),
            "none" => ("none", "c (no body)"),
            other => {
                panic!("DIFF_BODIES names `{other}`: every, every-frame, every-checked or none")
            }
        })
        .collect()
}

/// cig-compile#31: `--max-steps` stops the stage b program, and the
/// stage c program, on the step, the line and the code the interpreter
/// stops on, for the case's first
/// one-step real run. Every budget from 1 to the run's total and one past
/// it when the total is at most 100 steps (or with DIFF_BUDGETS=all);
/// past that the first 50, fifty more spread over the rest, and the last
/// 10. DIFF_BUDGETS=0 leaves the sweep out; DIFF_BUDGETS=only runs the
/// sweep alone, without the modes.
fn the_step_budget_stops_on_the_same_line(
    tools: &Tools,
    case: &Case,
    stage: &str,
    prog: &Path,
    lay_out: &dyn Fn(),
    env: &dyn Fn(&mut Command),
    tally: &mut Tally,
) {
    let Some(step) = case
        .runs
        .iter()
        .find(|r| r.steps.len() == 1 && r.modes.iter().any(|m| m == "run"))
        .map(|r| &r.steps[0])
        .filter(|s| s.light.is_none())
    else {
        return;
    };
    let script = case.script.rsplit('/').next().unwrap_or_default();
    let script_name = format!(
        "{}.cig",
        script.replace(['#', '.'], "-").trim_end_matches("-cig")
    );
    let side = |program: bool, max: u64| -> Outcome {
        lay_out();
        let mut c = if program {
            Command::new(prog)
        } else {
            Command::new(&tools.cig)
        };
        env(&mut c);
        if !program {
            c.arg("run");
        }
        c.args(["--max-steps", &max.to_string()]);
        if !program {
            c.arg(&script_name);
        }
        c.arg("--").args(&step.args);
        run(&mut c)
    };
    let stopped = |o: &Outcome| o.stderr.contains("E515");
    // The run's total: the least budget the reference does not stop at.
    let mut hi = 64u64;
    while stopped(&side(false, hi)) {
        hi *= 4;
        if hi > 1 << 22 {
            tally
                .skipped
                .push(format!("{} step budgets (more than 4M steps)", case.script));
            return;
        }
    }
    let mut lo = 0u64;
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if stopped(&side(false, mid)) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let total = hi;
    let every = std::env::var("DIFF_BUDGETS").is_ok_and(|v| v == "all");
    let stride = total.div_ceil(50).max(1);
    let budgets: Vec<u64> = (1..=total + 1)
        .filter(|b| every || total <= 100 || *b <= 50 || b % stride == 0 || b + 10 > total)
        .collect();
    let mut differ = None;
    for &max in &budgets {
        let a = side(false, max);
        let b = side(true, max);
        if canon(std::slice::from_ref(&a), true, false)
            != canon(std::slice::from_ref(&b), false, false)
        {
            differ = Some((max, a, b));
            break;
        }
    }
    report(
        tally,
        &format!(
            "{} the_step_budget_stops_on_the_same_line{} ({} budgets of {total} steps)",
            case.script,
            if stage == "b" {
                String::new()
            } else {
                format!(" stage {stage}")
            },
            budgets.len()
        ),
        differ.is_none(),
        || {
            let (max, a, b) = differ.clone().unwrap();
            format!(
                "--max-steps {max}:
interpreter: {a:#?}
program:     {b:#?}"
            )
        },
    );
}

/// A generated program as a case: one real run, from a tree with `out/`.
fn random_case(seed: u64, stmts: &[String]) -> Case {
    let mut files = BTreeMap::new();
    files.insert("out/.keep".to_string(), String::new());
    Case {
        script: format!("random/{seed}"),
        inline: Some(format!("{}\n", stmts.join("\n"))),
        files,
        runs: vec![Run {
            steps: vec![Step::default()],
            modes: words(&["run"]),
        }],
        ..Case::default()
    }
}

/// A hand-written edge program as a case: a real run, and its `--json`.
fn edge_case(name: &str, text: &str) -> Case {
    Case {
        script: format!("edge/{name}"),
        inline: Some(text.to_string()),
        runs: vec![Run {
            steps: vec![Step::default()],
            modes: words(&["run", "json"]),
        }],
        ..Case::default()
    }
}

/// Drop statements, newest first, while the program still differs.
fn shrink(
    tools: &Tools,
    src: &Path,
    seed: u64,
    mut stmts: Vec<String>,
    tally: &Tally,
) -> Vec<String> {
    let mut k = stmts.len();
    while k > 0 {
        k -= 1;
        let mut candidate = stmts.clone();
        candidate.remove(k);
        let mut t = tally.beside();
        run_case(tools, src, &random_case(seed, &candidate), &mut t);
        if !t.failed.is_empty() {
            stmts = candidate;
        }
    }
    stmts
}

/// The same shrinker for the typed random mode, through
/// [`typed::random_case`] so the case is named like its full siblings.
fn shrink_typed(
    tools: &Tools,
    src: &Path,
    seed: u64,
    mut stmts: Vec<String>,
    tally: &Tally,
) -> Vec<String> {
    let mut k = stmts.len();
    while k > 0 {
        k -= 1;
        let mut candidate = stmts.clone();
        candidate.remove(k);
        let mut t = tally.beside();
        run_case(tools, src, &typed::random_case(seed, &candidate), &mut t);
        if !t.failed.is_empty() {
            stmts = candidate;
        }
    }
    stmts
}

/// Every explain page a program shows (`--explain E…`) is cig's, as text,
/// `--plain` and `--json`: the pages CigScript pins in tests/golden come from
/// the one registry, and a program carries it whole. The codes are the ones
/// `cig explain` lists.
fn explain_pages(tools: &Tools, tally: &mut Tally) {
    let sb = tempfile::tempdir().expect("tempdir");
    let home = sb.path().join("home");
    let script = sb.path().join("x.cig");
    std::fs::write(&script, "exhale 1\n").expect("the script");
    let prog = sb.path().join(format!("x{}", std::env::consts::EXE_SUFFIX));
    let built = Command::new(&tools.cc)
        .arg("build")
        .arg(&script)
        .arg("-o")
        .arg(&prog)
        .env("CIGCOMPILE_RUNTIME", &tools.cig)
        .env("CIGCOMPILE_OFFLINE", "1")
        .env("CIGSCRIPT_HOME", &home)
        .output()
        .expect("cigcompile");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let quiet = |c: &mut Command| {
        c.env("NO_COLOR", "1")
            .env("CIG_DOCTOR", "0")
            .env("CIG_REPORTS", "never")
            .env("CIG_SEAL_KEY", "file")
            .env("CIG_ENGINE", "tree")
            .env("CIGSCRIPT_HOME", &home)
            .env_remove("CI")
            .stdin(Stdio::null());
    };
    let mut index = Command::new(&tools.cig);
    quiet(&mut index);
    let index = index.arg("explain").output().expect("cig explain");
    let code_re = regex::Regex::new(r"(?m)^\s+(E\d{3,4})\s").expect("a literal pattern");
    let codes: Vec<String> = code_re
        .captures_iter(&String::from_utf8_lossy(&index.stdout))
        .map(|c| c[1].to_string())
        .collect();
    assert!(
        codes.len() >= 100,
        "cig explain listed {} codes",
        codes.len()
    );
    for mode in [&[][..], &["--plain"][..], &["--json"][..]] {
        let mut differ = Vec::new();
        for code in &codes {
            let mut a = Command::new(&tools.cig);
            quiet(&mut a);
            let a = a
                .arg("explain")
                .args(mode)
                .arg(code)
                .output()
                .expect("cig explain");
            let mut b = Command::new(&prog);
            quiet(&mut b);
            let b = b
                .args(mode)
                .args(["--explain", code])
                .output()
                .expect("the program");
            if a.status.code() != b.status.code() || a.stdout != b.stdout || a.stderr != b.stderr {
                differ.push(code.clone());
            }
        }
        let name = format!(
            "explain pages ({} codes{})",
            codes.len(),
            mode.first().map(|m| format!(", {m}")).unwrap_or_default()
        );
        report(tally, &name, differ.is_empty(), || {
            format!("a program's --explain differs from cig explain for {differ:?}")
        });
    }
}

fn report(tally: &mut Tally, name: &str, same: bool, why: impl FnOnce() -> String) {
    if same {
        tally.passed += 1;
        tally.say(&format!("same     {name}"));
    } else {
        tally.say(&format!("DIFFERS  {name}\n{}", why()));
        tally.failed.push(name.to_string());
    }
}

/// Whether one of this suite's builds failed because the compiler could
/// not write its program (E1004), noted in the tally when so. The suite
/// chooses where a build writes, a folder it made a moment before, so no
/// script can cause that: the machine failed (a failing or full disk, a
/// file something else holds) or the suite did. One night a hosted
/// runner's disk gave input/output errors for 223 programs in a row; each
/// was reported as a difference and shrunk, most of them to nothing. Such
/// a case is not compared, and the run ends with a status of its own.
fn unwritten(tally: &mut Tally, case: &Case, built: &Outcome) -> bool {
    if built.code == Some(0) {
        return false;
    }
    let Some(line) = built
        .stderr
        .lines()
        .find(|l| l.contains("E1004") && l.contains("cannot write"))
    else {
        return false;
    };
    tally
        .unwritten
        .push(format!("{} ({})", case.script, line.trim()));
    true
}

/// The suite's own check, before it compares anything, that [`unwritten`]
/// still knows the compiler's words for a build that cannot write: a build
/// into a folder that is a file, which fails the same way on every system.
/// Without it, a change to that message would quietly turn a failing disk
/// back into a night of differences that are not there.
fn knows_an_unwritten_build(tools: &Tools) {
    let sb = tempfile::tempdir().expect("tempdir");
    let script = sb.path().join("x.cig");
    std::fs::write(&script, "exhale 1\n").expect("the script");
    let in_the_way = sb.path().join("a-file");
    std::fs::write(&in_the_way, "").expect("the file in the way");
    let mut c = Command::new(&tools.cc);
    c.arg("build")
        .arg(&script)
        .arg("-o")
        .arg(in_the_way.join("x"))
        .env("HOME", sb.path().join("h"))
        .env("CIGSCRIPT_HOME", sb.path().join("home"))
        .env("NO_COLOR", "1")
        .env("CIG_DOCTOR", "0")
        .env("CIG_SEAL_KEY", "file")
        .env("CIG_REPORTS", "never")
        .env("CIG_INTERNAL_TRACKER_DIR", sb.path().join("tracker"))
        .env("CIGCOMPILE_RUNTIME", &tools.cig)
        .env("CIGCOMPILE_OFFLINE", "1")
        .env_remove("CI")
        .stdin(Stdio::null());
    let built = run(&mut c);
    let case = Case {
        script: "the suite's own check".to_string(),
        ..Case::default()
    };
    assert!(
        unwritten(&mut Tally::default(), &case, &built),
        "the suite does not know this as a build that could not write: {built:?}"
    );
}

/// How long a command may run.
const LIMIT: Duration = Duration::from_secs(180);

/// How many commands this run has stopped at the limit.
static STOPPED: AtomicUsize = AtomicUsize::new(0);

/// The outcome of a command stopped at the limit: code -9, and a last
/// line on stderr that says so and carries its number in this run. No
/// two such lines are alike and no command writes one, so a stopped
/// command differs from everything it is compared with, another
/// stopped command too (on a machine too busy both sides of a row can
/// be stopped, and two bare -9s would be `same`), and the row's detail
/// shows the line.
fn stopped_at_the_limit(stdout: String, mut stderr: String) -> Outcome {
    let nth = STOPPED.fetch_add(1, Ordering::Relaxed) + 1;
    if !stderr.is_empty() && !stderr.ends_with('\n') {
        stderr.push('\n');
    }
    stderr.push_str(&format!(
        "differential: this command still ran at the limit of {} seconds and was stopped (stop {nth} of this run)\n",
        LIMIT.as_secs()
    ));
    Outcome {
        code: Some(-9),
        stdout,
        stderr,
    }
}

/// The suite's own check, before it compares anything, that what
/// [`stopped_at_the_limit`] adds comes through everything an outcome is
/// compared after ([`canon`], as the interpreter's and as a program's,
/// with and without `--json`; [`normal`]), and that two stopped
/// commands with the same output still differ.
fn knows_a_stopped_command() {
    let before = STOPPED.load(Ordering::Relaxed);
    let stop = || stopped_at_the_limit("out\n".to_string(), "warning[W1]: w\n  at 1\n".to_string());
    let (a, b) = (stop(), stop());
    let said = a.stderr.lines().last().unwrap_or_default();
    for (interpreter, json) in [(false, false), (false, true), (true, false), (true, true)] {
        let ca = canon(std::slice::from_ref(&a), interpreter, json);
        let cb = canon(std::slice::from_ref(&b), interpreter, json);
        assert!(
            ca[0].stderr.contains(said),
            "the line of a command stopped at the limit does not come through: {ca:?}"
        );
        assert_ne!(ca, cb, "two commands stopped at the limit compare equal");
    }
    assert_ne!(normal(&a.stderr), normal(&b.stderr));
    // The two made here are not commands of this run.
    STOPPED.store(before, Ordering::Relaxed);
}

/// Run with a time limit; the outcome, or the limit said as one.
///
/// `run` is back as soon as the command has ended, and sleeps on no
/// clock while it runs: a command's streams end when it does, each
/// reader says so, and `run` waits for the two of them or the limit.
/// Then the command has ended, or is about to, and its status is
/// collected. A command that closed its streams and kept running is
/// waited for in steps that grow from 50 microseconds to 5 ms, and one
/// still running at the limit is killed, as before. When something the
/// command started holds a stream open after it, the command's own
/// status stands and its output is read to the end, as before.
fn run(c: &mut Command) -> Outcome {
    let started = Instant::now();
    let mut child = c
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the command");
    let out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    let (err_ended, ended) = std::sync::mpsc::channel::<()>();
    let out_ended = err_ended.clone();
    let read = |p: Option<std::process::ChildStdout>| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            if let Some(mut p) = p {
                use std::io::Read;
                let _ = p.read_to_end(&mut b);
            }
            let _ = out_ended.send(());
            b
        })
    };
    let out_t = read(out_pipe);
    let err_t = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(mut p) = err_pipe {
            use std::io::Read;
            let _ = p.read_to_end(&mut b);
        }
        let _ = err_ended.send(());
        b
    });
    // Both streams ended, or the limit came first.
    for _ in 0..2 {
        if ended
            .recv_timeout(LIMIT.saturating_sub(started.elapsed()))
            .is_err()
        {
            break;
        }
    }
    // The status is asked for before the limit is looked at: a command
    // that ended in time has its own, whatever still holds its streams.
    let mut step = Duration::from_micros(50);
    let code = loop {
        if let Some(s) = child.try_wait().expect("wait") {
            break Some(s.code());
        }
        if started.elapsed() >= LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(step);
        step = (step * 2).min(Duration::from_millis(5));
    };
    let stdout = String::from_utf8_lossy(&out_t.join().unwrap()).to_string();
    let stderr = String::from_utf8_lossy(&err_t.join().unwrap()).to_string();
    match code {
        Some(code) => Outcome {
            code,
            stdout,
            stderr,
        },
        None => stopped_at_the_limit(stdout, stderr),
    }
}

/// The outcomes with what may differ made the same: run ids, times,
/// durations; and, for the interpreter, its leading check warnings (a
/// program shows them when it is compiled, not on every start).
fn canon(outs: &[Outcome], interpreter: bool, json: bool) -> Vec<Outcome> {
    let records = |t: String| if json { json_normal(&t) } else { t };
    outs.iter()
        .map(|o| Outcome {
            code: o.code,
            stdout: records(normal(&o.stdout)),
            stderr: records(if interpreter {
                without_warnings(&normal(&o.stderr))
            } else {
                normal(&o.stderr)
            }),
        })
        .collect()
}

/// `--json` output, line by line, line ends kept. Only cig's own run
/// records are read: a line that is an object holding a `run` object. Any
/// other line, a script's own JSON included, is compared as it is. In a
/// record, what each process has its own of goes (`pid`, `pid_started`,
/// and `journal_head`, a hash chain over times), and a program's record is
/// read as the interpreter's.
fn json_normal(s: &str) -> String {
    s.split_inclusive('\n')
        .map(|l| {
            let body = l.trim_end_matches('\n');
            match serde_json::from_str::<serde_json::Value>(body) {
                Ok(mut v) if v.get("run").is_some_and(|r| r.is_object()) => {
                    if let Some(run) = v.get_mut("run") {
                        drop_own(run);
                        as_interpreted(run);
                    }
                    format!("{v}{}", &l[body.len()..])
                }
                _ => l.to_string(),
            }
        })
        .collect()
}

/// A run record's fields that each process has its own of. `engine` is
/// one: which engine ran is the side's own, and [`engines`] reads it.
fn drop_own(run: &mut serde_json::Value) {
    if let Some(m) = run.as_object_mut() {
        for k in ["pid", "pid_started", "journal_head", "engine"] {
            m.remove(k);
        }
    }
}

/// The engine each run's record names, in the order the runs were made:
/// `tree`, `vm`, or what the record holds when it is neither.
fn engines(home: &Path, order: &[String]) -> Vec<String> {
    order
        .iter()
        .filter_map(|name| {
            std::fs::read_to_string(home.join("runs").join(name).join("run.json")).ok()
        })
        .filter_map(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .map(|record| match record["engine"]["engine"].as_str() {
            Some(engine) => engine.to_string(),
            None => record["engine"].to_string(),
        })
        .collect()
}

/// A program's run record names the program as its `script` and carries
/// `program`. It is read as the interpreter's when that name is the
/// program's and its sha256 and cig are the run's: `program` goes and
/// `program.file` becomes `script`, so the file name is compared with the
/// interpreter's. A mismatch is left in place, and differs.
fn as_interpreted(run: &mut serde_json::Value) {
    let Some(run) = run.as_object_mut() else {
        return;
    };
    let file = run.get("program").and_then(|p| {
        let same = p.get("name") == run.get("script")
            && p.get("sha256") == run.get("script_sha256")
            && p.get("cig") == run.get("version");
        if same {
            p.get("file").cloned()
        } else {
            None
        }
    });
    if let Some(f) = file {
        run.remove("program");
        run.insert("script".to_string(), f);
    }
}

/// What the runs left in cig's home, in the order they ran (`order`, the
/// run folders as the steps made them): each run's record, every journal
/// line and the after-state, without what is a process's own (ids, times,
/// pids, the hash chain; folder fingerprints masked), its snapshots and
/// its packed before-states by content, and the names of everything in its
/// folder. A dry run leaves no
/// run folder, so for dry runs this compares nothing.
fn journals(home: &Path, order: &[String]) -> String {
    let read = |p: PathBuf| {
        std::fs::read_to_string(p)
            .ok()
            .map(|t| t.replace("\r\n", "\n"))
    };
    let parse = |t: &str| serde_json::from_str::<serde_json::Value>(t).ok();
    let without = |mut v: serde_json::Value, keys: &[&str]| {
        if let Some(m) = v.as_object_mut() {
            for k in keys {
                m.remove(*k);
            }
        }
        // A folder's fingerprint hashes its entries' times (it is how
        // unburn sees newer work), and each side's tree is laid out afresh.
        // A file's sha256 is of its raw bytes, and a file can carry the time
        // it was written (a report's timestamp). Both values are masked and
        // their presence still compared; the contents are compared in the
        // tree and the snapshots, where such times are normalized.
        mask_everywhere(&mut v, "fingerprint");
        mask_everywhere(&mut v, "sha256");
        // A before-state's time is when a file the run wrote moments
        // earlier was written: a process's own, like the run's (found by
        // the random programs).
        mask_everywhere(&mut v, "mtime_ns");
        // A small before-state is a record of a pack since cig 1.22.0, and
        // a pack is named by a random id: a process's own, like a run's.
        // The path is compared up to the pack; what the run packed is
        // compared by content below.
        mask_pack(&mut v);
        normal(&v.to_string())
    };
    let mut out = Vec::new();
    for name in order {
        let d = home.join("runs").join(name);
        let mut names: Vec<String> = std::fs::read_dir(&d)
            .map(|r| {
                r.flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        out.push(format!("run folder: {}", names.join(" ")));
        if let Some(mut v) = read(d.join("run.json")).and_then(|t| parse(&t)) {
            drop_own(&mut v);
            as_interpreted(&mut v);
            out.push(format!(
                "record: {}",
                without(v, &["id", "started", "finished"])
            ));
        }
        for l in read(d.join("journal.jsonl")).unwrap_or_default().lines() {
            match parse(l) {
                Some(v) => out.push(format!("journal: {}", without(v, &["run", "at", "prev"]))),
                None => out.push(format!("journal (not JSON): {l}")),
            }
        }
        if let Some(v) = read(d.join("after.json")).and_then(|t| parse(&t)) {
            out.push(format!("after: {}", without(v, &["recorded"])));
        }
        let snaps = tree(&d.join("snapshots"));
        if !snaps.is_empty() {
            out.push(format!("snapshots: {snaps}"));
        }
        let packed = packed(home, &d);
        if !packed.is_empty() {
            out.push(format!("packed: {packed}"));
        }
    }
    out.join("\n")
}

/// The pack in a `snapshot` path, `tin/packs/<two hex>/<32 hex>`, by either
/// separator: its random name becomes `<pack>`.
fn mask_pack(v: &mut serde_json::Value) {
    static PACK: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let pack = PACK.get_or_init(|| {
        regex::Regex::new(r"([/\\]tin[/\\]packs[/\\])[0-9a-f]{2}[/\\][0-9a-f]{32}$").unwrap()
    });
    match v {
        serde_json::Value::Object(m) => {
            if let Some(serde_json::Value::String(s)) = m.get_mut("snapshot") {
                *s = pack.replace(s, "${1}<pack>").to_string();
            }
            m.values_mut().for_each(mask_pack);
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(mask_pack),
        _ => {}
    }
}

/// The before-states a run packed, in the order it wrote them: each
/// record's length and the hash of its bytes, taken as `tree` takes a
/// file's. The run lists its packs by id in `tin.packs`; a pack is read
/// with cig's own reader, which checks every record against its name.
fn packed(home: &Path, run: &Path) -> String {
    use cigscript::burn::tinpack;
    let Ok(listed) = std::fs::read_to_string(run.join(tinpack::LISTED)) else {
        return String::new();
    };
    let mut out = Vec::new();
    for id in listed.lines().map(str::trim).filter(|l| l.len() > 2) {
        let path = home.join("tin").join("packs").join(&id[..2]).join(id);
        // A run lists a pack as it makes it: one that is not where this
        // looks means the suite reads the tin wrongly, and comparing
        // nothing on both sides would pass.
        let bytes = std::fs::read(&path).unwrap_or_else(|e| {
            panic!(
                "{} lists the pack {id}, and {} does not read: {e}",
                run.display(),
                path.display()
            )
        });
        match tinpack::walk(&bytes) {
            Ok((entries, end)) => {
                for e in &entries {
                    match tinpack::object_of(&bytes, e) {
                        Ok(object) => out.push(format!("{} {}", object.len(), text_sha(object))),
                        Err(err) => out.push(format!("a record that does not read: {err}")),
                    }
                }
                if end != tinpack::End::Clean {
                    out.push(format!("the pack ends {end:?}"));
                }
            }
            Err(err) => out.push(format!("not a pack: {err}")),
        }
    }
    out.join("; ")
}

/// The first 12 hex of a file's hash. Text is hashed as the streams are
/// compared: a timestamp or a run id written into a file (a report's
/// `generated`) is not a difference between the interpreter and the
/// program.
fn text_sha(bytes: Vec<u8>) -> String {
    let sha = match String::from_utf8(bytes) {
        Ok(t) => hex::encode(Sha256::digest(normal(&t).as_bytes())),
        Err(e) => hex::encode(Sha256::digest(e.as_bytes())),
    };
    sha[..12].to_string()
}

fn mask_everywhere(v: &mut serde_json::Value, key: &str) {
    match v {
        serde_json::Value::Object(m) => {
            if let Some(x) = m.get_mut(key) {
                *x = serde_json::Value::String(format!("<{key}>"));
            }
            m.values_mut().for_each(|x| mask_everywhere(x, key));
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(|x| mask_everywhere(x, key)),
        _ => {}
    }
}

/// The run folders in cig's home, by name; a step's new ones are those
/// not seen after the step before it.
fn run_folders(home: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(home.join("runs"))
        .map(|d| {
            d.flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn as_cigar() -> bool {
    static AS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AS.get_or_init(|| std::env::var("DIFF_AS").is_ok_and(|v| v == "cigar"))
}

fn normal(s: &str) -> String {
    let rules = [
        (r"\d{8}T\d{6}-[0-9a-f]{6}", "<run>"),
        (
            r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)?",
            "<time>",
        ),
        (r"\b\d+ ms\b", "<n> ms"),
    ];
    let mut out = s.replace("\r\n", "\n");
    if as_cigar() {
        // The same script under its other name.
        out = out.replace(".cigar", ".cig");
    }
    for (re, to) in rules {
        out = regex::Regex::new(re)
            .unwrap()
            .replace_all(&out, to)
            .to_string();
    }
    out
}

fn without_warnings(s: &str) -> String {
    let mut lines = s.lines().peekable();
    while let Some(l) = lines.peek() {
        if !l.starts_with("warning[") {
            break;
        }
        lines.next();
        while lines
            .peek()
            .is_some_and(|n| n.is_empty() || n.starts_with(' '))
        {
            lines.next();
        }
    }
    let rest: Vec<&str> = lines.collect();
    let mut joined = rest.join("\n");
    if s.ends_with('\n') && !joined.is_empty() {
        joined.push('\n');
    }
    joined
}

/// The work tree, as one line per entry: path, and for a file its sha256
/// (and its mode on Unix). `.git` and cig's own state are left out.
fn tree(root: &Path) -> String {
    let mut lines = Vec::new();
    walk(root, root, &mut lines);
    lines.sort();
    lines.join("; ")
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let rel = p
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if rel == ".git" || rel == ".cigscript" || rel == ".config" {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.is_dir() {
            out.push(format!("{rel}/"));
            walk(root, &p, out);
        } else {
            let sha = std::fs::read(&p).map(text_sha).unwrap_or_default();
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                format!(" {:o}", meta.permissions().mode() & 0o777)
            };
            #[cfg(not(unix))]
            let mode = String::new();
            out.push(format!("{rel} {sha}{mode}"));
        }
    }
}

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(format!("{program}{}", std::env::consts::EXE_SUFFIX)))
        .find(|p| p.is_file())
}
