// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! A build: each script checked as `cig check` checks it, its pin held to
//! the runtime, and the program written beside where it goes and moved into
//! place whole. A program whose bytes are already there is not touched,
//! not even its time.

use crate::project::Job;
use crate::runtime::{Runtime, Target};
use cig_codegen::BackEnd;
use cigscript::cli::Ctx;
use cigscript::diagnostics::{usage, Diagnostic};
use cigscript::program::{self, Section, Stage};
use cigscript::syntax::span::Span;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::Path;

/// Exit codes, the same as cig's for the same things.
pub mod exit {
    pub const OK: i32 = 0;
    pub const DIFFERS: i32 = 1;
    pub const CHECK: i32 = 2;
    pub const USAGE: i32 = 3;
}

/// What came of one script.
pub struct Built {
    pub job: Job,
    /// The program's sha256, hex.
    pub sha256: String,
    pub bytes: u64,
    /// False when the program was already there, byte for byte.
    pub written: bool,
    /// The stage the program is (read back from it when it was up to date).
    pub stage: Option<Stage>,
    /// For a stage `c` program this build wrote: what of it has native
    /// code.
    pub native: Option<Counted>,
    /// What made its machine code, where it has some, by name.
    pub backend: Option<String>,
    /// What the build said besides, each as it is printed: the check's
    /// warnings and the build's notes (a program that is another stage
    /// than was asked for, and why). `--json` carries them, where
    /// nothing is printed.
    pub warnings: Vec<String>,
}

/// What of a script has native code: how many of its functions do (a
/// body, an entry for a row of argument types, or both), how many run
/// as bytecode alone, and why each row of argument types that got no
/// entry got none. The top level is no function to a person reading the
/// count: `top` says whether it has a body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub compiled: usize,
    pub left: usize,
    pub why: Vec<String>,
    /// The top level has a body.
    pub top: bool,
    /// How many functions have a body, the top level among them.
    pub bodies: usize,
    /// How many functions have an entry for some row of argument types.
    pub typed: usize,
    /// The native code's length in bytes.
    pub bytes: usize,
    /// How many functions, the top level among them, the compiler
    /// weighed and gave no body: the bytecode runs them faster than
    /// machine code that has to call the interpreter at every other
    /// instruction. A function's loops and its straight code are
    /// weighed; of the top level, which runs once, only its loops.
    pub weighed: usize,
    /// The top level is one of them: it has a loop, and none of its
    /// loops would run faster as native code.
    pub top_weighed: bool,
    /// How many functions have a body with a guess from a declared type
    /// (decision 0022): the functions the program's section `guesses`
    /// holds a record of that have a body.
    pub guessed: usize,
}

/// Which functions a build gives a body, how a body keeps its registers,
/// and what makes the machine code.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bodies {
    pub rule: cig_native::Rule,
    pub mode: cig_codegen::Mode,
    /// The back end that was asked for. Without one it is the one that is
    /// taken for the machine the code is for ([`BackEnd::auto`]).
    pub by: Option<BackEnd>,
    /// What a `.cigar` file declares is compiled as guesses
    /// ([`cigcompile::declared`]). `CIGCOMPILE_DECLARED=0` turns it off,
    /// for the compiler's own tests and measurements: the program is then
    /// the one the lowered text alone gives.
    pub declared: bool,
}

/// What a build's machine code is guessed from, beside what the generator
/// proves.
#[derive(Clone, Copy)]
pub enum Guesses<'a> {
    /// Nothing: a `.cig` script, and a `.cigar` file with nothing declared.
    None,
    /// What a `.cigar` file declares, as its checker gives it
    /// (`cigarscript::prepare::Prepared::types`).
    Declared(&'a [cigarscript::prepare::TypeRow]),
    /// The profile a program carries in its section `guesses`: what
    /// `verify` compiles the program again with.
    Kept(&'a cig_codegen::Profile),
}

impl Bodies {
    /// What a build makes: a body for every function with a loop.
    ///
    /// `CIGCOMPILE_BODIES` changes it, for the compiler's own tests:
    /// `none`, `loops` or `every` for which functions, and
    /// `every-frame` or `every-checked` to give every function a body
    /// that keeps every register in the frame (the second also holds
    /// each type the compiler proved to the register's real value).
    /// `every-audited` is `every` with what the generator knows of the frame and of
    /// lists and maps held to the memory it is of. `loops-audited` does that to what a build
    /// makes: there the runtime comes into fewer places, and what is known of a loop is more.
    /// `every-held-late` and `every-held-early` are `every` with each register that is lent
    /// something holding that as late as it may, and as early. `every-asks` is `every` with each
    /// store asking whether it may have closed a ring, also where the compiler knows that none comes
    /// of it. `every-promoted` makes each body
    /// one instruction at a time, as a build makes the few it can't walk. A program
    /// records which functions were given one; `verify` reads the same variable for
    /// how.
    pub fn made_by(by: Option<BackEnd>) -> Bodies {
        use cig_codegen::Mode;
        use cig_native::Rule;
        let (rule, mode) = match std::env::var("CIGCOMPILE_BODIES").as_deref() {
            Ok("none") => (Rule::None, Mode::SHIPS),
            Ok("every") => (Rule::Every, Mode::SHIPS),
            Ok("every-promoted") => (Rule::Every, Mode::Promoted),
            Ok("every-frame") => (Rule::Every, Mode::Frame),
            Ok("every-checked") => (Rule::Every, Mode::Checked),
            Ok("every-audited") => (Rule::Every, Mode::WalkedAudited),
            Ok("loops-audited") => (Rule::Loops, Mode::WalkedAudited),
            Ok("every-held-late") => (Rule::Every, Mode::HeldLate),
            Ok("every-held-early") => (Rule::Every, Mode::HeldEarly),
            Ok("every-asks") => (Rule::Every, Mode::EveryStoreAsks),
            _ => (Rule::Loops, Mode::SHIPS),
        };
        let declared = std::env::var("CIGCOMPILE_DECLARED").map_or(true, |v| v != "0");
        Bodies {
            rule,
            mode,
            by,
            declared,
        }
    }

    /// The rule a section was built with, the back end its program's record
    /// names, and the mode `CIGCOMPILE_BODIES` names: what `verify` compiles
    /// again with.
    pub fn as_recorded(rule: cig_native::Rule, by: BackEnd) -> Bodies {
        Bodies {
            rule,
            ..Bodies::made_by(Some(by))
        }
    }
}

/// What cig Flint was called before it had a name (otmof-ops/cig-script#339,
/// step 4d). As a back end's name it names none any more.
pub const FLINT_BEFORE: &str = "own";

/// The back end `--backend` names, or `CIG_BACKEND` for one that is not
/// given: `None` for `auto`, and for nothing. A name that none has is
/// refused: a build must not pass for one it is not. The name Flint had
/// before ([`FLINT_BEFORE`]) is refused with the one it has.
pub fn back_end_asked(flag: Option<&str>) -> Result<Option<BackEnd>, Diagnostic> {
    let (from, name) = match flag {
        Some(name) => ("--backend", name.to_string()),
        None => (
            "CIG_BACKEND",
            std::env::var("CIG_BACKEND").unwrap_or_default(),
        ),
    };
    if matches!(name.as_str(), "" | "auto") {
        return Ok(None);
    }
    if name == FLINT_BEFORE {
        let instead = match flag {
            Some(_) => "type --backend flint",
            None => "set CIG_BACKEND=flint",
        };
        return Err(usage("the back end `own` is called `flint` now").with_hint(instead));
    }
    let known = cig_codegen::BACK_ENDS;
    BackEnd::named(&name).map(Some).ok_or_else(|| {
        usage(format!(
            "{from} is `{}`, and this cigcompile has {}",
            name.escape_debug(),
            known.join(" and ")
        ))
        .with_hint(
            "`cigcompile targets` says which back ends each machine has; auto takes the first",
        )
    })
}

/// The back ends that make machine code for `triple`, the one that is taken
/// where nothing is said first: none for a target that loads no native code.
pub fn back_ends_for(triple: &str) -> Vec<BackEnd> {
    let Some(arch) = native_arch(triple) else {
        return Vec::new();
    };
    let first = BackEnd::auto(arch);
    let mut all = BackEnd::ALL.to_vec();
    all.sort_by_key(|by| *by != first);
    all
}

/// The stage of the program at `path`, from its record.
pub fn stage_at(path: &Path) -> Option<Stage> {
    recorded_at(path).map(|(stage, _)| stage)
}

/// The stage of the program at `path`, and what made its machine code
/// where it has some, from its record.
fn recorded_at(path: &Path) -> Option<(Stage, Option<String>)> {
    let mut f = std::fs::File::open(path).ok()?;
    let program = program::read(&mut f).ok().flatten()?;
    let by = program.summary()["backend"].as_str().map(str::to_string);
    Some((program.stage(), by))
}

pub fn read_script(ctx: &Ctx, job: &Job) -> Result<String, i32> {
    // A program records its script's name and prints it; cig refuses to run
    // one whose name holds a control or invisible character (E1050), so
    // none is made (otmof-ops/cig-script#137).
    let recorded = recorded_file(job);
    if !cigscript::program::printable(&recorded) {
        let d = usage(format!(
            "{}: the script's name holds a control or invisible character, and a program prints the name it was compiled from",
            recorded.escape_debug()
        ))
        .code("E1009")
        .with_hint("rename the script to a name that shows as it is, then build again");
        cigscript::cli::report(ctx, &d, None, None);
        return Err(exit::USAGE);
    }
    std::fs::read_to_string(&job.script).map_err(|e| {
        let d = usage(format!("cannot read {}: {e}", job.file))
            .code("E1000")
            .with_hint("name a .cig or .cigar script you can read");
        cigscript::cli::report(ctx, &d, None, None);
        exit::USAGE
    })
}

/// What a build does besides compile: the SBOM, the strength a `.cigar`
/// script is held to (`--strength`; a `.cig` script is always mild), the
/// stage asked for, the level the program is lowered at, whether every
/// argument is the program's, and what makes its machine code.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub sbom: bool,
    pub strength: Option<cigarscript::features::Strength>,
    /// `--stage`: `None` makes the best stage that can be had
    /// ([`stage_of`]).
    pub stage: Option<Stage>,
    /// `-O`: the level the bytecode is lowered at, recorded as `opt`.
    pub opt: u8,
    /// `--args direct`: every argument is the program's, as a script's
    /// `pack { own_flags: true }` says.
    pub args_direct: bool,
    /// `--backend` or `CIG_BACKEND`: what makes the machine code. `None`
    /// takes the target's own ([`BackEnd::auto`]).
    pub backend: Option<BackEnd>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            sbom: false,
            strength: None,
            stage: None,
            opt: cigscript::lower::DEFAULT_LEVEL,
            args_direct: false,
            backend: None,
        }
    }
}

/// Why a script cannot be a stage `b` program: the first thing that
/// stopped its lowering, and where, when it has a place in the script.
#[derive(Clone, Debug)]
pub struct NotB {
    pub what: String,
    pub span: Option<Span>,
    /// The compiler's own defect, not something the script holds.
    pub bug: bool,
}

impl NotB {
    /// `file:line:col: what`, or `file: what`.
    pub fn said(&self, file: &str) -> String {
        match self.span {
            Some(s) => format!("{file}:{}:{}: {}", s.line, s.col, self.what),
            None => format!("{file}: {}", self.what),
        }
    }
}

/// The bytecode a stage `b` program carries: the script lowered to CIR,
/// through the passes of level `opt`, to bytecode, verified, and loaded by
/// this cig's VM (its builtins, prelude names and burn-op kinds), with no
/// instruction the VM lists as not built. `Err` names the first thing that
/// stops it. The bytes are the module as `serialize_module` writes it.
///
/// The lowering is `cigscript::lower::module_bytes_at`, the function
/// `cig run` reaches through `module_bytes`; this parses and checks the
/// script first and words what it returns.
pub fn bytecode_of(source: &str, file: &str, opt: u8) -> Result<Vec<u8>, NotB> {
    let program = cigscript::syntax::parse(source).map_err(|d| NotB {
        what: d.message,
        span: d.span,
        bug: false,
    })?;
    if let Some(d) = cigscript::check::check(&program, &[])
        .errors
        .into_iter()
        .next()
    {
        return Err(NotB {
            what: d.message,
            span: d.span,
            bug: false,
        });
    }
    cigscript::lower::module_bytes_at(&program, file, opt).map_err(|s| NotB {
        what: if s.bug {
            format!("{}, a cigcompile bug", s.what)
        } else {
            s.what
        },
        span: s.span,
        bug: s.bug,
    })
}

/// The native code a stage `c` program carries beside its bytecode.
pub struct Native {
    /// The `native` section's body: empty when no function compiled.
    pub section: Vec<u8>,
    /// What of the script it is code for.
    pub counted: Counted,
    /// What made it.
    pub by: BackEnd,
    /// The profile the bodies were guessed from, as its bytes: the
    /// program's section `guesses`. `None` where no guess came of what
    /// was declared, and the code is then what no profile gives.
    pub guesses: Option<Vec<u8>>,
}

/// The bytecode and the native code of a stage `c` program: the script
/// lowered as [`bytecode_of`] lowers it, the types of its functions
/// inferred across calls (`cigscript::lower::cir::infer`), every
/// specialization that qualifies compiled for `arch` as an entry, and a
/// body for every function `bodies` gives one (`cig_codegen`). The
/// entries are compiled from the IR the bytecode was lowered from, the
/// bodies from the bytecode itself, and the section names that module
/// by its hash. `section` is empty when nothing was compiled; `why`
/// then says why no row of argument types got an entry, one by one.
///
/// `guesses` is what the bodies are guessed from (decision 0022). What a
/// `.cigar` file declares becomes a profile of the module
/// ([`cigcompile::declared::profile`]) and the bodies are compiled from
/// it, each guess behind its compare. Where no function with a body has
/// a record in that profile, the section is compiled with no profile and
/// none is kept: a program says it was guessed from something only where
/// it was.
pub fn native_of(
    source: &str,
    file: &str,
    opt: u8,
    arch: cig_native::Arch,
    bodies: Bodies,
    guesses: Guesses<'_>,
) -> Result<(Vec<u8>, Native), NotB> {
    let said = |d: cigscript::diagnostics::Diagnostic| NotB {
        what: d.message,
        span: d.span,
        bug: false,
    };
    let bug = |what: String| NotB {
        what: format!("{what}, a cigcompile bug"),
        span: None,
        bug: true,
    };
    let program = cigscript::syntax::parse(source).map_err(said)?;
    if let Some(d) = cigscript::check::check(&program, &[])
        .errors
        .into_iter()
        .next()
    {
        return Err(said(d));
    }
    let lowered = cigscript::lower::lowered_with_cir(&program, file, opt).map_err(|s| NotB {
        what: if s.bug {
            format!("{}, a cigcompile bug", s.what)
        } else {
            s.what
        },
        span: s.span,
        bug: s.bug,
    })?;
    // The generator's own defects are errors it returns; a panic under it
    // (Cranelift's) is one too, and is said as one.
    let by = bodies.by.unwrap_or(BackEnd::auto(arch));
    // It has no way to know how many processors there are, and makes the same bytes
    // with any number of threads.
    cig_codegen::use_threads(std::thread::available_parallelism().map_or(1, |n| n.get()));
    let compiled_from = |profile: Option<&cig_codegen::Profile>| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let to = cig_codegen::For { arch, by };
            // The only profile a build compiles from is one of declared
            // types (what a `.cigar` file says, or what a program keeps of
            // it), which is no run's.
            cig_codegen::script_section_declared(&lowered, to, bodies.rule, bodies.mode, profile)
        }))
        .map_err(|_| bug("the code generator panicked".to_string()))?
        .map_err(|e| bug(e.to_string()))
    };
    let mut profile = match guesses {
        Guesses::None => None,
        Guesses::Declared(rows) => cigcompile::declared::profile(rows, &lowered.bytes),
        Guesses::Kept(kept) => Some(kept.clone()),
    };
    let mut made = compiled_from(profile.as_ref())?;
    // The functions with a body that the profile holds a record of.
    let guessed_in = |made: &cig_codegen::ScriptSection, profile: &cig_codegen::Profile| {
        let with_body: BTreeSet<u32> = made.section.bodies.iter().map(|b| b.func).collect();
        let recorded = profile.functions.iter();
        recorded.filter(|f| with_body.contains(&f.index)).count()
    };
    let mut guessed = profile.as_ref().map_or(0, |p| guessed_in(&made, p));
    if guessed == 0 && matches!(guesses, Guesses::Declared(_)) && profile.is_some() {
        // What was declared reaches no body: the code is the one no
        // profile gives, and the program keeps none.
        profile = None;
        made = compiled_from(None)?;
    }
    if profile.is_none() {
        guessed = 0;
    }
    let index = &made.index;
    // The functions with a body, by their index in the module.
    let with_body: BTreeSet<u32> = made.section.bodies.iter().map(|b| b.func).collect();
    let weighed = made.bodies.iter().filter(|o| o.weighed).count();
    let top_weighed = made.bodies.first().is_some_and(|o| o.weighed);
    let name = |f: cigscript::lower::cir::ir::FuncId| {
        lowered
            .cir
            .funcs
            .get(f.0 as usize)
            .and_then(|f| f.name.clone())
            .unwrap_or_else(|| "a function without a name".to_string())
    };
    // A function has native code when it has a body, or an entry for one
    // of its rows of argument types. The top level (function 0) is not
    // one of the script's functions to a person reading the count; nor is
    // a function of the IR that the module does not hold (one nothing
    // makes).
    let top = cigscript::lower::cir::ir::FuncId(0);
    let functions: BTreeSet<_> = lowered.funcs.iter().filter(|f| **f != top).collect();
    let typed: BTreeSet<_> = made
        .entries
        .iter()
        .filter(|o| o.compiled)
        .map(|o| o.func)
        .collect();
    let compiled: BTreeSet<_> = functions
        .iter()
        .filter(|f| typed.contains(**f) || index.get(**f).is_some_and(|at| with_body.contains(at)))
        .collect();
    let counted = Counted {
        compiled: compiled.len(),
        left: functions.len().saturating_sub(compiled.len()),
        why: made
            .entries
            .iter()
            .filter(|o| !o.compiled && o.func != top)
            .map(|o| format!("`{}`: {}", name(o.func), o.why))
            .collect(),
        top: with_body.contains(&0),
        bodies: with_body.len(),
        typed: typed.len(),
        bytes: made.section.code.len(),
        weighed,
        top_weighed,
        guessed,
    };
    let section = match made.section.entries.is_empty() && made.section.bodies.is_empty() {
        true => Vec::new(),
        false => made
            .section
            .to_bytes()
            .map_err(|e| bug(format!("the native section is not one: {e}")))?,
    };
    let guesses = match &profile {
        Some(p) => Some(
            p.to_bytes()
                .map_err(|e| bug(format!("the guesses are not a profile: {e}")))?,
        ),
        None => None,
    };
    let native = Native {
        section,
        counted,
        by,
        guesses,
    };
    Ok((lowered.bytes, native))
}

/// The machine native code is compiled for, when a program for `triple`
/// can load it: Linux and macOS on x86-64 and aarch64, and Windows on
/// x86-64. It is the compiler's side of what the runtime says for its own
/// target (`cig_native::loader::LOADS`): the same systems, by their
/// triples. The code is the same bytes for a processor whatever the
/// system, since it is made for one calling convention a processor
/// (`cig_native::loader::CONVENTION`).
///
/// Not yet: aarch64 on Windows, which has no loader.
pub fn native_arch(triple: &str) -> Option<cig_native::Arch> {
    let linux = triple.contains("-linux-");
    let windows = triple.contains("-pc-windows-");
    let macos = triple.ends_with("-apple-darwin");
    match triple.split('-').next() {
        Some("x86_64") if linux || windows || macos => Some(cig_native::Arch::X86_64),
        Some("aarch64") if linux || macos => Some(cig_native::Arch::Aarch64),
        _ => None,
    }
}

/// Why a program for a target, made from a runtime, carries no native
/// code whatever its script holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoNative {
    /// A program for this triple loads no native code ([`native_arch`]).
    Target { triple: String },
    /// The runtime runs no stage `c` program. `stages` is what its bytes
    /// say it runs (`ab`).
    Runtime {
        path: std::path::PathBuf,
        version: String,
        stages: String,
    },
    /// The runtime reads another bytecode than this compiler writes.
    Bytecode(OtherBytecode),
    /// The runtime's bytes cannot be read.
    Unread {
        path: std::path::PathBuf,
        why: String,
    },
}

/// A runtime of the pinned version that reads another bytecode than this
/// compiler writes, and so runs no program of its but a stage `a` one.
///
/// A released cigcompile pins a released cig, and the two agree. One built
/// from its source between two releases of cig pins cig's source: that
/// still has the version of the release before it, and may write bytecode
/// the release's own binaries do not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherBytecode {
    pub path: std::path::PathBuf,
    pub version: String,
    /// The bytecode format version it reads.
    pub reads: u32,
}

impl OtherBytecode {
    /// The reason, as a build says it after the script's name.
    pub fn said(&self) -> String {
        format!(
            "its runtime, cig {} at {}, reads bytecode {}, and this cigcompile writes {}",
            self.version,
            self.path.display(),
            self.reads,
            cigscript::cig_bytecode::FORMAT_VERSION
        )
    }

    /// The runtime to pass instead.
    pub fn way(&self, target: &Target) -> String {
        format!(
            "pass the cig this cigcompile was built with, with --runtime (cig-runtime, built for {} from cigcompile's source, is it)",
            target.triple
        )
    }
}

/// What a build's runtime runs of the programs this compiler can make for
/// a target: read from its bytes once a build.
pub struct Runs {
    /// The machine native code is compiled for, or why there is none.
    pub native: Result<cig_native::Arch, NoNative>,
    /// Set where it runs neither stage `b` nor stage `c` programs of this
    /// compiler's.
    pub other: Option<OtherBytecode>,
}

impl Runs {
    pub fn of(target: &Target, runtime: &Runtime) -> Runs {
        let other = other_bytecode(runtime);
        let native = match (native_for(target, runtime), &other) {
            (Err(NoNative::Target { triple }), _) => Err(NoNative::Target { triple }),
            (_, Some(other)) => Err(NoNative::Bytecode(other.clone())),
            (native, None) => native,
        };
        Runs { native, other }
    }
}

/// `runtime`, where it reads another bytecode than this compiler writes.
/// One that cannot be read is none: the build says that when it reads it.
pub fn other_bytecode(runtime: &Runtime) -> Option<OtherBytecode> {
    let reads = program::runtime_bytecode(runtime.bytes().ok()?);
    (reads != u32::from(cigscript::cig_bytecode::FORMAT_VERSION)).then(|| OtherBytecode {
        path: runtime.path.clone(),
        version: runtime.version.clone(),
        reads,
    })
}

impl NoNative {
    /// The reason, as a build says it after the script's name.
    pub fn said(&self) -> String {
        match self {
            NoNative::Target { triple } => {
                format!("native code is built for Linux and macOS on x86-64 and aarch64 and for Windows on x86-64, not for {triple}")
            }
            NoNative::Runtime {
                path,
                version,
                stages,
            } => format!(
                "its runtime, cig {version} at {}, runs {}, not stage c",
                path.display(),
                stages_said(stages)
            ),
            NoNative::Bytecode(other) => other.said(),
            NoNative::Unread { path, why } => {
                format!("its runtime {} cannot be read ({why})", path.display())
            }
        }
    }

    /// How to get native code for a program whose runtime runs none: a
    /// runtime that does. `pinned` is the stages cig's pinned release runs
    /// ([`crate::digests::stages`]): `cigcompile fetch` is named only when
    /// what it keeps runs stage `c`, and then as the path to pass, because
    /// a build that finds a cig on this machine never looks at the kept
    /// release. `None` where no runtime gives the target native code.
    pub fn a_way_to_native(&self, target: &Target, pinned: &str) -> Option<String> {
        let NoNative::Runtime { version, .. } = self else {
            return None;
        };
        let built = format!(
            "a cig {version} that runs stage c with --runtime (cig-runtime, built for {} from cigcompile's source, is one)",
            target.triple
        );
        let released = crate::runtime::TARGETS
            .iter()
            .any(|t| t.triple == target.triple);
        Some(match pinned.contains('c') && released {
            true => format!(
                "pass cig's release with --runtime (cigcompile fetch --target {} keeps it and prints where it is), or {built}",
                target.triple
            ),
            false => format!("pass {built}"),
        })
    }

    /// What to do about a refused `--stage c` (`E1011`): every way named
    /// makes a program.
    pub fn hint(&self, target: &Target, pinned: &str) -> String {
        match self {
            NoNative::Target { triple } => format!(
                "leave out --stage c: a build for {triple} makes a stage b program, the fastest there is for it, or a stage a program from a script that does not lower"
            ),
            NoNative::Runtime { .. } => format!(
                "{}, or leave out --stage c for a stage b program, the best this runtime runs",
                self.a_way_to_native(target, pinned)
                    .expect("a runtime has a way")
            ),
            NoNative::Bytecode(other) => format!(
                "{}, or leave out --stage c for a stage a program, the one this runtime runs",
                other.way(target)
            ),
            NoNative::Unread { .. } => "pass a cig binary you can read with --runtime".to_string(),
        }
    }
}

/// The stages in `letters`, in words: `ab` is `stages a and b`.
pub fn stages_said(letters: &str) -> String {
    let each: Vec<String> = letters.chars().map(String::from).collect();
    match each.as_slice() {
        [] => "no stage".to_string(),
        [one] => format!("stage {one}"),
        [most @ .., last] => format!("stages {} and {last}", most.join(", ")),
    }
}

/// The machine a program for `target`, made from `runtime`, has native
/// code compiled for; or why it carries none, as the stages the runtime
/// says it runs have it. [`Runs::of`] asks which bytecode it reads
/// besides.
fn native_for(target: &Target, runtime: &Runtime) -> Result<cig_native::Arch, NoNative> {
    let triple = crate::runtime::triple_of(target, runtime);
    let Some(arch) = native_arch(&triple) else {
        return Err(NoNative::Target { triple });
    };
    // One search of the runtime's bytes for its mark, once a build.
    match runtime.bytes().map(program::runtime_stages) {
        Ok(stages) if stages.contains(Stage::C.as_str()) => Ok(arch),
        Ok(stages) => Err(NoNative::Runtime {
            path: runtime.path.clone(),
            version: runtime.version.clone(),
            stages,
        }),
        Err(e) => Err(NoNative::Unread {
            path: runtime.path.clone(),
            why: e.to_string(),
        }),
    }
}

/// The best stage a build with no flag makes for `triple` on a runtime
/// that runs `stages` of this compiler's programs
/// ([`program::stages_made_for`]), when its script lowers and has
/// something to compile: `c` where the target loads native code and the
/// runtime runs it, else `b`, and `a` on a runtime that reads another
/// bytecode. What `cigcompile targets` prints.
pub fn best_stage(triple: &str, stages: &str) -> Stage {
    if native_arch(triple).is_some() && stages.contains('c') {
        Stage::C
    } else if stages.contains('b') {
        Stage::B
    } else {
        Stage::A
    }
}

/// Refuse `--stage b` and `--stage c` where the runtime reads another
/// bytecode than this compiler writes (`E1012`). Said for `file`, and
/// nothing is written.
pub fn no_bytecode(
    ctx: &Ctx,
    file: &str,
    stage: Stage,
    why: &OtherBytecode,
    target: &Target,
) -> i32 {
    let stage = stage.as_str();
    let d = usage(format!(
        "{file} cannot be a stage {stage} program: {}",
        why.said()
    ))
    .code("E1012")
    .with_hint(format!(
        "{}, or leave out --stage {stage} for a stage a program, the one this runtime runs",
        why.way(target)
    ));
    cigscript::cli::report(ctx, &d, None, None);
    exit::USAGE
}

/// Refuse `--stage c` where no script gets native code (`E1011`): the
/// target loads none, or its runtime runs none (`E1012` where that is
/// because it reads another bytecode). Said for `file`, and nothing is
/// written.
pub fn no_stage_c(ctx: &Ctx, file: &str, why: &NoNative, target: &Target) -> i32 {
    if let NoNative::Bytecode(other) = why {
        return no_bytecode(ctx, file, Stage::C, other, target);
    }
    let d = usage(format!(
        "{file} cannot be a stage c program: {}",
        why.said()
    ))
    .code("E1011")
    .with_hint(why.hint(target, &crate::digests::stages()));
    cigscript::cli::report(ctx, &d, None, None);
    exit::USAGE
}

/// `--stage c` for a target that loads no native code is refused
/// (`E1011`) before a runtime is looked for, so nothing is fetched for a
/// build that cannot be made. The script named is the first of the build.
pub fn stage_c_needs_native(ctx: &Ctx, jobs: &[Job], target: &Target) -> Result<(), i32> {
    if native_arch(target.triple).is_some() {
        return Ok(());
    }
    let why = NoNative::Target {
        triple: target.triple.to_string(),
    };
    let file = jobs.first().map_or("the script", |j| j.file.as_str());
    Err(no_stage_c(ctx, file, &why, target))
}

/// The stage a build makes, with its bytecode at stage `b` and `c` and
/// its native code at stage `c`; and the note a build says with it: why
/// a script is not the stage above the one it is.
pub struct Staged {
    pub stage: Stage,
    pub bytecode: Option<Vec<u8>>,
    pub native: Option<Native>,
    pub note: Option<String>,
}

/// The stage of one script. `runs` is what the build's runtime runs for
/// its target ([`Runs::of`]).
///
/// **On a runtime that reads another bytecode** than this compiler writes
/// a build with no flag is a stage `a` program, with a note that says why
/// and which runtime gives more, and `--stage b` and `--stage c` are
/// refused (`E1012`). What follows is of every other runtime.
///
/// **No flag** makes the best stage that can be had: stage `c` where the
/// target loads native code, its runtime runs it, and something of the
/// script is compiled; else stage `b` where the script lowers; else
/// stage `a`, with a note naming what did not lower. A target that
/// loads no native code and a script with nothing to compile are said
/// nothing about: the program is as fast as this compiler makes it. A
/// runtime that runs no stage `c` program, on a target that loads native
/// code, gets one note, and only for a script that would have native
/// code on a runtime that does: the note names a way to get one.
///
/// **`--stage c`** is native code, or an error. Where the target loads
/// none or the runtime runs none it is refused (`E1011`); a script that
/// does not lower is refused (`E1010`); a script with nothing that
/// would run faster as native code is the stage `b` program, which is
/// the same program, with a note that says why.
///
/// **`--stage b`** on a script that does not lower is `E1010`, and
/// **`--stage a`** never lowers.
pub fn stage_of(
    ctx: &Ctx,
    job: &Job,
    source: &str,
    opts: &Options,
    target: &Target,
    runs: &Runs,
    declared: &[cigarscript::prepare::TypeRow],
) -> Result<Staged, i32> {
    let bodies = Bodies::made_by(opts.backend);
    // The compiler's own tests want to hear of a function that was made the older way.
    if std::env::var("CIGCOMPILE_REFUSED").is_ok_and(|v| v == "error") {
        cig_codegen::refusals_are_errors();
    }
    // What a `.cigar` file declares, as guesses for the native code.
    let guesses = match bodies.declared && !declared.is_empty() {
        true => Guesses::Declared(declared),
        false => Guesses::None,
    };
    let a = |note: Option<String>| Staged {
        stage: Stage::A,
        bytecode: None,
        native: None,
        note,
    };
    if opts.stage == Some(Stage::A) {
        return Ok(a(None));
    }
    if let Some(other) = &runs.other {
        return match opts.stage {
            Some(stage) => Err(no_bytecode(ctx, &job.file, stage, other, target)),
            None => Ok(a(Some(format!(
                "note: {} is a stage a program: {}; for a faster one, {}\n",
                job.file,
                other.said(),
                other.way(target)
            )))),
        };
    }
    let native = &runs.native;
    // The script does not lower: refused when the stage was asked for.
    let refused = |n: &NotB, stage: Stage| {
        let s = stage.as_str();
        let mut d = usage(format!(
            "{} cannot be a stage {s} program: {}",
            job.file, n.what
        ))
        .code("E1010")
        .with_hint(match (n.bug, stage) {
            // The compiler's defect: the script is not what to change.
            (true, Stage::C) => format!("this is a defect of cigcompile, not of the script: build it with --stage b meanwhile, which is the same program without native code, and report it at {}", crate::installer::ISSUES),
            (true, _) => format!("this is a defect of cigcompile, not of the script: build it without --stage {s} meanwhile, and report it at {}", crate::installer::ISSUES),
            (false, _) => format!("build it without --stage {s} (a stage a program runs the same script on the tree-walker), or rewrite what the message names"),
        });
        if let Some(s) = n.span {
            d = d.at(s);
        }
        cigscript::cli::report(ctx, &d, Some(&job.file), Some(source));
        exit::USAGE
    };
    let file = recorded_file(job);
    let b = |bytecode: Vec<u8>, note: Option<String>| Staged {
        stage: Stage::B,
        bytecode: Some(bytecode),
        native: None,
        note,
    };
    let stage_b = |why: String| format!("note: {} is a stage b program: {why}\n", job.file);
    let c = |bytecode: Vec<u8>, native: Native| Staged {
        stage: Stage::C,
        bytecode: Some(bytecode),
        native: Some(native),
        note: None,
    };
    match opts.stage {
        Some(Stage::C) => {
            let arch = native
                .as_ref()
                .map_err(|why| no_stage_c(ctx, &job.file, why, target))?;
            match native_of(source, &file, opts.opt, *arch, bodies, guesses) {
                Err(n) => Err(refused(&n, Stage::C)),
                Ok((code, native)) if native.section.is_empty() => {
                    // No loop of the top level got native code (there
                    // is none, or none would run faster), and no
                    // function got any: neither an entry for its
                    // argument types nor a body.
                    let c = &native.counted;
                    let loops = match c.top_weighed {
                        false => "it has no loop",
                        true => "none of its loops would run faster as native code",
                    };
                    let why = match (c.left, c.why.first()) {
                        (0, _) if !c.top_weighed => {
                            "it has no loop and no function, so native code has nothing to add"
                                .to_string()
                        }
                        (0, _) => format!("{loops}, and it has no function"),
                        (_, Some(first)) => {
                            format!("{loops}, and none of its functions has native code of its own ({first})")
                        }
                        (_, None) => {
                            format!("{loops}, and none of its functions has native code of its own")
                        }
                    };
                    Ok(b(code, Some(stage_b(why))))
                }
                Ok((code, native)) => Ok(c(code, native)),
            }
        }
        Some(_) => bytecode_of(source, &file, opts.opt)
            .map(|code| b(code, None))
            .map_err(|n| refused(&n, Stage::B)),
        None => {
            // The best that can be had. Where the target loads native
            // code the script is compiled whether or not the runtime
            // runs it: that is what says whether the runtime is what
            // stands between this script and native code.
            let arch = match native {
                Ok(arch) => Some(*arch),
                Err(_) => native_arch(target.triple),
            };
            let compiled =
                arch.map(|arch| native_of(source, &file, opts.opt, arch, bodies, guesses));
            match (compiled, native) {
                // Native code, on a runtime that runs it.
                (Some(Ok((code, made))), Ok(_)) if !made.section.is_empty() => Ok(c(code, made)),
                // Native code, but for its runtime.
                (Some(Ok((code, made))), Err(why @ NoNative::Runtime { .. }))
                    if !made.section.is_empty() =>
                {
                    let way = why
                        .a_way_to_native(target, &crate::digests::stages())
                        .expect("a runtime has a way");
                    Ok(b(
                        code,
                        Some(stage_b(format!("{}; for native code, {way}", why.said()))),
                    ))
                }
                // Nothing to compile, or a runtime that cannot be read
                // (the build says that itself when it reads it).
                (Some(Ok((code, _))), _) => Ok(b(code, None)),
                // No native code: the script does not lower, the target
                // loads none, or the code generator failed.
                (failed, _) => match bytecode_of(source, &file, opts.opt) {
                    Ok(code) => Ok(b(
                        code,
                        match (failed, native) {
                            // The generator's defect on a runtime that
                            // would have run its code: said, not hidden.
                            (Some(Err(n)), Ok(_)) if n.bug => Some(stage_b(format!(
                                "{}; this is a defect of cigcompile, not of the script: report it at {}",
                                n.what,
                                crate::installer::ISSUES
                            ))),
                            _ => None,
                        },
                    )),
                    Err(n) => Ok(a(Some(format!(
                        "note: {} is a stage a program: {}\n",
                        job.file,
                        n.said(&job.file)
                    )))),
                },
            }
        }
    }
}

/// Whether every argument is the program's: the script's `pack` says
/// `own_flags: true`, or the build says `--args direct`.
pub fn own_flags(source: &str, opts: &Options) -> bool {
    opts.args_direct
        || cigscript::syntax::parse(source)
            .map(|p| p.own_flags())
            .unwrap_or(false)
}

/// A `.cigar` script, checked at its strength by `cigar`'s own checker and
/// lowered to the CigScript the program carries. A `.cig` script is
/// untouched. Errors are said here. Returns the script to compile, its
/// warnings (cigar's, for the build to say on every build) and, for
/// `.cigar`, the strength it was checked at.
pub fn lower_cigar(
    ctx: &Ctx,
    job: &Job,
    text: &str,
    strength: Option<cigarscript::features::Strength>,
) -> Result<Option<cigarscript::prepare::Prepared>, i32> {
    if !crate::project::is_cigar(&job.script) {
        return Ok(None);
    }
    let render = cigarscript::prepare::Render {
        json: ctx.json,
        plain: ctx.plain,
        color: ctx.color,
    };
    cigarscript::prepare::prepare(&job.script, &job.file, text, strength, render)
        .map(Some)
        .map_err(|()| exit::CHECK)
}

/// The script as the IR emitters read it: a `.cigar` script's lowering,
/// anything else as written.
pub fn read_for_ir(
    ctx: &Ctx,
    job: &Job,
    strength: Option<cigarscript::features::Strength>,
) -> Result<String, i32> {
    let text = read_script(ctx, job)?;
    Ok(lower_cigar(ctx, job, &text, strength)?
        .map(|p| p.source)
        .unwrap_or(text))
}

/// The experience warning for `strength full` (cigar-script#7): asked once
/// per project, remembered in the person's state, never asked of a run
/// nobody can answer. `Err` when the person says no.
fn experience_asked(job: &Job, asked: &mut BTreeSet<std::path::PathBuf>) -> Result<(), i32> {
    use cigarscript::experience as ex;
    let root = ex::project_root(&job.script);
    if !asked.insert(root.clone()) {
        return Ok(());
    }
    let said = ex::confirm_full(
        &ex::Dirs::from_env(),
        &root,
        ex::interactive(),
        &mut std::io::stdin().lock(),
        &mut std::io::stderr(),
    );
    if said == ex::Outcome::Declined {
        return Err(exit::USAGE);
    }
    Ok(())
}

/// Check a script: parse, then the checker, as `cig check` does. The
/// warnings are said here (and kept, to say again when a build changes
/// nothing); a program does not say them again on every start.
pub fn check(ctx: &Ctx, job: &Job, source: &str) -> Result<Vec<String>, i32> {
    let source = source.to_string();
    let parsed = match cigscript::syntax::parse(&source) {
        Ok(p) => p,
        Err(d) => {
            cigscript::cli::report(ctx, &d, Some(&job.file), Some(&source));
            return Err(exit::CHECK);
        }
    };
    let rep = cigscript::check::check(&parsed, &[]);
    if !rep.ok() {
        cigscript::cli::report_all(ctx, &rep.errors, &job.file, &source);
        return Err(exit::CHECK);
    }
    let warnings: Vec<String> = rep
        .warnings
        .iter()
        .map(|w| {
            w.render(Some(&job.file), Some(&source))
                .replacen("error[", "warning[", 1)
        })
        .collect();
    say_warnings(ctx, &warnings);
    Ok(warnings)
}

fn say_warnings(ctx: &Ctx, warnings: &[String]) {
    if !ctx.json {
        for w in warnings {
            eprint!("{}", ctx.yellow(w));
        }
    }
}

/// The script's pin, held to the cig the program will run on.
pub fn pin_holds(job: &Job, source: &str, runtime_version: &str) -> Result<(), Diagnostic> {
    let pin = match cigscript::pin::pin_for(&job.script, source) {
        Ok(Some(p)) => p,
        Ok(None) => return Ok(()),
        Err(e) => {
            return Err(usage(format!("{}: {e}", job.file))
                .code("E1003")
                .with_hint("fix the pin (`# cig >=1.15`), or remove it"))
        }
    };
    let v = cigscript::update::Version::parse(runtime_version)
        .expect("a runtime's version reads (runtime::load checked it)");
    if pin.constraint.satisfied_by(&v) {
        return Ok(());
    }
    Err(usage(format!(
        "{} asks for cig {}, and the program would run on cig {runtime_version}",
        job.file, pin.constraint
    ))
    .code("E1003")
    .with_hint(format!(
        "{}: build with the cigcompile for that cig, or move the pin once the script works on {runtime_version}",
        pin.describe(&job.script)
    )))
}

/// What a program records as its script: the file's name, never the path
/// it was built from. No folder of the build machine is in a program, and
/// a script gives the same bytes however it was named (#9).
pub fn recorded_file(job: &Job) -> String {
    job.script
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| job.file.clone())
}

/// What a program is made of, beside its runtime: format 2's record keys
/// and its sections after `source`.
pub struct Made<'a> {
    pub staged: &'a Staged,
    pub opt: u8,
    pub target: &'a str,
    pub own_flags: bool,
    /// For a script that was lowered from another file (a medium or full
    /// `.cigar` file), the body of section `written`: that file and where
    /// each place of the script was written in it, as cigar's lowering
    /// gives it. The program shows a run-time error there (cig's decision
    /// 0021).
    pub places: Option<&'a [u8]>,
}

/// The program's bytes: the runtime with the checked script appended in
/// format 2, its record's `stage`, `opt`, `target` and `own_flags` filled,
/// at stage `b` and `c` the `bytecode` section beside `source`, at
/// stage `c` the `native` section after it, with `backend`, the name of
/// what made that, before it the `guesses` section where the code was
/// guessed from what a `.cigar` file declares (with `guessed`, how many
/// functions), and last the `written` section of a script that was
/// lowered from another file.
pub fn program_bytes(
    job: &Job,
    source: &str,
    runtime: &Runtime,
    made: &Made,
) -> std::io::Result<Vec<u8>> {
    let mut b = program::Build::new(
        &job.name,
        &recorded_file(job),
        source,
        &format!("cigcompile {}", env!("CARGO_PKG_VERSION")),
        made.target,
    );
    b.stage = made.staged.stage;
    b.opt = made.opt.to_string();
    b.own_flags = made.own_flags;
    b.backend = made
        .staged
        .native
        .as_ref()
        .map(|native| native.by.name().to_string());
    if let Some(code) = &made.staged.bytecode {
        b.sections.push(Section {
            id: "bytecode".to_string(),
            version: cigscript::cig_bytecode::FORMAT_VERSION,
            encoding: program::Encoding::Stored,
            required: true,
            bytes: code.clone(),
        });
    }
    if let Some(guesses) = made.staged.native.as_ref().and_then(|n| n.guesses.as_ref()) {
        // What the native code was guessed from, for `verify` to compile
        // it again. Nothing that runs the program reads it.
        b.sections.push(Section {
            id: program::GUESSES_SECTION.to_string(),
            version: cig_native::profile::FORMAT,
            encoding: program::Encoding::Stored,
            required: false,
            bytes: guesses.clone(),
        });
    }
    b.guessed = made
        .staged
        .native
        .as_ref()
        .map(|n| n.counted.guessed as u32)
        .filter(|n| *n > 0);
    if let Some(native) = &made.staged.native {
        b.sections.push(Section {
            id: program::NATIVE_SECTION.to_string(),
            version: cig_native::VERSION as u16,
            encoding: program::Encoding::Stored,
            required: false,
            bytes: native.section.clone(),
        });
    }
    if let Some(places) = made.places {
        // Not required: a runtime that does not know the section runs the
        // program, and shows its places in the lowered text.
        b.sections
            .push(cigscript::written::section_of(places.to_vec()));
    }
    program::append2(runtime.bytes()?, &b).map_err(std::io::Error::other)
}

/// Build every job; the first failure stops the build (a later script is
/// not built from a project that is not whole).
///
/// `stage_to`, when passed, redirects where the program (and the SBOM)
/// is written for each job: a staging folder beside `job.out` on the
/// same filesystem. The job's `.out` stays the final path (what the
/// compiler says and what the cache keys on), and a later commit step
/// (`crate::stage::commit`) moves each staged file into place, so a
/// failed sign or emit leaves `--out` as it was (#66). When `stage_to`
/// is set, the fresh-cache fast path is bypassed: a staged file is new,
/// and the up-to-date optimisation would not apply anyway.
pub fn build(
    ctx: &Ctx,
    jobs: &[Job],
    target: &Target,
    runtime: Option<&Runtime>,
    index: &mut crate::cache::Index,
    opts: Options,
    stage_to: Option<&[std::path::PathBuf]>,
) -> Result<Vec<Built>, i32> {
    if let Some(s) = stage_to {
        assert_eq!(s.len(), jobs.len(), "stage_to must be parallel to jobs");
    }
    use crate::timings::{phase, progress};
    progress(
        serde_json::json!({"event": "start", "scripts": jobs.len(), "check_only": runtime.is_none()}),
    );
    let sbom = opts.sbom;
    // What this build's runtime runs of the programs made here ([`Runs`]),
    // read from it once, by the first script that is built: a build that
    // changes nothing never reads its runtime.
    let mut runs: Option<Runs> = None;
    let mut asked: BTreeSet<std::path::PathBuf> = BTreeSet::new();
    let mut out = Vec::new();
    for (n, job) in jobs.iter().enumerate() {
        progress(
            serde_json::json!({"event": "script", "script": job.file, "n": n + 1, "of": jobs.len()}),
        );
        let source = phase(&job.file, "read", || read_script(ctx, job)).inspect_err(|_| {
            progress(serde_json::json!({"event": "failed", "script": job.file}));
        })?;
        // A `.cigar` script is checked by cigar and compiled as what it
        // lowers to; `as_written` is the file as it is, for the SBOM.
        let as_written = source;
        let lowered = phase(&job.file, "lower", || {
            lower_cigar(ctx, job, &as_written, opts.strength)
        })
        .inspect_err(|_| {
            progress(serde_json::json!({"event": "failed", "script": job.file}));
        })?;
        let (source, cigar_warnings, places, types) = match lowered {
            Some(p) => {
                // What cigar's check found is said here, on every build and
                // before the question about full, in the order `cigar run`
                // says the two: whoever is asked has the warnings by then.
                say_warnings(ctx, &p.warnings);
                if runtime.is_some() && p.strength == cigarscript::features::Strength::Full {
                    experience_asked(job, &mut asked)?;
                }
                (p.source, Some(p.warnings), p.places, p.types)
            }
            None => (as_written.clone(), None, None, Vec::new()),
        };
        let check = |ctx: &Ctx, job: &Job, source: &str| match &cigar_warnings {
            // cigar's check read the lowered text through cig's own already,
            // and its warnings are said: none is left to say or to keep.
            Some(_) => Ok(Vec::new()),
            None => check(ctx, job, source),
        };
        // A build's warnings, for whoever reads them from the build: cigar's,
        // which are found again on every build, and then what is kept with
        // the program to say again (cig's own, and the note of its stage).
        let with_cigars = |kept: Vec<String>| -> Vec<String> {
            cigar_warnings
                .iter()
                .flatten()
                .cloned()
                .chain(kept)
                .collect()
        };
        let Some(runtime) = runtime else {
            phase(&job.file, "check", || check(ctx, job, &source)).inspect_err(|_| {
                progress(serde_json::json!({"event": "failed", "script": job.file}));
            })?;
            if let Err(d) = pin_holds(job, &source, crate::runtime::wanted()) {
                cigscript::cli::report(ctx, &d, None, None);
                return Err(exit::USAGE);
            }
            if ctx.json {
                println!("{}", serde_json::json!({"checked": job.file}));
            } else {
                println!("checked {}", job.file);
            }
            progress(serde_json::json!({"event": "checked", "script": job.file}));
            continue;
        };
        let key = crate::cache::key(&[
            env!("CARGO_PKG_VERSION"),
            cigscript::VERSION,
            target.triple,
            &runtime.path.to_string_lossy(),
            &format!("{:?}", runtime.id),
            &job.file,
            &recorded_file(job),
            &job.name,
            // A `.cigar` script is the text it lowers to and the file as
            // written: its warnings and its SBOM are of the second, and so
            // are the places its program shows (section `written`, which
            // a program built before it carried one does not have).
            &match &cigar_warnings {
                Some(_) => format!(
                    "{} as written {}, with its places and its types",
                    hex::encode(Sha256::digest(source.as_bytes())),
                    hex::encode(Sha256::digest(as_written.as_bytes()))
                ),
                None => hex::encode(Sha256::digest(source.as_bytes())),
            },
            // What a stage asked for means: `best` and `stage 2` are not
            // what an earlier cigcompile noted, when no flag made stage `a`
            // and `--stage c` could make a stage `b` program with a note.
            opts.stage.map_or("best", Stage::as_str),
            "stage 2",
            // Which bodies (the compiler's own tests ask for others), and
            // what makes them.
            &format!("{:?}", Bodies::made_by(opts.backend)),
            &opts.opt.to_string(),
            if opts.args_direct {
                "args-direct"
            } else {
                "args"
            },
        ]);
        // Where the program (and the SBOM) is written. With staging, a
        // path in the staging folder beside `job.out`; without, `job.out`
        // itself.
        let write_to: &std::path::Path = stage_to.map(|s| s[n].as_path()).unwrap_or(&job.out);
        // Unchanged since it was built: say the warnings again, check the
        // pin (a .cig-version may have come or gone), and touch nothing.
        // The fresh-cache fast path is bypassed with staging: the staged
        // path is a new empty folder, and the up-to-date optimisation
        // would not apply there.
        if stage_to.is_none() {
            if let Some((sha256, warnings)) =
                phase(&job.file, "index", || index.fresh(&job.out, &key))
            {
                say_warnings(ctx, &warnings);
                if let Err(d) = pin_holds(job, &source, &runtime.version) {
                    cigscript::cli::report(ctx, &d, None, None);
                    return Err(exit::USAGE);
                }
                let recorded = recorded_at(&job.out);
                let built = Built {
                    job: job.clone(),
                    sha256,
                    bytes: crate::cache::FileId::of(&job.out)
                        .map(|i| i.len)
                        .unwrap_or(0),
                    written: false,
                    stage: recorded.as_ref().map(|(stage, _)| *stage),
                    native: None,
                    backend: recorded.and_then(|(_, by)| by),
                    warnings: with_cigars(warnings),
                };
                if sbom {
                    if let Err(e) =
                        crate::sbom::write(job, &as_written, &built.sha256, runtime, &job.out)
                    {
                        let d = usage(format!("cannot write the SBOM beside the program: {e}"))
                            .code("E1004")
                            .with_hint("write it somewhere you can with -o");
                        cigscript::cli::report(ctx, &d, None, None);
                        return Err(exit::USAGE);
                    }
                }
                say(ctx, &built, target, runtime);
                progress(
                    serde_json::json!({"event": "built", "script": job.file, "program": job.out.to_string_lossy(), "written": false}),
                );
                out.push(built);
                continue;
            }
        }
        // `--stage c` is native code or an error (E1011): decided before
        // the script is looked at, and before any program of this build
        // is written (every script before this one was up to date). So is
        // `--stage b` on a runtime that reads another bytecode (E1012).
        let runs =
            &*runs.get_or_insert_with(|| phase(&job.file, "runtime", || Runs::of(target, runtime)));
        if let (Some(Stage::B), Some(other)) = (opts.stage, &runs.other) {
            progress(serde_json::json!({"event": "failed", "script": job.file}));
            return Err(no_bytecode(ctx, &job.file, Stage::B, other, target));
        }
        if let (Some(Stage::C), Err(why)) = (opts.stage, &runs.native) {
            progress(serde_json::json!({"event": "failed", "script": job.file}));
            return Err(no_stage_c(ctx, &job.file, why, target));
        }
        let mut warnings =
            phase(&job.file, "check", || check(ctx, job, &source)).inspect_err(|_| {
                progress(serde_json::json!({"event": "failed", "script": job.file}));
            })?;
        if let Err(d) = phase(&job.file, "pin", || {
            pin_holds(job, &source, &runtime.version)
        }) {
            cigscript::cli::report(ctx, &d, None, None);
            return Err(exit::USAGE);
        }
        let staged = phase(&job.file, "bytecode", || {
            stage_of(ctx, job, &source, &opts, target, runs, &types)
        })
        .inspect_err(|_| {
            progress(serde_json::json!({"event": "failed", "script": job.file}));
        })?;
        if let Some(note) = &staged.note {
            // Kept with the warnings, so a build that changes nothing
            // says it again.
            say_warnings(ctx, std::slice::from_ref(note));
            warnings.push(note.clone());
        }
        let made = Made {
            staged: &staged,
            opt: opts.opt,
            target: &crate::runtime::triple_of(target, runtime),
            own_flags: own_flags(&source, &opts),
            places: places.as_deref(),
        };
        let cannot_write = |e: std::io::Error, what: &str| {
            let d = usage(format!("cannot {what}: {e}"))
                .code("E1004")
                .with_hint(
                    "write it somewhere you can with -o, or free the space the message names",
                );
            cigscript::cli::report(ctx, &d, None, None);
            exit::USAGE
        };
        phase(&job.file, "runtime", || runtime.bytes().map(|_| ())).map_err(|e| {
            cannot_write(e, &format!("read the runtime {}", runtime.path.display()))
        })?;
        let bytes = phase(&job.file, "assemble", || {
            program_bytes(job, &source, runtime, &made)
        })
        .map_err(|e| cannot_write(e, &format!("read the runtime {}", runtime.path.display())))?;
        let sha256 = phase(&job.file, "hash", || hex::encode(Sha256::digest(&bytes)));
        let written = phase(&job.file, "write", || write_if_changed(write_to, &bytes))
            .map_err(|e| cannot_write(e, &format!("write {}", write_to.display())))?;
        // The cache keys on the final path, not the staged one: a later
        // build sees the final file (the commit step is what puts it
        // there) and the sha256 noted here still matches.
        index.note_program(&job.out, &key, &sha256, &warnings);
        if sbom {
            phase(&job.file, "sbom", || {
                crate::sbom::write(job, &as_written, &sha256, runtime, write_to)
            })
            .map_err(|e| cannot_write(e, "write the SBOM beside the program"))?;
        }
        progress(
            serde_json::json!({"event": "built", "script": job.file, "program": job.out.to_string_lossy(), "written": written}),
        );
        let built = Built {
            job: job.clone(),
            sha256,
            bytes: bytes.len() as u64,
            written,
            stage: Some(staged.stage),
            native: staged.native.as_ref().map(|n| n.counted.clone()),
            backend: staged.native.as_ref().map(|n| n.by.name().to_string()),
            warnings: with_cigars(warnings),
        };
        say(ctx, &built, target, runtime);
        out.push(built);
    }
    progress(serde_json::json!({"event": "done", "scripts": jobs.len()}));
    Ok(out)
}

fn say(ctx: &Ctx, b: &Built, target: &Target, runtime: &Runtime) {
    if ctx.json {
        println!(
            "{}",
            serde_json::json!({
                "script": b.job.file,
                "program": b.job.out.to_string_lossy(),
                "name": b.job.name,
                "target": crate::runtime::triple_of(target, runtime),
                "needs": runtime.needs.as_ref().filter(|_| crate::runtime::wants_static(target)),
                "runtime": {"path": runtime.path.to_string_lossy(), "cig": runtime.version},
                "bytes": b.bytes,
                "sha256": b.sha256,
                "written": b.written,
                "stage": b.stage.map(Stage::as_str),
                "native": b.native.as_ref().map(|n| serde_json::json!({"compiled": n.compiled, "left": n.left, "why": n.why, "top": n.top, "bodies": n.bodies, "typed": n.typed, "bytes": n.bytes, "weighed": n.weighed, "guessed": n.guessed})),
                "backend": b.backend,
                "warnings": b.warnings.iter().map(|w| w.trim_end()).collect::<Vec<_>>(),
            })
        );
        return;
    }
    let size = format!("{:.1} MB", b.bytes as f64 / 1_000_000.0);
    if b.written {
        println!(
            "compiled {} -> {} ({size}, cig {} for {}, stage {})",
            b.job.file,
            b.job.out.display(),
            runtime.version,
            crate::runtime::label(target, runtime),
            b.stage.map_or("?", Stage::as_str)
        );
    } else {
        println!("up to date: {} ({size})", b.job.out.display());
    }
    if let Some(n) = &b.native {
        println!("  native {}", native_line(n));
    }
    println!("  sha256 {}", b.sha256);
}

/// What of a program has native code, in a line: `the top level and 2
/// functions compiled, 1 left to the bytecode`.
pub fn native_line(n: &Counted) -> String {
    let count = |n: usize| match n {
        1 => "1 function".to_string(),
        n => format!("{n} functions"),
    };
    let what = match (n.top, n.compiled) {
        (true, 0) => "the top level".to_string(),
        (true, c) => format!("the top level and {}", count(c)),
        (false, c) => count(c),
    };
    let rest = match n.left {
        0 => String::new(),
        n => format!(", {n} left to the bytecode"),
    };
    format!("{what} compiled{rest}")
}

/// Write `bytes` at `out` unless they are there already. A new program is
/// written beside its place and renamed over it, so a build that stops
/// halfway leaves the old program, or none, never half of one.
pub fn write_if_changed(out: &Path, bytes: &[u8]) -> std::io::Result<bool> {
    if let Ok(meta) = std::fs::metadata(out) {
        if meta.len() == bytes.len() as u64 && std::fs::read(out)? == bytes {
            return Ok(false);
        }
    }
    let dir = match out.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => std::path::PathBuf::from("."),
    };
    std::fs::create_dir_all(&dir)?;
    let name = out
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "program".to_string());
    let tmp = dir.join(format!(".{name}.cigcompile-{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o755))?;
        }
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, out)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map(|()| true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rewrite_of_the_same_bytes_touches_nothing() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("sub").join("p");
        assert!(write_if_changed(&out, b"one").unwrap());
        let before = std::fs::metadata(&out).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(!write_if_changed(&out, b"one").unwrap());
        assert_eq!(std::fs::metadata(&out).unwrap().modified().unwrap(), before);
        assert!(write_if_changed(&out, b"two").unwrap());
        assert_eq!(std::fs::read(&out).unwrap(), b"two");
        let left: Vec<_> = std::fs::read_dir(d.path().join("sub"))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(left.len(), 1, "a temp file was left behind");
    }

    #[test]
    fn stages_are_said_in_words() {
        assert_eq!(stages_said("ab"), "stages a and b");
        assert_eq!(stages_said("abc"), "stages a, b and c");
        assert_eq!(stages_said("a"), "stage a");
        assert_eq!(stages_said(""), "no stage");
    }

    /// Native code is made for the targets the runtime loads it on, and
    /// for the processor of each: x86-64 on Linux, Windows and macOS,
    /// aarch64 on Linux and macOS.
    #[test]
    fn native_code_is_made_for_the_targets_that_load_it() {
        use cig_native::Arch;
        for (triple, arch) in [
            ("x86_64-unknown-linux-musl", Some(Arch::X86_64)),
            ("x86_64-unknown-linux-gnu", Some(Arch::X86_64)),
            ("aarch64-unknown-linux-musl", Some(Arch::Aarch64)),
            ("x86_64-pc-windows-msvc", Some(Arch::X86_64)),
            ("x86_64-pc-windows-gnu", Some(Arch::X86_64)),
            ("x86_64-apple-darwin", Some(Arch::X86_64)),
            ("aarch64-apple-darwin", Some(Arch::Aarch64)),
            ("aarch64-pc-windows-msvc", None),
            ("universal2-apple-darwin", None),
            ("armv7-unknown-linux-musleabihf", None),
            ("x86_64-unknown-freebsd", None),
            ("", None),
        ] {
            assert_eq!(native_arch(triple), arch, "{triple}");
        }
        // Every target cigcompile builds for is one of the two.
        for target in crate::runtime::TARGETS {
            let made = native_arch(target.triple).is_some();
            let said = target.triple.starts_with("x86_64-") && !target.triple.contains("freebsd")
                || target.triple.starts_with("aarch64-") && !target.triple.contains("-windows-");
            assert_eq!(made, said, "{}", target.triple);
        }
    }

    /// With no flag: stage `c` only where the target loads native code
    /// and the runtime runs it, stage `b` everywhere else.
    #[test]
    fn the_best_stage_needs_the_target_and_the_runtime() {
        for (triple, stages, best) in [
            ("x86_64-unknown-linux-musl", "abc", Stage::C),
            ("aarch64-unknown-linux-gnu", "abc", Stage::C),
            ("x86_64-unknown-linux-musl", "ab", Stage::B),
            ("armv7-unknown-linux-musleabihf", "abc", Stage::B),
            ("aarch64-apple-darwin", "abc", Stage::C),
            ("x86_64-pc-windows-msvc", "abc", Stage::C),
            ("x86_64-pc-windows-gnu", "abc", Stage::C),
            ("x86_64-apple-darwin", "abc", Stage::C),
            ("x86_64-pc-windows-msvc", "ab", Stage::B),
            ("aarch64-pc-windows-msvc", "abc", Stage::B),
            ("universal2-apple-darwin", "abc", Stage::B),
            ("x86_64-unknown-freebsd", "abc", Stage::B),
            // A runtime that reads another bytecode runs stage a alone.
            ("x86_64-unknown-linux-musl", "a", Stage::A),
            ("aarch64-apple-darwin", "a", Stage::A),
        ] {
            assert_eq!(best_stage(triple, stages), best, "{triple} on {stages}");
        }
    }

    /// The hint of a refused `--stage c` names `cigcompile fetch` only
    /// when the release it fetches runs stage `c`, and then as a runtime
    /// to pass: a cig found on this machine comes before the kept release.
    #[test]
    fn a_refused_stage_c_names_only_ways_that_work() {
        let linux = crate::runtime::target(Some("x86_64-unknown-linux-musl")).unwrap();
        let old = NoNative::Runtime {
            path: "/opt/cig".into(),
            version: "1.25.0".to_string(),
            stages: "ab".to_string(),
        };
        assert_eq!(
            old.said(),
            "its runtime, cig 1.25.0 at /opt/cig, runs stages a and b, not stage c"
        );
        let before = old.hint(linux, "ab");
        assert!(!before.contains("fetch"), "{before}");
        assert_eq!(
            before,
            "pass a cig 1.25.0 that runs stage c with --runtime (cig-runtime, built for x86_64-unknown-linux-musl from cigcompile's source, is one), or leave out --stage c for a stage b program, the best this runtime runs"
        );
        let after = old.hint(linux, "abc");
        assert!(
            after.starts_with("pass cig's release with --runtime (cigcompile fetch --target x86_64-unknown-linux-musl keeps it and prints where it is), or a cig 1.25.0 that runs stage c with --runtime"),
            "{after}"
        );
        assert!(after.ends_with(
            ", or leave out --stage c for a stage b program, the best this runtime runs"
        ));
        // A target without native code: no runtime helps, and none is named.
        let arm = crate::runtime::target(Some("aarch64-pc-windows-msvc")).unwrap();
        let none = NoNative::Target {
            triple: arm.triple.to_string(),
        };
        assert_eq!(none.a_way_to_native(arm, "abc"), None);
        let hint = none.hint(arm, "abc");
        assert!(
            hint.starts_with(
                "leave out --stage c: a build for aarch64-pc-windows-msvc makes a stage b program"
            ) && !hint.contains("--runtime")
                && !hint.contains("fetch"),
            "{hint}"
        );
    }
}
