// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! # cig-codegen
//!
//! One job: typed specializations of CIR in, a native section out.
//!
//! The crate is small on purpose. It depends on Cranelift for the back
//! end and on [`cig_native`] for the format the VM and the code share;
//! it knows nothing of programs, payloads, files or the command line.
//!
//! ## What is compiled
//!
//! A specialization is a function and one row of argument types. One
//! qualifies ([`qualifies`]) when every value of it is an int, a float,
//! a bool or null and every instruction of its body is one native code
//! has. A call qualifies only when what it calls does, so the generator
//! takes the largest set closed under calls, compiles it, and reports
//! which specializations it did not compile and why.
//!
//! ## From what is decided to machine code
//!
//! Two emitters decide what the machine is to do: one for typed
//! entries, from CIR, and one for bodies, from bytecode. Both say it in
//! one small IR ([`ir`]), and a back end ([`backend`]) turns that into
//! machine code and knows nothing of cig. There is one today
//! ([`cranelift`], [`BACK_ENDS`]). What the IR means is written down as
//! an interpreter ([`ir::interpret`]), and random functions
//! ([`ir::random`]) hold a back end to it (decision 0011).
//!
//! ## The code's behavior
//!
//! The tree-walker's (`src/interp/ops.rs` in cig-script), exactly.
//! Native code never makes an error: where the interpreter would raise
//! one, the code writes the site, the operands and `steps_left` to the
//! shared context and returns a non-zero status, and the VM has the
//! interpreter's own function make the error.
//!
//! ## An instruction the generator does not know
//!
//! Bodies are compiled from bytecode, and every opcode of the format
//! has its answer in one list with no fallback (`ops::answer`): a form,
//! the interpreter, a call, the frame's end, or declined. An opcode the
//! format gains does not compile here until it is in the list. A
//! function that holds a declined instruction gets no body, and its
//! report names the instruction ([`BodyOutcome::why`]); the VM runs its
//! bytecode.
//!
//! ## Determinism
//!
//! The same inputs give the same bytes, on any host: the crate holds
//! no unordered map, reads no clock and detects no host CPU.
//! Specializations are sorted by `(module_index, row)` before
//! compilation; bodies come first, then entries.
//!
//! ## A profile
//!
//! A body may be compiled with a profile of the module beside it
//! ([`bodies_from`], [`body_section_from`], [`script_section_from`]):
//! what earlier runs saw at its instructions, in
//! [`cig_native::profile`]'s form. It is one more input, and the same
//! inputs still give the same bytes. With none, the bytes are what they
//! are without the question.
//!
//! ## What pays
//!
//! A profile kept from ordinary runs also says how much a run does:
//! how many samples fell at each `steps` instruction. With it a script
//! can be compiled for what pays alone ([`script_section_auto`],
//! [`body_section_auto`]): a function is left out where what its
//! machine code saves a run does not clear what it costs to carry, and
//! everything is where the whole does not pay for the warm
//! ([`Judged`]). What is kept is compiled as it is without the rule.

#![deny(missing_docs)]
// None in what is built into anything. The one test that runs what a back end
// made of random functions (`ir/held.rs`) has to call it.
#![cfg_attr(not(test), forbid(unsafe_code))]
#![cfg_attr(test, deny(unsafe_code))]

use std::collections::{BTreeMap, BTreeSet};

use cig_native::{Arch, Section};
use cigscript::lower::cir::infer::{Inference, Row};
use cigscript::lower::cir::ir::{FuncId, Module};

use entries::Entries;

mod alone;
mod auditor;
pub mod backend;
mod behind;
mod body;
mod calls;
pub mod cranelift;
mod entries;
mod few;
mod finally;
mod finder;
pub mod flint;
pub mod flow;
mod guess;
pub mod ir;
mod isa;
mod keeper;
mod link;
pub mod live;
mod loaded;
mod lower;
mod many;
mod marks;
mod methods;
mod names;
mod numbers;
mod often;
mod ops;
mod paths;
mod pays;
mod plan;
mod pushes;
mod qualify;
mod reach;
mod splice;
mod together;
mod tries;
pub mod types;
mod unstored;
mod walked;

pub use backend::{BackEnd, For};
pub use body::{
    bodies, bodies_as, bodies_declining, bodies_from, body_section, body_section_as,
    body_section_from, built_from, refusals_are_errors, Bodies, BodyOutcome, BodySection, Built,
    HeldValue, Mode, OLDER_WAY, SECOND_WAY,
};
pub use cig_native::profile::Profile;
pub use cig_native::Rule;
pub use guess::{held_guesses, HeldGuess};
pub use isa::{target as target_isa, triple_of, IsaError};
pub use many::use_threads;
pub use pays::{volumes, Figures, Judged, Turns, Weighing, FIGURES};
pub use qualify::{fixed_point, qualifies, Scalar, SpecKey};
#[doc(hidden)]
pub use reach::misled;
pub use tries::{Asked, Came, Model, Try};

/// This crate's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What can turn a plan into machine code, by name ([`BackEnd`]), the one that
/// is taken where nothing is said first. The differential suite asks for each
/// it is told to by these names, and holds what they make to one another
/// (`DIFF_BACKENDS`).
pub const BACK_ENDS: [&str; 2] = [BackEnd::Cranelift.name(), BackEnd::Flint.name()];

/// What [`compile`] gives back.
pub struct Output {
    /// The section, ready for [`Section::to_bytes`].
    pub section: Section,
    /// Each specialization the inference found, compiled or not, and
    /// why not.
    pub report: Vec<Outcome>,
    /// The bytes of code each function's entries take in the section,
    /// by the function's index in the module: its specializations'
    /// own code, and an even share of what the section holds beside
    /// that (the wrappers the VM calls, and the padding).
    pub(crate) bytes: BTreeMap<u32, u32>,
}

/// One specialization's outcome.
pub struct Outcome {
    /// The function this specialization is of.
    pub func: FuncId,
    /// Its row of argument types.
    pub row: Row,
    /// `true` when it is in the section.
    pub compiled: bool,
    /// Why it was left to the bytecode; empty when compiled.
    pub why: String,
}

/// The generator's own defects: cases the generator must handle and
/// does not. A specialization that does not qualify is an [`Outcome`],
/// never an [`Error`].
#[derive(Debug)]
pub enum Error {
    /// Cranelift's ISA could not be built for `arch`.
    Isa(IsaError),
    /// Cranelift refused to compile what the generator fed it: a
    /// verifier failure, an unsupported construction, or regalloc gave
    /// up. The `at` names the specialization.
    Codegen {
        /// The specialization that failed.
        at: SpecKey,
        /// Cranelift's own message.
        message: String,
    },
    /// A function produced a relocation this generator cannot resolve:
    /// anything but a call to another function of this section. A
    /// libcall is caught here.
    StrayReloc {
        /// The specialization that produced it.
        at: SpecKey,
        /// Cranelift's own description.
        what: String,
    },
    /// A function left a trap in its code. The generator compiles no
    /// trapping instruction, so this is a Cranelift inlay we did not
    /// expect; a defect to find.
    Trap {
        /// The specialization that produced it.
        at: SpecKey,
        /// Cranelift's trap code.
        what: String,
    },
    /// The section's own writer refused: a code length or table shape
    /// out of the format's rules. A defect in the generator.
    Format(cig_native::FormatError),
    /// A body left a trap in its code. The generator compiles no
    /// trapping instruction, so this is a Cranelift inlay we did not
    /// expect; a defect to find.
    BodyTrap {
        /// The function's index in the bytecode module.
        func: u32,
        /// Cranelift's trap code.
        what: String,
    },
    /// What was made of a function from a picture of its frame was refused: a
    /// register that nobody has a value for, a value that isn't there where it's
    /// used. A build that ships makes such a function the other way. One that audits
    /// itself ([`Mode::WalkedAudited`]) stops here, or nobody would hear of it.
    BodyRefused {
        /// The function's index.
        func: u32,
        /// What is wrong with it.
        why: String,
    },
    /// A body produced a relocation this generator cannot resolve.
    /// Step 1 has no body-to-body call; any relocation is a defect.
    BodyStrayReloc {
        /// The function's index.
        func: u32,
        /// Cranelift's own description.
        what: String,
    },
    /// The function a body makes its seldom calls through could not be
    /// compiled (decision 0014). A defect in the generator.
    Keeper(String),
    /// A body generator counted more of something than fits in the
    /// section's own count.
    BodyTooMany {
        /// `"bytes of body code"`, `"bodies"` or `"resume points"`.
        what: &'static str,
        /// How many.
        count: usize,
    },
    /// The module a lowering gave with its IR does not read as a module:
    /// it has no header, or the reader refused it. A defect in what
    /// made it.
    Module(String),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Isa(e) => write!(f, "cannot build Cranelift ISA: {e}"),
            Error::Codegen { at, message } => {
                write!(
                    f,
                    "Cranelift refused spec @{:?} row {:?}: {message}",
                    at.0, at.1
                )
            }
            Error::StrayReloc { at, what } => write!(
                f,
                "spec @{:?} row {:?} has a relocation this generator does not resolve: {what}",
                at.0, at.1
            ),
            Error::Trap { at, what } => write!(
                f,
                "spec @{:?} row {:?} has a reachable trap: {what}",
                at.0, at.1
            ),
            Error::Format(e) => write!(f, "the section's writer refused: {e}"),
            Error::BodyRefused { func, why } => {
                write!(f, "the body of function {func} is refused: {why}")
            }
            Error::BodyTrap { func, what } => {
                write!(f, "body of function {func} has a reachable trap: {what}")
            }
            Error::BodyStrayReloc { func, what } => write!(
                f,
                "body of function {func} has a relocation this generator does not resolve: {what}"
            ),
            Error::Keeper(what) => {
                write!(f, "what a body's seldom calls go through: {what}")
            }
            Error::BodyTooMany { what, count } => {
                write!(f, "{count} {what}, more than a section holds")
            }
            Error::Module(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Isa(e) => Some(e),
            Error::Format(e) => Some(e),
            _ => None,
        }
    }
}

impl From<IsaError> for Error {
    fn from(e: IsaError) -> Self {
        Error::Isa(e)
    }
}

impl From<cig_native::FormatError> for Error {
    fn from(e: cig_native::FormatError) -> Self {
        Error::Format(e)
    }
}

/// Compile every qualifying specialization of `inf` for `arch`.
///
/// - `m` is the module the inference is of.
/// - `index` gives each CIR function's index in the bytecode module (a
///   function not listed is not in the module and is not compiled).
/// - `module` is the module's BLAKE3, copied into the section's
///   footer.
///
/// The qualifying set is [`fixed_point`]'s. A frame's size is known
/// only of compiled code: a specialization whose frame is larger than
/// [`cig_native::MAX_FRAME`] is dropped, with whatever calls it, and
/// the rest is compiled again.
///
/// Every specialization that qualifies is compiled: with the IR alone
/// nothing says how much of a function one call runs.
/// [`script_section_from`] has the bytecode too, and under the plan's
/// rule leaves out the entries that would not pay
/// ([`qualify::unpaying`]).
pub fn compile(
    m: &Module,
    inf: &Inference,
    index: &BTreeMap<FuncId, u32>,
    module: [u8; 32],
    arch: impl Into<For>,
) -> Result<Output, Error> {
    compile_knowing(m, inf, index, module, arch.into(), None, &BTreeSet::new())
}

/// [`compile`], with the instructions one call of each function runs
/// (`runs`, by the function's index in the module) where they are
/// known: a specialization whose entry would not pay is then left to
/// its bytecode, and its outcome says so. A function of `barred` gets
/// no entry, and neither does what calls one: the rule of volume left
/// it out ([`pays`]).
fn compile_knowing(
    m: &Module,
    inf: &Inference,
    index: &BTreeMap<FuncId, u32>,
    module: [u8; 32],
    to: For,
    runs: Option<&BTreeMap<u32, u32>>,
    barred: &BTreeSet<FuncId>,
) -> Result<Output, Error> {
    let back_end = to.back_end(true)?;
    // The qualifying set, and why each of the others is not in it.
    let (mut set, mut outcomes) = qualify::fixed_point(m, inf, index);
    // The entries that would cost more than they save.
    for (key, run) in runs
        .map(|runs| qualify::unpaying(inf, index, &set, runs))
        .unwrap_or_default()
    {
        set.remove(&key);
        outcomes.push((
            key,
            format!(
                "one call of it runs {run} instructions and nothing compiled calls it: \
                 the call into a typed entry costs more than the entry saves under {}",
                plan::entry_line()
            ),
        ));
    }
    // What the rule of volume left out, and what calls it.
    if !barred.is_empty() {
        let before = set.clone();
        set.retain(|key| !barred.contains(&key.0));
        for key in before.difference(&set) {
            outcomes.push((key.clone(), LEFT_OUT.to_string()));
        }
        let before = set.clone();
        set = prune_calls(inf, set);
        for key in before.difference(&set) {
            outcomes.push((key.clone(), "calls a function not compiled".into()));
        }
    }
    // Compile, measure, drop oversized frames, repeat. Specs are
    // compiled in sorted order so each one knows its site_base (the
    // section's index of its first site).
    let compiled = loop {
        // Sort the current set by (module_index, row) so site_base
        // counts in the final section's order.
        let mut ordered: Vec<SpecKey> = set.iter().cloned().collect();
        ordered.sort_by(|a, b| {
            let ai = index.get(&a.0).copied().unwrap_or(u32::MAX);
            let bi = index.get(&b.0).copied().unwrap_or(u32::MAX);
            (ai, &a.1).cmp(&(bi, &b.1))
        });
        let mut round = Vec::new();
        let mut oversized: Vec<SpecKey> = Vec::new();
        let mut site_base = 0u32;
        for key in &ordered {
            let s = match inf.spec(key.0, &key.1) {
                Some(s) => s,
                None => continue,
            };
            let out = lower::body(m, inf, &set, s, &*back_end, site_base);
            let out = out.map_err(|e| Error::Codegen {
                at: key.clone(),
                message: e,
            })?;
            if out.made.frame_bytes > cig_native::MAX_FRAME {
                oversized.push(key.clone());
                continue;
            }
            if let Some(r) = out.made.stray.first() {
                return Err(Error::StrayReloc {
                    at: key.clone(),
                    what: r.clone(),
                });
            }
            if let Some(t) = out.traps.first() {
                return Err(Error::Trap {
                    at: key.clone(),
                    what: t.clone(),
                });
            }
            site_base = site_base
                .checked_add(out.sites.len() as u32)
                .ok_or_else(|| Error::Codegen {
                    at: key.clone(),
                    message: "more than u32 sites in a section".into(),
                })?;
            round.push((key.clone(), out));
        }
        if oversized.is_empty() {
            break round;
        }
        for k in oversized {
            set.remove(&k);
            outcomes.push((
                k,
                format!("frame larger than {} bytes", cig_native::MAX_FRAME),
            ));
        }
        // What called one of those goes with it, and says so.
        let before = set.clone();
        set = prune_calls(inf, set);
        for k in before.difference(&set) {
            outcomes.push((k.clone(), "calls a function not compiled".into()));
        }
    };
    // What each specialization's own code takes, before it is linked.
    let own: Vec<(Option<u32>, u32)> = compiled
        .iter()
        .map(|(key, out)| (index.get(&key.0).copied(), out.made.code.len() as u32))
        .collect();
    // Build the section.
    let (section, compiled_keys) = link::assemble(index, module, &*back_end, compiled)?;
    let beside = (section.code.len() as u32).saturating_sub(own.iter().map(|(_, n)| n).sum());
    let share = beside / (own.len() as u32).max(1);
    let mut bytes = BTreeMap::new();
    for (func, n) in own {
        if let Some(func) = func {
            *bytes.entry(func).or_insert(0) += n + share;
        }
    }
    // Report: order of specs as the inference gives them (sorted by
    // `(FuncId, Row)`).
    let compiled_set: std::collections::BTreeSet<SpecKey> = compiled_keys.iter().cloned().collect();
    let mut report = Vec::new();
    for s in inf.specs() {
        let key = (s.func, s.row.clone());
        if compiled_set.contains(&key) {
            report.push(Outcome {
                func: key.0,
                row: key.1,
                compiled: true,
                why: String::new(),
            });
        } else {
            // Every spec outside the set was given its reason when it
            // left; one without is a defect, and still says something.
            let why = outcomes
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, w)| w.clone())
                .filter(|w| !w.is_empty())
                .unwrap_or_else(|| "not compiled".to_string());
            report.push(Outcome {
                func: key.0,
                row: key.1,
                compiled: false,
                why,
            });
        }
    }
    Ok(Output {
        section,
        report,
        bytes,
    })
}

/// Why a function the rule of volume leaves out has no entry and no
/// body: its weighing says the rest ([`Weighing::why`]).
const LEFT_OUT: &str = "left out: its machine code does not pay by the profile's volume";

/// A script's native section as stage c makes it: an entry for every
/// specialization that qualifies, compiled from the IR, and a body for
/// every function the rule gives one, compiled from the module's
/// bytecode, joined after the entries' code.
pub struct ScriptSection {
    /// The section, with no entry and no body when nothing was
    /// compiled. Its footer names the module by its hash, and the rule.
    pub section: Section,
    /// [`compile`]'s report: each specialization the inference found,
    /// compiled or not, and why not.
    pub entries: Vec<Outcome>,
    /// [`bodies_as`]'s report: one outcome per function of the module,
    /// in pre-order.
    pub bodies: Vec<BodyOutcome>,
    /// The module's index of each IR function that is one function of
    /// it: what an [`Outcome`]'s function is in the section's tables
    /// and in a [`BodyOutcome`]. An IR function the module does not
    /// hold, or holds twice, is not listed and has no entry.
    pub index: BTreeMap<FuncId, u32>,
}

/// The native section of a script as it was lowered: what a stage c
/// program carries for the module, and what `cig-cherry entries` writes
/// for it.
///
/// The types of the IR's functions are inferred across calls
/// (`cigscript::lower::cir::infer`), every specialization that
/// qualifies is compiled for `arch` as an entry ([`compile`]), and every
/// function `rule` gives a body gets one, with its registers kept as
/// `mode` says ([`bodies_as`]). The entries are compiled from the IR the
/// bytecode was lowered from and the bodies from the bytecode itself,
/// read back from `lowered.bytes`.
///
/// A panic under the generator (Cranelift's) is not caught here: the
/// caller that must outlive one catches it.
pub fn script_section(
    lowered: &cigscript::lower::Lowered,
    arch: impl Into<For>,
    rule: Rule,
    mode: Mode,
) -> Result<ScriptSection, Error> {
    script_section_from(lowered, arch, rule, mode, None)
}

/// [`script_section`], with guesses compiled into the bodies
/// from `profile`: what earlier runs of the module `lowered` holds saw
/// ([`bodies_from`]). A typed entry is compiled from the IR for a row
/// of argument types and has no guess: the profile changes no entry
/// and no site. With no profile the section is [`script_section`]'s
/// own, byte for byte.
pub fn script_section_from(
    lowered: &cigscript::lower::Lowered,
    arch: impl Into<For>,
    rule: Rule,
    mode: Mode,
    profile: Option<&Profile>,
) -> Result<ScriptSection, Error> {
    section_from(lowered, arch.into(), rule, mode, profile, false)
}

/// [`script_section_from`], for a profile that is of what a file declares
/// and not of a run (`cigcompile::declared`, decision 0022).
///
/// A profile a run recorded has a record wherever a run came, so the
/// generator reads things from a record that is missing: a field with no
/// record met one shape or none, and with a profile at hand a call in a
/// function's straight code is written in place, since something says the
/// function runs. A declared profile has a record only where types are
/// declared, and its missing records say nothing. So here every function
/// is planned as with no profile, and the profile's records are compiled
/// into that plan as guesses, each behind its compare. Where the profile
/// gives no function a guess, the section is [`script_section`]'s own.
pub fn script_section_declared(
    lowered: &cigscript::lower::Lowered,
    arch: impl Into<For>,
    rule: Rule,
    mode: Mode,
    profile: Option<&Profile>,
) -> Result<ScriptSection, Error> {
    section_from(lowered, arch.into(), rule, mode, profile, true)
}

fn section_from(
    lowered: &cigscript::lower::Lowered,
    to: For,
    rule: Rule,
    mode: Mode,
    profile: Option<&Profile>,
    declared: bool,
) -> Result<ScriptSection, Error> {
    let Read {
        types,
        index,
        module,
        parsed,
    } = read(lowered)?;
    // The plan's rule weighs the entries too (decision 0008, "Typed
    // entries"): none where one would not pay, and no body for a
    // function whose calls all go to its entry. Under any other rule
    // everything that qualifies is compiled, as the tests build.
    let weighs = rule == Rule::Loops;
    let runs = weighs.then(|| body::runs(&parsed));
    let none = BTreeSet::new();
    let (cir, runs) = (&lowered.cir, runs.as_ref());
    let made = compile_knowing(cir, &types, &index, module, to, runs, &none)?;
    let entered: BTreeSet<u32> = match weighs {
        true => entered(cir, &types, &index, &made),
        false => BTreeSet::new(),
    };
    let (none_runs, typed) = (BTreeSet::new(), Entries::of(&made.section.entries));
    let frames = body::Frames {
        entered: &entered,
        running: &none_runs,
        typed: &typed,
        declared,
        is_left: !declared,
    };
    let functions = body::functions(&parsed).after(profile);
    let mut functions = functions.if_declared(declared);
    // A program that goes out has no profile but one of what it declares. Any other is for the next
    // run of a script, whose data lie as they did.
    if declared {
        functions = functions.for_good();
    }
    let of = body::Source::of(&parsed, &functions, profile);
    let mut bodied = body::bodies_but(of, rule, to, mode, frames)?;
    let bodies = std::mem::take(&mut bodied.report);
    let mut section = made.section;
    bodied.join(&mut section)?;
    Ok(ScriptSection {
        section,
        entries: made.report,
        bodies,
        index,
    })
}

/// What a lowering is read as before anything is compiled from it.
struct Read {
    /// The types of the IR's functions, inferred across calls.
    types: Inference,
    /// The module's index of each IR function that is one function of
    /// it.
    index: BTreeMap<FuncId, u32>,
    /// The module's hash.
    module: [u8; 32],
    /// The module, read back from the bytes the lowering made.
    parsed: cigscript::cig_bytecode::module::Module,
}

fn read(lowered: &cigscript::lower::Lowered) -> Result<Read, Error> {
    let types = cigscript::lower::cir::infer::infer(&lowered.cir);
    let mut index = BTreeMap::new();
    let mut twice = BTreeSet::new();
    for (func, at) in lowered.funcs.iter().zip(0u32..) {
        if index.insert(*func, at).is_some() {
            twice.insert(*func);
        }
    }
    index.retain(|func, _| !twice.contains(func));
    let module = cigscript::cig_bytecode::module_hash(&lowered.bytes)
        .ok_or_else(|| Error::Module("the module has no header".to_string()))?;
    let parsed = cigscript::cig_bytecode::parse_module(&lowered.bytes)
        .map_err(|e| Error::Module(format!("the module it made does not read ({e})")))?;
    Ok(Read {
        types,
        index,
        module,
        parsed,
    })
}

/// The functions whose every call in the module goes to a typed entry
/// `made` holds, by their index in the module ([`qualify::entered`]).
fn entered(
    cir: &Module,
    types: &Inference,
    index: &BTreeMap<FuncId, u32>,
    made: &Output,
) -> BTreeSet<u32> {
    let compiled: BTreeSet<SpecKey> = made
        .report
        .iter()
        .filter(|outcome| outcome.compiled)
        .map(|outcome| (outcome.func, outcome.row.clone()))
        .collect();
    qualify::entered(cir, types, &compiled)
        .iter()
        .filter_map(|func| index.get(func).copied())
        .collect()
}

/// For each function that has a typed entry in `made`, by its index in
/// the module: the functions its entries call.
fn entry_calls(
    types: &Inference,
    index: &BTreeMap<FuncId, u32>,
    made: &Output,
) -> BTreeMap<u32, BTreeSet<u32>> {
    let mut calls: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for outcome in made.report.iter().filter(|outcome| outcome.compiled) {
        let (Some(caller), Some(spec)) = (
            index.get(&outcome.func),
            types.spec(outcome.func, &outcome.row),
        ) else {
            continue;
        };
        let callees = calls.entry(*caller).or_default();
        callees.extend(spec.calls.values().filter_map(|(func, _)| index.get(func)));
    }
    calls
}

/// A section with nothing in it: what the rule of volume answers
/// where nothing pays. It names its module, so whoever asked can tell
/// "nothing pays" from no answer.
fn empty_section(arch: Arch, module: [u8; 32]) -> Section {
    Section {
        arch,
        module,
        code: Vec::new(),
        entries: Vec::new(),
        sites: Vec::new(),
        bodies: Vec::new(),
        rule: Rule::Loops,
    }
}

/// The outcome of a function the rule of volume leaves out, by its
/// weighing.
fn left_out(judged: &Judged, func: u32) -> String {
    let why = judged.functions.iter().find(|w| w.func == func);
    match why {
        Some(w) if !w.why.is_empty() => format!("{LEFT_OUT}: {}", w.why),
        _ => LEFT_OUT.to_string(),
    }
}

/// [`script_section_from`] under the plan's rule, for what pays alone
/// (decision 0010, "What pays"): each function the plan would compile
/// is weighed by the volume `profile` holds, the ones that do not
/// clear the rule are left out, and where the whole does not pay for
/// the warm the section holds nothing. What is kept is compiled as
/// [`script_section_from`] compiles it: a body byte for byte, and the
/// entries as the generator makes them of the set that is kept.
///
/// A typed entry is weighed with the entries it calls, and one that
/// compiled code calls goes when its last compiled caller does
/// ([`Judged`]). A function whose entry is left out is planned again
/// as one that has none, so it can get a body where its entry did not
/// pay. A profile measured with a quantum of 0 has no volume: nothing
/// is compiled, and [`Judged::no_volume`] says so.
pub fn script_section_auto(
    lowered: &cigscript::lower::Lowered,
    arch: impl Into<For>,
    mode: Mode,
    profile: &Profile,
) -> Result<(ScriptSection, Judged), Error> {
    script_section_running(lowered, arch, mode, profile, &BTreeSet::new())
}

/// [`script_section_auto`] for a run that goes on while the code is made:
/// `running` is the functions it has a frame of now, by their index in the
/// module. One of them gets a body where its loops pay, even if every call
/// of it goes to a typed entry: its frame makes no call any more, and gets
/// into machine code at a loop's first pc or not at all. So such a body has
/// a way in at each native loop's first pc, whether it holds a guess or not.
/// Everything else is as [`script_section_auto`] has it.
pub fn script_section_running(
    lowered: &cigscript::lower::Lowered,
    arch: impl Into<For>,
    mode: Mode,
    profile: &Profile,
    running: &BTreeSet<u32>,
) -> Result<(ScriptSection, Judged), Error> {
    let asked = Asked {
        running,
        tries: None,
        model: Model::Counted,
    };
    script_section_asked(lowered, arch, mode, profile, asked)
}

/// [`script_section_running`], asked for more than what pays
/// ([`Asked`]; decision 0021):
///
/// - **a function to try** has its body in the answer whatever the rule of
///   volume or the plan says: the plan's body where the plan has one for
///   it, with a way in at the first pc of each native loop, and the body
///   [`Rule::Every`] gives otherwise. It gets no typed entry. Every other
///   body has the bytes it has without this, and so has the entries' code;
/// - **a function a trial found faster** ([`cig_native::profile::Tried::Yes`]
///   in its record) is kept whatever the rule of volume says, with all the
///   plan has for it, typed entries included, and with the body
///   [`Rule::Every`] gives where the plan has nothing for it;
/// - **a model that is wrong on purpose** ([`Model`]) keeps nothing but
///   those, or everything.
///
/// [`Judged::tried`] says what the answer holds for the function to try,
/// and [`Judged::model`] what the rule went by.
pub fn script_section_asked(
    lowered: &cigscript::lower::Lowered,
    arch: impl Into<For>,
    mode: Mode,
    profile: &Profile,
    asked: Asked<'_>,
) -> Result<(ScriptSection, Judged), Error> {
    script_section_kept(lowered, arch.into(), mode, profile, asked, None)
}

/// [`script_section_auto`] with the rule of volume's answers given and
/// not weighed: `left_out(round, function)` says of each function the
/// rule would set against its figures (a root, by its index in the
/// module) whether it is left out, in each round of making and judging.
/// Everything else is [`script_section_auto`]'s: what compiled code calls
/// stays with its caller, a function whose entry is left out is planned
/// again as one that has none, and what is kept is compiled as the plan
/// compiles it. The profile gives the guesses and no volume: every body
/// the plan gives is made, and the script always counts as paying.
///
/// For the differential suite alone, which builds a script with part of
/// what the plan compiles left out, as the rule leaves out what does not
/// pay, from profiles that hold no volume. Nothing a user can reach
/// calls it.
#[doc(hidden)]
pub fn script_section_leaving(
    lowered: &cigscript::lower::Lowered,
    arch: impl Into<For>,
    mode: Mode,
    profile: &Profile,
    left_out: &(dyn Fn(u32, u32) -> bool + Sync),
) -> Result<(ScriptSection, Judged), Error> {
    let none = BTreeSet::new();
    let asked = Asked {
        running: &none,
        tries: None,
        model: Model::Counted,
    };
    script_section_kept(lowered, arch.into(), mode, profile, asked, Some(left_out))
}

/// How often the bodies of a script are planned at most, around the ones that do
/// not pay. Each time costs what they cost to compile. After the last a body may
/// ask for one that is not there, and the runtime makes the call.
const ROUNDS: u32 = 4;

/// [`script_section_asked`], and [`script_section_leaving`] where `told`
/// says what is left out.
fn script_section_kept(
    lowered: &cigscript::lower::Lowered,
    to: For,
    mode: Mode,
    profile: &Profile,
    asked: Asked<'_>,
    told: Option<&(dyn Fn(u32, u32) -> bool + Sync)>,
) -> Result<(ScriptSection, Judged), Error> {
    let running = asked.running;
    let Read {
        types,
        index,
        module,
        parsed,
    } = read(lowered)?;
    if profile.quantum == 0 && told.is_none() {
        let nothing = ScriptSection {
            section: empty_section(to.arch, module),
            entries: Vec::new(),
            bodies: Vec::new(),
            index,
        };
        let why = "the profile has no volume, and nothing is compiled from it";
        let tried = asked.tries.map(|func| Try {
            func,
            came: Came::None(why.to_string()),
        });
        let judged = Judged {
            model: asked.model,
            tried,
            ..Judged::no_volume()
        };
        return Ok((nothing, judged));
    }
    // The functions a trial found faster with their machine code: kept
    // whatever the rule of volume says.
    let faster = tries::found_faster(profile);
    let given = |func: u32| tries::given(asked.model, &faster, func);
    let cir = &lowered.cir;
    let runs = body::runs(&parsed);
    let functions = body::functions(&parsed).after(Some(profile));
    let volumes = pays::Volumes::of(&functions, profile);
    let of = body::Source {
        volumes: Some(&volumes),
        ..body::Source::of(&parsed, &functions, Some(profile))
    };
    // The entries and the bodies the plan gives, as with no rule; a
    // body that saves nothing by the volume is not compiled to be
    // weighed.
    let mut barred: BTreeSet<FuncId> = BTreeSet::new();
    let mut made = compile_knowing(cir, &types, &index, module, to, Some(&runs), &barred)?;
    let mut called = entered(cir, &types, &index, &made);
    // A body whose answer is given is made, or not, as that answer says.
    let bodies_for = |entered: &BTreeSet<u32>, made: &Output, out: &BTreeSet<u32>| {
        let worth = |func: u32, rings: &[plan::Ring]| match given(func) {
            _ if out.contains(&func) => false,
            _ if told.is_some() => true,
            Some(stays) => stays,
            None => pays::Rule::worth_weighing(&volumes, func, rings),
        };
        let frames = body::Frames {
            entered,
            running,
            typed: &Entries::of(&made.section.entries),
            declared: false,
            is_left: true,
        };
        body::bodies_worth(of, to, mode, frames, &worth)
    };
    // The bodies that did not pay, and that others were planned around.
    let mut out: BTreeSet<u32> = BTreeSet::new();
    let mut bodied = bodies_for(&called, &made, &out)?;
    let by_index: BTreeMap<u32, FuncId> = index.iter().map(|(func, at)| (*at, *func)).collect();
    // The rounds of making and judging, counted for who is told.
    let mut round = 0u32;
    // What was compiled to be weighed: the bodies, and the entries of
    // the first round.
    let mut compiled = (bodied.code.len() + made.section.code.len()) as u64;
    // The weighings of the functions whose entries a later round no
    // longer holds.
    let mut gone: BTreeMap<u32, Weighing> = BTreeMap::new();
    let judged = loop {
        let mut parts: BTreeMap<u32, pays::Parts> = BTreeMap::new();
        for o in bodied.report.iter().filter(|o| o.compiled) {
            parts.entry(o.func).or_default().body = Some(o.code_bytes);
        }
        for func in &bodied.unweighed {
            parts.entry(*func).or_default().body = Some(0);
        }
        for (func, bytes) in &made.bytes {
            parts.entry(*func).or_default().entries = Some(*bytes);
        }
        let rule = pays::Rule::new(&volumes, &bodied.rings, &bodied.calls);
        let calls = entry_calls(&types, &index, &made);
        let (judged, alone) = match told {
            None => rule.judge_given(&parts, compiled, &calls, &given),
            Some(left_out) => {
                rule.judge_told(&parts, compiled, &calls, &|func| left_out(round, func))
            }
        };
        round += 1;
        // The entries of a function that is left out go. What they
        // called is then what the VM calls, and a function all of
        // whose calls went to its entry is one the plan may give a
        // body: everything is made and weighed again, until nothing
        // more goes.
        let dropped: BTreeSet<FuncId> = alone
            .iter()
            .filter(|func| parts.get(func).is_some_and(|p| p.entries.is_some()))
            .filter_map(|func| by_index.get(func).copied())
            .collect();
        // A body that is left out is none that another one enters, and
        // the ones it entered are entered by the VM. Where a plan rests on
        // it, the plans are made again without it.
        let left: BTreeSet<u32> = judged
            .functions
            .iter()
            .filter(|w| !w.compiled && parts.get(&w.func).is_some_and(|p| p.body.is_some()))
            .map(|w| w.func)
            .collect();
        let replanned = round < ROUNDS && bodied.calls.rest_on(&left);
        if dropped.is_empty() && !replanned {
            break judged;
        }
        for w in judged.functions {
            if alone.contains(&w.func) || replanned && left.contains(&w.func) {
                gone.insert(w.func, w);
            }
        }
        if replanned {
            out.extend(left);
        }
        if !dropped.is_empty() {
            barred.extend(dropped);
            made = compile_knowing(cir, &types, &index, module, to, Some(&runs), &barred)?;
            called = entered(cir, &types, &index, &made);
        }
        bodied = bodies_for(&called, &made, &out)?;
        compiled += bodied.code.len() as u64;
    };
    let mut judged = judged;
    let weighed: BTreeSet<u32> = judged.functions.iter().map(|w| w.func).collect();
    for (func, w) in gone {
        if !weighed.contains(&func) {
            judged.functions.push(w);
        }
    }
    judged.functions.sort_by_key(|w| w.func);
    judged.model = asked.model;
    let kept = pays::kept(&judged);
    let mut bodied = bodied.only(&kept, |func| left_out(&judged, func));
    // What no rule asked for: the function to try, each function a trial
    // found faster that the plan has nothing for, and under the model
    // that says everything pays, each function that has nothing. A
    // function with a typed entry in the answer is compiled already.
    let entried: BTreeSet<u32> = match judged.pays {
        true => made.bytes.keys().copied().collect(),
        false => BTreeSet::new(),
    };
    let typed = match judged.pays {
        true => Entries::of(&made.section.entries),
        false => Entries::NONE,
    };
    let mut unasked = tries::Unasked::of(of, (to, mode), typed);
    let all = 0..u32::try_from(functions.len()).unwrap_or(u32::MAX);
    let wanted = all.filter(|func| match asked.model {
        Model::All => true,
        _ => faster.contains(func),
    });
    for func in wanted.filter(|func| !entried.contains(func)) {
        unasked.hold(&mut bodied, func)?;
    }
    if let Some(func) = asked.tries {
        let came = match entried.contains(&func) {
            true => Came::Had,
            false => unasked.hold(&mut bodied, func)?,
        };
        judged.tried = Some(Try { func, came });
    }
    let bodies = std::mem::take(&mut bodied.report);
    let mut entries = made.report;
    let mut section = match judged.pays {
        true => made.section,
        false => {
            // Nothing is kept: no entry is in the section.
            for outcome in entries.iter_mut().filter(|o| o.compiled) {
                outcome.compiled = false;
                outcome.why = index
                    .get(&outcome.func)
                    .map_or_else(|| LEFT_OUT.to_string(), |func| left_out(&judged, *func));
            }
            empty_section(to.arch, module)
        }
    };
    bodied.join(&mut section)?;
    if section.entries.is_empty() && section.bodies.is_empty() {
        section = empty_section(to.arch, module);
    }
    Ok((
        ScriptSection {
            section,
            entries,
            bodies,
            index,
        },
        judged,
    ))
}

/// [`body_section_from`] under the plan's rule, for what pays alone
/// ([`script_section_auto`], with no typed entry). The bytes are
/// always a section: one with no body where nothing pays, which names
/// the module as any other does.
pub fn body_section_auto(
    module: &cigscript::cig_bytecode::Verified<'_>,
    hash: [u8; 32],
    arch: impl Into<For>,
    profile: &Profile,
) -> Result<(BodySection, Judged), Error> {
    body_section_running(module, hash, arch, profile, &BTreeSet::new())
}

/// [`body_section_auto`] for a run that goes on while the code is made, as
/// [`script_section_running`] is for one.
pub fn body_section_running(
    module: &cigscript::cig_bytecode::Verified<'_>,
    hash: [u8; 32],
    arch: impl Into<For>,
    profile: &Profile,
    running: &BTreeSet<u32>,
) -> Result<(BodySection, Judged), Error> {
    let asked = Asked {
        running,
        tries: None,
        model: Model::Counted,
    };
    body_section_asked(module, hash, arch, profile, asked)
}

/// [`body_section_running`], asked for more than what pays, as
/// [`script_section_asked`] is: a function to try, the functions a trial
/// found faster, and a model that is wrong on purpose. There is no typed
/// entry here to keep or to leave out.
pub fn body_section_asked(
    module: &cigscript::cig_bytecode::Verified<'_>,
    hash: [u8; 32],
    arch: impl Into<For>,
    profile: &Profile,
    asked: Asked<'_>,
) -> Result<(BodySection, Judged), Error> {
    let running = asked.running;
    let to: For = arch.into();
    if profile.quantum == 0 {
        let nothing = BodySection {
            bytes: empty_section(to.arch, hash).to_bytes()?,
            code: 0,
            report: Vec::new(),
        };
        let why = "the profile has no volume, and nothing is compiled from it";
        let tried = asked.tries.map(|func| Try {
            func,
            came: Came::None(why.to_string()),
        });
        let judged = Judged {
            model: asked.model,
            tried,
            ..Judged::no_volume()
        };
        return Ok((nothing, judged));
    }
    let faster = tries::found_faster(profile);
    let given = |func: u32| tries::given(asked.model, &faster, func);
    let functions = body::functions(module.module()).after(Some(profile));
    let volumes = pays::Volumes::of(&functions, profile);
    let of = body::Source {
        volumes: Some(&volumes),
        ..body::Source::of(module.module(), &functions, Some(profile))
    };
    let worth = |func: u32, rings: &[plan::Ring]| match given(func) {
        Some(stays) => stays,
        None => pays::Rule::worth_weighing(&volumes, func, rings),
    };
    let frames = body::Frames {
        running,
        is_left: true,
        ..body::Frames::NONE
    };
    let bodied = body::bodies_worth(of, to, Mode::SHIPS, frames, &worth)?;
    let rule = pays::Rule::new(&volumes, &bodied.rings, &bodied.calls);
    let mut parts: BTreeMap<u32, pays::Parts> = BTreeMap::new();
    for o in bodied.report.iter().filter(|o| o.compiled) {
        parts.entry(o.func).or_default().body = Some(o.code_bytes);
    }
    for func in &bodied.unweighed {
        parts.entry(*func).or_default().body = Some(0);
    }
    let none = BTreeMap::new();
    let (mut judged, _) = rule.judge_given(&parts, bodied.code.len() as u64, &none, &given);
    judged.model = asked.model;
    let kept = pays::kept(&judged);
    let mut bodied = bodied.only(&kept, |func| left_out(&judged, func));
    let (how, none) = ((to, Mode::SHIPS), Entries::NONE);
    let mut unasked = tries::Unasked::of(of, how, none);
    let all = 0..u32::try_from(functions.len()).unwrap_or(u32::MAX);
    let wanted = all.filter(|func| match asked.model {
        Model::All => true,
        _ => faster.contains(func),
    });
    for func in wanted {
        unasked.hold(&mut bodied, func)?;
    }
    if let Some(func) = asked.tries {
        let came = unasked.hold(&mut bodied, func)?;
        judged.tried = Some(Try { func, came });
    }
    let report = std::mem::take(&mut bodied.report);
    let mut section = empty_section(to.arch, hash);
    bodied.join(&mut section)?;
    Ok((
        BodySection {
            bytes: section.to_bytes()?,
            code: section.code.len(),
            report,
        },
        judged,
    ))
}

/// Shrink `set` by removing any member whose calls name a spec not in
/// the set. Used after an oversized frame drops a spec.
fn prune_calls(
    inf: &Inference,
    mut set: std::collections::BTreeSet<SpecKey>,
) -> std::collections::BTreeSet<SpecKey> {
    loop {
        let before = set.len();
        let mut removed = Vec::new();
        for key in &set {
            let s = match inf.spec(key.0, &key.1) {
                Some(s) => s,
                None => continue,
            };
            for (g, row) in s.calls.values() {
                let callee = (*g, row.clone());
                if !set.contains(&callee) {
                    removed.push(key.clone());
                    break;
                }
            }
        }
        for k in &removed {
            set.remove(k);
        }
        if set.len() == before {
            return set;
        }
    }
}
