// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The builds from a profile (`DIFF_PROFILE`): what the suite needs to
//! make a stage c program whose bodies `cig-cherry` compiled with
//! operand guesses (decision 0010), beside what `tests/differential.rs`
//! does with it.
//!
//! - [`sides`]: which of the builds `DIFF_PROFILE` asks for.
//! - [`bodies`]: one run of `cig-cherry bodies --rule every`, with a
//!   profile after the module or with none.
//! - [`lying`]: a profile that says, at every operand site, a tag the
//!   site never saw.
//! - [`lying_about`]: a profile that says what was seen everywhere but
//!   of one register a body holds on a guess, and [`sample`]: which of
//!   a script's held guesses get such a build.
//! - [`marking`]: a profile with marks, as a run on native code that
//!   lost would leave them: closed resume points and pcs a guess left
//!   at (decision 0010, section 5).
//! - [`program_with`]: a stage b program made into a stage c program
//!   around another module and a native section.
//!
//! The suite records the profile itself (`cig __feedback --profile`, in
//! `tests/differential.rs`, where the runs are laid out).

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cig_native::format::Section;
use cig_native::profile::{Profile, Seen};
use cig_native::tagset::{Lists, TagSet};
use cig_native::value;
use cigscript::cig_bytecode as bc;
use cigscript::program;
use wait_timeout::ChildExt;

/// The most bytes of machine code that a program from a profile has had. One that audits
/// itself is some five times as large as it ships, and a reader takes no more than
/// [`program::MAX_PAYLOAD2`] of a program.
pub static LARGEST: AtomicUsize = AtomicUsize::new(0);

/// One build from a profile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    /// From the profile the script's own runs recorded: its guesses are
    /// of what the runs will see.
    Seen,
    /// From that profile with every operand site changed to tags it
    /// never saw ([`lying`]): its guesses are of what no run sees.
    Lies,
    /// From that profile made to lie about one held guess at a time
    /// ([`lying_about`]): one build for each of a sample of the
    /// registers the script's bodies hold on a guess ([`EACH`]). Every
    /// other guess is of what the runs see, so the one that fails
    /// leaves a body that holds the rest.
    Each,
    /// From the same lies as [`Side::Each`], one held guess at a time,
    /// with the bodies the plan itself makes (`--rule loops`) where
    /// that side has a body for every function ([`PLAN`]). A body made
    /// for every function is entered whatever its guesses do; the
    /// plan's is under the runtime's give-up rule, so these are the
    /// builds in which a guess that keeps failing closes its resume
    /// point and the bytecode has the loop back.
    Plan,
    /// From the recorded profile with marks ([`marking`]): every third
    /// resume point closed and a `left` at every guess's pc, so that
    /// the builds are made without the guesses, held registers and
    /// regions the marks take (decision 0010, section 5). Three builds
    /// a script ([`MARKS`]).
    Marks,
    /// From the recorded profile, as the plan builds the script (its
    /// typed entries and its bodies), with a seeded half of what the
    /// plan compiles left out ([`leaving_some_out`]), as `cig-cherry
    /// --auto` leaves out what does not pay: a function compiled where
    /// one it calls is not, and one that is not where what it calls is
    /// ([`SOME`]).
    SomeLeft,
    /// From the recorded profile without a third of its sites ([`of_a_part`]), as if no run had come
    /// there: what the program does elsewhere is known, and here it does something for the first
    /// time.
    Part,
}

/// The build of [`Side::SomeLeft`]: what it is called in a row, and the
/// folder its program is written in, after `prog-`.
pub const SOME: (&str, &str) = (
    "c (the plan's build from a profile, some functions left out)",
    "c-profile-some",
);

/// The builds of [`Side::Marks`]: what each is called in a row, the
/// folder its program is written in, after `prog-`, the rule
/// `cig-cherry` is asked for, and how many builds of every function
/// the profile says lost.
pub const MARKS: [(&str, &str, &str, u8); 3] = [
    (
        "c (from a profile with marks)",
        "c-profile-marks",
        "every",
        0,
    ),
    (
        "c (the plan's bodies, from a profile with marks)",
        "c-profile-marks-plan",
        "loops",
        0,
    ),
    (
        "c (from a profile with marks and two lost builds of every function)",
        "c-profile-marks-lost",
        "every",
        2,
    ),
];

/// The builds of [`Side::Plan`], one for each of [`EACH`]'s: what each
/// is called in a row, and the folder its program is written in, after
/// `prog-`.
pub const PLAN: [(&str, &str); 3] = [
    (
        "c (the plan's bodies, from a profile that lies about one held guess, the first of the sample)",
        "c-profile-plan-1",
    ),
    (
        "c (the plan's bodies, from a profile that lies about one held guess, the second of the sample)",
        "c-profile-plan-2",
    ),
    (
        "c (the plan's bodies, from a profile that lies about one held guess, the third of the sample)",
        "c-profile-plan-3",
    ),
];

/// The builds of [`Side::Each`], at most this many a script: what each
/// is called in a row, and the folder its program is written in, after
/// `prog-`.
pub const EACH: [(&str, &str); 3] = [
    (
        "c (from a profile that lies about one held guess, the first of the sample)",
        "c-profile-each-1",
    ),
    (
        "c (from a profile that lies about one held guess, the second of the sample)",
        "c-profile-each-2",
    ),
    (
        "c (from a profile that lies about one held guess, the third of the sample)",
        "c-profile-each-3",
    ),
];

/// Which of a script's `count` held guesses get a build of their own:
/// all of them up to [`EACH`]'s length, and past that the first, the
/// middle one and the last. The same for the same count.
pub fn sample(count: usize) -> Vec<usize> {
    if count <= EACH.len() {
        return (0..count).collect();
    }
    vec![0, count / 2, count - 1]
}

impl Side {
    /// What the build is called in a row.
    pub fn stage(self) -> &'static str {
        match self {
            Side::Seen => "c (from a profile)",
            Side::Lies => "c (from a profile that lies)",
            Side::Each => EACH[0].0,
            Side::Plan => PLAN[0].0,
            Side::Marks => MARKS[0].0,
            Side::SomeLeft => SOME.0,
            Side::Part => "c (from a profile of runs that came to a part of it)",
        }
    }

    /// The folder its program is written in, after `prog-`.
    pub fn folder(self) -> &'static str {
        match self {
            Side::Seen => "c-profile",
            Side::Lies => "c-profile-lies",
            Side::Each => EACH[0].1,
            Side::Plan => PLAN[0].1,
            Side::Marks => MARKS[0].1,
            Side::SomeLeft => SOME.1,
            Side::Part => "c-profile-part",
        }
    }
}

/// The builds `DIFF_PROFILE` names: `seen`, `lies`, `each`, `plan`,
/// `marks`, `some`, `part`, or several with commas between. Unset, none. A word it does not know stops the suite,
/// and so does asking where the builds cannot be made: neither may pass
/// for a run.
pub fn sides(native_loads_here: bool, as_cigar: bool) -> Vec<Side> {
    let Ok(asked) = std::env::var("DIFF_PROFILE") else {
        return Vec::new();
    };
    let sides: Vec<Side> = asked
        .split(',')
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(|word| match word {
            "seen" => Side::Seen,
            "lies" => Side::Lies,
            "each" => Side::Each,
            "plan" => Side::Plan,
            "marks" => Side::Marks,
            "some" => Side::SomeLeft,
            "part" => Side::Part,
            other => {
                panic!("DIFF_PROFILE names `{other}`: seen, lies, each, plan, marks, some or part")
            }
        })
        .collect();
    if sides.is_empty() {
        return sides;
    }
    assert!(
        native_loads_here,
        "DIFF_PROFILE is `{asked}`, and native code does not load on this machine: a build from a profile runs on Linux and macOS, on x86-64 and aarch64, and on Windows on x86-64"
    );
    assert!(
        !as_cigar,
        "DIFF_PROFILE is `{asked}` under DIFF_AS: the profile is recorded from the `.cig`, which that run does not build"
    );
    sides
}

/// The compiler the builds from a profile are made with: this build's
/// `cig-cherry`, and the back end it is asked for.
#[derive(Clone, Copy)]
pub struct Compiler<'a> {
    pub cherry: &'a Path,
    pub back_end: &'a str,
}

/// The bodies `cig-cherry` makes of `module` with a body for every
/// function, for this machine: the section's bytes. With a profile, the
/// profile goes after the module on standard input and its length to
/// `--profile`. It is started as `cig cherry warm` starts it, with an
/// empty environment, and stopped after two minutes.
///
/// `Err` says what it was asked and what it answered: a status other
/// than 0 (3 with both hashes in its line, for a profile of another
/// module), or no section.
pub fn bodies(
    cherry: &Compiler,
    module: &[u8],
    profile: Option<&Profile>,
) -> Result<Vec<u8>, String> {
    let section = bodies_by(cherry, module, profile, "every")?;
    if section.is_empty() {
        return Err(
            "cig-cherry bodies --rule every answered nothing, where every function gets a body"
                .to_string(),
        );
    }
    Ok(section)
}

/// [`bodies`] under `rule`, the word `cig-cherry` takes: `every`, or
/// `loops`, the plan's own rule, under which the answer is empty when
/// the plan gives no function a body.
pub fn bodies_by(
    cherry: &Compiler,
    module: &[u8],
    profile: Option<&Profile>,
    rule: &str,
) -> Result<Vec<u8>, String> {
    let arch = match cig_native::Arch::host() {
        Some(cig_native::Arch::X86_64) => "x86-64",
        Some(cig_native::Arch::Aarch64) => "aarch64",
        None => return Err("cig-cherry compiles for no machine like this one".to_string()),
    };
    let mut input = module.to_vec();
    let mut args = vec!["bodies", "--arch", arch, "--rule", rule];
    args.extend(["--backend", cherry.back_end]);
    let count;
    if let Some(profile) = profile {
        let bytes = profile
            .to_bytes()
            .map_err(|refused| format!("the profile has no bytes: {refused}"))?;
        count = bytes.len().to_string();
        input.extend_from_slice(&bytes);
        args.extend(["--profile", count.as_str()]);
    }
    let asked = format!("cig-cherry {}", args.join(" "));
    let mut child = Command::new(cherry.cherry)
        .args(&args)
        .env_clear()
        // What it gives up is an error, as in this process.
        .env("CIGCOMPILE_REFUSED", "error")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{asked} did not start: {e}"))?;
    let mut stdin = child.stdin.take().expect("a pipe");
    let mut stdout = child.stdout.take().expect("a pipe");
    let mut stderr = child.stderr.take().expect("a pipe");
    // A run that ends before it reads closes the pipe: not this side's
    // failure.
    let feed = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let out = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = stdout.read_to_end(&mut b);
        b
    });
    let err = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = stderr.read_to_end(&mut b);
        b
    });
    let status = match child.wait_timeout(Duration::from_secs(120)) {
        Ok(Some(status)) => status,
        Ok(None) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{asked} did not finish in 120 seconds"));
        }
        Err(e) => return Err(format!("{asked} could not be waited for: {e}")),
    };
    let _ = feed.join();
    let section = out.join().unwrap_or_default();
    let said = String::from_utf8_lossy(&err.join().unwrap_or_default()).to_string();
    if status.code() != Some(0) {
        return Err(format!(
            "{asked} ended with {:?}: {}",
            status.code(),
            said.trim_end()
        ));
    }
    match audits() && !section.is_empty() {
        true => audited(module, profile, rule),
        false => Ok(section),
    }
}

/// Whether the builds that hold registers are audited (`DIFF_AUDIT=1`): what the
/// generator says that the frame has, or a list or a map, is looked at where it
/// is used. Any other word than `1` and `0` stops the suite.
pub fn audits() -> bool {
    match std::env::var("DIFF_AUDIT").as_deref() {
        Err(_) | Ok("0") => false,
        Ok("1") => true,
        Ok(other) => panic!("DIFF_AUDIT is `{other}`: 1, or 0 as when it is unset"),
    }
}

/// The mode of the suite's builds that hold registers.
fn held() -> cig_codegen::Mode {
    match audits() {
        true => cig_codegen::Mode::WalkedAudited,
        false => cig_codegen::Mode::SHIPS,
    }
}

/// What the generator says of a function whose machine frame is too large.
const TOO_LARGE: &str = "its body's frame is larger than";

/// The section [`bodies_by`] asks `cig-cherry` for, audited. No option
/// of `cig-cherry` makes one: it comes from the generator this suite is
/// linked with, which is the one `cig-cherry` has.
fn audited(module: &[u8], profile: Option<&Profile>, rule: &str) -> Result<Vec<u8>, String> {
    let arch = cig_native::Arch::host().ok_or("no machine like this one")?;
    let rule = match rule {
        "every" => cig_codegen::Rule::Every,
        _ => cig_codegen::Rule::Loops,
    };
    let parsed = bc::parse_module(module).map_err(|e| format!("not a module: {e}"))?;
    let hash = bc::module_hash(module).ok_or("a module with no header")?;
    let verified = bc::verify_module(&parsed).map_err(|e| format!("not verified: {e}"))?;
    let made = cig_codegen::body_section_as(&verified, hash, rule, arch, held(), profile)
        .map_err(|e| format!("the audited build failed: {e}"))?;
    // Under this rule every function has a body, but one whose machine frame
    // would be too large, and one that the profile's marks left no way into. Any
    // other the generator gives up is a defect of its, which a run would never
    // show: the function is the bytecode's then.
    let is_right = |f: &&cig_codegen::BodyOutcome| {
        f.why.contains(TOO_LARGE) || (f.weighed && !f.narrowed.is_empty())
    };
    let mut left = made.report.iter().filter(|f| !f.compiled);
    let given_up = left.find(|f| !is_right(f));
    if let Some(f) = given_up.filter(|_| rule == cig_codegen::Rule::Every) {
        return Err(format!("function {} got no body: {}", f.func, f.why));
    }
    Ok(made.bytes)
}

/// The seed of a script's build with some functions left out: the first
/// eight bytes of the sha256 of its name. A script has the same seed in
/// every run, so a run repeats, and the suite prints it with what was
/// left out.
pub fn seed_of(script: &str) -> u64 {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(script.as_bytes());
    u64::from_le_bytes(hash[..8].try_into().expect("eight bytes"))
}

/// `seen` without a third of its sites, chosen by their functions and pcs and the `seed`: no run came
/// to these instructions. Real runs miss a whole branch, and here it's any instruction. So in every
/// script there are some that go by the runs, and beside them some that can't.
pub fn of_a_part(seen: &Profile, seed: u64) -> Profile {
    let mut part = seen.clone();
    for f in &mut part.functions {
        let its = seed ^ u64::from(f.index).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let drawn = |pc: u32| (its ^ u64::from(pc)).wrapping_mul(0xbf58_476d_1ce4_e5b9) >> 32;
        f.sites.retain(|site| drawn(site.pc) % 3 != 0);
    }
    part
}

/// Whether the build of `seed` leaves `func` out in `round` of the
/// generator's making and judging: one bit of the sha256 of the three,
/// so half of what is asked about goes, and the answer is drawn again
/// in each round, as the rule of volume weighs again what a round
/// changed.
pub fn left_out(seed: u64, round: u32, func: u32) -> bool {
    use sha2::{Digest, Sha256};
    let mut said = Sha256::new();
    said.update(seed.to_le_bytes());
    said.update(round.to_le_bytes());
    said.update(func.to_le_bytes());
    said.finalize()[0] & 1 == 1
}

/// The index of the function named `name` in a module's bytes, as the
/// VM numbers its functions; `None` where the module does not read or
/// has no such function.
pub fn index_of(module: &[u8], name: &str) -> Option<u32> {
    let parsed = bc::parse_module(module).ok()?;
    in_order(&parsed)
        .iter()
        .zip(0u32..)
        .find(|(f, _)| f.name == name)
        .map(|(_, at)| at)
}

/// A script built as the plan builds it, with what `left_out` names
/// left out ([`leaving_some_out`]).
pub struct Partly {
    /// The module the script lowers to, under the name `""`.
    pub module: Vec<u8>,
    /// The section's bytes; empty where it holds no entry and no body.
    pub section: Vec<u8>,
    /// The functions in the section, by their index in the module.
    pub kept: Vec<u32>,
    /// What was told to go: the round and the function, in the order
    /// the generator asked.
    pub told: Vec<(u32, u32)>,
}

/// The script lowered as `cig run` lowers it, for the generator.
fn lowered(source: &str) -> Result<cigscript::lower::Lowered, String> {
    let program = cigscript::syntax::parse(source)
        .map_err(|d| format!("the script does not parse here: {}", d.message))?;
    cigscript::lower::lowered_with_cir(&program, "", cigscript::lower::DEFAULT_LEVEL)
        .map_err(|stop| format!("the script is not lowered here: {}", stop.what))
}

/// A section's bytes, or none where it holds no entry and no body: what
/// a build with nothing compiled is.
fn bytes_of(made: &cig_codegen::ScriptSection) -> Result<Vec<u8>, String> {
    if made.section.entries.is_empty() && made.section.bodies.is_empty() {
        return Ok(Vec::new());
    }
    made.section
        .to_bytes()
        .map_err(|e| format!("the section's writer refused: {e}"))
}

/// The generator's call, with a panic under it (Cranelift's) made an
/// error of the row.
fn generated<T>(
    what: &str,
    make: impl FnOnce() -> Result<T, cig_codegen::Error>,
) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(make))
        .map_err(|_| format!("the generator panicked {what}"))?
        .map_err(|e| format!("the generator failed {what}: {e:?}"))
}

/// The section the plan makes of `source` from `profile`: its typed
/// entries and the bodies its rule gives, what `cig-cherry entries
/// --profile` answers. Empty where the plan compiles nothing.
pub fn the_plans(source: &str, profile: &Profile) -> Result<Vec<u8>, String> {
    let lowered = lowered(source)?;
    let Some(arch) = cig_native::Arch::host() else {
        return Err("the generator compiles for no machine like this one".to_string());
    };
    let made = generated("under the plan's rule", || {
        cig_codegen::script_section_from(
            &lowered,
            arch,
            cig_native::Rule::Loops,
            held(),
            Some(profile),
        )
    })?;
    bytes_of(&made)
}

/// `source` built as the plan builds it from `profile`, with the
/// functions `left_out(round, function)` names left out, as the rule of
/// volume leaves out what does not pay: the generator is asked through
/// the way in it keeps for this suite
/// (`cig_codegen::script_section_leaving`), and says which functions it
/// asked about. The profile has to be of the module the script lowers
/// to.
pub fn leaving_some_out(
    source: &str,
    profile: &Profile,
    left_out: &(dyn Fn(u32, u32) -> bool + Sync),
) -> Result<Partly, String> {
    let lowered = lowered(source)?;
    if bc::module_hash(&lowered.bytes) != Some(profile.module) {
        return Err(
            "the profile is of another module than the one the script lowers to here".to_string(),
        );
    }
    let Some(arch) = cig_native::Arch::host() else {
        return Err("the generator compiles for no machine like this one".to_string());
    };
    let told = std::sync::Mutex::new(Vec::new());
    let (made, judged) = generated("with some functions left out", || {
        cig_codegen::script_section_leaving(&lowered, arch, held(), profile, &|round, func| {
            let goes = left_out(round, func);
            if goes {
                told.lock().expect("no panic").push((round, func));
            }
            goes
        })
    })?;
    let section = bytes_of(&made)?;
    let mut kept: Vec<u32> = match section.is_empty() {
        true => Vec::new(),
        false => judged
            .functions
            .iter()
            .filter(|w| w.compiled)
            .map(|w| w.func)
            .collect(),
    };
    kept.sort_unstable();
    // Functions are made side by side, and asked about so.
    let mut told = told.into_inner().expect("no panic");
    told.sort_unstable();
    Ok(Partly {
        module: lowered.bytes,
        section,
        kept,
        told,
    })
}

/// Whether `section`, the build `cig-cherry` made under the plan's rule
/// from `lie`, runs a site of the lied-about guess as machine code: an
/// instruction that reads the register `guess` names, which the body
/// holds as the lie says, has an inline form there. Then the guess is
/// compared where that code runs, and fails.
///
/// The plan is not in a section, so the generator is asked for it here
/// as `cig-cherry` asks it (the same module, rule and profile, and the
/// suite's own mode, [`held`]; its report names the pcs it gave machine
/// code, `BodyOutcome::native`), and what it compiles is held to the
/// section's code: a build this does not reproduce byte for byte counts
/// for nothing.
pub fn runs_a_site_native(
    module: &bc::Module,
    lie: &Profile,
    guess: &cig_codegen::HeldGuess,
    section: &[u8],
) -> Result<bool, String> {
    if section.is_empty() {
        return Ok(false);
    }
    let read = Section::parse(section)
        .map_err(|e| format!("the section built under the plan's rule does not read: {e}"))?;
    let Some(arch) = cig_native::Arch::host() else {
        return Ok(false);
    };
    let made = cig_codegen::bodies_from(module, cig_native::Rule::Loops, arch, held(), Some(lie))
        .map_err(|e| format!("the generator made no bodies under the plan's rule: {e:?}"))?;
    if made.code != read.code {
        return Ok(false);
    }
    Ok(made.report.iter().any(|body| {
        body.func == guess.func && guess.sites.iter().any(|(pc, _)| body.native.contains(pc))
    }))
}

/// A module's functions in the order the VM numbers them, which is the
/// order a profile's records name them in: the top level, then each
/// function's children after it.
fn in_order(module: &bc::Module) -> Vec<&bc::Function> {
    fn push<'a>(f: &'a bc::Function, out: &mut Vec<&'a bc::Function>) {
        out.push(f);
        for child in &f.children {
            push(child, out);
        }
    }
    let mut out = Vec::new();
    push(&module.main, &mut out);
    out
}

/// Every tag, the ones an inline form reads first: the order a lie
/// about an arithmetic or comparison operand is taken from.
const NUMBERS_FIRST: [u8; 11] = [
    value::INT,
    value::FLOAT,
    value::NULL,
    value::BOOL,
    value::STR,
    value::LIST,
    value::MAP,
    value::FUNC,
    value::BUILTIN,
    value::MODULE,
    value::CHAIN,
];

/// The same with a list first: the order a lie about the object of an
/// index is taken from, so that a site that saw a map or a string says
/// it saw a list, the one object an index is guessed for.
const LIST_FIRST: [u8; 11] = [
    value::LIST,
    value::MAP,
    value::STR,
    value::INT,
    value::FLOAT,
    value::NULL,
    value::BOOL,
    value::FUNC,
    value::BUILTIN,
    value::MODULE,
    value::CHAIN,
];

/// One tag `seen` does not hold: the first of `order` that is not in
/// it. A set with no tag says nothing (a negation's right side), and
/// stays so; a set of every tag has no tag it never saw, and stays so
/// too.
fn never_seen(seen: TagSet, order: &[u8]) -> TagSet {
    if seen.is_empty() {
        return seen;
    }
    order
        .iter()
        .find(|tag| !seen.has(**tag))
        .and_then(|tag| TagSet::of(*tag))
        .unwrap_or(seen)
}

/// `seen`, which has several tags, without the one that `n` counts to.
fn without_one(seen: TagSet, n: u32) -> TagSet {
    let tags: Vec<u8> = (0..value::TAG_COUNT).filter(|tag| seen.has(*tag)).collect();
    let gone = tags[n as usize % tags.len()];
    let left = tags.iter().filter(|tag| **tag != gone);
    left.filter_map(|tag| TagSet::of(*tag))
        .fold(TagSet::NONE, TagSet::join)
}

/// `seen` with every operand site changed to say, of one of its two
/// sides, what that side never saw: that side becomes one tag it did not
/// hold, and the other keeps what was seen. The side is the left (an
/// index's object) at an even pc and the right (an index's key) at an
/// odd one, so that of the guesses compiled from it some fail at their
/// first test and some pass it and fail at the second, or at the test of
/// an index's object. A negation has no right side and lies on its left.
/// The tag is the first unseen one an inline form reads, so that the lie
/// gives a guess wherever one can be given: a float where ints were
/// seen, an int where floats or strings were; and at an index, a list
/// where a map or a string was read. The guesses compiled from it then
/// fail every time they run.
///
/// A side that saw several tags loses one of them instead at every other
/// pair of pcs, as if the run the profile is of had seen less than this
/// one: code that takes the tags for all there are is wrong once the
/// missing one comes.
///
/// A call's record names another function in place of the one that was
/// called ([`others_called`]): the one that it names may be compiled into
/// the caller, and then a call of any other has to be told from it.
///
/// How the lists lay is a lie wherever there still are any ([`another_way`]).
///
/// A field's record says maps of one shape that nobody met, and that the
/// field is in it. A method's says one kind of receiver that wasn't there. A
/// lean body takes both at their word (cig-compile's decision 0047), and
/// leaves with whatever comes. `module` is the module the profile is of,
/// read for which instruction each pc holds.
pub fn lying(seen: &Profile, module: &bc::Module) -> Profile {
    let functions = in_order(module);
    let mut lies = seen.clone();
    for f in &mut lies.functions {
        let code = functions
            .get(f.index as usize)
            .and_then(|function| bc::instr::decode_table(&function.instrs).ok())
            .map(|(_, code)| code);
        for site in &mut f.sites {
            let d = code
                .as_ref()
                .and_then(|code| code.get(site.pc as usize).copied().flatten());
            let (left, right, lists) = match &mut site.seen {
                Seen::Operands { left, right, lists } => (left, right, lists),
                Seen::Call { callees, .. } => {
                    others_called(callees, site.pc, &functions);
                    continue;
                }
                Seen::Field { shapes, more } => {
                    let name = d.and_then(|d| field_of(functions[f.index as usize], &d));
                    (*shapes, *more) = (vec![another_shape(shapes, name)], false);
                    continue;
                }
                Seen::Method { receiver, lists } => {
                    *receiver = never_seen(*receiver, &LIST_FIRST);
                    *lists = another_way(*receiver, *lists, site.pc);
                    continue;
                }
            };
            let op = d.map(|d| d.op);
            let object = match op {
                Some(bc::Op::GETINDEX | bc::Op::SETINDEX) => &LIST_FIRST,
                _ => &NUMBERS_FIRST,
            };
            let (side, order) = match right.is_empty() || site.pc % 2 == 0 {
                true => (&mut *left, object),
                false => (right, &NUMBERS_FIRST),
            };
            *side = match side.len() {
                2.. if site.pc % 4 < 2 => without_one(*side, site.pc / 4),
                _ => never_seen(*side, order),
            };
            *lists = another_way(*left, *lists, site.pc);
        }
    }
    lies
}

/// A way in which none of the lists lay that a site met, which says that it saw `of`: none where that
/// is no list. The one that `n` counts to goes first.
fn another_way(of: TagSet, lay: Lists, n: u32) -> Lists {
    let all = [Lists::VALUES, Lists::INTS, Lists::FLOATS, Lists::BOOLS];
    let from = n as usize / 2 % all.len();
    let mut others = (all.iter().cycle().skip(from).take(all.len())).filter(|way| !lay.has(**way));
    let is_there = of.has(value::LIST);
    others
        .next()
        .filter(|_| is_there)
        .map_or(Lists::NONE, |way| *way)
}

/// The field that the instruction reads or writes.
fn field_of<'a>(function: &'a bc::Function, d: &bc::DecodedInstr) -> Option<&'a str> {
    let name = match d.op {
        bc::Op::GETFIELD => d.c,
        bc::Op::SETFIELD => d.b_u,
        _ => return None,
    };
    match function.constants.get(name as usize) {
        Some(bc::Constant::Str(name)) => Some(name),
        _ => None,
    }
}

/// A shape that no script here makes, like the first of `shapes` otherwise, and with the field
/// `name`: where a run saw it being added the lie is that it was there.
fn another_shape(shapes: &[Vec<String>], name: Option<&str>) -> Vec<String> {
    let mut keys = vec!["nobody has this key".to_string()];
    keys.extend(shapes.first().into_iter().flatten().cloned());
    if let Some(name) = name.filter(|name| !keys.iter().any(|key| key == name)) {
        keys.push(name.to_string());
    }
    keys
}

/// What a run that called other functions would have seen at the call at `pc`: in
/// place of the only one, another that takes as many arguments, where the program has
/// one; and of several, one less.
fn others_called(callees: &mut Vec<u32>, pc: u32, functions: &[&bc::Function]) {
    let [only] = callees[..] else {
        if !callees.is_empty() {
            callees.remove(pc as usize / 4 % callees.len());
        }
        return;
    };
    let takes = |func: u32| functions.get(func as usize).map(|f| f.arity);
    // The first is the program itself, which nobody calls.
    let others: Vec<u32> = (1..functions.len() as u32)
        .filter(|func| *func != only && takes(*func) == takes(only))
        .collect();
    if !others.is_empty() {
        callees[0] = others[pc as usize % others.len()];
    }
}

/// The tag a lie about a register held as `tag` names: a float where an
/// int was seen, and an int where a float or a bool was. Each is a tag
/// a machine register holds, so the lie is held too.
fn other_held_tag(tag: u8) -> u8 {
    match tag {
        value::INT => value::FLOAT,
        _ => value::INT,
    }
}

/// `seen` made to lie about one held guess: at every operand site that
/// reads the register `guess` names, the side that reads it says the one
/// tag [`other_held_tag`] gives, and everything else says what was
/// seen. The generator then holds that register as a type no run gives
/// it, and every other register as before: where the register comes
/// from the frame, or is written, the body leaves on that one guess
/// with the rest held (cig-compile's decision 0010, sections 3 and 4).
pub fn lying_about(seen: &Profile, guess: &cig_codegen::HeldGuess) -> Profile {
    let lie = TagSet::of(other_held_tag(guess.tag)).expect("a tag there is");
    let mut lies = seen.clone();
    for f in lies.functions.iter_mut().filter(|f| f.index == guess.func) {
        for site in &mut f.sites {
            let Seen::Operands { left, right, lists } = &mut site.seen else {
                continue;
            };
            if guess.sites.contains(&(site.pc, false)) {
                *left = lie;
            }
            if guess.sites.contains(&(site.pc, true)) {
                *right = lie;
            }
            if !left.has(value::LIST) {
                *lists = Lists::NONE;
            }
        }
    }
    lies
}

/// `seen` with marks, as runs on native code that lost would leave
/// them, and how many it holds: **every third resume point is closed**
/// (of the ways in a body has under either rule, counted through the
/// module's functions in order, the first of them among the closed),
/// and **every guess's pc has a `left`** (each site that reads a
/// register the bodies hold on a guess, and each site with an operand
/// guess). `lost` is what every function's record says of its lost
/// builds. A function the profile has no record of gets one, as a run
/// that reached it would have left.
///
/// The marks are under no maker's name, as a compiler is handed them.
pub fn marking(seen: &Profile, module: &bc::Module, lost: u8) -> (Profile, usize) {
    use cig_codegen::{built_from, Mode};
    use cig_native::profile::{Bucket, Function, Left};
    use std::collections::{BTreeMap, BTreeSet};
    let mut closed: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut left: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut nth = 0usize;
    let every = built_from(module, cig_native::Rule::Every, Mode::SHIPS, Some(seen));
    let plan = built_from(module, cig_native::Rule::Loops, Mode::SHIPS, Some(seen));
    for (every, plan) in every.iter().zip(&plan) {
        let ways: BTreeSet<u32> = every.resumes.iter().chain(&plan.resumes).copied().collect();
        for pc in ways {
            if nth.is_multiple_of(3) {
                closed.entry(every.func).or_default().insert(pc);
            }
            nth += 1;
        }
        left.entry(every.func)
            .or_default()
            .extend(every.guessed.iter().copied());
        // Where a call written in place goes on: what it gave may rest on a
        // guess of the callee's.
        let after = |pc: &u32| every.resumes.iter().find(|at| *at > pc).copied();
        left.entry(every.func)
            .or_default()
            .extend(every.in_place.iter().filter_map(after));
    }
    for guess in cig_codegen::held_guesses(module, seen) {
        left.entry(guess.func)
            .or_default()
            .extend(guess.sites.iter().map(|(pc, _)| *pc));
    }
    let mut marked = seen.clone();
    let mut count = 0;
    for func in 0..every.len() as u32 {
        let closed = closed.remove(&func).unwrap_or_default();
        let left = left.remove(&func).unwrap_or_default();
        if closed.is_empty() && left.is_empty() && lost == 0 {
            continue;
        }
        let at = match marked.functions.iter().position(|f| f.index == func) {
            Some(at) => at,
            None => {
                marked.functions.push(Function::new(func, Bucket::Reached));
                marked.functions.len() - 1
            }
        };
        let record = &mut marked.functions[at];
        count += closed.len() + left.len();
        record.closed = closed.into_iter().collect();
        record.left = left.into_iter().map(|pc| Left { pc, count: 1 }).collect();
        record.lost = lost;
    }
    (marked, count)
}

/// How many calls the bodies made of `module` under `rule` from `seen` have
/// in place: a function's machine code where the call was.
pub fn in_place(module: &bc::Module, seen: &Profile, rule: cig_native::Rule) -> usize {
    let built = cig_codegen::built_from(module, rule, cig_codegen::Mode::SHIPS, Some(seen));
    let calls = built.iter().map(|of| of.in_place.len() + of.placed.len());
    calls.sum()
}

/// Whether the generator, handed `lie` (what [`lying_about`] made of a
/// profile and `guess`), still holds the register `guess` names, as the
/// type the lie says: the same function, register and reading sites,
/// with the other tag. A lie that only made the generator drop the
/// guess changes the code as well, and is no build of a held guess
/// that fails.
pub fn holds_the_lie(module: &bc::Module, lie: &Profile, guess: &cig_codegen::HeldGuess) -> bool {
    let told = other_held_tag(guess.tag);
    cig_codegen::held_guesses(module, lie).iter().any(|held| {
        held.func == guess.func
            && held.reg == guess.reg
            && held.sites == guess.sites
            && held.tag == told
    })
}

/// Whether `section`, compiled from a profile, differs from `plain`,
/// compiled from none, and only in its code: the same bodies, of the same
/// functions, with the same resume points. A profile changes which form
/// an instruction is compiled to and nothing else, but that it can write so
/// many calls in place that the machine frame is too large for a body. A body the generator
/// left out (its error is a line of the report, not a failure) would run
/// on bytecode and still count as a build that guessed, so that is an
/// error of the row, and so is a section that does not read.
pub fn changed_code_alone(
    (module, profile): (&[u8], &Profile),
    plain: &[u8],
    section: &[u8],
) -> Result<bool, String> {
    if plain.is_empty() || section.is_empty() {
        return match plain.is_empty() == section.is_empty() {
            true => Ok(false),
            false => Err(
                "one of the builds from no profile and from the profile compiled nothing, and the other compiled bodies"
                    .to_string(),
            ),
        };
    }
    let read = |bytes: &[u8], which: &str| {
        Section::parse(bytes)
            .map_err(|e| format!("the section built from {which} does not read: {e}"))
    };
    let (from_none, from_profile) = (read(plain, "no profile")?, read(section, "the profile")?);
    let shape = |s: &Section| {
        s.bodies
            .iter()
            .map(|b| (b.func, b.resumes.clone()))
            .collect::<Vec<_>>()
    };
    let (plain, seen) = (shape(&from_none), shape(&from_profile));
    // Each body `seen` has, as the other has it.
    let mut others = seen.iter().filter(|body| !plain.contains(body));
    if let Some((func, resumes)) = others.next() {
        let was = plain.iter().find(|(f, _)| f == func).map(|(_, at)| at);
        return Err(format!(
            "function {func} has a body with resume points at {resumes:?} in the build from the profile, and at {was:?} in the one from no profile, where a profile changes only the code"
        ));
    }
    if seen.len() < plain.len() {
        let left: Vec<u32> = plain
            .iter()
            .filter(|(f, _)| seen.iter().all(|(other, _)| f != other))
            .map(|(f, _)| *f)
            .collect();
        too_large_for_a_body(module, profile, &left)?;
    }
    Ok(from_none.code != from_profile.code)
}

/// The functions `left` have no body in the build of `module` from `profile`
/// for the one reason there may be for it.
fn too_large_for_a_body(module: &[u8], profile: &Profile, left: &[u32]) -> Result<(), String> {
    let arch = cig_native::Arch::host().ok_or("no machine like this one")?;
    let parsed = bc::parse_module(module).map_err(|e| format!("not a module: {e}"))?;
    let every = cig_codegen::Rule::Every;
    let made = cig_codegen::bodies_from(&parsed, every, arch, held(), Some(profile))
        .map_err(|e| format!("the build failed: {e}"))?;
    for f in made.report.iter().filter(|f| left.contains(&f.func)) {
        if f.compiled || !f.why.contains(TOO_LARGE) {
            return Err(format!(
                "function {} got no body from the profile: {:?}",
                f.func, f.why
            ));
        }
    }
    Ok(())
}

/// The stage b program at `from`, written at `to` as a stage c program
/// around `module` and `native`: the same runtime, record and script,
/// its `bytecode` section replaced by `module` and a `native` section
/// added after it, as `cigcompile build --stage c` lays one out.
///
/// The module is not the one the program was built with: a program's
/// module is lowered under its script's file name, and the module a
/// profile names is the one `cig run` keeps, lowered under `""`. The
/// two hold the same functions and the same code, and differ in that
/// name and so in their hash; the VM reads the name for nothing.
///
/// What was written is read back and held to what was asked for.
pub fn program_with(from: &Path, module: &[u8], native: &[u8], to: &Path) -> Result<(), String> {
    let said = |what: &str, e: &dyn std::fmt::Display| format!("{what} {}: {e}", from.display());
    let mut f = std::fs::File::open(from).map_err(|e| said("could not open", &e))?;
    let loaded = program::read(&mut f)
        .map_err(|e| said("could not read the program", &e))?
        .ok_or_else(|| format!("{} is no program", from.display()))?;
    let record = loaded
        .record()
        .ok_or_else(|| format!("{} is a format 1 program", from.display()))?;
    if record.stage != program::Stage::B {
        return Err(format!(
            "{} is a stage {} program, and a stage b program was expected",
            from.display(),
            record.stage.as_str()
        ));
    }
    let source = loaded
        .source(&mut f)
        .map_err(|e| said("could not read the script of", &e))?;
    let mut build = program::Build::new(
        &record.name,
        &record.file,
        &source,
        &record.compiler,
        &record.target,
    );
    build.cig = record.cig.clone();
    build.stage = program::Stage::C;
    build.opt = record.opt.clone();
    build.own_flags = record.own_flags;
    for entry in loaded.table() {
        let id = entry.id();
        if id == "source" {
            continue;
        }
        let bytes = match id {
            "bytecode" => module.to_vec(),
            _ => loaded
                .body(&mut f, id)
                .map_err(|e| said("could not read a section of", &e))?,
        };
        let encoding = entry
            .encoding()
            .ok_or_else(|| format!("section `{id}` of {} has no encoding", from.display()))?;
        build.sections.push(program::Section {
            id: id.to_string(),
            version: entry.version,
            encoding,
            required: entry.required(),
            bytes,
        });
    }
    LARGEST.fetch_max(native.len(), Ordering::Relaxed);
    build.sections.push(program::Section {
        id: program::NATIVE_SECTION.to_string(),
        version: cig_native::VERSION as u16,
        encoding: program::Encoding::Stored,
        required: false,
        bytes: native.to_vec(),
    });
    let mut runtime = vec![0u8; loaded.start as usize];
    {
        use std::io::{Seek, SeekFrom};
        f.seek(SeekFrom::Start(0))
            .and_then(|_| f.read_exact(&mut runtime))
            .map_err(|e| said("could not read the runtime of", &e))?;
    }
    let bytes = program::append2(&runtime, &build)
        .map_err(|e| format!("the program is not one a reader takes: {e}"))?;
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(to, &bytes).map_err(|e| format!("{}: {e}", to.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", to.display()))?;
    }
    // Read back: a stage c program that holds this module and this
    // native code, and the script it had.
    let mut back = std::fs::File::open(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let written = program::read(&mut back)
        .map_err(|e| format!("the program written does not read: {e}"))?
        .ok_or("the program written is no program")?;
    let held = written.stage() == program::Stage::C
        && written.bytecode(&mut back).ok().as_deref() == Some(module)
        && written
            .body(&mut back, program::NATIVE_SECTION)
            .ok()
            .as_deref()
            == Some(native)
        && written.source(&mut back).ok().as_deref() == Some(source.as_str());
    match held {
        true => Ok(()),
        false => Err(format!(
            "{} does not hold the module, the native code and the script it was written with",
            to.display()
        )),
    }
}

/// What [`lying`] is held to, before any script is built from one: at
/// every operand site one side is one tag that side never saw, of the
/// kind that gives a guess, or several it saw without one of them, and the
/// other is what was seen (the left lies at an even pc, the right at an odd
/// one, a negation on its left); a field's record says one shape that isn't
/// anybody's, a method's another kind of receiver, and a call's another function.
pub fn knows_a_profile_that_lies() {
    use cig_native::profile::{Bucket, Function, Site};
    let function = |instrs: Vec<bc::Instr>| bc::Function {
        name: String::new(),
        kind: bc::FuncKind::Main,
        reg_count: 4,
        arity: 0,
        requires_burn: false,
        upvalues: Vec::new(),
        constants: Vec::new(),
        children: Vec::new(),
        callees: Vec::new(),
        lists: Vec::new(),
        regions: Vec::new(),
        handlers: Vec::new(),
        instrs,
        span_base: bc::SpanBase::default(),
        lines: Vec::new(),
        region_rows: Vec::new(),
    };
    let mut main = function(vec![
        bc::Instr::abc(bc::Op::ADD, 2, 0, 1),
        bc::Instr::abc(bc::Op::GETINDEX, 2, 0, 1),
        bc::Instr::abc(bc::Op::NOP, 0, 0, 0),
        bc::Instr::abc(bc::Op::NEG, 2, 0, 0),
        bc::Instr::abc(bc::Op::GETFIELD, 2, 0, 0),
        bc::Instr::abc(bc::Op::SETFIELD, 0, 0, 1),
        bc::Instr::abc(bc::Op::CALLM, 2, 0, 0),
        bc::Instr::abc(bc::Op::RET, 2, 0, 0),
    ]);
    main.constants = vec![bc::Constant::Str("x".to_string())];
    main.children = vec![function(vec![
        bc::Instr::abc(bc::Op::SETINDEX, 0, 1, 2),
        bc::Instr::abc(bc::Op::LT, 2, 0, 1),
        bc::Instr::abc(bc::Op::EQ, 2, 0, 1),
        bc::Instr::abc(bc::Op::EQ, 2, 0, 1),
        bc::Instr::abc(bc::Op::EQ, 2, 0, 1),
        bc::Instr::abc(bc::Op::RET, 2, 0, 0),
    ])];
    let module = bc::Module {
        source_name: String::new(),
        main,
    };
    let (int, float, text) = (TagSet::INT, TagSet::FLOAT, TagSet::STR);
    let three = int.join(float).join(text);
    let (list, map, none) = (TagSet::LIST, TagSet::MAP, TagSet::NONE);
    let operands = |pc: u32, left: TagSet, right: TagSet| Site {
        pc,
        seen: Seen::Operands {
            left,
            right,
            lists: Lists::NONE,
        },
    };
    let field = |pc: u32, shapes: &[&[&str]]| Site {
        pc,
        seen: Seen::Field {
            shapes: { shapes.iter() }
                .map(|keys| keys.iter().map(|key| key.to_string()).collect())
                .collect(),
            more: false,
        },
    };
    let method = |receiver: TagSet| Site {
        pc: 6,
        seen: Seen::Method {
            receiver,
            lists: Lists::NONE,
        },
    };
    let nobodys = "nobody has this key";
    let record = |index: u32, sites: Vec<Site>| Function {
        sites,
        ..Function::new(index, Bucket::Reached)
    };
    let seen = Profile {
        functions: vec![
            record(
                0,
                vec![
                    operands(0, int, int),
                    operands(1, map, text),
                    operands(3, float, none),
                    field(4, &[&["x"], &["y", "x"]]),
                    field(5, &[&["y"]]),
                    method(list),
                ],
            ),
            record(
                1,
                vec![
                    operands(0, list, int),
                    operands(1, int.join(float), text),
                    operands(2, three, int),
                    operands(4, three, int),
                ],
            ),
        ],
        ..Profile::new([3; 32], 0, 0, 0)
    };
    let want = Profile {
        functions: vec![
            record(
                0,
                vec![
                    // Ints were added; at an even pc the left lies: a
                    // float beside the int that was seen.
                    operands(0, float, int),
                    // A map was read by a string; at an odd pc the key
                    // lies: the map, read by an int.
                    operands(1, map, int),
                    // A float was negated: an int, and nothing beside it.
                    operands(3, int, none),
                    // Maps of two shapes, and one that got the field there: of
                    // another shape, and it has it.
                    field(4, &[&[nobodys, "x"]]),
                    field(5, &[&[nobodys, "y", "x"]]),
                    // A list's method: a map's.
                    method(map),
                ],
            ),
            record(
                1,
                vec![
                    // A list was written by an int; at an even pc the
                    // object lies: a map, written by the int.
                    operands(0, map, int),
                    // Both numbers on the left and a string on the
                    // right; at an odd pc the right lies: an int.
                    operands(1, int.join(float), int),
                    // Three on the left: one they are not at this pc, and two
                    // of them two further on.
                    operands(2, TagSet::NULL, int),
                    operands(4, int.join(text), int),
                ],
            ),
        ],
        ..seen.clone()
    };
    let lies = lying(&seen, &module);
    assert_eq!(lies, want, "a profile that lies");
    for (told, was) in lies.functions.iter().zip(&seen.functions) {
        for (lie, truth) in told.sites.iter().zip(&was.sites) {
            let (
                Seen::Operands { left, right, .. },
                Seen::Operands {
                    left: l, right: r, ..
                },
            ) = (&lie.seen, &truth.seen)
            else {
                continue;
            };
            let sides = [(*left, *l), (*right, *r)];
            let lied = sides
                .iter()
                .filter(|(claimed, held)| match claimed.within(*held) {
                    true => !claimed.is_empty() && claimed.len() + 1 == held.len(),
                    false => claimed.len() == 1,
                })
                .count();
            let kept = sides
                .iter()
                .filter(|(claimed, held)| claimed == held)
                .count();
            assert!(
                lied == 1 && kept == 1,
                "pc {}: {left} and {right} are claimed where {l} and {r} were seen",
                lie.pc
            );
        }
    }
    // A lie is still a profile its reader takes.
    let bytes = lies.to_bytes().expect("a profile that lies has bytes");
    assert_eq!(Profile::from_bytes(&bytes).as_ref(), Ok(&lies));
    // A call names another function that takes as many arguments, where there is
    // one, and never the program itself; one of several is gone.
    let takes = |arity| bc::Function {
        arity,
        ..module.main.clone()
    };
    let (one, two) = (takes(1), takes(2));
    let all = [&one, &one, &two, &one, &takes(3)];
    let said = |callees: &[u32], pc: u32| {
        let mut callees = callees.to_vec();
        others_called(&mut callees, pc, &all);
        callees
    };
    assert_eq!((said(&[1], 5), said(&[3], 0)), (vec![3], vec![1]));
    assert_eq!((said(&[2], 5), said(&[4], 0)), (vec![2], vec![4]));
    assert_eq!(
        (said(&[1, 2, 3], 0), said(&[1, 2, 3], 5)),
        (vec![2, 3], vec![1, 3])
    );
    assert_eq!(said(&[], 0), Vec::<u32>::new());
}

/// What [`lying_about`] is held to, before any script is built from
/// one: of a function whose bodies hold two registers on a guess, the
/// lie about one changes the sides that read it and nothing else, the
/// generator still holds that register, as the lie's type, and holds
/// the other as it was. [`sample`] takes every guess of a few, and the
/// first, the middle and the last of many.
pub fn knows_a_profile_that_lies_about_one_held_guess() {
    use cig_native::profile::{Bucket, Function, Site};
    // R2 = R0 * R1; R3 = R2 + R0; return R3.
    let module = bc::Module {
        source_name: String::new(),
        main: bc::Function {
            name: String::new(),
            kind: bc::FuncKind::Main,
            reg_count: 4,
            arity: 2,
            requires_burn: false,
            upvalues: Vec::new(),
            constants: Vec::new(),
            children: Vec::new(),
            callees: Vec::new(),
            lists: Vec::new(),
            regions: Vec::new(),
            handlers: Vec::new(),
            instrs: vec![
                bc::Instr::abc(bc::Op::MUL, 2, 0, 1),
                bc::Instr::abc(bc::Op::ADD, 3, 2, 0),
                bc::Instr::abc(bc::Op::RET, 3, 0, 0),
            ],
            span_base: bc::SpanBase::default(),
            lines: Vec::new(),
            region_rows: Vec::new(),
        },
    };
    let (int, float) = (TagSet::INT, TagSet::FLOAT);
    let operands = |pc: u32, left: TagSet, right: TagSet| Site {
        pc,
        seen: Seen::Operands {
            left,
            right,
            lists: Lists::NONE,
        },
    };
    let of = |sites: Vec<Site>| Profile {
        functions: vec![Function {
            sites,
            ..Function::new(0, Bucket::Reached)
        }],
        ..Profile::new([3; 32], 0, 0, 0)
    };
    let seen = of(vec![operands(0, float, int), operands(1, float, float)]);
    let held = |p: &Profile| -> Vec<(u32, u8)> {
        cig_codegen::held_guesses(&module, p)
            .into_iter()
            .map(|g| (g.reg, g.tag))
            .collect()
    };
    // R0 is read as a float by both sites and R1 as an int by one; R2
    // and R3 are what the type pass derives from them.
    let guesses = cig_codegen::held_guesses(&module, &seen);
    assert_eq!(
        held(&seen),
        [(0, value::FLOAT), (1, value::INT)],
        "the held guesses of a profile"
    );
    let about_r0 = lying_about(&seen, &guesses[0]);
    assert_eq!(
        about_r0,
        of(vec![operands(0, int, int), operands(1, float, int)]),
        "a lie about R0: both sides that read it"
    );
    assert_eq!(held(&about_r0), [(0, value::INT), (1, value::INT)]);
    assert!(holds_the_lie(&module, &about_r0, &guesses[0]));
    // A profile that does not lie about it holds no lie, and neither
    // does one in which the register's readers disagree: the guess is
    // dropped there, which changes the code and holds nothing.
    assert!(!holds_the_lie(&module, &seen, &guesses[0]));
    let dropped = of(vec![operands(0, int, int), operands(1, float, float)]);
    // R0 is held no longer; the product, no float the pass derives any
    // more, is held on what the sum saw of it.
    assert_eq!(held(&dropped), [(1, value::INT), (2, value::FLOAT)]);
    assert!(!holds_the_lie(&module, &dropped, &guesses[0]));
    let about_r1 = lying_about(&seen, &guesses[1]);
    assert_eq!(
        about_r1,
        of(vec![operands(0, float, float), operands(1, float, float)]),
        "a lie about R1: the one side that reads it"
    );
    assert_eq!(held(&about_r1), [(0, value::FLOAT), (1, value::FLOAT)]);
    assert!(holds_the_lie(&module, &about_r1, &guesses[1]));
    assert!(!holds_the_lie(&module, &about_r1, &guesses[0]));
    let bytes = about_r0.to_bytes().expect("a lie has bytes");
    assert_eq!(Profile::from_bytes(&bytes).as_ref(), Ok(&about_r0));
    assert_eq!(sample(0), Vec::<usize>::new());
    assert_eq!(sample(2), [0, 1]);
    assert_eq!(sample(3), [0, 1, 2]);
    assert_eq!(sample(4), [0, 2, 3]);
    assert_eq!(sample(41), [0, 20, 40]);
}
