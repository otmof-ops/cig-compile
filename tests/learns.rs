// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! cig's chooser learns, end to end (cig-script#339; decision 0021 here,
//! decision 0023 there): the real `cig`, the real `cig-cherry`, and the
//! machine's own clock.
//!
//! The model that says what pays is made wrong on purpose, in both
//! directions, by a small `cig-cherry` of the test's own that adds `--model`
//! to what `cig` asks:
//!
//! - **`--model none`** refuses everything. A script whose hot loop is
//!   several times faster as machine code has to get its machine code all
//!   the same, within a stated number of runs, and keep it;
//! - **`--model all`** compiles everything. A script that is slower with a
//!   body for every function has to be back on its bytecode within a
//!   hundred runs, and stay there. So has one whose first run goes on for so
//!   long that it takes that code itself, and that has no run on its bytecode
//!   to be held to.
//!
//! And a script that changed, and a compiler that changed, start over.
//!
//! With the model as it is, hot code that the count of steps says nothing of is found all the
//! same: a sort key, and a loop that only calls.
//!
//! Every run is started on one processor: cig holds a run only to runs on
//! the same kind of processor, and a busy machine with two kinds scatters
//! them.
//!
//! `cig` is another repository's binary, so the tests take its path from
//! `CIG_LEARNS_CIG` and say that they were skipped where it is not set. It
//! has to be the `cig` this tree's `cigscript` is, since a compiler built for
//! another cig is refused.

#![cfg(all(unix, any(target_arch = "x86_64", target_arch = "aarch64")))]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const CHERRY: &str = env!("CARGO_BIN_EXE_cig-cherry");

/// One function with one loop, called from a loop of the top level: 48
/// million turns of integer arithmetic a run, 144 million steps. The model takes it at once
/// where it is asked, with a typed entry, and it runs several times as fast
/// compiled.
const HOT: &str = "pull work(n) {\n  roll t = 0\n  roll j = 0\n  while j < n {\n    t = (t * 31 + j) % 1000003\n    j += 1\n  }\n  snuff t\n}\nroll all = 0\nfor k in 0..24 {\n  all = (all + work(2000000)) % 1000003\n}\nexhale all\n";

/// The `cig` under test, where the environment names one.
fn cig() -> Option<PathBuf> {
    let named = std::env::var_os("CIG_LEARNS_CIG").map(PathBuf::from);
    if named.is_none() {
        eprintln!("note: skipped; CIG_LEARNS_CIG does not name the cig to run");
    }
    named
}

/// A home of its own, with a compiler in cig's own place there.
struct Home {
    dir: tempfile::TempDir,
    cig: PathBuf,
}

/// One run of a script, as `--explain-tiers --json` tells it.
struct Ran {
    /// What the script printed.
    out: String,
    /// The time a processor worked for the process and what it waited for:
    /// what cig's own timing goes by, and what a busy machine changes least.
    took: Duration,
    /// What the run says of its tiers.
    tiers: serde_json::Value,
}

impl Ran {
    /// The function named `name`, where the run says something of it.
    fn function(&self, name: &str) -> Option<&serde_json::Value> {
        let all = self.tiers["functions"].as_array()?;
        all.iter().find(|f| f["name"] == name)
    }

    /// The steps `name` did in native code and on its bytecode.
    fn steps(&self, name: &str) -> (u64, u64) {
        let of = |key: &str| {
            let f = self.function(name);
            f.and_then(|f| f[key].as_u64()).unwrap_or(0)
        };
        (of("native_steps"), of("steps"))
    }

    /// The steps the run's functions did on their bytecode, all together,
    /// as its samples have them.
    fn on_bytecode(&self) -> u64 {
        let all = self.tiers["functions"].as_array();
        let each = all.into_iter().flatten();
        each.map(|f| f["steps"].as_u64().unwrap_or(0)).sum()
    }

    /// `name` ran natively: of the `all` steps it does on its bytecode
    /// where it has no native code, it did a twentieth or less there. (A
    /// typed entry counts no steps of its own, so what is asked is what was
    /// left to the bytecode.)
    fn is_native(&self, name: &str, all: u64) -> bool {
        let (_, bytecode) = self.steps(name);
        bytecode <= all / 20
    }

    /// How the script's timing stands, and what this run was told to run on
    /// (cig-script's decision 0012).
    fn timing(&self) -> (&str, &str) {
        let timing = &self.tiers["timing"];
        let word = |key: &str| timing[key].as_str().unwrap_or("");
        (word("state"), word("run"))
    }

    /// The run had no native code at all, or was told to go without it.
    fn is_on_bytecode(&self) -> bool {
        let all = self.tiers["functions"].as_array();
        let native: u64 = all
            .into_iter()
            .flatten()
            .map(|f| f["native_steps"].as_u64().unwrap_or(0))
            .sum();
        native == 0
    }
}

impl Home {
    /// A home whose compiler adds `--model <model>` to each question asked
    /// with `--auto`, or nothing where that is empty; `note` is a line of the
    /// launcher that says nothing, so that another one is another file.
    fn new(cig: &Path, model: &str, note: &str) -> Home {
        // Under the build's own folder for tests, and not the system's
        // temporary one: a compiler has to be started from here, and where
        // that folder allows no program to run, none would be.
        let dir = tempfile::Builder::new()
            .prefix("learns-")
            .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
            .expect("a home");
        // The `cig` has a folder of its own there: it looks for a compiler
        // beside itself first, and the one the environment names may lie
        // beside the real one.
        let alone = dir.path().join("alone");
        std::fs::create_dir(&alone).expect("its folder");
        let own = alone.join("cig");
        if std::fs::hard_link(cig, &own).is_err() {
            std::fs::copy(cig, &own).expect("a copy of cig");
        }
        let home = Home { dir, cig: own };
        home.compiler(model, note);
        home
    }

    fn own(&self) -> PathBuf {
        self.dir.path().join(".cigscript")
    }

    /// Where the launcher writes each command line it is started with.
    fn log(&self) -> PathBuf {
        self.dir.path().join("asked.log")
    }

    /// The questions the compiler was asked with `--auto`, a line each.
    fn asked(&self) -> Vec<String> {
        let log = std::fs::read_to_string(self.log()).unwrap_or_default();
        let auto = log.lines().filter(|line| line.contains(" --auto"));
        auto.map(str::to_string).collect()
    }

    /// How many of them named a function to try.
    fn tries(&self) -> usize {
        let asked = self.asked();
        asked.iter().filter(|line| line.contains(" --try ")).count()
    }

    /// Put the launcher in cig's own place: what an installer puts there may
    /// be a small program that starts the compiler.
    fn compiler(&self, model: &str, note: &str) {
        let bin = self.own().join("bin");
        std::fs::create_dir_all(&bin).expect("its folder");
        let model = match model {
            "" => String::new(),
            model => format!(" --model {model}"),
        };
        let text = format!(
            "#!/bin/sh\n# {note}\necho \"$*\" >> '{log}'\ncase \" $* \" in\n  *\" --auto \"*) exec '{CHERRY}' \"$@\"{model} ;;\nesac\nexec '{CHERRY}' \"$@\"\n",
            log = self.log().display()
        );
        let path = bin.join("cig-cherry");
        // Written beside it and put in its place: a file is never changed
        // under a process that reads it.
        let new = bin.join("cig-cherry.new");
        std::fs::write(&new, text).expect("the launcher");
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).expect("its mode");
        std::fs::rename(&new, &path).expect("in its place");
    }

    fn command(&self) -> Command {
        let home = self.dir.path();
        let mut c = Command::new(&self.cig);
        c.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home)
            .env("CIGSCRIPT_HOME", self.own())
            .env("CIGO_HOME", home.join(".cig-orchestrator"))
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("CIG_SEAL_KEY", "file")
            // The run waits for the compiler it starts: each run then finds
            // what the one before it left.
            .env("CIG_WARM", "wait")
            // No step budget: the default one ends a run at ten million steps,
            // and a try is asked only of runs longer than that.
            .env("CIG_MAX_STEPS", "0")
            .current_dir(home);
        on_one_processor(&mut c);
        c
    }

    /// `cig config <key> <value>` in this home.
    fn set(&self, key: &str, value: &str) {
        let o = self.command().args(["config", key, value]).output();
        let o = o.expect("cig starts");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }

    /// Write `text` as the script `name`.
    fn script(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).expect("the script");
        path
    }

    /// One run of `script`, with what it says of its tiers; `more` is put
    /// into its environment.
    fn run_with(&self, script: &Path, more: &[(&str, &str)]) -> Ran {
        let mut c = self.command();
        c.args(["run", "--explain-tiers", "--json"]).arg(script);
        for (name, value) in more {
            c.env(name, value);
        }
        // Its streams go to files, so that nothing has to be read while it
        // runs, and the system says what the process took when it is waited
        // for.
        let (out, err) = (self.dir.path().join("out"), self.dir.path().join("err"));
        c.stdout(std::fs::File::create(&out).expect("a file"));
        c.stderr(std::fs::File::create(&err).expect("a file"));
        // It is waited for by its number, for what the system says it took.
        #[expect(clippy::zombie_processes)]
        let child = c.spawn().expect("cig starts");
        let (status, took) = waited(child.id());
        let text = std::fs::read_to_string(&out).unwrap_or_default();
        let said = std::fs::read_to_string(&err).unwrap_or_default();
        assert_eq!(status, 0, "{said}\n{text}");
        // The script's own lines, then the run's record, and last what it
        // says of its tiers: a line of JSON each.
        let (before, json) = text.trim_end().rsplit_once('\n').unwrap_or(("", &text));
        let own: Vec<&str> = before
            .lines()
            .take_while(|line| !line.starts_with("{\"run\":"))
            .collect();
        let out = own.join("\n");
        let mut said: serde_json::Value =
            serde_json::from_str(json).unwrap_or_else(|e| panic!("{e}: {json}"));
        let tiers = said["tiers"].take();
        assert!(tiers.is_object(), "{json}");
        Ran { out, took, tiers }
    }

    fn run(&self, script: &Path) -> Ran {
        self.run_with(script, &[])
    }

    /// What the kept profile says of `script`, as `cig __feedback --kept`
    /// prints it.
    fn kept(&self, script: &Path) -> String {
        let mut c = self.command();
        let o = c.args(["__feedback", "--kept"]).arg(script).output();
        String::from_utf8_lossy(&o.expect("cig starts").stdout).to_string()
    }
}

/// Have what `c` starts run on one processor, the first. A machine has
/// processors of more than one kind, and a busy one puts each run where
/// there is room. cig holds a run only to runs on the same kind, so on such
/// a machine it takes several times as many runs to tell two paths apart,
/// and the time a processor worked says as much of the processor as of the
/// work. Here every run is on the same one, as busy as the machine is.
/// Where the system has no such call, or refuses, a run goes where it is put.
#[cfg(target_os = "linux")]
fn on_one_processor(c: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: the closure runs in the child between `fork` and `exec` and
    // makes one system call, on a set that lies on its own stack: nothing
    // is allocated and nothing of this process is touched.
    unsafe {
        c.pre_exec(|| {
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            libc::CPU_SET(0, &mut set);
            libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
            Ok(())
        });
    }
}

#[cfg(not(target_os = "linux"))]
fn on_one_processor(_: &mut Command) {}

/// Wait for the process `pid`, a child of this one: its exit status, and the
/// time a processor worked for it and for what it waited for itself.
fn waited(pid: u32) -> (i32, Duration) {
    let mut status = 0;
    // SAFETY: `wait4` writes one integer and one `rusage`, which are both
    // here and live through the call, for a child this process started and
    // has not waited for.
    let mut used: libc::rusage = unsafe { std::mem::zeroed() };
    let got = unsafe { libc::wait4(pid as libc::pid_t, &mut status, 0, &mut used) };
    assert_eq!(got, pid as libc::pid_t, "wait4");
    let of = |t: libc::timeval| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
    let code = match libc::WIFEXITED(status) {
        true => libc::WEXITSTATUS(status),
        false => -1,
    };
    (code, of(used.ru_utime) + of(used.ru_stime))
}

/// The middle one of `times`.
fn median(times: &[Duration]) -> Duration {
    let mut sorted = times.to_vec();
    sorted.sort();
    sorted.get(sorted.len() / 2).copied().unwrap_or_default()
}

/// Run `script` until `work` runs natively from its start to its end: the
/// runs it took, the time of each before that, and that run.
fn until_native(home: &Home, script: &Path, all: u64) -> (usize, Vec<Duration>, Ran) {
    let most = MOST_RUNS;
    let mut before = Vec::new();
    for run in 1..=most {
        let ran = home.run(script);
        if ran.is_native("work", all) {
            return (run, before, ran);
        }
        before.push(ran.took);
    }
    panic!(
        "after {most} runs `work` is on its bytecode still: {}",
        home.kept(script)
    );
}

/// The most runs a script takes to run natively where the model refuses
/// it, after two that only kept its profile: one has the compiler's no,
/// and is long enough to ask for the try itself once it has spent a hundred
/// questions' worth on the function's bytecode. The next has the build with
/// the body to be tried, and the trial's answer in its first tenth. Seven,
/// to leave room for a profile that settles a run later and for a trial
/// that a busy machine cuts short.
const MOST_RUNS: usize = 7;

/// A model that refuses everything, and a script whose hot loop is several
/// times faster as machine code: within [`MOST_RUNS`] runs it runs natively,
/// and twenty more runs keep it so. Then the script changes, and then the
/// compiler: each time it starts over, and gets there again.
#[test]
fn a_function_the_model_refused_is_found_faster_and_kept() {
    let Some(cig) = cig() else {
        return;
    };
    let home = Home::new(&cig, "none", "one");
    let script = home.script("hot.cig", HOT);
    // On its bytecode alone, with nothing asked of anybody, for the time
    // and the steps to hold the others to: the second such run is on the VM
    // from its first step.
    let off = [("CIG_WARM", "off")];
    home.run_with(&script, &off);
    let plain = home.run_with(&script, &off);
    assert!(plain.is_on_bytecode());
    assert_eq!(home.asked(), Vec::<String>::new());
    let want = plain.out.clone();
    let (_, all) = plain.steps("work");
    assert!(
        all > 100_000_000,
        "{all} steps of `work` on its bytecode: {}",
        plain.tiers
    );

    let (runs, before, first) = until_native(&home, &script, all);
    assert_eq!(first.out, want);
    // The kept profile has the answer, and the compiler was told that
    // nothing pays: only the trial put the function there.
    let kept = home.kept(&script);
    assert!(kept.contains(" tried=yes"), "{kept}");
    // Every fifth of them is followed by a run on the bytecode alone, so
    // that the two times are of the same minutes of the same machine.
    let native_off = [("CIG_NATIVE", "0")];
    let (mut after, mut beside) = (vec![first.took], vec![plain.took]);
    for run in 0..20 {
        if run % 5 == 4 {
            let slow = home.run_with(&script, &native_off);
            assert!(slow.is_on_bytecode(), "{}", slow.tiers);
            beside.push(slow.took);
        }
        let ran = home.run(&script);
        assert_eq!(ran.out, want, "run {run}");
        assert!(
            ran.is_native("work", all),
            "run {run} after it switched: {:?} steps native and on bytecode\n{}",
            ran.steps("work"),
            ran.tiers
        );
        after.push(ran.took);
    }
    let (slow, fast) = (median(&beside), median(&after));
    eprintln!(
        "learns: --model none: native after {runs} runs; processor time {:.0} ms a run on its bytecode (median of {}), {:.0} ms a run before the switch (median, the compiler's among it), {:.0} ms after (median of {}): {:.2} of the bytecode's",
        slow.as_secs_f64() * 1e3,
        beside.len(),
        median(&before).as_secs_f64() * 1e3,
        fast.as_secs_f64() * 1e3,
        after.len(),
        fast.as_secs_f64() / slow.as_secs_f64().max(f64::MIN_POSITIVE)
    );
    // Half as long again on its bytecode, at the least: it measures two
    // and a half to three times, and a busy machine moves either side.
    assert!(
        fast * 3 < slow * 2,
        "{fast:?} after and {slow:?} on its bytecode"
    );

    // A changed script is another module: nothing is known of it, and it
    // earns its try again on its own bytecode.
    let changed = home.script("hot.cig", &HOT.replace("0..24", "0..25"));
    let again = home.run(&changed);
    let (native, bytecode) = again.steps("work");
    assert!(
        bytecode > 59_000_000,
        "the changed script's first run: {native} steps native, {bytecode} on bytecode"
    );
    let (runs, _, _) = until_native(&home, &changed, all);
    eprintln!(
        "learns: --model none: a changed script is native after {} runs",
        runs + 1
    );

    // Another compiler is another maker: its marks are its own, so the yes
    // of the one before it is not believed, and the script starts over.
    home.compiler("none", "two");
    let again = home.run(&changed);
    let (native, bytecode) = again.steps("work");
    assert!(
        bytecode > 59_000_000,
        "the first run under another compiler: {native} steps native, {bytecode} on bytecode"
    );
    let (runs, _, last) = until_native(&home, &changed, all);
    eprintln!(
        "learns: --model none: under another compiler it is native after {} runs",
        runs + 1
    );
    assert_eq!(
        last.out,
        home.run_with(&changed, &[("CIG_NATIVE", "0")]).out
    );
    assert!(home.kept(&changed).contains(" tried=yes"));
}

/// [`HOT`] with fewer turns: `calls` calls of `turns` turns each.
fn sized(calls: u32, turns: u32) -> String {
    HOT.replace("0..24", &format!("0..{calls}"))
        .replace("work(2000000)", &format!("work({turns})"))
}

/// What is not eligible is never tried, whatever the draw: a script run
/// once, a short one, one with `warm` off, and one the draw says no to. And
/// the same script that is eligible is tried, by the same draw, so each
/// "never" here is the rule's and not the test's.
#[test]
fn a_try_is_asked_only_of_runs_that_are_eligible() {
    let Some(cig) = cig() else {
        return;
    };
    // The draw says yes whenever it is made.
    let yes = [("CIG_INTERNAL_TRY_DRAW", "0")];
    let never = [("CIG_INTERNAL_TRY_DRAW", "1000")];
    // Long enough to hold a whole trial twice, and not so long that it asks
    // by itself while it runs.
    let middling = sized(8, 600_000);
    let home = Home::new(&cig, "none", "one");
    let script = home.script("mid.cig", &middling);
    home.run_with(&script, &yes);
    // Run once, it was asked about at the most (the model said no) and
    // nothing was tried: its profile is one run's.
    assert_eq!(home.tries(), 0, "{:?}", home.asked());
    // Run again, it settles, and then it is tried: the same draw, the same
    // script.
    let (mut runs, mut steps) = (1, 0);
    while home.tries() == 0 && runs < 6 {
        steps = steps.max(home.run_with(&script, &yes).on_bytecode());
        runs += 1;
    }
    assert_eq!(home.tries(), 1, "after {runs} runs: {:?}", home.asked());
    assert!(
        (11_300_000..60_000_000).contains(&steps),
        "the script is to be between a whole trial twice and a hundred questions: {steps} steps"
    );
    eprintln!("learns: a script of {steps} steps is tried at the end of its run {runs}");
    // One function at a time, and each once: more runs ask for no other.
    for _ in 0..4 {
        home.run_with(&script, &yes);
    }
    assert_eq!(home.tries(), 1, "{:?}", home.asked());

    // The draw says no: the same runs, and nothing is tried.
    let home = Home::new(&cig, "none", "one");
    let script = home.script("mid.cig", &middling);
    for _ in 0..6 {
        home.run_with(&script, &never);
    }
    assert!(!home.asked().is_empty(), "the ordinary question was asked");
    assert_eq!(home.tries(), 0, "{:?}", home.asked());

    // A short script, with a warm function and a settled profile and the
    // compiler's no: too short to hold a trial, so no draw is made for it.
    let home = Home::new(&cig, "none", "one");
    let script = home.script("short.cig", &sized(2, 200_000));
    let mut steps = 0;
    for _ in 0..6 {
        steps = home.run_with(&script, &yes).on_bytecode();
    }
    assert!((100_000..11_300_000).contains(&steps), "{steps} steps");
    assert!(!home.asked().is_empty(), "the ordinary question was asked");
    assert_eq!(home.tries(), 0, "{:?}", home.asked());

    // With `warm` off nothing is asked at all.
    let home = Home::new(&cig, "none", "one");
    let script = home.script("mid.cig", &middling);
    for _ in 0..5 {
        home.run_with(
            &script,
            &[("CIG_INTERNAL_TRY_DRAW", "0"), ("CIG_WARM", "off")],
        );
    }
    assert_eq!(home.asked(), Vec::<String>::new());
}

/// A script that is clearly slower with a body for every function: one
/// loop that makes it warm, and `functions` small functions that are each
/// called once. Each takes a list, so none has a typed entry, and the plan
/// gives none of them machine code. With a body for each, a run reads,
/// checks and maps one more piece of code for every function it calls, to
/// run three instructions of it: with 360 of them it takes twice as long. It is
/// what a script with many commands is to a compiler that takes everything.
///
/// (120 were enough once. With so few it takes no longer than the bytecode now.)
fn many(functions: u32, turns: u32) -> String {
    let mut text = String::from(
        "pull hot(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += i % 7\n  }\n  snuff t + xs[0]\n}\n",
    );
    for k in 0..functions {
        text.push_str(&format!(
            "pull f{k}(xs, x) {{\n  snuff xs[0] + x + {k}\n}}\n"
        ));
    }
    text.push_str(&format!("stick xs = [1]\nroll acc = hot(xs, {turns})\n"));
    for k in 0..functions {
        text.push_str(&format!("acc = (acc + f{k}(xs, acc)) % 1000003\n"));
    }
    text.push_str("exhale acc\n");
    text
}

/// What [`until_given_up`] saw on the way.
struct GivenUp {
    /// The runs it took.
    runs: usize,
    /// What the native code's time was of the bytecode's.
    ratio: f64,
}

/// Run `script` until its runs have decided against the native code they
/// had: a verdict from before counts for nothing until a run had some.
fn until_given_up(home: &Home, script: &Path) -> GivenUp {
    let mut had = false;
    for run in 1..=100 {
        let ran = home.run(script);
        had |= !ran.is_on_bytecode();
        // Only after it had its native code: a verdict from before another
        // compiler came stands until that one's build is there.
        if had && ran.timing() == ("slower", "bytecode") {
            return GivenUp {
                runs: run,
                ratio: ran.tiers["timing"]["ratio"].as_f64().unwrap_or(0.0),
            };
        }
    }
    let last = home.run(script);
    panic!(
        "after a hundred runs the script has its native code still: timing {}, native {}, asked {:?}",
        last.tiers["timing"],
        last.tiers["native"]["why"],
        home.asked()
    );
}

/// What [`starts_over`] saw.
struct Again {
    /// The run at whose end the compiler was first asked.
    asked_in: usize,
    /// The first run that had native code, which was timed as a new build's.
    native_in: usize,
    /// The verdict its runs came to within a hundred, where they came to
    /// one: the run, the word, and the native code's time over the
    /// bytecode's.
    verdict: Option<(usize, String, f64)>,
}

impl std::fmt::Display for Again {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (asked, native) = (self.asked_in, self.native_in);
        write!(
            f,
            "is asked about in run {asked}, has its native code in run {native}, and "
        )?;
        match &self.verdict {
            Some((run, word, ratio)) => write!(f, "is found {word} in run {run} ({ratio:.2})"),
            None => write!(f, "has no verdict after a hundred runs"),
        }
    }
}

/// Run `script`, whose text or whose compiler has changed, until its runs
/// have a verdict on the native code that is made for it now. It starts
/// over: the compiler is asked within four runs, a run within seven has the
/// new build, and that run is timed as a new build's is, whatever the runs
/// decided of the one before.
///
/// **The verdict is said and not held to anything here.** It is the rule
/// the first part of the test holds to a hundred runs. A machine whose
/// processors change their speed under load moves a run's time by a
/// factor of two from one minute to the next, and three runs of a new
/// build that happen to be quick are "plainly faster" than the bytecode's
/// runs of a minute before. (It was seen with a script that is a fifth
/// slower compiled: found faster at 0.85.)
fn starts_over(home: &Home, script: &Path) -> Again {
    let before = home.asked().len();
    let (mut asked_in, mut native_in) = (None, None);
    let (mut verdict, mut anew) = (None, false);
    for run in 1..=100 {
        let ran = home.run(script);
        if home.asked().len() > before {
            asked_in.get_or_insert(run);
        }
        let (state, on) = ran.timing();
        if native_in.is_none() && !ran.is_on_bytecode() {
            native_in = Some(run);
        }
        // The first run with the new build that is timed at all (one that
        // took its code while it ran is not) is timed as a new build's.
        if native_in.is_some() && !anew && !state.is_empty() {
            assert!(
                matches!(state, "checking" | "trial"),
                "the new build is timed from the start: {} ({on})",
                ran.tiers["timing"]
            );
            anew = true;
        }
        if anew && matches!(state, "slower" | "faster" | "same") {
            let ratio = ran.tiers["timing"]["ratio"].as_f64().unwrap_or(0.0);
            verdict = Some((run, state.to_string(), ratio));
            break;
        }
        assert!(
            native_in.is_some() || run < 7,
            "after seven runs it has no native code: asked {:?}",
            home.asked()
        );
    }
    // A changed script's first run makes its module, its second keeps a
    // profile, and its third agrees with that and asks.
    let asked_in = asked_in.expect("the compiler was asked");
    assert!(asked_in <= 4, "the compiler was asked in run {asked_in}");
    assert!(anew, "no run with the new build was timed");
    Again {
        asked_in,
        native_in: native_in.expect("a run had native code"),
        verdict,
    }
}

/// A model that compiles everything, and a script that is slower with a body
/// for every function: within a hundred runs it is back on its bytecode, and
/// twenty more stay there. Then the script changes, and then the compiler:
/// each time it starts over ([`starts_over`]).
#[test]
fn native_code_the_model_wrongly_took_is_given_up_and_stays_so() {
    let Some(cig) = cig() else {
        return;
    };
    let home = Home::new(&cig, "all", "one");
    // A run of this script is short, so its module is made after its
    // first run: each run waits for that, as it waits for the compiler.
    home.set("auto_lower", "wait");
    let script = home.script("slower.cig", &many(360, 60_000));
    let plain = home.run_with(&script, &[("CIG_NATIVE", "0"), ("CIG_WARM", "off")]);
    let want = plain.out.clone();

    let GivenUp { runs, ratio } = until_given_up(&home, &script);
    // How much slower hangs on the machine, and on how good the code is that nobody
    // should have made: 1.26 on a busy laptop.
    assert!(
        ratio > 1.1,
        "the native code took {ratio} of the bytecode's time"
    );
    let mut after = Vec::new();
    for run in 0..20 {
        let ran = home.run(&script);
        assert_eq!(ran.out, want, "run {run}");
        assert_eq!(
            ran.timing(),
            ("slower", "bytecode"),
            "run {run}: {}",
            ran.tiers
        );
        assert!(ran.is_on_bytecode(), "run {run}: {}", ran.tiers);
        after.push(ran.took);
    }
    // Nothing was tried on the way: every function had native code, and a
    // script that goes without it asks for none.
    assert_eq!(home.tries(), 0, "{:?}", home.asked());
    eprintln!(
        "learns: --model all: back on its bytecode after {runs} runs; its native code took {ratio:.2} of the bytecode's time; processor time {:.0} ms on its bytecode, {:.0} ms a run after (median of 20)",
        plain.took.as_secs_f64() * 1e3,
        median(&after).as_secs_f64() * 1e3
    );

    // A changed script starts over: it is compiled again and timed from the
    // start. And so does the same script under another compiler, whose
    // first run still goes by the verdict on the old compiler's code, on
    // its bytecode: the new one is asked at that run's end all the same,
    // and the next run has its build.
    let changed = home.script("slower.cig", &many(360, 60_001));
    let again = starts_over(&home, &changed);
    eprintln!("learns: --model all: a changed script {again}");
    home.compiler("all", "two");
    let again = starts_over(&home, &changed);
    eprintln!("learns: --model all: under another compiler it {again}");
    assert_eq!(home.tries(), 0, "{:?}", home.asked());
}

/// A loop that raises in every other turn, and catches it: machine code hands each error to the
/// runtime and is entered again behind it. It takes 1.6 times as long as the bytecode.
const RAISES: &str = r#"pull odd(x) {
  if x % 2 == 0 { cough "even" }
  snuff x
}
pull work(n) {
  roll s = 0
  for i in 0..n {
    try { s += odd(i) } ashtray e { s += 1 }
  }
  snuff s
}
exhale work(1000000)
"#;

/// A script whose first run goes on long enough to take the native code itself has no run on
/// its bytecode that the next ones could be held to. They are held to parts of themselves
/// without that code (cig-script's decision 0012, section 1), and find out within a hundred
/// runs that it is slower.
#[test]
fn slow_native_code_that_the_first_run_took_itself_is_given_up_too() {
    let Some(cig) = cig() else {
        return;
    };
    let home = Home::new(&cig, "all", "one");
    let script = home.script("raises.cig", RAISES);
    let first = home.run(&script);
    let native = &first.tiers["native"];
    assert_eq!(native["why"], "came", "{native}");
    // The first check is held to how the run before it began, and those behind it to parts of
    // themselves. A run that meets something new asks for another build, and then the checks
    // begin again.
    let mut seen = Vec::new();
    for run in 0..12 {
        let ran = home.run(&script);
        let timing = &ran.tiers["timing"];
        assert_ne!(timing["state"], "faster", "run {run}: {timing}");
        seen.push(timing["held_to"].as_str().unwrap_or("nothing").to_string());
        if timing["held_to"] == "parts" {
            break;
        }
    }
    let held_to = seen.last().map(String::as_str);
    assert_eq!(held_to, Some("parts"), "{seen:?}, asked {:?}", home.asked());
    let GivenUp { runs, ratio } = until_given_up(&home, &script);
    assert!(ratio > 1.1, "{ratio} of the bytecode's time");
    for run in 0..5 {
        let ran = home.run(&script);
        assert_eq!(ran.out, first.out, "run {run}");
        let timing = &ran.tiers["timing"];
        assert_eq!(ran.timing(), ("slower", "bytecode"), "run {run}: {timing}");
        assert!(ran.is_on_bytecode(), "run {run}: {}", ran.tiers);
    }
    eprintln!(
        "learns: --model all: held to parts of its runs, back on its bytecode after {} runs; its native code took {ratio:.2} of the bytecode's time (checks held to {}, {} questions)",
        runs + seen.len() + 1,
        seen.join(", "),
        home.asked().len()
    );
}

/// The work of this one is its sort key, 200,000 calls of a function that counts no step.
const SORTS: &str = "stick people = []\nfor i in 0..2000 {\n  people.push({name: \"p${i * 7919 % 1000}\", city: \"c${i % 8}\", age: i * 31 % 90})\n}\nroll n = 0\nfor again in 0..100 {\n  stick ordered = people.sort_by(pack(p) => [p.city, -p.age, p.name])\n  n += ordered[again].age\n}\nexhale n\n";

/// The loop at the top of this one counts three steps a turn, and `work` four hundred in each
/// call. So the loop has a sample or two.
const CALLS: &str = "pull work(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += xs[i % 3]\n  }\n  snuff t\n}\nstick xs = [1, 2, 3]\nroll s = 0\nfor i in 0..10000 {\n  s = (s + work(xs, 200)) % 1000003\n}\nexhale s\n";

/// The same with numbers alone: `work` has a typed entry, and the bytecode calls that.
const TYPED: &str = "pull work(n) {\n  roll t = 0\n  for i in 0..100 {\n    t += i\n  }\n  snuff t + n\n}\nroll s = 0\nfor i in 0..10000 {\n  s = work(s) % 1000\n}\nexhale s\n";

/// Hot code of which the count of steps says nothing is machine code all the same, within four
/// runs (cig-script's decision 0004, section 2): the sort key of [`SORTS`], and the top level of
/// [`CALLS`] and of [`TYPED`]. No function has a sample on the bytecode then.
#[test]
fn a_sort_key_and_a_loop_that_only_calls_become_machine_code() {
    let Some(cig) = cig() else {
        return;
    };
    for (text, func) in [(SORTS, 1), (CALLS, 0), (TYPED, 0)] {
        let home = Home::new(&cig, "", "the rule");
        let script = home.script("counted.cig", text);
        let want = home.run_with(&script, &[("CIG_WARM", "off")]).out;
        // A body that was entered "ran" if it counted a step.
        let is_native = |ran: &Ran| {
            let all = ran.tiers["functions"].as_array().into_iter().flatten();
            let mut its = all.filter(|f| f["index"] == func);
            its.any(|f| f["body"] == "ran" || f["body"] == "loaded") && ran.on_bytecode() == 0
        };
        let native = (1..=4).find_map(|_| {
            let ran = home.run(&script);
            assert_eq!(ran.out, want);
            is_native(&ran).then_some(())
        });
        assert!(native.is_some(), "{text}\n{}", home.kept(&script));
    }
}
