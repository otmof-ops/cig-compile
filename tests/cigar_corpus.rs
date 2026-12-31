// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! `cigar run` is the reference for a `.cigar` file, as `cig run` is for a
//! script (otmof-ops/cig-script#339, step C1). Every program a cigar-script
//! checkout carries (`tests/corpus/run`, `tests/corpus/runtime`,
//! `tests/fixtures` and `bench/fixtures`; and `tests/corpus/check`, the files
//! its check refuses) and the burn programs in
//! `tests/cigar_corpus/` run under `cigar run` and as the program `cigcompile
//! build --stage c` makes of them, at the strength the file declares; a mild
//! `.cigar` file also at medium and at full. The two must say the same, exit
//! the same and leave the same files, and a program that burns must leave
//! the same journal and the same files after `cig unburn`.
//!
//! A program is built four times: with each back end ([`BACK_ENDS`]), as a
//! build makes it and with a body for every function (`CIGCOMPILE_BODIES=
//! every`, the compiler's own test build). A build gives machine code only
//! where it pays, which in programs this short is seldom; the second build
//! is what runs each back end's code for every function of every program.
//!
//! **A file that only the tree-walker runs** is not refused: a name that is
//! read before its declaration is looked up as the script runs, the lowering
//! has no bytecode for that, and `--stage c` says so (E1010). `cigar run`
//! runs such a file, so the build is asked again for the stage the file can
//! have, and that program is held to `cigar run` as any other is. Those files
//! are counted in a line of their own and may be no more than
//! [`MOST_WALKED`]: a file that stopped lowering would otherwise go on
//! passing with no machine code looked at. A file the build refuses for any
//! other reason is a row that both sides have to refuse in the same words.
//!
//! `CIGARSCRIPT_SRC` names the checkout: the commit cigcompile's
//! `cigarscript` dependency is. Its `cigar` is `CIGAR_BIN`, or
//! `target/release/cigar` in the checkout, or `target/debug/cigar`. Without
//! `CIGARSCRIPT_SRC` the test says that it compared nothing and passes; with
//! it and no `cigar` it fails. `CIGAR_FILTER=<text>` compares only the cases
//! whose name holds it, and the floors are then not asked.
//!
//! Standard error is held as each side wrote it. A medium or full file is
//! lowered, and a run-time error's place is shown where the file was
//! written: both programs carry the file and the lowering's map (section
//! `written`, cig-script's decision 0021) and show it by themselves.
//!
//! A step of the reference is one `cigar run`: it checks the file, says its
//! warnings and runs it. The same step of the other side is `cigcompile
//! build`, which checks the file and says the same warnings (again, when the
//! program is up to date), and then the program. So a file `cigar run`
//! refuses is held to the build's refusal, in the same words.
//!
//! Every run is in a scratch home with its own cig home, under a hard
//! timeout. `CIGAR_JOBS=<n>` compares `n` programs at once (four, unset).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const RT: &str = env!("CARGO_BIN_EXE_cig-runtime");
const CC: &str = env!("CARGO_BIN_EXE_cigcompile");

/// What makes a stage c program's machine code here (`cigcompile build
/// --backend`).
const BACK_ENDS: [&str; 2] = ["flint", "cranelift"];

/// How a program's bodies are chosen: as a build chooses them, and one for
/// every function (`CIGCOMPILE_BODIES`).
const BODIES: [Option<&str>; 2] = [None, Some("every")];

/// The fewest rows a comparison of a whole checkout may make: one row is one
/// program at one strength, built one way. The checkout this was counted on
/// has 880, and 824 where `python3` is missing and the generated programs
/// are left out; a comparison that found fewer read the wrong folder.
const FLOOR_ROWS: usize = 800;

/// The fewest rows that may be of a program that ran: built on one side,
/// run on both, and not refused by the check (472 and 416 when counted).
const FLOOR_RAN: usize = 400;

/// The fewest rows, of each back end, whose program carries native code
/// (stage c, not the stage b program a script with nothing to compile
/// becomes): 129 and 101 when counted, 11 of them as a build chooses the
/// bodies. A comparison in which no program had machine code would say
/// nothing about a back end.
const FLOOR_NATIVE: usize = 95;

/// The fewest rows whose program showed a run-time error's place from the
/// map it carries (section `written`): a medium or full file's program,
/// with an error that has a place (84 when counted). A comparison without
/// one would say nothing about places as written.
const FLOOR_PLACED: usize = 70;

/// The fewest rows whose program was compiled from a guess of a declared
/// type (70 when counted), and the fewest that were built again from
/// types that all lie, with other native code than the build's (68 when
/// counted, 60 since a row counts only where the lies changed its code).
/// A comparison without those rows would say nothing about a declared type
/// that lies. How many gave a way into their native code back to the
/// bytecode is counted and said, and has no floor: in the programs of this
/// corpus none does, lying or not (a body made for every function is
/// entered whatever its guesses do, and the plan's own bodies of programs
/// this short hold none of the lies).
const FLOOR_GUESSED: usize = 55;
const FLOOR_LIED: usize = 45;

/// The most programs that may be ones only the tree-walker runs (a program
/// is a case at a strength: 2 when counted, both of
/// `tests/corpus/runtime/stops-*`, whose function reads a name that is
/// declared after the function can first run). More than that, and a file
/// stopped lowering that did before: look at which
/// ([`Tally::walked_programs`]).
const MOST_WALKED: usize = 2;

/// The seconds one command may take.
const LIMIT: u32 = 180;

/// One program to compare.
struct Case {
    /// What its rows are named by: `run/enum-basic`, `own/burn-moves`.
    name: String,
    /// What a side's work folder is laid out from: the file alone, or the
    /// whole folder of a case with modules or files of its own.
    from: PathBuf,
    /// The file that is run, by the name it is given on the command line.
    file: String,
    /// The script's own arguments.
    args: Vec<String>,
    /// It burns: it is also run dry first, and unburned after.
    burns: bool,
}

/// One command's outcome.
#[derive(Debug, Clone, PartialEq, Default)]
struct Outcome {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// What one side of a row came to: each step's outcome and the work folder
/// after it, and what the runs left in cig's home.
#[derive(Debug, PartialEq, Default)]
struct Seen {
    steps: Vec<(String, Outcome, String)>,
    journals: String,
}

/// `cigar run`'s error output without the hints cigar gives a `.cig` file
/// (cigar-script#1): each thing its deeper check would refuse at strength
/// medium, said ahead of the run. They are cigar's to give. A `.cig` script
/// is CigScript, `cigcompile build` checks it as `cig check` does, and it
/// builds as it always did: with no word about a strength it does not have.
fn without_cigars_hints(stderr: &str) -> String {
    let mut out = String::new();
    let mut lines = stderr.split_inclusive('\n').peekable();
    while let Some(l) = lines.next() {
        if !l.starts_with("hint[") {
            out.push_str(l);
            continue;
        }
        // The rest of the hint: its place, the line it shows (`37 | ...`),
        // the caret and what to do about it.
        while lines.peek().is_some_and(|n| {
            n.starts_with(' ')
                || n.trim().is_empty()
                || n.split_once(" | ")
                    .is_some_and(|(gutter, _)| gutter.chars().all(|c| c.is_ascii_digit()))
        }) {
            lines.next();
        }
    }
    out
}

/// What the compiled side adds to [`Seen`]: what its build was.
#[derive(Default)]
struct Built {
    /// The build was refused: there is no program.
    refused: bool,
    /// `--stage c` was refused because only the tree-walker runs the file
    /// (E1010), and the program is the one a build with no stage asked for
    /// makes: a stage a program.
    walked: bool,
    /// The stage the program is (`a`, `b`, `c`), as its own record says.
    stage: String,
    /// The sha256 of the script the program carries.
    script: String,
    /// The program carries the file as written and the lowering's map
    /// (section `written`), and a run of it showed a place: by itself,
    /// where `cigar run` shows it.
    placed: bool,
    /// The program carries section `written`.
    mapped: bool,
    /// The program carries section `guesses`: its native code was
    /// compiled from a guess of a type the file declares.
    guessed: bool,
    /// A run of the program entered a body of its native code.
    entered: bool,
    /// A run of the program closed a way into a body: guesses in it kept
    /// failing, and the bytecode had that loop or function back.
    closed: bool,
    /// The program's native code was made again from types that all lie
    /// ([`lied`]).
    lied: bool,
    /// There was nothing to lie about: no row, no guess of the lies in a
    /// body. Such a row is not counted.
    skipped: bool,
    /// Why the program could not be made again from lies, where it
    /// should have been.
    broken: Option<String>,
    /// What the runs said their native code did, as they wrote it.
    stats: String,
}

/// A side's folders: the work folder, the person's home and cig's home.
struct Side {
    dir: tempfile::TempDir,
}

impl Side {
    fn new(case: &Case) -> Side {
        let side = Side {
            dir: tempfile::tempdir().expect("tempdir"),
        };
        let work = side.work();
        if case.from.is_dir() {
            copy_tree(&case.from, &work);
        } else {
            fs::create_dir_all(&work).unwrap();
            fs::copy(&case.from, work.join(&case.file)).unwrap();
        }
        side
    }

    fn work(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    fn cig_home(&self) -> PathBuf {
        self.dir.path().join("cig-home")
    }

    /// Where a program says what its native code did.
    fn native_stats(&self) -> PathBuf {
        self.dir.path().join("native-stats")
    }

    /// The program a build makes: outside the work folder, so that the
    /// folder holds what the script left and nothing else.
    fn program(&self) -> PathBuf {
        self.dir
            .path()
            .join("bin")
            .join(format!("program{}", std::env::consts::EXE_SUFFIX))
    }

    /// The person's folders are this side's own: nothing of theirs is read
    /// or touched.
    fn env(&self, c: &mut Command) {
        let h = self.dir.path().join("person");
        c.current_dir(self.work())
            .env("HOME", &h)
            .env("USERPROFILE", &h)
            .env("XDG_STATE_HOME", h.join("state"))
            .env("XDG_CONFIG_HOME", h.join("config"))
            .env("XDG_CACHE_HOME", h.join("cache"))
            .env("XDG_DATA_HOME", h.join("data"))
            .env("CIGSCRIPT_HOME", self.cig_home())
            .env("NO_COLOR", "1")
            .env("CIG_PLAIN", "1")
            .env("CIG_SEAL_KEY", "file")
            .env("CIG_DOCTOR", "0")
            .env("CIG_REPORTS", "never")
            .env("CIG_INTERNAL_TRACKER_DIR", self.dir.path().join("tracker"))
            .env(
                "CIG_UPDATE_MANIFEST",
                self.dir.path().join("no-releases.json"),
            )
            .env("CIGCOMPILE_RUNTIME", RT)
            .env("CIGCOMPILE_OFFLINE", "1")
            // What a program's native code did, for the tally: a program
            // that loaded some appends a line here when its run ends.
            .env("CIG_INTERNAL_NATIVE_STATS", self.native_stats())
            .env_remove("CI")
            .env_remove("CIG_ENGINE")
            .env_remove("CIG_BACKEND")
            .env_remove("CIG_NATIVE")
            .stdin(Stdio::null());
    }

    /// Run `program args` in the work folder: what it said, as it said it.
    fn run(&self, program: impl AsRef<std::ffi::OsStr>, args: &[String]) -> Outcome {
        self.run_with(program, args, None)
    }

    /// [`Side::run`], with `CIGCOMPILE_BODIES` for a build.
    fn run_with(
        &self,
        program: impl AsRef<std::ffi::OsStr>,
        args: &[String],
        bodies: Option<&str>,
    ) -> Outcome {
        let mut c = guarded(LIMIT, program);
        self.env(&mut c);
        match bodies {
            Some(b) => c.env("CIGCOMPILE_BODIES", b),
            None => c.env_remove("CIGCOMPILE_BODIES"),
        };
        c.args(args);
        // ETXTBSY: another thread's fork can hold a program just written.
        let mut tries = 0;
        let out = loop {
            match c.output() {
                Err(e) if cfg!(unix) && e.raw_os_error() == Some(26) && tries < 80 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                other => break other.expect("run the command"),
            }
        };
        Outcome {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).to_string(),
            stderr: String::from_utf8_lossy(&out.stderr).to_string(),
        }
    }

    /// An outcome as it is compared ([`Side::normal`]).
    fn said(&self, out: Outcome) -> Outcome {
        Outcome {
            code: out.code,
            stdout: self.normal(&out.stdout),
            stderr: self.normal(&out.stderr),
        }
    }

    /// Text with what is a side's or a process's own made the same: this
    /// side's temporary folder, run ids, times and durations.
    fn normal(&self, s: &str) -> String {
        let mut out = s.replace("\r\n", "\n");
        let own = self.dir.path().to_string_lossy().to_string();
        out = out.replace(&own, "<side>");
        if let Ok(real) = fs::canonicalize(self.dir.path()) {
            out = out.replace(real.to_string_lossy().as_ref(), "<side>");
        }
        normal(&out)
    }

    /// The newest run folder in this side's cig home.
    fn last_run(&self) -> Option<String> {
        run_folders(&self.cig_home()).pop()
    }
}

/// `program` under a hard limit of `secs` seconds, through `timeout` (GNU
/// coreutils, the BSDs) or `gtimeout` (coreutils on a Mac) where one is on
/// PATH; on Windows, and on a Mac with neither, it runs as it is, under the
/// CI job's own limit.
fn guarded(secs: u32, program: impl AsRef<std::ffi::OsStr>) -> Command {
    let limiter = if cfg!(windows) {
        None
    } else {
        std::env::var_os("PATH").and_then(|path| {
            ["timeout", "gtimeout"].iter().find_map(|name| {
                std::env::split_paths(&path)
                    .map(|dir| dir.join(name))
                    .find(|p| p.is_file())
            })
        })
    };
    match limiter {
        Some(t) => {
            let mut c = Command::new(t);
            c.arg(secs.to_string()).arg(program);
            c
        }
        None => Command::new(program),
    }
}

fn normal(s: &str) -> String {
    static RULES: std::sync::OnceLock<Vec<(regex::Regex, &'static str)>> =
        std::sync::OnceLock::new();
    let rules = RULES.get_or_init(|| {
        [
            (r"\d{8}T\d{6}-[0-9a-f]{6}", "<run>"),
            (
                r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)?",
                "<time>",
            ),
            (r"\b\d+ ms\b", "<n> ms"),
        ]
        .into_iter()
        .map(|(re, to)| (regex::Regex::new(re).unwrap(), to))
        .collect()
    });
    let mut out = s.to_string();
    for (re, to) in rules {
        out = re.replace_all(&out, *to).to_string();
    }
    out
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let (p, t) = (e.path(), to.join(e.file_name()));
        if p.is_dir() {
            copy_tree(&p, &t);
        } else {
            fs::copy(&p, &t).unwrap();
        }
    }
}

/// A folder, as one line per entry: its path, and for a file the first 12
/// hex of its sha256 (and its mode on Unix).
fn tree(root: &Path) -> String {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.is_dir() {
                out.push(format!("{rel}/"));
                walk(root, &p, out);
            } else {
                use sha2::{Digest, Sha256};
                let sha = hex::encode(Sha256::digest(fs::read(&p).unwrap_or_default()));
                #[cfg(unix)]
                let mode = {
                    use std::os::unix::fs::PermissionsExt;
                    format!(" {:o}", meta.permissions().mode() & 0o777)
                };
                #[cfg(not(unix))]
                let mode = String::new();
                out.push(format!("{rel} {}{mode}", &sha[..12]));
            }
        }
    }
    let mut lines = Vec::new();
    walk(root, root, &mut lines);
    lines.sort();
    lines.join("\n")
}

/// The run folders in a cig home, oldest first (a run's id starts with its
/// time).
fn run_folders(home: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(home.join("runs"))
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

/// Remove `keys` from an object, and everywhere in it make the same what a
/// process has its own of: a folder's fingerprint (it hashes its entries'
/// times), a before-state's time, the random name of a pack, and the numbers
/// the file system has for the files that a rollback takes home.
fn without(mut v: serde_json::Value, keys: &[&str]) -> String {
    fn mask(v: &mut serde_json::Value) {
        static PACK: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        let pack = PACK.get_or_init(|| {
            regex::Regex::new(r"([/\\]tin[/\\]packs[/\\])[0-9a-f]{2}[/\\][0-9a-f]{32}$").unwrap()
        });
        match v {
            serde_json::Value::Object(m) => {
                for key in ["fingerprint", "mtime_ns"] {
                    if let Some(x) = m.get_mut(key) {
                        *x = serde_json::Value::String(format!("<{key}>"));
                    }
                }
                if let Some(serde_json::Value::String(s)) = m.get_mut("snapshot") {
                    *s = pack.replace(s, "${1}<pack>").to_string();
                }
                if let Some(serde_json::Value::Object(files)) = m.get_mut("moved") {
                    files.values_mut().for_each(|n| *n = "<number>".into());
                }
                m.values_mut().for_each(mask);
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(mask),
            _ => {}
        }
    }
    if let Some(m) = v.as_object_mut() {
        for k in keys {
            m.remove(*k);
        }
    }
    mask(&mut v);
    v.to_string()
}

/// What the runs left in a side's cig home, oldest run first: each run's
/// record, every journal line, the after-state and its snapshots, without
/// what a process has its own of (ids, times, pids, the hash chain) and
/// without what names the side's maker (`program.compiler`, and the engine,
/// which is each side's own way to run the same script). The script's
/// sha256 stays: both sides ran the same lowered text.
fn journals(side: &Side) -> String {
    let home = side.cig_home();
    let read = |p: PathBuf| fs::read_to_string(p).ok().map(|t| side.normal(&t));
    let parse = |t: &str| serde_json::from_str::<serde_json::Value>(t).ok();
    let mut out = Vec::new();
    for name in run_folders(&home) {
        let d = home.join("runs").join(&name);
        let mut names: Vec<String> = fs::read_dir(&d)
            .map(|r| {
                r.flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        out.push(format!("run folder: {}", names.join(" ")));
        if let Some(mut v) = read(d.join("run.json")).and_then(|t| parse(&t)) {
            as_cigar_ran_it(&mut v);
            out.push(format!(
                "record: {}",
                without(
                    v,
                    &[
                        "id",
                        "started",
                        "finished",
                        "pid",
                        "pid_started",
                        "journal_head",
                        "engine"
                    ]
                )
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
            out.push(format!("snapshots: {}", snaps.replace('\n', "; ")));
        }
    }
    out.join("\n")
}

/// A run record's `program` names what made the program and how: `cigar` and
/// its format 1 on one side, `cigcompile`, format 2 and a stage on the
/// other. What both must agree on is kept: the name, the file and the
/// script's sha256.
fn as_cigar_ran_it(run: &mut serde_json::Value) {
    let Some(p) = run.get_mut("program").and_then(|p| p.as_object_mut()) else {
        return;
    };
    p.retain(|k, _| matches!(k.as_str(), "name" | "file" | "sha256" | "cig"));
}

/// The strength a `.cigar` file declares on its first statement, `mild`
/// when it declares none.
fn declared(text: &str) -> &'static str {
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .unwrap_or("");
    match first.strip_prefix("strength").map(str::trim) {
        Some("medium") => "medium",
        Some("full") => "full",
        _ => "mild",
    }
}

/// The strengths a case is compared at: as it is (`None`, the strength it
/// declares), and for a mild `.cigar` file also turned up to medium and to
/// full. A `.cig` script is always mild.
fn strengths(case: &Case) -> Vec<Option<&'static str>> {
    let path = if case.from.is_dir() {
        case.from.join(&case.file)
    } else {
        case.from.clone()
    };
    let text = fs::read_to_string(path).unwrap_or_default();
    if case.file.ends_with(".cigar") && declared(&text) == "mild" {
        vec![None, Some("medium"), Some("full")]
    } else {
        vec![None]
    }
}

/// The steps of a case: a run, and around it for a program that burns a dry
/// run before and `cig unburn` after.
fn steps(case: &Case) -> Vec<&'static str> {
    if case.burns {
        vec!["dry-run", "run", "unburn"]
    } else {
        vec!["run"]
    }
}

/// The reference: `cigar run`, step by step.
fn reference(cigar: &Path, case: &Case, strength: Option<&str>) -> Seen {
    let side = Side::new(case);
    let mut seen = Seen::default();
    for step in steps(case) {
        let out = if step == "unburn" {
            unburn(&side)
        } else {
            let mut args = vec!["run".to_string()];
            if step == "dry-run" {
                args.push("--dry-run".to_string());
            }
            if let Some(s) = strength {
                args.extend(["--strength".to_string(), s.to_string()]);
            }
            args.push(case.file.clone());
            args.push("--".to_string());
            args.extend(case.args.iter().cloned());
            let mut ran = side.run(cigar, &args);
            if case.file.ends_with(".cig") {
                ran.stderr = without_cigars_hints(&ran.stderr);
            }
            ran
        };
        seen.steps
            .push((step.to_string(), side.said(out), tree(&side.work())));
    }
    seen.journals = journals(&side);
    seen
}

/// `cig unburn` of a side's newest run, by this build's `cig`.
fn unburn(side: &Side) -> Outcome {
    match side.last_run() {
        Some(id) => side.run(RT, &["unburn".to_string(), id]),
        None => Outcome {
            code: None,
            stdout: String::new(),
            stderr: "no run to unburn\n".to_string(),
        },
    }
}

/// Whether a build that was asked for stage c refused the file because only
/// the tree-walker runs it: E1010, with the lowering's reason behind it.
fn only_walked(stderr: &str) -> bool {
    stderr
        .lines()
        .any(|l| l.starts_with("error[E1010 ") && l.contains("cannot be a stage c program"))
}

/// A build's standard error without what is the compiler's own to say,
/// which `cigar run` has no word for: which stage the program is, when it is
/// not the one asked for, and what a runtime that is not cig's static
/// release needs from a machine (this build's `cig-runtime` is such a one).
/// What is left is what checking the file said.
fn what_the_check_said(stderr: &str, file: &str) -> String {
    let stage = format!("note: {file} is a stage ");
    let linked = format!("warning: {RT} is dynamically linked");
    stderr
        .split_inclusive('\n')
        .filter(|l| !l.starts_with(&stage) && !l.starts_with(&linked))
        .collect()
}

/// The other side: `cigcompile build --stage c --backend <back end>` and
/// then the program, step by step.
///
/// With `lies`, the program's native code is made again from types that
/// all lie before each run ([`lied`]): a declared type is a guess that
/// machine code checks, so the program must still say what `cigar run`
/// says.
fn compiled(
    case: &Case,
    strength: Option<&str>,
    back_end: &str,
    bodies: Option<&str>,
    lies: bool,
) -> (Seen, Built) {
    let side = Side::new(case);
    let mut seen = Seen::default();
    let mut built = Built::default();
    let program = side.program();
    let mut build = vec![
        "build".to_string(),
        case.file.clone(),
        "--stage".to_string(),
        "c".to_string(),
        "--backend".to_string(),
        back_end.to_string(),
        "-o".to_string(),
        program.to_string_lossy().to_string(),
    ];
    if let Some(s) = strength {
        build.extend(["--strength".to_string(), s.to_string()]);
    }
    for step in steps(case) {
        let out = if step == "unburn" {
            unburn(&side)
        } else {
            let mut made = side.run_with(CC, &build, bodies);
            if made.code != Some(0) && !lies && only_walked(&made.stderr) {
                // The stage the file can have: the same build with no
                // stage asked for.
                let any_stage: Vec<String> = build
                    .iter()
                    .filter(|word| !["--stage", "c"].contains(&word.as_str()))
                    .cloned()
                    .collect();
                made = side.run_with(CC, &any_stage, bodies);
                built.walked = true;
            }
            if made.code != Some(0) && lies {
                // A file the build refuses has no program to make again.
                built.skipped = true;
                return (seen, built);
            }
            if made.code != Some(0) {
                // Refused: what the build said is the step, and it wrote
                // nothing to standard output.
                built.refused = true;
                Outcome {
                    stdout: String::new(),
                    ..made
                }
            } else {
                if lies {
                    // Every build writes the program again, so every step
                    // makes its lies again.
                    match lied(&side, case, strength, back_end, &program) {
                        Ok(true) => built.lied = true,
                        Ok(false) => {
                            built.skipped = true;
                            return (seen, built);
                        }
                        Err(why) => {
                            built.broken = Some(why);
                            return (seen, built);
                        }
                    }
                }
                if built.stage.is_empty() {
                    let said = side.run(&program, &["--cig-program".to_string()]);
                    built.stage = word_after(&said.stdout, ", stage ");
                    built.script = word_after(&said.stdout, "(sha256 ");
                    built.guessed = said
                        .stdout
                        .lines()
                        .any(|l| l.trim_start().starts_with("guesses "));
                    built.mapped = said
                        .stdout
                        .lines()
                        .any(|l| l.trim_start().starts_with("written "));
                }
                let mut args = Vec::new();
                if step == "dry-run" {
                    args.push("--dry-run".to_string());
                }
                args.push("--".to_string());
                args.extend(case.args.iter().cloned());
                // What the program says is held as it says it: it shows
                // a run-time error's place where the file was written by
                // itself, from the map it carries.
                let ran = side.run(&program, &args);
                built.placed |= built.mapped && ran.stderr.contains("  --> ");
                Outcome {
                    code: ran.code,
                    stdout: ran.stdout,
                    stderr: format!(
                        "{}{}",
                        what_the_check_said(&made.stderr, &case.file),
                        ran.stderr
                    ),
                }
            }
        };
        seen.steps
            .push((step.to_string(), side.said(out), tree(&side.work())));
    }
    seen.journals = journals(&side);
    // What the runs' native code did: `entered=N` bodies, `closed=N` ways in.
    let stats = fs::read_to_string(side.native_stats()).unwrap_or_default();
    let more_than_none = |key: &str| {
        stats
            .split_whitespace()
            .filter_map(|word| word.strip_prefix(key))
            .any(|n| n.parse::<u64>().is_ok_and(|n| n > 0))
    };
    built.entered = more_than_none("entered=");
    built.closed = more_than_none("closed=");
    built.stats = stats;
    (seen, built)
}

/// The program at `program`, a stage `c` program `cigcompile build` just
/// made of the case, with its native code made again from types that all
/// lie: every row of what the file declares turned into another type
/// (`cigcompile::declared::lying`), a profile made of those, and the
/// module's section compiled from it by the back end and with the rule
/// the build used. This goes through the library, as
/// `tests/differential/profiled.rs` makes its lying profiles: the product
/// has no switch for it.
///
/// `Ok(false)` where there is nothing to lie about: a file that is not
/// lowered from `.cigar`, one with no row, a program that is not stage
/// `c`, or lies that reach no body.
fn lied(
    side: &Side,
    case: &Case,
    strength: Option<&str>,
    back_end: &str,
    program: &Path,
) -> Result<bool, String> {
    use cigscript::program as cig;
    if !case.file.ends_with(".cigar") {
        return Ok(false);
    }
    let path = side.work().join(&case.file);
    let Ok(text) = fs::read_to_string(&path) else {
        return Ok(false);
    };
    let render = cigarscript::prepare::Render {
        json: false,
        plain: true,
        color: false,
    };
    let strength = strength.and_then(cigarscript::features::Strength::parse);
    let Ok(prepared) = cigarscript::prepare::prepare(&path, &case.file, &text, strength, render)
    else {
        return Ok(false);
    };
    let rows = cigcompile::declared::lying(&prepared.types);
    let bytes = fs::read(program).map_err(|e| e.to_string())?;
    let mut at = std::io::Cursor::new(&bytes);
    let mut loaded = cig::read(&mut at)?.ok_or("the build made no program")?;
    loaded.check(&mut at)?;
    let Some(record) = loaded.record().cloned() else {
        return Ok(false);
    };
    if record.stage != cig::Stage::C {
        return Ok(false);
    }
    let module = loaded.body(&mut at, "bytecode")?;
    let Some(profile) = cigcompile::declared::profile(&rows, &module) else {
        return Ok(false);
    };
    let native = loaded.body(&mut at, cig::NATIVE_SECTION)?;
    let rule = cig_native::Tables::parse(&native)
        .map_err(|e| e.to_string())?
        .rule;
    // The same text lowered as the build lowered it is the program's own
    // module: the section made here is of that one.
    let parsed = cigscript::syntax::parse(&prepared.source).map_err(|d| d.message)?;
    let level: u8 = record
        .opt
        .parse()
        .map_err(|_| format!("the program's level is `{}`", record.opt))?;
    let lowered = cigscript::lower::lowered_with_cir(&parsed, &record.file, level)
        .map_err(|stop| stop.what)?;
    if lowered.bytes != module {
        return Err("the file lowers to another module than its program carries".to_string());
    }
    let arch = if cfg!(target_arch = "aarch64") {
        cig_native::Arch::Aarch64
    } else {
        cig_native::Arch::X86_64
    };
    let by =
        cig_codegen::BackEnd::named(back_end).ok_or_else(|| format!("no back end `{back_end}`"))?;
    let to = cig_codegen::For { arch, by };
    let mode = cig_codegen::Mode::SHIPS;
    let made = cig_codegen::script_section_declared(&lowered, to, rule, mode, Some(&profile))
        .map_err(|e| e.to_string())?;
    let with_body: std::collections::BTreeSet<u32> =
        made.section.bodies.iter().map(|b| b.func).collect();
    if !profile
        .functions
        .iter()
        .any(|f| with_body.contains(&f.index))
    {
        return Ok(false);
    }
    let lying_code = made.section.to_bytes().map_err(|e| e.to_string())?;
    if lying_code == native {
        // The lies changed no code: this program has none to run.
        return Ok(false);
    }
    let lying_guesses = profile.to_bytes().map_err(|e| e.to_string())?;
    let source = loaded.source(&mut at)?;
    let mut b = cig::Build::new(
        &record.name,
        &record.file,
        &source,
        &record.compiler,
        &record.target,
    );
    b.cig = record.cig.clone();
    b.stage = record.stage;
    b.opt = record.opt.clone();
    b.own_flags = record.own_flags;
    b.backend = record.backend.clone();
    b.guessed = record.guessed;
    for e in loaded.table().iter().skip(1) {
        let id = e.id().to_string();
        if id == cig::GUESSES_SECTION {
            continue;
        }
        let mut section = cig::Section {
            id: id.clone(),
            version: e.version,
            encoding: e.encoding().unwrap_or(cig::Encoding::Stored),
            required: e.required(),
            bytes: Vec::new(),
        };
        if id == cig::NATIVE_SECTION {
            // What the code was guessed from goes before it, as a build
            // writes the two.
            b.sections.push(cig::Section {
                id: cig::GUESSES_SECTION.to_string(),
                version: cig_native::profile::FORMAT,
                encoding: cig::Encoding::Stored,
                required: false,
                bytes: lying_guesses.clone(),
            });
            section.bytes = lying_code.clone();
        } else {
            section.bytes = loaded.body(&mut at, &id)?;
        }
        b.sections.push(section);
    }
    let whole = cig::append2(&bytes[..loaded.start as usize], &b)?;
    // A new file, never one written over.
    fs::remove_file(program).map_err(|e| e.to_string())?;
    fs::write(program, whole).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(program, fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    Ok(true)
}

/// The word that follows `before` in `text`: up to a space, a `)` or the
/// line's end.
fn word_after(text: &str, before: &str) -> String {
    text.split_once(before)
        .map(|(_, rest)| {
            rest.chars()
                .take_while(|c| !c.is_whitespace() && *c != ')')
                .collect()
        })
        .unwrap_or_default()
}

/// Where the two sides differ, in words, or `None`.
fn differs(reference: &Seen, other: &Seen) -> Option<String> {
    for (r, o) in reference.steps.iter().zip(&other.steps) {
        let (step, want, want_tree) = r;
        let (_, got, got_tree) = o;
        if want.code != got.code {
            return Some(format!(
                "{step}: exit {:?} under cigar run, {:?} compiled\n--- cigar run's stderr\n{}--- compiled\n{}",
                want.code, got.code, want.stderr, got.stderr
            ));
        }
        if want.stdout != got.stdout {
            return Some(format!(
                "{step}: standard output\n--- cigar run\n{}--- compiled\n{}",
                want.stdout, got.stdout
            ));
        }
        if want.stderr != got.stderr {
            return Some(format!(
                "{step}: standard error\n--- cigar run\n{}--- compiled\n{}",
                want.stderr, got.stderr
            ));
        }
        if want_tree != got_tree {
            return Some(format!(
                "{step}: the files left\n--- cigar run\n{want_tree}\n--- compiled\n{got_tree}"
            ));
        }
    }
    if reference.journals != other.journals {
        return Some(format!(
            "the journals\n--- cigar run\n{}\n--- compiled\n{}",
            reference.journals, other.journals
        ));
    }
    None
}

/// Every case of a folder of the corpus: `NAME.cigar`, and `NAME/main.cigar`
/// for a case with modules (cigar-script's tests/corpus/README.md).
fn corpus_cases(src: &Path, folder: &str, out: &mut Vec<Case>) {
    let dir = src.join("tests/corpus").join(folder);
    let mut found: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    found.sort();
    for p in found {
        let stem = p.file_stem().unwrap().to_string_lossy().to_string();
        if p.extension().is_some_and(|x| x == "cigar") {
            out.push(Case {
                name: format!("{folder}/{stem}"),
                file: p.file_name().unwrap().to_string_lossy().to_string(),
                from: p,
                args: Vec::new(),
                burns: false,
            });
        } else if p.is_dir() && p.join("main.cigar").is_file() {
            out.push(Case {
                name: format!("{folder}/{stem}"),
                file: "main.cigar".to_string(),
                from: p,
                args: Vec::new(),
                burns: false,
            });
        }
    }
}

/// Every `.cig` and `.cigar` file under a folder of the checkout, each a
/// case of its own.
fn file_cases(src: &Path, folder: &str, out: &mut Vec<Case>) {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, found);
            } else if p.extension().is_some_and(|x| x == "cig" || x == "cigar") {
                found.push(p);
            }
        }
    }
    let root = src.join(folder);
    let mut found = Vec::new();
    walk(&root, &mut found);
    found.sort();
    for p in found {
        let rel = p.strip_prefix(src).unwrap().to_string_lossy().to_string();
        out.push(Case {
            name: rel.replace('\\', "/"),
            file: p.file_name().unwrap().to_string_lossy().to_string(),
            from: p,
            args: Vec::new(),
            burns: false,
        });
    }
}

/// The programs of the checkout's benchmarks that are generated, not kept
/// (`bench/fixtures/generate.py`, which writes the same bytes on every
/// machine): those of 100 and of 1,000 lines, each at the strength its name
/// says. The longer ones are the same statements again. Needs `python3`;
/// without it the note says so and these are not compared.
fn generated_cases(src: &Path, into: &Path, out: &mut Vec<Case>) {
    let made = Command::new("python3")
        .arg(src.join("bench/fixtures/generate.py"))
        .arg(into)
        .stdin(Stdio::null())
        .output();
    if !made.is_ok_and(|o| o.status.success()) {
        eprintln!("note: the generated benchmark programs are not compared; python3 did not run bench/fixtures/generate.py");
        return;
    }
    let mut found: Vec<PathBuf> = fs::read_dir(into)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    found.sort();
    for p in found {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let lines = name.split('-').nth(1).unwrap_or("");
        if name.ends_with(".cigar") && matches!(lines, "100" | "1000") {
            out.push(Case {
                name: format!("bench/generated/{}", name.trim_end_matches(".cigar")),
                file: name,
                from: p,
                args: Vec::new(),
                burns: false,
            });
        }
    }
}

/// The burn programs beside this file: `tests/cigar_corpus/NAME/main.cigar`,
/// with the files it starts from in the same folder and its arguments, one
/// a line, in `args`.
fn own_cases(out: &mut Vec<Case>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cigar_corpus");
    let mut found: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    found.sort();
    for p in found {
        if !p.join("main.cigar").is_file() {
            continue;
        }
        let args = fs::read_to_string(p.join("args"))
            .map(|t| t.lines().map(str::to_string).collect())
            .unwrap_or_default();
        out.push(Case {
            name: format!("own/{}", p.file_name().unwrap().to_string_lossy()),
            file: "main.cigar".to_string(),
            args,
            // A case that burns is also run dry first and unburned after.
            burns: fs::read_to_string(p.join("main.cigar")).is_ok_and(|t| t.contains("burn {")),
            from: p,
        });
    }
}

/// The checkout's `cigar`: `CIGAR_BIN`, or the one the checkout built.
fn cigar_of(src: &Path) -> Option<PathBuf> {
    let exe = format!("cigar{}", std::env::consts::EXE_SUFFIX);
    std::env::var_os("CIGAR_BIN")
        .map(PathBuf::from)
        .into_iter()
        .chain([
            src.join("target/release").join(&exe),
            src.join("target/debug").join(&exe),
        ])
        .find(|p| p.is_file())
}

/// What a comparison counted.
#[derive(Default)]
struct Tally {
    rows: usize,
    /// Rows of a program that was built and ran, by how it was built.
    ran: BTreeMap<String, usize>,
    /// Rows where both sides refused the file, in the same words.
    refused: usize,
    /// Rows of a program with native code, by how it was built.
    native: BTreeMap<String, usize>,
    /// Rows by strength: as declared, turned up to medium, turned up to full.
    by_strength: BTreeMap<String, usize>,
    /// Rows whose program showed a run-time error's place from the map
    /// it carries (section `written`).
    placed: usize,
    /// Rows whose program's native code was compiled from a guess of a
    /// declared type (section `guesses`), as the build made it: how many,
    /// how many of those ran native code and closed no way into it (the
    /// guesses held), and how many closed one (a function or a loop was
    /// given back to the bytecode).
    guessed: usize,
    held: usize,
    gave_up: usize,
    /// The same three, of the rows built again from types that all lie.
    lied: usize,
    lied_held: usize,
    lied_gave_up: usize,
    /// The programs: cases at a strength, however many ways each was built.
    programs: usize,
    /// Rows of a program that only the tree-walker runs, and the programs
    /// they are of, by name: built with no stage asked for, a stage a
    /// program each, and held to `cigar run` like the rest.
    walked: usize,
    walked_programs: Vec<String>,
    wrong: Vec<String>,
}

/// How a row's program was built, in words: `flint`, or `flint, a body for
/// every function`.
fn built_as(back_end: &str, bodies: Option<&str>) -> String {
    match bodies {
        Some(_) => format!("{back_end}, a body for every function"),
        None => back_end.to_string(),
    }
}

/// One row: how its program was built, and what the comparison found.
struct Row {
    how: String,
    wrong: Option<String>,
    built: Built,
}

/// A program (a case at a strength), compared: the reference once, and a
/// row for every way it is built.
fn rows_of(cigar: &Path, case: &Case, strength: Option<&str>) -> Vec<Row> {
    let want = reference(cigar, case, strength);
    let mut rows = Vec::new();
    for (back_end, bodies) in BACK_ENDS
        .iter()
        .flat_map(|b| BODIES.iter().map(move |bodies| (*b, *bodies)))
    {
        let (got, built) = compiled(case, strength, back_end, bodies, false);
        let mut wrong = differs(&want, &got);
        // Both ran the same text: the script a run's record names is the
        // one the program says it carries.
        if wrong.is_none()
            && !built.refused
            && !want.journals.is_empty()
            && !want.journals.contains(&built.script)
        {
            wrong = Some(format!(
                "the program carries the script {} and cigar run's record names another",
                built.script
            ));
        }
        if let Some(why) = &mut wrong {
            why.push_str(&whose(cigar, case, strength, &want));
        }
        rows.push(Row {
            how: built_as(back_end, bodies),
            wrong,
            built,
        });
    }
    // And each way again, with native code made from types that all lie.
    for (back_end, bodies) in BACK_ENDS
        .iter()
        .flat_map(|b| BODIES.iter().map(move |bodies| (*b, *bodies)))
    {
        let (got, mut built) = compiled(case, strength, back_end, bodies, true);
        if built.skipped {
            continue;
        }
        let mut wrong = built.broken.take().or_else(|| differs(&want, &got));
        if let Some(why) = &mut wrong {
            why.push_str(&whose(cigar, case, strength, &want));
        }
        rows.push(Row {
            how: format!("{}, from types that lie", built_as(back_end, bodies)),
            wrong,
            built,
        });
    }
    rows
}

/// For a row that differs, whose difference it is, as far as two more runs
/// say: whether `cigar run` says the same from run to run (a time or a
/// temporary name in its output would differ by itself), and whether `cig
/// run` of the text the file lowers to agrees with `cigar run` (then the
/// lowering is not what differs, and the compiled program is).
fn whose(cigar: &Path, case: &Case, strength: Option<&str>, want: &Seen) -> String {
    let again = reference(cigar, case, strength);
    if &again != want {
        return "\n(cigar run itself differs from one run to the next)".to_string();
    }
    let path = if case.from.is_dir() {
        case.from.join(&case.file)
    } else {
        case.from.clone()
    };
    let lowered = fs::read_to_string(&path).ok().and_then(|text| {
        if !case.file.ends_with(".cigar") {
            return Some(text);
        }
        let render = cigarscript::prepare::Render {
            json: false,
            plain: true,
            color: false,
        };
        let strength = strength.and_then(cigarscript::features::Strength::parse);
        cigarscript::prepare::prepare(&path, &case.file, &text, strength, render)
            .ok()
            .map(|p| p.source)
    });
    let (Some(lowered), Some((_, first, _))) = (lowered, want.steps.iter().find(|s| s.0 == "run"))
    else {
        return String::new();
    };
    let side = Side::new(case);
    fs::write(side.work().join("lowered.cig"), lowered).unwrap();
    let mut args = vec![
        "run".to_string(),
        "lowered.cig".to_string(),
        "--".to_string(),
    ];
    args.extend(case.args.iter().cloned());
    let ran = side.said(side.run(RT, &args));
    if ran.code == first.code && ran.stdout == first.stdout {
        "\n(cig run of the lowered text exits and prints as cigar run does: the compiled program is what differs)".to_string()
    } else {
        format!(
            "\n(cig run of the lowered text differs from cigar run too: exit {:?}, standard output\n{})",
            ran.code, ran.stdout
        )
    }
}

/// How many programs are compared at once: `CIGAR_JOBS`, or four, and never
/// more than the machine has cores.
fn jobs_at_once() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::env::var("CIGAR_JOBS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(4)
        .min(cores)
}

/// Compare `cases`, each at its strengths, built every way: a few programs
/// at once, each side of each in folders of its own. The tally is the same
/// in whatever order they end.
fn compare(cigar: &Path, cases: &[Case]) -> Tally {
    let programs: Vec<(&Case, Option<&'static str>)> = cases
        .iter()
        .flat_map(|c| strengths(c).into_iter().map(move |s| (c, s)))
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done: std::sync::Mutex<Vec<(usize, Vec<Row>)>> = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs_at_once() {
            scope.spawn(|| loop {
                let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((case, strength)) = programs.get(n) else {
                    break;
                };
                let rows = rows_of(cigar, case, *strength);
                done.lock().unwrap().push((n, rows));
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(n, _)| *n);
    let mut tally = Tally::default();
    for (n, rows) in done {
        let (case, strength) = programs[n];
        tally.programs += 1;
        let at = match strength {
            Some(s) => format!("turned up to {s}"),
            None => "as declared".to_string(),
        };
        for row in rows {
            // With a filter, what each row's native code did is said too.
            if std::env::var_os("CIGAR_FILTER").is_some() {
                let stats = row.built.stats.trim_end().replace('\n', " | ");
                eprintln!("{} ({at}; {}): {stats}", case.name, row.how);
            }
            tally.rows += 1;
            *tally.by_strength.entry(at.clone()).or_default() += 1;
            if let Some(why) = row.wrong {
                tally
                    .wrong
                    .push(format!("{} ({at}; {}): {why}", case.name, row.how));
                continue;
            }
            if row.built.refused {
                tally.refused += 1;
                continue;
            }
            if row.built.walked {
                tally.walked += 1;
                let name = format!("{} ({at})", case.name);
                if !tally.walked_programs.contains(&name) {
                    tally.walked_programs.push(name);
                }
                // The program has to be what the build said it would be.
                if row.built.stage != "a" {
                    tally.wrong.push(format!(
                        "{} ({at}; {}): refused as a stage c program, and built with no stage asked for it is stage {:?}",
                        case.name, row.how, row.built.stage
                    ));
                    continue;
                }
            }
            *tally.ran.entry(row.how.clone()).or_default() += 1;
            tally.placed += usize::from(row.built.placed);
            let b = &row.built;
            let (held, gave_up) = (b.entered && !b.closed, b.closed);
            if b.lied {
                tally.lied += 1;
                tally.lied_held += usize::from(held);
                tally.lied_gave_up += usize::from(gave_up);
            } else if b.guessed {
                tally.guessed += 1;
                tally.held += usize::from(held);
                tally.gave_up += usize::from(gave_up);
            }
            if row.built.stage == "c" {
                *tally.native.entry(row.how).or_default() += 1;
            }
        }
    }
    tally
}

fn said(tally: &Tally) -> String {
    let per = |m: &BTreeMap<String, usize>| {
        BACK_ENDS
            .iter()
            .flat_map(|b| BODIES.iter().map(move |bodies| built_as(b, *bodies)))
            .map(|how| format!("{how}: {}", m.get(&how).copied().unwrap_or(0)))
            .collect::<Vec<_>>()
            .join("; ")
    };
    format!(
        "compared {} rows of {} programs ({}): {} differ\n  ran on both sides: {}\n  with native code: {}\n  refused alike: {}\n  only the tree-walker runs them (stage a programs): {} rows of {} programs{}\n  showed a place from the map the program carries: {}\n  compiled from a guess of a declared type: {} (ran native code and kept every way into it: {}; gave a way in back to the bytecode: {})\n  built again from types that all lie: {} (kept every way in: {}; gave a way in back: {})",
        tally.rows,
        tally.programs,
        tally
            .by_strength
            .iter()
            .map(|(k, n)| format!("{n} {k}"))
            .collect::<Vec<_>>()
            .join(", "),
        tally.wrong.len(),
        per(&tally.ran),
        per(&tally.native),
        tally.refused,
        tally.walked,
        tally.walked_programs.len(),
        match tally.walked_programs.is_empty() {
            true => String::new(),
            false => format!(": {}", tally.walked_programs.join(", ")),
        },
        tally.placed,
        tally.guessed,
        tally.held,
        tally.gave_up,
        tally.lied,
        tally.lied_held,
        tally.lied_gave_up,
    )
}

#[test]
fn every_cigar_program_runs_compiled_as_cigar_run_runs_it() {
    let Some(src) = std::env::var_os("CIGARSCRIPT_SRC").map(PathBuf::from) else {
        eprintln!("note: compared nothing; CIGARSCRIPT_SRC does not name a cigar-script checkout");
        return;
    };
    assert!(
        src.join("tests/corpus/run").is_dir(),
        "CIGARSCRIPT_SRC is {}, which has no tests/corpus/run: name a cigar-script checkout",
        src.display()
    );
    let cigar = cigar_of(&src).unwrap_or_else(|| {
        panic!(
            "no cigar to compare with: build it in {} (cargo build --release --bin cigar), or name one with CIGAR_BIN",
            src.display()
        )
    });
    let mut cases = Vec::new();
    corpus_cases(&src, "run", &mut cases);
    corpus_cases(&src, "runtime", &mut cases);
    // Files with one thing wrong each: `cigar run` refuses them, and so
    // must the build, in the same words.
    corpus_cases(&src, "check", &mut cases);
    file_cases(&src, "tests/fixtures", &mut cases);
    file_cases(&src, "bench/fixtures", &mut cases);
    let generated = tempfile::tempdir().expect("tempdir");
    generated_cases(&src, generated.path(), &mut cases);
    own_cases(&mut cases);
    let filter = std::env::var("CIGAR_FILTER").ok();
    if let Some(f) = &filter {
        cases.retain(|c| c.name.contains(f.as_str()));
    }
    let tally = compare(&cigar, &cases);
    eprintln!("{}", said(&tally));
    assert!(
        tally.wrong.is_empty(),
        "{}\n\n{}",
        tally.wrong.join("\n\n"),
        said(&tally)
    );
    // Asked with a filter too: fewer files cannot be more of these.
    assert!(
        tally.walked_programs.len() <= MOST_WALKED,
        "{} programs are ones only the tree-walker runs, and {MOST_WALKED} were when this was counted: {}",
        tally.walked_programs.len(),
        said(&tally)
    );
    if filter.is_some() {
        return;
    }
    let ran: usize = tally.ran.values().sum();
    assert!(
        tally.rows >= FLOOR_ROWS && ran >= FLOOR_RAN,
        "the floors are {FLOOR_ROWS} rows and {FLOOR_RAN} that ran: {}",
        said(&tally)
    );
    assert!(
        tally.guessed >= FLOOR_GUESSED && tally.lied >= FLOOR_LIED,
        "the floors are {FLOOR_GUESSED} rows compiled from a guess and {FLOOR_LIED} built again from lies: {}",
        said(&tally)
    );
    assert!(
        tally.placed >= FLOOR_PLACED,
        "{} rows showed a place from the map their program carries, and the floor is {FLOOR_PLACED}: {}",
        tally.placed,
        said(&tally)
    );
    for b in BACK_ENDS {
        let n: usize = BODIES
            .iter()
            .map(|bodies| {
                tally
                    .native
                    .get(&built_as(b, *bodies))
                    .copied()
                    .unwrap_or(0)
            })
            .sum();
        assert!(
            n >= FLOOR_NATIVE,
            "{b} made native code for {n} programs, and the floor is {FLOOR_NATIVE}: {}",
            said(&tally)
        );
    }
}
