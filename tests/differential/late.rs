// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! Native code that comes while a script runs (`DIFF_LATE`; cig-script's
//! decision 0015, otmof-ops/cig-script#256).
//!
//! A run that goes on takes its native code at a sample, wherever it is: its
//! frames go over in the middle of whatever loops and calls they are in, and
//! are in machine code from the next way in. A warmed run never does that,
//! since it has its code before its first step. So each script whose case has
//! a real run of one step is also run with its code coming at a step of the
//! suite's choosing (`CIG_INTERNAL_NATIVE_AT`), and held to the tree-walker:
//! what it printed and exited with, the files it left, its record and journal.
//!
//! - **The code has a body for every function,** so that whatever the frames
//!   are in when it comes, there is a way into it: `cig cherry warm` starts
//!   [`every`], a launcher that asks this build's `cig-cherry` for `--rule
//!   every` and hands its answer on as the plan's ([`as_the_compiler`]), since
//!   a tin holds nothing else. So the bodies are under the runtime's give-up
//!   rule as a user's are. It is made once with no profile and once from the
//!   one the run itself recorded, whose bodies hold their registers on guesses
//!   that every way in has to check first. For every other script the record is
//!   of the run's first [`BEGINNING`] steps alone. Such a body is for what came
//!   until then (decision 0047), and leaves at whatever comes later.
//! - **It comes at steps 1, 2, 3, 5, 8** and so on, each the sum of the two
//!   before it, until a run is over before it came. With `DIFF_LATE=all` it
//!   comes at each of the first [`EACH`] steps, and then as it does without: a
//!   step is where a statement or a loop's turn begins, so that is at every
//!   turn of every loop there is in them. `DIFF_LATE=0` leaves it out.
//! - **And another build comes later,** as a run gets one that knows more of the
//!   script: in one more run the code comes at the stop before each of these, and
//!   once more at this one, as a build of its own. By then the frames are in the
//!   first, in calls and in callbacks of builtins, and go on in the second.
//! - **And a step budget ends where it ends on the tree-walker:** each of
//!   those steps is also the budget of a run whose code came at the one before
//!   it.
//! - **And machine code leaves and is gone back to:** each of them is also how
//!   many steps a body is given at a time (`CIG_INTERNAL_SLICE`, cig-script's
//!   decision 0017) in a run that has its code from its first step on. After
//!   one step, after two and so on every body that can leaves, wherever it is,
//!   and the bytecode has the frame until it meets a way back in.
//! - **And functions lose their code and get it back:** each is also the length
//!   of the turns in which such a run tries its functions with their native
//!   code and without it (`CIG_INTERNAL_TRYING`, the same decision), one after
//!   the other from that step on, by the clock; and once more with each of them
//!   given up, as one is that is slower.
//! - **And all of them at once:** in one more such run all of the machine code is
//!   off for a turn and on for one, to the run's end (cig-script's decision 0012).
//!
//! - **In a build that counts values** (`--features count-values`) each of
//!   these runs also leaves as many lists, maps and scopes behind as one on the
//!   bytecode does, and has no more at a time ([`super::alive`]). A value that
//!   machine code forgets to free, or frees too late, changes nothing a script
//!   prints.
//!
//! The rows cannot tell a run whose code came and was never entered from one
//! that went on in it. So the scripts with a run that counted steps in machine
//! code after it came have a floor in tests/differential.toml (`[late]`).

use std::io::Write;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use cig_native::format::Section;
use cig_native::Rule;

use super::{
    alive, as_a_user_runs_it, canon, copy_tree, engines, generated, journals, native_line, report,
    run, run_folders, tree, warmed_way, what_warm_said, Case, Outcome, Said, Sandbox, Tally, Tools,
    Unit, WarmedWay,
};

/// The steps `DIFF_LATE=all` has native code come at, one after the other,
/// before it goes on in longer strides.
const EACH: u64 = 300;

/// The steps of a run that are recorded for every other script: enough to come to most of it,
/// and few enough that something else comes later.
const BEGINNING: &str = "60";

/// The scripts native code came to while they ran, each counted once.
#[derive(Default, Clone, Copy)]
pub struct Late {
    /// The scripts with such runs.
    pub scripts: usize,
    /// The runs it came in, over both builds.
    pub came: usize,
    /// Of those, the ones that counted steps in machine code afterwards, or
    /// had a call run a typed entry.
    pub inside: usize,
    /// The scripts with one of those.
    pub entered: usize,
    /// The runs that a second build came to as well, and the scripts with one.
    pub twice: usize,
    pub had_two: usize,
    /// The runs that gave a function up, and the scripts with one.
    pub given_up: usize,
    pub gave_up: usize,
    /// The runs whose machine code was all off for a while, and the scripts with one.
    pub off: usize,
    pub were_off: usize,
}

impl Late {
    pub fn add(&mut self, later: Late) {
        self.scripts += later.scripts;
        self.came += later.came;
        self.inside += later.inside;
        self.entered += later.entered;
        self.twice += later.twice;
        self.had_two += later.had_two;
        self.given_up += later.given_up;
        self.gave_up += later.gave_up;
        self.off += later.off;
        self.were_off += later.were_off;
    }
}

/// `DIFF_LATE`: how many of the first steps native code comes at one by one,
/// or `None` where these rows are not made. They are the warmed way's: where
/// that is left out, or its runs are told to load nothing, so are they.
pub fn asked() -> Option<u64> {
    let each = match std::env::var("DIFF_LATE").ok().as_deref().map(str::trim) {
        None | Some("1") => 0,
        Some("all") => EACH,
        Some("0") => return None,
        Some(other) => panic!("DIFF_LATE is `{other}`: 0, 1 or all"),
    };
    matches!(warmed_way(), WarmedWay::Beside | WarmedWay::Only).then_some(each)
}

/// The step after `stop` native code is to come at, where `each` step up to
/// that one is asked for, with the one before it; `before` is the one before
/// `stop`.
fn next_stop(before: u64, stop: u64, each: u64) -> (u64, u64) {
    match stop < each {
        true => (stop, stop + 1),
        // As without: the first of the series past it.
        false if stop == each => {
            let (mut a, mut b) = (1, 2);
            while b <= each {
                (a, b) = (b, a + b);
            }
            (a, b)
        }
        false => (stop, before + stop),
    }
}

/// What this binary is started with to be [`every`]'s compiler: this, the
/// real one's path, and what the real one is asked.
const AS_THE_COMPILER: &str = "--as-the-compiler";

/// The file beside a launcher that is this binary under another name
/// (Windows), which names the real compiler.
#[cfg(not(unix))]
const REAL_COMPILER: &str = "the-real-compiler";

/// A `cig-cherry` in `folder` that gives every function a body
/// ([`as_the_compiler`]): on Unix a line of shell that starts this binary
/// with [`AS_THE_COMPILER`] and the real compiler's path.
#[cfg(unix)]
fn every(tools: &Tools, folder: &Path) -> std::path::PathBuf {
    std::fs::create_dir_all(folder).expect("a folder for the compiler");
    let me = std::env::current_exe().expect("this binary");
    let script = format!(
        "#!/bin/sh\nexec '{}' {AS_THE_COMPILER} '{}' \"$@\"\n",
        me.display(),
        tools.cherry.display()
    );
    let (at, new) = (folder.join("cig-cherry"), folder.join("new"));
    // Renamed in, so that it is never open for writing when it is started.
    std::fs::write(&new, script).expect("the compiler's launcher");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    std::fs::rename(&new, &at).expect("the compiler's launcher in its place");
    folder.to_path_buf()
}

/// [`every`] where the system starts no line of shell (Windows): the
/// launcher is this binary itself under the compiler's name: a second name
/// for the same file, in a folder beside it, so that it is on its volume
/// and nothing is copied. It is one for every case and made once a run of
/// the suite; one left by an earlier build of the suite is another file
/// and is made again. cig starts a compiler with an empty environment and
/// with its own arguments, so what tells this binary that it is the
/// launcher is its name, and what tells it the real compiler is a file
/// beside it ([`REAL_COMPILER`]).
#[cfg(not(unix))]
fn every(tools: &Tools, _folder: &Path) -> std::path::PathBuf {
    static MADE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    MADE.get_or_init(|| {
        let me = std::env::current_exe().expect("this binary");
        let folder = me
            .parent()
            .expect("this binary's folder")
            .join("late-launcher");
        std::fs::create_dir_all(&folder).expect("a folder for the compiler");
        let real = tools.cherry.to_str().expect("the compiler's path as text");
        std::fs::write(folder.join(REAL_COMPILER), real).expect("the real compiler's path");
        let at = folder.join(format!("cig-cherry{}", std::env::consts::EXE_SUFFIX));
        let stamp = |file: &Path| {
            let meta = std::fs::metadata(file).ok()?;
            Some((meta.len(), meta.modified().ok()?))
        };
        if stamp(&at).is_none() || stamp(&at) != stamp(&me) {
            let _ = std::fs::remove_file(&at);
            if std::fs::hard_link(&me, &at).is_err() {
                std::fs::copy(&me, &at).expect("the compiler's launcher");
            }
        }
        folder
    })
    .clone()
}

/// The real compiler's path, where this binary was started under the
/// compiler's name with [`REAL_COMPILER`] beside it.
#[cfg(not(unix))]
fn named_as_the_compiler() -> Option<std::ffi::OsString> {
    let me = std::env::current_exe().ok()?;
    if me.file_stem()? != "cig-cherry" {
        return None;
    }
    let real = std::fs::read_to_string(me.parent()?.join(REAL_COMPILER)).ok()?;
    Some(real.into())
}

#[cfg(unix)]
fn named_as_the_compiler() -> Option<std::ffi::OsString> {
    None
}

/// This binary was started as [`every`]'s compiler: ask the real one, with a
/// body for every function where it is to make any, and say what it answers,
/// its section under the plan's rule. `None` where it was started as the suite.
pub fn as_the_compiler() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    let real = match named_as_the_compiler() {
        Some(real) => real,
        None => {
            if args.next()? != AS_THE_COMPILER {
                return None;
            }
            args.next().expect("the real compiler's path")
        }
    };
    let asked: Vec<_> = args.collect();
    let makes = asked
        .first()
        .is_some_and(|a| a == "entries" || a == "bodies");
    let mut c = Command::new(real);
    c.args(&asked)
        .stdin(Stdio::inherit())
        .stderr(Stdio::inherit());
    if makes {
        c.args(["--rule", "every"]);
    }
    let out = c.output().expect("the real compiler starts");
    let code = out.status.code().and_then(|c| u8::try_from(c).ok());
    let said = match (makes, code, out.stdout.is_empty()) {
        (true, Some(0), false) => {
            let mut section = Section::parse(&out.stdout).expect("a section");
            section.rule = Rule::Loops;
            section.to_bytes().expect("the section again")
        }
        _ => out.stdout,
    };
    std::io::stdout().write_all(&said).expect("standard output");
    Some(ExitCode::from(code.unwrap_or(1)))
}

/// The `PATH` `cig cherry warm` is given to find [`every`]'s compiler: its
/// folder first. On Unix the system's two folders follow, as they always
/// did here; the launcher asks `PATH` for nothing. Elsewhere what follows
/// is the `PATH` there is, by the system's own rule for joining one.
fn path_with(launcher: &Path) -> std::ffi::OsString {
    #[cfg(unix)]
    {
        let mut path = launcher.to_path_buf().into_os_string();
        path.push(":/usr/bin:/bin");
        path
    }
    #[cfg(not(unix))]
    {
        let rest = std::env::var_os("PATH").unwrap_or_default();
        let all = std::iter::once(launcher.to_path_buf()).chain(std::env::split_paths(&rest));
        std::env::join_paths(all).expect("a PATH with the launcher's folder first")
    }
}

/// What one run came to, all of it compared.
#[derive(PartialEq, Debug, Default)]
struct Came {
    out: Vec<Outcome>,
    files: String,
    journals: String,
}

/// The rows of one case (see the module's own words): one for each build.
/// `root` is the case's sandbox, with the work tree in `work` and the home in
/// `home`, and `each` is [`asked`]'s.
pub fn native_code_comes_at_any_step(
    tools: &Tools,
    case: &Case,
    sandbox: &Sandbox<'_>,
    root: &Path,
    script_name: &str,
    each: u64,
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
    let (work, home) = (root.join("work"), root.join("home"));
    let stats = root.join("late-stats");
    let recorded = root.join("late.cigprof");
    let values = alive::Counts::under(root);
    let pace = alive::Pace::of(&case.script);
    let launcher = every(tools, &root.join("late-cherry"));
    // `cig` in this case's sandbox, as a user runs it.
    let cig = || {
        let mut c = Command::new(&tools.cig);
        (sandbox.env)(&mut c);
        c
    };
    let seen = |out: Outcome| -> (Came, Vec<String>) {
        let order = run_folders(&home);
        let came = Came {
            out: canon(std::slice::from_ref(&out), false, false),
            files: tree(&work),
            journals: journals(&home, &order),
        };
        (came, engines(&home, &order))
    };
    // One run of the script, with a budget of so many steps where there is one.
    let run_it = |mut c: Command, budget: Option<u64>| {
        c.arg("run");
        if let Some(steps) = budget {
            c.args(["--max-steps", &steps.to_string()]);
        }
        seen(run(c.args([script_name, "--"]).args(&step.args)))
    };
    (sandbox.lay_out)();
    let (want, _) = run_it(cig(), None);
    // What that run sees, for the build with guesses, or what its beginning does.
    (sandbox.lay_out)();
    let mut c = cig();
    c.arg("__feedback").arg("--profile").arg(&recorded);
    let guesses = match case.script.bytes().map(u32::from).sum::<u32>() % 2 {
        0 => "on guesses",
        _ => {
            c.args(["--steps", BEGINNING]);
            "on guesses of its beginning"
        }
    };
    run(c.args([script_name, "--"]).args(&step.args));
    let mut counts = Late::default();
    for (build, profile) in [("every body", None), (guesses, Some(&recorded))] {
        if profile.is_some_and(|at| !at.is_file()) {
            continue;
        }
        (sandbox.lay_out)();
        let mut c = cig();
        as_a_user_runs_it(&mut c, case);
        c.env("PATH", path_with(&launcher)).args(["cherry", "warm"]);
        if let Some(at) = profile {
            c.arg("--profile").arg(at);
        }
        let warm = run(c.arg(script_name));
        match what_warm_said(script_name, &warm) {
            Ok(Said::Warmed { .. }) => {}
            Ok(Said::Nothing(_)) => continue,
            Err(why) => {
                report(
                    tally,
                    &format!("{} (warmed for DIFF_LATE, {build})", case.script),
                    false,
                    || format!("cig cherry warm {why}: {warm:?}"),
                );
                continue;
            }
        }
        let kept = root.join("late-home");
        let _ = std::fs::remove_dir_all(&kept);
        std::fs::rename(&home, &kept).expect("the warmed home put aside");
        (sandbox.lay_out)();
        copy_tree(&kept, &home).expect("the warmed home put back");
        let mut c = cig();
        as_a_user_runs_it(&mut c, case);
        // How many values the bytecode has and leaves, in a build that counts them:
        // what it leaves is what a cycle holds. It takes no samples, at which the VM lets go
        // of what a call has left behind (cig-script's decision 0037, section 4): nor does a
        // run here before its code comes.
        c.env("CIG_NATIVE", "0").env("CIG_PROFILE", "off");
        values.ask(&mut c, pace);
        run_it(c, None);
        let by_bytecode = values.said();
        assert_eq!(by_bytecode.is_some(), cfg!(feature = "count-values"));
        // A run whose code comes as `at` says it, with these variables set too, and
        // what it said of that.
        let comes = |at: String, budget: Option<u64>, with: Option<(&str, String)>| {
            (sandbox.lay_out)();
            copy_tree(&kept, &home).expect("the warmed home put back");
            let _ = std::fs::remove_file(&stats);
            let mut c = cig();
            as_a_user_runs_it(&mut c, case);
            c.env("CIG_INTERNAL_NATIVE_AT", at)
                .env("CIG_INTERNAL_NATIVE_STATS", &stats)
                .env_remove("CIG_NATIVE")
                .envs(with);
            values.ask(&mut c, pace);
            let (got, engines) = run_it(c, budget);
            let lines = std::fs::read_to_string(&stats).unwrap_or_default();
            let line = match lines.lines().collect::<Vec<_>>()[..] {
                [one] => native_line(one).filter(|line| line.refused == 0),
                _ => None,
            };
            // A budget ends a run wherever it is.
            let kept = match budget {
                None => alive::wrong(values.said(), by_bytecode, pace),
                Some(_) => None,
            };
            let wrong = match (&engines[..], line) {
                ([on], Some(_)) if on == "vm" => kept,
                (_, None) => Some(format!("not one line with nothing refused: {lines:?}")),
                _ => Some(format!("its record names the engine {engines:?}")),
            };
            (got, line, wrong)
        };
        // One whose code comes at step `at`.
        let late = |at: u64, budget, with| comes(format!("1:{at}"), budget, with);
        let differs = |want: &Came, got: &Came| {
            (got != want).then(|| {
                format!("it does not end as the tree-walker does:\ntree-walker: {want:#?}\nit: {got:#?}")
            })
        };
        let (mut came, mut inside, mut twice, mut given_up, mut off) = (0, 0, 0, 0, 0);
        let mut wrong: Option<String> = None;
        let (mut before, mut stop) = (1, 1);
        while wrong.is_none() {
            let (got, line, odd) = late(stop, None, None);
            wrong = differs(&want, &got).or(odd);
            let Some(line) = line.filter(|line| line.loaded) else {
                // The run was over before it came.
                break;
            };
            came += 1;
            inside += usize::from(line.steps > 0 || line.unit == Unit::Ran);
            if wrong.is_none() && stop > 1 {
                (sandbox.lay_out)();
                let (want, _) = run_it(cig(), Some(stop));
                let (got, _, odd) = late(before, Some(stop), None);
                wrong = differs(&want, &got).or(odd);
                wrong = wrong
                    .map(|why| format!("a budget of {stop}, native code from {before} on: {why}"));
            }
            if wrong.is_none() && stop > 1 {
                let (got, line, odd) = comes(format!("{before}:1:{}", stop - before), None, None);
                twice += usize::from(line.is_some_and(|line| line.builds > 1));
                wrong = differs(&want, &got).or(odd);
                wrong =
                    wrong.map(|why| format!("a build at {before} and another at {stop}: {why}"));
            }
            for (name, value, what) in [
                ("CIG_INTERNAL_SLICE", format!("{stop}"), "given out"),
                (
                    "CIG_INTERNAL_TRYING",
                    format!("{stop}:{stop}"),
                    "tried in turns",
                ),
                (
                    "CIG_INTERNAL_TRYING",
                    format!("{stop}:{stop}:give-up"),
                    "given up after turns",
                ),
                (
                    "CIG_INTERNAL_TRYING",
                    format!("{stop}:{stop}:whole"),
                    "all off and on in turns",
                ),
            ] {
                if wrong.is_some() {
                    break;
                }
                let (got, line, odd) = late(1, None, Some((name, value)));
                given_up += usize::from(line.is_some_and(|line| line.given_up > 0));
                off += usize::from(line.is_some_and(|line| line.offs > 0));
                wrong = differs(&want, &got).or(odd);
                wrong = wrong.map(|why| {
                    format!("native code from the first step on, {what} of {stop} steps: {why}")
                });
            }
            (before, stop) = next_stop(before, stop, each);
        }
        counts.came += came;
        counts.inside += inside;
        counts.twice += twice;
        counts.given_up += given_up;
        counts.off += off;
        report(
            tally,
            &format!(
                "{} native_code_comes_at_any_step ({build}: it came in {came} runs, {inside} went on in it, {twice} got a second build, {given_up} gave a function up, {off} had all of it off)",
                case.script
            ),
            wrong.is_none(),
            || format!("native code came at step {stop}: {}", wrong.unwrap_or_default()),
        );
    }
    counts.scripts = 1;
    counts.entered = usize::from(counts.inside > 0);
    counts.had_two = usize::from(counts.twice > 0);
    counts.gave_up = usize::from(counts.given_up > 0);
    counts.were_off = usize::from(counts.off > 0);
    tally.late.add(counts);
    if !generated(case) {
        tally.late_own.add(counts);
    }
}

/// The steps the rows choose, before any script runs.
pub fn knows_where_it_comes() {
    let stops = |each: u64, n: usize| -> Vec<u64> {
        let (mut before, mut stop) = (1, 1);
        let mut out = Vec::new();
        for _ in 0..n {
            out.push(stop);
            (before, stop) = next_stop(before, stop, each);
        }
        out
    };
    assert_eq!(stops(0, 9), [1, 2, 3, 5, 8, 13, 21, 34, 55]);
    assert_eq!(stops(6, 10), [1, 2, 3, 4, 5, 6, 8, 13, 21, 34]);
    assert_eq!(stops(8, 11), [1, 2, 3, 4, 5, 6, 7, 8, 13, 21, 34]);
}
