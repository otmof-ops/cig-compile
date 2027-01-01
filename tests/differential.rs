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
//! `DIFF_FILTER=<text>` runs only the cases whose name holds it, and
//! `DIFF_WITHOUT=<text>` leaves those out: another job has them. A run that
//! compares nothing fails, whatever left it nothing to compare.
//! `DIFF_HALF=even` and `DIFF_HALF=odd` each run every second case of those
//! that are left, and together all of them.
//! Without `CIGSCRIPT_SRC` the suite says so and passes: CI always sets it.
//! `DIFF_AS=cigar` builds each script as a mild `.cigar` file (the same text,
//! named `.cigar`, cigar-script#7) and holds the program to the same
//! `cig run` of the `.cig`: every CigScript script compiles as mild unchanged.
//! `DIFF_BODIES=<build>[,<build>]` builds each script's stage c program
//! again as each of the compiler's test builds (`CIGCOMPILE_BODIES`:
//! `every`, a body for every function, entered at every resume point;
//! `every-frame`, the same with every register kept in the frame;
//! `every-checked`, that with each type the compiler proved held to the
//! register's real value; `loops`, what the plain one has, for an audit;
//! `held-late` and `held-early`, `every` with whoever is lent something
//! holding it as late as it may, and as early, for a heap that fences
//! what is freed; `none`, entries alone) and holds each to the
//! same `cig run`, modes and step budgets alike. A build makes bodies
//! only where they pay; these make them everywhere, so every inline
//! form and every way into a body runs on every script.
//! `DIFF_AUDIT=1` audits the test builds that hold registers, `every`,
//! `loops` and those of `DIFF_PROFILE`: a body does not write a held register to
//! the frame where its place has the value already, and an audited body
//! compares the two there, so that one it was wrong about stops the run
//! (`Defect`) whether or not anything would have read it. What a user
//! gets, the plain stage c program and the warmed way, is never audited.
//! `DIFF_PROFILE=<build>[,<build>]` builds each script's stage c program
//! from a profile (cig-compile's decision 0010): `cig-cherry` is handed
//! the script's module with a profile after it and makes a body for
//! every function, with an operand guess wherever the profile's record
//! of a site gives one. `seen` is the profile the script's own runs
//! recorded: `cig __feedback --profile`, once for every run and mode of
//! the case, with the case's files and arguments, the records joined.
//! Its guesses are of what the runs then meet. `lies` is that profile
//! with every operand site changed to tags it never saw: its guesses
//! fail whenever they run, and the interpreter runs the instruction.
//! `each` is that profile made to lie about one register a body holds on
//! a guess, one build for each of a sample of them (at most three a
//! script: all of up to three, and of more the first, the middle one
//! and the last): the body leaves on that one guess while it holds the
//! rest. The summary says how many held guesses the scripts had and how
//! many got a build.
//! `plan` is those same lies, one held guess at a time, built with the
//! bodies the plan itself makes (`cig-cherry bodies --rule loops`). A
//! body made for every function is entered whatever its guesses do, so
//! it can never show the runtime giving one up; the plan's bodies are
//! under the give-up rule, and a held guess that fails at every turn
//! closes its resume point there, after which the bytecode runs the
//! loop. A build in which the plan gives no function a body is not
//! made. Two things are counted: what the build shows, the scripts with
//! a build whose body holds the lied-about register as the lie says and
//! runs a site that reads it as machine code (`planned`, with a floor);
//! and what its runs say, the scripts with a build that closed a resume
//! point in a run (`closing`, with a floor). A compiled program that
//! loaded native code says how many points it closed in the line it
//! appends to the file `CIG_INTERNAL_NATIVE_STATS` names (`closed=`),
//! and the suite names that file for these builds' runs alone.
//! `marks` is the recorded profile with what runs on native code that
//! lost would have left in it (decision 0010, section 5): every third
//! resume point closed, and a `left` at every guess's pc. Three builds
//! a script: with a body for every function, with the plan's bodies,
//! and with a body for every function where the profile also says two
//! builds of each lost. A region the marks give the interpreter has no
//! machine code and no way in, so these builds have other bodies and
//! resume points than the build from no profile, and are held to the
//! reference's answers alone. The summary says how many marks were
//! made, how many builds, and in how many scripts a mark changed the
//! code; one script of the suite's own at the least.
//! `some` is the build `cig-cherry --auto` makes where part of a script
//! does not pay: the plan's own build from the recorded profile, typed
//! entries and bodies, with a seeded half of what the rule of volume
//! would weigh left out. A recorded profile holds no volume, so the
//! rule's answers are given and not weighed, through a way into the
//! generator that only this suite reaches
//! (`cig_codegen::script_section_leaving`); what compiled code calls
//! stays with its caller and a function whose entry went is planned
//! again, as under the rule. The seed is the script's name's
//! ([`profiled::seed_of`]) and the choice is drawn again in each round
//! of the generator's judging ([`profiled::left_out`]), so a run
//! repeats; the log says the seed and what went, in a line that starts
//! `left out`. A build that left something out must not be the plan's,
//! and one that left nothing out must be it byte for byte. A build with
//! everything left out is the stage b program again and is not made;
//! the scripts with a build that left something out and kept something
//! have a floor (`some`).
//! `part` is the recorded profile without a third of its sites, as if no
//! run had come to those instructions ([`profiled::of_a_part`]). There a
//! build goes by what the text says, or by nothing, and everywhere else by
//! what the runs met. The two meet in every script.
//! Each is one more program held to the same `cig run`, modes and step
//! budgets alike. The module is the one `__feedback` recorded, the
//! module `cig run` keeps (lowered under the name `""`), and
//! `cig-cherry` itself holds the profile to it: a profile of any other
//! module is refused there, and the row fails. A script counts as
//! `guessed`, or as `lied to`, when its profile changed the code
//! `cig-cherry` made of it, and as `held` when a lie about one of its
//! held guesses did and the generator held the register as the lie
//! said; the suite's own scripts are held to three
//! floors in tests/differential.toml, so that a build from a profile
//! that compiled no guess cannot pass for one that did.
//! `DIFF_BACKENDS=<name>[,<name>]` names what makes the machine code
//! (`cig_codegen::BACK_ENDS`; unset, `cranelift`). Every stage c program of
//! a row is built once with each: the plain one, those of `DIFF_BODIES` and
//! those of `DIFF_PROFILE`; and the warmed way is run once with each. So a
//! program of each back end is held to the interpreter in every mode and at
//! every step budget. **And the back ends are held to one another:** a
//! program loads native code and says at its end what it did with it
//! (`CIG_INTERNAL_NATIVE_STATS`: its bodies, the functions entered, the
//! steps counted in machine code, what was refused, the points closed). The
//! plan is one for all of them, so the same run of the same build says the
//! same whichever made it. What a back end left to the interpreter shows
//! there, where the output is right. A name can be given twice (`own,own`):
//! the two programs are then the same bytes too.
//! `DIFF_JOBS=<n>` compares `n` cases at once: unset, as many as the
//! machine has cores; `1`, one after another. The log, the counts and
//! the exit status are the same for every `n` ([`log`]).
//! `DIFF_MINUTES=<n>` is for a night's random programs: each kind has its
//! turn, and after `n` minutes no new one is begun ([`in_turns`]).
//! `DIFF_WARMED` is one more way to run each script, beside the programs:
//! warmed. `cig cherry warm` keeps the script's typed entries (functions
//! compiled whole for a row of argument types) and its planned loops as
//! native code in the tin of a home laid out for it (it starts this
//! build's `cig-cherry`, whose folder is first on its `PATH`). Every run
//! of the case is then `cig run` on its default engine in that home, put
//! back as `warm` left it before each run, and held to the same `cig run`
//! on the tree-walker as a stage c program is: modes, files, journals and
//! step budgets alike. A warmed run that loaded nothing runs its bytecode
//! and says what the tree-walker says too, so each run names a file in
//! `CIG_INTERNAL_NATIVE_STATS`, where a run that found native code says
//! what it did with it ([`NativeLine`]). Every run of a script `warm`
//! warmed must have left one line there with nothing refused in it, and
//! with its loops' code loaded where the script has any; a run that made
//! no call a typed entry could take, of a script that has typed entries
//! and no planned loop, has rightly loaded nothing. No run of a script
//! with nothing to warm may have found any native code. No `warm` may
//! have kept a script's loops alone, its typed entries left out
//! (`no_warmed_script_fell_back_to_its_loops_alone`). And the scripts
//! whose first run loaded native code, those whose first run counted
//! steps in a loop's code, and those with a run in which a call ran a
//! typed entry are held to three floors in tests/differential.toml.
//! Unset or `1`, the way runs where native code loads (Linux and macOS
//! on x86-64 and aarch64, Windows on x86-64: wherever a stage c program's
//! does; unset under `DIFF_AS`, it is left out: it runs the `.cig`, as a
//! run without `DIFF_AS` does). `0` leaves it out. `only`
//! runs it alone: the programs are built and none is run. `off-native`
//! gives the warmed runs `CIG_NATIVE=0`: every row still passes and all
//! three floors must fail, which is how the floors are seen to fail.
//!
//! **Left to warm itself** (otmof-ops/cig-script#339, phase 3). Wherever
//! the warmed way runs and cig starts a compiler by itself, each program
//! of the checkout's `bench/compute` is also run with nothing asked of it.
//! Whether cig does is its own to say, and the suite asks it: on Linux
//! every cig the suite has known does, and one that does not fails the
//! suite's own check; on macOS and Windows a script of the suite's own is
//! left alone for five runs first, and where none of them started a
//! compiler these rows are left out, with a line that says so
//! ([`warms_itself_here`]). So the rows come there with the cig that
//! brings them, and no date is written here. Each such program
//! (a script beside its `.expect`) is run as a user runs it who
//! types `cig run` and nothing else: five runs, one after another, in one
//! home that starts empty, each told to wait for what it leaves behind
//! (`CIG_AUTO_LOWER=wait`, `CIG_WARM=wait`). A script of up to 4 KiB is
//! the VM's from its first run, which keeps the module and is sampled. One
//! that goes on for long asks this build's `cig-cherry` in that run what pays
//! (`--auto`), and is in the answer before it ends; for a shorter one the
//! second run asks, where a function was sampled four times or more. The
//! others run on what was kept. A longer script has two runs on the
//! tree-walker before that, unless its first goes on and starts over on the
//! VM. Every program of the bench set is short: the suite's own check, before
//! it compares anything, runs scripts of both lengths that take each of these
//! ways ([`knows_a_script_that_warms_itself`]). Each of the five is one
//! row, held to one run on the tree-walker as a warmed run is: what it
//! printed and exited with, the files it left, its record and journal,
//! and the engine its record names (the one the script's length gives the
//! run, where the tin kept a module). Those programs are in the suite
//! for this alone: a program is not built of them. They are the scripts
//! of the two repositories long enough to be compiled unasked.
//! A sixth row holds what the runs said of native code
//! (`CIG_INTERNAL_NATIVE_STATS`, and the two lines the process a run
//! started writes where `CIG_INTERNAL_WARM_LOG` names a file): no run
//! found any before a compiler was asked; where an entry was kept, the
//! fifth run found it with nothing refused; where none was, no run found
//! one; and no compiler that was asked failed. Where the five have not
//! decided whether that code or the bytecode is faster (cig times each run,
//! cig-script's decision 0012), the script runs on until they have, or
//! twelve times more: each run then draws the way it goes, and one row
//! holds every one of them to the tree-walker. The scripts that warmed
//! themselves, those whose fifth run counted steps in native code or ran
//! a typed entry, and those that went on and ran both ways have three
//! floors in tests/differential.toml (`[self_warmed]`). `DIFF_WARMED=self` runs these rows alone, and
//! `off-native` gives their runs `CIG_NATIVE=0` too: no run asks, and
//! all three floors must fail.
//! `DIFF_ALONE=<seed>:<count>` leaves so many generated programs of each kind
//! alone as well, their calls repeated until a run is worth compiling
//! ([`alone`]); a third of them at the least have to run native code in the end.
//!
//! **Native code that comes while a script runs** (`DIFF_LATE`;
//! otmof-ops/cig-script#256): wherever the warmed way runs, each script is
//! also run with a body for every function coming in the middle of it, at one
//! step after another ([`late`]). `0` leaves these runs out, `all` has it come
//! at each of the first 300 steps.

#[path = "differential/alive.rs"]
mod alive;
#[path = "differential/alone.rs"]
mod alone;
#[path = "differential/builtins.rs"]
mod builtins;
#[path = "differential/called.rs"]
mod called;
#[path = "differential/fenced.rs"]
mod fenced;
#[path = "differential/fields.rs"]
mod fields;
#[path = "differential/gaining.rs"]
mod gaining;
#[path = "differential/gen.rs"]
mod gen;
#[path = "differential/grids.rs"]
mod grids;
#[path = "differential/held.rs"]
mod held;
#[path = "differential/keyed.rs"]
mod keyed;
#[path = "differential/large.rs"]
mod large;
#[path = "differential/late.rs"]
mod late;
#[path = "differential/lenders.rs"]
mod lenders;
#[path = "differential/log.rs"]
mod log;
#[path = "differential/looped.rs"]
mod looped;
#[path = "differential/mixed.rs"]
mod mixed;
#[path = "differential/moved.rs"]
mod moved;
#[path = "differential/nested.rs"]
mod nested;
#[path = "differential/objects.rs"]
mod objects;
#[path = "differential/outlives.rs"]
mod outlives;
#[path = "differential/placed.rs"]
mod placed;
#[path = "differential/profiled.rs"]
mod profiled;
#[path = "differential/real_world.rs"]
mod real_world;
#[path = "differential/rings.rs"]
mod rings;
#[path = "differential/shared.rs"]
mod shared;
#[path = "differential/sought.rs"]
mod sought;
#[path = "differential/through.rs"]
mod through;
#[path = "differential/told.rs"]
mod told;
#[path = "differential/trees.rs"]
mod trees;
#[path = "differential/turning.rs"]
mod turning;
#[path = "differential/typed.rs"]
mod typed;
#[path = "differential/walkers.rs"]
mod walkers;
#[path = "differential/wrapped.rs"]
mod wrapped;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Manifest {
    case: Vec<Case>,
    warmed: Floors,
    self_warmed: SelfFloors,
    late: LateFloors,
    profiled: ProfiledFloors,
}

/// The floors of the runs native code came to (`DIFF_LATE`): the fewest of the
/// suite's own scripts that may have one that went on in it, the fewest that may
/// have one that gave a function up, and the fewest with one whose machine code was
/// all off for a while.
#[derive(Deserialize, Clone, Copy)]
struct LateFloors {
    entered: usize,
    twice: usize,
    gave_up: usize,
    were_off: usize,
}

/// The floors of the scripts left to warm themselves: the fewest of the
/// checkout's `bench/compute` programs that may have had themselves
/// compiled by one of their first four runs, the fewest whose fifth run
/// may say it counted steps in native code or ran a typed entry, and the
/// fewest that may go on to be timed with that code and without it.
#[derive(Deserialize, Clone, Copy)]
struct SelfFloors {
    warmed: usize,
    ran: usize,
    both: usize,
}

/// The floors of the builds from a profile (`DIFF_PROFILE`): the fewest
/// of the suite's own scripts whose recorded profile may change the code
/// `cig-cherry` makes of them, the fewest whose lying profile may, the
/// fewest that may have a build from a lie about one held guess, the
/// fewest with such a build the plan made that runs a site of the lie as
/// machine code, and the fewest with one that closed a resume point in a
/// run.
#[derive(Deserialize, Clone, Copy)]
struct ProfiledFloors {
    guessed: usize,
    lied: usize,
    held: usize,
    planned: usize,
    closing: usize,
    /// The fewest with a build in which part of what the plan compiles
    /// was left out and part was kept (`DIFF_PROFILE=some`).
    some: usize,
    /// The fewest with a call written in place, in a build with a body for
    /// every function and in the plan's own (`DIFF_PROFILE=seen`).
    in_place: usize,
    in_place_by_plan: usize,
}

/// The warmed way's floors (`DIFF_WARMED`): the fewest of the suite's own
/// scripts whose first warmed run may say it loaded native code, the
/// fewest whose first warmed run may say it counted steps in a loop's
/// code, and the fewest that may have a warmed run in which a call ran a
/// typed entry.
#[derive(Deserialize, Clone, Copy)]
struct Floors {
    loaded: usize,
    ran: usize,
    typed: usize,
}

fn manifest() -> Manifest {
    toml::from_str(include_str!("differential.toml")).expect("tests/differential.toml")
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
    /// This build's `cig-cherry`: the compiler `cig cherry warm` starts.
    cherry: PathBuf,
}

impl Tools {
    /// A `PATH` with this build's `cig-cherry` found first, as `cig cherry
    /// warm` looks for it.
    fn path_with_cherry(&self) -> OsString {
        let dir = self.cherry.parent().expect("cig-cherry is in a folder");
        let rest = std::env::var_os("PATH").unwrap_or_default();
        std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&rest)))
            .expect("a PATH with the folder of cig-cherry first")
    }
}

/// A back end the suite is told to build with (`DIFF_BACKENDS`), and its
/// place in the list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct BackEnd {
    name: &'static str,
    nth: usize,
}

impl BackEnd {
    /// What its build of `build` is called in a row. The first's keep the
    /// names they have where there is one back end.
    fn stage(&self, build: &str) -> String {
        match self.nth {
            0 => build.to_string(),
            nth => format!("{build} by {} ({})", self.name, nth + 1),
        }
    }

    /// What the names of its files end in.
    fn after(&self) -> String {
        match self.nth {
            0 => String::new(),
            nth => format!("-{}", nth + 1),
        }
    }
}

/// The back ends `DIFF_BACKENDS` names, read once: the one that is taken
/// for this machine where it names none. A name the compiler does not have
/// stops the suite, as a typo in `DIFF_BODIES` does.
fn back_ends() -> Vec<BackEnd> {
    static ASKED: std::sync::OnceLock<Vec<BackEnd>> = std::sync::OnceLock::new();
    let read = || {
        let known = cig_codegen::BACK_ENDS;
        let here = cig_native::Arch::host().unwrap_or(cig_native::Arch::X86_64);
        let taken = cig_codegen::BackEnd::auto(here).name();
        let asked = std::env::var("DIFF_BACKENDS").unwrap_or_else(|_| taken.to_string());
        let names = asked.split(',').map(str::trim).filter(|n| !n.is_empty());
        let found: Vec<BackEnd> = names
            .enumerate()
            .map(|(nth, name)| {
                let name = known.into_iter().find(|k| *k == name);
                let name = name
                    .unwrap_or_else(|| panic!("DIFF_BACKENDS is `{asked}`: {}", known.join(", ")));
                BackEnd { name, nth }
            })
            .collect();
        assert!(
            !found.is_empty(),
            "DIFF_BACKENDS is `{asked}`: it names none"
        );
        found
    };
    ASKED.get_or_init(read).clone()
}

/// One stage c program of a row: the build it is of (`c`, a build of
/// `DIFF_BODIES`, one of `DIFF_PROFILE`), and the back end that made it.
struct MadeBy {
    build: &'static str,
    back_end: BackEnd,
    at: PathBuf,
}

/// Every back end made the same builds of a case, and one that is named
/// twice made the same program twice.
fn the_back_ends_made_the_same_builds(tally: &mut Tally, case: &Case, made: &[MadeBy]) {
    for back_end in back_ends().into_iter().skip(1) {
        let of = |nth: usize| -> Vec<(&str, &Path)> {
            let its = made.iter().filter(|m| m.back_end.nth == nth);
            its.map(|m| (m.build, m.at.as_path())).collect()
        };
        let first = back_ends()[0];
        let (one, other) = (of(0), of(back_end.nth));
        let mut before = back_ends().into_iter().take(back_end.nth);
        let twin = before.find(|one| one.name == back_end.name);
        let builds =
            |of: &[(&str, &Path)]| of.iter().map(|(b, _)| b.to_string()).collect::<Vec<_>>();
        let mut why = String::new();
        if builds(&one) != builds(&other) {
            why = format!("{:?} and {:?}", builds(&one), builds(&other));
        } else if let Some(twin) = twin {
            let apart = of(twin.nth)
                .into_iter()
                .zip(&other)
                .find(|((_, a), (_, b))| std::fs::read(a).ok() != std::fs::read(b).ok());
            if let Some(((build, _), _)) = apart {
                why = format!(
                    "`{build}` is not the same bytes, made twice by {}",
                    twin.name
                );
            }
        }
        report(
            tally,
            &format!(
                "{} {}: the builds of {}",
                case.script,
                back_end.stage("stage c"),
                first.name
            ),
            why.is_empty(),
            || why.clone(),
        );
    }
}

/// A run of one build says the same of its native code whichever back end
/// made it: `said` is what each program's runs left in the file
/// `CIG_INTERNAL_NATIVE_STATS` names.
fn the_back_ends_ran_the_same(
    tally: &mut Tally,
    run: &str,
    made: &[MadeBy],
    said: &BTreeMap<PathBuf, Vec<String>>,
) {
    for later in made.iter().filter(|m| m.back_end.nth > 0) {
        let first = |m: &&MadeBy| m.back_end.nth == 0 && m.build == later.build;
        let Some(first) = made.iter().find(first) else {
            continue;
        };
        let (one, other) = (said.get(&first.at), said.get(&later.at));
        report(
            tally,
            &format!(
                "{run} stage {}: as much native code",
                later.back_end.stage(later.build)
            ),
            one == other,
            || {
                format!(
                    "{}: {one:?}\n{}: {other:?}",
                    first.back_end.name, later.back_end.name
                )
            },
        );
    }
}

/// The warmed way's scripts (`DIFF_WARMED`), each counted once.
#[derive(Default, Clone, Copy)]
struct Cherry {
    /// The scripts `cig cherry warm` said it warmed.
    warmed: usize,
    /// Of those, the ones whose first run said it loaded native code.
    loaded: usize,
    /// And the ones whose first run said it counted steps in native code.
    ran: usize,
    /// And the ones with a run that said a call ran a typed entry.
    typed: usize,
}

impl Cherry {
    fn add(&mut self, later: Cherry) {
        self.warmed += later.warmed;
        self.loaded += later.loaded;
        self.ran += later.ran;
        self.typed += later.typed;
    }
}

/// The scripts left to warm themselves, each counted once.
#[derive(Default, Clone, Copy)]
struct SelfWarmed {
    /// The scripts run so, and the runs of them that were held to the
    /// tree-walker: [`SELF_RUNS`] a script.
    scripts: usize,
    compared: usize,
    /// The scripts one of whose runs started a compiler.
    asked: usize,
    /// Of those, the ones an entry was kept for.
    warmed: usize,
    /// The scripts whose fifth run counted steps in native code or ran a
    /// typed entry.
    ran: usize,
    /// The scripts whose runs had not decided between that code and their
    /// bytecode, and ran on ([`TRIAL_RUNS`]).
    tried: usize,
    /// Of those, the ones that then ran both ways.
    both: usize,
    /// The scripts cig does not lower in their first run
    /// ([`LOWERED_AT_ONCE`]).
    long: usize,
}

impl SelfWarmed {
    fn add(&mut self, later: SelfWarmed) {
        self.scripts += later.scripts;
        self.compared += later.compared;
        self.asked += later.asked;
        self.warmed += later.warmed;
        self.ran += later.ran;
        self.tried += later.tried;
        self.both += later.both;
        self.long += later.long;
    }
}

/// The scripts built from a profile (`DIFF_PROFILE`), each counted once.
#[derive(Default, Clone, Copy)]
struct Profiled {
    /// The scripts whose runs recorded a profile.
    recorded: usize,
    /// The calls written in place in the bodies made from those, with one for
    /// every function and with those the plan gives, and the scripts that
    /// have one.
    in_place: usize,
    in_place_by_plan: usize,
    with_calls: usize,
    with_calls_by_plan: usize,
    /// Of those, the ones whose recorded profile changed the code
    /// `cig-cherry` made: it compiled a guess.
    guessed: usize,
    /// And the ones whose lying profile did.
    lied: usize,
    /// The ones with a build from a lie about one held guess whose code
    /// is not the recorded profile's, and in which the generator holds
    /// that register as the lie says (`profiled::holds_the_lie`).
    held: usize,
    /// The held guesses those scripts' bodies have from their recorded
    /// profiles, and the builds made of a lie about one of them (a
    /// sample: `profiled::sample`).
    guesses: usize,
    turns: usize,
    /// The builds made under the plan's own rule of a lie about one
    /// held guess (`DIFF_PROFILE=plan`), and the scripts with one in
    /// which the body holds the lied-about register as the lie says
    /// and a site that reads it is machine code
    /// (`profiled::runs_a_site_native`), its code not that of the
    /// plan's build from the recorded profile: a body under the
    /// runtime's give-up rule with a guess that is compared, and
    /// fails, wherever that code runs.
    plan_builds: usize,
    planned: usize,
    /// The builds of `plan_builds` with a run that closed a resume
    /// point (its stats line says `closed=` above 0), and the scripts
    /// with one: a guess that kept failing outran its body's own work
    /// there, and the bytecode took the point back.
    closed_builds: usize,
    closing: usize,
    /// The marks put into the recorded profiles (`DIFF_PROFILE=marks`,
    /// `profiled::marking`), the builds made from the marked profiles,
    /// and the scripts whose build with a body for every function is
    /// not the recorded profile's: a mark took a guess, a held
    /// register or a region from it.
    marks: usize,
    marked_builds: usize,
    marked: usize,
    /// The scripts whose build with some functions left out
    /// (`DIFF_PROFILE=some`) left out something the plan compiles, the
    /// ones of those in which something was kept too, and the programs
    /// made: a build with everything left out is the stage b program
    /// again, and is not made.
    some_left: usize,
    some_mixed: usize,
    some_builds: usize,
    /// The scripts whose build from a profile without a third of its sites
    /// (`DIFF_PROFILE=part`) is not the recorded profile's.
    of_a_part: usize,
}

impl Profiled {
    fn add(&mut self, later: Profiled) {
        self.some_left += later.some_left;
        self.some_mixed += later.some_mixed;
        self.some_builds += later.some_builds;
        self.of_a_part += later.of_a_part;
        self.marks += later.marks;
        self.marked_builds += later.marked_builds;
        self.marked += later.marked;
        self.recorded += later.recorded;
        self.in_place += later.in_place;
        self.in_place_by_plan += later.in_place_by_plan;
        self.with_calls += later.with_calls;
        self.with_calls_by_plan += later.with_calls_by_plan;
        self.guessed += later.guessed;
        self.lied += later.lied;
        self.held += later.held;
        self.guesses += later.guesses;
        self.turns += later.turns;
        self.plan_builds += later.plan_builds;
        self.planned += later.planned;
        self.closed_builds += later.closed_builds;
        self.closing += later.closing;
    }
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
    /// programs) that were built at stage c, those of them whose build
    /// held native code, and those of these with a run that said it
    /// loaded it.
    typed: usize,
    typed_native: usize,
    typed_loaded: usize,
    /// The warmed way's scripts: all of them, and the suite's own (every
    /// case but the generated programs), which the three floors are held to
    /// because every leg of CI that has floors runs exactly those.
    cherry: Cherry,
    cherry_own: Cherry,
    /// The scripts left to warm themselves: `bench/compute`, and the programs
    /// nobody wrote ([`alone`]).
    left_alone: SelfWarmed,
    left_alone_made: SelfWarmed,
    /// The scripts native code came to while they ran: all of them, and the
    /// suite's own, which the floor is held to.
    late: late::Late,
    late_own: late::Late,
    /// The scripts built from a profile: all of them, and the suite's own,
    /// which the two floors are held to.
    profiled: Profiled,
    profiled_own: Profiled,
    /// Cases that were not compared, because the compiler could not write
    /// a program into the suite's own folder (see [`unwritten`]).
    unwritten: Vec<String>,
    /// The places of the random programs that [`minutes_to_begin_in`] left no time for.
    not_begun: Vec<usize>,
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
            typed_loaded,
            cherry,
            cherry_own,
            left_alone,
            left_alone_made,
            late,
            late_own,
            profiled,
            profiled_own,
            unwritten,
            not_begun,
            lines: _,
        } = later;
        self.late.add(late);
        self.late_own.add(late_own);
        self.left_alone.add(left_alone);
        self.left_alone_made.add(left_alone_made);
        self.cherry.add(cherry);
        self.cherry_own.add(cherry_own);
        self.profiled.add(profiled);
        self.profiled_own.add(profiled_own);
        self.passed += passed;
        self.skipped.extend(skipped);
        self.failed.extend(failed);
        self.native += native;
        self.typed += typed;
        self.typed_native += typed_native;
        self.typed_loaded += typed_loaded;
        self.unwritten.extend(unwritten);
        self.not_begun.extend(not_begun);
    }
}

fn main() -> ExitCode {
    match late::as_the_compiler() {
        Some(code) => code,
        None => {
            suite();
            ExitCode::SUCCESS
        }
    }
}

fn suite() {
    // A function that the generator refuses is made the older way, and only slower. Here it's an
    // error, in this process and in the builds that it starts (`CIGCOMPILE_REFUSED`).
    cig_codegen::refusals_are_errors();
    let Some(src) = std::env::var_os("CIGSCRIPT_SRC").map(PathBuf::from) else {
        println!("differential: CIGSCRIPT_SRC is not set; skipped (set it to a CigScript checkout of the version cigcompile pins)");
        return;
    };
    let tools = Tools {
        cig: PathBuf::from(env!("CARGO_BIN_EXE_cig-runtime")),
        cc: PathBuf::from(env!("CARGO_BIN_EXE_cigcompile")),
        cherry: PathBuf::from(env!("CARGO_BIN_EXE_cig-cherry")),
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
    knows_what_warm_says();
    profiled::knows_a_profile_that_lies();
    profiled::knows_a_profile_that_lies_about_one_held_guess();
    let from_profiles = profiled_sides();
    if from_profiles.contains(&profiled::Side::SomeLeft) {
        knows_a_build_that_leaves_some_out(&tools);
    }
    let warmed = warmed_way();
    late::knows_where_it_comes();
    let late = late::asked().is_some();
    knows_a_run_left_to_warm_itself_that_differs();
    alive::knows_a_value_that_goes_too_late();
    alive::knows_a_look_at_each_function(&tools.cig);
    alone::knows_a_call_that_is_made_again();
    // Whether scripts are left to warm themselves: where the warmed way
    // runs and this cig starts a compiler by itself on this system.
    let alone = warmed != WarmedWay::Out && warms_itself_here(&tools);
    if warmed != WarmedWay::Out {
        knows_a_warmed_run(&tools);
        if alone {
            knows_a_script_that_warms_itself(&tools, warmed);
        } else {
            assert!(
                warmed != WarmedWay::SelfOnly,
                "DIFF_WARMED is `self`, and this cig starts no compiler by itself on this system: no script would warm itself"
            );
            println!(
                "differential: this cig starts no compiler by itself on this system (five runs of the suite's own hot script started none): the scripts left to warm themselves are left out"
            );
        }
    }
    let filter = std::env::var("DIFF_FILTER").unwrap_or_default();
    let without = std::env::var("DIFF_WITHOUT").unwrap_or_default();
    let is_asked_for =
        |name: &str| name.contains(&filter) && (without.is_empty() || !name.contains(&without));
    // Every job, in the order the log shows them: a job's number in this
    // list is its place in the log, however many are compared at once.
    let mut jobs: Vec<Job> = all_cases(&src)
        .into_iter()
        .filter(|c| is_asked_for(&c.script))
        .map(Job::Case)
        .collect();
    if "explain pages".contains(filter.as_str()) {
        jobs.push(Job::ExplainPages);
    }
    // The edges a seed rarely reaches (#39), by hand: float bits, i64's
    // edges and their overflows, text past ASCII.
    for (name, text) in gen::edges() {
        let case = edge_case(name, &text);
        if is_asked_for(&case.script) {
            jobs.push(Job::Case(case));
        }
    }
    // A real-world corpus (#39): the cig-orchestrator scripts, run against
    // their side-effect-free entry points. The compile holds the whole
    // 13,000-line program to parity; `cig run` vs the program holds the
    // live entry points (--version, help, toolchains --markdown).
    for case in real_world::cases() {
        if is_asked_for(&case.script) {
            jobs.push(Job::Case(case));
        }
    }
    // The typed corpus: small programs whose arithmetic lives
    // inside functions that take and return only ints, floats, bools
    // and null. Each program rides every stage the suite already runs.
    // Stage `c` is one more value in `programs` later; the comparison
    // loop already reads each `(stage, path)` row it finds.
    for case in typed::cases() {
        if is_asked_for(&case.script) {
            jobs.push(Job::Case(case));
        }
    }
    let own = [real_world::cases(), typed::cases(), called::cases()];
    let own = own.iter().flatten().map(|case| case.script.clone());
    called::no_script_is_left_out(&own.collect());
    // Small functions called from loops, an edge a script ([`called`]).
    for case in called::cases() {
        if is_asked_for(&case.script) {
            jobs.push(Job::Case(case));
        }
    }
    // The typed generator's hand-written edges: NaN as a
    // condition, the exact int-vs-float boundary at 2^53, `-0.0`
    // versus `0.0`. Both sides run each one.
    for (name, text) in gen::typed_edges() {
        let case = edge_case(&format!("typed-{name}"), &text);
        if is_asked_for(&case.script) {
            jobs.push(Job::Case(case));
        }
    }
    // Random programs over lists and records that lie in one another
    // ([`nested`]): DIFF_NESTED_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_NESTED_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::NestedRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs whose loops call small functions ([`called`]):
    // DIFF_CALLED_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_CALLED_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::CalledRandom(seed.wrapping_add(k)));
        }
    }
    // And whose loops call small functions on lists, maps and texts
    // ([`placed`]): DIFF_PLACED_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_PLACED_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::PlacedRandom(seed.wrapping_add(k)));
        }
    }
    // And whose loops call functions through values ([`through`]):
    // DIFF_THROUGH_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_THROUGH_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::ThroughRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs whose lists, maps and variables go by several names
    // ([`shared`]): DIFF_SHARED_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_SHARED_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::SharedRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs whose objects are functions over what they share
    // ([`objects`]): DIFF_OBJECTS_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_OBJECTS_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::ObjectsRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs that ask maps for names they may not have ([`fields`]):
    // DIFF_FIELDS_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_FIELDS_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::FieldsRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs that look into maps by texts ([`keyed`]):
    // DIFF_KEYED_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_KEYED_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::KeyedRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs that look for something in texts ([`sought`]):
    // DIFF_SOUGHT_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_SOUGHT_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::SoughtRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs that call builtins as values ([`builtins`]):
    // DIFF_BUILTINS_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_BUILTINS_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::BuiltinsRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs in which the last holder of something goes ([`held`]):
    // DIFF_HELD_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_HELD_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::HeldRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs whose variables get large lists from calls ([`large`]):
    // DIFF_LARGE_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_LARGE_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::LargeRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs about who holds a value for whom ([`lenders`]):
    // DIFF_LENDERS_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_LENDERS_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::LendersRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs in which values change places ([`moved`]):
    // DIFF_MOVED_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_MOVED_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::MovedRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs that ask one thing after the other ([`told`]):
    // DIFF_TOLD_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_TOLD_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::ToldRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs over tables of numbers ([`grids`]):
    // DIFF_GRIDS_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_GRIDS_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::GridsRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs of functions that call themselves ([`trees`]):
    // DIFF_TREES_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_TREES_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::TreesRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs of functions with a loop ([`turning`]):
    // DIFF_TURNING_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_TURNING_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::TurningRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs whose values are of any kind ([`mixed`]):
    // DIFF_MIXED_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_MIXED_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::MixedRandom(seed.wrapping_add(k)));
        }
    }
    // The other modes' programs with parts of them in a `try`, and with variables
    // that a function inside shares ([`wrapped`]): DIFF_WRAPPED_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_WRAPPED_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::WrappedRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs where a value outlives the place it came from ([`outlives`]):
    // DIFF_OUTLIVES_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_OUTLIVES_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::OutlivesRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs whose maps gain keys ([`gaining`]): DIFF_GAINING_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_GAINING_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::GainingRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs whose functions walk a list with one that they're handed ([`walkers`]):
    // DIFF_WALKERS_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_WALKERS_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::WalkersRandom(seed.wrapping_add(k)));
        }
    }
    // Random programs whose objects have functions that hold them ([`rings`]):
    // DIFF_RINGS_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_RINGS_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::RingsRandom(seed.wrapping_add(k)));
        }
    }
    // And with a loop around them ([`looped`]): DIFF_LOOPED_RANDOM=<seed>:<count>.
    if let Some((seed, count)) = std::env::var("DIFF_LOOPED_RANDOM").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?))
    }) {
        for k in 0..count {
            jobs.push(Job::LoopedRandom(seed.wrapping_add(k)));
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
    // Left to warm themselves: the checkout's `bench/compute`, wherever
    // the warmed way runs. `DIFF_WARMED=self` runs these alone, and the
    // budget sweep alone makes no run without a budget.
    let only_budgets = std::env::var("DIFF_BUDGETS").is_ok_and(|v| v == "only");
    if warmed == WarmedWay::SelfOnly {
        jobs.clear();
    }
    if alone && !only_budgets {
        // And programs nobody wrote: DIFF_ALONE=<seed>:<count>, so many of
        // each kind that can be made to last ([`alone`]).
        let made = std::env::var("DIFF_ALONE").ok().and_then(|v| {
            let (a, b) = v.split_once(':')?;
            Some(alone::cases(a.parse().ok()?, b.parse().ok()?))
        });
        let written = programs_left_to_warm_themselves(&src);
        for case in written.into_iter().chain(made.into_iter().flatten()) {
            if is_asked_for(&case.script) {
                jobs.push(Job::LeftAlone(case));
            }
        }
    }
    // Which half goes by a case's place in the list, so that each kind is in both.
    let half = std::env::var("DIFF_HALF").ok().map(|half| match &*half {
        "even" => 0,
        "odd" => 1,
        _ => panic!("DIFF_HALF names `{half}`: even or odd"),
    });
    if let Some(half) = half {
        let mut places = 0..;
        jobs.retain(|_| places.next().is_some_and(|place: usize| place % 2 == half));
        println!("differential: every second case, {} of them", jobs.len());
    }
    // The floors below are for a run that nothing was left out of. (What `DIFF_WITHOUT` leaves to
    // another job is not so much that one of them would miss it.) Half of the cases have to come
    // to two fifths of each: they're dealt out one by one, and few kinds come out even.
    let has_all = filter.is_empty();
    let of_these = |floor: usize| match half {
        Some(_) => floor * 2 / 5,
        None => floor,
    };
    knows_whose_turn_it_is();
    let within = minutes_to_begin_in();
    if within.is_some() {
        in_turns(&mut jobs);
    }
    let started = Instant::now();
    let until = within.map(|within| started + within);
    let mut tally = compare(&tools, &src, &filter, &jobs, at_once, until);
    if let Some(within) = within {
        let minutes = within.as_secs() / 60;
        let (said, is_enough) = how_many_of_each(&jobs, &tally.not_begun);
        println!("differential: in {minutes} minutes {said}");
        if !is_enough {
            tally.failed.push(format!(
                "DIFF_MINUTES={minutes} was over before each kind of random program had its turn: {said}"
            ));
        }
    }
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
    // A filter that no name holds, or a corpus that is not there, leaves a
    // run in which nothing differs because nothing was compared.
    if tally.passed == 0 && tally.failed.is_empty() {
        tally.failed.push(if tally.skipped.is_empty() {
            format!(
                "nothing was compared: no case's name holds {filter:?} (DIFF_FILTER) and not {without:?} (DIFF_WITHOUT)"
            )
        } else {
            format!(
                "nothing was compared: all {} cases were skipped",
                tally.skipped.len()
            )
        });
    }
    // The typed programs are what holds native code to the tree-walker.
    // A build that stopped making any would leave them comparing stage b
    // twice, and this suite passing: where native code can be had, most
    // of them must have had some. That is wherever a program loads native
    // code, which is more than where a warmed script does.
    if NATIVE_HERE && std::env::var_os("DIFF_AS").is_none() && tally.typed_native * 2 < tally.typed
    {
        tally.failed.push(format!(
            "stage c: {} of the {} typed programs had native code, and most of them should",
            tally.typed_native, tally.typed
        ));
    }
    // And a runtime that loads none of it runs the bytecode, which says
    // the same of every program: the suite would pass with no machine code
    // run on this system at all. A program says when it loaded its own.
    // (The two ways that run no program, or none without a budget, have
    // none that could say it.)
    let runs_programs = !only_budgets && !matches!(warmed, WarmedWay::Only | WarmedWay::SelfOnly);
    if runs_programs && tally.typed_loaded * 2 < tally.typed_native {
        tally.failed.push(format!(
            "stage c: {} of the {} typed programs with native code loaded it, and most of them should",
            tally.typed_loaded, tally.typed_native
        ));
    }
    // The same question of the warmed way, which has floors of its own
    // only where no filter is set: a cig that keeps a script's native code
    // and loads none of it runs the bytecode in every warmed run, and every
    // warmed row passes. `cig cherry warm` said for how many scripts it
    // kept some; where it did for any, one of them at the least loaded it
    // in its first warmed run. (Told to load nothing, none does.)
    let runs_warmed = !only_budgets && matches!(warmed, WarmedWay::Beside | WarmedWay::Only);
    if runs_warmed && tally.cherry.warmed > 0 && tally.cherry.loaded == 0 {
        tally.failed.push(format!(
            "warmed: cig cherry warm kept native code for {} scripts, and none of them loaded it in a warmed run",
            tally.cherry.warmed
        ));
    }
    // The warmed way's rows hold a warmed run to the tree-walker, and a
    // warmed run that loaded nothing passes them on its bytecode. So the
    // scripts whose first run loaded native code, those whose first run
    // counted steps in a loop's code, and those with a run in which a
    // call ran a typed entry each have a floor. The floors are counted
    // over the suite's own scripts, which every run without a filter
    // compares, whatever it generates. Under a filter the counts are of
    // what the filter left, and the budget sweep alone (DIFF_BUDGETS=only)
    // makes no run without a budget: neither has a floor.
    let floors = manifest().warmed;
    let floored =
        !matches!(warmed, WarmedWay::Out | WarmedWay::SelfOnly) && has_all && !only_budgets;
    // The scripts left to warm themselves: every run of each was held to
    // the tree-walker, and the two counts have floors, for the reason the
    // warmed way's have: a script that never had itself compiled passes
    // every row on its bytecode.
    let self_floors = manifest().self_warmed;
    let self_floored = alone && has_all && !only_budgets;
    let (left, made) = (tally.left_alone, tally.left_alone_made);
    for left in [left, made] {
        if left.compared != left.scripts * SELF_RUNS {
            tally.failed.push(format!(
                "every_run_of_a_script_left_to_warm_itself_is_compared: {} runs of {} scripts were held to the tree-walker, and each script has {SELF_RUNS}",
                left.compared, left.scripts
            ));
        }
    }
    // The made ones have no floor of their own to look up. They are made to
    // last, but what a seed's program does may not be worth compiling, or lose
    // what was compiled of it: a third of them have to run native code in the
    // end, whatever the seeds.
    if alone && warmed != WarmedWay::OffNative && made.ran * 3 < made.scripts {
        tally.failed.push(format!(
            "programs_nobody_wrote_really_warmed_themselves: {} of the {} left alone ran native code in their fifth run, and a third of them should",
            made.ran, made.scripts
        ));
    }
    if self_floored {
        for (count, floor, did) in [
            (
                left.warmed,
                self_floors.warmed,
                "had themselves compiled by their own runs",
            ),
            (
                left.ran,
                self_floors.ran,
                "counted steps in native code or ran a typed entry in their fifth run",
            ),
            // Where the native code is plainly faster nothing has to be drawn, and
            // on a slow machine that can be so for every program (a Mac with an
            // Intel processor, twice). That a script that goes on goes both ways
            // is held by its own row ([`row_of_a_trial`]).
            (
                left.both,
                if cfg!(target_os = "linux") {
                    self_floors.both
                } else {
                    0
                },
                "then ran with their native code and without it, to be timed both ways",
            ),
        ] {
            let floor = of_these(floor);
            if count < floor {
                tally.failed.push(format!(
                    "scripts_left_alone_really_warmed_themselves: {count} of the {} programs of bench/compute {did}, and the floor is {floor} (tests/differential.toml)",
                    left.scripts
                ));
            }
        }
    }
    if floored {
        for (count, floor, did) in [
            (
                tally.cherry_own.loaded,
                floors.loaded,
                "loaded native code on their first warmed run",
            ),
            (
                tally.cherry_own.ran,
                floors.ran,
                "counted steps in native code on their first warmed run",
            ),
            (
                tally.cherry_own.typed,
                floors.typed,
                "ran a typed entry in a warmed run",
            ),
        ] {
            let floor = of_these(floor);
            if count < floor {
                tally.failed.push(format!(
                    "warmed_runs_really_ran_native_code: {count} of the suite's own scripts {did}, and the floor is {floor} (tests/differential.toml)"
                ));
            }
        }
    }
    // A run whose native code came and was never entered says what the
    // tree-walker says too, on its bytecode.
    let late_floors = manifest().late;
    let late_floored = floored && late;
    if late_floored {
        for (count, floor, did) in [
            (
                tally.late_own.entered,
                late_floors.entered,
                "had a run that went on in it",
            ),
            (
                tally.late_own.had_two,
                late_floors.twice,
                "had a run that a second build came to",
            ),
            (
                tally.late_own.gave_up,
                // A run tries its functions by the clock, and gives one up,
                // where cig times its runs on this system: which came, on
                // macOS and on Windows, with the cig that starts a compiler
                // by itself there. So this floor is asked where that one is
                // found ([`warms_itself_here`]), and nowhere by a date.
                if alone { late_floors.gave_up } else { 0 },
                "had a run that gave a function up",
            ),
            (
                tally.late_own.were_off,
                if alone { late_floors.were_off } else { 0 },
                "had a run whose machine code was all off for a while",
            ),
        ] {
            let floor = of_these(floor);
            if count < floor {
                tally.failed.push(format!(
                    "native_code_that_came_was_really_entered: {count} of the suite's own scripts {did}, and the floor is {floor} (tests/differential.toml)"
                ));
            }
        }
    }
    // A build from a profile that compiled no guess is the build with a
    // body for every function, and passes every row that one passes. So
    // the scripts whose profile changed the code `cig-cherry` made have a
    // floor for each build that was asked for, counted as the warmed
    // way's are.
    let profile_floors = manifest().profiled;
    let profiles_floored =
        !from_profiles.is_empty() && has_all && !only_budgets && warmed != WarmedWay::SelfOnly;
    // The runs of a program say what it closed: under `DIFF_WARMED=only` the
    // programs are built and none is run.
    let closing_floor = match warmed {
        WarmedWay::Only => 0,
        _ => profile_floors.closing,
    };
    if profiles_floored {
        for (side, count, floor, did) in [
            (
                profiled::Side::Seen,
                tally.profiled_own.guessed,
                profile_floors.guessed,
                "had a guess compiled from the profile their runs recorded",
            ),
            (
                profiled::Side::Seen,
                tally.profiled_own.with_calls,
                profile_floors.in_place,
                "had a call written in place in a build with a body for every function",
            ),
            (
                profiled::Side::Seen,
                tally.profiled_own.with_calls_by_plan,
                profile_floors.in_place_by_plan,
                "had a call written in place in the plan's build",
            ),
            (
                profiled::Side::Lies,
                tally.profiled_own.lied,
                profile_floors.lied,
                "had a guess compiled from a profile that lies",
            ),
            (
                profiled::Side::Each,
                tally.profiled_own.held,
                profile_floors.held,
                "had a build from a profile that lies about one held guess",
            ),
            (
                profiled::Side::Plan,
                tally.profiled_own.planned,
                profile_floors.planned,
                "had a build the plan made from a profile that lies about one held guess, with a site of that guess as machine code",
            ),
            (
                profiled::Side::Plan,
                tally.profiled_own.closing,
                closing_floor,
                "had a build the plan made from a profile that lies about one held guess close a resume point in a run",
            ),
            (
                profiled::Side::SomeLeft,
                tally.profiled_own.some_mixed,
                profile_floors.some,
                "had a build with part of what the plan compiles left out and part kept",
            ),
        ] {
            let floor = of_these(floor);
            if from_profiles.contains(&side) && count < floor {
                tally.failed.push(format!(
                    "builds_from_a_profile_really_compiled_guesses: {count} of the suite's own scripts {did}, and the floor is {floor} (tests/differential.toml)"
                ));
            }
        }
    }
    let on_the_fence = fenced::in_all(tally.passed + tally.failed.len());
    let counted = alive::summary();
    for (_, wrong) in on_the_fence.iter().chain(&counted) {
        tally.failed.extend(wrong.clone());
    }
    let cherry = if warmed == WarmedWay::Out {
        String::new()
    } else {
        format!(
            "; {} scripts warmed, {} loaded, {} ran native steps, {} ran a typed entry",
            tally.cherry.warmed, tally.cherry.loaded, tally.cherry.ran, tally.cherry.typed
        )
    };
    println!(
        "\ndifferential: {} same, {} skipped, {} differ, in {:.0} s ({} programs with native code at stage c, {} of the {} typed ones loaded it{cherry})",
        tally.passed,
        tally.skipped.len(),
        tally.failed.len(),
        started.elapsed().as_secs_f64(),
        tally.native,
        tally.typed_loaded,
        tally.typed_native
    );
    if let Some((said, _)) = on_the_fence {
        println!("{said}");
    }
    if let Some((said, _)) = counted {
        println!("{said}");
    }
    if left.scripts > 0 {
        println!(
            "  left to warm themselves: {} programs of bench/compute, {} runs held to the tree-walker; {} asked a compiler, {} warmed themselves{}, {} ran native code in their fifth run{}; {} had not decided by then, and {} of them went on both ways{}",
            left.scripts,
            left.compared,
            left.asked,
            left.warmed,
            if self_floored {
                format!(" (the floor is {})", self_floors.warmed)
            } else {
                String::new()
            },
            left.ran,
            if self_floored {
                format!(" (the floor is {})", self_floors.ran)
            } else {
                String::new()
            },
            left.tried,
            left.both,
            if self_floored {
                format!(" (the floor is {})", self_floors.both)
            } else {
                String::new()
            }
        );
    }
    if made.scripts > 0 {
        println!(
            "  left to warm themselves: {} programs nobody wrote, {} of them longer than {LOWERED_AT_ONCE} bytes, {} runs held to the tree-walker; {} asked a compiler, {} warmed themselves, {} ran native code in their fifth run; {} had not decided by then, and {} of them went on both ways",
            made.scripts, made.long, made.compared, made.asked, made.warmed, made.ran, made.tried, made.both
        );
    }
    if tally.late.scripts > 0 {
        let floor_of = |floor: usize| match late_floored {
            true => format!(" (the floor is {floor})"),
            false => String::new(),
        };
        println!(
            "  native code that came while a script ran: {} scripts, {} runs it came in, {} of them went on in it, {} got a second build, {} gave a function up, and {} had all of it off for a while; of the suite's own scripts {} went on in it{}, {} got two builds{}, {} gave one up{} and {} had it off{}",
            tally.late.scripts,
            tally.late.came,
            tally.late.inside,
            tally.late.twice,
            tally.late.given_up,
            tally.late.off,
            tally.late_own.entered,
            floor_of(late_floors.entered),
            tally.late_own.had_two,
            floor_of(late_floors.twice),
            tally.late_own.gave_up,
            floor_of(late_floors.gave_up),
            tally.late_own.were_off,
            floor_of(late_floors.were_off),
        );
    }
    if !from_profiles.is_empty() {
        println!(
            "  from a profile: {} scripts recorded one, {} had a guess compiled from it, {} from one that lies",
            tally.profiled.recorded, tally.profiled.guessed, tally.profiled.lied
        );
        println!(
            "  the largest of those builds has {:.1} MiB of machine code (a program may have {} in all)",
            profiled::LARGEST.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1048576.0,
            cigscript::program::MAX_PAYLOAD2 >> 20
        );
        println!(
            "  calls written in place, from the profile a run recorded: {} in {} scripts with a body for every function, {} in {} as the plan builds them",
            tally.profiled.in_place,
            tally.profiled.with_calls,
            tally.profiled.in_place_by_plan,
            tally.profiled.with_calls_by_plan
        );
    }
    if profiles_floored {
        println!(
            "  from a profile, the suite's own scripts: {} recorded one, {} had a guess compiled from it (the floor is {}), {} from one that lies (the floor is {})",
            tally.profiled_own.recorded,
            tally.profiled_own.guessed,
            profile_floors.guessed,
            tally.profiled_own.lied,
            profile_floors.lied
        );
        println!(
            "  and of the suite's own scripts: {} with a call written in place with a body for every function (the floor is {}), {} as the plan builds them (the floor is {})",
            tally.profiled_own.with_calls,
            profile_floors.in_place,
            tally.profiled_own.with_calls_by_plan,
            profile_floors.in_place_by_plan
        );
    }
    if from_profiles.contains(&profiled::Side::Each) {
        println!(
            "  from a profile that lies about one held guess: {} held guesses in all, {} of them built with a lie (at most {} a script), in {} scripts",
            tally.profiled.guesses,
            tally.profiled.turns,
            profiled::EACH.len(),
            tally.profiled.held
        );
        if profiles_floored {
            println!(
                "  and of the suite's own scripts: {} held guesses, {} built with a lie, in {} scripts (the floor is {})",
                tally.profiled_own.guesses,
                tally.profiled_own.turns,
                tally.profiled_own.held,
                profile_floors.held
            );
        }
    }
    if from_profiles.contains(&profiled::Side::SomeLeft) {
        println!(
            "  from a profile, some functions left out: {} scripts with something the plan compiles left out, {} of them with something kept too, {} programs made",
            tally.profiled.some_left, tally.profiled.some_mixed, tally.profiled.some_builds
        );
        if profiles_floored {
            println!(
                "  and of the suite's own scripts: {} with something left out, {} with something kept too (the floor is {}), {} programs",
                tally.profiled_own.some_left,
                tally.profiled_own.some_mixed,
                profile_floors.some,
                tally.profiled_own.some_builds
            );
        }
    }
    if from_profiles.contains(&profiled::Side::Part) {
        println!(
            "  from a profile without a third of its sites: {} scripts whose build is not the recorded profile's",
            tally.profiled.of_a_part
        );
        // One script at the least, so that a side that leaves nothing out does not pass for a run.
        if profiles_floored && tally.profiled_own.of_a_part == 0 {
            tally.failed.push(
                "no script of the suite's own had a build changed by what its profile is without (DIFF_PROFILE=part)"
                    .to_string(),
            );
        }
    }
    if from_profiles.contains(&profiled::Side::Marks) {
        println!(
            "  from a profile with marks: {} marks in all, {} builds, and {} scripts whose build is not the recorded profile's",
            tally.profiled.marks, tally.profiled.marked_builds, tally.profiled.marked
        );
        // No floor in the manifest yet: one script at the least, so
        // that a side that marks nothing does not pass for a run.
        if profiles_floored && tally.profiled_own.marked == 0 {
            tally.failed.push(
                "no script of the suite's own had a build changed by its profile's marks (DIFF_PROFILE=marks)"
                    .to_string(),
            );
        }
    }
    if from_profiles.contains(&profiled::Side::Plan) {
        println!(
            "  the plan's bodies, from a profile that lies about one held guess: {} builds, and {} scripts with one that runs a site of the lie as machine code; {} builds closed a resume point in a run, in {} scripts",
            tally.profiled.plan_builds,
            tally.profiled.planned,
            tally.profiled.closed_builds,
            tally.profiled.closing
        );
        if profiles_floored {
            println!(
                "  and of the suite's own scripts: {} builds, {} scripts (the floor is {}); {} builds closed a point, in {} scripts (the floor is {})",
                tally.profiled_own.plan_builds,
                tally.profiled_own.planned,
                profile_floors.planned,
                tally.profiled_own.closed_builds,
                tally.profiled_own.closing,
                closing_floor
            );
        }
    }
    if floored {
        println!(
            "  warmed, the suite's own scripts: {} warmed, {} loaded (the floor is {}), {} ran native steps (the floor is {}), {} ran a typed entry (the floor is {})",
            tally.cherry_own.warmed,
            tally.cherry_own.loaded,
            floors.loaded,
            tally.cherry_own.ran,
            floors.ran,
            tally.cherry_own.typed,
            floors.typed
        );
    }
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
    let floor = if only_budgets { 20 } else { 40 };
    if has_all && warmed != WarmedWay::SelfOnly {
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

/// `DIFF_MINUTES`: how long random programs are begun. Unset, until each that was asked for has
/// been compared.
fn minutes_to_begin_in() -> Option<Duration> {
    let asked = std::env::var("DIFF_MINUTES").ok()?;
    match asked.trim().parse::<u64>() {
        Ok(n @ 1..=1000) => Some(Duration::from_secs(60 * n)),
        _ => panic!("DIFF_MINUTES is `{asked}`: it is for how many minutes random programs are begun, 1 or more"),
    }
}

/// The random programs in turns: the first of each kind, then the second of each, and so on. So
/// whenever the time is over, each kind has had as many as the others, and a kind that is added
/// takes a little from all of them and not everything from the last ones. (On 2026-12-31 no part
/// on x86-64 Linux got past the first seven of twenty-five kinds, and nothing said so.) What
/// nobody made by chance stays in front.
fn in_turns(jobs: &mut Vec<Job>) {
    let mut had = HashMap::new();
    let mut turns: Vec<(usize, Job)> = std::mem::take(jobs)
        .into_iter()
        .map(|job| {
            let turn = match job.is_random() {
                true => {
                    let nth: &mut usize = had.entry(std::mem::discriminant(&job)).or_default();
                    *nth += 1;
                    *nth
                }
                false => 0,
            };
            (turn, job)
        })
        .collect();
    turns.sort_by_key(|(turn, _)| *turn);
    jobs.extend(turns.into_iter().map(|(_, job)| job));
}

/// What a run says that had only so much time: how many random programs of each kind were begun,
/// without those at the places `not_begun`. And whether that's one of each at the least.
fn how_many_of_each(jobs: &[Job], not_begun: &[usize]) -> (String, bool) {
    let mut begun: HashMap<std::mem::Discriminant<Job>, usize> = HashMap::new();
    let mut asked = 0;
    for (place, job) in jobs.iter().enumerate().filter(|(_, job)| job.is_random()) {
        asked += 1;
        let of_its_kind = begun.entry(std::mem::discriminant(job)).or_default();
        *of_its_kind += usize::from(!not_begun.contains(&place));
    }
    let (least, most) = (begun.values().min(), begun.values().max());
    let (least, most) = (*least.unwrap_or(&0), *most.unwrap_or(&0));
    let said = format!(
        "{} of {asked} random programs were begun, {least} to {most} of each of {} kinds",
        begun.values().sum::<usize>(),
        begun.len()
    );
    (said, least > 0)
}

/// The suite's own check of the turns, before it compares anything.
fn knows_whose_turn_it_is() {
    let mut jobs = vec![
        Job::ExplainPages,
        Job::NestedRandom(1),
        Job::NestedRandom(2),
        Job::NestedRandom(3),
        Job::Random(1),
        Job::TypedRandom(1),
        Job::TypedRandom(2),
    ];
    in_turns(&mut jobs);
    let order: String = jobs
        .iter()
        .map(|job| match job {
            Job::ExplainPages => "e ".to_string(),
            Job::NestedRandom(n) => format!("n{n} "),
            Job::Random(n) => format!("r{n} "),
            Job::TypedRandom(n) => format!("t{n} "),
            _ => "? ".to_string(),
        })
        .collect();
    assert_eq!(
        order, "e n1 r1 t1 n2 t2 n3 ",
        "a kind had two turns before another had one"
    );
    let (said, is_enough) = how_many_of_each(&jobs, &[5, 6]);
    assert!(is_enough, "{said}");
    assert_eq!(
        said,
        "4 of 6 random programs were begun, 1 to 2 of each of 3 kinds"
    );
    let (said, is_enough) = how_many_of_each(&jobs, &[3, 4, 5, 6]);
    assert!(!is_enough, "a kind that had no turn is no night: {said}");
}

/// One place in the suite's order: what one worker does from start to
/// end, into a tally of its own.
enum Job {
    Case(Case),
    /// A program of `bench/compute`, left to warm itself
    /// ([`left_to_warm_itself`]).
    LeftAlone(Case),
    ExplainPages,
    /// `DIFF_NESTED_RANDOM`'s program of this seed.
    NestedRandom(u64),
    /// `DIFF_CALLED_RANDOM`'s program of this seed.
    CalledRandom(u64),
    /// `DIFF_PLACED_RANDOM`'s program of this seed.
    PlacedRandom(u64),
    /// `DIFF_THROUGH_RANDOM`'s program of this seed.
    ThroughRandom(u64),
    /// `DIFF_SHARED_RANDOM`'s program of this seed.
    SharedRandom(u64),
    /// `DIFF_OBJECTS_RANDOM`'s program of this seed.
    ObjectsRandom(u64),
    /// `DIFF_FIELDS_RANDOM`'s program of this seed.
    FieldsRandom(u64),
    /// `DIFF_BUILTINS_RANDOM`'s program of this seed.
    BuiltinsRandom(u64),
    /// `DIFF_HELD_RANDOM`'s program of this seed.
    HeldRandom(u64),
    /// `DIFF_LARGE_RANDOM`'s program of this seed.
    LargeRandom(u64),
    /// `DIFF_LENDERS_RANDOM`'s program of this seed.
    LendersRandom(u64),
    /// `DIFF_MOVED_RANDOM`'s program of this seed.
    MovedRandom(u64),
    /// `DIFF_TOLD_RANDOM`'s program of this seed.
    ToldRandom(u64),
    /// `DIFF_GRIDS_RANDOM`'s program of this seed.
    GridsRandom(u64),
    /// `DIFF_TREES_RANDOM`'s program of this seed.
    TreesRandom(u64),
    /// `DIFF_TURNING_RANDOM`'s program of this seed.
    TurningRandom(u64),
    /// `DIFF_MIXED_RANDOM`'s program of this seed.
    MixedRandom(u64),
    /// `DIFF_KEYED_RANDOM`'s program of this seed.
    KeyedRandom(u64),
    /// `DIFF_SOUGHT_RANDOM`'s program of this seed.
    SoughtRandom(u64),
    /// `DIFF_WRAPPED_RANDOM`'s program of this seed.
    WrappedRandom(u64),
    /// `DIFF_OUTLIVES_RANDOM`'s program of this seed.
    OutlivesRandom(u64),
    /// `DIFF_GAINING_RANDOM`'s program of this seed.
    GainingRandom(u64),
    /// `DIFF_RINGS_RANDOM`'s program of this seed.
    RingsRandom(u64),
    /// `DIFF_WALKERS_RANDOM`'s program of this seed.
    WalkersRandom(u64),
    /// `DIFF_LOOPED_RANDOM`'s program of this seed.
    LoopedRandom(u64),
    /// `DIFF_TYPED_RANDOM`'s program of this seed.
    TypedRandom(u64),
    /// `DIFF_RANDOM`'s program of this seed.
    Random(u64),
}

impl Job {
    /// Whether the program is made from a seed, by the hundred.
    fn is_random(&self) -> bool {
        !matches!(self, Job::Case(_) | Job::LeftAlone(_) | Job::ExplainPages)
    }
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
        Job::LeftAlone(case) => left_to_warm_itself(tools, src, case, tally),
        Job::ExplainPages => explain_pages(tools, tally),
        // A program that differs is shrunk here, as part of its job: the
        // smaller programs' rows and the smallest program follow its own
        // rows in the log.
        &Job::NestedRandom(seed) => {
            let family = ("nested program", nested::random_case as MakeCase);
            run_random(
                tools,
                src,
                filter,
                seed,
                nested::program(seed),
                family,
                tally,
            );
        }
        &Job::CalledRandom(seed) => {
            let family = ("called program", called::random_case as MakeCase);
            let stmts = called::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::PlacedRandom(seed) => {
            let family = ("placed program", placed::random_case as MakeCase);
            let stmts = placed::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::ThroughRandom(seed) => {
            let family = ("program through values", through::random_case as MakeCase);
            let stmts = through::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::SharedRandom(seed) => {
            let family = ("program of shared objects", shared::random_case as MakeCase);
            let stmts = shared::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::ObjectsRandom(seed) => {
            let family = (
                "program of functions in maps",
                objects::random_case as MakeCase,
            );
            let stmts = objects::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::FieldsRandom(seed) => {
            let family = ("program of fields", fields::random_case as MakeCase);
            let stmts = fields::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::KeyedRandom(seed) => {
            let family = ("program of keys", keyed::random_case as MakeCase);
            let stmts = keyed::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::SoughtRandom(seed) => {
            let family = ("program of searches", sought::random_case as MakeCase);
            let stmts = sought::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::BuiltinsRandom(seed) => {
            let family = (
                "program of builtins as values",
                builtins::random_case as MakeCase,
            );
            let stmts = builtins::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::HeldRandom(seed) => {
            let family = ("program of last holders", held::random_case as MakeCase);
            let stmts = held::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::LargeRandom(seed) => {
            let family = ("program of large lists", large::random_case as MakeCase);
            let stmts = large::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::LendersRandom(seed) => {
            let family = ("program of lenders", lenders::random_case as MakeCase);
            let stmts = lenders::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::MovedRandom(seed) => {
            let family = ("program of moves", moved::random_case as MakeCase);
            let stmts = moved::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::ToldRandom(seed) => {
            let family = ("program of questions", told::random_case as MakeCase);
            let stmts = told::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::GridsRandom(seed) => {
            let family = ("program over tables", grids::random_case as MakeCase);
            let stmts = grids::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::TreesRandom(seed) => {
            let family = ("program of trees", trees::random_case as MakeCase);
            let stmts = trees::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::TurningRandom(seed) => {
            let family = (
                "program of functions with a loop",
                turning::random_case as MakeCase,
            );
            let stmts = turning::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::MixedRandom(seed) => {
            let family = ("program of any kinds", mixed::random_case as MakeCase);
            let stmts = mixed::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::GainingRandom(seed) => {
            let family = (
                "program of maps that gain keys",
                gaining::random_case as MakeCase,
            );
            let stmts = gaining::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::RingsRandom(seed) => {
            let family = (
                "program of objects that hold themselves",
                rings::random_case as MakeCase,
            );
            let stmts = rings::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::WalkersRandom(seed) => {
            let family = (
                "program of walks of its own",
                walkers::random_case as MakeCase,
            );
            let stmts = walkers::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::OutlivesRandom(seed) => {
            let family = (
                "program of values that stay",
                outlives::random_case as MakeCase,
            );
            let stmts = outlives::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::WrappedRandom(seed) => {
            let family = ("wrapped program", wrapped::random_case as MakeCase);
            let stmts = wrapped::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::LoopedRandom(seed) => {
            let family = ("program in a loop", looped::random_case as MakeCase);
            let stmts = looped::program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::TypedRandom(seed) => {
            let family = ("typed program", typed::random_case as MakeCase);
            let stmts = gen::typed_program(seed);
            run_random(tools, src, filter, seed, stmts, family, tally);
        }
        &Job::Random(seed) => {
            let family = ("program", random_case as MakeCase);
            run_random(tools, src, filter, seed, gen::program(seed), family, tally);
        }
    }
}

/// The case of a random program: its seed and its statements.
type MakeCase = fn(u64, &[String]) -> Case;

/// How many steps a random program has. Nobody knows of one whether it ends, and one whose loops make
/// longer what they go over ends in hours. With the ten million steps that any script has, such a
/// one was still running on the tree-walker when its three minutes were over, and the job had
/// half an hour less for the others.
const RANDOM_STEPS: &str = "1000000";

/// The case that `case_of` makes of a program, with [`RANDOM_STEPS`].
fn random_program(case_of: MakeCase, seed: u64, stmts: &[String]) -> Case {
    let mut case = case_of(seed, stmts);
    let steps = case.env.entry("CIG_MAX_STEPS".to_string());
    steps.or_insert_with(|| RANDOM_STEPS.to_string());
    case
}

/// One random program, `stmts`, of a family (what the log calls it, and how
/// a program of it is a case, which names it too). One that differs is
/// shrunk to the fewest statements that still differ.
fn run_random(
    tools: &Tools,
    src: &Path,
    filter: &str,
    seed: u64,
    stmts: Vec<String>,
    (what, case_of): (&str, MakeCase),
    tally: &mut Tally,
) {
    let case = random_program(case_of, seed, &stmts);
    if !case.script.contains(filter) {
        return;
    }
    // DIFF_KEEP=<folder>: the program's text goes there too, to be read or run
    // by hand, and every program made of it beside that ([`run_case`]).
    if let Some(folder) = std::env::var_os("DIFF_KEEP") {
        let name = format!("{}.cig", case.script.replace('/', "-"));
        let text = case.inline.as_deref().unwrap_or_default();
        std::fs::write(Path::new(&folder).join(name), text).expect("a program kept");
    }
    let before = tally.failed.len();
    run_case(tools, src, &case, tally);
    if tally.failed.len() > before {
        let smallest = shrink(tools, src, seed, stmts, case_of, tally);
        tally.say(&format!(
            "the smallest {what} that differs, from seed {seed}:\n{}\n",
            smallest.join("\n")
        ));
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
///
/// `until` then random programs are begun ([`minutes_to_begin_in`]). The rest only say that
/// they weren't.
fn compare(
    tools: &Tools,
    src: &Path,
    filter: &str,
    jobs: &[Job],
    at_once: usize,
    until: Option<Instant>,
) -> Tally {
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
            let is_over = until.is_some_and(|until| Instant::now() >= until);
            if is_over && jobs[place].is_random() {
                tally.not_begun.push(place);
                log.finish(place);
                done.push((place, tally));
                continue;
            }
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
    let mut cases = manifest().case;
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
            .env("CIGCOMPILE_REFUSED", "error")
            .env("TZ", "UTC")
            .env_remove("CI")
            .env_remove("CIG_MAX_STEPS")
            .env("CIG_MAX_ALLOC", MOST_BYTES)
            .stdin(Stdio::null());
        for (k, v) in &case.env {
            c.env(k, v);
        }
        fenced::counts(c);
    };
    // The warmed way (DIFF_WARMED). `warm` is `cig cherry warm` of the
    // script, in the home a `lay_out` has just emptied, with `--verbose`:
    // standard error then says so when the script's typed entries were
    // not kept ([`kept_its_loops_alone`]). `start_warmed`
    // starts one run of the way and keeps what it wrote to the stats
    // file. `lay_out_warmed` lays the work tree out afresh and puts the
    // home back as `warm` left it, so every run of the way starts where
    // the first run after a `warm` starts, as every run of a program
    // starts in a home of its own. Each back end has a home and a list of
    // runs of its own, by its place in the list.
    let way = warmed_way();
    let back_ends = back_ends();
    let stats = sb.path().join("native-stats");
    let kept_home = |by: usize| sb.path().join(format!("warmed-home-{by}"));
    let seen: Vec<RefCell<Vec<WarmedRun>>> = back_ends.iter().map(|_| RefCell::default()).collect();
    let warm = |by: usize| -> Outcome {
        let mut c = Command::new(&tools.cig);
        env(&mut c);
        as_a_user_runs_it(&mut c, case);
        c.env("PATH", tools.path_with_cherry());
        c.args(["cherry", "warm", "--verbose"]);
        run(c.args(["--backend", back_ends[by].name, &script_name]))
    };
    let start_warmed = |by: usize, c: &mut Command| -> Outcome {
        let _ = std::fs::remove_file(&stats);
        as_a_user_runs_it(c, case);
        c.env("CIG_INTERNAL_NATIVE_STATS", &stats);
        if way == WarmedWay::OffNative {
            c.env("CIG_NATIVE", "0");
        } else {
            c.env_remove("CIG_NATIVE");
        }
        let args: Vec<String> = c
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let out = run(c);
        let lines = std::fs::read_to_string(&stats)
            .map(|t| t.lines().map(str::to_string).collect())
            .unwrap_or_default();
        seen[by].borrow_mut().push(WarmedRun {
            plain: !args
                .iter()
                .take_while(|a| *a != "--")
                .any(|a| a == "--max-steps"),
            what: args.join(" "),
            lines,
        });
        out
    };
    let lay_out_warmed = |by: usize| {
        lay_out();
        if kept_home(by).is_dir() {
            copy_tree(&kept_home(by), &sb.path().join("home")).expect("put the warmed home back");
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
        // Warmed, a script that is refused: `cig cherry warm` warms nothing
        // of it, and `cig run` in the home it left refuses the script as
        // the reference does, having found no native code.
        if way != WarmedWay::Out {
            lay_out();
            let warm = warm(0);
            let mut r = Command::new(&tools.cig);
            env(&mut r);
            let after = start_warmed(0, r.args(["run", &script_name]));
            let found: Vec<String> = seen[0]
                .borrow()
                .iter()
                .flat_map(|r| r.lines.clone())
                .collect();
            let same = !warm.stdout.starts_with("warmed ")
                && found.is_empty()
                && canon(std::slice::from_ref(&reference), false, false)
                    == canon(std::slice::from_ref(&after), false, false);
            report(
                tally,
                &format!("{} (refused by both) warmed", case.script),
                same,
                || {
                    format!(
                        "cig cherry warm: {warm:?}\ncig run: {reference:?}\ncig run after it: {after:?}\nwhat the run found of native code: {found:?}"
                    )
                },
            );
        }
        return;
    }
    let mut programs = vec![("a".to_string(), prog.clone())];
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
        Some(0) => programs.push(("b".to_string(), prog_b.clone())),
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
    // code, and refuses (E1011) for a machine that does not load it. The
    // stage b program is the one just compared, so it is not compared
    // twice.
    // Each stage c program by the back end that made it, and the build it is
    // of: what the back ends are held to one another by.
    let mut made_by: Vec<MadeBy> = Vec::new();
    if programs.len() == 2 {
        let mut c = Command::new(&tools.cc);
        env(&mut c);
        let prog_c = prog_at("c");
        let built_c = run(c
            .args(["build", &build_name, "--stage", "c"])
            .args(["--backend", back_ends[0].name, "-o"])
            .arg(&prog_c));
        if unwritten(tally, case, &built_c) {
            return;
        }
        let typed = case.script.contains("typed");
        tally.typed += usize::from(typed);
        match built_c.code {
            Some(0) if built_c.stderr.contains("is a stage b program") => {}
            // A machine that loads no native code refuses `--stage c`
            // (E1011): its best program is the stage b one just compared.
            Some(3) if !NATIVE_HERE && built_c.stderr.contains("E1011") => {}
            Some(0) => {
                tally.native += 1;
                tally.typed_native += usize::from(typed);
                made_by.push(MadeBy {
                    build: "c",
                    back_end: back_ends[0],
                    at: prog_c.clone(),
                });
                programs.push(("c".to_string(), prog_c));
            }
            _ => report(
                tally,
                &format!("{} (built at stage c)", case.script),
                false,
                || format!("built at stage b, and at stage c: {built_c:?}"),
            ),
        }
    }
    // With no flag a build makes the best of these stages, and the same
    // program byte for byte: what a user gets is what is compared here.
    if let Some((stage, best)) = programs.last() {
        let mut c = Command::new(&tools.cc);
        env(&mut c);
        let prog_best = prog_at("best");
        let named = ["build", &build_name, "--backend", back_ends[0].name, "-o"];
        let built = run(c.args(named).arg(&prog_best));
        if unwritten(tally, case, &built) {
            return;
        }
        let bytes = |p: &Path| std::fs::read(p).ok();
        let same = built.code == Some(0) && bytes(best) == bytes(&prog_best);
        report(
            tally,
            &format!("{} (no flag, stage {stage})", case.script),
            same,
            || format!("not the bytes of --stage {stage}: {built:?}"),
        );
    }
    // The compiler's test builds of the same stage c program
    // (DIFF_BODIES), each one more program held to the reference; and the
    // plain one again, by each back end after the first.
    if programs.len() >= 2 {
        let plain = back_ends[1..].iter().map(|back_end| ("", "c", back_end));
        let builds = bodies_builds();
        let tests = back_ends.iter().flat_map(|back_end| {
            builds
                .iter()
                .map(move |(mode, stage)| (*mode, *stage, back_end))
        });
        for (mode, build, back_end) in plain.chain(tests) {
            let stage = back_end.stage(build);
            if is_too_large(&case.script, mode) {
                println!("left out   {} (built at stage {stage}): it has more machine code than a program file holds, and x86-64's leg has this build", case.script);
                continue;
            }
            let mut c = Command::new(&tools.cc);
            env(&mut c);
            let prog_m = prog_at(&format!("c-{mode}{}", back_end.nth));
            if !mode.is_empty() {
                c.env("CIGCOMPILE_BODIES", mode);
            }
            let built = run(c
                .args(["build", &build_name, "--stage", "c"])
                .args(["--backend", back_end.name, "-o"])
                .arg(&prog_m));
            if unwritten(tally, case, &built) {
                return;
            }
            match built.code {
                Some(0) if built.stderr.contains("is a stage b program") => {}
                Some(3) if !NATIVE_HERE && built.stderr.contains("E1011") => {}
                Some(0) => {
                    made_by.push(MadeBy {
                        build,
                        back_end: *back_end,
                        at: prog_m.clone(),
                    });
                    programs.push((stage, prog_m));
                }
                _ => report(
                    tally,
                    &format!("{} (built at stage {stage})", case.script),
                    false,
                    || format!("built at stage b, and at stage {stage}: {built:?}"),
                ),
            }
        }
    }
    // The builds from a profile (DIFF_PROFILE), each one more program
    // held to the reference: the profile the script's own runs record,
    // and that profile made to lie. They are made of the stage b program,
    // so of a script the lowering takes.
    let from_profiles = profiled_sides();
    for back_end in &back_ends {
        if programs.len() < 2 || from_profiles.is_empty() {
            break;
        }
        let made = the_builds_from_a_profile(
            (tools, back_end),
            case,
            (&script_name, &source),
            (&prog_b, &|folder| {
                prog_at(&format!("{folder}{}", back_end.after()))
            }),
            &sb.path().join("recorded.cigprof"),
            &Sandbox {
                lay_out: &lay_out,
                env: &env,
            },
            &from_profiles,
        );
        match made {
            Ok(Some(FromProfiles {
                counts,
                programs: built,
                said,
            })) => {
                // What the profiles did to the code is counted once, of the
                // first back end's: the plan is one for all of them.
                if back_end.nth == 0 {
                    for line in &said {
                        tally.say(line);
                    }
                    tally.profiled.add(counts);
                    if !generated(case) {
                        tally.profiled_own.add(counts);
                    }
                }
                for (build, at) in built {
                    programs.push((back_end.stage(build), at.clone()));
                    made_by.push(MadeBy {
                        build,
                        back_end: *back_end,
                        at,
                    });
                }
            }
            // No run of the case can be recorded: it has no such build.
            Ok(None) => {}
            Err(why) => report(
                tally,
                &format!("{} (built from a profile)", case.script),
                false,
                || why,
            ),
        }
    }
    if let Some(folder) = std::env::var_os("DIFF_KEEP") {
        for (stage, at) in &programs {
            let name = format!("{} {stage}", case.script);
            let name = name.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
            std::fs::copy(at, Path::new(&folder).join(name)).expect("a program kept");
        }
    }
    // Warmed: `cig cherry warm` once, in a home laid out afresh, and that
    // home kept as it left it. The lowering takes the script exactly when
    // stage b built (cig's own lowering, on both roads), so that is when
    // `warm` kept a module and the warmed runs are on the VM.
    let lowered = programs.len() >= 2;
    let mut said: Vec<Option<Said>> = Vec::new();
    for by in back_ends.iter().filter(|_| way != WarmedWay::Out) {
        lay_out();
        let out = warm(by.nth);
        said.push(match what_warm_said(&script_name, &out) {
            Ok(said) => {
                let _ = std::fs::rename(sb.path().join("home"), kept_home(by.nth));
                no_warmed_script_fell_back_to_its_loops_alone(tally, case, &said, &out);
                Some(said)
            }
            Err(why) => {
                report(
                    tally,
                    &format!(
                        "{} ({} by cig cherry warm)",
                        case.script,
                        by.stage("warmed")
                    ),
                    false,
                    || format!("cig cherry warm {why}: {out:?}"),
                );
                None
            }
        });
    }
    the_back_ends_made_the_same_builds(tally, case, &made_by);
    // The builds the plan made from a profile that lies about one held
    // guess (`DIFF_PROFILE=plan`), by the first back end. Their runs name a
    // stats file, and a build whose run says it closed a resume point is kept
    // in `closing`. So does every stage c program's run: with more than one
    // back end what they say is kept in `native` until the row is over
    // ([`the_back_ends_ran_the_same`]), and `loaded` is whether a run of the
    // plain one loaded its native code. No other program's run names one.
    let planned: Vec<PathBuf> = programs
        .iter()
        .filter(|(stage, _)| profiled::PLAN.iter().any(|(name, _)| name == stage))
        .map(|(_, at)| at.clone())
        .collect();
    let program_stats = sb.path().join("program-stats");
    let closing: RefCell<Vec<PathBuf>> = RefCell::new(Vec::new());
    let native: RefCell<BTreeMap<PathBuf, Vec<String>>> = RefCell::default();
    let loaded = Cell::new(false);
    let plain_c = made_by
        .iter()
        .find(|m| m.build == "c" && m.back_end.nth == 0)
        .map(|m| m.at.clone());
    let asked = |at: &Path| planned.iter().any(|p| p == at) || made_by.iter().any(|m| m.at == at);
    let run_asked = |c: &mut Command, at: &Path| -> Outcome {
        let _ = std::fs::remove_file(&program_stats);
        c.env("CIG_INTERNAL_NATIVE_STATS", &program_stats);
        let out = run(c);
        let lines = std::fs::read_to_string(&program_stats).unwrap_or_default();
        if plain_c.as_deref() == Some(at) && lines.lines().any(says_it_loaded) {
            loaded.set(true);
        }
        let closed = lines.lines().filter_map(closed_in).any(|n| n > 0);
        let planned = planned.iter().any(|p| p == at);
        if planned && closed && !closing.borrow().iter().any(|q| q == at) {
            closing.borrow_mut().push(at.to_path_buf());
        }
        let mut native = native.borrow_mut();
        let said = native.entry(at.to_path_buf()).or_default();
        said.extend(lines.lines().map(str::to_string));
        out
    };
    // What is held to the reference: each program, then the warmed way.
    // DIFF_WARMED=only runs no program.
    let mut ways: Vec<(&str, Way)> = Vec::new();
    if way != WarmedWay::Only {
        ways.extend(
            programs
                .iter()
                .map(|(stage, at)| (stage.as_str(), Way::Program(at.as_path()))),
        );
    }
    let warmed: Vec<(String, usize)> = back_ends
        .iter()
        .zip(&said)
        .filter(|(_, said)| said.is_some())
        .map(|(by, _)| (by.stage("warmed"), by.nth))
        .collect();
    ways.extend(warmed.iter().map(|(stage, by)| {
        (
            stage.as_str(),
            Way::Warmed {
                by: *by,
                fresh: &lay_out_warmed,
                start: &start_warmed,
            },
        )
    }));
    // How many values a run had and left, in a build that counts them.
    let counts = alive::Counts::under(sb.path());
    let pace = alive::Pace::of(&case.script);
    // The interpreter against itself, once for each mode.
    let mut controlled: Vec<String> = Vec::new();
    let only_budgets = std::env::var("DIFF_BUDGETS").is_ok_and(|v| v == "only");
    for (i, r) in case.runs.iter().enumerate().filter(|_| !only_budgets) {
        for mode in &r.modes {
            let name = format!("{} run {} {mode}", case.script, i + 1);
            let json = mode.split_whitespace().any(|w| w == "json");
            let side = |other: Option<&Way>| -> Side {
                match other {
                    Some(Way::Warmed { by, fresh, .. }) => fresh(*by),
                    _ => lay_out(),
                }
                let home = sb.path().join("home");
                let (mut outs, mut alive) = (Vec::new(), Vec::new());
                let mut order: Vec<String> = Vec::new();
                for step in &r.steps {
                    let program = match other {
                        Some(Way::Program(p)) => Some(*p),
                        _ => None,
                    };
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
                    counts.ask(&mut c, pace);
                    outs.push(match other {
                        Some(Way::Warmed { by, start, .. }) => start(*by, &mut c),
                        Some(Way::Program(at)) if asked(at) => run_asked(&mut c, at),
                        _ => run(&mut c),
                    });
                    alive.push(counts.said());
                    // The runs this step made, after the earlier steps':
                    // two runs in one millisecond still line up the same
                    // on both sides.
                    for f in run_folders(&home) {
                        if !order.contains(&f) {
                            order.push(f);
                        }
                    }
                }
                Side {
                    outs,
                    tree: tree(&work),
                    journals: journals(&home, &order),
                    engines: engines(&home, &order),
                    alive,
                }
            };
            let Side {
                outs: a,
                tree: ta,
                journals: ja,
                engines: ea,
                ..
            } = side(None);
            if !controlled.contains(mode) {
                controlled.push(mode.clone());
                let Side {
                    outs: a2,
                    tree: ta2,
                    journals: ja2,
                    ..
                } = side(None);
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
            // What the bytecode had and left, which the stage b program is.
            let mut by_bytecode: Option<Vec<Option<alive::Alive>>> = None;
            for (stage, other) in &ways {
                let warmed = matches!(other, Way::Warmed { .. });
                let name = match *stage {
                    "a" => name.clone(),
                    _ if warmed => format!("{name} {stage}"),
                    _ => format!("{name} stage {stage}"),
                };
                let Side {
                    outs: b,
                    tree: tb,
                    journals: jb,
                    engines: eb,
                    alive,
                } = side(Some(other));
                // A program shows its check's warnings when it is compiled,
                // so the interpreter's are left out for it. A warmed run is
                // `cig run`: it says them on every start, as the
                // interpreter does, and they are compared.
                let (ca, cb) = (canon(&a, !warmed, json), canon(&b, false, json));
                let mut same = ca == cb && ta == tb && ja == jb;
                // Each record names the engine that ran it, and each side
                // has one right answer: `cig run` here and a stage a
                // program run on the tree-walker, a stage b or c program
                // on the VM, and a warmed run on the VM wherever the
                // lowering takes the script (`warm` kept its module). (The
                // value is left out of the records compared above: it is
                // the one field that differs by design.)
                let want = match *stage {
                    "a" => "tree",
                    _ if warmed && !lowered => "tree",
                    _ => "vm",
                };
                let who = if warmed {
                    "warmed:     "
                } else {
                    "program:    "
                };
                let engines_right = ea.iter().all(|e| e == "tree") && eb.iter().all(|e| e == want);
                same &= engines_right;
                if *stage == "b" {
                    by_bytecode = Some(alive.clone());
                }
                let of_the_bytecode = by_bytecode.iter().flatten().filter(|_| want == "vm");
                let each = alive.iter().zip(of_the_bytecode);
                let kept: Vec<String> = each
                    .filter_map(|(its, bytecode)| alive::wrong(*its, *bytecode, pace))
                    .collect();
                same &= kept.is_empty();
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
                            s += &format!("interpreter: {x:#?}\n{who} {y:#?}\n");
                        }
                    }
                    if ta != tb {
                        s += &format!("files differ:\ninterpreter: {ta}\n{who} {tb}\n");
                    }
                    if ja != jb {
                        s += &format!(
                            "journals differ:\ninterpreter:\n{ja}\n{}\n{jb}\n",
                            who.trim_end()
                        );
                    }
                    if !engines_right {
                        s += &format!(
                            "the records name the wrong engine: the interpreter's say {ea:?} (tree is right), the other side's {eb:?} ({want} is right)\n"
                        );
                    }
                    for why in &kept {
                        s += &format!("{why}\n");
                    }
                    if s.is_empty() {
                        s = "stdout differs from the .out file".to_string();
                    }
                    s
                });
            }
            the_back_ends_ran_the_same(tally, &name, &made_by, &native.borrow());
            native.borrow_mut().clear();
        }
    }
    tally.typed_loaded += usize::from(case.script.contains("typed") && loaded.get());
    if !planned.is_empty() {
        let closed_builds = closing.borrow().len();
        let closes = Profiled {
            closed_builds,
            closing: usize::from(closed_builds > 0),
            ..Profiled::default()
        };
        tally.profiled.add(closes);
        if !generated(case) {
            tally.profiled_own.add(closes);
        }
    }
    // A nested program has no sweep of its own unless every budget is asked
    // for: what machine code does in one between two `steps` counts none, and
    // the other programs hold where a budget stops one.
    let swept = match std::env::var("DIFF_BUDGETS").as_deref() {
        Ok("0") => false,
        Ok("all" | "only") => true,
        _ => !nested::is_one(case),
    };
    if swept {
        // What the interpreter says at each budget. It's the same for every way.
        let reference = RefCell::new(BTreeMap::new());
        // A stage a program is the tree-walker, and so is a warmed run of a
        // script the lowering does not take: neither has a sweep.
        for (stage, other) in ways
            .iter()
            .filter(|(stage, way)| *stage != "a" && (!matches!(way, Way::Warmed { .. }) || lowered))
        {
            the_step_budget_stops_on_the_same_line(
                tools, case, stage, other, &reference, &lay_out, &env, tally,
            );
        }
    }
    if let (true, false, Some(each)) = (lowered, only_budgets, late::asked()) {
        let sandbox = Sandbox {
            lay_out: &lay_out,
            env: &env,
        };
        late::native_code_comes_at_any_step(
            tools,
            case,
            &sandbox,
            sb.path(),
            &script_name,
            each,
            tally,
        );
    }
    for (by, said) in back_ends.iter().zip(&said) {
        let Some(said) = said else { continue };
        let runs = seen[by.nth].borrow();
        the_warmed_runs_ran_native_code(tally, case, said, &runs, way, by);
        if by.nth > 0 {
            let first = seen[0].borrow();
            let apart = first
                .iter()
                .zip(runs.iter())
                .find(|(a, b)| (&a.what, &a.lines) != (&b.what, &b.lines));
            report(
                tally,
                &format!(
                    "{} {}: as much native code",
                    case.script,
                    by.stage("warmed")
                ),
                apart.is_none() && first.len() == runs.len(),
                || match apart {
                    Some((a, b)) => format!(
                        "cig {}: {:?}\ncig {}: {:?}",
                        a.what, a.lines, b.what, b.lines
                    ),
                    None => format!("{} runs and {}", first.len(), runs.len()),
                },
            );
        }
    }
}

/// What the steps of a run did, one after the other in one work tree.
struct Side {
    outs: Vec<Outcome>,
    /// The work tree after them, the journals of their runs, and the engine
    /// each run's record names.
    tree: String,
    journals: String,
    engines: Vec<String>,
    /// How many values each had and left behind, where that is counted.
    alive: Vec<Option<alive::Alive>>,
}

/// The other side of a row: what is held to the reference's `cig run`.
enum Way<'a> {
    /// A program the compiler made of the script.
    Program(&'a Path),
    /// `cig run` on its default engine in the home `cig cherry warm` left
    /// (`DIFF_WARMED`): `fresh` lays the work tree out and puts that home
    /// back, `start` runs a command there and keeps what it wrote to the
    /// stats file.
    Warmed {
        /// The back end it was warmed with, by its place in the list.
        by: usize,
        fresh: &'a dyn Fn(usize),
        start: &'a dyn Fn(usize, &mut Command) -> Outcome,
    },
}

/// Where a program loads native code, so `--stage c` is not refused:
/// Linux and macOS on x86-64 and aarch64, and Windows on x86-64
/// (`native_arch` in `src/build.rs`).
const NATIVE_HERE: bool = cfg!(any(
    all(
        any(target_os = "linux", target_os = "macos"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_arch = "x86_64", windows)
));

/// A program file holds 64 MB of machine code. The largest script here has 11 of it with a body for
/// every function, and what `every-audited` holds to the memory makes that 61 on x86-64 and more
/// than 64 on aarch64. What the generator knows, and so what is audited, is the same for both.
fn is_too_large(script: &str, mode: &str) -> bool {
    cfg!(target_arch = "aarch64")
        && mode == "every-audited"
        && script == "tests/corpus/cig-orchestrator/orchestrate.cig"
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
            "every" if profiled::audits() => {
                ("every-audited", "c (a body for every function, audited)")
            }
            "every" => ("every", "c (a body for every function)"),
            "loops" if profiled::audits() => ("loops-audited", "c (the plan's bodies, audited)"),
            "loops" => ("loops", "c (the plan's bodies)"),
            "every-promoted" => (
                "every-promoted",
                "c (every body, one instruction at a time)",
            ),
            "every-frame" => ("every-frame", "c (every body on the frame)"),
            "every-checked" => ("every-checked", "c (every body checked)"),
            "held-late" => ("every-held-late", "c (every body, held late)"),
            "held-early" => ("every-held-early", "c (every body, held early)"),
            "none" => ("none", "c (no body)"),
            other => {
                panic!(
                    "DIFF_BODIES names `{other}`: every, every-promoted, every-frame, \
                     every-checked, held-late, held-early, loops or none"
                )
            }
        })
        .collect()
}

/// `DIFF_PROFILE` on this machine ([`profiled::sides`]), read once.
fn profiled_sides() -> Vec<profiled::Side> {
    static SIDES: std::sync::OnceLock<Vec<profiled::Side>> = std::sync::OnceLock::new();
    SIDES
        .get_or_init(|| profiled::sides(native_loads_here(), as_cigar()))
        .clone()
}

/// How a case's commands are run: `lay_out` makes its work tree and
/// empties its home, and `env` gives a command the case's folder and
/// environment.
struct Sandbox<'a> {
    lay_out: &'a dyn Fn(),
    env: &'a dyn Fn(&mut Command),
}

/// A case's builds from a profile: what the profiles did to the code,
/// and each side's program.
struct FromProfiles {
    /// Lines for the log, before the case's rows: the seed of a build
    /// with some functions left out, and what it left out.
    said: Vec<String>,
    counts: Profiled,
    /// What each is called in a row, and where it is.
    programs: Vec<(&'static str, PathBuf)>,
}

/// The profile a case's own runs record: `cig __feedback --profile`, once
/// for every step of every run in every mode, in a work tree laid out
/// afresh for each run and mode as the reference's is, with the mode's
/// flags and the step's arguments. A step that lights a chain is run as
/// the reference runs it, so that the steps after it find what it left,
/// and records nothing: `cig light` has no recording. The records are
/// joined, a site's sets by OR, as profiles of one module join
/// (`Profile::merge`). `None` when no step of the case can be recorded, or a run
/// asked for more memory than there is.
///
/// `Err` when a run that was asked for a profile left none that reads,
/// with what the run said.
fn the_profile_of(
    tools: &Tools,
    case: &Case,
    script_name: &str,
    at: &Path,
    sandbox: &Sandbox,
) -> Result<Option<cig_native::profile::Profile>, String> {
    use cig_native::profile::Profile;
    let (lay_out, env) = (sandbox.lay_out, sandbox.env);
    let mut whole: Option<Profile> = None;
    for r in &case.runs {
        for mode in &r.modes {
            lay_out();
            for step in &r.steps {
                let mut c = Command::new(&tools.cig);
                env(&mut c);
                match &step.light {
                    Some(chain) => {
                        c.arg("light").args(mode_flags(mode));
                        c.arg(script_name).arg(chain);
                    }
                    None => {
                        let _ = std::fs::remove_file(at);
                        c.arg("__feedback").arg("--profile").arg(at);
                        c.args(mode_flags(mode)).arg(script_name);
                    }
                }
                c.arg("--").args(&step.args);
                let out = run(&mut c);
                if step.light.is_some() {
                    continue;
                }
                let asked = format!(
                    "cig __feedback --profile {mode} {script_name} -- {:?}",
                    step.args
                );
                let bytes = match std::fs::read(at) {
                    Ok(bytes) => bytes,
                    // A generated program may double a text in each turn of a loop. No machine
                    // has the memory for that, and there is no run to compare with.
                    Err(_) if out.stderr.contains("memory allocation of") => return Ok(None),
                    Err(e) => return Err(format!("{asked} left no profile ({e}): {out:?}")),
                };
                let one = Profile::from_bytes(&bytes).map_err(|refused| {
                    format!("{asked} left a profile that does not read: {refused}")
                })?;
                match &mut whole {
                    None => whole = Some(one),
                    Some(whole) => whole.merge(&one).map_err(|why| {
                        format!(
                            "{asked} left a profile that does not join the run before it: {why}"
                        )
                    })?,
                }
            }
        }
    }
    let _ = std::fs::remove_file(at);
    Ok(whole)
}

/// The programs `DIFF_PROFILE` asks for, of one case and by one back end: for
/// each side, the stage c program whose bodies `cig-cherry` compiled from that
/// side's profile, with what the profiles did to the code. `None` when no run
/// of the case can be recorded.
///
/// 1. The case's runs record a profile ([`the_profile_of`]).
/// 2. The script is lowered here as `cig run` lowers it (under the name
///    `""`, at the default level): the module the profile names.
/// 3. `cig-cherry bodies --rule every` is handed that module, alone and
///    then with each side's profile after it. It refuses a profile of
///    another module with both hashes in its line, so a lowering here
///    that is not `cig`'s own fails the row and says so.
/// 4. Each answer is put into a stage c program beside that module
///    ([`profiled::program_with`]).
///
/// The side `each` makes several: the generator says which registers the
/// bodies hold on a guess from the recorded profile
/// (`cig_codegen::held_guesses`), and each of a sample of them
/// ([`profiled::sample`]) gets a build from the profile made to lie
/// about that one ([`profiled::lying_about`]).
fn the_builds_from_a_profile(
    (tools, back_end): (&Tools, &BackEnd),
    case: &Case,
    (script_name, source): (&str, &str),
    (prog_b, prog_at): (&Path, &dyn Fn(&str) -> PathBuf),
    profile_at: &Path,
    sandbox: &Sandbox,
    sides: &[profiled::Side],
) -> Result<Option<FromProfiles>, String> {
    let cherry = profiled::Compiler {
        cherry: &tools.cherry,
        back_end: back_end.name,
    };
    let Some(seen) = the_profile_of(tools, case, script_name, profile_at, sandbox)? else {
        return Ok(None);
    };
    let program = cigscript::syntax::parse(source)
        .map_err(|d| format!("the script does not parse here: {}", d.message))?;
    let module = cigscript::lower::module_bytes(&program, "")
        .map_err(|why| format!("the script is not lowered here: {why}"))?;
    let parsed = cigscript::cig_bytecode::parse_module(&module)
        .map_err(|e| format!("the module lowered here does not read: {e}"))?;
    let plain = profiled::bodies(&cherry, &module, None)?;
    let mut counts = Profiled {
        recorded: 1,
        ..Profiled::default()
    };
    let mut built = Vec::new();
    // The section from the recorded profile, made once: the side `seen`
    // is it, and the side `each` holds its builds to it.
    let mut from_seen: Option<Vec<u8>> = None;
    let truthful = |from_seen: &mut Option<Vec<u8>>| -> Result<Vec<u8>, String> {
        if from_seen.is_none() {
            *from_seen = Some(profiled::bodies(&cherry, &module, Some(&seen))?);
        }
        Ok(from_seen.clone().unwrap_or_default())
    };
    let mut said = Vec::new();
    for side in sides {
        if *side == profiled::Side::SomeLeft {
            // The plan's own build, typed entries and bodies, with a
            // seeded half of what the rule would weigh left out. The
            // seed is the script's name's, and the answer is drawn
            // again in each round of the generator's judging.
            let seed = profiled::seed_of(&case.script);
            let made = profiled::leaving_some_out(source, &seen, &|round, func| {
                profiled::left_out(seed, round, func)
            })?;
            if made.module != module {
                return Err(
                    "the generator's way in lowered the script to another module than the one the profile names"
                        .to_string(),
                );
            }
            let plan = profiled::the_plans(source, &seen)?;
            let told: Vec<String> = made
                .told
                .iter()
                .map(|(round, func)| format!("fn{func} in round {round}"))
                .collect();
            // A build that leaves out what the plan would keep is not
            // the plan's, and one that leaves nothing out is, byte for
            // byte.
            if made.told.is_empty() != (made.section == plan) {
                return Err(format!(
                    "the build with some functions left out (seed {seed:#018x}) left out [{}] and {} the plan's build byte for byte",
                    told.join(", "),
                    if made.section == plan { "is" } else { "is not" }
                ));
            }
            if !made.told.is_empty() {
                counts.some_left += 1;
                counts.some_mixed += usize::from(!made.kept.is_empty());
                said.push(format!(
                    "left out   {} (DIFF_PROFILE=some, seed {seed:#018x}): {}; in the build: {:?}",
                    case.script,
                    told.join(", "),
                    made.kept
                ));
            }
            // The program that runs is made by an analysis that lies as well: what
            // it says of a value is a guess, and nothing may rest on one.
            let made = cig_codegen::misled(seed, || {
                profiled::leaving_some_out(source, &seen, &|round, func| {
                    profiled::left_out(seed, round, func)
                })
            })?;
            // With nothing in it the build is the stage b program again.
            if made.section.is_empty() {
                continue;
            }
            counts.some_builds += 1;
            let (stage, folder) = profiled::SOME;
            let to = prog_at(folder);
            profiled::program_with(prog_b, &module, &made.section, &to)?;
            built.push((stage, to));
            continue;
        }
        if *side == profiled::Side::Each {
            let guesses = cig_codegen::held_guesses(&parsed, &seen);
            let recorded = truthful(&mut from_seen)?;
            counts.guesses += guesses.len();
            let mut differs = false;
            for (nth, at) in profiled::sample(guesses.len()).into_iter().enumerate() {
                let lie = profiled::lying_about(&seen, &guesses[at]);
                let section = profiled::bodies(&cherry, &module, Some(&lie))?;
                // The same bodies and resume points as from no profile.
                profiled::changed_code_alone((&module, &lie), &plain, &section)?;
                // Counted only where the generator holds the register
                // as the lie says: a lie that made it drop the guess
                // changes the code too, and holds nothing that fails.
                differs |=
                    section != recorded && profiled::holds_the_lie(&parsed, &lie, &guesses[at]);
                counts.turns += 1;
                let (stage, folder) = profiled::EACH[nth];
                let to = prog_at(folder);
                profiled::program_with(prog_b, &module, &section, &to)?;
                built.push((stage, to));
            }
            counts.held += usize::from(differs);
            continue;
        }
        if *side == profiled::Side::Marks {
            // The recorded profile with marks: no build has the same
            // bodies and resume points as the build from no profile (a
            // region that is the interpreter's has no way in), so
            // these are held to the reference's answers and to nothing
            // else. A build the plan gives no body is not made.
            let recorded = truthful(&mut from_seen)?;
            for (nth, (stage, folder, rule, lost)) in profiled::MARKS.into_iter().enumerate() {
                let (marked, marks) = profiled::marking(&seen, &parsed, lost);
                let section = profiled::bodies_by(&cherry, &module, Some(&marked), rule)?;
                if nth == 0 {
                    counts.marks += marks;
                    counts.marked += usize::from(section != recorded);
                }
                if section.is_empty() {
                    continue;
                }
                counts.marked_builds += 1;
                let to = prog_at(folder);
                profiled::program_with(prog_b, &module, &section, &to)?;
                built.push((stage, to));
            }
            continue;
        }
        if *side == profiled::Side::Plan {
            // The same lies, with the bodies the plan makes: a build
            // where the plan gives no function a body is the stage b
            // program again, and is not made.
            let guesses = cig_codegen::held_guesses(&parsed, &seen);
            let recorded = profiled::bodies_by(&cherry, &module, Some(&seen), "loops")?;
            let mut holds = false;
            for (nth, at) in profiled::sample(guesses.len()).into_iter().enumerate() {
                let lie = profiled::lying_about(&seen, &guesses[at]);
                let section = profiled::bodies_by(&cherry, &module, Some(&lie), "loops")?;
                if section.is_empty() {
                    continue;
                }
                holds |= section != recorded
                    && profiled::runs_a_site_native(&parsed, &lie, &guesses[at], &section)?
                    && profiled::holds_the_lie(&parsed, &lie, &guesses[at]);
                counts.plan_builds += 1;
                let (stage, folder) = profiled::PLAN[nth];
                let to = prog_at(folder);
                profiled::program_with(prog_b, &module, &section, &to)?;
                built.push((stage, to));
            }
            counts.planned += usize::from(holds);
            continue;
        }
        let lying;
        let (from, section) = match side {
            profiled::Side::Seen => (&seen, truthful(&mut from_seen)?),
            profiled::Side::Part => {
                lying = profiled::of_a_part(&seen, profiled::seed_of(&case.script));
                (&lying, profiled::bodies(&cherry, &module, Some(&lying))?)
            }
            _ => {
                lying = profiled::lying(&seen, &parsed);
                (&lying, profiled::bodies(&cherry, &module, Some(&lying))?)
            }
        };
        let changed = profiled::changed_code_alone((&module, from), &plain, &section)?;
        let changed = usize::from(changed);
        match side {
            profiled::Side::Seen => {
                counts.guessed += changed;
                let calls = |rule| profiled::in_place(&parsed, &seen, rule);
                counts.in_place = calls(cig_native::Rule::Every);
                counts.in_place_by_plan = calls(cig_native::Rule::Loops);
                counts.with_calls = usize::from(counts.in_place > 0);
                counts.with_calls_by_plan = usize::from(counts.in_place_by_plan > 0);
            }
            profiled::Side::Part => {
                counts.of_a_part += usize::from(section != truthful(&mut from_seen)?);
            }
            _ => counts.lied += changed,
        }
        let to = prog_at(side.folder());
        profiled::program_with(prog_b, &module, &section, &to)?;
        built.push((side.stage(), to));
    }
    Ok(Some(FromProfiles {
        said,
        counts,
        programs: built,
    }))
}

/// cig-compile#31: `--max-steps` stops the stage b program, and the
/// stage c program, on the step, the line and the code the interpreter
/// stops on, for the case's first
/// one-step real run. Every budget from 1 to the run's total and one past
/// it when the total is at most 100 steps (or with DIFF_BUDGETS=all);
/// past that the first 50, fifty more spread over the rest, and the last
/// 10. DIFF_BUDGETS=0 leaves the sweep out; DIFF_BUDGETS=only runs the
/// sweep alone, without the modes. `reference` has what the interpreter said
/// at the budgets that were asked for so far.
#[allow(clippy::too_many_arguments)]
fn the_step_budget_stops_on_the_same_line(
    tools: &Tools,
    case: &Case,
    stage: &str,
    other: &Way,
    reference: &RefCell<BTreeMap<u64, Outcome>>,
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
    // The reference's side, or the other's: a program takes the budget as
    // its own flag, a warmed run is `cig run` with it, as the reference is.
    let side = |others: bool, max: u64| -> Outcome {
        let program = match other {
            Way::Program(prog) if others => Some(*prog),
            _ => None,
        };
        let warmed = match other {
            Way::Warmed { by, fresh, start } if others => Some((*by, fresh, start)),
            _ => None,
        };
        match warmed {
            Some((by, fresh, _)) => fresh(by),
            None => lay_out(),
        }
        let mut c = match program {
            Some(prog) => Command::new(prog),
            None => Command::new(&tools.cig),
        };
        env(&mut c);
        if program.is_none() {
            c.arg("run");
        }
        c.args(["--max-steps", &max.to_string()]);
        if program.is_none() {
            c.arg(&script_name);
        }
        c.arg("--").args(&step.args);
        match warmed {
            Some((by, _, start)) => start(by, &mut c),
            None => run(&mut c),
        }
    };
    let interpreted = |max: u64| -> Outcome {
        let known = reference.borrow().get(&max).cloned();
        known.unwrap_or_else(|| {
            let said = side(false, max);
            // There may be a hundred of them: a long one is asked for again.
            if said.stdout.len() < 1 << 18 {
                reference.borrow_mut().insert(max, said.clone());
            }
            said
        })
    };
    // As in the modes: a program has shown its check's warnings when it
    // was compiled, a warmed run says them as the reference does.
    let warned_at_build = matches!(other, Way::Program(_));
    let stopped = |o: &Outcome| o.stderr.contains("E515");
    // The run's total: the least budget the reference does not stop at.
    let mut hi = 64u64;
    while stopped(&interpreted(hi)) {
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
        if stopped(&interpreted(mid)) {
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
        let a = interpreted(max);
        let b = side(true, max);
        if canon(std::slice::from_ref(&a), warned_at_build, false)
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
            match stage {
                "b" => String::new(),
                _ if matches!(other, Way::Warmed { .. }) => format!(" {stage}"),
                _ => format!(" stage {stage}"),
            },
            budgets.len()
        ),
        differ.is_none(),
        || {
            let (max, a, b) = differ.clone().unwrap();
            format!(
                "--max-steps {max}:
interpreter: {a:#?}
{}     {b:#?}",
                if warned_at_build {
                    "program:"
                } else {
                    "warmed: "
                }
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
    case_of: MakeCase,
    tally: &Tally,
) -> Vec<String> {
    let mut k = stmts.len();
    while k > 0 {
        k -= 1;
        let mut candidate = stmts.clone();
        candidate.remove(k);
        let mut t = tally.beside();
        run_case(
            tools,
            src,
            &random_program(case_of, seed, &candidate),
            &mut t,
        );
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
/// `tree`, `vm`, [`STARTED_OVER`] for a run that was on both, or what the
/// record holds when it is none of them.
fn engines(home: &Path, order: &[String]) -> Vec<String> {
    order
        .iter()
        .filter_map(|name| {
            std::fs::read_to_string(home.join("runs").join(name).join("run.json")).ok()
        })
        .filter_map(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .map(|record| {
            let ran = &record["engine"];
            match (ran["engine"].as_str(), ran["started_over"].is_null()) {
                (Some(engine), true) => engine.to_string(),
                (Some(engine), false) => format!("tree, then {engine}"),
                (None, _) => ran.to_string(),
            }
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
        // Which file it is that a rollback takes home it says by the number
        // the file system has for it. Whose moves they are is compared.
        if let Some(files) = v.get_mut("moved").and_then(|v| v.as_object_mut()) {
            files.values_mut().for_each(|n| *n = "<number>".into());
        }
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

/// Whether a script's kept native code loads on this machine, which is
/// what a warmed run uses: wherever a compiled program's does
/// ([`NATIVE_HERE`]), since cig keeps and loads native code on macOS and
/// on Windows (cig-script's decision 0024). The two were apart while cig
/// kept a script's native code on Linux alone.
fn native_loads_here() -> bool {
    NATIVE_HERE
}

/// Whether this cig starts a compiler by itself on this system, for a
/// script that is left alone (cig-script's decision 0009): asked of cig.
///
/// On Linux it does, and the suite's own check holds it to every way
/// there is to that ([`knows_a_script_that_warms_itself`]). On macOS and
/// Windows it came later than the native code a typed `cig cherry warm`
/// keeps, in a cig of its own for each. So there the suite's own hot
/// script is left alone for its five runs, as any is, and the answer is
/// whether one of them started the process that asks a compiler
/// (`CIG_INTERNAL_WARM_LOG`). A cig that starts none has nothing to hold
/// in these rows; one that starts it is held to all of them from then on.
fn warms_itself_here(tools: &Tools) -> bool {
    if cfg!(target_os = "linux") {
        return true;
    }
    let sb = tempfile::tempdir().expect("tempdir");
    let (_, runs, _, _) = runs_left_alone(tools, sb.path(), "hot.cig", OWN_HOT, false);
    runs.iter().any(|run| !run.warm_log.is_empty())
}

/// `DIFF_WARMED`: whether each script is also run warmed, and how.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WarmedWay {
    /// Left out: `0`, a machine native code does not load on, or unset
    /// under `DIFF_AS`.
    Out,
    /// Beside the programs: unset or `1`.
    Beside,
    /// Alone: the programs are built and none is run.
    Only,
    /// Beside the programs, its runs told to load nothing (`CIG_NATIVE=0`).
    OffNative,
    /// The scripts left to warm themselves, and nothing else: `self`.
    SelfOnly,
}

/// What `DIFF_WARMED` asks for on this machine. A word it does not know
/// stops the suite, and so does a word that needs native code where none
/// loads: neither may pass for a run of the way.
fn warmed_way() -> WarmedWay {
    static WAY: std::sync::OnceLock<WarmedWay> = std::sync::OnceLock::new();
    *WAY.get_or_init(|| {
        let here = native_loads_here();
        let asked = std::env::var("DIFF_WARMED").ok();
        let needs_native = |way: WarmedWay, word: &str| {
            assert!(
                here,
                "DIFF_WARMED is `{word}`, and native code does not load on this machine: the warmed way runs on Linux and macOS, on x86-64 and aarch64, and on Windows on x86-64"
            );
            way
        };
        match asked.as_deref().map(str::trim) {
            None if here && !as_cigar() => WarmedWay::Beside,
            None | Some("0") => WarmedWay::Out,
            Some("1") if here => WarmedWay::Beside,
            Some("1") => WarmedWay::Out,
            Some("only") => needs_native(WarmedWay::Only, "only"),
            Some("off-native") => needs_native(WarmedWay::OffNative, "off-native"),
            Some("self") => needs_native(WarmedWay::SelfOnly, "self"),
            Some(other) => panic!("DIFF_WARMED is `{other}`: 0, 1, only, off-native or self"),
        }
    })
}

/// A command of the warmed way: `cig` as a user starts it. The suite's
/// `CIG_ENGINE=tree` is the reference's, so it goes, and the engine is
/// cig's default. `auto_lower` is off, so that no run leaves a lowering
/// to a child the suite would not wait for: a module is kept by `cig
/// cherry warm` or not at all.
fn as_a_user_runs_it(c: &mut Command, case: &Case) {
    if !case.env.contains_key("CIG_ENGINE") {
        c.env_remove("CIG_ENGINE");
    }
    c.env("CIG_AUTO_LOWER", "off");
}

/// What `cig cherry warm` said of a script.
#[derive(Clone, Debug, PartialEq)]
enum Said {
    /// `warmed <script>: <n> functions, <bytes> bytes of native code`.
    Warmed { functions: u64, bytes: u64 },
    /// `nothing to warm in <script>: <why>`.
    Nothing(String),
}

/// What a `cig cherry warm` that exited 0 said on standard output, in its
/// one line. `Err` says what it did instead, for a sentence that starts
/// `cig cherry warm`.
fn what_warm_said(script: &str, out: &Outcome) -> Result<Said, String> {
    if out.code != Some(0) {
        return Err("did not exit 0".to_string());
    }
    let line = out.stdout.replace("\r\n", "\n");
    let line = line.strip_suffix('\n').unwrap_or(&line);
    if let Some(why) = line.strip_prefix(&format!("nothing to warm in {script}: ")) {
        if !why.contains('\n') {
            return Ok(Said::Nothing(why.to_string()));
        }
    }
    let counts = line
        .strip_prefix(&format!("warmed {script}: "))
        .and_then(|rest| rest.strip_suffix(" of native code"))
        .and_then(|rest| rest.split_once(", "))
        .and_then(|(functions, bytes)| {
            Some((counted(functions, "function")?, counted(bytes, "byte")?))
        });
    match counts {
        Some((functions, bytes)) => Ok(Said::Warmed { functions, bytes }),
        None => Err(
            "exited 0 and said neither `warmed <script>: <n> functions, <bytes> bytes of native code` nor `nothing to warm in <script>: <why>`"
                .to_string(),
        ),
    }
}

/// The number in `<n> <one>s`, or in `<n> <one>`.
fn counted(text: &str, one: &str) -> Option<u64> {
    let (n, word) = text.split_once(' ')?;
    (word == one || word.strip_suffix('s') == Some(one))
        .then(|| n.parse().ok())
        .flatten()
}

/// Whether a run took its native code, from the line it appended to the
/// file `CIG_INTERNAL_NATIVE_STATS` names.
fn says_it_loaded(line: &str) -> bool {
    line.split_whitespace().any(|field| field == "loaded=yes")
}

/// How many resume points a run closed, from a line it appended to the
/// file `CIG_INTERNAL_NATIVE_STATS` names (`closed=<n>`, its last field;
/// cig-script #342): `None` for a line that has none.
fn closed_in(line: &str) -> Option<u64> {
    line.split_whitespace()
        .find_map(|field| field.strip_prefix("closed="))
        .and_then(|n| n.parse().ok())
}

/// The line a run that found native code for its script appends to the
/// file `CIG_INTERNAL_NATIVE_STATS` names when it ends:
/// `attached=<bodies> loaded=<yes|no> entered=<functions> steps=<n>
/// refused=<functions> entries=<rows> unit=<yes|no|refused>
/// closed=<points>`, the last the resume points the give-up rule closed
/// ([`closed_in`] reads it; a compiled program that loaded native code
/// writes the same line). The entry
/// `warm` kept holds `attached` bodies (a planned loop's code, entered
/// where its function is on top) and `entries` typed entries (a function
/// compiled whole for a row of argument types), whose code is one unit.
/// A run builds nothing of an entry before it needs it: a body the first
/// time its function is on top, the unit the first time a call finds a
/// typed entry for the types of its arguments.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NativeLine {
    /// The bodies in the entry.
    attached: u64,
    /// The run took the entry's native code.
    loaded: bool,
    /// The steps the bodies counted. A function called through a typed
    /// entry runs whole there, its loops included, and counts none here.
    steps: u64,
    /// The functions whose body was asked for and not used.
    refused: u64,
    /// What came of the typed entries' unit.
    unit: Unit,
    /// The functions the run's trials gave up.
    given_up: u64,
    /// The builds that came while it ran, where that's more than one, which it says
    /// then alone; else 0.
    builds: u64,
    /// How often all of its machine code was off at once.
    offs: u64,
}

/// `unit` in a stats line.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    /// `yes`: a call found a typed entry for the types of its arguments
    /// and the unit was loaded for it.
    Ran,
    /// `no`: no call got that far.
    NotAsked,
    /// `refused`: such a call came and the unit did not load.
    Refused,
}

/// A stats line, read by its names. `None` for a line that lacks one of
/// the seven or gives one a value that is not its kind.
fn native_line(line: &str) -> Option<NativeLine> {
    let (mut attached, mut loaded, mut entered, mut steps) = (None, None, None, None);
    let (mut refused, mut entries, mut unit) = (None, None, None);
    let (mut given_up, mut builds, mut offs) = (0, 0, 0);
    for word in line.split_whitespace() {
        let (name, value) = word.split_once('=')?;
        match name {
            "attached" => attached = Some(value.parse::<u64>().ok()?),
            "loaded" => {
                loaded = Some(match value {
                    "yes" => true,
                    "no" => false,
                    _ => return None,
                })
            }
            "entered" => entered = Some(value.parse::<u64>().ok()?),
            "steps" => steps = Some(value.parse::<u64>().ok()?),
            "refused" => refused = Some(value.parse::<u64>().ok()?),
            "entries" => entries = Some(value.parse::<u64>().ok()?),
            "given_up" => given_up = value.parse::<u64>().ok()?,
            "builds" => builds = value.parse::<u64>().ok()?,
            "off" => offs = value.parse::<u64>().ok()?,
            "unit" => {
                unit = Some(match value {
                    "yes" => Unit::Ran,
                    "no" => Unit::NotAsked,
                    "refused" => Unit::Refused,
                    _ => return None,
                })
            }
            _ => {}
        }
    }
    entered?;
    entries?;
    Some(NativeLine {
        attached: attached?,
        loaded: loaded?,
        steps: steps?,
        refused: refused?,
        unit: unit?,
        given_up,
        builds,
        offs,
    })
}

/// One run the warmed way made of a script.
struct WarmedRun {
    /// The run's arguments, for a row's detail.
    what: String,
    /// It ran without a step budget of the suite's (`--max-steps`).
    plain: bool,
    /// What it wrote to the file `CIG_INTERNAL_NATIVE_STATS` named.
    lines: Vec<String>,
}

impl WarmedRun {
    /// Its stats line, when it wrote exactly one and the suite reads it.
    fn line(&self) -> Option<NativeLine> {
        match self.lines.as_slice() {
            [one] => native_line(one),
            _ => None,
        }
    }
}

/// What is wrong with what a run of a script `warm` warmed wrote to its
/// stats file, or `None`. Four things are: no one line the suite reads; a
/// body that was asked for and not used; a typed entry a call found whose
/// unit did not load; and an entry with bodies of which the run loaded
/// nothing.
///
/// A line that says nothing was loaded of an entry with no body is not
/// one of them: the entry holds typed entries alone, and the run made no
/// call one could take (it ended first, on a step budget or an error, or
/// it calls with other types).
fn wrong_with_a_warmed_run(lines: &[String]) -> Option<String> {
    let line = match lines {
        [] => return Some("it wrote no stats line".to_string()),
        [one] => match native_line(one) {
            Some(line) => line,
            None => return Some("it wrote a line the suite does not read".to_string()),
        },
        many => return Some(format!("it wrote {} stats lines", many.len())),
    };
    if line.refused > 0 {
        return Some(format!(
            "{} of its functions asked for a body that was not used (refused)",
            line.refused
        ));
    }
    if line.unit == Unit::Refused {
        return Some(
            "a call found a typed entry and the entries' code did not load (unit=refused)"
                .to_string(),
        );
    }
    if line.attached > 0 && !line.loaded {
        return Some(format!(
            "the entry has bodies (attached={}) and the run loaded nothing (loaded=no)",
            line.attached
        ));
    }
    None
}

/// The lines of what `cig cherry warm --verbose` wrote on standard error
/// that say the script's typed entries were not kept: `this cig-cherry
/// has no typed entries: kept its loops alone`, and `cig-cherry lowered
/// <script> to another module: kept its loops alone`.
fn kept_its_loops_alone(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter(|line| line.trim_end().ends_with(": kept its loops alone"))
        .collect()
}

/// `no_warmed_script_fell_back_to_its_loops_alone`, the row of a script
/// `warm` warmed: `warm` did not say, under `--verbose`, that it kept the
/// script's loops alone. It says so when the compiler has no typed
/// entries to give, and when the compiler lowered the script to another
/// module than the one cig keeps for it; either way the entry holds no
/// typed entry, every warmed run is right on its bytecode and its loops,
/// and no other row of the script can tell. A script with nothing to
/// warm gets the row only when `warm` said it.
fn no_warmed_script_fell_back_to_its_loops_alone(
    tally: &mut Tally,
    case: &Case,
    said: &Said,
    warm: &Outcome,
) {
    let alone = kept_its_loops_alone(&warm.stderr);
    if alone.is_empty() && matches!(said, Said::Nothing(_)) {
        return;
    }
    report(
        tally,
        &format!(
            "{} no_warmed_script_fell_back_to_its_loops_alone",
            case.script
        ),
        alone.is_empty(),
        || {
            format!(
                "cig cherry warm --verbose said it kept none of the script's typed entries:\n  {}\ncig cherry warm: {warm:?}",
                alone.join("\n  ")
            )
        },
    );
}

/// Whether a case is a generated program (`DIFF_RANDOM`,
/// `DIFF_TYPED_RANDOM`, `DIFF_NESTED_RANDOM`, `DIFF_CALLED_RANDOM`,
/// `DIFF_PLACED_RANDOM`, `DIFF_THROUGH_RANDOM`, `DIFF_SHARED_RANDOM`,
/// `DIFF_OBJECTS_RANDOM`, `DIFF_FIELDS_RANDOM`, `DIFF_BUILTINS_RANDOM`,
/// `DIFF_HELD_RANDOM`, `DIFF_LARGE_RANDOM`, `DIFF_LENDERS_RANDOM`,
/// `DIFF_GRIDS_RANDOM`, `DIFF_TREES_RANDOM`, `DIFF_TURNING_RANDOM`, `DIFF_MIXED_RANDOM`,
/// `DIFF_WRAPPED_RANDOM`, `DIFF_OUTLIVES_RANDOM`, `DIFF_GAINING_RANDOM`, `DIFF_RINGS_RANDOM`, `DIFF_WALKERS_RANDOM`, `DIFF_KEYED_RANDOM`, `DIFF_SOUGHT_RANDOM`,
/// `DIFF_LOOPED_RANDOM`) and not one of the suite's own scripts.
fn generated(case: &Case) -> bool {
    [
        "random/",
        "typed-random/",
        "nested-random/",
        "called-random/",
        "placed-random/",
        "through-random/",
        "shared-random/",
        "objects-random/",
        "fields-random/",
        "builtins-random/",
        "held-random/",
        "large-random/",
        "lenders-random/",
        "moved-random/",
        "told-random/",
        "grids-random/",
        "trees-random/",
        "turning-random/",
        "mixed-random/",
        "wrapped-random/",
        "outlives-random/",
        "gaining-random/",
        "rings-random/",
        "walkers-random/",
        "keyed-random/",
        "sought-random/",
        "looped-random/",
    ]
    .iter()
    .any(|kind| case.script.starts_with(kind))
}

/// The row that says a script's warmed runs were what `cig cherry warm`
/// said they would be, after the rows that hold each of those runs to the
/// tree-walker (`warmed_runs_say_what_the_tree_walker_says`: every row
/// named `warmed`).
///
/// `warmed_runs_really_ran_native_code`, for a script `warm` warmed: no
/// run wrote anything [`wrong_with_a_warmed_run`] names. A run that fell
/// back to its bytecode passes every other row.
///
/// `a_script_with_nothing_to_warm_runs_as_before`, for a script `warm`
/// found nothing to warm in: no run wrote a line, so none found an entry.
///
/// The script is counted here too: warmed; by its first run without a
/// budget, loaded, and with steps counted in native code; and, by any of
/// its runs, with a typed entry run. Under `DIFF_WARMED=off-native` the
/// runs were told to load nothing, so the first row is not made: the
/// counts are what that run is for.
fn the_warmed_runs_ran_native_code(
    tally: &mut Tally,
    case: &Case,
    said: &Said,
    runs: &[WarmedRun],
    way: WarmedWay,
    by: &BackEnd,
) {
    let whose = match by.nth {
        0 => case.script.clone(),
        _ => format!("{} {}:", case.script, by.stage("warmed")),
    };
    let listed = |runs: &[&WarmedRun]| -> String {
        let mut lines: Vec<String> = runs
            .iter()
            .take(5)
            .map(|r| format!("  cig {}: {:?}", r.what, r.lines))
            .collect();
        if runs.len() > 5 {
            lines.push(format!("  and {} more runs", runs.len() - 5));
        }
        lines.join("\n")
    };
    match said {
        Said::Nothing(why) => {
            if runs.is_empty() {
                return;
            }
            let found: Vec<&WarmedRun> = runs.iter().filter(|r| !r.lines.is_empty()).collect();
            report(
                tally,
                &format!(
                    "{whose} a_script_with_nothing_to_warm_runs_as_before ({} runs)",
                    runs.len()
                ),
                found.is_empty(),
                || {
                    format!(
                        "cig cherry warm found nothing to warm ({why}), and {} of the {} runs after it found native code:\n{}",
                        found.len(),
                        runs.len(),
                        listed(&found)
                    )
                },
            );
        }
        Said::Warmed { functions, bytes } => {
            let first = runs.iter().find(|r| r.plain).and_then(WarmedRun::line);
            let ran_a_typed_entry = runs
                .iter()
                .any(|r| r.line().is_some_and(|l| l.unit == Unit::Ran));
            let counts = Cherry {
                warmed: 1,
                loaded: usize::from(first.is_some_and(|l| l.loaded)),
                ran: usize::from(first.is_some_and(|l| l.steps > 0)),
                typed: usize::from(ran_a_typed_entry),
            };
            // A script counts once, for the first back end's runs.
            if by.nth == 0 {
                tally.cherry.add(counts);
                if !generated(case) {
                    tally.cherry_own.add(counts);
                }
            }
            if runs.is_empty() || way == WarmedWay::OffNative {
                return;
            }
            let wrong: Vec<(&WarmedRun, String)> = runs
                .iter()
                .filter_map(|r| Some((r, wrong_with_a_warmed_run(&r.lines)?)))
                .collect();
            report(
                tally,
                &format!(
                    "{whose} warmed_runs_really_ran_native_code ({functions} function{}, {bytes} bytes of native code, {} runs)",
                    if *functions == 1 { "" } else { "s" },
                    runs.len()
                ),
                wrong.is_empty(),
                || {
                    let mut lines: Vec<String> = wrong
                        .iter()
                        .take(5)
                        .map(|(r, why)| format!("  cig {}: {why}: {:?}", r.what, r.lines))
                        .collect();
                    if wrong.len() > 5 {
                        lines.push(format!("  and {} more runs", wrong.len() - 5));
                    }
                    format!(
                        "cig cherry warm warmed the script, and {} of the {} runs after it did not run as a warmed run does:\n{}",
                        wrong.len(),
                        runs.len(),
                        lines.join("\n")
                    )
                },
            );
        }
    }
}

/// The most bytes that a text or a list may have in a program of this suite (`CIG_MAX_ALLOC`), as
/// many as a builtin gives at once anyway. The random ones double something in a loop now and
/// then. Where nobody has set a ceiling cig says no when the machine has no memory for it, and the
/// other programs that run beside it would have none by then (otmof-ops/cig-script#443).
const MOST_BYTES: &str = "268435456";

/// How many runs a script left to warm itself is given, which is what a
/// long one takes: the tree-walker; the tree-walker, with the lowering;
/// the VM's first sampled run; the run that agrees with the kept profile
/// and asks a compiler; and one run on what that kept. A script of up to
/// [`LOWERED_AT_ONCE`] bytes is on the VM from its first run, asks in its
/// second, and has three runs on what was kept.
const SELF_RUNS: usize = 5;

/// How many runs more a script is given whose runs have not decided
/// whether its native code or its bytecode is faster (cig-script's decision
/// 0012): from its seventh run on, or a long script's ninth, each run draws
/// the way it goes, never more than three apart, so in twelve it goes both.
/// A trial itself may take eighty; what is held here is that whichever way a
/// run goes it says what the tree-walker says.
const TRIAL_RUNS: usize = 12;

/// The longest script cig lowers in its first run (cig-script's decision
/// 0002, `src/cli/run.rs`). [`knows_a_script_that_warms_itself`] runs a
/// script on either side of it, so a cig that draws the line elsewhere
/// stops the suite there.
const LOWERED_AT_ONCE: usize = 4096;

/// What [`engines`] says of a run that began on the tree-walker and started
/// over on the VM (cig-script's decision 0016).
const STARTED_OVER: &str = "tree, then vm";

/// How many of its first runs a script of `len` bytes has on the
/// tree-walker, in a home that never saw it.
fn runs_before_the_vm(len: usize) -> usize {
    match len <= LOWERED_AT_ONCE {
        true => 0,
        false => 2,
    }
}

/// The programs of the checkout's `bench/compute`: each script that has
/// its `.expect` beside it, as a case with one plain run.
fn programs_left_to_warm_themselves(src: &Path) -> Vec<Case> {
    cig_files(&src.join("bench/compute"))
        .into_iter()
        .filter_map(|script| {
            let expect = std::fs::read_to_string(script.with_extension("expect")).ok()?;
            Some(Case {
                script: format!("bench/compute/{}", script.file_name()?.to_string_lossy()),
                expect_stdout: Some(expect),
                runs: vec![Run {
                    steps: vec![Step::default()],
                    modes: words(&["run"]),
                }],
                ..Case::default()
            })
        })
        .collect()
}

/// One run as the rows of a script left to warm itself read it: what it
/// said and exited with, the files it left, its record and journal, the
/// engine its record names, what it wrote to the stats file, and what
/// the process it started wrote to the warm log while it waited.
#[derive(Clone, Debug, Default)]
struct RunSeen {
    out: Option<Outcome>,
    files: String,
    journal: String,
    engines: Vec<String>,
    stats: Vec<String>,
    warm_log: Vec<String>,
}

/// How run `k` of a script left to warm itself, `seen`, differs from
/// `reference`, one run on the tree-walker: in its outcome, the files it
/// left, its record and journal, and what the `.expect` file has, where
/// there is one. And its record has to name the engine `want`. Empty when
/// it does not differ.
fn differs_from_the_tree_walker(
    reference: &RunSeen,
    seen: &RunSeen,
    k: usize,
    right: &[&str],
    expect: Option<&str>,
) -> String {
    let canon_of = |seen: &RunSeen| {
        seen.out
            .as_ref()
            .map(|o| canon(std::slice::from_ref(o), false, false))
    };
    let mut why = String::new();
    if canon_of(seen) != canon_of(reference) {
        why += &format!(
            "the tree-walker: {:#?}\nrun {k}:         {:#?}\n",
            reference.out, seen.out
        );
    }
    if seen.files != reference.files {
        why += &format!(
            "files differ:\nthe tree-walker: {}\nrun {k}: {}\n",
            reference.files, seen.files
        );
    }
    if seen.journal != reference.journal {
        why += &format!(
            "journals differ:\nthe tree-walker:\n{}\nrun {k}:\n{}\n",
            reference.journal, seen.journal
        );
    }
    let ran = seen.engines.first().filter(|_| seen.engines.len() == 1);
    if !ran.is_some_and(|ran| right.contains(&ran.as_str())) {
        why += &format!(
            "its record names {:?}, and {} is right for run {k}\n",
            seen.engines,
            right.join(" or ")
        );
    }
    if let Some(want) = expect.filter(|_| cfg!(unix)) {
        if seen.out.as_ref().is_none_or(|o| o.stdout != want) {
            why += "stdout differs from the .expect file\n";
        }
    }
    why
}

/// The row of the runs a script went on for because its first ones had not
/// decided ([`TRIAL_RUNS`]), where it did: each is held to `reference` as
/// those are, on the VM, and one that found native code found it with
/// nothing refused. A script that went on to the last of them went both ways.
fn row_of_a_trial(
    script: &str,
    reference: &RunSeen,
    trial: &[RunSeen],
    expect: Option<&str>,
) -> Option<(String, bool, String)> {
    if trial.is_empty() {
        return None;
    }
    let mut wrong = Vec::new();
    for (k, seen) in trial.iter().enumerate() {
        let k = SELF_RUNS + k + 1;
        let why = differs_from_the_tree_walker(reference, seen, k, &["vm"], expect);
        if !why.is_empty() {
            wrong.push(why);
        }
        if seen.stats.is_empty() {
            continue;
        }
        if let Some(what) = wrong_with_a_warmed_run(&seen.stats) {
            wrong.push(format!("run {k}: {what}: {:?}", seen.stats));
        }
    }
    let native = trial.iter().filter(|r| !r.stats.is_empty()).count();
    if trial.len() >= TRIAL_RUNS && (native == 0 || native == trial.len()) {
        wrong.push("nothing was decided, and every run went the same way".to_string());
    }
    Some((
        format!("{script} timed with its native code and without it runs as before"),
        wrong.is_empty(),
        format!(
            "{} runs more, {native} of them with native code:\n{}",
            trial.len(),
            wrong.join("\n")
        ),
    ))
}

/// The rows of a script left to warm itself: a name, whether it holds,
/// and what differs. One row for each of `runs`, held to `reference`
/// (one run on the tree-walker): the outcome, the files, the record and
/// journal, the `.expect` file where there is one, and the engine, which
/// is the tree-walker's in the first `on_tree` runs
/// ([`runs_before_the_vm`]) and the VM's after them where the tin kept a
/// module (`lowered`). One of the first that goes on for long starts over on
/// the VM ([`STARTED_OVER`]), which keeps the module: the runs after it are
/// the VM's. Then one row for what the runs said of native
/// code, unless they were told to load none (`off_native`).
fn rows_of_a_script_left_alone(
    script: &str,
    reference: &RunSeen,
    runs: &[RunSeen],
    (lowered, on_tree): (bool, usize),
    expect: Option<&str>,
    off_native: bool,
) -> Vec<(String, bool, String)> {
    let mut rows = Vec::new();
    let over = runs.iter().position(|r| r.engines == [STARTED_OVER]);
    let on_tree = over.map_or(on_tree, |over| on_tree.min(over + 1));
    for (k, seen) in runs.iter().enumerate() {
        let right: &[&str] = match (lowered, k < on_tree) {
            (false, _) => &["tree"],
            (true, true) => &["tree", STARTED_OVER],
            (true, false) => &["vm"],
        };
        let why = differs_from_the_tree_walker(reference, seen, k + 1, right, expect);
        rows.push((
            format!(
                "{script} left to warm itself, run {} of {}",
                k + 1,
                runs.len()
            ),
            why.is_empty(),
            why,
        ));
    }
    if off_native {
        return rows;
    }
    // What the runs said of native code. A compiler is asked by a run,
    // which waits for it: what it kept is there for the run itself, where it
    // goes on, and from the next run on in any case.
    let log: Vec<&str> = runs
        .iter()
        .flat_map(|r| r.warm_log.iter().map(String::as_str))
        .collect();
    let kept_after = runs
        .iter()
        .position(|r| r.warm_log.iter().any(|l| l == "ended Kept"));
    let mut wrong: Vec<String> = log
        .iter()
        .filter(|l| l.starts_with("ended Failed"))
        .map(|l| format!("a compiler a run started failed: {l}"))
        .collect();
    // The last answer the runs before run `k` got: an entry, or nothing. An
    // empty one takes an entry away whose losses the profile holds (cig-script's
    // decision 0009), and leaves any other.
    let answers = |r: &RunSeen| -> Vec<bool> {
        let log = r.warm_log.iter();
        let ended = log.filter(|l| *l == "ended Kept" || *l == "ended Nothing");
        ended.map(|l| l == "ended Kept").collect()
    };
    let last_before = |k: usize| runs[..k].iter().flat_map(answers).last();
    for (k, seen) in runs.iter().enumerate() {
        let found = !seen.stats.is_empty();
        let kept = kept_after.map(|at| k.cmp(&at));
        let to_have_it = match kept {
            Some(std::cmp::Ordering::Greater) => last_before(k) == Some(true) || found,
            // It asked, and went on or was over.
            Some(std::cmp::Ordering::Equal) => found,
            _ => false,
        };
        if found && !to_have_it {
            wrong.push(format!(
                "run {} found native code before any was kept: {:?}",
                k + 1,
                seen.stats
            ));
        }
        if let Some(what) = wrong_with_a_warmed_run(&seen.stats).filter(|_| to_have_it) {
            wrong.push(format!(
                "run {}, with an entry kept: {what}: {:?}",
                k + 1,
                seen.stats
            ));
        }
    }
    let name = match kept_after {
        Some(at) => format!(
            "{script} a_script_that_warmed_itself_runs_its_native_code (kept by run {})",
            at + 1
        ),
        None => format!("{script} a_script_that_did_not_warm_itself_runs_as_before"),
    };
    let why = format!("{}\nthe warm log: {log:?}", wrong.join("\n"));
    rows.push((name, wrong.is_empty(), why));
    rows
}

/// What the runs of a script left to warm itself count as
/// ([`SelfWarmed`]).
fn counts_of_a_script_left_alone(runs: &[RunSeen], trial: &[RunSeen]) -> SelfWarmed {
    let said = |what: &str| runs.iter().any(|r| r.warm_log.iter().any(|l| l == what));
    let last = runs.last().and_then(|r| match r.stats.as_slice() {
        [one] => native_line(one),
        _ => None,
    });
    SelfWarmed {
        scripts: 1,
        compared: runs.len(),
        asked: usize::from(said("started")),
        warmed: usize::from(said("ended Kept")),
        ran: usize::from(last.is_some_and(|l| l.steps > 0 || l.unit == Unit::Ran)),
        tried: usize::from(!trial.is_empty()),
        both: usize::from(
            trial.iter().any(|r| r.stats.is_empty()) && trial.iter().any(|r| !r.stats.is_empty()),
        ),
        long: 0,
    }
}

/// The runs of one script left to warm itself, in `sb`: one on the
/// tree-walker in a home of its own, then [`SELF_RUNS`] plain runs in one
/// home that starts empty, each in a work tree laid out afresh, each
/// waiting for the lowering and the compiler it starts. This build's
/// `cig-cherry` lies beside its `cig`, which is where a run looks first;
/// it is put in the home's `bin` too, the other place a run looks.
/// Where the runs have not decided between the native code that was kept
/// and the bytecode, up to [`TRIAL_RUNS`] more, until they have.
/// Returns the reference, the runs, the trial's, and whether the tin kept
/// a module.
fn runs_left_alone(
    tools: &Tools,
    sb: &Path,
    script_name: &str,
    source: &str,
    off_native: bool,
) -> (RunSeen, Vec<RunSeen>, Vec<RunSeen>, bool) {
    let work = sb.join("work");
    let (stats, warm_log) = (sb.join("native-stats"), sb.join("warm-log"));
    let lay_out = || {
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).expect("the work tree");
        std::fs::write(work.join(script_name), source).expect("the script");
    };
    let command = |home: &Path| {
        let mut c = Command::new(&tools.cig);
        c.current_dir(&work)
            .env("HOME", sb.join("h"))
            .env("CIGSCRIPT_HOME", home)
            .env("NO_COLOR", "1")
            .env("CIG_DOCTOR", "0")
            .env("CIG_SEAL_KEY", "file")
            .env("CIG_REPORTS", "never")
            .env("CIG_INTERNAL_TRACKER_DIR", sb.join("tracker"))
            .env("CIG_UPDATE_MANIFEST", sb.join("no-releases.json"))
            .env("TZ", "UTC")
            .env_remove("CI")
            .env_remove("CIG_MAX_STEPS")
            .env("CIG_MAX_ALLOC", MOST_BYTES)
            .env_remove("CIG_ENGINE")
            .env_remove("CIG_NATIVE")
            .env_remove("CIG_PROFILE")
            .env_remove("CIG_WARM")
            .env_remove("CIG_AUTO_LOWER")
            .stdin(Stdio::null());
        c
    };
    let one = |c: &mut Command, home: &Path, before: &[String]| -> RunSeen {
        let _ = std::fs::remove_file(&stats);
        let _ = std::fs::remove_file(&warm_log);
        let out = run(c.args(["run", script_name]));
        let new: Vec<String> = run_folders(home)
            .into_iter()
            .filter(|f| !before.contains(f))
            .collect();
        let lines = |p: &Path| -> Vec<String> {
            std::fs::read_to_string(p)
                .map(|t| t.lines().map(str::to_string).collect())
                .unwrap_or_default()
        };
        RunSeen {
            out: Some(out),
            files: tree(&work),
            journal: journals(home, &new),
            engines: engines(home, &new),
            stats: lines(&stats),
            warm_log: lines(&warm_log),
        }
    };
    let ref_home = sb.join("home");
    lay_out();
    let reference = one(command(&ref_home).env("CIG_ENGINE", "tree"), &ref_home, &[]);
    let home = sb.join("self-home");
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).expect("the home's bin");
    let placed = bin.join(format!("cig-cherry{}", std::env::consts::EXE_SUFFIX));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&tools.cherry, &placed).expect("cig-cherry in the home's bin");
    #[cfg(not(unix))]
    std::fs::copy(&tools.cherry, &placed).expect("cig-cherry in the home's bin");
    let left_alone = || {
        lay_out();
        let before = run_folders(&home);
        let mut c = command(&home);
        c.env("CIG_AUTO_LOWER", "wait")
            .env("CIG_WARM", "wait")
            .env("CIG_INTERNAL_NATIVE_STATS", &stats)
            .env("CIG_INTERNAL_WARM_LOG", &warm_log);
        if off_native {
            c.env("CIG_NATIVE", "0");
        }
        one(&mut c, &home, &before)
    };
    // How many of a kind the tin keeps, as cig counts them.
    let kept = |what: &str| {
        let tin = run(command(&home).args(["--json", "tin"]));
        serde_json::from_str::<serde_json::Value>(tin.stdout.trim())
            .ok()
            .and_then(|v| v[what].as_u64())
            .is_some_and(|n| n > 0)
    };
    let runs: Vec<RunSeen> = (0..SELF_RUNS).map(|_| left_alone()).collect();
    let mut trial = Vec::new();
    while trial.len() < TRIAL_RUNS && kept("timings_open") {
        trial.push(left_alone());
    }
    // Where the tin kept a module for the script, the runs its length does
    // not leave to the tree-walker are the VM's.
    (reference, runs, trial, kept("modules"))
}

/// A program of `bench/compute`, or one nobody wrote, left to warm itself: its
/// rows ([`rows_of_a_script_left_alone`]) and its counts.
fn left_to_warm_itself(tools: &Tools, src: &Path, case: &Case, tally: &mut Tally) {
    let sb = tempfile::tempdir().expect("tempdir");
    let script_name = case.script.rsplit('/').next().expect("a file name");
    let written = || std::fs::read_to_string(src.join(&case.script)).expect("the script");
    let source = case.inline.clone().unwrap_or_else(written);
    let script_name = match case.inline {
        Some(_) => "made.cig",
        None => script_name,
    };
    let off_native = warmed_way() == WarmedWay::OffNative;
    let (reference, runs, trial, lowered) =
        runs_left_alone(tools, sb.path(), script_name, &source, off_native);
    let mut rows = rows_of_a_script_left_alone(
        &case.script,
        &reference,
        &runs,
        (lowered, runs_before_the_vm(source.len())),
        case.expect_stdout.as_deref(),
        off_native,
    );
    let expect = case.expect_stdout.as_deref();
    rows.extend(row_of_a_trial(&case.script, &reference, &trial, expect));
    for (name, same, why) in rows {
        report(tally, &name, same, || why);
    }
    let counts = SelfWarmed {
        long: usize::from(source.len() > LOWERED_AT_ONCE),
        ..counts_of_a_script_left_alone(&runs, &trial)
    };
    match case.inline {
        Some(_) => tally.left_alone_made.add(counts),
        None => tally.left_alone.add(counts),
    }
}

/// The suite's own check that a row of a script left to warm itself
/// holds the run it names, and every run: five runs that say what the
/// tree-walker says give five rows that hold; a last run that prints
/// something else, leaves another file, names the wrong engine or
/// differs from the `.expect` file fails its own row and no other; and
/// what the runs said of native code fails the sixth row alone. No
/// process is started.
fn knows_a_run_left_to_warm_itself_that_differs() {
    let said = |stdout: &str| RunSeen {
        out: Some(Outcome {
            code: Some(0),
            stdout: stdout.to_string(),
            stderr: String::new(),
        }),
        files: "t.cig abc".to_string(),
        journal: "record: {}".to_string(),
        engines: vec!["tree".to_string()],
        ..RunSeen::default()
    };
    let on_vm = |mut seen: RunSeen| {
        seen.engines = vec!["vm".to_string()];
        seen
    };
    let line = "attached=1 loaded=yes entered=1 steps=77 refused=0 entries=0 unit=no closed=0";
    let reference = said("7\n");
    let good = || {
        let mut runs = vec![
            said("7\n"),
            said("7\n"),
            on_vm(said("7\n")),
            on_vm(said("7\n")),
            on_vm(said("7\n")),
        ];
        runs[3].warm_log = vec!["started".to_string(), "ended Kept".to_string()];
        runs[4].stats = vec![line.to_string()];
        runs
    };
    let held_from = |runs: &[RunSeen], lowered: bool, on_tree: usize| -> Vec<bool> {
        let has = (lowered, on_tree);
        rows_of_a_script_left_alone("t.cig", &reference, runs, has, Some("7\n"), false)
            .iter()
            .map(|(_, same, _)| *same)
            .collect()
    };
    // A script longer than cig lowers at once, but where it says so.
    let held = |runs: &[RunSeen], lowered: bool| held_from(runs, lowered, 2);
    assert_eq!(held(&good(), true), [true; 6], "five runs that agree");
    // A short script is on the VM from its first run, and a long one is
    // not: the same five runs are two wrong engines for it.
    let from_the_first = |mut runs: Vec<RunSeen>| {
        for seen in &mut runs[..2] {
            seen.engines = vec!["vm".to_string()];
        }
        runs
    };
    assert_eq!(held_from(&from_the_first(good()), true, 0), [true; 6]);
    assert_eq!(
        held_from(&good(), true, 0),
        [false, false, true, true, true, true]
    );
    assert_eq!(
        held(&from_the_first(good()), true),
        [false, false, true, true, true, true]
    );
    assert_eq!(
        [1, LOWERED_AT_ONCE, LOWERED_AT_ONCE + 1].map(runs_before_the_vm),
        [0, 0, 2]
    );
    let counts = counts_of_a_script_left_alone(&good(), &[]);
    assert_eq!(
        (
            counts.scripts,
            counts.compared,
            counts.asked,
            counts.warmed,
            counts.ran
        ),
        (1, 5, 1, 1, 1)
    );
    // Each thing a run is held to, wrong in the last run alone.
    let last_alone = [true, true, true, true, false, true];
    for (what, spoil) in [
        (
            "prints something else",
            (|r: &mut RunSeen| r.out.as_mut().unwrap().stdout = "8\n".into()) as fn(&mut RunSeen),
        ),
        ("exits with another status", |r| {
            r.out.as_mut().unwrap().code = Some(1)
        }),
        ("leaves another file", |r| {
            r.files = "t.cig abc; out.txt def".into()
        }),
        ("leaves another journal", |r| {
            r.journal = "record: {\"status\":\"failed\"}".into()
        }),
        ("names the tree-walker", |r| r.engines = vec!["tree".into()]),
        ("was stopped", |r| r.out = None),
    ] {
        let mut runs = good();
        spoil(&mut runs[4]);
        assert_eq!(held(&runs, true), last_alone, "a last run that {what}");
    }
    // A script the lowering does not take runs on the tree-walker in
    // every run, and that is right for it.
    let on_tree: Vec<RunSeen> = (0..5).map(|_| said("7\n")).collect();
    assert_eq!(held(&on_tree, false), [true; 6]);
    assert_eq!(
        held(&on_tree, true),
        [true, true, false, false, false, true]
    );
    // One that goes on for long starts over on the VM, whichever of a long
    // script's first two it is, and the runs after it are the VM's.
    let started_over = |mut runs: Vec<RunSeen>, at: usize| {
        for seen in &mut runs[at + 1..] {
            seen.engines = vec!["vm".to_string()];
        }
        runs[at].engines = vec![STARTED_OVER.to_string()];
        runs
    };
    assert_eq!(held(&started_over(good(), 0), true), [true; 6]);
    assert_eq!(held(&started_over(good(), 1), true), [true; 6]);
    let mut late = started_over(good(), 0);
    late[1].engines = vec!["tree".to_string()];
    let second = [true, false, true, true, true, true];
    assert_eq!(held(&late, true), second, "the module was kept");
    let short = started_over(good(), 0);
    let first = [false, true, true, true, true, true];
    assert_eq!(held_from(&short, true, 0), first, "it is short");
    // The run that has an entry kept may be in it before it ends.
    let mut during = good();
    during[3].stats = vec![line.to_string()];
    assert_eq!(held(&during, true), [true; 6]);
    // An entry whose losses a later compiler read goes with its answer, which
    // is empty: the runs after that find none. Or it stays: they find it.
    let ended = |what: &str| vec!["started".to_string(), format!("ended {what}")];
    let mut gone = good();
    gone[1].warm_log = ended("Kept");
    gone[2].stats = vec![line.to_string()];
    gone[2].warm_log = ended("Nothing");
    for seen in &mut gone[3..] {
        (seen.warm_log, seen.stats) = (Vec::new(), Vec::new());
    }
    assert_eq!(held(&gone, true), [true; 6]);
    gone[4].stats = vec![line.to_string()];
    assert_eq!(held(&gone, true), [true; 6]);
    // What the runs said of native code is the sixth row's.
    let sixth = [true, true, true, true, true, false];
    gone[2].warm_log.clear();
    assert_eq!(held(&gone, true), sixth, "no answer took it away");
    during[3].stats = vec![line.replace("refused=0", "refused=1")];
    assert_eq!(held(&during, true), sixth, "refused where it came");
    for (what, spoil) in [
        (
            "an entry kept and a last run that found none",
            (|runs: &mut Vec<RunSeen>| runs[4].stats.clear()) as fn(&mut Vec<RunSeen>),
        ),
        ("a body refused in the last run", |runs| {
            runs[4].stats = vec![
                "attached=1 loaded=yes entered=0 steps=0 refused=1 entries=0 unit=no closed=0"
                    .into(),
            ]
        }),
        ("native code found before any was kept", |runs| {
            runs[2].stats = vec![
                "attached=1 loaded=yes entered=1 steps=7 refused=0 entries=0 unit=no closed=0"
                    .into(),
            ]
        }),
        ("a compiler that failed", |runs| {
            runs[3].warm_log = vec![
                "started".into(),
                "ended Failed(\"no answer in time\")".into(),
            ]
        }),
    ] {
        let mut runs = good();
        spoil(&mut runs);
        assert_eq!(held(&runs, true), sixth, "{what}");
    }
    // A script nothing was kept for: no run may have found native code.
    let mut cold = good();
    cold[3].warm_log = vec!["started".to_string(), "ended Nothing".to_string()];
    cold[4].stats.clear();
    assert_eq!(held(&cold, true), [true; 6]);
    let counts = counts_of_a_script_left_alone(&cold, &[]);
    assert_eq!((counts.asked, counts.warmed, counts.ran), (1, 0, 0));
    let rows = rows_of_a_script_left_alone("t.cig", &reference, &cold, (true, 2), None, false);
    assert_eq!(
        rows[5].0,
        "t.cig a_script_that_did_not_warm_itself_runs_as_before"
    );
    assert_eq!(rows[4].0, "t.cig left to warm itself, run 5 of 5");
    // The runs after those five, some with native code and some without:
    // one row, which any of them fails.
    let row = |trial: &[RunSeen]| row_of_a_trial("t.cig", &reference, trial, Some("7\n"));
    assert!(row(&[]).is_none(), "the runs had decided");
    let native = RunSeen {
        stats: vec![line.to_string()],
        ..on_vm(said("7\n"))
    };
    let trial = vec![native.clone(), on_vm(said("7\n")), native.clone()];
    let (name, same, why) = row(&trial).expect("a row");
    assert_eq!(
        (name.as_str(), same),
        (
            "t.cig timed with its native code and without it runs as before",
            true
        )
    );
    assert_eq!(why, "3 runs more, 2 of them with native code:\n");
    let one_way = vec![native.clone(); TRIAL_RUNS];
    let (_, same, why) = row(&one_way).expect("a row");
    assert!(!same && why.contains("went the same way"), "{why}");
    let mut last = one_way.clone();
    last[TRIAL_RUNS - 1] = on_vm(said("7\n"));
    assert!(row(&last).expect("a row").1);
    let counts = counts_of_a_script_left_alone(&good(), &trial);
    assert_eq!((counts.tried, counts.both), (1, 1));
    let counts = counts_of_a_script_left_alone(&good(), &trial[..1]);
    assert_eq!((counts.tried, counts.both), (1, 0));
    for (k, seen) in [
        (1, on_vm(said("8\n"))),
        (1, said("7\n")),
        (
            0,
            RunSeen {
                stats: vec![line.replace("refused=0", "refused=1")],
                ..on_vm(said("7\n"))
            },
        ),
    ] {
        let mut trial = trial.clone();
        trial[k] = seen;
        assert!(!row(&trial).expect("a row").1, "run {} differs", k + 6);
    }
}

/// The bench set's tight loop, which a run samples far past the four times
/// that a compiler is asked from: the script of the suite's own check that
/// a script warms itself.
const OWN_HOT: &str =
    "roll total = 0\nfor i in 0..400000 {\n  total += i * i % 7\n}\nexhale total\n";

/// [`OWN_HOT`] with fewer turns: warm in every run, and over before a
/// question to a compiler would pay.
const OWN_MILD: &str =
    "roll total = 0\nfor i in 0..60000 {\n  total += i * i % 7\n}\nexhale total\n";

/// The suite's own check, before it compares anything, that a script
/// left alone does have itself compiled: each of the ways there are to that
/// (cig-script's decisions 0002, 0009, 0015 and 0016), on scripts of its own.
///
/// - One that goes on for long asks a compiler in its very first run, and is
///   in what came before it ends.
/// - So is one longer than cig lowers at once (comment lines before the same
///   program), which starts over on the VM first.
/// - One that is over before a question would pay asks as its second run ends,
///   and its third runs on what was kept.
/// - One that is longer and did something in its first run that is done once
///   (a line of the log) stays on the tree-walker for two, and asks in its
///   fourth.
///
/// Every run says what the tree-walker says, and each script's fifth says in
/// its stats line that it counted steps in native code. Told to load nothing
/// (`DIFF_WARMED=off-native`), no run starts a compiler and none finds
/// native code. Without this a cig that warms nothing by itself, or a
/// compiler no run may start, would be a failed floor at the end of a
/// run of everything, and under a filter no failure at all.
fn knows_a_script_that_warms_itself(tools: &Tools, way: WarmedWay) {
    let line = "# a comment, which makes the script longer and its program no other\n";
    let long = line.repeat(LOWERED_AT_ONCE / line.len() + 1);
    let once = format!("{long}log.debug(\"a line of the log\")\n{OWN_MILD}");
    let long = long + OWN_HOT;
    let vm = ["vm"; SELF_RUNS];
    let over = [STARTED_OVER, "vm", "vm", "vm", "vm"];
    let tree = ["tree", "tree", "vm", "vm", "vm"];
    // Where each of the runs is, which one asks, and whether that one has
    // what it asked for before it ends.
    for (source, runs_on, asks, during) in [
        (OWN_HOT, vm, 0, true),
        (&long, over, 0, true),
        (OWN_MILD, vm, 1, false),
        (&once, tree, 3, false),
    ] {
        let on_tree = runs_before_the_vm(source.len());
        assert_eq!(on_tree, if runs_on == vm { 0 } else { 2 });
        let sb = tempfile::tempdir().expect("tempdir");
        let what = format!(
            "the suite's own hot script, {} bytes long, left to warm itself",
            source.len()
        );
        let off_native = way == WarmedWay::OffNative;
        let (reference, runs, _, lowered) =
            runs_left_alone(tools, sb.path(), "hot.cig", source, off_native);
        let log: Vec<&Vec<String>> = runs.iter().map(|r| &r.warm_log).collect();
        let stats: Vec<&Vec<String>> = runs.iter().map(|r| &r.stats).collect();
        assert!(
            reference
                .out
                .as_ref()
                .is_some_and(|o| o.code == Some(0) && !o.stdout.is_empty()),
            "the suite's own hot script does not run on the tree-walker: {:?}",
            reference.out
        );
        let has = (lowered, on_tree);
        let rows = rows_of_a_script_left_alone("hot.cig", &reference, &runs, has, None, off_native);
        let differ: Vec<&(String, bool, String)> =
            rows.iter().filter(|(_, same, _)| !same).collect();
        assert!(
            lowered && differ.is_empty(),
            "{what}, does not run as the tree-walker runs it (a module kept: {lowered}): {differ:#?}"
        );
        let counts = counts_of_a_script_left_alone(&runs, &[]);
        if off_native {
            assert!(
                counts.asked == 0 && counts.warmed == 0 && counts.ran == 0,
                "{what} under CIG_NATIVE=0, asked a compiler or found native code, and DIFF_WARMED=off-native leans on neither: {log:?} {stats:?}"
            );
            continue;
        }
        let engines: Vec<&Vec<String>> = runs.iter().map(|r| &r.engines).collect();
        assert!(
            runs.iter().zip(runs_on).all(|(r, on)| r.engines == [on]),
            "{what}: its runs were on {engines:?}, and each should have been on {runs_on:?}"
        );
        assert!(
            !runs[asks].stats.is_empty() == during,
            "{what}: its run {} asked a compiler, and {} be in what came before it ended: {stats:?}",
            asks + 1,
            if during { "should" } else { "could not" }
        );
        assert!(
            runs[asks].warm_log == ["started", "ended Kept"]
                && runs
                    .iter()
                    .enumerate()
                    .all(|(k, r)| k == asks || r.warm_log.is_empty()),
            "the way of a script left to warm itself cannot be checked: {what}, did not have its run {} start a compiler that kept an entry, or another run started one. What each run's process wrote: {log:?}\nDIFF_WARMED=0 leaves the way out",
            asks + 1
        );
        assert!(
            counts.ran == 1,
            "{what}: its fifth run, after its run {} had it compiled, did not say in one stats line that it counted steps in native code: {stats:?}",
            asks + 1
        );
    }
}

/// Three functions the plan compiles. Two call `inner`: `outer` from its
/// typed entry, and `walk`, which takes a list and so has a body and no
/// typed entry. The list is long: `walk` is worth its code by what it does
/// itself, whether `inner` has any or not. The script of the suite's own check
/// of the build with some functions left out.
const OWN_CALLS: &str = "pull inner(n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 7\n  }\n  snuff t\n}\npull outer(n) {\n  roll t = 0\n  for i in 0..n {\n    t += inner(20) + i\n  }\n  snuff t\n}\npull walk(xs) {\n  roll t = 0\n  for x in xs {\n    t += x * x % 7\n  }\n  for i in 0..10 {\n    t += inner(3)\n  }\n  snuff t\n}\nroll xs = []\nfor i in 0..400 { xs.push(i) }\nexhale walk(xs) + outer(30) + inner(40)\n";

/// The suite's own check, before it builds any script so, that a build
/// with some functions left out (`DIFF_PROFILE=some`) is what it takes
/// it for, on a script of its own and the profile a run of it records:
/// with nothing left out it is the plan's build byte for byte; with
/// everything left out it holds nothing; the same seed gives the same
/// build twice; a build that left something out is never the plan's;
/// among the first seeds there is a build with `walk` compiled where
/// `inner`, which it calls, is not, and one with `inner` compiled where
/// `outer`, which calls it, is not; and the seeded choice
/// takes about half of what it is asked about. (A typed entry that
/// another typed entry calls stays while its caller does, under the rule
/// of volume and here: `outer` without `inner` comes only where `outer`
/// lost its entry and got a body.)
fn knows_a_build_that_leaves_some_out(tools: &Tools) {
    let sb = tempfile::tempdir().expect("tempdir");
    let work = sb.path().join("work");
    std::fs::create_dir_all(&work).expect("the work tree");
    std::fs::write(work.join("calls.cig"), OWN_CALLS).expect("the script");
    let at = sb.path().join("calls.cigprof");
    let mut c = Command::new(&tools.cig);
    c.arg("__feedback")
        .arg("--profile")
        .arg(&at)
        .arg("calls.cig")
        .current_dir(&work)
        .env("HOME", sb.path().join("h"))
        .env("CIGSCRIPT_HOME", sb.path().join("home"))
        .env("NO_COLOR", "1")
        .env("CIG_DOCTOR", "0")
        .env("CIG_SEAL_KEY", "file")
        .env("CIG_REPORTS", "never")
        .env("CIG_INTERNAL_TRACKER_DIR", sb.path().join("tracker"))
        .env("CIG_UPDATE_MANIFEST", sb.path().join("no-releases.json"))
        .env("TZ", "UTC")
        .env_remove("CI")
        .env_remove("CIG_ENGINE")
        .env_remove("CIG_MAX_STEPS")
        .env("CIG_MAX_ALLOC", MOST_BYTES)
        .stdin(Stdio::null());
    let ran = run(&mut c);
    let seen = std::fs::read(&at)
        .ok()
        .and_then(|bytes| cig_native::profile::Profile::from_bytes(&bytes).ok())
        .unwrap_or_else(|| {
            panic!("DIFF_PROFILE=some cannot be checked: cig __feedback --profile left no profile of the suite's own script that reads: {ran:?}")
        });
    let build = |left_out: &(dyn Fn(u32, u32) -> bool + Sync)| {
        profiled::leaving_some_out(OWN_CALLS, &seen, left_out).unwrap_or_else(|why| {
            panic!(
                "DIFF_PROFILE=some cannot be checked: the suite's own script was not built: {why}"
            )
        })
    };
    let plan = profiled::the_plans(OWN_CALLS, &seen)
        .unwrap_or_else(|why| panic!("the plan's build of the suite's own script: {why}"));
    assert!(
        !plan.is_empty(),
        "DIFF_PROFILE=some cannot be checked: the plan compiles nothing of the suite's own script"
    );
    let whole = build(&|_, _| false);
    assert!(
        whole.told.is_empty() && whole.section == plan,
        "a build that leaves nothing out is not the plan's build byte for byte ({} bytes and {})",
        whole.section.len(),
        plan.len()
    );
    let nothing = build(&|_, _| true);
    assert!(
        nothing.section.is_empty() && nothing.kept.is_empty() && !nothing.told.is_empty(),
        "a build that leaves everything out still holds {:?}, {} bytes",
        nothing.kept,
        nothing.section.len()
    );
    let index = |name: &str| {
        profiled::index_of(&whole.module, name)
            .unwrap_or_else(|| panic!("the suite's own script has no function `{name}`"))
    };
    let (inner, outer, walk) = (index("inner"), index("outer"), index("walk"));
    assert!(
        [inner, outer, walk].iter().all(|f| whole.kept.contains(f)),
        "DIFF_PROFILE=some cannot be checked: the plan compiles {:?} of the suite's own script, and not all of `inner` (fn{inner}), `outer` (fn{outer}) and `walk` (fn{walk})",
        whole.kept
    );
    let (mut mixed, mut caller_alone, mut callee_alone) = (0, 0, 0);
    let mut builds = Vec::new();
    for seed in 0..1024u64 {
        // The first 64 whatever they show, and on from there until each kind
        // has come: a caller stays without what it calls only where every
        // round leaves it in and takes the other one's callers first.
        if seed >= 64 && mixed > 0 && caller_alone > 0 && callee_alone > 0 {
            break;
        }
        let pick = |round: u32, func: u32| profiled::left_out(seed, round, func);
        let (one, again) = (build(&pick), build(&pick));
        assert!(
            one.section == again.section && one.told == again.told && one.kept == again.kept,
            "seed {seed} gave two builds of the suite's own script: {:?} and {:?}",
            one.told,
            again.told
        );
        assert_eq!(
            one.told.is_empty(),
            one.section == plan,
            "seed {seed} left out {:?} of the suite's own script, and its build {} the plan's",
            one.told,
            if one.section == plan { "is" } else { "is not" }
        );
        builds.push(format!(
            "seed {seed}: left out {:?}, kept {:?}",
            one.told, one.kept
        ));
        mixed += usize::from(!one.told.is_empty() && !one.kept.is_empty());
        caller_alone += usize::from(one.kept.contains(&walk) && !one.kept.contains(&inner));
        callee_alone += usize::from(one.kept.contains(&inner) && !one.kept.contains(&outer));
    }
    assert!(
        mixed > 0 && caller_alone > 0 && callee_alone > 0,
        "of {} seeds' builds of the suite's own script, {mixed} left something out and kept something, {caller_alone} kept `walk` without `inner`, which it calls, and {callee_alone} kept `inner` without `outer`, which calls it: each should be more than none\n{}",
        builds.len(),
        builds.join("\n")
    );
    // About half of what is asked about goes, whatever the seed.
    let seed = profiled::seed_of("examples/hello.cig");
    assert_eq!(seed, profiled::seed_of("examples/hello.cig"));
    assert_ne!(seed, profiled::seed_of("examples/audit.cig"));
    let gone = (0..1000u32)
        .filter(|k| profiled::left_out(seed, k / 100, k % 100))
        .count();
    assert!(
        (400..=600).contains(&gone),
        "the seeded choice left out {gone} of 1000, and about half should go"
    );
}

/// A folder copied whole: every file with its bytes and its mode, every
/// folder with its mode, a link as a link.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (source, copy) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&source, &copy)?;
            continue;
        }
        #[cfg(unix)]
        if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&source)?, &copy)?;
            continue;
        }
        std::fs::copy(&source, &copy)?;
    }
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())
}

/// The suite's own check, before it compares anything, that it reads what
/// `cig cherry warm` prints and what a run writes to its stats file as
/// cig writes them: the two lines of `warm`, in the singular and the
/// plural, the two lines `--verbose` adds for typed entries that were not
/// kept, and a stats line by its names, with what is wrong in one and
/// what is not. A line it does not know is not read as any of them.
fn knows_what_warm_says() {
    let said = |code: i32, stdout: &str| {
        what_warm_said(
            "a.cig",
            &Outcome {
                code: Some(code),
                stdout: stdout.to_string(),
                stderr: String::new(),
            },
        )
    };
    assert_eq!(
        said(0, "warmed a.cig: 3 functions, 412 bytes of native code\n"),
        Ok(Said::Warmed {
            functions: 3,
            bytes: 412
        })
    );
    assert_eq!(
        said(0, "warmed a.cig: 1 function, 96 bytes of native code\n"),
        Ok(Said::Warmed {
            functions: 1,
            bytes: 96
        })
    );
    assert_eq!(
        said(
            0,
            "nothing to warm in a.cig: the plan gives none of its loops native code\n"
        ),
        Ok(Said::Nothing(
            "the plan gives none of its loops native code".to_string()
        ))
    );
    for (code, stdout) in [
        (1, "warmed a.cig: 3 functions, 412 bytes of native code\n"),
        (0, "warmed b.cig: 3 functions, 412 bytes of native code\n"),
        (
            0,
            "warmed a.cig: three functions, 412 bytes of native code\n",
        ),
        (
            0,
            "warmed a.cig: 3 functions, 412 bytes of native code\nand more\n",
        ),
        (0, "nothing to warm in a.cig: one line\nand another\n"),
        (0, ""),
    ] {
        assert!(
            said(code, stdout).is_err(),
            "the suite reads this as something cig cherry warm says: exit {code}, {stdout:?}"
        );
    }
    assert_eq!(
        kept_its_loops_alone(
            "this cig-cherry has no typed entries: kept its loops alone\nfn0 body 1988\nfn1 body 5936\ntotal bodies 2 functions 2 bytes 7924\n"
        ),
        ["this cig-cherry has no typed entries: kept its loops alone"]
    );
    assert_eq!(
        kept_its_loops_alone(
            "cig-cherry lowered a.cig to another module: kept its loops alone\nfn0 body 1988\ntotal bodies 1 functions 2 bytes 1988\n"
        ),
        ["cig-cherry lowered a.cig to another module: kept its loops alone"]
    );
    for kept in [
        "",
        "fn0 body 1988\nfn1 entry (int) -> int\nfn1 body 5936\ntotal entries 1 bodies 2 functions 2 bytes 8430\n",
        "fn0 none: it has no loop\nfn1 entry (int, int) -> int\ntotal entries 1 bodies 0 functions 2 bytes 162\n",
        "fn0 none: it has no loop\ntotal bodies 0 functions 1 bytes 0\n",
    ] {
        assert!(
            kept_its_loops_alone(kept).is_empty(),
            "the suite reads this as cig cherry warm keeping a script's loops alone: {kept:?}"
        );
    }
    assert_eq!(
        native_line("attached=2 loaded=yes entered=1 steps=3004 refused=0 entries=0 unit=no"),
        Some(NativeLine {
            attached: 2,
            loaded: true,
            steps: 3004,
            refused: 0,
            unit: Unit::NotAsked,
            given_up: 0,
            builds: 0,
            offs: 0,
        })
    );
    assert_eq!(
        native_line(
            "attached=1 loaded=yes entered=0 steps=0 refused=0 entries=1 unit=yes closed=0 given_up=2 builds=3 off=4"
        ),
        Some(NativeLine {
            attached: 1,
            loaded: true,
            steps: 0,
            refused: 0,
            unit: Unit::Ran,
            given_up: 2,
            builds: 3,
            offs: 4,
        })
    );
    assert_eq!(
        native_line("attached=0 loaded=no entered=0 steps=0 refused=3 entries=2 unit=refused"),
        Some(NativeLine {
            attached: 0,
            loaded: false,
            steps: 0,
            refused: 3,
            unit: Unit::Refused,
            given_up: 0,
            builds: 0,
            offs: 0,
        })
    );
    for line in [
        "",
        "attached=2 loaded=yes entered=1 steps=3004",
        "attached=2 loaded=yes entered=1 refused=0 entries=0 unit=no",
        "attached=2 loaded=maybe entered=1 steps=3 refused=0 entries=0 unit=no",
        "attached=2 loaded=yes entered=1 steps=many refused=0 entries=0 unit=no",
        "attached=2 loaded=yes entered=1 steps=3 refused=none entries=0 unit=no",
        "attached=2 loaded=yes entered=1 steps=3 refused=0 entries=0 unit=maybe",
        "attached=2 loaded=yes entered=1 steps=3 refused=0 unit=no",
        "attached=2 loaded=yes entered=1 steps=3 refused=0 entries=0",
        "attached=2 loaded=yes entered=1 steps=3 refused=0 entries=0 unit=no given_up=all",
        "loaded=yes steps=3 unit=yes",
    ] {
        assert_eq!(
            native_line(line),
            None,
            "the suite reads this as a stats line: {line:?}"
        );
    }
    // What a warmed run may have written, and what it may not.
    let wrong = |lines: &[&str]| {
        let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        wrong_with_a_warmed_run(&lines)
    };
    for right in [
        // A loop's body, entered.
        "attached=1 loaded=yes entered=1 steps=40000 refused=0 entries=0 unit=no",
        // A function with a loop, called through its typed entry.
        "attached=1 loaded=yes entered=0 steps=0 refused=0 entries=1 unit=yes",
        // Typed entries alone, and a run that ended before a call one takes.
        "attached=0 loaded=no entered=0 steps=0 refused=0 entries=2 unit=no",
        // Typed entries alone, and a call that ran one.
        "attached=0 loaded=yes entered=0 steps=0 refused=0 entries=2 unit=yes",
    ] {
        assert_eq!(
            wrong(&[right]),
            None,
            "the suite takes this line of a warmed run for a failure: {right:?}"
        );
    }
    for (lines, why) in [
        (&[][..], "no stats line"),
        (&["attached=1 loaded=yes"][..], "does not read"),
        (
            &[
                "attached=1 loaded=yes entered=1 steps=9 refused=0 entries=0 unit=no",
                "attached=1 loaded=yes entered=1 steps=9 refused=0 entries=0 unit=no",
            ][..],
            "2 stats lines",
        ),
        (
            &["attached=2 loaded=yes entered=1 steps=9 refused=1 entries=0 unit=no"][..],
            "(refused)",
        ),
        (
            &["attached=1 loaded=yes entered=1 steps=9 refused=0 entries=2 unit=refused"][..],
            "(unit=refused)",
        ),
        (
            &["attached=1 loaded=no entered=0 steps=0 refused=0 entries=2 unit=no"][..],
            "(loaded=no)",
        ),
        (
            &["attached=3 loaded=no entered=0 steps=0 refused=0 entries=0 unit=no"][..],
            "(loaded=no)",
        ),
    ] {
        assert!(
            wrong(lines).is_some_and(|said| said.contains(why)),
            "the suite does not take this of a warmed run for a failure ({why}): {lines:?}: {:?}",
            wrong(lines)
        );
    }
}

/// A loop at the top level, which the plan gives native code, and a
/// function called with an int, which has a typed entry: the script of
/// the suite's own check of the warmed way.
const OWN_LOOPS: &str = "pull sum(n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 7\n  }\n  snuff t\n}\nroll total = 0\nfor i in 0..1000 {\n  total += i\n}\nexhale total + sum(1000)\n";

/// The suite's own check, before it compares anything, that the warmed
/// way is what it takes it for, on a script of its own with a planned
/// loop and a typed function: `cig cherry warm` finds this build's
/// `cig-cherry`, warms the script and keeps its typed entries; a run
/// after it says in its stats line that it loaded native code, counted
/// steps in the loop's and ran a typed entry, with nothing refused; the
/// same run under `CIG_NATIVE=0` writes no line (what
/// `DIFF_WARMED=off-native` leans on); and all three say what the
/// tree-walker says. Without it, a cig with no `cig cherry`, a compiler
/// that is not found or has no typed entries, or a stats line in other
/// words would be a failure in every case, or, under a filter, where
/// there are no floors, no failure at all.
fn knows_a_warmed_run(tools: &Tools) {
    let sb = tempfile::tempdir().expect("tempdir");
    let work = sb.path().join("work");
    std::fs::create_dir_all(&work).expect("the work tree");
    std::fs::write(work.join("loops.cig"), OWN_LOOPS).expect("the script");
    let stats = sb.path().join("native-stats");
    let cig = |args: &[&str], native: Option<&str>| -> (Outcome, Vec<String>) {
        let _ = std::fs::remove_file(&stats);
        let mut c = Command::new(&tools.cig);
        c.args(args)
            .current_dir(&work)
            .env("HOME", sb.path().join("h"))
            .env("CIGSCRIPT_HOME", sb.path().join("home"))
            .env("NO_COLOR", "1")
            .env("CIG_DOCTOR", "0")
            .env("CIG_SEAL_KEY", "file")
            .env("CIG_REPORTS", "never")
            .env("CIG_INTERNAL_TRACKER_DIR", sb.path().join("tracker"))
            .env("CIG_UPDATE_MANIFEST", sb.path().join("no-releases.json"))
            .env("CIG_AUTO_LOWER", "off")
            .env("CIG_INTERNAL_NATIVE_STATS", &stats)
            .env("PATH", tools.path_with_cherry())
            .env("TZ", "UTC")
            .env_remove("CI")
            .env_remove("CIG_ENGINE")
            .env_remove("CIG_MAX_STEPS")
            .env("CIG_MAX_ALLOC", MOST_BYTES)
            .env_remove("CIG_NATIVE")
            .stdin(Stdio::null());
        if let Some(value) = native {
            c.env("CIG_NATIVE", value);
        }
        let out = run(&mut c);
        let lines = std::fs::read_to_string(&stats)
            .map(|t| t.lines().map(str::to_string).collect())
            .unwrap_or_default();
        (out, lines)
    };
    let (warm, _) = cig(&["cherry", "warm", "--verbose", "loops.cig"], None);
    let alone = kept_its_loops_alone(&warm.stderr);
    assert!(
        alone.is_empty(),
        "the warmed way cannot be checked: cig cherry warm kept none of the typed entries of the suite's own script ({alone:?}): {warm:?}\nDIFF_WARMED=0 leaves the way out"
    );
    match what_warm_said("loops.cig", &warm) {
        Ok(Said::Warmed { .. }) => {}
        Ok(Said::Nothing(why)) => panic!(
            "the warmed way cannot be checked: cig cherry warm found nothing to warm in the suite's own two loops ({why}). DIFF_WARMED=0 leaves the way out"
        ),
        Err(why) => panic!(
            "the warmed way cannot start: cig cherry warm {why}, on the suite's own script: {warm:?}\nDIFF_WARMED=0 leaves the way out"
        ),
    }
    let (ran, lines) = cig(&["run", "loops.cig"], None);
    let line = match lines.as_slice() {
        [one] => native_line(one),
        _ => None,
    };
    assert!(
        line.is_some_and(|l| l.loaded && l.steps > 0 && l.unit == Unit::Ran)
            && wrong_with_a_warmed_run(&lines).is_none(),
        "a run of the suite's own script after cig cherry warm did not say, in one stats line, that it loaded native code, counted steps in a loop's and ran a typed entry, with nothing refused: {lines:?}\n{ran:?}"
    );
    let (off, off_lines) = cig(&["run", "loops.cig"], Some("0"));
    assert!(
        off_lines.is_empty(),
        "under CIG_NATIVE=0 a run of a warmed script wrote a stats line, and DIFF_WARMED=off-native leans on it writing none: {off_lines:?}"
    );
    let (tree, tree_lines) = cig(&["run", "--engine", "tree", "loops.cig"], None);
    assert!(
        tree_lines.is_empty(),
        "a run on the tree-walker wrote a stats line: {tree_lines:?}"
    );
    assert!(
        tree.code == Some(0) && !tree.stdout.is_empty(),
        "the suite's own script does not run on the tree-walker: {tree:?}"
    );
    for (name, other) in [("warmed", &ran), ("warmed and told to load nothing", &off)] {
        assert_eq!(
            canon(std::slice::from_ref(&tree), false, false),
            canon(std::slice::from_ref(other), false, false),
            "the suite's own script, {name}, does not say what it says on the tree-walker"
        );
    }
}
