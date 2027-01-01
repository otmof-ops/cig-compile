// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! `cig-cherry`: the hot code of a CigScript script, compiled.
//!
//! `cig cherry warm` starts it. `cig` links no code generator, so the
//! compiling is done here, by `cig-codegen`. It has two commands:
//!
//! - `bodies`: a bytecode module's bytes on standard input, a stage c
//!   section of its bodies on standard output.
//! - `entries`: a script's text on standard input, and on standard
//!   output the section a stage c program carries for that text: its
//!   typed entries, their sites, and its bodies. The text is lowered as
//!   `cig run` lowers it (parsed, checked with no extra name, lowered
//!   under the file name `""` at the default level), so the section's
//!   footer names the module `cig` keeps for the script.
//!
//! Either answers with nothing when there is nothing to compile.
//!
//! ```text
//! cig-cherry --versions
//! cig-cherry bodies --arch <x86-64|aarch64> [--backend <flint|cranelift>] [--rule <loops|every>] [--profile <N>] [--auto [--running <I,J,...>] [--try <I>]] [--threads <N>] [--report]
//! cig-cherry entries --arch <x86-64|aarch64> [--backend <flint|cranelift>] [--rule <loops|every>] [--profile <N>] [--auto [--running <I,J,...>] [--try <I>]] [--threads <N>] [--report]
//! ```
//!
//! **What makes the machine code** (`--backend`, decision 0011):
//! cig Flint, which is cig's own, or Cranelift. Without it the one that is
//! taken for that machine makes it. `--versions` has a line `backend
//! <name> <generator>` for each that makes code for the machine this
//! runs on, and its `generator` line is of the one that is taken there.
//!
//! **A profile** (`--profile <N>`, decision 0010): what earlier runs of
//! the module saw at its instructions, in `cig_native::profile`'s
//! canonical bytes. It comes on standard input, after what the command
//! reads: **the last N bytes of standard input are the profile, and
//! the bytes before them are the module (`bodies`) or the script's
//! text (`entries`).** With it the bodies are compiled with operand
//! guesses: an arithmetic, comparison or index instruction that saw
//! one type an operand gets the form for that type behind a test, and
//! a test that fails has the interpreter run the instruction. A typed
//! entry has no guess. Without `--profile`, standard input is read as
//! it always was, to its end, and the answer is byte for byte what it
//! was.
//!
//! A profile also says what the native code of earlier builds lost
//! (its marks: decision 0010, section 5), and the bodies are made
//! without it: no register held on a guess across a pc where one kept
//! leaving, a closed resume point's region with no guess or left to
//! the interpreter, and no guess, or no body, for a function whose
//! builds keep losing. `--report` says what each mark took.
//!
//! **What pays** (`--auto`, with `--profile`; decision 0010, "What
//! pays"): the profile of ordinary runs also holds how many samples
//! fell at each `steps` instruction, and so how often each loop turns
//! in a run. With `--auto` each function the plan would compile is
//! weighed by that volume, and the answer holds only the functions
//! whose machine code saves more a run than it costs to carry: a body
//! with the bytes it has without `--auto`, and the typed entries
//! linked again as the set that is kept. Where the whole does not pay
//! for the warm it holds none. The answer is then always a section: one with
//! no code where nothing pays, which names the module as any other
//! does, with status 0. So "nothing pays" is an answer, and whatever
//! could not be answered keeps its status and its line. `--report`
//! adds a line for each function weighed and one for the script.
//! `--auto` needs `--profile` and the plan's rule; a profile measured
//! with a quantum of 0 (one `cig __feedback` wrote) has no volume, and
//! nothing is compiled from it.
//!
//! **A run that goes on** (`--running <I,J,...>`, with `--auto`; cig-script's
//! decision 0015): the code is for a script that is running while it is made,
//! and these are the functions it has a frame of, by their index in the
//! module. A function whose every call goes to a typed entry gets no body,
//! since nothing would enter it. One of these gets one all the same where its
//! loops pay: the frame it has makes no call any more, and can only get into
//! machine code at the start of a loop's next turn. `--versions` has the line
//! `running 1` where this is understood. An index the module has no function
//! for is refused.
//!
//! **A function to try** (`--try <I>`, with `--auto`; decision 0021,
//! cig-script's decision 0023): the rule of volume is a model's, and a
//! function it refuses may be faster compiled all the same. Only a run can
//! tell. So `cig` names one function, by its index in the module, and the
//! answer holds that function's body whatever the rule or the plan says of
//! it: the body the plan gives where the plan has one for it, with a way
//! in at each loop, and the body `--rule every` gives otherwise. It gets
//! no typed entry. Everything else in the answer is what it is without
//! `--try`: every other body's bytes, and the entries' code. `--report`
//! adds a line `fn<I> try ...` that says which body it is, or why there is
//! none. `--versions` has the line `try 1` where this is understood. An
//! index the module has no function for is refused.
//!
//! **How many functions at a time** (`--threads <N>`; decision 0034): this
//! opens no file, so it can't ask how many processors there are, and makes one
//! function after another unless it's told. `cig` knows, and says how many are
//! free. The answer and the report are the same with any number, and no more
//! are started than pay. `--versions` has the line `threads 1` where this is
//! understood.
//!
//! **What a trial found** is in the profile: a function whose record says
//! that a trial found its machine code faster is compiled whatever the
//! rule of volume says, with everything the plan has for it, typed entries
//! included. No other stage of a trial is read.
//!
//! The profile is read by `cig-native`'s reader and must be of the
//! module: for `bodies` the module on standard input, for `entries`
//! the module the text lowers to, the one whose hash the section's
//! footer names. A count larger than standard input, bytes that do not
//! read as a profile (no byte among them: `--profile 0`), and a
//! profile of another module are refused, the last with both hashes.
//! So is a profile of another format than the one `--versions` names,
//! with both numbers, and one that is not as `cig` hands a profile
//! over: with no judging and no maker's name, which are the bytes the
//! hash in a kept entry is of.
//!
//! The answer is a function of standard input and the arguments alone:
//! no file is opened, and no environment variable and no clock is read.
//! The profile is input like the rest. Nothing is written to standard
//! output before the whole answer exists. `--versions` reads one file,
//! this executable's own, and its last line is that file's BLAKE3. With
//! `--file <MARK>` it's told which file was started, by its length and
//! times, and where that is this one the last line says so and nothing is read.
//!
//! Exit status: 0 done; 2 usage; 3 the input was not accepted (a module
//! that does not parse, whose hash does not match, of another format
//! version, or that does not verify; a script that is not UTF-8, does
//! not parse, does not check, or that the lowering declines; a profile
//! that is longer than standard input, does not read, or is of another
//! module); 4 the generator failed on it, or the lowering did; 1
//! standard input or standard output failed.

// cig's heap, its copies and its first instructions, on a static build: what the
// interpreter needs of an allocator a compiler needs as much, and it starts as often.
cig_heap::take!();
#[cfg(all(target_arch = "x86_64", target_env = "musl"))]
cig_copy::take!();
#[cfg(target_env = "musl")]
cig_copy::take_compare!();
cigscript::begins_at_once!();
cigscript::unwinds_quietly!();
cig_cold::take!();

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::process::ExitCode;

use cig_codegen::{BackEnd, Came, For, Model};
use cig_native::profile::{self, Profile};
use cig_native::{Arch, Rule};
use cigscript::cig_bytecode as bc;

/// Standard input or standard output failed.
const IO: u8 = 1;
/// The command line is not the interface's.
const USAGE: u8 = 2;
/// The module, or the script, was not accepted.
const REFUSED: u8 = 3;
/// The generator failed on what it was given: a defect.
const DEFECT: u8 = 4;

/// The rule `--auto` answers by, as `--versions` names it. It moves
/// when what an answer means does: an empty section for "nothing
/// pays", the report's lines.
const AUTO: u32 = 1;

/// What `--running` means, as `--versions` names it: a run that goes on gets
/// a way into its loops.
const RUNNING: u32 = 1;

/// What `--try` means, as `--versions` names it: one function's body is in
/// the answer whatever the rule says.
const TRY: u32 = 1;

/// What `--threads` means, as `--versions` names it: so many functions are
/// made at a time, and nobody can tell from the answer.
const THREADS: u32 = 1;

/// What `--model` takes. The option is for tests, and the help does not
/// name it: a model that is wrong on purpose, so that what corrects the
/// model can be seen to (decision 0021).
const MODELS: [(&str, Model); 2] = [("none", Model::None), ("all", Model::All)];

/// The machines it compiles for, by the names `--arch` takes.
const ARCHES: [(&str, Arch); 2] = [("x86-64", Arch::X86_64), ("aarch64", Arch::Aarch64)];
/// The rules `--rule` takes: the plan, and a body for every function.
const RULES: [(&str, Rule); 2] = [("loops", Rule::Loops), ("every", Rule::Every)];

const HELP: &str = "\
cig-cherry compiles the hot code of a CigScript script to machine code.
`bodies`: a bytecode module on standard input, a stage c section of its bodies
on standard output. `entries`: a script's text on standard input, the section a
stage c program carries for it on standard output: typed entries and bodies.
`cig cherry warm` starts it; it is not a command to run by hand.

usage: cig-cherry --versions
       cig-cherry bodies --arch <x86-64|aarch64> [--backend <flint|cranelift>] [--rule <loops|every>] [--profile <N>] [--auto [--running <I,J,...>] [--try <I>]] [--threads <N>] [--report]
       cig-cherry entries --arch <x86-64|aarch64> [--backend <flint|cranelift>] [--rule <loops|every>] [--profile <N>] [--auto [--running <I,J,...>] [--try <I>]] [--threads <N>] [--report]

`--backend`: what makes the machine code, cig Flint (cig's own) or Cranelift;
without it, the one that is taken for that machine.

`--profile <N>`: the last N bytes of standard input are a profile of the module
(what earlier runs saw, in cig-native's profile bytes), and the module or the
text is what comes before them. The bodies are then compiled with guesses of the
types it holds. A profile that does not read, or that is of another module, is
refused with status 3.

`--auto` (with `--profile`): only what pays is compiled, by how often the
profile says each loop turns in a run. The answer is a section with no code
where nothing pays, with status 0.

`--running <I,J,...>` (with `--auto`): the functions a run has a frame of while
the code is made, by their index in the module. They get a way into each loop.

`--try <I>` (with `--auto`): the body of function I is in the answer whatever
pays, for a run to time it against its bytecode.

`--threads <N>`: no more than N functions are made at a time, and without it one
after the other. The answer is the same with any number.
";

/// What a command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    Help,
    /// `--versions`, and the mark of the file that was started, where `--file` says it.
    Versions(Option<String>),
    Bodies(Compile),
    Entries(Compile),
}

/// What `bodies` and `entries` both take.
#[derive(Debug, PartialEq, Eq)]
struct Compile {
    arch: Arch,
    /// What makes the machine code: `--backend <name>`, or the one that
    /// is taken for `arch`.
    by: BackEnd,
    rule: Rule,
    report: bool,
    /// `--profile <N>`: how many of standard input's last bytes are a
    /// profile.
    profile: Option<usize>,
    /// `--auto`: only what pays by the profile's volume is compiled.
    auto: bool,
    /// `--running <I,J,...>`: the functions a run has a frame of now.
    running: BTreeSet<u32>,
    /// `--try <I>`: the function whose body is in the answer whatever
    /// pays.
    tries: Option<u32>,
    /// `--model <none|all>`: what the rule of volume goes by, where a test
    /// says so.
    model: Model,
    /// `--threads <N>`: how many functions may be made at a time.
    threads: usize,
}

impl Compile {
    /// What `--auto` is asked beside the profile.
    fn asked(&self) -> cig_codegen::Asked<'_> {
        cig_codegen::Asked {
            running: &self.running,
            tries: self.tries,
            model: self.model,
        }
    }
}

/// All further memory of this process comes in pages of 4 KiB.
///
/// Behind its first megabytes the heap of a static build (`cig-heap`) asks the kernel for pages
/// of 2 MiB, which is right for what runs for a while. Here each size of block on each thread had
/// some of those to itself: 133 MB for a question with six threads that needs 54, beside a script
/// whose container may have no more than that. It costs 6% of the cycles, in page faults
/// (decision 0034).
fn small_pages() {
    #[cfg(target_os = "linux")]
    // SAFETY: a switch of this process's own, with no pointer in it. A kernel that doesn't know
    // it says so, and nothing has changed.
    unsafe {
        libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0);
    }
}

fn main() -> ExitCode {
    small_pages();
    // One line for a panic, and no reading of the environment for how
    // to print it.
    std::panic::set_hook(Box::new(|info| {
        let at = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let what = info.payload_as_str().unwrap_or("no message");
        say(&format!("a panic{at}: {what}"));
    }));
    if std::env::var("CIGCOMPILE_REFUSED").is_ok_and(|v| v == "error") {
        cig_codegen::refusals_are_errors();
    }
    // For ci/build-release.py, which has a release crash to see that it's one line.
    if std::env::var("CIG_INTERNAL_PANIC").is_ok_and(|v| v == "cig-cherry") {
        panic!("deliberate test panic (CIG_INTERNAL_PANIC=cig-cherry)");
    }
    let args: Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(std::ffi::OsString::into_string)
        .collect();
    let ask = match args {
        Ok(args) => parse(&args),
        Err(_) => Err("an argument is not UTF-8".to_string()),
    };
    match ask {
        Ok(Ask::Help) => answer(HELP.as_bytes()),
        Ok(Ask::Versions(started)) => answer(versions(started.as_deref()).as_bytes()),
        Ok(Ask::Bodies(ask)) => {
            cig_codegen::use_threads(ask.threads);
            // For the suite: what is read in the program's text is wrong.
            let seed = std::env::var("CIGCOMPILE_MISLED").ok();
            match seed.and_then(|seed| seed.parse().ok()) {
                Some(seed) => cig_codegen::misled(seed, || bodies(&ask)),
                None => bodies(&ask),
            }
        }
        Ok(Ask::Entries(ask)) => {
            cig_codegen::use_threads(ask.threads);
            entries(&ask)
        }
        Err(what) => fail(USAGE, &format!("{what} (see `cig-cherry --help`)")),
    }
}

/// The command line, read: every argument is one the interface names.
fn parse(args: &[String]) -> Result<Ask, String> {
    let mut rest = args.iter().map(String::as_str);
    let command = match rest.next() {
        None => return Err("no command: `--versions`, `bodies` or `entries`".to_string()),
        Some("--help" | "-h") => return Ok(Ask::Help),
        Some("--versions") => {
            let started = match rest.next() {
                None => None,
                Some("--file") => {
                    let mark = rest.next().ok_or("`--file` needs a file's mark")?;
                    Some(mark.to_string())
                }
                Some(more) => {
                    return Err(format!(
                        "`--versions` takes `--file` alone, and `{more}` follows it"
                    ))
                }
            };
            return match rest.next() {
                None => Ok(Ask::Versions(started)),
                Some(more) => Err(format!("nothing goes behind `--file`, and `{more}` does")),
            };
        }
        Some(command @ ("bodies" | "entries")) => command,
        Some(other) => {
            return Err(format!(
                "`{other}` is not a command: `--versions`, `bodies` or `entries`"
            ))
        }
    };
    let (mut arch, mut rule, mut report, mut profile) = (None, None, false, None);
    let mut auto = false;
    let mut running = None;
    let mut tries = None;
    let mut model = None;
    let mut by = None;
    let mut threads = None;
    while let Some(arg) = rest.next() {
        match arg {
            "--backend" => {
                let known = BackEnd::ALL.map(|by| (by.name(), by));
                let name = rest.next();
                if name == Some("own") {
                    let now = "the back end `own` is called `flint` now: `--backend flint`";
                    return Err(now.to_string());
                }
                set(&mut by, "--backend", name, &known)?;
            }
            "--arch" => set(&mut arch, "--arch", rest.next(), &ARCHES)?,
            "--rule" => set(&mut rule, "--rule", rest.next(), &RULES)?,
            "--profile" => {
                let count = counted(rest.next())?;
                if profile.replace(count).is_some() {
                    return Err("`--profile` is given twice".to_string());
                }
            }
            "--report" => report = true,
            "--auto" => auto = true,
            "--running" => {
                let of = functions(rest.next())?;
                if running.replace(of).is_some() {
                    return Err("`--running` is given twice".to_string());
                }
            }
            "--try" => {
                let of = function(rest.next())?;
                if tries.replace(of).is_some() {
                    return Err("`--try` is given twice".to_string());
                }
            }
            "--threads" => {
                let most = threads_of(rest.next())?;
                if threads.replace(most).is_some() {
                    return Err("`--threads` is given twice".to_string());
                }
            }
            "--model" => set(&mut model, "--model", rest.next(), &MODELS)?,
            other => return Err(format!("`{command}` takes no `{other}`")),
        }
    }
    let arch = arch.ok_or_else(|| format!("`{command}` needs `--arch <x86-64|aarch64>`"))?;
    let by: BackEnd = by.unwrap_or(BackEnd::auto(arch));
    if auto && profile.is_none() {
        return Err(
            "`--auto` needs `--profile <N>`: what pays is read from a profile's volume".to_string(),
        );
    }
    if auto && rule.is_some_and(|rule| rule != Rule::Loops) {
        return Err(
            "`--auto` weighs the plan's rule, `--rule loops`: no other rule weighs anything"
                .to_string(),
        );
    }
    if running.is_some() && !auto {
        return Err(
            "`--running` needs `--auto`: a run that goes on takes what pays, and nothing else"
                .to_string(),
        );
    }
    if tries.is_some() && !auto {
        return Err(
            "`--try` needs `--auto`: a function is tried beside what pays, and nothing else"
                .to_string(),
        );
    }
    if model.is_some() && !auto {
        return Err("`--model` needs `--auto`: it is the rule of volume's".to_string());
    }
    let ask = Compile {
        arch,
        by,
        rule: rule.unwrap_or(Rule::Loops),
        report,
        profile,
        auto,
        running: running.unwrap_or_default(),
        tries,
        model: model.unwrap_or_default(),
        threads: threads.unwrap_or(1),
    };
    Ok(match command {
        "entries" => Ask::Entries(ask),
        _ => Ask::Bodies(ask),
    })
}

/// The value of `--profile`: a count of bytes, in decimal digits and
/// nothing else.
fn counted(value: Option<&str>) -> Result<usize, String> {
    let value = value.ok_or("`--profile` needs a value: a count of bytes")?;
    let digits = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    digits
        .then(|| value.parse::<usize>().ok())
        .flatten()
        .ok_or_else(|| format!("`--profile {value}` is not a count of bytes"))
}

/// The value of `--running`: functions by their index in the module, in
/// decimal digits, with a comma between two.
fn functions(value: Option<&str>) -> Result<BTreeSet<u32>, String> {
    let value = value.ok_or("`--running` needs a value: functions by their index")?;
    let one = |index: &str| {
        let digits = !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| index.parse::<u32>().ok()).flatten()
    };
    let all: Option<BTreeSet<u32>> = value.split(',').map(one).collect();
    all.ok_or_else(|| format!("`--running {value}` is not functions by their index"))
}

/// The value of `--try`: one function by its index in the module, in
/// decimal digits and nothing else.
fn function(value: Option<&str>) -> Result<u32, String> {
    let value = value.ok_or("`--try` needs a value: a function by its index")?;
    let digits = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    digits
        .then(|| value.parse::<u32>().ok())
        .flatten()
        .ok_or_else(|| format!("`--try {value}` is not a function by its index"))
}

/// The value of `--threads`: a number of at least one, in decimal digits and
/// nothing else.
fn threads_of(value: Option<&str>) -> Result<usize, String> {
    let value = value.ok_or("`--threads` needs a value: how many functions at a time")?;
    let digits = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    digits
        .then(|| value.parse::<usize>().ok())
        .flatten()
        .filter(|most| *most > 0)
        .ok_or_else(|| format!("`--threads {value}` is not how many functions at a time"))
}

/// How many functions `module` has, its top level among them.
fn functions_of(module: &bc::module::Module) -> usize {
    let mut count = 0;
    let mut next = vec![&module.main];
    while let Some(function) = next.pop() {
        count += 1;
        next.extend(&function.children);
    }
    count
}

/// Why `running` is refused for a module of `functions` functions, or `None`.
fn not_of(running: &BTreeSet<u32>, functions: usize) -> Option<String> {
    let other = running.iter().find(|index| **index as usize >= functions)?;
    Some(format!(
        "`--running` names function {other}, and the module has {functions}"
    ))
}

/// Why `tries` is refused for a module of `functions` functions, or `None`.
fn not_one_of(tries: Option<u32>, functions: usize) -> Option<String> {
    let other = tries.filter(|index| *index as usize >= functions)?;
    Some(format!(
        "`--try` names function {other}, and the module has {functions}"
    ))
}

/// One option's value, by its name in `known`; given once.
fn set<T: Copy>(
    slot: &mut Option<T>,
    option: &str,
    value: Option<&str>,
    known: &[(&str, T)],
) -> Result<(), String> {
    let names = || known.iter().map(|(n, _)| *n).collect::<Vec<_>>().join("|");
    let value = value.ok_or_else(|| format!("`{option}` needs a value: {}", names()))?;
    let found = known.iter().find(|(n, _)| *n == value);
    let (_, found) =
        found.ok_or_else(|| format!("`{option} {value}` is not one of {}", names()))?;
    match slot.replace(*found) {
        None => Ok(()),
        Some(_) => Err(format!("`{option}` is given twice")),
    }
}

/// Which file this executable is: `started` where it is the one that was started, which has the
/// mark `started`. Else the BLAKE3 of its bytes, or `None` where it cannot be read. On Linux the
/// file that runs is read, whatever lies at its path by now.
///
/// `cig` takes the hash of the file that it starts. So it sees that the two are one file, or that
/// it has started a launcher, and which compiler is behind that. Where they are one it needs no
/// hash for it, which takes ten milliseconds, and a run is waiting for this answer. A piece at a
/// time: a buffer for the whole file, 24 MB, costs as much as the hash.
fn image(started: Option<&str>) -> Option<String> {
    #[cfg(target_os = "linux")]
    let file = std::path::PathBuf::from("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let file = std::env::current_exe().ok()?;
    let is_that = |started: &str| {
        let own = cigscript::burn::nativecache::Mark::of(&file);
        own.is_ok_and(|own| own.written() == started)
    };
    if started.is_some_and(is_that) {
        return Some("started".to_string());
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(std::fs::File::open(file).ok()?).ok()?;
    Some(hasher.finalize().to_hex().to_string())
}

/// What an entry names as what made it, where `by` does. This package's
/// version comes first: it moves with every release, and so with every
/// change to what the plan picks.
fn generator(by: BackEnd) -> String {
    let this = env!("CARGO_PKG_VERSION");
    format!("cigcompile-{this}+{}", by.generator())
}

/// The versions answer: what this executable was built from, a name and
/// a value a line, and last which executable it is ([`image`]). `cig
/// cherry warm` knows a compiler by its file's bytes and by this answer.
/// Where what it starts is a launcher, whose own file stays the same when
/// the compiler behind it changes, that last line is what differs. `started`
/// is the mark of the file that `cig` has started, where it says so.
fn versions(started: Option<&str>) -> String {
    let arches: Vec<&str> = ARCHES.iter().map(|(n, _)| *n).collect();
    // The machine this runs on, which is the one `cig` asks for.
    let here = Arch::host().unwrap_or(Arch::X86_64);
    let lines: [(&str, String); 14] = [
        ("cig-cherry", env!("CARGO_PKG_VERSION").to_string()),
        ("cigscript", cigscript::VERSION.to_string()),
        ("lowering", cigscript::lower::VERSION.to_string()),
        ("level", cigscript::lower::DEFAULT_LEVEL.to_string()),
        ("bytecode", bc::FORMAT_VERSION.to_string()),
        ("section", cig_native::VERSION.to_string()),
        ("interface", cig_native::INTERFACE.to_string()),
        // The format of the profile `--profile` reads: a profile of
        // another format is refused, so whoever starts this can know
        // before it hands one over.
        ("profile", profile::FORMAT.to_string()),
        ("generator", generator(BackEnd::auto(here))),
        ("arch", arches.join(" ")),
        // The rule of `--auto`, by its number: whoever starts this
        // unasked starts one that has the line.
        ("auto", AUTO.to_string()),
        // And one that knows what `--running` asks has this one.
        ("running", RUNNING.to_string()),
        // And one that puts in a body no rule asked for, this one.
        ("try", TRY.to_string()),
        // And one that can be told how many processors are free, this one.
        ("threads", THREADS.to_string()),
    ];
    let mut said: String = lines.iter().map(|(n, v)| format!("{n} {v}\n")).collect();
    for by in BackEnd::ALL {
        said.push_str(&format!("backend {} {}\n", by.name(), generator(by)));
    }
    if let Some(image) = image(started) {
        said.push_str(&format!("image {image}\n"));
    }
    said
}

/// Standard input as `--profile` cuts it: what the command reads (the
/// module, or the script's text), and the profile's bytes after it
/// when the command line counted any. Without `--profile` it is all
/// the command's.
fn cut(bytes: &[u8], profile: Option<usize>) -> Result<(&[u8], Option<&[u8]>), String> {
    let Some(count) = profile else {
        return Ok((bytes, None));
    };
    match bytes.len().checked_sub(count) {
        Some(at) => {
            let (before, last) = bytes.split_at(at);
            Ok((before, Some(last)))
        }
        None => Err(format!(
            "`--profile {count}` counts more bytes than standard input holds, which is {}",
            bytes.len()
        )),
    }
}

/// The format a profile's bytes name, where they start as a profile
/// does and name another than the one this reads ([`profile::FORMAT`]).
/// A reader refuses such bytes at the format's two bytes, whatever
/// follows them: this is so that the refusal can name both numbers.
fn other_format(bytes: &[u8]) -> Option<u16> {
    let (magic, rest) = bytes.split_first_chunk::<8>()?;
    let (format, _) = rest.split_first_chunk::<2>()?;
    let format = u16::from_le_bytes(*format);
    (*magic == profile::MAGIC && format != profile::FORMAT).then_some(format)
}

/// What `profile` holds that a compiler is not handed, or `None`: the
/// hash of what was last judged of it, or the name of the compiler its
/// marks are of. `cig` hands a profile over without the two
/// (`Profile::for_compiler`) and records the hash of the bytes it
/// handed in the entry it keeps, so a profile with one of them is not
/// what any entry's hash is of.
fn not_handed(profile: &Profile) -> Option<&'static str> {
    if profile.judged != profile::NOT_JUDGED {
        return Some("it says what was last judged of it");
    }
    (profile.maker != profile::NO_MAKER).then_some("it names the compiler its marks are of")
}

/// The profile in `bytes`, read with `cig-native`'s reader and held to
/// the module it is handed with: `module` is that module's hash, and
/// `whose` says which module that is. It is held to what a compiler is
/// handed too ([`not_handed`]): the bytes read here are the bytes an
/// entry's recorded hash is of, and every one of them is of the module.
fn profile_of(bytes: &[u8], module: [u8; 32], whose: &str) -> Result<Profile, String> {
    if let Some(format) = other_format(bytes) {
        return Err(format!(
            "the last {} bytes of standard input are a profile of format {format}, and this compiler reads format {}",
            bytes.len(),
            profile::FORMAT
        ));
    }
    let profile = Profile::from_bytes(bytes).map_err(|refused| {
        format!(
            "the last {} bytes of standard input do not read as a profile: {refused}",
            bytes.len()
        )
    })?;
    if let Some(what) = not_handed(&profile) {
        return Err(format!(
            "the profile is not as a compiler is handed one: {what}"
        ));
    }
    if profile.module != module {
        return Err(format!(
            "the profile is of another module: it names {}, and {whose} is {}",
            hex(&profile.module),
            hex(&module)
        ));
    }
    Ok(profile)
}

/// A hash as its 64 hexadecimal digits.
fn hex(hash: &[u8; 32]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `bodies`: the module on standard input, parsed and verified, then
/// its bodies as a section; with `--profile`, the profile after the
/// module, read and held to it, and the bodies compiled from both.
fn bodies(ask: &Compile) -> ExitCode {
    let (rule, report) = (ask.rule, ask.report);
    let to = For {
        arch: ask.arch,
        by: ask.by,
    };
    let mut input = Vec::new();
    if let Err(e) = std::io::stdin().lock().read_to_end(&mut input) {
        return fail(IO, &format!("standard input could not be read: {e}"));
    }
    let (bytes, profile) = match cut(&input, ask.profile) {
        Ok(cut) => cut,
        Err(what) => return fail(REFUSED, &what),
    };
    if bytes.is_empty() {
        return fail(
            REFUSED,
            match profile {
                None => "standard input is empty: a bytecode module goes there",
                Some(_) => {
                    "standard input holds nothing before the profile: a bytecode module goes there"
                }
            },
        );
    }
    // The parser checks the header, the version and the hash over every
    // byte after it; the verifier, everything the generator's reading of
    // a function's control flow relies on.
    let module = match bc::parse_module(bytes) {
        Ok(m) => m,
        Err(e) => return fail(REFUSED, &format!("standard input is not a module: {e}")),
    };
    let Some(hash) = bc::module_hash(bytes) else {
        return fail(REFUSED, "standard input is not a module: it has no header");
    };
    let verified = match bc::verify_module(&module) {
        Ok(v) => v,
        Err(e) => return fail(REFUSED, &format!("the module does not verify: {e}")),
    };
    let profile = match profile.map(|p| profile_of(p, hash, "the module on standard input")) {
        None => None,
        Some(Ok(profile)) => Some(profile),
        Some(Err(what)) => return fail(REFUSED, &what),
    };
    let functions = functions_of(&module);
    if let Some(what) = not_of(&ask.running, functions).or(not_one_of(ask.tries, functions)) {
        return fail(REFUSED, &what);
    }
    let made = match guarded(|| match (ask.auto, profile.as_ref()) {
        (true, Some(profile)) => {
            cig_codegen::body_section_asked(&verified, hash, to, profile, ask.asked())
                .map(|(m, j)| (m, Some(j)))
        }
        _ => cig_codegen::body_section_from(&verified, hash, rule, to, profile.as_ref())
            .map(|made| (made, None)),
    }) {
        Ok(made) => made,
        Err(Failed::Said(e)) => return fail(DEFECT, &format!("the code generator failed: {e}")),
        // The hook has said where.
        Err(Failed::Panicked) => return ExitCode::from(DEFECT),
    };
    let (made, judged) = made;
    say_judged(report, &told(&made), judged.as_ref());
    answer(&made.bytes)
}

/// `entries`: the script's text on standard input, lowered as `cig run`
/// lowers it, then the section a stage c program carries for it; with
/// `--profile`, the profile after the text, read and held to the
/// module the text lowers to, and the bodies compiled from both.
fn entries(ask: &Compile) -> ExitCode {
    let (rule, report) = (ask.rule, ask.report);
    let to = For {
        arch: ask.arch,
        by: ask.by,
    };
    let mut input = Vec::new();
    if let Err(e) = std::io::stdin().lock().read_to_end(&mut input) {
        return fail(IO, &format!("standard input could not be read: {e}"));
    }
    let (bytes, profile) = match cut(&input, ask.profile) {
        Ok(cut) => cut,
        Err(what) => return fail(REFUSED, &what),
    };
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => {
            let whose = match profile {
                None => "standard input",
                Some(_) => "the script before the profile",
            };
            return fail(REFUSED, &format!("{whose} is not UTF-8: {e}"));
        }
    };
    // What `cig run` does before it keeps a module: the parse, the check
    // with no extra name, and the lowering under the file name `""` at
    // the default level. The name is in the module, and so in its hash.
    let program = match cigscript::syntax::parse(text) {
        Ok(p) => p,
        Err(d) => {
            let what = placed(d.span, &d.message);
            return fail(REFUSED, &format!("the script does not parse: {what}"));
        }
    };
    let errors = cigscript::check::check(&program, &[]).errors;
    if let Some(d) = errors.first() {
        let what = placed(d.span, &d.message);
        return fail(REFUSED, &format!("the script does not check: {what}"));
    }
    let level = cigscript::lower::DEFAULT_LEVEL;
    let lowered = match cigscript::lower::lowered_with_cir(&program, "", level) {
        Ok(l) => l,
        // The lowering's own defect is not the script's.
        Err(stop) if stop.bug => {
            let what = placed(stop.span, &stop.what);
            return fail(DEFECT, &format!("the lowering failed: {what}"));
        }
        Err(stop) => {
            let what = placed(stop.span, &stop.what);
            return fail(REFUSED, &format!("the script is not lowered: {what}"));
        }
    };
    // The profile is of the module this lowering made, the one the
    // section's footer names: the generator reads that hash where this
    // does, and a module without one is its error to say.
    let profile = match (profile, bc::module_hash(&lowered.bytes)) {
        (Some(p), Some(hash)) => match profile_of(p, hash, "the module the script lowers to") {
            Ok(profile) => Some(profile),
            Err(what) => return fail(REFUSED, &what),
        },
        _ => None,
    };
    let functions = lowered.funcs.len();
    if let Some(what) = not_of(&ask.running, functions).or(not_one_of(ask.tries, functions)) {
        return fail(REFUSED, &what);
    }
    let mode = cig_codegen::Mode::SHIPS;
    let made = match guarded(|| match (ask.auto, profile.as_ref()) {
        (true, Some(profile)) => {
            cig_codegen::script_section_asked(&lowered, to, mode, profile, ask.asked())
                .map(|(m, j)| (m, Some(j)))
        }
        _ => cig_codegen::script_section_from(&lowered, to, rule, mode, profile.as_ref())
            .map(|made| (made, None)),
    }) {
        Ok(made) => made,
        Err(Failed::Said(e)) => return fail(DEFECT, &format!("the code generator failed: {e}")),
        // The hook has said where.
        Err(Failed::Panicked) => return ExitCode::from(DEFECT),
    };
    let (made, judged) = made;
    // Nothing compiled is no section, as for a compiled program. Under
    // `--auto` it is a section with no code: "nothing pays" is an
    // answer, and it names the module.
    let nothing = made.section.entries.is_empty() && made.section.bodies.is_empty();
    let section = match nothing && judged.is_none() {
        true => Vec::new(),
        false => match made.section.to_bytes() {
            Ok(bytes) => bytes,
            Err(e) => {
                return fail(
                    DEFECT,
                    &format!("the code generator failed: the section's writer refused: {e}"),
                )
            }
        },
    };
    say_judged(report, &told_script(&made), judged.as_ref());
    answer(&section)
}

/// `what` with its place in the script before it, when it has one.
fn placed(span: Option<cigscript::syntax::span::Span>, what: &str) -> String {
    match span {
        Some(s) => format!("{}:{}: {what}", s.line, s.col),
        None => what.to_string(),
    }
}

/// How the generator failed: with an error it returned, or with a panic
/// under it (Cranelift's).
#[derive(Debug)]
enum Failed {
    Said(cig_codegen::Error),
    Panicked,
}

/// The generator's call, with a panic under it caught.
fn guarded<T>(generate: impl FnOnce() -> Result<T, cig_codegen::Error>) -> Result<T, Failed> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(generate))
        .map_err(|_| Failed::Panicked)?
        .map_err(Failed::Said)
}

/// The report: a line a function, then the totals.
fn told(made: &cig_codegen::BodySection) -> String {
    let mut text = String::new();
    let mut with_body = 0usize;
    for o in &made.report {
        match o.compiled {
            true => {
                with_body += 1;
                text.push_str(&format!(
                    "fn{} body {}{}\n",
                    o.func,
                    o.code_bytes,
                    marked(o)
                ));
            }
            false => text.push_str(&format!(
                "fn{} none: {}{}\n",
                o.func,
                line(&o.why),
                marked(o)
            )),
        }
    }
    text.push_str(&format!(
        "total bodies {with_body} functions {} bytes {}\n",
        made.report.len(),
        made.code
    ));
    text
}

/// The report on standard error: `told` with `--report`, and after it
/// what `--auto` made of the script ([`told_auto`]). A profile with no
/// volume is said with `--report` and without it: nothing was weighed,
/// and whoever asked for what pays is told why the answer is empty.
fn say_judged(report: bool, told: &str, judged: Option<&cig_codegen::Judged>) {
    let mut text = String::new();
    let no_volume = judged.is_some_and(|judged| judged.no_volume);
    // With no volume no function was looked at: there is no line of
    // one to say.
    if report && !no_volume {
        text.push_str(told);
    }
    match judged {
        Some(judged) if report || no_volume => text.push_str(&told_auto(judged)),
        _ => {}
    }
    if !text.is_empty() {
        let _ = std::io::stderr().lock().write_all(text.as_bytes());
    }
}

/// What `--auto` made of a script: a line for each function weighed,
/// what its machine code saves and carries a run in machine
/// instructions and what came of it, then a line for the script with
/// what is paid once.
fn told_auto(judged: &cig_codegen::Judged) -> String {
    if judged.no_volume {
        let said = "auto: the profile was measured with a quantum of 0 and has no volume: \
                    nothing is compiled\n";
        return said.to_string() + &told_try(judged);
    }
    if judged.nothing_planned {
        let said = "auto: the plan names nothing to compile: nothing is weighed\n";
        return said.to_string() + &told_try(judged);
    }
    let mut text = String::new();
    for w in &judged.functions {
        let came = match w.compiled {
            true => "compiled".to_string(),
            false => format!("left out, {}", line(&w.why)),
        };
        text.push_str(&format!(
            "fn{} auto saves {} carries {}: {came}\n",
            w.func,
            grouped(i128::from(w.saves)),
            grouped(i128::from(w.carries)),
        ));
    }
    text.push_str(&format!(
        "auto saves {} carries {} costs {}: {}\n",
        grouped(i128::from(judged.saves)),
        grouped(i128::from(judged.carries)),
        grouped(i128::from(judged.costs)),
        match judged.pays {
            true => "pays",
            false => "does not pay",
        }
    ));
    text + &told_try(judged)
}

/// The lines after `--auto`'s own: one where the rule went by a model a
/// test gave it, and one for the function that was to be tried, with the
/// body the answer holds for it or why it holds none.
fn told_try(judged: &cig_codegen::Judged) -> String {
    let mut text = String::new();
    match judged.model {
        Model::Counted => {}
        Model::None => text.push_str("auto: told that nothing pays (`--model none`)\n"),
        Model::All => text.push_str("auto: told that everything pays (`--model all`)\n"),
    }
    if let Some(tried) = &judged.tried {
        let came = match &tried.came {
            Came::Had => "it is compiled without being asked for".to_string(),
            Came::ByThePlan(bytes) => format!("body {bytes}, as the plan gives it"),
            Came::AsEvery(bytes) => format!("body {bytes}, as `--rule every` gives it"),
            Came::None(why) => format!("none, {}", line(why)),
        };
        text.push_str(&format!("fn{} try: {came}\n", tried.func));
    }
    text
}

/// A count with a comma between each three digits: `12,300,000`.
fn grouped(n: i128) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if n < 0 {
        out.push('-');
    }
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The end of a function's line, each clause after a semicolon: the calls
/// its body has in place, where it has any, at how many sites it takes the
/// runs at their word (`cig cherry why` reads that one), and what the
/// profile's marks took from its build. A function left with no body says
/// that after its reason, and one that kept a body after its size.
fn marked(o: &cig_codegen::BodyOutcome) -> String {
    let calls = match o.in_place.len() {
        0 => String::new(),
        1 => "; 1 call in place".to_string(),
        n => format!("; {n} calls in place"),
    };
    let lean = match o.lean.len() {
        0 => String::new(),
        1 => "; lean at 1 site".to_string(),
        n => format!("; lean at {n} sites"),
    };
    let marks = o.narrowed.iter();
    let marks = marks.map(|clause| format!("; {}", line(clause)));
    calls + &lean + &marks.collect::<String>()
}

/// The report of `entries`, in the module's function order: a line for
/// each typed entry of a function, a line for its body, and for a
/// function with neither a line that says why; then the totals.
fn told_script(made: &cig_codegen::ScriptSection) -> String {
    let section = &made.section;
    // A type by its name: `int`, `float`, `dynamic`.
    fn named(t: impl std::fmt::Debug) -> String {
        format!("{t:?}").to_lowercase()
    }
    fn row<T: std::fmt::Debug>(types: &[T]) -> String {
        let names: Vec<String> = types.iter().map(named).collect();
        format!("({})", names.join(", "))
    }
    let mut text = String::new();
    for o in &made.bodies {
        let mut any = false;
        for e in section.entries.iter().filter(|e| e.func == o.func) {
            any = true;
            let (args, ret) = (row(&e.args), named(e.ret));
            text.push_str(&format!("fn{} entry {args} -> {ret}\n", o.func));
        }
        if o.compiled {
            any = true;
            text.push_str(&format!(
                "fn{} body {}{}\n",
                o.func,
                o.code_bytes,
                marked(o)
            ));
        }
        if any {
            continue;
        }
        // Why it has no body, and why each row of argument types it is
        // called with has no entry. The top level is called with none.
        let mut why = format!("{}{}", line(&o.why), marked(o));
        let rows = made
            .entries
            .iter()
            .filter(|s| !s.compiled && o.func != 0 && made.index.get(&s.func) == Some(&o.func));
        for s in rows {
            why.push_str(&format!(
                "; no entry for {}: {}",
                row(&s.row.0),
                line(&s.why)
            ));
        }
        text.push_str(&format!("fn{} none: {why}\n", o.func));
    }
    text.push_str(&format!(
        "total entries {} bodies {} functions {} bytes {}\n",
        section.entries.len(),
        section.bodies.len(),
        made.bodies.len(),
        section.code.len()
    ));
    text
}

/// The whole answer in one write, then a flush. A reader that has gone
/// is a quiet exit.
fn answer(bytes: &[u8]) -> ExitCode {
    let mut out = std::io::stdout().lock();
    match out.write_all(bytes).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => ExitCode::from(IO),
        Err(e) => fail(IO, &format!("standard output could not be written: {e}")),
    }
}

/// `what` as one line: a message of several (Cranelift's verifier
/// writes them) with its breaks as spaces.
fn line(what: &str) -> String {
    what.split(|c: char| c.is_control())
        .filter(|part| !part.trim().is_empty())
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
}

/// One line on standard error.
fn say(what: &str) {
    let _ = std::io::stderr()
        .lock()
        .write_all(format!("cig-cherry: {}\n", line(what)).as_bytes());
}

fn fail(code: u8, what: &str) -> ExitCode {
    say(what);
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(args: &[&str]) -> Result<Ask, String> {
        parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_command_line_is_read_as_the_interface_gives_it() {
        assert_eq!(asked(&["--versions"]), Ok(Ask::Versions(None)));
        assert_eq!(
            asked(&["--versions", "--file", "1:2.3:4.5"]),
            Ok(Ask::Versions(Some("1:2.3:4.5".to_string())))
        );
        assert_eq!(asked(&["--help"]), Ok(Ask::Help));
        assert_eq!(
            asked(&["bodies", "--arch", "aarch64"]),
            Ok(Ask::Bodies(Compile {
                arch: Arch::Aarch64,
                by: BackEnd::auto(Arch::Aarch64),
                rule: Rule::Loops,
                report: false,
                profile: None,
                auto: false,
                running: BTreeSet::new(),
                tries: None,
                model: Model::Counted,
                threads: 1,
            }))
        );
        assert_eq!(
            asked(&["bodies", "--report", "--rule", "every", "--arch", "x86-64"]),
            Ok(Ask::Bodies(Compile {
                arch: Arch::X86_64,
                by: BackEnd::auto(Arch::X86_64),
                rule: Rule::Every,
                report: true,
                profile: None,
                auto: false,
                running: BTreeSet::new(),
                tries: None,
                model: Model::Counted,
                threads: 1,
            }))
        );
        for refused in [
            &[][..],
            &["bodies"],
            &["bodies", "--arch", "x86_64"],
            &["bodies", "--arch", "x86-64", "--rule", "none"],
            &["bodies", "--arch=x86-64"],
            &["--versions", "--report"],
            &["--versions", "--file"],
            &["--versions", "--file", "1:2.3:4.5", "--report"],
            &["bodies", "--arch", "x86-64", "--backend", "llvm"],
            &["bodies", "--arch", "x86-64", "--backend", "own"],
            &["bodies", "--arch", "x86-64", "--backend"],
        ] {
            assert!(asked(refused).is_err(), "{refused:?}");
        }
        // The back end that is taken, by its name: what is asked for
        // without it.
        let taken = BackEnd::auto(Arch::X86_64).name();
        assert_eq!(
            asked(&["entries", "--backend", taken, "--arch", "x86-64"]),
            asked(&["entries", "--arch", "x86-64"])
        );
    }

    #[test]
    fn entries_takes_what_bodies_takes() {
        assert_eq!(
            asked(&["entries", "--arch", "x86-64"]),
            Ok(Ask::Entries(Compile {
                arch: Arch::X86_64,
                by: BackEnd::auto(Arch::X86_64),
                rule: Rule::Loops,
                report: false,
                profile: None,
                auto: false,
                running: BTreeSet::new(),
                tries: None,
                model: Model::Counted,
                threads: 1,
            }))
        );
        assert_eq!(
            asked(&["entries", "--rule", "every", "--report", "--arch", "aarch64"]),
            Ok(Ask::Entries(Compile {
                arch: Arch::Aarch64,
                by: BackEnd::auto(Arch::Aarch64),
                rule: Rule::Every,
                report: true,
                profile: None,
                auto: false,
                running: BTreeSet::new(),
                tries: None,
                model: Model::Counted,
                threads: 1,
            }))
        );
        for refused in [
            &["entries"][..],
            &["entries", "--arch", "x86_64"],
            &["entries", "--arch", "x86-64", "script.cig"],
            &["entries", "bodies", "--arch", "x86-64"],
            &["--entries"],
        ] {
            let why = asked(refused).expect_err("refused");
            assert!(!why.is_empty(), "{refused:?}");
        }
        // Each command names itself in what it refuses.
        let of = |command: &str| asked(&[command, "--quiet"]).unwrap_err();
        assert_eq!(of("bodies"), "`bodies` takes no `--quiet`");
        assert_eq!(of("entries"), "`entries` takes no `--quiet`");
        assert_eq!(
            asked(&["bodies"]).unwrap_err(),
            "`bodies` needs `--arch <x86-64|aarch64>`"
        );
    }

    /// `--try` takes one function by its index, once, with `--auto`, and
    /// `--model` one of two names.
    #[test]
    fn try_takes_one_function_and_model_one_of_two_names() {
        let with = |more: &[&str]| {
            asked(&[&["entries", "--arch", "x86-64", "--profile", "5"], more].concat())
        };
        let read = |more: &[&str]| match with(more) {
            Ok(Ask::Entries(ask)) => Some((ask.tries, ask.model)),
            _ => None,
        };
        assert_eq!(read(&["--auto"]), Some((None, Model::Counted)));
        assert_eq!(
            read(&["--auto", "--try", "0"]),
            Some((Some(0), Model::Counted))
        );
        assert_eq!(
            read(&["--try", "4294967295", "--auto"]),
            Some((Some(u32::MAX), Model::Counted))
        );
        assert_eq!(
            read(&["--auto", "--model", "none", "--try", "7"]),
            Some((Some(7), Model::None))
        );
        assert_eq!(
            read(&["--auto", "--model", "all"]),
            Some((None, Model::All))
        );
        for refused in [
            &["--auto", "--try"][..],
            &["--auto", "--try", ""],
            &["--auto", "--try", "x"],
            &["--auto", "--try", "1,2"],
            &["--auto", "--try", "+1"],
            &["--auto", "--try", "4294967296"],
            &["--auto", "--try", "1", "--try", "1"],
            &["--auto", "--model"],
            &["--auto", "--model", "counted"],
            &["--auto", "--model", "none", "--model", "all"],
        ] {
            assert!(with(refused).is_err(), "{refused:?}");
        }
        assert_eq!(
            with(&["--try", "1"]).unwrap_err(),
            "`--try` needs `--auto`: a function is tried beside what pays, and nothing else"
        );
        assert_eq!(
            with(&["--model", "all"]).unwrap_err(),
            "`--model` needs `--auto`: it is the rule of volume's"
        );
        // An index the module does not have is said with how many it has.
        assert_eq!(not_one_of(None, 0), None);
        assert_eq!(not_one_of(Some(2), 3), None);
        assert_eq!(
            not_one_of(Some(3), 3).as_deref(),
            Some("`--try` names function 3, and the module has 3")
        );
        // The help names `--try` and not `--model`, and the versions say
        // that `--try` is understood.
        assert!(HELP.contains("--try <I>") && !HELP.contains("--model"));
        assert!(versions(None).contains("\ntry 1\n"));
    }

    /// The line for a function that was to be tried says which body the
    /// answer holds for it, after the lines `--auto` has without it.
    #[test]
    fn the_try_line_says_which_body_it_is() {
        let judged = |model: Model, came: Option<Came>| cig_codegen::Judged {
            functions: Vec::new(),
            saves: 0,
            carries: 0,
            costs: 9,
            pays: false,
            no_volume: false,
            nothing_planned: false,
            model,
            tried: came.map(|came| cig_codegen::Try { func: 4, came }),
        };
        let script = "auto saves 0 carries 0 costs 9: does not pay\n";
        assert_eq!(told_auto(&judged(Model::Counted, None)), script);
        for (came, line) in [
            (
                Came::Had,
                "fn4 try: it is compiled without being asked for\n",
            ),
            (
                Came::ByThePlan(120),
                "fn4 try: body 120, as the plan gives it\n",
            ),
            (
                Came::AsEvery(96),
                "fn4 try: body 96, as `--rule every` gives it\n",
            ),
            (
                Came::None("its body's frame\nis too large".to_string()),
                "fn4 try: none, its body's frame is too large\n",
            ),
        ] {
            let said = told_auto(&judged(Model::Counted, Some(came)));
            assert_eq!(said, format!("{script}{line}"));
        }
        assert_eq!(
            told_auto(&judged(Model::None, Some(Came::ByThePlan(8)))),
            format!(
                "{script}auto: told that nothing pays (`--model none`)\n\
                 fn4 try: body 8, as the plan gives it\n"
            )
        );
        assert_eq!(
            told_auto(&judged(Model::All, None)),
            format!("{script}auto: told that everything pays (`--model all`)\n")
        );
    }

    /// The switch is the process's, so this is so for whatever other test runs beside it. That
    /// changes how their memory comes in, and nothing they could see.
    #[cfg(target_os = "linux")]
    #[test]
    fn its_memory_comes_in_small_pages() {
        small_pages();
        // SAFETY: it only asks for the switch.
        let off = unsafe { libc::prctl(libc::PR_GET_THP_DISABLE, 0, 0, 0, 0) };
        assert_eq!(off, 1);
    }

    /// `--threads` takes a number of at least one, once, with and without `--auto`.
    #[test]
    fn threads_takes_how_many_functions_at_a_time() {
        let asked_with =
            |value: &str| match asked(&["bodies", "--arch", "x86-64", "--threads", value]) {
                Ok(Ask::Bodies(ask)) => Some(ask.threads),
                _ => None,
            };
        assert_eq!(
            ["1", "6", "64"].map(asked_with),
            [Some(1), Some(6), Some(64)]
        );
        for refused in [
            "",
            "0",
            "-1",
            "+1",
            " 1",
            "x",
            "1.5",
            "99999999999999999999999",
        ] {
            assert_eq!(asked_with(refused), None, "{refused:?}");
        }
        let plain = ["entries", "--arch", "x86-64"];
        let Ok(Ask::Entries(ask)) = asked(&plain) else {
            panic!("asked without it");
        };
        assert_eq!(ask.threads, 1, "nobody said anything");
        let with = |more: &[&str]| asked(&[&plain[..], more].concat());
        assert!(with(&["--threads"]).is_err());
        assert_eq!(
            with(&["--threads", "2", "--threads", "2"]).unwrap_err(),
            "`--threads` is given twice"
        );
        assert!(versions(None).contains("\nthreads 1\n"));
    }

    /// `--running` takes functions by their index, once, with `--auto`.
    #[test]
    fn running_takes_functions_by_their_index_with_auto() {
        let auto = ["entries", "--arch", "x86-64", "--profile", "9", "--auto"];
        let with = |more: &[&str]| asked(&[&auto[..], more].concat());
        let running = |value: &str| match with(&["--running", value]) {
            Ok(Ask::Entries(ask)) => Some(ask.running.into_iter().collect::<Vec<_>>()),
            _ => None,
        };
        assert_eq!(running("0"), Some(vec![0]));
        assert_eq!(running("7,0,12,7"), Some(vec![0, 7, 12]));
        for refused in [
            "",
            ",",
            "1,",
            ",1",
            "1,,2",
            "-1",
            "+1",
            "1 ,2",
            "x",
            "4294967296",
        ] {
            assert_eq!(running(refused), None, "{refused:?}");
        }
        assert!(with(&["--running"]).is_err());
        assert!(with(&["--running", "1", "--running", "2"]).is_err());
        let alone = [
            "entries",
            "--arch",
            "x86-64",
            "--profile",
            "9",
            "--running",
            "1",
        ];
        assert_eq!(
            asked(&alone).unwrap_err(),
            "`--running` needs `--auto`: a run that goes on takes what pays, and nothing else"
        );
        let all = BTreeSet::from([0, 3]);
        assert_eq!(not_of(&all, 4), None);
        assert_eq!(
            not_of(&all, 3).as_deref(),
            Some("`--running` names function 3, and the module has 3")
        );
    }

    /// `--profile` takes a count of bytes in decimal digits, once, on
    /// either command.
    #[test]
    fn a_profile_is_asked_for_by_its_count_of_bytes() {
        let with = |profile| Compile {
            arch: Arch::X86_64,
            by: BackEnd::auto(Arch::X86_64),
            rule: Rule::Loops,
            report: false,
            profile,
            auto: false,
            running: BTreeSet::new(),
            tries: None,
            model: Model::Counted,
            threads: 1,
        };
        assert_eq!(
            asked(&["bodies", "--arch", "x86-64", "--profile", "96"]),
            Ok(Ask::Bodies(with(Some(96))))
        );
        assert_eq!(
            asked(&["entries", "--profile", "0", "--arch", "x86-64"]),
            Ok(Ask::Entries(with(Some(0))))
        );
        for (refused, says) in [
            (
                &["bodies", "--arch", "x86-64", "--profile"][..],
                "`--profile` needs a value: a count of bytes",
            ),
            (
                &["bodies", "--arch", "x86-64", "--profile", "+7"],
                "`--profile +7` is not a count of bytes",
            ),
            (
                &["bodies", "--arch", "x86-64", "--profile", "-1"],
                "`--profile -1` is not a count of bytes",
            ),
            (
                &["bodies", "--arch", "x86-64", "--profile", "7 "],
                "`--profile 7 ` is not a count of bytes",
            ),
            (
                &["bodies", "--arch", "x86-64", "--profile", ""],
                "`--profile ` is not a count of bytes",
            ),
            (
                &["entries", "--arch", "x86-64", "--profile", "p.cigprof"],
                "`--profile p.cigprof` is not a count of bytes",
            ),
            (
                // More than a count holds.
                &[
                    "bodies",
                    "--arch",
                    "x86-64",
                    "--profile",
                    "340282366920938463463374607431768211456",
                ],
                "`--profile 340282366920938463463374607431768211456` is not a count of bytes",
            ),
            (
                &[
                    "bodies",
                    "--profile",
                    "1",
                    "--arch",
                    "x86-64",
                    "--profile",
                    "1",
                ],
                "`--profile` is given twice",
            ),
        ] {
            assert_eq!(asked(refused).unwrap_err(), says, "{refused:?}");
        }
    }

    /// `--auto` is taken with `--profile`, on either command and in any
    /// place, under the plan's rule alone.
    #[test]
    fn auto_is_taken_with_a_profile_and_the_plans_rule() {
        let with = |report| Compile {
            arch: Arch::X86_64,
            by: BackEnd::auto(Arch::X86_64),
            rule: Rule::Loops,
            report,
            profile: Some(96),
            auto: true,
            running: BTreeSet::new(),
            tries: None,
            model: Model::Counted,
            threads: 1,
        };
        assert_eq!(
            asked(&["entries", "--arch", "x86-64", "--profile", "96", "--auto"]),
            Ok(Ask::Entries(with(false)))
        );
        assert_eq!(
            asked(&[
                "bodies",
                "--auto",
                "--report",
                "--rule",
                "loops",
                "--profile",
                "96",
                "--arch",
                "x86-64"
            ]),
            Ok(Ask::Bodies(with(true)))
        );
        assert_eq!(
            asked(&["entries", "--arch", "x86-64", "--auto"]).unwrap_err(),
            "`--auto` needs `--profile <N>`: what pays is read from a profile's volume"
        );
        assert_eq!(
            asked(&[
                "bodies",
                "--arch",
                "x86-64",
                "--profile",
                "1",
                "--rule",
                "every",
                "--auto"
            ])
            .unwrap_err(),
            "`--auto` weighs the plan's rule, `--rule loops`: no other rule weighs anything"
        );
    }

    /// The report's counts have a comma between each three digits, and
    /// a loss its sign.
    #[test]
    fn a_count_is_grouped_by_three_digits() {
        for (n, said) in [
            (0, "0"),
            (999, "999"),
            (1_000, "1,000"),
            (8_620, "8,620"),
            (12_300_000, "12,300,000"),
            (123_456_789_012, "123,456,789,012"),
            (-1, "-1"),
            (-1_234_567, "-1,234,567"),
        ] {
            assert_eq!(grouped(n), said);
        }
    }

    /// What `--auto` made of a script, in the report's words: a line a
    /// function, a line for the script, and one line alone for a
    /// profile with no volume.
    #[test]
    fn the_auto_lines_say_what_each_function_saves_and_carries() {
        let w = |func, saves, carries, compiled: bool, why: &str| cig_codegen::Weighing {
            func,
            saves,
            carries,
            bytes: 0,
            compiled,
            why: why.to_string(),
        };
        let judged = cig_codegen::Judged {
            functions: vec![
                w(3, 12_300_000, 8_620, true, ""),
                w(5, -1_200, 0, false, "by the profile it would lose"),
            ],
            saves: 12_300_000,
            carries: 179_508,
            costs: 24_976_088,
            pays: true,
            no_volume: false,
            nothing_planned: false,
            model: Model::Counted,
            tried: None,
        };
        assert_eq!(
            told_auto(&judged),
            "fn3 auto saves 12,300,000 carries 8,620: compiled\n\
             fn5 auto saves -1,200 carries 0: left out, by the profile it would lose\n\
             auto saves 12,300,000 carries 179,508 costs 24,976,088: pays\n"
        );
        let not = cig_codegen::Judged {
            pays: false,
            functions: Vec::new(),
            ..judged.clone()
        };
        assert_eq!(
            told_auto(&not),
            "auto saves 12,300,000 carries 179,508 costs 24,976,088: does not pay\n"
        );
        let nothing = cig_codegen::Judged {
            nothing_planned: true,
            ..not.clone()
        };
        assert_eq!(
            told_auto(&nothing),
            "auto: the plan names nothing to compile: nothing is weighed\n"
        );
        let none = cig_codegen::Judged {
            no_volume: true,
            ..not
        };
        assert_eq!(
            told_auto(&none),
            "auto: the profile was measured with a quantum of 0 and has no volume: nothing is compiled\n"
        );
    }

    /// Standard input is cut at the profile's first byte, counted from
    /// its end; without `--profile` nothing is cut.
    #[test]
    fn standard_input_is_cut_where_the_count_says() {
        let input = b"module-profile";
        assert_eq!(cut(input, None), Ok((&input[..], None)));
        assert_eq!(
            cut(input, Some(7)),
            Ok((&b"module-"[..], Some(&b"profile"[..])))
        );
        assert_eq!(cut(input, Some(0)), Ok((&input[..], Some(&b""[..]))));
        assert_eq!(cut(input, Some(14)), Ok((&b""[..], Some(&input[..]))));
        assert_eq!(
            cut(input, Some(15)).unwrap_err(),
            "`--profile 15` counts more bytes than standard input holds, which is 14"
        );
        assert!(cut(b"", Some(usize::MAX)).is_err());
    }

    /// A profile is read by `cig-native`'s reader and held to the
    /// module's hash; a refusal names what was refused, and for another
    /// module both hashes.
    #[test]
    fn a_profile_is_read_and_held_to_its_module() {
        let of = |module: [u8; 32]| Profile::new(module, 0, 0, 0);
        let bytes = of([7; 32]).to_bytes().expect("a profile");
        assert_eq!(profile_of(&bytes, [7; 32], "the module"), Ok(of([7; 32])));
        let other = profile_of(&bytes, [8; 32], "the module").unwrap_err();
        assert_eq!(
            other,
            format!(
                "the profile is of another module: it names {}, and the module is {}",
                "07".repeat(32),
                "08".repeat(32)
            )
        );
        assert_eq!(
            profile_of(&[], [7; 32], "the module").unwrap_err(),
            "the last 0 bytes of standard input do not read as a profile: it ends inside its header, at byte 0"
        );
        let mut more = bytes.clone();
        more.push(0);
        assert_eq!(
            profile_of(&more, [7; 32], "the module").unwrap_err(),
            "the last 129 bytes of standard input do not read as a profile: bytes follow its last record, at byte 128"
        );
    }

    /// A profile of another format is refused with both numbers, by its
    /// first ten bytes alone; bytes that do not start as a profile does
    /// are the reader's to refuse.
    #[test]
    fn a_profile_of_another_format_is_refused_with_both_numbers() {
        let bytes = Profile::new([7; 32], 0, 0, 0)
            .to_bytes()
            .expect("a profile");
        assert_eq!(other_format(&bytes), None);
        for format in [0, 1, profile::FORMAT + 1, u16::MAX] {
            let mut other = bytes.clone();
            other[8..10].copy_from_slice(&format.to_le_bytes());
            assert_eq!(other_format(&other), Some(format));
            // Format 1's header was 64 bytes: the number is read
            // before anything of the length is.
            assert_eq!(other_format(&other[..10]), Some(format));
            assert_eq!(
                profile_of(&other[..64], [7; 32], "the module").unwrap_err(),
                format!(
                    "the last 64 bytes of standard input are a profile of format {format}, and this compiler reads format {}",
                    profile::FORMAT
                )
            );
        }
        assert_eq!(other_format(&bytes[..9]), None);
        assert_eq!(other_format(b"not a profile"), None);
    }

    /// A profile is taken as `cig` hands one over: with no judging and
    /// no maker's name. The bytes read are then the bytes an entry's
    /// recorded hash is of, marks and all.
    #[test]
    fn a_profile_is_held_to_what_a_compiler_is_handed() {
        use cig_native::profile::{Bucket, Function, Left};
        let marked = Profile {
            judged: [3; 32],
            maker: [9; 32],
            functions: vec![Function {
                lost: 1,
                left: vec![Left { pc: 2, count: 1 }],
                closed: vec![5],
                ..Function::new(0, Bucket::Reached)
            }],
            ..Profile::new([7; 32], 0, 0, 0)
        };
        let handed = marked.for_compiler();
        assert_eq!(not_handed(&handed), None);
        let bytes = handed.to_bytes().expect("a profile");
        // The marks stay in what is handed, under no name.
        assert_eq!(
            profile_of(&bytes, [7; 32], "the module"),
            Ok(handed.clone())
        );
        let refused = |profile: Profile| {
            let bytes = profile.to_bytes().expect("a profile");
            profile_of(&bytes, [7; 32], "the module").unwrap_err()
        };
        assert_eq!(
            refused(marked.clone()),
            "the profile is not as a compiler is handed one: it says what was last judged of it"
        );
        assert_eq!(
            refused(Profile {
                judged: profile::NOT_JUDGED,
                ..marked
            }),
            "the profile is not as a compiler is handed one: it names the compiler its marks are of"
        );
    }

    /// A message with a place is said with its line and column first.
    #[test]
    fn a_place_in_the_script_comes_first() {
        let at = cigscript::syntax::span::Span::new(4, 9, 2, 3);
        assert_eq!(placed(Some(at), "what"), "2:3: what");
        assert_eq!(placed(None, "what"), "what");
    }

    /// The generator's own error and a panic under it are both the
    /// generator's failure (status 4), told apart for the line.
    #[test]
    fn a_generator_that_fails_or_panics_is_caught() {
        assert!(matches!(guarded(|| Ok(7)), Ok(7)));
        let said = guarded::<()>(|| {
            Err(cig_codegen::Error::BodyTooMany {
                what: "bodies",
                count: 1,
            })
        });
        assert!(matches!(said, Err(Failed::Said(_))), "{said:?}");
        let panicked = guarded::<()>(|| panic!("a defect"));
        assert!(matches!(panicked, Err(Failed::Panicked)), "{panicked:?}");
    }

    #[test]
    fn a_message_of_several_lines_is_said_in_one() {
        assert_eq!(line("one\n  two\r\n\tthree\n"), "one two three");
        assert_eq!(line("as it is"), "as it is");
    }
}
