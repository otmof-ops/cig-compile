// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! `cigcompile bench` (#14, #30): the benchmark set, each program built, then
//! run interpreted (`cig run`) and compiled, from fresh folders.
//!
//! - **Output first.** A benchmark whose output is not its `.expect` file is
//!   WRONG and gets no time: a fast wrong answer is a bug, not a result.
//! - **Statistics, not one number.** After a warm-up run, each side runs until
//!   it has `--runs` samples or three seconds have passed; the report gives
//!   the median, p10, p90 and the coefficient of variation, and a CV over 5%
//!   is `noisy`.
//! - **References.** `--ref` runs the Python, Node and Rust versions in
//!   `bench/ref` beside them, where those tools are installed, and gives the
//!   ratios.
//! - **The conditions are said:** the CPU, cores, kernel and governor, the
//!   versions, `CIG_SEAL_KEY` and the runtime's sha256.
//!
//! Each program is built with no `--stage`, as a user builds one, and the
//! table says the stage each is. A budget nothing meets yet is said as "not
//! yet", never as passed.

use crate::autogate;
use crate::benchgate;
use crate::build::exit;
use crate::runtime::Runtime;
use cigscript::cli::Ctx;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A benchmark: its script, what it must print, and what it stresses.
/// `expect5x` is the output at scale 5 (`args[0] = "5"`); when it is `Some`
/// the harness times a second pass at that size, and the slope between the
/// two is reported as compute time, apart from start-up. `args` are what
/// the script is given (after `--` for `cig run`, as the program's own
/// arguments when compiled).
pub struct Bench {
    pub name: &'static str,
    pub source: &'static str,
    pub expect: &'static str,
    pub expect5x: Option<&'static str>,
    pub args: &'static [&'static str],
    pub stresses: &'static str,
}

macro_rules! bench {
    ($name:literal, $stresses:literal) => {
        Bench {
            name: $name,
            source: include_str!(concat!("../bench/", $name, ".cig")),
            expect: include_str!(concat!("../bench/", $name, ".expect")),
            expect5x: None,
            args: &[],
            stresses: $stresses,
        }
    };
    ($name:literal, $stresses:literal, from $path:literal, args $args:expr) => {
        Bench {
            name: $name,
            source: include_str!($path),
            expect: include_str!(concat!("../bench/", $name, ".expect")),
            expect5x: None,
            args: $args,
            stresses: $stresses,
        }
    };
    ($name:literal, $stresses:literal, scaled) => {
        Bench {
            name: $name,
            source: include_str!(concat!("../bench/", $name, ".cig")),
            expect: include_str!(concat!("../bench/", $name, ".expect")),
            expect5x: Some(include_str!(concat!("../bench/", $name, ".expect5x"))),
            args: &[],
            stresses: $stresses,
        }
    };
}

/// The set: what #2 names (file walking, CSV, JSON, string building, a tight
/// numeric loop, a big burn), and the classic benchmarks #30 adds. A `scaled`
/// benchmark reads `args[0]` as a size and is run at 1x and 5x, so the
/// compute slope is reported apart from the fixed start-up.
pub const SET: &[Bench] = &[
    bench!("hello", "start-up"),
    bench!("loop", "integer arithmetic in a counted loop"),
    bench!("fib", "calls and returns: fib(25)"),
    bench!("strings", "string building"),
    bench!("maps", "map reads and writes"),
    bench!("lists", "list building and reads"),
    bench!("json", "JSON encode and decode"),
    bench!("csv", "CSV parsing"),
    bench!("files", "walking a tree of files"),
    bench!("burn-big", "a 1,000-write burn and its journal"),
    bench!("nbody", "float arithmetic, map fields"),
    bench!("trees", "allocation and recursion"),
    bench!("spectral", "nested float loops and calls"),
    bench!("mandel", "a float loop with an early exit"),
    bench!("fannkuch", "list index reads, writes and swaps"),
    bench!("closures", "closures made and called"),
    bench!("dispatch", "lambdas kept in a map, called by key"),
    bench!("sieve", "a 300k-element list of booleans"),
    bench!("words", "split, map counting, string compare"),
    bench!("regex-ish", "string find, replace and split", scaled),
    bench!(
        "json-deep",
        "a six-level nested document, parse and walk",
        scaled
    ),
    bench!("strbuild", "s += piece, the quadratic trap", scaled),
    bench!("richards", "a priority scheduler of tasks", scaled),
    bench!("deltablue", "a constraint chain, method-heavy", scaled),
    bench!(
        "burn-mixed",
        "200 small burns of five writes each at 5x",
        scaled
    ),
    bench!(
        "orchestrate",
        "cig-orchestrator's own 12.5k-line orchestrate.cig: help",
        from "../tests/corpus/cig-orchestrator/orchestrate.cig",
        args &["help"]
    ),
    bench!("startup-0", "start-up, no stdlib module touched"),
    bench!("startup-1", "start-up, one stdlib module"),
    bench!("startup-10", "start-up, ten stdlib modules"),
];

/// The reference versions (`--ref`): language, file extension, source.
const REFS: &[(&str, &str, &str)] = &[
    ("hello", "py", include_str!("../bench/ref/hello.py")),
    ("hello", "js", include_str!("../bench/ref/hello.js")),
    ("hello", "rs", include_str!("../bench/ref/hello.rs")),
    ("loop", "py", include_str!("../bench/ref/loop.py")),
    ("loop", "js", include_str!("../bench/ref/loop.js")),
    ("loop", "rs", include_str!("../bench/ref/loop.rs")),
    ("fib", "py", include_str!("../bench/ref/fib.py")),
    ("fib", "js", include_str!("../bench/ref/fib.js")),
    ("fib", "rs", include_str!("../bench/ref/fib.rs")),
    ("nbody", "py", include_str!("../bench/ref/nbody.py")),
    ("nbody", "js", include_str!("../bench/ref/nbody.js")),
    ("nbody", "rs", include_str!("../bench/ref/nbody.rs")),
    ("trees", "py", include_str!("../bench/ref/trees.py")),
    ("trees", "js", include_str!("../bench/ref/trees.js")),
    ("spectral", "py", include_str!("../bench/ref/spectral.py")),
    ("spectral", "js", include_str!("../bench/ref/spectral.js")),
    ("mandel", "py", include_str!("../bench/ref/mandel.py")),
    ("mandel", "js", include_str!("../bench/ref/mandel.js")),
    ("mandel", "rs", include_str!("../bench/ref/mandel.rs")),
    ("fannkuch", "py", include_str!("../bench/ref/fannkuch.py")),
    ("fannkuch", "js", include_str!("../bench/ref/fannkuch.js")),
    ("closures", "py", include_str!("../bench/ref/closures.py")),
    ("closures", "js", include_str!("../bench/ref/closures.js")),
    ("dispatch", "py", include_str!("../bench/ref/dispatch.py")),
    ("dispatch", "js", include_str!("../bench/ref/dispatch.js")),
    ("sieve", "py", include_str!("../bench/ref/sieve.py")),
    ("sieve", "js", include_str!("../bench/ref/sieve.js")),
    ("sieve", "rs", include_str!("../bench/ref/sieve.rs")),
    ("words", "py", include_str!("../bench/ref/words.py")),
    ("words", "js", include_str!("../bench/ref/words.js")),
    ("regex-ish", "py", include_str!("../bench/ref/regex-ish.py")),
    ("regex-ish", "js", include_str!("../bench/ref/regex-ish.js")),
    ("json-deep", "py", include_str!("../bench/ref/json-deep.py")),
    ("json-deep", "js", include_str!("../bench/ref/json-deep.js")),
    ("strbuild", "py", include_str!("../bench/ref/strbuild.py")),
    ("strbuild", "js", include_str!("../bench/ref/strbuild.js")),
    ("strbuild", "rs", include_str!("../bench/ref/strbuild.rs")),
    ("richards", "py", include_str!("../bench/ref/richards.py")),
    ("richards", "js", include_str!("../bench/ref/richards.js")),
    ("deltablue", "py", include_str!("../bench/ref/deltablue.py")),
    ("deltablue", "js", include_str!("../bench/ref/deltablue.js")),
    ("startup-0", "py", include_str!("../bench/ref/startup-0.py")),
    ("startup-0", "js", include_str!("../bench/ref/startup-0.js")),
    ("startup-0", "rs", include_str!("../bench/ref/startup-0.rs")),
    ("startup-1", "py", include_str!("../bench/ref/startup-1.py")),
    ("startup-1", "js", include_str!("../bench/ref/startup-1.js")),
    (
        "startup-10",
        "py",
        include_str!("../bench/ref/startup-10.py"),
    ),
    (
        "startup-10",
        "js",
        include_str!("../bench/ref/startup-10.js"),
    ),
];

/// The languages `--ref` runs, as their columns are headed.
const LANGS: &[(&str, &str)] = &[("py", "Python"), ("js", "Node"), ("rs", "Rust")];

/// How a run was asked for.
pub struct Opts<'a> {
    /// The most samples per side.
    pub runs: usize,
    /// Exit 1 when a budget that applies to this stage is missed.
    pub budgets: bool,
    /// Also time a full build of this script.
    pub orchestrate: Option<&'a Path>,
    /// Run the reference versions too.
    pub refs: bool,
    /// A Markdown table, for a pull request comment.
    pub markdown: bool,
    /// Benchmarks from this folder (`<name>.cig` and `<name>.expect`)
    /// instead of the set.
    pub set: Option<&'a Path>,
    /// One user script to bench on its own: its expected output is what
    /// `cig run <script>` prints with no arguments. Overrides the set.
    pub script: Option<&'a Path>,
    /// A runtime built with `--features alloc-count`: one run of each
    /// benchmark under it gives the allocation counts.
    pub alloc: Option<&'a Path>,
    /// Count the instructions each side executes, under this valgrind.
    pub count: Option<&'a Path>,
    /// Only these benchmarks of the set (the pull request job's fast set).
    pub only: &'a [String],
    /// `main`'s saved results to gate against (`--against`).
    pub against: &'a [PathBuf],
}

/// How long one side may take, unless it has not got three samples yet.
const PER_SIDE: Duration = Duration::from_secs(3);
/// A coefficient of variation over this is noisy, and not gated.
const NOISY_CV: f64 = 0.05;

/// One side's samples, summarised.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub median: f64,
    pub p10: f64,
    pub p90: f64,
    pub cv: f64,
    pub samples: usize,
    /// Peak resident set of the largest sample, in bytes, where the system
    /// says it.
    pub rss: Option<u64>,
    /// What it touched, in bytes: its peak from one more run with
    /// transparent huge pages off (`touched_memory`), where the system can
    /// say it. The pages of files it had mapped are in it, its own
    /// program's among them.
    pub touched: Option<u64>,
    /// What it held of its own in that run, in bytes: the peak less the
    /// pages of files (`Memory::own`). The memory gate holds a benchmark
    /// to this.
    pub own: Option<u64>,
    /// Every sample, in ms, for the gates' Mann-Whitney test (#30).
    pub raw: Vec<f64>,
}

impl Stats {
    pub fn of(ms: &[f64], rss: Option<u64>) -> Stats {
        if ms.is_empty() {
            return Stats::default();
        }
        let mut v = ms.to_vec();
        v.sort_by(|a, b| a.total_cmp(b));
        let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64;
        Stats {
            median: at(0.5),
            p10: at(0.1),
            p90: at(0.9),
            cv: if mean > 0.0 { var.sqrt() / mean } else { 0.0 },
            samples: v.len(),
            rss,
            touched: None,
            own: None,
            raw: ms.to_vec(),
        }
    }

    /// These statistics with what the side touched, and how much of that
    /// was its own.
    pub fn touching(mut self, touched: Option<u64>, own: Option<u64>) -> Stats {
        self.touched = touched;
        self.own = own;
        self
    }

    pub fn noisy(&self) -> bool {
        self.cv > NOISY_CV
    }
}

/// What happened to one implementation of one benchmark.
#[derive(Clone, Debug)]
pub enum Side {
    /// Its output was right; these are its times.
    Timed(Stats),
    /// Its output was not the `.expect` file's.
    Wrong(String),
    /// It did not run (a failed build, or the tool is not installed).
    Absent(String),
}

impl Side {
    fn stats(&self) -> Option<&Stats> {
        match self {
            Side::Timed(s) => Some(s),
            _ => None,
        }
    }
}

struct Row {
    name: String,
    /// The stage the build made of it, from the program's own record;
    /// `None` when it did not build.
    stage: Option<cigscript::program::Stage>,
    build_ms: f64,
    bytes: u64,
    interpreted: Side,
    compiled: Side,
    /// The 5x pass, where the benchmark declared one (`expect5x`).
    interpreted_5x: Option<Side>,
    compiled_5x: Option<Side>,
    refs: Vec<(&'static str, Side)>,
    refs_5x: Vec<(&'static str, Side)>,
    /// What the interpreted and the compiled side ask of the allocator, by
    /// one run of each under the counting runtime (`--alloc`).
    allocs: [Option<Asked>; 2],
    /// The instructions the interpreted and the compiled side execute
    /// (`--count`).
    work: [Option<u64>; 2],
    /// What the compiled program's memory was when it ended
    /// (`memory_at_exit`): taken for the benchmark the memory budget is
    /// held to, `None` for the rest and where the system does not say.
    compiled_memory: Option<Memory>,
}

/// One benchmark the harness measures: its source, its 1x expected output,
/// and the 5x expected output when the script takes a size argument.
struct Loaded {
    name: String,
    source: String,
    expect: String,
    expect5x: Option<String>,
    args: Vec<String>,
}

/// The benchmarks a run measures: the set, a folder's, or one user
/// script. A user script's expected output is what `cig run <script>`
/// prints with no arguments: a single trip through the interpreter that
/// pins what every later sample is compared to.
fn benchmarks(
    runtime: &Runtime,
    set: Option<&Path>,
    script: Option<&Path>,
) -> Result<Vec<Loaded>, String> {
    if let Some(path) = script {
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            return Err(format!("{} has no .cig stem", path.display()));
        }
        let source =
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let expect = cig_run_output(runtime, path, &source)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok(vec![Loaded {
            name,
            source,
            expect,
            expect5x: None,
            args: Vec::new(),
        }]);
    }
    let Some(dir) = set else {
        return Ok(the_set());
    };
    let mut out = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut names: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cig"))
        .collect();
    names.sort();
    for script in names {
        let name = script
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let source = std::fs::read_to_string(&script).map_err(|e| format!("{name}: {e}"))?;
        let expect = std::fs::read_to_string(script.with_extension("expect"))
            .map_err(|_| format!("{name}: no {name}.expect beside it"))?;
        let expect5x = std::fs::read_to_string(script.with_extension("expect5x")).ok();
        out.push(Loaded {
            name,
            source,
            expect,
            expect5x,
            args: Vec::new(),
        });
    }
    Ok(out)
}

/// The set this cigcompile carries.
fn the_set() -> Vec<Loaded> {
    SET.iter()
        .map(|b| Loaded {
            name: b.name.to_string(),
            source: b.source.to_string(),
            expect: b.expect.to_string(),
            expect5x: b.expect5x.map(|s| s.to_string()),
            args: b.args.iter().map(|a| a.to_string()).collect(),
        })
        .collect()
}

/// Run `cig run <script>` once and keep its stdout: the output every
/// later sample of this script is compared with. The script is placed
/// in a scratch folder with the name the user passed, so relative file
/// operations behave as if the script were run there.
fn cig_run_output(runtime: &Runtime, path: &Path, source: &str) -> Result<String, String> {
    let scratch = std::env::temp_dir().join(format!(
        "cigcompile-bench-expect-{}-{}",
        std::process::id(),
        path.file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    ));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).map_err(|e| format!("a scratch folder: {e}"))?;
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "script.cig".to_string());
    let placed = scratch.join(&file_name);
    std::fs::write(&placed, source).map_err(|e| format!("write {}: {e}", placed.display()))?;
    let mut c = Command::new(&runtime.path);
    c.current_dir(&scratch)
        .env("CIGSCRIPT_HOME", scratch.join("home"))
        .env("CIG_SEAL_KEY", "file")
        .env("CIG_ENGINE", "tree")
        .env("CIG_MAX_STEPS", "0")
        .env("CIG_REPORTS", "never")
        .env("CIG_DOCTOR", "0")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .args(["run", &file_name]);
    let m = measure(&mut c)?;
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(m.stdout)
}

pub fn bench(ctx: &Ctx, runtime: &Runtime, o: &Opts) -> i32 {
    let set = match benchmarks(runtime, o.set, o.script) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("bench: {e}");
            return exit::USAGE;
        }
    };
    let set: Vec<Loaded> = if o.only.is_empty() {
        set
    } else {
        for n in o.only {
            if !set.iter().any(|b| b.name == *n) {
                eprintln!("bench: --only {n}: no such benchmark");
                return exit::USAGE;
            }
        }
        set.into_iter()
            .filter(|b| o.only.contains(&b.name))
            .collect()
    };
    // Each program runs in a folder of its own, where a relative path names nothing.
    let alloc = match o.alloc.map(|p| (p, std::fs::canonicalize(p))) {
        None => None,
        Some((_, Ok(p))) => Some(p),
        Some((p, Err(e))) => {
            eprintln!("bench: --alloc {}: {e}", p.display());
            return exit::USAGE;
        }
    };
    let me = std::env::current_exe().expect("this program's path");
    let root = std::env::temp_dir().join(format!("cigcompile-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let env = |c: &mut Command| {
        c.env("CIGSCRIPT_HOME", root.join("home"))
            .env("CIGCOMPILE_RUNTIME", &runtime.path)
            .env("CIG_SEAL_KEY", "file")
            .env("CIG_ENGINE", "tree")
            .env("CIG_MAX_STEPS", "0")
            .env("CIG_REPORTS", "never")
            .env("CIG_DOCTOR", "0")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null());
    };
    let tools = if o.refs {
        RefTools::find(&root)
    } else {
        RefTools::default()
    };
    let mut rows = Vec::new();
    for Loaded {
        name,
        source,
        expect,
        expect5x,
        args,
    } in &set
    {
        let src = root.join("src");
        std::fs::create_dir_all(&src).expect("a temp folder");
        let script = src.join(format!("{name}.cig"));
        std::fs::write(&script, source).expect("write the script");
        let bin = root
            .join("bin")
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let mut c = Command::new(&me);
        env(&mut c);
        c.arg("build").arg(&script).arg("-o").arg(&bin);
        let built = measure(&mut c);
        let build_ms = built.as_ref().map(|m| m.ms).unwrap_or(f64::NAN);
        let bytes = std::fs::metadata(&bin).map(|m| m.len()).unwrap_or(0);
        let fresh = |side: &str, i: usize| {
            let work = root.join("work").join(format!("{name}-{side}-{i}"));
            std::fs::create_dir_all(&work).expect("a run folder");
            std::fs::write(work.join(format!("{name}.cig")), source).expect("the script");
            work
        };
        // The interpreter is given the size after `--`; the compiled
        // program takes it as `argv[1]`. Scale 1 passes nothing: a
        // benchmark that does not take a size argument is unchanged.
        let interpreted = sample(o.runs, expect, |i| {
            let mut c = Command::new(&runtime.path);
            env(&mut c);
            c.current_dir(fresh("i", i))
                .args(["run", &format!("{name}.cig")]);
            if !args.is_empty() {
                c.arg("--").args(args);
            }
            c
        });
        let compiled = match &built {
            Err(e) => Side::Absent(format!("the build failed: {e}")),
            Ok(_) => sample(o.runs, expect, |i| {
                let mut c = Command::new(&bin);
                env(&mut c);
                c.current_dir(fresh("p", i)).args(args);
                c
            }),
        };
        let (interpreted_5x, compiled_5x) = match expect5x.as_deref() {
            None => (None, None),
            Some(e5) => {
                let five = sample(o.runs, e5, |i| {
                    let mut c = Command::new(&runtime.path);
                    env(&mut c);
                    c.current_dir(fresh("i5", i))
                        .args(["run", &format!("{name}.cig"), "--", "5"]);
                    c
                });
                let fivec = match &built {
                    Err(_) => Side::Absent("the build failed".into()),
                    Ok(_) => sample(o.runs, e5, |i| {
                        let mut c = Command::new(&bin);
                        env(&mut c);
                        c.current_dir(fresh("p5", i)).arg("5");
                        c
                    }),
                };
                (Some(five), Some(fivec))
            }
        };
        // The memory budget is held to a compiled hello (`budgets`): one
        // more run, not timed, read at its exit.
        let compiled_memory = if name == "hello" && built.is_ok() {
            let mut c = Command::new(&bin);
            env(&mut c);
            c.current_dir(fresh("pm", 0)).args(args);
            memory_at_exit(&mut c)
        } else {
            None
        };
        // What `cig` is given to run it.
        let mut run = vec!["run".to_string(), format!("{name}.cig")];
        if !args.is_empty() {
            run.push("--".to_string());
            run.extend(args.iter().cloned());
        }
        let allocs = match &alloc {
            None => [None, None],
            Some(rt) => {
                let counting = root
                    .join("bin")
                    .join(format!("{name}-counting{}", std::env::consts::EXE_SUFFIX));
                let mut c = Command::new(&me);
                env(&mut c);
                c.env("CIGCOMPILE_RUNTIME", rt)
                    .arg("build")
                    .arg(&script)
                    .arg("-o")
                    .arg(&counting);
                let made = measure(&mut c).is_ok();
                [
                    count_allocs(rt, &run, &env, fresh("ai", 0), expect),
                    made.then(|| count_allocs(&counting, args, &env, fresh("ap", 0), expect))
                        .flatten(),
                ]
            }
        };
        let work = match o.count {
            None => [None, None],
            Some(valgrind) => {
                let count = |program: &Path, side: &str, args: &[String]| {
                    count_work(valgrind, program, args, &env, &|i| fresh(side, i), expect)
                };
                [
                    count(&runtime.path, "ci", &run),
                    built.as_ref().ok().and_then(|_| count(&bin, "cp", args)),
                ]
            }
        };
        let refs: Vec<(&'static str, Side)> = LANGS
            .iter()
            .filter(|_| o.refs)
            .map(|(lang, _)| (*lang, tools.side(name, lang, o.runs, expect, 1)))
            .collect();
        let refs_5x: Vec<(&'static str, Side)> = match expect5x.as_deref() {
            Some(e5) if o.refs => LANGS
                .iter()
                .map(|(lang, _)| (*lang, tools.side(name, lang, o.runs, e5, 5)))
                .collect(),
            _ => Vec::new(),
        };
        rows.push(Row {
            name: name.clone(),
            stage: crate::build::stage_at(&bin),
            build_ms,
            bytes,
            interpreted,
            compiled,
            interpreted_5x,
            compiled_5x,
            refs,
            refs_5x,
            allocs,
            work,
            compiled_memory,
        });
    }
    // A rebuild of the first benchmark that changes nothing.
    let noop_ms = set.first().map(|Loaded { name, .. }| {
        let mut c = Command::new(&me);
        env(&mut c);
        c.arg("build")
            .arg(root.join(format!("src/{name}.cig")))
            .arg("-o")
            .arg(
                root.join("bin")
                    .join(format!("{name}{}", std::env::consts::EXE_SUFFIX)),
            );
        let times: Vec<f64> = (0..o.runs.max(3))
            .filter_map(|_| measure(&mut c).ok().map(|m| m.ms))
            .collect();
        Stats::of(&times, None).median
    });
    let orchestrate_ms = o.orchestrate.map(|p| {
        let mut c = Command::new(&me);
        env(&mut c);
        c.arg("build")
            .arg(p)
            .arg("-o")
            .arg(root.join("bin/orchestrate"));
        measure(&mut c).map(|m| m.ms).unwrap_or(f64::NAN)
    });
    let _ = std::fs::remove_dir_all(&root);

    let checks = budgets(&rows, noop_ms, orchestrate_ms, cigscript::VERSION);
    let wrong: Vec<&str> = rows
        .iter()
        .filter(|r| {
            let base = [&r.interpreted, &r.compiled]
                .into_iter()
                .chain(r.refs.iter().map(|(_, s)| s));
            let five = r
                .interpreted_5x
                .iter()
                .chain(r.compiled_5x.iter())
                .chain(r.refs_5x.iter().map(|(_, s)| s));
            base.chain(five).any(|s| matches!(s, Side::Wrong(_)))
                || matches!(r.compiled, Side::Absent(_))
        })
        .map(|r| r.name.as_str())
        .collect();
    let missed = checks.iter().filter(|c| c.3 && !c.4).count();
    let mut conditions = Conditions::here(runtime);
    if o.refs {
        conditions.refs = tools.versions();
    }
    if ctx.json {
        print_json(o, &rows, &checks, &conditions, runtime);
    } else if o.markdown {
        print_markdown(o, &rows, &checks, &conditions);
    } else {
        print_table(o, &rows, &checks, &conditions);
    }
    let mut gate_failed = false;
    if !o.against.is_empty() {
        let report = benchgate::Results::load(o.against).and_then(|base| {
            let mut cur = benchgate::Results::default();
            cur.add(&json_value(o, &rows, &checks, &conditions, runtime))?;
            Ok(benchgate::compare(&base, &cur))
        });
        match report {
            Ok(r) => gate_failed = print_gate(ctx.json, o.markdown, &r),
            Err(e) => {
                eprintln!("bench: --against: {e}");
                return exit::USAGE;
            }
        }
    }
    for r in &rows {
        for (what, s) in [("interpreted", &r.interpreted), ("compiled", &r.compiled)]
            .into_iter()
            .chain(r.refs.iter().map(|(l, s)| (*l, s)))
            .chain(
                r.interpreted_5x
                    .iter()
                    .map(|s| ("interpreted (5x)", s))
                    .chain(r.compiled_5x.iter().map(|s| ("compiled (5x)", s))),
            )
        {
            if let Side::Wrong(why) = s {
                eprintln!("bench: {} ({what}) is WRONG: {why}", r.name);
            }
        }
        if let Side::Absent(why) = &r.compiled {
            eprintln!("bench: {} (compiled): {why}", r.name);
        }
    }
    // A column of nothing but dashes looks like one that was looked at.
    let counted_nothing = alloc.is_some() && rows.iter().all(|r| r.allocs == [None, None]);
    if counted_nothing {
        eprintln!(
            "bench: --alloc: no benchmark left a count; is that runtime built with --features alloc-count?"
        );
    }
    if !wrong.is_empty() || (o.budgets && missed > 0) || gate_failed || counted_nothing {
        exit::DIFFERS
    } else {
        exit::OK
    }
}

/// What a program asked of the allocator: how many allocations, how many
/// bytes in all, and how many of those it had at one time. None of it moves
/// with where the blocks come to lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asked {
    count: u64,
    bytes: u64,
    /// Nothing from a counting runtime of before there was such a count.
    most: Option<u64>,
}

impl Asked {
    /// The file that the counting runtime writes.
    fn said(text: &str) -> Option<Asked> {
        let mut parts = text.split_whitespace().map(|w| w.parse::<u64>().ok());
        Some(Asked {
            count: parts.next()??,
            bytes: parts.next()??,
            most: parts.next().flatten(),
        })
    }

    fn json(self) -> serde_json::Value {
        serde_json::json!({"count": self.count, "bytes": self.bytes, "most": self.most})
    }
}

/// One run of `program` with `args`, which has the counting runtime in it: what
/// it asked of the allocator. The runtime writes that to `CIG_ALLOC_FILE` as it
/// exits; a run whose output is wrong, or a runtime that was not built with
/// `--features alloc-count`, gives nothing: never a zero.
fn count_allocs(
    program: &Path,
    args: &[String],
    env: &dyn Fn(&mut Command),
    work: PathBuf,
    expect: &str,
) -> Option<Asked> {
    let file = work.join("alloc-count.txt");
    let mut c = Command::new(program);
    env(&mut c);
    c.current_dir(&work).env("CIG_ALLOC_FILE", &file).args(args);
    let m = measure(&mut c).ok()?;
    if lines(&m.stdout) != lines(expect) {
        return None;
    }
    Asked::said(&std::fs::read_to_string(&file).ok()?)
}

/// How many runs `--count` counts, for the one in the middle.
const COUNTS: usize = 3;

/// The instructions `program` executes with `args`, as `valgrind` counts them:
/// the middle one of [`COUNTS`] runs, each from a fresh folder. Two counts of
/// one program differ a little, since where its hash maps put things is drawn
/// at each start. Nothing where a run's output is wrong, or where valgrind is
/// not there or cannot run the program: never a zero.
fn count_work(
    valgrind: &Path,
    program: &Path,
    args: &[String],
    env: &dyn Fn(&mut Command),
    fresh: &dyn Fn(usize) -> PathBuf,
    expect: &str,
) -> Option<u64> {
    let mut counts = Vec::new();
    for i in 0..COUNTS {
        let work = fresh(i);
        let log = work.join("instructions.txt");
        let mut to = std::ffi::OsString::from("--log-file=");
        to.push(&log);
        let mut c = Command::new(valgrind);
        env(&mut c);
        c.current_dir(&work)
            .args(["--tool=cachegrind", "--cache-sim=no"])
            .arg("--cachegrind-out-file=/dev/null")
            .arg(to)
            .arg(program)
            .args(args);
        let out = c.output().ok()?;
        if lines(&String::from_utf8_lossy(&out.stdout)) != lines(expect) {
            return None;
        }
        counts.push(instructions(&std::fs::read_to_string(&log).ok()?)?);
    }
    counts.sort_unstable();
    counts.get(COUNTS / 2).copied()
}

/// The count in what cachegrind says at the end: `==4242== I refs: 1,419,676`.
fn instructions(log: &str) -> Option<u64> {
    let (_, said) = log
        .lines()
        .find_map(|line| line.split_once("I refs:").or(line.split_once("I   refs:")))?;
    said.trim().replace(',', "").parse().ok()
}

/// Say what the regression gate found; true when it fails the run. The
/// table goes to stdout, or to stderr when stdout carries `--json`.
fn print_gate(json: bool, markdown: bool, r: &benchgate::Report) -> bool {
    let text = benchgate::render(r, markdown);
    let failures = r.failures();
    let verdict = if failures.is_empty() {
        "the regression gate passes".to_string()
    } else {
        format!("the regression gate FAILS:\n  {}", failures.join("\n  "))
    };
    if json {
        eprintln!("\n{text}\n{verdict}");
    } else {
        println!("\n{text}\n{verdict}");
    }
    !failures.is_empty()
}

/// `bench --current` and `bench --trend`: the gates over saved results,
/// with nothing run and no runtime looked for.
pub fn gate_only(
    ctx: &Ctx,
    trend: Option<&Path>,
    against: &[PathBuf],
    current: &[PathBuf],
    markdown: bool,
) -> i32 {
    if let Some(dir) = trend {
        return match benchgate::trend(dir) {
            Ok(t) => {
                println!("{}", benchgate::render_trend(&t));
                if t.failed() {
                    exit::DIFFERS
                } else {
                    exit::OK
                }
            }
            Err(e) => {
                eprintln!("bench: --trend: {e}");
                exit::USAGE
            }
        };
    }
    match (
        benchgate::Results::load(against),
        benchgate::Results::load(current),
    ) {
        (Ok(base), Ok(cur)) => {
            if print_gate(ctx.json, markdown, &benchgate::compare(&base, &cur)) {
                exit::DIFFERS
            } else {
                exit::OK
            }
        }
        (Err(e), _) => {
            eprintln!("bench: --against: {e}");
            exit::USAGE
        }
        (_, Err(e)) => {
            eprintln!("bench: --current: {e}");
            exit::USAGE
        }
    }
}

/// Output as it is compared: line endings as Unix writes them, so a
/// `.expect` file checked out with CRLF on Windows still says the same.
fn lines(s: &str) -> String {
    s.replace("\r\n", "\n")
}

/// A warm-up run whose output must be `expect`, then samples until `runs`
/// or [`PER_SIDE`] (at least three, when there is time for them).
fn sample(runs: usize, expect: &str, mut make: impl FnMut(usize) -> Command) -> Side {
    let expect = &lines(expect);
    match measure(&mut make(0)) {
        Err(e) => return Side::Wrong(e),
        Ok(m) if lines(&m.stdout) != *expect => {
            return Side::Wrong(format!(
                "printed {:?}, not {:?}",
                clip(&m.stdout),
                clip(expect)
            ))
        }
        Ok(_) => {}
    }
    let started = Instant::now();
    let mut ms = Vec::new();
    let mut rss: Option<u64> = None;
    for i in 1..=runs.max(1) {
        if ms.len() >= 3 && started.elapsed() > PER_SIDE {
            break;
        }
        match measure(&mut make(i)) {
            Ok(m) if lines(&m.stdout) == *expect => {
                ms.push(m.ms);
                rss = rss.max(m.rss);
            }
            Ok(m) => {
                return Side::Wrong(format!(
                    "run {i} printed {:?}, not {:?}",
                    clip(&m.stdout),
                    clip(expect)
                ))
            }
            Err(e) => return Side::Wrong(e),
        }
    }
    // The peak from one more run of its own (see `peak_rss`), each try in
    // a folder of its own; the timed runs' figure only where it has none.
    let peak = peak_rss(|n| make(runs.max(1) + 1 + n)).or(rss);
    // And what it touched, from one more (see `touched_memory`).
    let touched = touched_memory(&mut make(runs.max(1) + 3));
    Side::Timed(Stats::of(&ms, peak).touching(touched.map(|m| m.peak), touched.map(|m| m.own())))
}

fn clip(s: &str) -> String {
    let mut t: String = s.chars().take(60).collect();
    if s.chars().count() > 60 {
        t.push('…');
    }
    t
}

/// One run: its wall time from start to exit, its stdout, and its peak
/// resident set where the system says it.
struct Measured {
    ms: f64,
    stdout: String,
    rss: Option<u64>,
}

/// A command's peak resident set, from one more run that is not timed.
/// `make(0)` is that run, and `make(1)` a second one where the first could
/// not be read.
///
/// On Linux `wait4` cannot give it. A child made by `fork` has resident
/// what its parent holds of its own until it execs, and the kernel keeps
/// the old address space's high-water mark across the `exec`, so
/// `ru_maxrss` is at least what the bench holds when it starts the
/// program: on CI's tables the runtime's size plus about 3 MB, on two
/// machines and two runtimes. Every program under that read the same
/// figure (19.3 MB for a hello whose own peak is 11.3 MB). So the run is
/// traced just long enough to
/// read the program at its exit (`memory_at_exit`): `VmHWM` there is the
/// peak of the address space the program got at its `exec`, and nothing
/// of the bench's is in it.
///
/// Where a process cannot be traced by its parent the figure is `wait4`'s,
/// after the child has set its mark back to what it has resident (`5` to
/// `/proc/self/clear_refs`): that takes an earlier peak of the bench's out
/// of it and leaves in what the bench still holds. Off Linux it is
/// `wait4`'s figure for the run.
fn peak_rss(mut make: impl FnMut(usize) -> Command) -> Option<u64> {
    if let Some(m) = memory_at_exit(&mut make(0)) {
        return Some(m.peak);
    }
    peak_by_wait(&mut make(if cfg!(target_os = "linux") { 1 } else { 0 }))
}

/// What a command touched: its peak from one more run that is not timed,
/// with transparent huge pages off for the program.
///
/// A resident set is counted in the pages the kernel gave. A runtime that
/// asks for 2 MiB pages for its heap (cig does, past the heap's first
/// 8 MiB) has a block there resident 2 MiB at a time from its first byte,
/// so its resident set moves by whole pages with where its blocks happen
/// to land, not with how much it uses: on the hosted runner one script
/// read 13.7 MB of its own interpreted and 18.2 MB compiled on the same
/// runtime, and touched 6.8 and 6.6; between two runtimes a program read
/// 3.9 MB more and touched 0.6 MB less. With `PR_SET_THP_DISABLE` set
/// before its `exec` (the kernel keeps it across the `exec`, and cig's
/// runtime leaves a switch its parent set alone) every page is 4 KiB and
/// the peak is what the program touched; `rss` stays what a run on this
/// system really holds.
///
/// What it touched is still not what it holds of its own. Most of a small
/// program's peak is pages of its own file, and how many of those are
/// mapped is the kernel's choice, by how the file lies in the page cache:
/// one compiled hello, the same bytes, peaked at 12.8 MB as `build` wrote
/// it and at 6.0 MB written again 4 KiB at a time, with 0.5 MB of its own
/// both times, and on a runtime whose code is 0.6 MB larger the first
/// figure was 1.7 MB more and the second 0.3 MB less. So the reading
/// carries both: the peak, and `Memory::own`, the peak less the pages of
/// files, which is the figure a change in the compiler or the runtime
/// moves and the one the memory gate compares.
///
/// `None` where the program cannot be read at its exit (`memory_at_exit`),
/// where the kernel has no such switch, and off Linux.
fn touched_memory(c: &mut Command) -> Option<Memory> {
    read_at_exit(c, true)
}

/// The peak of [`touched_memory`].
#[cfg(all(test, target_os = "linux"))]
fn touched_peak(c: &mut Command) -> Option<u64> {
    touched_memory(c).map(|m| m.peak)
}

/// `wait4`'s peak for one run of a command, the child's mark set back on
/// Linux before its `exec` (see `peak_rss` for what that leaves in).
fn peak_by_wait(c: &mut Command) -> Option<u64> {
    c.stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: the closure runs in the forked child before `exec` and
        // makes only async-signal-safe calls (open, write, close) on a
        // constant path, touching no memory of the parent's.
        unsafe {
            c.pre_exec(|| {
                let fd = libc::open(c"/proc/self/clear_refs".as_ptr(), libc::O_WRONLY);
                if fd >= 0 {
                    libc::write(fd, b"5".as_ptr().cast(), 1);
                    libc::close(fd);
                }
                Ok(())
            });
        }
    }
    let mut child = c.spawn().ok()?;
    let (ok, _, rss) = wait(&mut child);
    if ok {
        rss
    } else {
        None
    }
}

/// What a process's memory was when it ended, in bytes, from its
/// `/proc/<pid>/status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Memory {
    /// `VmHWM`: the peak of its resident set.
    peak: u64,
    /// `RssAnon`: what it held of its own at the end.
    anon: u64,
    /// `RssFile` and `RssShmem`: mapped pages of files at the end, its
    /// program's among them.
    file: u64,
}

impl Memory {
    /// From the text of a `status` file. `None` unless it has `VmHWM`,
    /// `RssAnon` and `RssFile`, each in kB.
    #[cfg(any(target_os = "linux", test))]
    fn parse(status: &str) -> Option<Memory> {
        let kb = |key: &str| {
            status.lines().find_map(|l| {
                let rest = l.strip_prefix(key)?.strip_prefix(':')?;
                let n = rest.trim().strip_suffix("kB")?.trim();
                n.parse::<u64>().ok().map(|k| k * 1024)
            })
        };
        Some(Memory {
            peak: kb("VmHWM")?,
            anon: kb("RssAnon")?,
            file: kb("RssFile")? + kb("RssShmem").unwrap_or(0),
        })
    }

    /// The program's own memory: what it held of its own when it ended, or
    /// its peak less the pages of files it had mapped by then when that is
    /// more (a program that gave memory back before it ended). Never more
    /// than its true peak of its own while it unmaps no file: its mapped
    /// file pages only grow.
    fn own(&self) -> u64 {
        self.anon.max(self.peak.saturating_sub(self.file))
    }
}

/// What a command's memory was when it ended: one run, not timed, stopped
/// at its exit while its address space is still there.
///
/// `wait4` gives a process's peak, and on Linux that carries what its
/// parent held when it was forked (`peak_rss`); `/proc/<pid>/status` has
/// the program's own figures, the peak of the address space it got at its
/// `exec` and how much of it is the program's own and how much the pages
/// of files, but it is gone once the process is. So the child asks to be
/// traced by this process, which sets one option (stop at exit) at the
/// stop its `exec` makes, lets it run, reads its `status` at that last
/// stop and lets it go. Signals on the way are passed on. `None` where
/// the system does not let a process be traced by its parent, where the
/// run fails, and off Linux.
fn memory_at_exit(c: &mut Command) -> Option<Memory> {
    read_at_exit(c, false)
}

/// [`memory_at_exit`], and with `small_pages` the program runs with
/// transparent huge pages off (`touched_peak`).
#[cfg(target_os = "linux")]
fn read_at_exit(c: &mut Command, small_pages: bool) -> Option<Memory> {
    use std::os::unix::process::CommandExt;
    c.stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: the closure runs in the forked child before `exec` and makes
    // async-signal-safe system calls with no pointers.
    unsafe {
        c.pre_exec(move || {
            if small_pages {
                let (on, zero): (libc::c_ulong, libc::c_ulong) = (1, 0);
                if libc::prctl(libc::PR_SET_THP_DISABLE, on, zero, zero, zero) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            let none: libc::c_long = 0;
            if libc::ptrace(libc::PTRACE_TRACEME, none, none, none) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = c.spawn().ok()?;
    let pid = child.id() as libc::pid_t;
    let exit_stop = libc::SIGTRAP | (libc::PTRACE_EVENT_EXIT << 8);
    let none: libc::c_long = 0;
    let mut memory = None;
    let mut traced = false;
    loop {
        let mut status = 0;
        // SAFETY: waitpid writes only the status; the child is ours and
        // is reaped here and nowhere else.
        if unsafe { libc::waitpid(pid, &mut status, 0) } != pid {
            return None;
        }
        if !libc::WIFSTOPPED(status) {
            let ended_well = libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0;
            return memory.filter(|_| ended_well);
        }
        let mut deliver = none;
        if !traced {
            // The stop its `exec` makes: from here its exit stops it once
            // more, and it does not outlive this process.
            let options = libc::c_long::from(libc::PTRACE_O_TRACEEXIT | libc::PTRACE_O_EXITKILL);
            // SAFETY: a request on our own stopped child, no pointers.
            unsafe { libc::ptrace(libc::PTRACE_SETOPTIONS, pid, none, options) };
            traced = true;
        } else if status >> 8 == exit_stop {
            memory = std::fs::read_to_string(format!("/proc/{pid}/status"))
                .ok()
                .and_then(|s| Memory::parse(&s));
        } else if libc::WSTOPSIG(status) != libc::SIGTRAP {
            deliver = libc::c_long::from(libc::WSTOPSIG(status));
        }
        // SAFETY: as above; the last argument is the signal to pass on.
        unsafe { libc::ptrace(libc::PTRACE_CONT, pid, none, deliver) };
    }
}

#[cfg(not(target_os = "linux"))]
fn read_at_exit(_c: &mut Command, _small_pages: bool) -> Option<Memory> {
    None
}

/// Run a command to its end; a command that fails is an error, never a time.
fn measure(c: &mut Command) -> Result<Measured, String> {
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    let started = Instant::now();
    let mut child = c.spawn().map_err(|e| format!("could not start: {e}"))?;
    let mut stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut s);
        s
    });
    let mut out = String::new();
    let _ = std::io::Read::read_to_string(&mut stdout, &mut out);
    let (ok, code, rss) = wait(&mut child);
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let err = err.join().unwrap_or_default();
    if !ok {
        return Err(format!(
            "exit {}: {}",
            code.map_or("by a signal".to_string(), |c| c.to_string()),
            err.trim()
        ));
    }
    Ok(Measured {
        ms,
        stdout: out,
        rss,
    })
}

/// Wait for a child, and read its peak resident set from `wait4`.
#[cfg(unix)]
fn wait(child: &mut std::process::Child) -> (bool, Option<i32>, Option<u64>) {
    let pid = child.id() as libc::pid_t;
    let mut status = 0;
    // SAFETY: a zeroed rusage is valid, and wait4 writes only into the two
    // out-pointers it is given; the child is ours and not yet reaped.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let got = unsafe { libc::wait4(pid, &mut status, 0, &mut usage) };
    if got != pid {
        return match child.wait() {
            Ok(s) => (s.success(), s.code(), None),
            Err(_) => (false, None, None),
        };
    }
    // ru_maxrss is in bytes on macOS and in kilobytes elsewhere.
    let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
    let rss = u64::try_from(usage.ru_maxrss).ok().map(|k| k * unit);
    let exited = libc::WIFEXITED(status);
    let code = exited.then(|| libc::WEXITSTATUS(status));
    (exited && code == Some(0), code, rss)
}

#[cfg(not(unix))]
fn wait(child: &mut std::process::Child) -> (bool, Option<i32>, Option<u64>) {
    match child.wait() {
        Ok(s) => (s.success(), s.code(), None),
        Err(_) => (false, None, None),
    }
}

/// The reference tools found here, and the Rust references built once.
#[derive(Default)]
struct RefTools {
    python: Option<PathBuf>,
    node: Option<PathBuf>,
    rustc: Option<PathBuf>,
    dir: PathBuf,
}

impl RefTools {
    fn find(root: &Path) -> RefTools {
        let on_path = |names: &[&str]| {
            names.iter().find_map(|n| {
                std::env::var_os("PATH").and_then(|p| {
                    std::env::split_paths(&p)
                        .map(|d| d.join(format!("{n}{}", std::env::consts::EXE_SUFFIX)))
                        .find(|f| f.is_file())
                })
            })
        };
        let dir = root.join("ref");
        let _ = std::fs::create_dir_all(&dir);
        RefTools {
            python: on_path(&["python3", "python"]),
            node: on_path(&["node"]),
            rustc: on_path(&["rustc"]),
            dir,
        }
    }

    /// Each reference tool with its version, or `not installed`: a missing
    /// tool is said, and its column has no numbers.
    fn versions(&self) -> Vec<(&'static str, String)> {
        let ask = |tool: &Option<PathBuf>, arg: &str| -> String {
            let Some(t) = tool else {
                return "not installed".into();
            };
            Command::new(t)
                .arg(arg)
                .stdin(Stdio::null())
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| {
                    let text = String::from_utf8_lossy(if o.stdout.is_empty() {
                        &o.stderr
                    } else {
                        &o.stdout
                    })
                    .to_string();
                    text.lines().next().unwrap_or_default().trim().to_string()
                })
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "installed, version unknown".into())
        };
        vec![
            ("Python", ask(&self.python, "--version")),
            ("Node", ask(&self.node, "--version")),
            ("Rust", ask(&self.rustc, "--version")),
        ]
    }

    fn side(&self, name: &str, lang: &str, runs: usize, expect: &str, scale: usize) -> Side {
        let Some((_, _, source)) = REFS.iter().find(|(n, l, _)| *n == name && *l == lang) else {
            return Side::Absent("no reference".into());
        };
        let file = self.dir.join(format!("{name}.{lang}"));
        if std::fs::write(&file, source).is_err() {
            return Side::Absent("cannot write the reference".into());
        }
        let command: Box<dyn Fn() -> Command> = match lang {
            "py" => match &self.python {
                Some(py) => {
                    let (py, file) = (py.clone(), file.clone());
                    Box::new(move || {
                        let mut c = Command::new(&py);
                        c.arg(&file);
                        c
                    })
                }
                None => return Side::Absent("python3 is not installed".into()),
            },
            "js" => match &self.node {
                Some(node) => {
                    let (node, file) = (node.clone(), file.clone());
                    Box::new(move || {
                        let mut c = Command::new(&node);
                        c.arg(&file);
                        c
                    })
                }
                None => return Side::Absent("node is not installed".into()),
            },
            _ => {
                let Some(rustc) = &self.rustc else {
                    return Side::Absent("rustc is not installed".into());
                };
                let exe = self
                    .dir
                    .join(format!("{name}-rs{}", std::env::consts::EXE_SUFFIX));
                let ok = Command::new(rustc)
                    .args(["-O", "--edition", "2021", "-o"])
                    .arg(&exe)
                    .arg(&file)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if !ok {
                    return Side::Absent("rustc could not build it".into());
                }
                Box::new(move || Command::new(&exe))
            }
        };
        sample(runs, expect, |_| {
            let mut c = command();
            c.stdin(Stdio::null());
            if scale > 1 {
                c.arg(scale.to_string());
            }
            c
        })
    }
}

/// The machine and the conditions, said with every report.
struct Conditions {
    cpu: String,
    cores: usize,
    kernel: String,
    governor: Option<String>,
    seal_key: String,
    runtime_sha256: String,
    /// The reference tools, each with its version or `not installed`.
    refs: Vec<(&'static str, String)>,
}

impl Conditions {
    fn here(runtime: &Runtime) -> Conditions {
        Conditions::of(
            runtime
                .bytes()
                .map(|b| hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b)))
                .unwrap_or_default(),
        )
    }

    /// The machine, with a runtime's sha256 as given.
    fn of(runtime_sha256: String) -> Conditions {
        let read = |p: &str| {
            std::fs::read_to_string(p)
                .ok()
                .map(|s| s.trim().to_string())
        };
        let cpu = read("/proc/cpuinfo")
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("model name") || l.starts_with("Model"))
                    .and_then(|l| l.split_once(':').map(|(_, v)| v.trim().to_string()))
            })
            .or_else(|| {
                Command::new("sysctl")
                    .args(["-n", "machdep.cpu.brand_string"])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            })
            .unwrap_or_else(|| std::env::consts::ARCH.to_string());
        let kernel = read("/proc/sys/kernel/osrelease")
            .or_else(|| {
                Command::new("uname")
                    .arg("-r")
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            })
            .map(|r| format!("{} {r}", std::env::consts::OS))
            .unwrap_or_else(|| std::env::consts::OS.to_string());
        Conditions {
            cpu,
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
            kernel,
            governor: read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"),
            seal_key: "file".into(),
            runtime_sha256,
            refs: Vec::new(),
        }
    }

    /// The reference tools and their versions, said with the report.
    fn refs_line(&self) -> Option<String> {
        (!self.refs.is_empty()).then(|| {
            let parts: Vec<String> = self.refs.iter().map(|(l, v)| format!("{l}: {v}")).collect();
            format!("references: {}", parts.join("; "))
        })
    }

    fn line(&self, runtime_version: &str) -> String {
        format!(
            "{}, {} cores, {}{}; cig {}, cigcompile {}, CIG_SEAL_KEY={}, runtime sha256 {}",
            self.cpu,
            self.cores,
            self.kernel,
            self.governor
                .as_ref()
                .map(|g| format!(", governor {g}"))
                .unwrap_or_default(),
            runtime_version,
            env!("CARGO_PKG_VERSION"),
            self.seal_key,
            &self.runtime_sha256[..self.runtime_sha256.len().min(16)]
        )
    }
}

type Check = (String, String, String, bool, bool);

/// What a compiled hello holds of its own at its peak, real run: 0.5 MB, and
/// 6.6 MB on cig 1.21.0 as released, whose heap was in 2 MiB pages. One such
/// page is over the budget.
///
/// It was on the peak resident set until 31 December 2026, at 14 MB, between
/// the 11.3 and the 17.4 MB that these two had there. The rest of that figure
/// is the pages of the program's file that the kernel maps, in pieces as
/// large as it likes: 13.2 MB of a file of 19.4 MB with one runtime and 14.6
/// with a later one, on machines of one kind. They are the same pages for
/// everyone who runs the program.
const HELLO_OWN_BUDGET: u64 = 2_000_000;

/// Does this cig's runtime start a short program's heap in small pages? The
/// first release after 1.21.0 does. 1.21.0 as released keeps its heap in
/// 2 MiB pages, and a hello's peak there is 14 to 18 MB, by the machine.
fn heap_starts_small(runtime: &str) -> bool {
    let mut parts = runtime
        .split(['.', '-', '+'])
        .map(|p| p.parse::<u64>().ok());
    let v = (
        parts.next().flatten(),
        parts.next().flatten(),
        parts.next().flatten(),
    );
    matches!(v, (Some(a), Some(b), Some(c)) if (a, b, c) > (1, 21, 0))
}

fn budgets(
    rows: &[Row],
    noop_ms: Option<f64>,
    orchestrate_ms: Option<f64>,
    runtime: &str,
) -> Vec<Check> {
    let median_of = |r: &Row, compiled: bool| {
        (if compiled {
            &r.compiled
        } else {
            &r.interpreted
        })
        .stats()
        .map(|s| s.median)
    };
    let hello = rows.iter().find(|r| r.name == "hello");
    let speedups: Vec<f64> = rows
        .iter()
        .filter_map(|r| Some(median_of(r, false)? / median_of(r, true)?.max(0.001)))
        .collect();
    let speedup = Stats::of(&speedups, None).median;
    let hello_ms = hello.and_then(|h| median_of(h, true));
    let mut checks: Vec<Check> = Vec::new();
    if let Some(ms) = noop_ms {
        checks.push((
            "incremental rebuild, nothing changed".into(),
            "under 50 ms".into(),
            format!("{ms:.1} ms"),
            true,
            ms < 50.0,
        ));
    }
    checks.extend([
        (
            "start-up of a compiled hello".into(),
            "under 5 ms".into(),
            hello_ms.map(|ms| format!("{ms:.1} ms")).unwrap_or_default(),
            false,
            hello_ms.is_some_and(|ms| ms < 5.0),
        ),
        (
            "compiled vs interpreted, median".into(),
            "at least 3x".into(),
            format!("{speedup:.2}x"),
            false,
            speedup >= 3.0,
        ),
        (
            "hello binary size".into(),
            "under 4 MB (the trimmed runtime, #4)".into(),
            hello
                .map(|h| format!("{:.1} MB", h.bytes as f64 / 1e6))
                .unwrap_or_default(),
            false,
            hello.is_some_and(|h| h.bytes < 4_000_000),
        ),
    ]);
    // Compiled peak memory has a budget of its own (cig-compile#30): what
    // a compiled hello holds of its own at the peak of its address space,
    // read at its exit (`memory_at_exit`), with that peak and what of it is
    // its files' pages said beside it. Held on Linux, where that can be
    // read, and from the first runtime that can meet it
    // (`heap_starts_small`). Where the program could not be read the row
    // is there and says so: `wait4`'s figure counts what the bench itself
    // holds (`peak_rss`), so nothing is held to it. Not measured is never
    // missed.
    let small = heap_starts_small(runtime);
    let budget = if small {
        format!("its own under {} MB (Linux)", HELLO_OWN_BUDGET / 1_000_000)
    } else {
        format!(
            "its own under {} MB (Linux, from the cig after 1.21.0)",
            HELLO_OWN_BUDGET / 1_000_000
        )
    };
    let mb = |bytes: u64| bytes as f64 / 1e6;
    match (
        hello.and_then(|h| h.compiled_memory),
        hello.and_then(|h| h.compiled.stats()).and_then(|s| s.rss),
    ) {
        (Some(m), _) => checks.push((
            "peak memory of a compiled hello".into(),
            budget,
            format!(
                "{:.1} MB ({:.1} MB of its own, {:.1} MB of its files' pages)",
                mb(m.peak),
                mb(m.own()),
                mb(m.file)
            ),
            cfg!(target_os = "linux") && small,
            m.own() < HELLO_OWN_BUDGET,
        )),
        (None, Some(rss)) if cfg!(target_os = "linux") => checks.push((
            "peak memory of a compiled hello".into(),
            budget,
            format!(
                "not measured: the program could not be read at its exit, and wait4's {:.1} MB counts what the bench holds",
                mb(rss)
            ),
            false,
            false,
        )),
        // Off Linux the figure is the run's own, shown and not held.
        (None, Some(rss)) => checks.push((
            "peak memory of a compiled hello".into(),
            budget,
            format!("{:.1} MB", mb(rss)),
            false,
            rss < HELLO_OWN_BUDGET,
        )),
        (None, None) => {}
    }
    if let Some(ms) = orchestrate_ms {
        checks.push((
            "full build of orchestrate.cig".into(),
            "under 10 s".into(),
            format!("{:.2} s", ms / 1000.0),
            true,
            ms < 10_000.0,
        ));
    }
    checks
}

fn verdict(c: &Check) -> &'static str {
    match (c.3, c.4) {
        (_, true) => "met",
        (true, false) => "MISSED",
        (false, false) if c.2.starts_with("not measured") => "not measured",
        (false, false) => "not yet",
    }
}

/// What a benchmark of the set stresses; empty for one from `--set`.
fn stresses(name: &str) -> &'static str {
    SET.iter()
        .find(|b| b.name == name)
        .map_or("", |b| b.stresses)
}

/// A side as a table cell: its median, or why it has none.
fn cell(s: &Side) -> String {
    match s {
        Side::Timed(st) if st.noisy() => format!("{:.1}~", st.median),
        Side::Timed(st) => format!("{:.1}", st.median),
        Side::Wrong(_) => "WRONG".into(),
        Side::Absent(_) => "-".into(),
    }
}

/// Compute time, apart from start-up: the slope between the 1x and 5x
/// medians, as `(ms5 - ms1) / 4`. Reuses [`Stats`] without a second
/// summary pass; empty when a benchmark did not declare a 5x.
fn compute_ms(one: &Side, five: Option<&Side>) -> Option<f64> {
    let (a, b) = (one.stats()?, five?.stats()?);
    Some(((b.median - a.median) / 4.0).max(0.0))
}

/// The compute-time slope as a table cell; a benchmark without a 5x shows a dash.
fn compute_cell(one: &Side, five: Option<&Side>) -> String {
    compute_ms(one, five)
        .map(|ms| format!("{ms:.1}"))
        .unwrap_or_else(|| "-".into())
}

/// cig's interpreted median over another side's.
fn ratio(r: &Row, other: &Side) -> String {
    match (r.interpreted.stats(), other.stats()) {
        (Some(a), Some(b)) if b.median > 0.0 => format!("{:.1}x", a.median / b.median),
        _ => "-".into(),
    }
}

/// Allocation count as a cell: the number, or a dash where there is none.
fn alloc_cell(a: Option<Asked>) -> String {
    a.map_or_else(|| "-".into(), |a| a.count.to_string())
}

fn rss_cell(s: &Side) -> String {
    s.stats()
        .and_then(|st| st.rss)
        .map(|b| format!("{:.1}", b as f64 / 1e6))
        .unwrap_or_else(|| "-".into())
}

/// The stages the programs of `rows` are, a letter each in order: `bc`.
fn stages_of(rows: &[Row]) -> String {
    let each: std::collections::BTreeSet<&str> = rows
        .iter()
        .filter_map(|r| r.stage.map(|s| s.as_str()))
        .collect();
    each.into_iter().collect()
}

fn print_table(o: &Opts, rows: &[Row], checks: &[Check], c: &Conditions) {
    let version = cigscript::VERSION;
    println!(
        "compiled at {}: up to {} samples a side after a warm-up, the median in ms; ~ is noisy (CV over 5%)",
        crate::build::stages_said(&stages_of(rows)),
        o.runs
    );
    println!("{}", c.line(version));
    if let Some(l) = c.refs_line() {
        println!("{l}");
    }
    println!();
    let mut head = format!(
        "{:<11} {:>5} {:>9} {:>8} {:>12} {:>10} {:>10} {:>6} {:>8}",
        "program",
        "stage",
        "build ms",
        "size MB",
        "interpreted",
        "compiled",
        "compute ms",
        "CV",
        "RSS MB"
    );
    if o.alloc.is_some() {
        head.push_str(&format!(" {:>10}", "allocs"));
    }
    for (_, title) in LANGS.iter().filter(|_| o.refs) {
        head.push_str(&format!(" {title:>8}"));
    }
    if o.refs {
        head.push_str(&format!(" {:>8} {:>8}", "cig/py", "cig/node"));
    }
    println!("{head}");
    for r in rows {
        let cv = r
            .interpreted
            .stats()
            .map(|s| format!("{:.1}%", s.cv * 100.0))
            .unwrap_or_else(|| "-".into());
        let mut line = format!(
            "{:<11} {:>5} {:>9.1} {:>8.1} {:>12} {:>10} {:>10} {:>6} {:>8}",
            r.name,
            r.stage.map_or("-", |s| s.as_str()),
            r.build_ms,
            r.bytes as f64 / 1e6,
            cell(&r.interpreted),
            cell(&r.compiled),
            compute_cell(&r.interpreted, r.interpreted_5x.as_ref()),
            cv,
            rss_cell(&r.interpreted)
        );
        if o.alloc.is_some() {
            line.push_str(&format!(" {:>10}", alloc_cell(r.allocs[0])));
        }
        for (_, s) in &r.refs {
            line.push_str(&format!(" {:>8}", cell(s)));
        }
        if o.refs {
            let by = |l: &str| {
                r.refs
                    .iter()
                    .find(|(x, _)| *x == l)
                    .map(|(_, s)| ratio(r, s))
            };
            line.push_str(&format!(
                " {:>8} {:>8}",
                by("py").unwrap_or_default(),
                by("js").unwrap_or_default()
            ));
        }
        println!("{line}");
    }
    if o.refs {
        println!();
        println!("{}", medians_line(rows));
    }
    println!();
    println!("budgets (#14):");
    for ch in checks {
        println!("  {:<38} {:<38} {:>10}  {}", ch.0, ch.1, ch.2, verdict(ch));
    }
}

/// The set's median ratios to the references, without start-up's `hello`.
fn medians_line(rows: &[Row]) -> String {
    let mut parts = Vec::new();
    for (lang, title) in LANGS {
        let ratios: Vec<f64> = rows
            .iter()
            .filter(|r| r.name != "hello")
            .filter_map(|r| {
                let a = r.interpreted.stats()?.median;
                let b = r.refs.iter().find(|(l, _)| l == lang)?.1.stats()?.median;
                (b > 0.0).then_some(a / b)
            })
            .collect();
        if !ratios.is_empty() {
            parts.push(format!(
                "cig / {title}, median of {}: {:.1}x",
                ratios.len(),
                Stats::of(&ratios, None).median
            ));
        }
    }
    parts.join("; ")
}

fn print_markdown(o: &Opts, rows: &[Row], checks: &[Check], c: &Conditions) {
    println!("**cigcompile bench**: {}", c.line(cigscript::VERSION));
    if let Some(l) = c.refs_line() {
        println!("\n{l}");
    }
    println!();
    let mut head =
        "| benchmark | stresses | interpreted ms | compiled ms | compute ms | p10 to p90 | CV | RSS MB |"
            .to_string();
    let mut rule = "|---|---|---:|---:|---:|---|---:|---:|".to_string();
    if o.alloc.is_some() {
        head.push_str(" allocations |");
        rule.push_str("---:|");
    }
    for (_, title) in LANGS.iter().filter(|_| o.refs) {
        head.push_str(&format!(" {title} ms |"));
        rule.push_str("---:|");
    }
    if o.refs {
        head.push_str(" cig ÷ Python | cig ÷ Node |");
        rule.push_str("---:|---:|");
    }
    println!("{head}\n{rule}");
    for r in rows {
        let spread = r
            .interpreted
            .stats()
            .map(|s| format!("{:.1} to {:.1}", s.p10, s.p90))
            .unwrap_or_else(|| "-".into());
        let cv = r
            .interpreted
            .stats()
            .map(|s| format!("{:.1}%", s.cv * 100.0))
            .unwrap_or_else(|| "-".into());
        let mut line = format!(
            "| `{}` | {} | {} | {} | {} | {spread} | {cv} | {} |",
            r.name,
            stresses(&r.name),
            cell(&r.interpreted),
            cell(&r.compiled),
            compute_cell(&r.interpreted, r.interpreted_5x.as_ref()),
            rss_cell(&r.interpreted)
        );
        if o.alloc.is_some() {
            line.push_str(&format!(" {} |", alloc_cell(r.allocs[0])));
        }
        for (_, s) in &r.refs {
            line.push_str(&format!(" {} |", cell(s)));
        }
        if o.refs {
            let by = |l: &str| {
                r.refs
                    .iter()
                    .find(|(x, _)| *x == l)
                    .map(|(_, s)| ratio(r, s))
                    .unwrap_or_default()
            };
            line.push_str(&format!(" {} | {} |", by("py"), by("js")));
        }
        println!("{line}");
    }
    if o.refs {
        println!("\n{}", medians_line(rows));
    }
    println!("\n| budget (#14) | target | measured | verdict |\n|---|---|---:|---|");
    for ch in checks {
        println!("| {} | {} | {} | {} |", ch.0, ch.1, ch.2, verdict(ch));
    }
}

/// [`side_json`], with the instructions it executes where they were counted.
fn counted_json(s: &Side, work: Option<u64>, allocs: Option<Asked>) -> serde_json::Value {
    let mut v = side_json(s);
    if let Some(work) = work {
        v["instructions"] = serde_json::json!(work);
    }
    if let Some(allocs) = allocs {
        v["allocs"] = allocs.json();
    }
    v
}

fn side_json(s: &Side) -> serde_json::Value {
    match s {
        Side::Timed(st) => serde_json::json!({
            "median_ms": st.median, "p10_ms": st.p10, "p90_ms": st.p90, "cv": st.cv,
            "samples": st.samples, "noisy": st.noisy(), "rss_bytes": st.rss,
            "touched_bytes": st.touched,
            "own_bytes": st.own,
            "samples_ms": st.raw,
        }),
        Side::Wrong(why) => serde_json::json!({"wrong": why}),
        Side::Absent(why) => serde_json::json!({"absent": why}),
    }
}

fn print_json(o: &Opts, rows: &[Row], checks: &[Check], c: &Conditions, runtime: &Runtime) {
    println!("{}", json_value(o, rows, checks, c, runtime));
}

fn json_value(
    o: &Opts,
    rows: &[Row],
    checks: &[Check],
    c: &Conditions,
    runtime: &Runtime,
) -> serde_json::Value {
    let rows: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let refs: serde_json::Map<String, serde_json::Value> = r
                .refs
                .iter()
                .map(|(l, s)| (l.to_string(), side_json(s)))
                .collect();
            let refs_5x: serde_json::Map<String, serde_json::Value> = r
                .refs_5x
                .iter()
                .map(|(l, s)| (l.to_string(), side_json(s)))
                .collect();
            serde_json::json!({
                "name": r.name, "stresses": stresses(&r.name), "stage": r.stage.map(|s| s.as_str()),
                "build_ms": r.build_ms, "bytes": r.bytes,
                "interpreted": counted_json(&r.interpreted, r.work[0], r.allocs[0]),
                "compiled": counted_json(&r.compiled, r.work[1], r.allocs[1]),
                "interpreted_5x": r.interpreted_5x.as_ref().map(side_json),
                "compiled_5x": r.compiled_5x.as_ref().map(side_json),
                "compute_ms": compute_ms(&r.interpreted, r.interpreted_5x.as_ref()),
                "allocs": r.allocs[0].map(Asked::json),
                "refs": refs, "refs_5x": refs_5x,
            })
        })
        .collect();
    let checks: Vec<serde_json::Value> = checks
        .iter()
        .map(|c| serde_json::json!({"what": c.0, "budget": c.1, "measured": c.2, "applies": c.3, "met": c.4}))
        .collect();
    {
        serde_json::json!({
            "runs": o.runs, "cig": runtime.version, "cigcompile": env!("CARGO_PKG_VERSION"),
            "conditions": {"cpu": c.cpu, "cores": c.cores, "kernel": c.kernel, "governor": c.governor,
                           "seal_key": c.seal_key, "runtime_sha256": c.runtime_sha256},
            "references": c.refs.iter().map(|(l, v)| (l.to_string(), serde_json::Value::from(v.as_str()))).collect::<serde_json::Map<_, _>>(),
            "programs": rows, "budgets": checks,
        })
    }
}

/// The path of a file given to `--orchestrate`, as it is.
pub fn path(p: &Option<PathBuf>) -> Option<&Path> {
    p.as_deref()
}

// ----- the front end of `cig bench` (#68) ---------------------------------------

/// What `cigcompile bench` hands to `cig bench` when it is a front end of it:
/// the manifest in `bench/bench.toml`, the shared statistics, the A/B, the live
/// mode and the debugging flags. The old harness above stays behind the flags
/// it has always had (`--ref`, `--budgets`, `--orchestrate`, `--alloc`,
/// `--set`, the JSON gate); a run that asks for none of them and names one of
/// the new ones comes here.
pub struct Shared<'a> {
    /// The manifest (default `bench/bench.toml`).
    pub manifest: Option<&'a Path>,
    /// The cig that has `bench`: the one given, else the runtime programs are
    /// appended to, so the interpreted side of every case is the runtime the
    /// compiled side carries.
    pub cig: &'a Path,
    /// `--runs`, as `cig bench --samples`.
    pub samples: Option<usize>,
    pub only: &'a [String],
    pub group: &'a [String],
    pub markdown: bool,
    pub json: bool,
    pub watch: bool,
    /// A git ref, a release or a binary: `cig bench --against`.
    pub against: Option<&'a str>,
    pub timings: bool,
    pub stats: bool,
    pub syscalls: bool,
}

/// The arguments `cig` is run with for a front-end run.
pub fn shared_argv(s: &Shared) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    // `--json` is cig's global flag, so it goes before the subcommand.
    if s.json || s.syscalls {
        a.push("--json".into());
    }
    a.push("bench".into());
    a.push(
        s.manifest
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "bench/bench.toml".into()),
    );
    if let Some(n) = s.samples {
        a.push("--samples".into());
        a.push(n.to_string());
    }
    for o in s.only {
        a.push("--only".into());
        a.push(o.clone());
    }
    for g in s.group {
        a.push("--group".into());
        a.push(g.clone());
    }
    if s.markdown && !s.syscalls {
        a.push("--markdown".into());
    }
    if let Some(x) = s.against {
        a.push("--against".into());
        a.push(x.to_string());
    }
    for (on, flag) in [
        (s.watch, "--watch"),
        (s.timings, "--timings"),
        (s.stats, "--stats"),
        (s.syscalls, "--syscalls"),
    ] {
        if on {
            a.push(flag.into());
        }
    }
    a
}

/// Does this `cig` have a `bench` command? (A cig older than the release that
/// brought it says so; the front end says what to do instead of failing in a
/// way that reads like a bad manifest.)
pub fn cig_has_bench(cig: &Path) -> bool {
    Command::new(cig)
        .args(["bench", "--help"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// A folder to put first on the `PATH` of every case: it holds the runtime as
/// `cig`, so a case that says `cig run` runs the exact bytes a program built
/// here carries, and (through the `PATH` the harness keeps) `cigcompile`.
fn shim_dir(cig: &Path) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("cigcompile-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(dir.join("cig"));
        std::os::unix::fs::symlink(std::fs::canonicalize(cig)?, dir.join("cig"))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::copy(cig, dir.join("cig.exe"))?;
    }
    Ok(dir)
}

/// Run `cig bench` for a front-end run, and give its exit code.
pub fn shared(ctx: &Ctx, s: &Shared) -> i32 {
    if !cig_has_bench(s.cig) {
        let d = cigscript::diagnostics::usage(format!(
            "{} has no `bench` command, which `cigcompile bench` needs for {}",
            s.cig.display(),
            "--watch, --against <ref>, --timings, --stats, --syscalls and --manifest"
        ))
        .code("E1001")
        .with_hint(
            "give a cig that has `cig bench` with --cig, or use the flags the set harness has: --runs, --ref, --markdown, --json, --set, --runtime, --budgets, --orchestrate",
        );
        cigscript::cli::report(ctx, &d, None, None);
        return exit::USAGE;
    }
    let shim = match shim_dir(s.cig) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("cigcompile bench: cannot make a folder for the runtime: {e}");
            return exit::USAGE;
        }
    };
    let mut path_dirs = vec![shim.clone()];
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        path_dirs.push(dir);
    }
    path_dirs.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let path = std::env::join_paths(path_dirs).unwrap_or_default();
    let mut cmd = Command::new(s.cig);
    cmd.args(shared_argv(s)).env("PATH", path);
    let code = if s.syscalls {
        match cmd.stdin(Stdio::null()).stderr(Stdio::inherit()).output() {
            Ok(out) => {
                let text = String::from_utf8_lossy(&out.stdout).into_owned();
                if s.json {
                    print!("{text}");
                } else {
                    print_syscalls(&text);
                }
                out.status.code().unwrap_or(1)
            }
            Err(e) => {
                eprintln!("cigcompile bench: cannot run {}: {e}", s.cig.display());
                exit::USAGE
            }
        }
    } else {
        match cmd.status() {
            Ok(st) => st.code().unwrap_or(1),
            Err(e) => {
                eprintln!("cigcompile bench: cannot run {}: {e}", s.cig.display());
                exit::USAGE
            }
        }
    };
    let _ = std::fs::remove_dir_all(&shim);
    code
}

/// mmap and munmap calls from one case's `debug.syscalls` (the top ten by
/// time that `cig bench --syscalls --json` carries).
fn map_calls(case: &serde_json::Value) -> Option<(u64, u64)> {
    let top = case["debug"]["syscalls"]["top"].as_array()?;
    let n = |names: &[&str]| -> u64 {
        top.iter()
            .filter(|c| c["syscall"].as_str().is_some_and(|x| names.contains(&x)))
            .filter_map(|c| c["calls"].as_u64())
            .sum()
    };
    Some((n(&["mmap", "mmap2"]), n(&["munmap"])))
}

/// One compiled-against-interpreted pair whose gap the allocator explains.
#[derive(Debug, PartialEq)]
pub struct Gap {
    pub name: String,
    pub interpreted_ms: f64,
    pub compiled_ms: f64,
    pub interpreted_calls: u64,
    pub compiled_calls: u64,
}

impl Gap {
    pub fn line(&self) -> String {
        format!(
            "{}: interpreted {:.0} ms ({} mmap/munmap calls), compiled {:.0} ms ({}): allocator, not the compiler",
            self.name,
            self.interpreted_ms,
            self.interpreted_calls,
            self.compiled_ms,
            self.compiled_calls
        )
    }
}

/// The pairs in a `cig bench --syscalls --json` report (cases named
/// `interpreted: X` and `compiled: X`, both on the same runtime) where one side
/// maps and unmaps far more than the other: at least 100 mmap/munmap pairs
/// more, and ten times as many. Both sides run the one runtime, so the program
/// the compiler made is not what is faster or slower: the allocator's
/// behaviour is (cig-script#153). A pair that does not differ that way is left
/// alone, whatever its times say.
pub fn allocator_gaps(doc: &serde_json::Value) -> Vec<Gap> {
    let cases = doc["cases"].as_array().cloned().unwrap_or_default();
    let find = |name: &str| cases.iter().find(|c| c["name"].as_str() == Some(name));
    let median = |c: &serde_json::Value| c["outcome"]["median_ms"].as_f64();
    let mut out = Vec::new();
    for c in &cases {
        let Some(base) = c["name"]
            .as_str()
            .and_then(|n| n.strip_prefix("interpreted: "))
        else {
            continue;
        };
        let Some(d) = find(&format!("compiled: {base}")) else {
            continue;
        };
        let (Some((im, iu)), Some((cm, cu))) = (map_calls(c), map_calls(d)) else {
            continue;
        };
        let (i_pairs, c_pairs) = (im.min(iu), cm.min(cu));
        let (hi, lo) = (i_pairs.max(c_pairs), i_pairs.min(c_pairs));
        if hi >= lo + 100 && hi >= lo.saturating_mul(10) {
            if let (Some(a), Some(b)) = (median(c), median(d)) {
                out.push(Gap {
                    name: base.to_string(),
                    interpreted_ms: a,
                    compiled_ms: b,
                    interpreted_calls: im + iu,
                    compiled_calls: cm + cu,
                });
            }
        }
    }
    out
}

/// `--syscalls` in words: each case with its calls, and the allocator's gaps.
fn print_syscalls(json: &str) {
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(json) else {
        print!("{json}");
        return;
    };
    println!("syscalls: one extra run of each case under strace");
    for c in doc["cases"].as_array().into_iter().flatten() {
        let name = c["name"].as_str().unwrap_or("?");
        let sc = &c["debug"]["syscalls"];
        match sc["measured"].as_bool() {
            Some(true) => {
                let (m, u) = map_calls(c).unwrap_or((0, 0));
                let flag = if sc["thrash"].is_string() {
                    "  FLAG: mmap/munmap thrash"
                } else {
                    ""
                };
                println!(
                    "  {name}: {} calls, mmap {m}, munmap {u}{flag}",
                    sc["total"].as_u64().unwrap_or(0)
                );
            }
            _ => println!(
                "  {name}: {}",
                sc["note"].as_str().unwrap_or("not measured")
            ),
        }
    }
    for g in allocator_gaps(&doc) {
        println!("{}", g.line());
    }
}

// ----- the auto gate (otmof-ops/cig-script#339, phases 1 and 3) ------------------

/// The programs of the set that take no compute: each times a start, which
/// every path shares. `bench --auto` leaves them out unless `--only` names
/// one.
pub const NO_COMPUTE: &[&str] = &["hello", "startup-0", "startup-1", "startup-10"];

/// The known gaps this build carries (`--known` reads another file).
const KNOWN_GAPS: &str = include_str!("../bench/auto.toml");

/// How many programs are also run once (`first` against `first-vm`): the
/// shortest of the run.
const RUN_ONCE: usize = 3;

/// The exit code of an `--auto` run that decided nothing: nothing failed,
/// and noise excused more than half of what was judged. A number of its
/// own: a run that could not be made exits 3, and is to be put right, where
/// this one is to be made again on a quieter machine.
pub const UNDECIDED: i32 = 4;

/// What a child of an `--auto` run must not inherit: each chooses an
/// engine, a budget, a runtime, the code a build makes, or whether a run
/// samples its functions and has the script compiled, where the run is to
/// measure what a user gets. `CIG_WARM` is then set by the run itself
/// ([`SETTLING_WARM`], [`TIMED_WARM`]).
const NOT_INHERITED: &[&str] = &[
    "CIG_ENGINE",
    "CIG_NATIVE",
    "CIG_PROFILE",
    WARM,
    "CIG_MAX_STEPS",
    "CIG_MAX_ALLOC",
    "CIG_AUTO_LOWER",
    "CIG_VALIDATE",
    "CIG_INTERNAL_FEEDBACK",
    "CIG_KEYS_DIR",
    "CIG_UPDATE_MANIFEST",
    "CIGCOMPILE_RUNTIME",
    "CIGCOMPILE_BODIES",
    "CIG_BACKEND",
    "CIGCOMPILE_OFFLINE",
    "CIG_TIMINGS_FD",
    "CIG_STATS_FD",
];

/// cig's `warm` setting, as the environment has it: whether a run whose
/// kept profile has settled starts `cig cherry __warm` (cig-script's
/// decision 0009). A cig from before the setting ignores the variable.
const WARM: &str = "CIG_WARM";

/// What the `run` side's settling runs are told: the run that finds its
/// profile settled starts the compiler and waits for it, so the entry it
/// keeps is there when the next run starts. A user's runs are seconds
/// apart and do not wait; the harness's are not.
const SETTLING_WARM: &str = "wait";

/// What every timed run is told: it starts no compiler. Native code that
/// is kept is still loaded, so a timed run is the state its side was
/// settled to, and no sample is taken beside a compile. The runs that keep
/// the module of the `bytecode` and the `warmed` side are told the same: a run
/// that lasts asks a compiler while it runs (cig-script's decision 0015), and
/// what is in those homes is to be what the side is.
const TIMED_WARM: &str = "off";

/// The runs of `cig run` a script takes to have itself compiled and be
/// run on what was kept, as many as a long one with short runs needs: the
/// tree-walker; the tree-walker, which leaves the lowering behind; the
/// VM's first sampled run; the run that agrees with the kept profile,
/// asks a compiler and waits; and one run on what that kept. A script of
/// up to 4 KiB, which every program of the set is, has the VM's first
/// sampled run as its own first and asks in its second. One whose run
/// lasts asks while it runs, in its first.
pub const SETTLE: usize = 5;

/// The most runs after those that are waited for until a script's own
/// runs have decided between its native code and its bytecode: cig draws
/// at most 83 (cig-script's decision 0012).
const DECIDING: usize = 100;

/// The `PATH` of every side, where the system has one to give: no `cig`
/// of the caller's is on it for a plain build to take.
#[cfg(unix)]
const SIDE_PATH: Option<&str> = Some("/usr/bin:/bin");
#[cfg(not(unix))]
const SIDE_PATH: Option<&str> = None;

/// How `bench --auto` was asked for.
pub struct AutoOpts<'a> {
    /// The most samples per side, after the round that is thrown away.
    pub runs: usize,
    /// Runs of `cig run` before the `run` side is timed.
    pub settle: usize,
    /// Only these programs of the set.
    pub only: &'a [String],
    /// The cig the paths run on (default: `cig-runtime` beside this
    /// cigcompile).
    pub cig: Option<&'a Path>,
    /// The known gaps (default: `bench/auto.toml` as this build carries it).
    pub known: Option<&'a Path>,
    /// An earlier run's `--json`: a failing line says what both sides were
    /// in it.
    pub against: Option<&'a Path>,
    pub markdown: bool,
}

/// One side of one program while it is being measured.
struct Lane {
    name: &'static str,
    home: PathBuf,
    how: How,
    samples: Vec<f64>,
    /// Why it has no time: WRONG, or it cannot be had.
    ended: Option<Side>,
    /// How many runs it took, after the settling ones, until the script's
    /// own runs had decided between its two paths (`run`).
    deciding: usize,
    /// What is worth knowing about it (what `warm` said, the stage built).
    note: Option<String>,
    /// Why it is timed and is no path (`warmed` with nothing to warm).
    no_path: Option<String>,
    /// Why it is timed and not judged (`build` on another cig, or held to
    /// stage `a` by the bytecode its runtime reads).
    not_judged: Option<String>,
}

/// What cig says of the native code a script's own runs left in a home
/// (the `run` side's). It is asked of cig and never read from a time:
/// `cig --json tin` counts the native code the home's tin keeps, before
/// the side's timed runs and after them, and `cig __feedback --kept`
/// says whether a compiler was handed the profile the runs kept.
#[derive(Clone, Debug, PartialEq)]
enum Warmth {
    /// Native code was kept before the timed runs and after them: this
    /// many entries. The home is this side's and this program's alone,
    /// so each is of this script.
    Native(u64),
    /// So many entries were kept, and the script's runs were slower with
    /// them, so it was timed on its bytecode.
    Slower(u64),
    /// A compiler was handed the kept profile and nothing is kept:
    /// nothing pays.
    NothingPays,
    /// A compiler was handed the kept profile and failed: what cig kept
    /// of the failure.
    Failed(String),
    /// No compiler was handed anything: what cig says there is instead.
    NotAsked(String),
    /// What the tin kept before the timed runs is not what it kept after
    /// them.
    Changed { before: u64, after: u64 },
    /// This cig does not say: why.
    Unsaid(String),
}

/// What `cig __feedback --kept <script>` printed ([`kept_said`]).
#[derive(Clone, Debug, PartialEq)]
enum Kept {
    /// `kept: none`.
    NoProfile,
    /// `kept: no module: <why>`.
    NoModule(String),
    /// A profile: whether a compiler was handed it (`judged=` is a
    /// hash), and the most samples a run took in one function, as a
    /// power of two (`samples=2^k`).
    Profile { judged: bool, most: Option<u32> },
}

impl Warmth {
    /// From what cig said: the native entries of the home's tin before
    /// the timed runs and after them (`None` where its `tin` lists
    /// none), the kept profile (`None` where the command gave no
    /// answer), and the failure the tin keeps, where there is one.
    fn of(
        before: Option<u64>,
        after: Option<&Tin>,
        kept: Option<&Kept>,
        failure: Option<String>,
    ) -> Warmth {
        let slower = after.is_some_and(|tin| tin.slower > 0);
        let (before, after) = match (before, after) {
            (Some(b), Some(tin)) => (b, tin.native),
            _ => {
                return Warmth::Unsaid(
                    "its `cig --json tin` does not count the native code a home keeps".to_string(),
                )
            }
        };
        if before != after {
            return Warmth::Changed { before, after };
        }
        if after > 0 {
            return match slower {
                true => Warmth::Slower(after),
                false => Warmth::Native(after),
            };
        }
        match kept {
            None => Warmth::Unsaid(
                "no native code is kept, and `cig __feedback --kept` gave no answer".to_string(),
            ),
            Some(Kept::NoProfile) => Warmth::NotAsked("its runs kept no profile".to_string()),
            Some(Kept::NoModule(why)) => {
                Warmth::NotAsked(format!("the script has no module ({why})"))
            }
            Some(Kept::Profile {
                judged: false,
                most,
            }) => Warmth::NotAsked(format!(
                "its runs kept a profile that no compiler has judged{}",
                most.map(|k| format!(
                    ", in which the most samples a run took in one function is 2^{k}"
                ))
                .unwrap_or_default()
            )),
            Some(Kept::Profile { judged: true, .. }) => match failure {
                Some(what) => Warmth::Failed(what),
                None => Warmth::NothingPays,
            },
        }
    }

    /// Native code of its own was there for every timed run.
    fn native(&self) -> bool {
        matches!(self, Warmth::Native(_))
    }

    /// The state, as `--json` names it.
    fn key(&self) -> &'static str {
        match self {
            Warmth::Native(_) => "native",
            Warmth::Slower(_) => "slower",
            Warmth::NothingPays => "nothing-pays",
            Warmth::Failed(_) => "failed",
            Warmth::NotAsked(_) => "not-asked",
            Warmth::Changed { .. } => "changed",
            Warmth::Unsaid(_) => "unsaid",
        }
    }

    /// The word in the table's `warmed itself` column.
    fn word(&self) -> &'static str {
        match self {
            Warmth::Native(_) => "yes",
            Warmth::Slower(_) => "and back",
            Warmth::NothingPays => "nothing pays",
            Warmth::Failed(_) => "FAILED",
            Warmth::NotAsked(_) => "no",
            Warmth::Changed { .. } => "CHANGED",
            Warmth::Unsaid(_) => "-",
        }
    }

    /// The sentence under the table.
    fn said(&self) -> String {
        let entries = |n: u64| format!("{n} entr{}", if n == 1 { "y" } else { "ies" });
        match self {
            Warmth::Native(n) => format!(
                "timed with native code of its own: its home's tin kept {} before its timed runs and after them",
                entries(*n)
            ),
            Warmth::Slower(n) => format!(
                "timed on its bytecode: its own runs had it compiled ({} kept) and were slower with that, so cig runs it without",
                entries(*n)
            ),
            Warmth::NothingPays => {
                "a compiler was asked and found nothing that pays: the kept profile is judged, and no native code is kept"
                    .to_string()
            }
            Warmth::Failed(what) => format!("a compiler was asked and FAILED: {what}"),
            Warmth::NotAsked(why) => format!("no compiler was asked: {why}"),
            Warmth::Changed { before, after } => format!(
                "the native code its home's tin kept CHANGED while it was timed: {} before its timed runs, {} after them",
                entries(*before),
                entries(*after)
            ),
            Warmth::Unsaid(why) => format!("this cig does not say: {why}"),
        }
    }

    fn json(&self) -> serde_json::Value {
        let (before, after) = match self {
            Warmth::Native(n) | Warmth::Slower(n) => (Some(*n), Some(*n)),
            Warmth::Changed { before, after } => (Some(*before), Some(*after)),
            Warmth::Unsaid(_) => (None, None),
            _ => (Some(0), Some(0)),
        };
        serde_json::json!({
            "state": self.key(), "native": self.native(),
            "entries_before": before, "entries_after": after,
            "said": self.said(),
        })
    }
}

/// What `cig __feedback --kept` printed, read: the first line says which
/// of the three it is, and each function's line has the most samples a
/// run took in it. `None` for anything else, an older cig's usage error
/// among it.
fn kept_said(stdout: &str) -> Option<Kept> {
    let mut lines = stdout.lines();
    let first = lines.next()?.strip_prefix("kept: ")?;
    if first == "none" {
        return Some(Kept::NoProfile);
    }
    if let Some(why) = first.strip_prefix("no module: ") {
        return Some(Kept::NoModule(clip(why)));
    }
    let judged = first
        .split_whitespace()
        .find_map(|word| word.strip_prefix("judged="))?;
    // A function's line starts at the margin (`fn3 name samples=2^4`); a
    // record's is indented under it.
    let most = lines
        .filter(|l| l.starts_with("fn"))
        .flat_map(str::split_whitespace)
        .filter_map(|word| word.strip_prefix("samples=2^")?.parse::<u32>().ok())
        .max();
    Some(Kept::Profile {
        judged: judged != "-",
        most,
    })
}

/// What a home's tin says of itself (`cig --json tin`).
#[derive(Clone, Debug, PartialEq)]
struct Tin {
    /// The native code it keeps, in entries (`native`).
    native: u64,
    /// The scripts whose runs with their native code have begun and have
    /// not decided whether it is the faster (`timings_open`), and those
    /// that were slower with it and run on their bytecode
    /// (`timings_slower`; cig-script's decision 0012). None of either in a
    /// cig that does not time its runs.
    open: u64,
    slower: u64,
    /// Its folder (`dir`).
    dir: PathBuf,
}

/// [`Tin`], as cig says it. `None` where the command gives no such answer:
/// a cig from before the native cache.
fn tin_said(cig: &Path, env: &dyn Fn(&mut Command, &Path), home: &Path) -> Option<Tin> {
    let mut c = Command::new(cig);
    env(&mut c, home);
    c.current_dir(home).args(["--json", "tin"]);
    let out = c
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let said: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let count = |key: &str| said[key].as_u64().unwrap_or(0);
    Some(Tin {
        native: said["native"].as_u64()?,
        open: count("timings_open"),
        slower: count("timings_slower"),
        dir: PathBuf::from(said["dir"].as_str()?),
    })
}

/// What the process a run started to warm a script last failed on, where
/// the tin keeps such a note (`native/last-failure`, which cig writes for
/// `cig doctor` and removes when the same compiler next answers): its
/// last line, which is what failed.
fn warm_failure(tin: &Path) -> Option<String> {
    use cigscript::burn::nativecache::{DIR, LAST_FAILURE};
    let text = std::fs::read_to_string(tin.join(DIR).join(LAST_FAILURE)).ok()?;
    text.lines()
        .rfind(|l| !l.trim().is_empty())
        .map(|what| clip(what.trim()))
}

/// How a side runs.
enum How {
    /// `cig run <script>`, with these arguments before the script and this
    /// variable set.
    Cig {
        before: &'static [&'static str],
        set: Option<(&'static str, &'static str)>,
    },
    /// A built program.
    Program(PathBuf),
}

impl Lane {
    fn new(name: &'static str, home: PathBuf, how: How) -> Lane {
        Lane {
            name,
            home,
            how,
            samples: Vec::new(),
            ended: None,
            deciding: 0,
            note: None,
            no_path: None,
            not_judged: None,
        }
    }
}

/// One program of an `--auto` run: its sides, and what was noted of them.
#[derive(Default)]
struct AutoRow {
    name: String,
    sides: Vec<(&'static str, Side)>,
    notes: Vec<(&'static str, String)>,
    no_path: Vec<(String, String)>,
    not_judged: Vec<(String, String)>,
    /// The stage the plain build made.
    stage: Option<String>,
    /// The runs `run` took, after its settling ones, to decide between its
    /// two paths.
    deciding: usize,
    /// What cig said of the native code `run` was timed with, where
    /// `run` was timed.
    warmed: Option<Warmth>,
}

impl AutoRow {
    fn of(name: &str, lanes: Vec<Lane>, stage: Option<String>) -> AutoRow {
        let mut row = AutoRow {
            name: name.to_string(),
            stage,
            ..AutoRow::default()
        };
        for lane in lanes {
            let timed = lane.ended.is_none();
            row.deciding += lane.deciding;
            let side = lane
                .ended
                .unwrap_or_else(|| Side::Timed(Stats::of(&lane.samples, None)));
            row.sides.push((lane.name, side));
            if let Some(n) = lane.note {
                row.notes.push((lane.name, n));
            }
            if let Some(why) = lane.no_path.filter(|_| timed) {
                row.no_path.push((lane.name.to_string(), why));
            }
            if let Some(why) = lane.not_judged.filter(|_| timed) {
                row.not_judged.push((lane.name.to_string(), why));
            }
        }
        row
    }

    fn median(&self, side: &str) -> Option<f64> {
        self.sides
            .iter()
            .find(|(n, _)| *n == side)
            .and_then(|(_, s)| s.stats())
            .map(|s| s.median)
    }

    /// As the gate reads it. A WRONG side has no time there either; the
    /// run fails on it apart from the gate.
    fn decided(&self) -> autogate::Program {
        autogate::Program {
            name: self.name.clone(),
            sides: self
                .sides
                .iter()
                .map(|(n, s)| {
                    let t = match s {
                        Side::Timed(st) => autogate::Timing::Timed {
                            median: st.median,
                            cv: st.cv,
                            samples: st.raw.clone(),
                        },
                        Side::Wrong(why) => autogate::Timing::Absent(format!("WRONG: {why}")),
                        Side::Absent(why) => autogate::Timing::Absent(why.clone()),
                    };
                    (n.to_string(), t)
                })
                .collect(),
            no_path: self.no_path.clone(),
            not_judged: self.not_judged.clone(),
            stage: self.stage.clone(),
            warmed: self
                .warmed
                .as_ref()
                .map(|w| (w.word().to_string(), w.said())),
        }
    }

    fn json(&self) -> serde_json::Value {
        let pairs = |list: &[(String, String)]| {
            list.iter()
                .map(|(n, s)| (n.clone(), serde_json::Value::from(s.as_str())))
                .collect::<serde_json::Map<_, _>>()
        };
        serde_json::json!({
            "name": self.name, "stresses": stresses(&self.name),
            "sides": self.sides.iter().map(|(n, s)| (n.to_string(), side_json(s))).collect::<serde_json::Map<_, _>>(),
            "notes": self.notes.iter().map(|(n, s)| (n.to_string(), serde_json::Value::from(s.as_str()))).collect::<serde_json::Map<_, _>>(),
            "no_path": pairs(&self.no_path), "not_judged": pairs(&self.not_judged),
            "stage": self.stage,
            "self_warmed": self.warmed.as_ref().map(Warmth::json),
            "deciding_runs": self.deciding,
            "best": self.decided().best().map(|b| b.0),
        })
    }
}

/// The line of what a command said that says what went wrong, for a reason:
/// cig's own errors have one before it that says only that something did.
fn error_line(s: &str) -> String {
    match s.lines().find(|l| l.starts_with("error")) {
        Some(l) => clip(l.trim()),
        None => first_line(s),
    }
}

/// The first line of what a command said, for a reason.
fn first_line(s: &str) -> String {
    clip(
        s.lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim(),
    )
}

/// Wait for what `cig run` on `auto` leaves behind. A script's first run
/// leaves a `.seen` mark beside the modules; its second starts `cig
/// __lower` as its last act, and that process holds a `.lowering` marker
/// while it works and takes both away when the module is kept. So after a
/// second run the lowering is over when neither is there: the `.seen`
/// mark covers the moment before the child has made its marker. A user's
/// runs are seconds apart; the harness's are not, so it waits, ten seconds
/// at most. Nothing is run and nothing is set.
fn settled(home: &Path) {
    fn marked(dir: &Path, depth: usize) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        entries.filter_map(|e| e.ok()).any(|e| {
            let p = e.path();
            if p.is_dir() {
                depth > 0 && marked(&p, depth - 1)
            } else {
                p.extension()
                    .is_some_and(|x| x == "lowering" || x == "seen")
            }
        })
    }
    let until = Instant::now() + Duration::from_secs(10);
    while marked(home, 6) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The order the sides of a round run in: turned by one each round, and
/// backwards every other round, so that no side always follows the same
/// one.
fn round_order(n: usize, round: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).map(|k| (k + round) % n).collect();
    if round % 2 == 1 {
        order.reverse();
    }
    order
}

/// Rounds over the sides that can still be timed: a round runs each once
/// ([`round_order`]), and the first round is thrown away. Every run's
/// output is held to `expect`; a side that prints anything else is WRONG
/// and is run no more. It stops at `runs` samples a side, or sooner once
/// every side has enough for the gate's test and the program has had
/// [`PER_SIDE`] for each of its sides.
fn rounds(
    lanes: &mut [Lane],
    runs: usize,
    expect: &str,
    mut command: impl FnMut(&Lane, usize) -> (Command, Option<PathBuf>),
) {
    let expect = lines(expect);
    let started = Instant::now();
    for round in 0..=runs.max(1) {
        let live = lanes.iter().filter(|l| l.ended.is_none()).count();
        if live == 0 {
            break;
        }
        let enough = lanes
            .iter()
            .filter(|l| l.ended.is_none())
            .all(|l| l.samples.len() >= benchgate::MIN_SAMPLES);
        if enough && started.elapsed() > PER_SIDE * live as u32 {
            break;
        }
        for k in round_order(lanes.len(), round) {
            let lane = &mut lanes[k];
            if lane.ended.is_some() {
                continue;
            }
            let (mut c, scratch) = command(lane, round);
            match measure(&mut c) {
                Ok(m) if lines(&m.stdout) == expect => {
                    if round > 0 {
                        lane.samples.push(m.ms);
                    }
                }
                Ok(m) => {
                    lane.ended = Some(Side::Wrong(format!(
                        "run {round} printed {:?}, not {:?}",
                        clip(&m.stdout),
                        clip(&expect)
                    )))
                }
                Err(e) => lane.ended = Some(Side::Wrong(e)),
            }
            if let Some(dir) = scratch {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

/// A file's sha256, hex.
fn sha256_of(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .map(|b| hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b)))
}

/// The medians of an earlier `bench --auto --json`, side by side.
fn medians_before(path: &Path) -> Result<Vec<autogate::Before>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(text.trim())
        .map_err(|e| format!("not bench --auto --json output: {e}"))?;
    if v["auto"] != true || !v["programs"].is_array() {
        return Err("not bench --auto --json output".into());
    }
    let mut out = Vec::new();
    for list in ["programs", "first"] {
        for p in v[list].as_array().into_iter().flatten() {
            let (Some(name), Some(sides)) = (p["name"].as_str(), p["sides"].as_object()) else {
                continue;
            };
            for (side, s) in sides {
                if let Some(ms) = s["median_ms"].as_f64() {
                    out.push(autogate::Before {
                        program: name.to_string(),
                        side: side.clone(),
                        ms,
                    });
                }
            }
        }
    }
    Ok(out)
}

/// The engines of a home's newest `n` runs, as cig's own records have
/// them, each with how many runs it had.
fn engines_of(
    cig: &Path,
    env: &dyn Fn(&mut Command, &Path),
    home: &Path,
    n: usize,
) -> Vec<(String, usize)> {
    let mut c = Command::new(cig);
    env(&mut c, home);
    c.current_dir(home).args(["--json", "runs"]);
    let said = c.stdout(Stdio::piped()).stderr(Stdio::null()).output();
    let runs = said
        .ok()
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok());
    let mut engines: Vec<(String, usize)> = Vec::new();
    // The newest record is first.
    for r in runs
        .as_ref()
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
        .take(n)
    {
        let engine = match &r["engine"] {
            serde_json::Value::Null => continue,
            e => e.to_string(),
        };
        match engines.iter_mut().find(|(e, _)| *e == engine) {
            Some((_, k)) => *k += 1,
            None => engines.push((engine, 1)),
        }
    }
    engines
}

/// `cigcompile bench --auto`: every path and what a user gets, measured
/// side by side on one cig, and held by `src/autogate.rs`.
pub fn auto(ctx: &Ctx, o: &AutoOpts) -> i32 {
    let (known_text, known_from) = match o.known {
        None => (
            KNOWN_GAPS.to_string(),
            "bench/auto.toml, as this cigcompile was built".to_string(),
        ),
        Some(p) => match std::fs::read_to_string(p) {
            Ok(t) => (t, p.display().to_string()),
            Err(e) => {
                eprintln!("bench: --known {}: {e}", p.display());
                return exit::USAGE;
            }
        },
    };
    let gaps = match autogate::Gaps::parse(&known_text) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("bench: --auto: {known_from}: {e}");
            return exit::USAGE;
        }
    };
    let before = match o.against.map(|p| (p, medians_before(p))) {
        None => Vec::new(),
        Some((_, Ok(b))) => b,
        Some((p, Err(e))) => {
            eprintln!("bench: --against {}: {e}", p.display());
            return exit::USAGE;
        }
    };
    let me = std::env::current_exe().expect("this program's path");
    let beside = me.parent().map(Path::to_path_buf).unwrap_or_default();
    let host = crate::runtime::host();
    let beside_cig = beside.join(format!("cig-runtime{}", std::env::consts::EXE_SUFFIX));
    let beside_cig = std::fs::canonicalize(&beside_cig).unwrap_or(beside_cig);
    // The cig is read, not held to the version this compiler pins: the
    // paths that only run it (`bytecode`, `warmed`, `run`) run whatever cig
    // it is, and the report says which. `compiled` builds on it, and that
    // build holds it to the pin.
    let cig_path = o
        .cig
        .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()))
        .unwrap_or_else(|| beside_cig.clone());
    let (cig_version, cig_sha256, runs_c, reads) = match std::fs::read(&cig_path) {
        Ok(bytes) => (
            cigscript::program::runtime_version(&bytes).unwrap_or_else(|| "unknown".into()),
            hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&bytes)),
            cigscript::program::runtime_runs(&bytes, cigscript::program::Stage::C),
            cigscript::program::runtime_bytecode(&bytes),
        ),
        Err(e) => {
            eprintln!(
                "bench: --auto: cannot read the cig {}: {e}\nbench: --auto: build cig-runtime beside this cigcompile, or give a cig with --cig",
                cig_path.display()
            );
            return exit::USAGE;
        }
    };
    // A pin ahead of cig's release: the release reads the bytecode before.
    let reads_other =
        (reads != u32::from(cigscript::cig_bytecode::FORMAT_VERSION)).then_some(reads);
    let conditions = Conditions::of(cig_sha256);
    // Which cig: cig's release for this machine, by the sha256 this
    // compiler pins; the one built beside this compiler; or another.
    let released = crate::digests::of(&crate::fetch::asset_file(host))
        .is_some_and(|d| d == conditions.runtime_sha256);
    let which = if released {
        "release"
    } else if cig_path == beside_cig {
        "main"
    } else {
        "other"
    };
    let cherry = beside.join(format!("cig-cherry{}", std::env::consts::EXE_SUFFIX));

    let all = the_set();
    for n in o.only {
        if !all.iter().any(|b| b.name == *n) {
            eprintln!("bench: --only {n}: no such benchmark");
            return exit::USAGE;
        }
    }
    let (mut set, others): (Vec<Loaded>, Vec<Loaded>) =
        all.into_iter().partition(|b| match o.only.is_empty() {
            true => !NO_COMPUTE.contains(&b.name.as_str()),
            false => o.only.contains(&b.name),
        });
    // One is timed in every run, for `cig run`'s later start, behind the programs
    // that were asked for if it isn't one of them.
    let starts = others.into_iter().find(|b| b.name == autogate::START);
    let is_extra = starts.is_some();
    set.extend(starts);

    let root = std::env::temp_dir().join(format!("cigcompile-bench-auto-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    // Every side's variables: a home of its own, the same short `PATH`, and
    // nothing that chooses an engine, a budget or a runtime. A user's shell
    // has none of those, and the paths are run with the user's settings
    // too, so a side differs from another only by the way it runs. Three
    // are set that a user's shell does not have, the same on every side:
    // the seal key in a file (never the keyring), no report, no doctor.
    let env = |c: &mut Command, home: &Path| {
        for v in NOT_INHERITED {
            c.env_remove(v);
        }
        if let Some(path) = SIDE_PATH {
            c.env("PATH", path);
        }
        c.env("HOME", home)
            .env("CIGSCRIPT_HOME", home.join(".cigscript"))
            .env("CIGO_HOME", home.join(".cig-orchestrator"))
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("CIG_SEAL_KEY", "file")
            .env("CIG_REPORTS", "never")
            .env("CIG_DOCTOR", "0")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null());
    };
    // One home for every plain build of the run, so a runtime a user's
    // build fetches is fetched once.
    let builder = root.join("builder");
    let mut user_runtime: Option<(PathBuf, String, String)> = None;
    // The engine, or engines, of each program's timed `run`s.
    let mut run_engines: Vec<String> = Vec::new();
    // Why no `cig-cherry` was put in the `run` side's home, where none was.
    let mut no_cherry_for_run: Option<String> = None;
    let mut work_n = 0usize;
    let mut rows: Vec<AutoRow> = Vec::new();
    for b in &set {
        let (name, source, expect, args) = (&b.name, &b.source, &b.expect, &b.args);
        let file = format!("{name}.cig");
        let base = root.join(name);
        let src = base.join("src");
        std::fs::create_dir_all(&src).expect("a temp folder");
        let script = src.join(&file);
        std::fs::write(&script, source).expect("write the script");
        // A folder of its own for every run, with the script in it.
        let mut fresh = || {
            work_n += 1;
            let work = base.join("work").join(work_n.to_string());
            std::fs::create_dir_all(&work).expect("a run folder");
            std::fs::write(work.join(&file), source).expect("the script");
            work
        };
        let home = |side: &str| base.join("home").join(side);
        // `cig <words> <script> [-- args]` in a fresh folder.
        let cig_cmd = |home: &Path, words: &[&str], work: &Path, script_args: bool| {
            let mut c = Command::new(&cig_path);
            env(&mut c, home);
            c.current_dir(work).args(words).arg(&file);
            if script_args && !args.is_empty() {
                c.arg("--").args(args);
            }
            c
        };
        // A run before anything is timed: its output is the `.expect` file's,
        // or the side is WRONG.
        let check = |mut c: Command, what: &str| -> Result<(), Side> {
            match measure(&mut c) {
                Err(e) => Err(Side::Wrong(format!("{what}: {e}"))),
                Ok(m) if lines(&m.stdout) != lines(expect) => Err(Side::Wrong(format!(
                    "{what} printed {:?}, not {:?}",
                    clip(&m.stdout),
                    clip(expect)
                ))),
                Ok(_) => Ok(()),
            }
        };
        // `cigcompile --json build <script> -o <program> <flags>`: what
        // was built (its runtime), or why not.
        let build = |home: &Path, out: &Path, flags: &[&std::ffi::OsStr]| {
            let mut c = Command::new(&me);
            env(&mut c, home);
            c.arg("--json")
                .arg("build")
                .arg(&script)
                .arg("-o")
                .arg(out)
                .args(flags);
            let out = c
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .map_err(|e| format!("the build did not start: {e}"))?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let said = |key: &str| {
                stdout
                    .lines()
                    .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                    .find(|v| v.get(key).is_some())
            };
            if !out.status.success() {
                // With `--json` a build says why it failed as a diagnostic
                // on standard output.
                let why = match said("message") {
                    // The hint is where a build says what it found and
                    // could not use (a release it could not fetch).
                    Some(d) => format!(
                        "{}: {}{}",
                        d["code"].as_str().unwrap_or("error"),
                        d["message"].as_str().unwrap_or_default(),
                        d["hint"]
                            .as_str()
                            .map(|h| format!(" ({})", h.chars().take(400).collect::<String>()))
                            .unwrap_or_default()
                    ),
                    None => {
                        let err = String::from_utf8_lossy(&out.stderr);
                        first_line(if err.trim().is_empty() { &stdout } else { &err })
                    }
                };
                return Err(format!("the build failed: {why}"));
            }
            Ok::<serde_json::Value, String>(said("program").unwrap_or(serde_json::Value::Null))
        };
        // The stage of a built program, from its own record.
        let stage_of =
            |program: &Path| crate::build::stage_at(program).map(|s| s.as_str().to_string());
        let exe = |side: &str| {
            base.join("bin")
                .join(format!("{name}-{side}{}", std::env::consts::EXE_SUFFIX))
        };
        // `cig-cherry` in a side's own cig home. `cig cherry warm` looks
        // for it on `PATH` and then there, and a run that has its script
        // compiled starts only one in cig's own places, of which that
        // folder is one: the one built beside this cigcompile is put
        // there.
        let put_cherry = |home: &Path| -> Result<(), String> {
            if !cherry.is_file() {
                return Err(format!(
                    "no cig-cherry beside this cigcompile ({})",
                    cherry.display()
                ));
            }
            let bin = home.join(".cigscript").join("bin");
            let placed = bin.join(format!("cig-cherry{}", std::env::consts::EXE_SUFFIX));
            std::fs::create_dir_all(&bin)
                .and_then(|()| {
                    #[cfg(unix)]
                    {
                        std::os::unix::fs::symlink(&cherry, &placed)
                    }
                    #[cfg(not(unix))]
                    {
                        std::fs::copy(&cherry, &placed).map(|_| ())
                    }
                })
                .map_err(|e| format!("cig-cherry could not be put in the side's home: {e}"))
        };

        // bytecode: the module kept by one run on the VM, then `cig run
        // --engine vm` with native code off. The flag is what makes it this
        // path on any cig: a cig whose `auto` is the default runs a kept
        // module on the VM by itself, and cig 1.25.0 as released, whose
        // default is the tree-walker, does not.
        let mut bytecode = Lane::new(
            "bytecode",
            home("bytecode"),
            How::Cig {
                before: &["--engine", "vm"],
                set: Some(("CIG_NATIVE", "0")),
            },
        );
        let mut kept = cig_cmd(&bytecode.home, &["run", "--engine", "vm"], &fresh(), true);
        kept.env(WARM, TIMED_WARM);
        bytecode.ended = check(kept, "the run that keeps the module").err();

        // warmed: the module kept, `cig cherry warm`, then `cig run`,
        // with `cig-cherry` in the side's home ([`put_cherry`]).
        let mut warmed = Lane::new(
            "warmed",
            home("warmed"),
            How::Cig {
                before: &[],
                set: None,
            },
        );
        warmed.ended = put_cherry(&warmed.home).err().map(Side::Absent);
        if warmed.ended.is_none() {
            let mut kept = cig_cmd(&warmed.home, &["run", "--engine", "vm"], &fresh(), true);
            kept.env(WARM, TIMED_WARM);
            warmed.ended = check(kept, "the run that keeps the module").err();
        }
        if warmed.ended.is_none() {
            let mut c = cig_cmd(&warmed.home, &["cherry", "warm"], &fresh(), false);
            match c.stdout(Stdio::piped()).stderr(Stdio::piped()).output() {
                Ok(out) if out.status.success() => {
                    let said = first_line(&String::from_utf8_lossy(&out.stdout));
                    // Nothing to warm: the runs that follow are `cig run`
                    // again. They are timed and shown, and are no path.
                    if !said.starts_with("warmed ") {
                        warmed.no_path =
                            Some("`cig cherry warm` found nothing to warm".to_string());
                    }
                    warmed.note = Some(said);
                }
                Ok(out) => {
                    warmed.ended = Some(Side::Absent(format!(
                        "cig cherry warm: exit {}: {}",
                        out.status
                            .code()
                            .map_or("by a signal".to_string(), |c| c.to_string()),
                        error_line(&String::from_utf8_lossy(&out.stderr))
                    )))
                }
                Err(e) => {
                    warmed.ended = Some(Side::Absent(format!("cig cherry warm did not start: {e}")))
                }
            }
        }

        // compiled: `cigcompile build --stage c --runtime CIG`.
        let mut compiled = Lane::new("compiled", home("compiled"), How::Program(exe("c")));
        if !runs_c {
            compiled.ended = Some(Side::Absent(format!(
                "its runtime, cig {cig_version} ({which}), runs no stage c program"
            )));
        } else {
            let flags: [&std::ffi::OsStr; 4] = [
                "--stage".as_ref(),
                "c".as_ref(),
                "--runtime".as_ref(),
                cig_path.as_os_str(),
            ];
            match build(&compiled.home, &exe("c"), &flags) {
                Ok(_) => {
                    compiled.note = Some(format!(
                        "a stage {} program",
                        stage_of(&exe("c")).as_deref().unwrap_or("?")
                    ))
                }
                Err(e) => compiled.ended = Some(Side::Absent(e)),
            }
        }

        // run: what a user gets from `cig run`, after `settle` runs of it
        // and nothing else, with `cig-cherry` where an installer puts it.
        // Without one the side runs all the same, and nothing warms it.
        // From the second run on, each waits for the lowering it left
        // behind, and each is told to wait for the compiler it starts
        // ([`SETTLING_WARM`]): with [`SETTLE`] of them a script that is
        // worth compiling has had itself compiled, and has run once on
        // what was kept.
        let mut run = Lane::new(
            "run",
            home("run"),
            How::Cig {
                before: &[],
                set: None,
            },
        );
        if let Err(why) = put_cherry(&run.home) {
            no_cherry_for_run.get_or_insert(why);
        }
        // The home is there to be asked about, whatever was put in it and
        // however few runs settle it.
        let _ = std::fs::create_dir_all(&run.home);
        for i in 1..=o.settle {
            let mut c = cig_cmd(&run.home, &["run"], &fresh(), true);
            c.env(WARM, SETTLING_WARM);
            if let Err(wrong) = check(c, &format!("settling run {i}")) {
                run.ended = Some(wrong);
                break;
            }
            if i >= 2 {
                settled(&run.home);
            }
        }
        // And then until its runs have decided between the native code
        // they had made and the bytecode: a run that draws its path is
        // neither of the two, and a user has seen the last of them after
        // a script's first runs.
        while run.ended.is_none() && run.deciding < DECIDING {
            let open = tin_said(&cig_path, &env, &run.home).is_some_and(|tin| tin.open > 0);
            if !open {
                break;
            }
            run.deciding += 1;
            let mut c = cig_cmd(&run.home, &["run"], &fresh(), true);
            c.env(WARM, SETTLING_WARM);
            if let Err(wrong) = check(c, &format!("deciding run {}", run.deciding)) {
                run.ended = Some(wrong);
            }
        }
        // What the side's tin keeps of native code now, before anything
        // is timed ([`Warmth`]).
        let native_before = run
            .ended
            .is_none()
            .then(|| tin_said(&cig_path, &env, &run.home).map(|tin| tin.native));

        // build: what a user gets from `cigcompile build`, no flag, and
        // whatever runtime it finds or fetches. It is judged only when
        // that runtime is the cig the paths run on.
        let mut built = Lane::new("build", home("build"), How::Program(exe("u")));
        let mut stage = None;
        match build(&builder, &exe("u"), &[]) {
            Ok(said) => {
                stage = stage_of(&exe("u"));
                let took = said["runtime"]["path"].as_str().map(PathBuf::from);
                let version = said["runtime"]["cig"].as_str().unwrap_or("unknown");
                let sha = took.as_deref().and_then(sha256_of);
                built.note = Some(format!(
                    "a stage {} program on cig {version}",
                    stage.as_deref().unwrap_or("?")
                ));
                let short = |s: &str| s[..s.len().min(12)].to_string();
                match (&took, &sha) {
                    (Some(p), Some(sha)) => {
                        if *sha != conditions.runtime_sha256 {
                            built.not_judged = Some(format!(
                                "its runtime is cig {version}, sha256 {}, and the paths ran on sha256 {}",
                                short(sha),
                                short(&conditions.runtime_sha256)
                            ));
                        } else if let Some(reads) = reads_other {
                            built.not_judged = Some(format!(
                                "its runtime, cig {version}, reads bytecode {reads}, and this cigcompile writes {}: a build is a stage a program there, whatever a faster path would give",
                                cigscript::cig_bytecode::FORMAT_VERSION
                            ));
                        }
                        if user_runtime.is_none() {
                            user_runtime = Some((p.clone(), version.to_string(), sha.clone()));
                        }
                    }
                    _ => {
                        built.not_judged =
                            Some("the build's record names no runtime that can be read".to_string())
                    }
                }
            }
            Err(e) => built.ended = Some(Side::Absent(e)),
        }

        let mut lanes = vec![bytecode, warmed, compiled, run, built];
        rounds(&mut lanes, o.runs, expect, |lane, _| {
            let work = fresh();
            let mut c = match &lane.how {
                How::Cig { before, set } => {
                    let mut words = vec!["run"];
                    words.extend_from_slice(before);
                    let mut c = cig_cmd(&lane.home, &words, &work, true);
                    if let Some((k, v)) = set {
                        c.env(k, v);
                    }
                    c
                }
                How::Program(p) => {
                    let mut c = Command::new(p);
                    env(&mut c, &lane.home);
                    c.current_dir(&work).args(args);
                    c
                }
            };
            // No timed run starts a compiler, on any side.
            c.env(WARM, TIMED_WARM).stdin(Stdio::null());
            (c, Some(work))
        });
        // What `run` was timed with, asked of cig when its last timed run
        // is over: what its tin keeps of native code now, held to what it
        // kept before the first; and, where it keeps none, whether a
        // compiler was handed the profile its runs kept.
        let warmth = match native_before {
            Some(before) if lanes.iter().any(|l| l.name == "run" && l.ended.is_none()) => {
                let run_home = home("run");
                let after = tin_said(&cig_path, &env, &run_home);
                let mut c = cig_cmd(&run_home, &["__feedback", "--kept"], &fresh(), false);
                let kept = c
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .output()
                    .ok()
                    .filter(|out| out.status.success())
                    .and_then(|out| kept_said(&String::from_utf8_lossy(&out.stdout)));
                let failure = after.as_ref().and_then(|tin| warm_failure(&tin.dir));
                Some(Warmth::of(before, after.as_ref(), kept.as_ref(), failure))
            }
            _ => None,
        };
        // Which engine a user's timed runs were on, as cig's own records
        // say: the newest as many as were timed.
        if let Some(run) = lanes
            .iter_mut()
            .find(|l| l.name == "run" && l.ended.is_none())
        {
            let timed = run.samples.len();
            let engines = engines_of(&cig_path, &env, &run.home, timed);
            if !engines.is_empty() {
                let parts: Vec<String> = engines
                    .iter()
                    .map(|(e, n)| format!("{e} in {n} of its {timed} timed runs"))
                    .collect();
                run_engines.push(
                    engines
                        .iter()
                        .map(|(e, _)| e.as_str())
                        .collect::<Vec<_>>()
                        .join(" and "),
                );
                run.note = Some(format!(
                    "{}{}",
                    parts.join(", "),
                    if engines.len() > 1 {
                        ": NOT ALL ON ONE ENGINE"
                    } else {
                        ""
                    }
                ));
            }
        }
        let mut row = AutoRow::of(name, lanes, stage);
        row.warmed = warmth;
        rows.push(row);
        // The homes and the programs of this benchmark are done with; the
        // script stays for the runs once, below.
        for dir in ["home", "bin", "work"] {
            let _ = std::fs::remove_dir_all(base.join(dir));
        }
    }

    let start = rows.iter().find(|r| r.name == autogate::START);
    let start = start.map(AutoRow::decided);
    let extra = if is_extra { rows.pop() } else { None };

    // A script run once: the shortest programs of the run, each sample the
    // first run ever in an empty home, on `auto` and with `--engine vm`.
    let mut shortest: Vec<(&Loaded, f64)> = set
        .iter()
        .zip(&rows)
        .filter_map(|(b, r)| Some((b, r.median("run").or(r.median("bytecode"))?)))
        .collect();
    shortest.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut once: Vec<AutoRow> = Vec::new();
    for (b, _) in shortest.into_iter().take(RUN_ONCE) {
        let file = format!("{}.cig", b.name);
        let base = root.join(&b.name);
        let mut n = 0usize;
        let mut lanes = vec![
            Lane::new(
                autogate::FIRST,
                base.join("once"),
                How::Cig {
                    before: &[],
                    set: None,
                },
            ),
            Lane::new(
                autogate::FIRST_VM,
                base.join("once"),
                How::Cig {
                    before: &["--engine", "vm"],
                    set: None,
                },
            ),
        ];
        rounds(&mut lanes, o.runs, &b.expect, |lane, _| {
            n += 1;
            // The home and the folder are this one run's.
            let scratch = lane.home.join(n.to_string());
            let work = scratch.join("work");
            std::fs::create_dir_all(&work).expect("a run folder");
            std::fs::write(work.join(&file), &b.source).expect("the script");
            let How::Cig { before, .. } = &lane.how else {
                unreachable!("a run once is cig's");
            };
            let mut c = Command::new(&cig_path);
            env(&mut c, &scratch.join("home"));
            c.current_dir(&work).arg("run").args(*before).arg(&file);
            if !b.args.is_empty() {
                c.arg("--").args(&b.args);
            }
            c.env(WARM, TIMED_WARM);
            (c, Some(scratch))
        });
        once.push(AutoRow::of(&b.name, lanes, None));
    }
    let _ = std::fs::remove_dir_all(&root);

    let run = autogate::Run {
        arch: std::env::consts::ARCH.to_string(),
        cig: which.to_string(),
        version: cig_version.clone(),
        whole: o.only.is_empty(),
        programs: rows.iter().map(AutoRow::decided).collect(),
        start,
        first: once.iter().map(AutoRow::decided).collect(),
        before,
    };
    let report = autogate::decide(&run, &gaps);
    let short = |s: &str| s[..s.len().min(16)].to_string();
    // What was the same of every program, counted: a note of a side, or
    // the stage built.
    let counted = |items: Vec<String>| -> String {
        let mut kinds: Vec<(String, usize)> = Vec::new();
        for item in items {
            match kinds.iter_mut().find(|(k, _)| *k == item) {
                Some((_, n)) => *n += 1,
                None => kinds.push((item, 1)),
            }
        }
        kinds
            .iter()
            .map(|(k, n)| format!("{k} ({n} program{})", if *n == 1 { "" } else { "s" }))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let note_of = |r: &AutoRow, side: &str| {
        r.notes
            .iter()
            .find(|(n, _)| *n == side)
            .map(|(_, note)| note.clone())
    };
    let mixed: Vec<&str> = rows
        .iter()
        .filter(|r| note_of(r, "run").is_some_and(|n| n.contains("NOT ALL ON ONE ENGINE")))
        .map(|r| r.name.as_str())
        .collect();
    let mut said = vec![
        conditions.line(&cig_version),
        format!(
            "the paths run on {} ({which}): cig {cig_version}, sha256 {}",
            cig_path.display(),
            short(&conditions.runtime_sha256)
        ),
        match &user_runtime {
            Some((p, v, sha)) => format!(
                "a plain `cigcompile build` took {}: cig {v}, sha256 {}: {}",
                p.display(),
                short(sha),
                if *sha == conditions.runtime_sha256 {
                    "the cig the paths ran on"
                } else {
                    "ANOTHER cig than the paths ran on, so `build` is not judged"
                }
            ),
            None => "a plain `cigcompile build` built nothing".to_string(),
        },
        format!(
            "a plain `cigcompile build` made: {}",
            match counted(rows.iter().filter_map(|r| note_of(r, "build")).collect()) {
                s if s.is_empty() => "nothing".to_string(),
                s => s,
            }
        ),
        format!(
            "cig-cherry: {}",
            if cherry.is_file() {
                cherry.display().to_string()
            } else {
                "none beside this cigcompile".to_string()
            }
        ),
        format!(
            "settle: {} run{} of `cig run` before `run` is timed, each with {WARM}={SETTLING_WARM} (a run that has its script compiled waits for the compiler), and {}; up to {} samples a side, after a round that is thrown away, a program's sides run by run in turn, the order turned by one each round and backwards every other round",
            o.settle,
            if o.settle == 1 { "" } else { "s" },
            match &no_cherry_for_run {
                None => "cig-cherry in that side's home, as in `warmed`'s".to_string(),
                Some(why) => format!("no cig-cherry put in that side's home: {why}"),
            },
            o.runs.max(1)
        ),
        deciding_line(&rows),
        format!(
            "every timed run, of every side, and the run that keeps the module for `bytecode` and `warmed`, has {WARM}={TIMED_WARM}: none starts a compiler and none is timed by cig itself; native code that is kept is used, unless the script's own runs were slower with it"
        ),
        warmed_line(&rows),
        format!(
            "every side runs in a home of its own{}, without the caller's {}, and with CIG_SEAL_KEY=file, CIG_REPORTS=never and CIG_DOCTOR=0, which a user's shell does not set; `bytecode` alone sets CIG_NATIVE=0 and passes `--engine vm`",
            SIDE_PATH.map(|p| format!(" with PATH={p}")).unwrap_or_default(),
            NOT_INHERITED.join(", ")
        ),
        match counted(run_engines) {
            s if s.is_empty() => "`run`: cig keeps no record of which engine ran".to_string(),
            s => format!("`run`, by cig's own records: {s}"),
        },
        format!(
            "known gaps: {known_from} ({} row{})",
            gaps.rows.len(),
            if gaps.rows.len() == 1 { "" } else { "s" }
        ),
    ];
    if !mixed.is_empty() {
        said.push(format!(
            "`run` was NOT ALL ON ONE ENGINE on {}: its time is of two ways to run, and more settling runs would give one",
            mixed.join(", ")
        ));
    }
    if o.settle < 2 {
        said.push(
            "with fewer than two settling runs a script's second run is one of `run`'s timed runs: where the script is longer than 4 KiB it leaves cig's lowering of the script behind as a process of its own, as a user's second run does"
                .to_string(),
        );
    }
    if let Some(p) = o.against {
        said.push(format!("the run before: {}", p.display()));
    }
    let text = autogate::render(&run, &report, &gaps, &said, o.markdown);
    let failures = report.failures(&run, &gaps);
    if ctx.json {
        let runtime_json = |p: &Path, v: &str, sha: &str| serde_json::json!({"path": p.to_string_lossy(), "version": v, "sha256": sha});
        println!(
            "{}",
            serde_json::json!({
                "auto": true, "runs": o.runs.max(1), "settle": o.settle,
                "settling_warm": SETTLING_WARM, "timed_warm": TIMED_WARM,
                "self_warmed": warmed_json(&rows),
                "arch": run.arch, "whole": run.whole,
                "cigcompile": env!("CARGO_PKG_VERSION"),
                "cig": {"which": which, "path": cig_path.to_string_lossy(), "version": cig_version,
                        "sha256": conditions.runtime_sha256, "runs_stage_c": runs_c},
                "build_runtime": user_runtime.as_ref().map(|(p, v, sha)| runtime_json(p, v, sha)),
                "cig_cherry": cherry.is_file().then(|| cherry.to_string_lossy().into_owned()),
                "conditions": {"cpu": conditions.cpu, "cores": conditions.cores, "kernel": conditions.kernel,
                               "governor": conditions.governor, "seal_key": conditions.seal_key,
                               "path": SIDE_PATH, "not_inherited": NOT_INHERITED},
                "known_gaps": known_from,
                "against": o.against.map(|p| p.to_string_lossy().into_owned()),
                "programs": rows.iter().map(AutoRow::json).collect::<Vec<_>>(),
                "start": extra.as_ref().map(AutoRow::json),
                "first": once.iter().map(AutoRow::json).collect::<Vec<_>>(),
                "gate": report.json(&run, &gaps),
            })
        );
        eprintln!("{text}");
    } else {
        println!("{text}");
    }
    let mut wrong = false;
    for r in rows.iter().chain(&extra).chain(&once) {
        for (side, s) in &r.sides {
            if let Side::Wrong(why) = s {
                eprintln!("bench: {} ({side}) is WRONG: {why}", r.name);
                wrong = true;
            }
        }
    }
    auto_exit(wrong || !failures.is_empty(), report.undecided())
}

/// The programs whose `run` is in each state ([`Warmth::key`]), in the
/// set's order. The count of the ones that warmed themselves is of the
/// state that was timed, as each row holds it, and of nothing else.
fn warmed_by_state(rows: &[AutoRow]) -> Vec<(&'static str, Vec<&str>)> {
    let mut states: Vec<(&'static str, Vec<&str>)> = Vec::new();
    for r in rows {
        let Some(w) = &r.warmed else { continue };
        match states.iter_mut().find(|(k, _)| *k == w.key()) {
            Some((_, names)) => names.push(&r.name),
            None => states.push((w.key(), vec![&r.name])),
        }
    }
    states
}

/// The line of the conditions that counts them.
fn warmed_line(rows: &[AutoRow]) -> String {
    let states = warmed_by_state(rows);
    let of = |key: &str| {
        states
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, names)| names.clone())
            .unwrap_or_default()
    };
    let asked: usize = rows.iter().filter(|r| r.warmed.is_some()).count();
    let list = |names: &[&str]| match names.is_empty() {
        true => String::new(),
        false => format!(" ({})", names.join(", ")),
    };
    let (native, nothing) = (of("native"), of("nothing-pays"));
    let mut line = format!(
        "`run` was timed with native code its own runs had compiled on {} of {asked} program{}{}, as `cig --json tin` counts what each home keeps before its timed runs and after them; a compiler was asked and found nothing that pays on {}{}",
        native.len(),
        if asked == 1 { "" } else { "s" },
        list(&native),
        nothing.len(),
        list(&nothing)
    );
    for (key, what) in [
        (
            "slower",
            "its runs had it compiled, were slower with that and went back to the bytecode on",
        ),
        ("failed", "a compiler FAILED on"),
        ("changed", "what was kept CHANGED while it was timed on"),
        ("unsaid", "this cig does not say on"),
    ] {
        let names = of(key);
        if !names.is_empty() {
            line.push_str(&format!("; {what} {}{}", names.len(), list(&names)));
        }
    }
    line
}

/// The line that says how many more runs the scripts took to decide
/// between the native code they had made and their bytecode.
fn deciding_line(rows: &[AutoRow]) -> String {
    let mut took: Vec<(usize, &str)> = rows
        .iter()
        .filter(|r| r.deciding > 0)
        .map(|r| (r.deciding, r.name.as_str()))
        .collect();
    took.sort_by(|a, b| b.cmp(a));
    let each: Vec<String> = took
        .iter()
        .map(|(runs, name)| format!("{name} {runs}"))
        .collect();
    match took.iter().find(|(runs, _)| *runs >= DECIDING) {
        _ if took.is_empty() => {
            "after those, no script had still to decide between native code and its bytecode"
                .to_string()
        }
        None => format!(
            "after those, `run` ran on until the script's own runs had decided between its native code and its bytecode, {DECIDING} times at the most: {}",
            each.join(", ")
        ),
        Some((_, name)) => format!(
            "after those, `run` ran on until the script's own runs had decided between its native code and its bytecode, and {name} had NOT DECIDED after {DECIDING}: {}",
            each.join(", ")
        ),
    }
}

/// The same for `--json`: the names in each state.
fn warmed_json(rows: &[AutoRow]) -> serde_json::Value {
    warmed_by_state(rows)
        .into_iter()
        .map(|(key, names)| (key.to_string(), serde_json::json!(names)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// What an `--auto` run exits with: a failure is a failure whatever the
/// noise; a run that failed nothing and decided nothing says so with a
/// code of its own.
fn auto_exit(failed: bool, undecided: bool) -> i32 {
    if failed {
        exit::DIFFERS
    } else if undecided {
        UNDECIDED
    } else {
        exit::OK
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `cig __feedback --kept` prints, read: no profile, no module,
    /// a profile no compiler was handed, one a compiler judged, and
    /// anything else, which is no answer.
    #[test]
    fn auto_reads_what_cig_says_of_a_kept_profile() {
        assert_eq!(kept_said("kept: none\n"), Some(Kept::NoProfile));
        assert_eq!(
            kept_said("kept: no module: the lowering does not take it yet: a burn\n"),
            Some(Kept::NoModule(
                "the lowering does not take it yet: a burn".to_string()
            ))
        );
        let head = |judged: &str| {
            format!("kept: module={} judged={judged} maker=- quantum=16381 window=256 warm=4 bytes=212\n", "1".repeat(64))
        };
        assert_eq!(
            kept_said(&format!(
                "{}fn0 - reached\nfn1 fib samples=2^3\n  0 steps loop 2^3\nfn2 go samples=2^5 settled\n  7 add operands int int\n",
                head("-")
            )),
            Some(Kept::Profile {
                judged: false,
                most: Some(5)
            })
        );
        // A record's line is no function's: what it holds is not a count
        // of samples in a function.
        assert_eq!(
            kept_said(&format!(
                "{}fn0 - reached\n  3 call samples=2^9\n",
                head(&"c".repeat(64))
            )),
            Some(Kept::Profile {
                judged: true,
                most: None
            })
        );
        for other in [
            "",
            "error: unrecognized subcommand '__feedback'\n",
            "kept: module=11 quantum=1\n",
        ] {
            assert_eq!(kept_said(other), None, "{other:?}");
        }
    }

    /// What `run` was timed with, from what cig said. Native code counts
    /// only where the tin kept it before the timed runs and after them.
    #[test]
    fn auto_says_what_run_was_timed_with_from_what_cig_said() {
        let judged = Kept::Profile {
            judged: true,
            most: Some(4),
        };
        let not_judged = Kept::Profile {
            judged: false,
            most: Some(2),
        };
        let tin = |native: u64| Tin {
            native,
            open: 0,
            slower: 0,
            dir: PathBuf::from("tin"),
        };
        assert_eq!(
            Warmth::of(Some(1), Some(&tin(1)), Some(&judged), None),
            Warmth::Native(1)
        );
        // It is there, and the script runs without it.
        let back = Tin {
            slower: 1,
            ..tin(1)
        };
        let w = Warmth::of(Some(1), Some(&back), Some(&judged), None);
        assert_eq!(w, Warmth::Slower(1));
        assert_eq!(w.said(), "timed on its bytecode: its own runs had it compiled (1 entry kept) and were slower with that, so cig runs it without");
        // Kept by the settling runs and gone when the timed runs were
        // over, or the other way round: not the state that was timed.
        for (before, after) in [(1, 0), (0, 1), (1, 2)] {
            let w = Warmth::of(Some(before), Some(&tin(after)), Some(&judged), None);
            assert_eq!(w, Warmth::Changed { before, after });
            assert!(!w.native(), "{w:?}");
        }
        assert_eq!(
            Warmth::of(Some(0), Some(&tin(0)), Some(&judged), None),
            Warmth::NothingPays
        );
        assert_eq!(
            Warmth::of(
                Some(0),
                Some(&tin(0)),
                Some(&judged),
                Some("no answer in time".into())
            ),
            Warmth::Failed("no answer in time".into())
        );
        // A failure the tin keeps says nothing of a profile no compiler
        // was handed.
        let w = Warmth::of(
            Some(0),
            Some(&tin(0)),
            Some(&not_judged),
            Some("old".into()),
        );
        assert_eq!(
            w.said(),
            "no compiler was asked: its runs kept a profile that no compiler has judged, in which the most samples a run took in one function is 2^2"
        );
        assert_eq!(
            Warmth::of(Some(0), Some(&tin(0)), Some(&Kept::NoProfile), None).said(),
            "no compiler was asked: its runs kept no profile"
        );
        // A cig whose `tin` counts no native code, before or after.
        for (before, after) in [(None, None), (Some(0), None), (None, Some(1))] {
            let w = Warmth::of(before, after.map(tin).as_ref(), Some(&judged), None);
            assert_eq!(w.key(), "unsaid", "{before:?} {after:?}");
            assert!(!w.native());
        }
        assert_eq!(
            Warmth::of(Some(0), Some(&tin(0)), None, None).key(),
            "unsaid"
        );
        // Only one state is native code that was there.
        let states = [
            Warmth::Native(2),
            Warmth::Slower(1),
            Warmth::NothingPays,
            Warmth::Failed("x".into()),
            Warmth::NotAsked("x".into()),
            Warmth::Changed {
                before: 1,
                after: 0,
            },
            Warmth::Unsaid("x".into()),
        ];
        let native: Vec<&str> = states
            .iter()
            .filter(|w| w.native())
            .map(Warmth::key)
            .collect();
        assert_eq!(native, ["native"]);
        assert_eq!(
            states.iter().map(Warmth::word).collect::<Vec<_>>(),
            [
                "yes",
                "and back",
                "nothing pays",
                "FAILED",
                "no",
                "CHANGED",
                "-"
            ]
        );
        assert_eq!(states[0].json()["entries_after"], 2);
        assert_eq!(states[5].json()["entries_before"], 1);
        assert_eq!(states[5].json()["native"], false);
        assert!(states[6].json()["entries_after"].is_null());
    }

    /// The conditions count the programs by the state each row holds.
    #[test]
    fn auto_counts_the_programs_that_warmed_themselves() {
        let row = |name: &str, warmed: Option<Warmth>| AutoRow {
            name: name.to_string(),
            warmed,
            ..AutoRow::default()
        };
        let rows = [
            row("fib", Some(Warmth::Native(1))),
            row(
                "hello",
                Some(Warmth::NotAsked("its runs kept no profile".into())),
            ),
            row("trees", Some(Warmth::NothingPays)),
            row("loop", Some(Warmth::Native(1))),
            row("wrong", None),
            row(
                "sieve",
                Some(Warmth::Changed {
                    before: 1,
                    after: 0,
                }),
            ),
            row("old", Some(Warmth::Unsaid("x".into()))),
            AutoRow {
                deciding: 41,
                ..row("richards", Some(Warmth::Slower(1)))
            },
        ];
        let line = warmed_line(&rows);
        assert!(
            line.starts_with(
                "`run` was timed with native code its own runs had compiled on 2 of 7 programs (fib, loop), "
            ),
            "{line}"
        );
        assert!(
            line.ends_with(
                "a compiler was asked and found nothing that pays on 1 (trees); its runs had it compiled, were slower with that and went back to the bytecode on 1 (richards); what was kept CHANGED while it was timed on 1 (sieve); this cig does not say on 1 (old)"
            ),
            "{line}"
        );
        assert_eq!(
            warmed_json(&rows),
            serde_json::json!({"native": ["fib", "loop"], "not-asked": ["hello"], "nothing-pays": ["trees"], "changed": ["sieve"], "unsaid": ["old"], "slower": ["richards"]})
        );
        assert_eq!(deciding_line(&rows), "after those, `run` ran on until the script's own runs had decided between its native code and its bytecode, 100 times at the most: richards 41");
        let most = AutoRow {
            deciding: DECIDING,
            ..row("csv", None)
        };
        assert!(deciding_line(&[most]).contains("csv had NOT DECIDED after 100"));
        assert!(deciding_line(&[row("hello", None)]).contains("no script had still to decide"));
        let none = warmed_line(&[row("hello", None)]);
        assert!(none.contains("on 0 of 0 programs, as"), "{none}");
    }

    /// The failure cig keeps for `cig doctor` is read from the tin's own
    /// folder: its last line is what failed.
    #[test]
    fn auto_reads_the_failure_a_tin_keeps() {
        use cigscript::burn::nativecache::{DIR, LAST_FAILURE};
        let tin = tempfile::tempdir().unwrap();
        assert_eq!(warm_failure(tin.path()), None);
        std::fs::create_dir_all(tin.path().join(DIR)).unwrap();
        std::fs::write(
            tin.path().join(DIR).join(LAST_FAILURE),
            "cig last failure 1\n1766400000\n/bin/cig-cherry\n/w/loop.cig\ncig-cherry gave no answer in 30 seconds\n",
        )
        .unwrap();
        assert_eq!(
            warm_failure(tin.path()).as_deref(),
            Some("cig-cherry gave no answer in 30 seconds")
        );
    }

    #[test]
    fn auto_rounds_turn_by_one_and_run_backwards_every_other_round() {
        assert_eq!(round_order(5, 0), [0, 1, 2, 3, 4]);
        assert_eq!(round_order(5, 1), [0, 4, 3, 2, 1]);
        assert_eq!(round_order(5, 2), [2, 3, 4, 0, 1]);
        assert_eq!(round_order(5, 3), [2, 1, 0, 4, 3]);
        // Over ten rounds no side always runs straight after the same one.
        for side in 0..5 {
            let mut before = std::collections::BTreeSet::new();
            for round in 0..10 {
                let order = round_order(5, round);
                let at = order.iter().position(|k| *k == side).unwrap();
                before.insert(order[(at + 4) % 5]);
            }
            assert!(before.len() > 1, "side {side} always follows {before:?}");
        }
        // Every round runs every side once.
        for round in 0..7 {
            let mut order = round_order(3, round);
            order.sort_unstable();
            assert_eq!(order, [0, 1, 2]);
        }
    }

    #[test]
    fn auto_settling_waits_for_the_seen_mark_and_for_the_lowering_marker() {
        for marker in ["0123.seen", "0123.lowering"] {
            let home = tempfile::tempdir().unwrap();
            let modules = home.path().join(".cigscript/tin/modules/01");
            std::fs::create_dir_all(&modules).unwrap();
            std::fs::write(modules.join("0123"), b"a module").unwrap();
            // Nothing is marked: there is nothing to wait for.
            let started = Instant::now();
            settled(home.path());
            assert!(started.elapsed() < Duration::from_millis(200), "{marker}");
            // The marker goes after 300 ms: the wait ends then, not before.
            let mark = modules.join(marker);
            std::fs::write(&mark, b"").unwrap();
            let gone = {
                let mark = mark.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(300));
                    std::fs::remove_file(mark).unwrap();
                })
            };
            let started = Instant::now();
            settled(home.path());
            let waited = started.elapsed();
            assert!(!mark.exists(), "{marker}: the wait ended with it there");
            assert!(waited >= Duration::from_millis(250), "{marker}: {waited:?}");
            assert!(waited < Duration::from_secs(5), "{marker}: {waited:?}");
            gone.join().unwrap();
        }
    }

    #[test]
    fn auto_exits_1_on_a_failure_4_when_it_decided_nothing_and_0_otherwise() {
        assert_eq!(auto_exit(false, false), 0);
        assert_eq!(auto_exit(false, true), UNDECIDED);
        assert_ne!(UNDECIDED, exit::USAGE, "a run that could not be made");
        assert_eq!(UNDECIDED, 4);
        assert_eq!(auto_exit(true, false), 1);
        assert_eq!(auto_exit(true, true), 1, "a failure is a failure");
    }

    #[test]
    fn auto_reads_the_medians_of_the_run_before() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("before.json");
        let write = |v: serde_json::Value| std::fs::write(&file, v.to_string()).unwrap();
        write(serde_json::json!({
            "auto": true,
            "programs": [{"name": "loop", "sides": {
                "run": {"median_ms": 22.5, "samples_ms": [22.0, 22.5, 23.0]},
                "compiled": {"median_ms": 7.5},
                "warmed": {"absent": "no cig-cherry"},
            }}],
            "first": [{"name": "loop", "sides": {"first": {"median_ms": 90.0}, "first-vm": {"wrong": "x"}}}],
        }));
        let got = medians_before(&file).unwrap();
        let of = |side: &str| {
            got.iter()
                .find(|b| b.program == "loop" && b.side == side)
                .map(|b| b.ms)
        };
        assert_eq!(of("run"), Some(22.5));
        assert_eq!(of("compiled"), Some(7.5));
        assert_eq!(of("first"), Some(90.0));
        // A side with no time in that run has none here.
        assert_eq!(of("warmed"), None);
        assert_eq!(of("first-vm"), None);
        assert_eq!(got.len(), 3);
        // `bench --json` of the set harness is another file.
        write(serde_json::json!({"stage": "A", "programs": []}));
        assert_eq!(
            medians_before(&file).unwrap_err(),
            "not bench --auto --json output"
        );
        std::fs::write(&file, "words").unwrap();
        assert!(medians_before(&file)
            .unwrap_err()
            .starts_with("not bench --auto --json output: "));
        assert!(medians_before(&dir.path().join("none.json")).is_err());
    }

    #[test]
    fn statistics_are_medians_and_spreads_and_a_noisy_side_says_so() {
        let s = Stats::of(&[10.0, 10.0, 10.1, 9.9, 10.0], None);
        assert_eq!(s.median, 10.0);
        assert!(!s.noisy(), "{s:?}");
        let n = Stats::of(&[10.0, 14.0, 7.0, 12.0, 9.0], Some(5));
        assert!(n.noisy(), "a CV over 5% is noisy: {n:?}");
        assert_eq!((n.p10, n.median, n.p90), (7.0, 10.0, 14.0));
        assert_eq!(n.rss, Some(5));
        assert_eq!(Stats::of(&[], None), Stats::default());
    }

    /// A child's peak memory is its own: neither what the bench holds when
    /// it starts the program (here a 96 MiB buffer, touched and kept) nor
    /// an earlier peak of the bench's (the same buffer, freed) shows in
    /// the child's row. The probe runs in a process of its own: beside
    /// this test the harness runs others that hold a runtime's bytes each.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_benchmarks_peak_memory_is_its_own_not_the_benchs() {
        let exe = std::env::current_exe().expect("the test binary");
        let out = Command::new(exe)
            .args([
                "--exact",
                "bench::tests::the_peak_probe_in_a_process_of_its_own",
                "--ignored",
                "--test-threads=1",
            ])
            .stdin(Stdio::null())
            .output()
            .expect("run the probe");
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && said.contains("1 passed"),
            "the probe failed or did not run:\n{said}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The probe `a_benchmarks_peak_memory_is_its_own_not_the_benchs` starts.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "started by a_benchmarks_peak_memory_is_its_own_not_the_benchs, alone in its process"]
    fn the_peak_probe_in_a_process_of_its_own() {
        const BIG: usize = 96 << 20;
        let quiet = |_: usize| {
            let mut c = Command::new("true");
            c.stdin(Stdio::null());
            c
        };
        let mut big = vec![0u8; BIG];
        for i in (0..BIG).step_by(4096) {
            big[i] = 1;
        }
        std::hint::black_box(&big);
        // Held: a forked child has it resident until it execs, so only a
        // reading of the program's own address space leaves it out.
        let held = peak_rss(quiet).expect("a peak on Linux");
        // What `wait4` says of the same child, for the record: it carries
        // the buffer, which is why it is not what the bench reads.
        let by_wait = peak_by_wait(&mut quiet(0));
        eprintln!("holding {BIG} bytes: the child's own peak {held}, by wait4 {by_wait:?}");
        if memory_at_exit(&mut quiet(0)).is_some() {
            assert!(
                held < (BIG as u64) / 2,
                "the child's peak is {held} bytes, which carries the {BIG} the bench holds"
            );
        } else {
            eprintln!(
                "this system does not let a process be traced by its parent: \
                 the child's peak, {held} bytes, carries what the bench holds"
            );
        }
        std::hint::black_box(&big);
        drop(big);
        // Freed: an earlier peak of the bench's is not the child's on
        // either road.
        let rss = peak_rss(quiet).expect("a peak on Linux");
        assert!(
            rss < (BIG as u64) / 2,
            "the child's peak is {rss} bytes, which carries the bench's own {BIG}"
        );
    }

    /// Compiled peak memory has an explicit budget (cig-compile#30), held
    /// to what the program has of its own at its peak: a hello over it is
    /// missed where it is held, one under it is met, however much of its
    /// file is mapped, and a hello with no figure has no row. The row says
    /// the peak, and what of it is its files' pages. It is held from the first cig
    /// after 1.21.0: on 1.21.0 as released the row is there and reads "not
    /// yet". Where the program could not be read at its exit the row says
    /// so and is not held to what `wait4` says.
    #[test]
    fn a_compiled_hello_over_its_memory_budget_is_missed() {
        let row = |memory: Option<Memory>, rss: Option<u64>| Row {
            name: "hello".into(),
            stage: None,
            build_ms: 1.0,
            bytes: 1,
            interpreted: Side::Timed(Stats::of(&[5.0], rss)),
            compiled: Side::Timed(Stats::of(&[4.0], rss)),
            interpreted_5x: None,
            compiled_5x: None,
            refs: Vec::new(),
            refs_5x: Vec::new(),
            allocs: [None, None],
            work: [None, None],
            compiled_memory: memory,
        };
        let peak_on = |memory, rss, runtime: &str| {
            budgets(&[row(memory, rss)], None, None, runtime)
                .into_iter()
                .find(|c| c.0 == "peak memory of a compiled hello")
        };
        let mem = |peak: u64, anon: u64, file: u64| Some(Memory { peak, anon, file });
        // A heap in 2 MiB pages: 6.6 MB of its own on 10.8 MB of its file.
        let over = peak_on(
            mem(17_400_000, 6_600_000, 10_800_000),
            Some(17_400_000),
            "1.22.0",
        )
        .expect("a row");
        assert_eq!(
            (over.3, over.4),
            (cfg!(target_os = "linux"), false),
            "{over:?}"
        );
        // One 2 MiB page of heap is over it, on however little of its file.
        let one = peak_on(mem(8_300_000, 2_300_000, 6_000_000), None, "1.22.0").expect("a row");
        assert!(!one.4, "{one:?}");
        // The same file's pages under a heap that starts small: met, and
        // the row says the parts. What `wait4` said of the run (the bench's
        // own 19.3 MB) is not what is held. Nor is the whole of a larger
        // file.
        let under = peak_on(
            mem(11_300_000, 700_000, 10_700_000),
            Some(19_300_000),
            "1.22.0",
        )
        .expect("a row");
        assert!(under.4, "{under:?}");
        assert!(
            under.2.starts_with("11.3 MB")
                && under.2.contains("0.7 MB of its own")
                && under.2.contains("10.7 MB of its files' pages"),
            "{under:?}"
        );
        let mapped = peak_on(mem(19_900_000, 500_000, 19_400_000), None, "1.22.0");
        assert!(mapped.as_ref().is_some_and(|row| row.4), "{mapped:?}");
        // The program could not be read at its exit: on Linux the row is
        // there, says so, and is not held to wait4's figure; elsewhere that
        // figure is the run's own and is shown.
        let unread = peak_on(None, Some(19_300_000), "1.22.0").expect("a row");
        assert_eq!((unread.3, unread.4), (false, false), "{unread:?}");
        assert!(unread.2.contains("19.3 MB"), "{unread:?}");
        if cfg!(target_os = "linux") {
            assert_eq!(verdict(&unread), "not measured");
        } else {
            assert_eq!(unread.2, "19.3 MB");
        }
        assert!(peak_on(None, None, "1.22.0").is_none());
        // cig 1.21.0 as released cannot meet it: the row is not held there
        let released = peak_on(
            mem(17_500_000, 6_600_000, 10_900_000),
            Some(17_500_000),
            "1.21.0",
        )
        .expect("a row");
        assert_eq!((released.3, released.4), (false, false), "{released:?}");
        assert_eq!(verdict(&released), "not yet");
        assert!(released.1.contains("after 1.21.0"), "{released:?}");
        for (v, small) in [
            ("1.21.0", false),
            ("1.20.9", false),
            ("1.21.1", true),
            ("1.22.0", true),
            ("2.0.0", true),
            ("1.22.0-rc.1", true),
            ("nonsense", false),
        ] {
            assert_eq!(heap_starts_small(v), small, "{v}");
        }
    }

    /// A `status` file gives the three figures in kB; without one of them
    /// there is no reading, and shared-memory pages count with the files'.
    #[test]
    fn a_status_file_is_read_for_its_peak_its_own_and_its_files() {
        let text = "Name:\tcig\nVmPeak:\t 1052304 kB\nVmHWM:\t    7216 kB\nVmRSS:\t    7100 kB\n\
RssAnon:\t     948 kB\nRssFile:\t    6268 kB\nRssShmem:\t       4 kB\nThreads:\t1\n";
        let m = Memory::parse(text).expect("a reading");
        assert_eq!(
            m,
            Memory {
                peak: 7216 * 1024,
                anon: 948 * 1024,
                file: 6272 * 1024
            }
        );
        assert_eq!(m.own(), 948 * 1024);
        assert!(Memory::parse(&text.replace("RssAnon", "RssAnom")).is_none());
        assert!(Memory::parse(&text.replace("    7216 kB", "    lots kB")).is_none());
        assert!(Memory::parse("").is_none());
        // An older kernel has no RssShmem line: the files' pages are RssFile.
        let old = Memory::parse(&text.replace("RssShmem:\t       4 kB\n", "")).expect("a reading");
        assert_eq!(old.file, 6268 * 1024);
    }

    /// A process's memory is read at its exit: a program that does nothing
    /// holds little of its own, and one that fills a 32 MiB buffer holds
    /// that much, whatever of its file is resident. A command that fails
    /// has no reading.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_is_read_at_its_exit_for_what_is_its_own() {
        let Some(small) = memory_at_exit(Command::new("true").stdin(Stdio::null())) else {
            // A system that does not let a process be traced by its parent
            // (a locked-down container): nothing to hold here.
            eprintln!("skipped: this system gave no reading at a process's exit");
            return;
        };
        assert!(small.own() < 4 << 20, "{small:?}");
        assert!(small.peak >= small.own(), "{small:?}");
        let big = memory_at_exit(
            Command::new("dd")
                .args(["if=/dev/zero", "of=/dev/null", "bs=32M", "count=1"])
                .stdin(Stdio::null()),
        )
        .expect("a reading");
        assert!(big.own() >= 24 << 20, "{big:?}");
        assert!(memory_at_exit(Command::new("false").stdin(Stdio::null())).is_none());
    }

    /// What a program touched is its peak in 4 KiB pages. The program
    /// here asks for 2 MiB pages and writes one byte in each of sixteen:
    /// with transparent huge pages off it holds sixteen small pages of
    /// them, whatever the kernel would have given it, and where the
    /// kernel does give 2 MiB pages its resident set carries all sixteen.
    /// The program is this test binary running the probe below.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_a_program_touched_is_not_rounded_to_huge_pages() {
        let program = || {
            let mut c = Command::new(std::env::current_exe().expect("the test binary"));
            c.args([
                "--exact",
                "bench::tests::a_program_that_touches_sixteen_huge_pages",
                "--ignored",
                "--test-threads=1",
            ])
            .stdin(Stdio::null());
            c
        };
        let Some(as_is) = read_at_exit(&mut program(), false) else {
            // A system that does not let a process be traced by its parent.
            eprintln!("skipped: this system gave no reading at a process's exit");
            return;
        };
        let Some(small) = read_at_exit(&mut program(), true) else {
            eprintln!("skipped: this kernel cannot turn transparent huge pages off for a process");
            return;
        };
        eprintln!(
            "sixteen bytes, 2 MiB apart: {} bytes of its own as this system pages it, {} touched",
            as_is.own(),
            small.own()
        );
        // Sixteen 4 KiB pages and the test harness, not sixteen 2 MiB pages.
        assert!(small.own() < 16 << 20, "{small:?}");
        assert!(touched_peak(&mut program()).is_some());
        // Where this kernel gave the 2 MiB pages, the resident set carries
        // them and the touched figure does not.
        if as_is.own() >= 32 << 20 {
            assert!(
                small.own() + (16 << 20) < as_is.own(),
                "{small:?} against {as_is:?}"
            );
        }
    }

    /// The program `what_a_program_touched_is_not_rounded_to_huge_pages` runs.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "started by what_a_program_touched_is_not_rounded_to_huge_pages, as its program"]
    fn a_program_that_touches_sixteen_huge_pages() {
        const HUGE: usize = 2 << 20;
        const PAGES: usize = 16;
        // SAFETY: an anonymous private mapping of our own, written inside
        // its bounds and kept until the process ends; `madvise` only
        // changes how it is backed.
        unsafe {
            let raw = libc::mmap(
                std::ptr::null_mut(),
                (PAGES + 1) * HUGE,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            );
            assert_ne!(raw, libc::MAP_FAILED);
            let start = (raw as usize).next_multiple_of(HUGE) as *mut u8;
            libc::madvise(start.cast(), PAGES * HUGE, libc::MADV_HUGEPAGE);
            for i in 0..PAGES {
                start.add(i * HUGE).write_volatile(1);
            }
        }
    }

    #[test]
    fn every_benchmark_has_an_expect_file() {
        for b in SET {
            assert!(!b.expect.is_empty(), "{}: an empty .expect", b.name);
            assert!(!b.stresses.is_empty());
            if let Some(e5) = b.expect5x {
                assert!(!e5.is_empty(), "{}: an empty .expect5x", b.name);
                assert_ne!(
                    b.expect.trim(),
                    e5.trim(),
                    "{}: scaled benchmark whose 5x output matches its 1x",
                    b.name
                );
            }
        }
        for (name, lang, _) in REFS {
            assert!(
                SET.iter().any(|b| b.name == *name),
                "{name}.{lang}: not in the set"
            );
        }
    }

    /// The compute-time slope reuses [`Stats`] and reports non-negative ms
    /// derived from the 1x and 5x medians, with no slope when 5x is absent.
    #[test]
    fn compute_time_is_the_slope_between_the_one_and_five_times_medians() {
        let s1 = Side::Timed(Stats::of(&[10.0], None));
        let s5 = Side::Timed(Stats::of(&[42.0], None));
        assert_eq!(compute_ms(&s1, Some(&s5)), Some(8.0));
        // A 5x that came back faster clamps to zero rather than negative compute.
        let s5_fast = Side::Timed(Stats::of(&[6.0], None));
        assert_eq!(compute_ms(&s1, Some(&s5_fast)), Some(0.0));
        // No 5x means no slope.
        assert_eq!(compute_ms(&s1, None), None);
        // A 5x that is absent or wrong leaves the slope empty.
        assert_eq!(compute_ms(&s1, Some(&Side::Absent("x".into()))), None);
    }

    fn case(name: &str, ms: f64, mmap: u64, munmap: u64) -> serde_json::Value {
        serde_json::json!({
            "name": name,
            "outcome": { "state": "timed", "median_ms": ms },
            "debug": { "syscalls": {
                "measured": true,
                "total": mmap + munmap + 40,
                "top": [
                    { "syscall": "mmap", "calls": mmap, "ms": 1.0 },
                    { "syscall": "munmap", "calls": munmap, "ms": 1.0 },
                    { "syscall": "write", "calls": 40, "ms": 0.1 },
                ],
                "thrash": null,
            } },
        })
    }

    /// #68: a planted mmap thrash on one side of a pair, both on the one
    /// runtime, is the allocator's, not the compiler's.
    #[test]
    fn allocator_gap_is_named() {
        // The numbers of cig-script#153: nbody, 400,507 mmap/munmap calls
        // interpreted against 78 compiled, 1433 ms against 778 ms.
        let doc = serde_json::json!({ "cases": [
            case("interpreted: nbody", 1433.0, 200_254, 200_253),
            case("compiled: nbody", 778.0, 39, 39),
            // Both quiet: no gap to name, however far apart the times are.
            case("interpreted: fib", 900.0, 30, 30),
            case("compiled: fib", 500.0, 30, 30),
            // Both thrash alike: the runtime is the same on both sides.
            case("interpreted: trees", 900.0, 5_000, 5_000),
            case("compiled: trees", 880.0, 5_000, 5_000),
            // A compiled side with no interpreted partner is left alone.
            case("compiled: lonely", 10.0, 1, 1),
        ]});
        let gaps = allocator_gaps(&doc);
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert_eq!(gaps[0].name, "nbody");
        assert_eq!(gaps[0].interpreted_calls, 400_507);
        assert_eq!(gaps[0].compiled_calls, 78);
        let line = gaps[0].line();
        assert!(line.contains("allocator, not the compiler"), "{line}");
        assert!(
            line.contains("400507") || line.contains("400,507") || line.contains("(400507"),
            "{line}"
        );

        // The planted thrash on the compiled side is named the same way.
        let doc = serde_json::json!({ "cases": [
            case("interpreted: x", 100.0, 20, 20),
            case("compiled: x", 400.0, 50_000, 50_000),
        ]});
        assert_eq!(allocator_gaps(&doc).len(), 1);
        // A strace that was not available says nothing: never a made-up flag.
        let doc = serde_json::json!({ "cases": [
            { "name": "interpreted: y", "outcome": { "median_ms": 1.0 },
              "debug": { "syscalls": { "measured": false, "note": "not measured: no strace" } } },
            { "name": "compiled: y", "outcome": { "median_ms": 1.0 },
              "debug": { "syscalls": { "measured": false, "note": "not measured: no strace" } } },
        ]});
        assert!(allocator_gaps(&doc).is_empty());
    }

    #[test]
    fn a_count_is_read_from_what_cachegrind_says_at_its_end() {
        let said = "==951333== Cachegrind, a high-precision tracing profiler\n==951333== \n==951333== I refs:        1,419,676\n";
        assert_eq!(instructions(said), Some(1_419_676));
        // Before 3.21 it lined its figures up.
        assert_eq!(instructions("==7== I   refs:      21,000\n"), Some(21_000));
        assert_eq!(instructions("==7== no such tool\n"), None);
        assert_eq!(instructions("==7== I refs:  \n"), None);
        let counted = counted_json(&Side::Absent("no".into()), Some(7), None);
        assert_eq!(counted["instructions"], 7);
        assert!(counted_json(&Side::Absent("no".into()), None, None)["instructions"].is_null());
    }

    #[test]
    fn the_front_end_hands_cig_the_flags_it_was_given() {
        let only = vec!["fib".to_string()];
        let group = vec!["programs".to_string()];
        let s = Shared {
            manifest: None,
            cig: Path::new("cig"),
            samples: Some(3),
            only: &only,
            group: &group,
            markdown: true,
            json: false,
            watch: false,
            against: Some("origin/main"),
            timings: true,
            stats: false,
            syscalls: false,
        };
        assert_eq!(
            shared_argv(&s),
            [
                "bench",
                "bench/bench.toml",
                "--samples",
                "3",
                "--only",
                "fib",
                "--group",
                "programs",
                "--markdown",
                "--against",
                "origin/main",
                "--timings"
            ]
        );
        // `--json` is cig's global flag and goes before `bench`; `--syscalls`
        // needs the JSON to name the allocator's gaps.
        let s = Shared {
            json: true,
            markdown: false,
            against: None,
            timings: false,
            syscalls: true,
            ..s
        };
        assert_eq!(shared_argv(&s)[..2], ["--json", "bench"]);
        assert!(shared_argv(&s).contains(&"--syscalls".to_string()));
    }
}
