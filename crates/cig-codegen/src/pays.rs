// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Whether machine code pays, by how much a run does (decision 0010,
//! "What pays").
//!
//! The plan ([`crate::plan`]) knows what a loop wins a turn and has no
//! volume: it takes every loop to turn [`plan::Costs::turns`] times. A
//! profile kept from ordinary runs has the volume: at each `steps`
//! instruction a sample fell at, the most samples one run took there,
//! as a power of two ([`cig_native::profile::Loop`]), and the steps
//! between two samples ([`Profile::quantum`]). A sample falls at the
//! `steps` whose count brings the run to the sample point, so the
//! samples at one `steps` are the times it ran, times the steps it
//! counts, over the quantum.
//!
//! From the two, for each function the plan would compile:
//!
//! - **the turns a run** of a loop ([`Volumes::turns`]): the samples at
//!   the `steps` every turn of it runs, each bucket at its lower edge
//!   and all of them together, times the quantum, over the steps those
//!   count together ([`pooled`], [`every_turn`]). A loop with no sample
//!   has none. A function's own code turns once a call, counted the
//!   same way at the `steps` outside its loops; the top level runs
//!   once;
//! - **`S`, what it saves a run:** over its rings and its line
//!   ([`plan::Ring`]), turns times what the plan leaves to the VM less
//!   what it plans, without the search's charge for entering
//!   ([`plan::Weighed`]). A ring whose plan costs more than leaving it
//!   (one that is left and entered again around a loop inside it)
//!   takes from the sum what its turns say. A typed entry saves
//!   [`plan::Costs::entry_instr`] for each instruction the function
//!   runs and costs [`plan::Costs::entry`] for each call the VM makes
//!   of it: a call from a function that has an entry itself is a
//!   machine call and pays nothing ([`Volumes::vm_calls`]);
//! - **`L`, what it carries every run:** [`Figures::byte_milli`] for
//!   each byte of its machine code, entered or not.
//!
//! A function is compiled when `S > (1 + E) x L` (`E` is how far a
//! prediction is over what is counted, measured: a saving inside it is not
//! believed), and the script is
//! warmed when `runs x (sum of S - sum of L - the section) >
//! (1 + E) x C`, with `C` what is paid once ([`Figures`]): the process
//! by the module's size, the machine code made to be weighed by its
//! bytes, and what `cig` pays to take the answer. Everything is in
//! machine instructions of a release build.
//!
//! An entry that compiled code calls is weighed with what calls it:
//! what it saves and carries is added to its caller's, and it goes
//! when its last compiled caller does ([`Rule::judge_given`]).
//!
//! Nothing here changes what is compiled into a body that is kept: the
//! rule leaves functions out, whole. Typed entries are linked to one
//! another, so they are made again of the set that is kept.

use std::cell::LazyCell;
use std::collections::{BTreeMap, BTreeSet};

use cig_native::profile::{Function, Profile};
use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::module::{Function as BcFunction, Module as BcModule};
use cigscript::cig_bytecode::opcode::Op;

use crate::often::{Often, Runs};
use crate::plan::{self, Ring, COSTS};
use crate::reach::Reach;
use crate::splice;
use crate::tries::{Model, Try};

/// What the rule of volume reckons with, beside [`plan::COSTS`]. Each
/// figure says where it was measured; the rows are in
/// `docs/research/data/plan-costs/results/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Figures {
    /// One unit of [`plan::COSTS`] in thousandths of a machine
    /// instruction: a plain instruction in the interpreter is 15 units
    /// and measures 38.7 instructions (the kit's README, 2026-12-27).
    pub unit_milli: u64,
    /// What a byte of machine code costs a run, entered or not, in
    /// thousandths of an instruction: 1.6 instructions (2026-12-22:
    /// cigo's `--version` carries 251,184 bytes it never runs for
    /// 409,665 instructions).
    pub byte_milli: u64,
    /// What having a section costs a run, in instructions (2026-12-22:
    /// a section with one body that is not entered, 170,888).
    pub section: u64,
    /// `E`, how far a predicted saving is over the counted one, in a
    /// hundred: nine predictions in ten are at most `1 + E` times the
    /// count. Over the 15 programs that save 3% of their run
    /// (2026-12-23) they are 0.43 to 1.32 of it, the ninth tenth 1.187.
    ///
    /// Too low a prediction is no reason to hold back. `E` was the error
    /// either way at first, 0.57, and the two programs that set it
    /// (`fib` and `nbody`) save about twice what is predicted of them.
    pub error: u64,
    /// The runs to come a warm is set against: a choice, not a
    /// measurement. A warm is made once for a script's text, in the
    /// background and at idle priority, and costs 8 million to 427
    /// million instructions for programs whose one run is 54 million
    /// to 1.4 billion (2026-12-23), so it is set against more runs
    /// than the few a script has been seen to make. At 16 a
    /// loop that gains a twentieth of its run is warmed (2026-12-23:
    /// `strings`, `regex-ish` and `words` pay from 3, 3 and 9 runs),
    /// one with much code beside a short run is too (`richards` from
    /// 14), and what is predicted to save little against a large warm
    /// is not (cigo's hooks from over 600).
    pub runs: u64,
    /// A `cig-cherry` process that reads a script and answers with
    /// nothing compiled: its start, in instructions (2026-12-23: 20
    /// scripts of 23 to 434 bytecode instructions fit 1,251,656 and
    /// 77,639 an instruction, each count 0.55 to 1.51 of the line).
    pub process: u64,
    /// The same, for each bytecode instruction of the module: the
    /// parse, the check, the lowering, the types and the plan. Over
    /// the small scripts: cigo's 108,770 instructions measure 53,280
    /// each, so a large script is reckoned dearer than it is.
    pub process_instr: u64,
    /// What `cig-cherry` pays to compile one byte of machine code, in
    /// instructions (2026-12-23: 18 scripts of 1,056 to 263,915 bytes,
    /// 3,696 to 5,136 a byte, 4,680 by least squares). By the
    /// function's bytecode instructions the same compiles are 31,453
    /// to 1,814,871 an instruction, which is no figure.
    pub compile_byte: u64,
    /// What `cig` pays to take an answer that holds code: the section
    /// verified, proved by one load, signed and written, in
    /// instructions (2026-12-23: 17 scripts fit 1,092,299 and 28.91 a
    /// byte of code, each count 0.85 to 1.32 of the line).
    pub keep: u64,
    /// The same, for each byte of the section's code, in thousandths
    /// of an instruction.
    pub keep_byte_milli: u64,
}

/// The figures of one x86-64 laptop (`docs/research/data/plan-costs`,
/// "Measured on 2026-12-23: what a warm costs").
pub const FIGURES: Figures = Figures {
    unit_milli: 2_580,
    byte_milli: 1_600,
    section: 170_888,
    error: 19,
    runs: 16,
    process: 1_251_656,
    process_instr: 77_639,
    compile_byte: 4_680,
    keep: 1_092_299,
    keep_byte_milli: 28_910,
};

/// Thousandths of an instruction, signed: a saving can be a loss.
type Milli = i128;

/// One function under the rule: what it would save and carry, and what
/// came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weighing {
    /// The function's index in the bytecode module (0 is the top level).
    pub func: u32,
    /// What its machine code saves a run, in instructions. Negative
    /// where the profile says it would lose.
    pub saves: i64,
    /// What its machine code costs every run, in instructions. 0 where
    /// no code was made of it: a function that saves nothing is not
    /// compiled to be weighed.
    pub carries: u64,
    /// The bytes of its machine code that were weighed: its body and
    /// its typed entries.
    pub bytes: u32,
    /// It is in the section.
    pub compiled: bool,
    /// Why it is not; empty when it is.
    pub why: String,
}

/// What the rule made of a script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    /// A weighing for each function the plan would compile, in the
    /// module's order.
    pub functions: Vec<Weighing>,
    /// What the functions that pay save a run together, in instructions.
    pub saves: i64,
    /// What they carry a run together, the section's own cost among it.
    pub carries: u64,
    /// What is paid once: the process, the compiles and what `cig`
    /// pays to take the answer.
    pub costs: u64,
    /// The script is warmed.
    pub pays: bool,
    /// The profile was measured with a quantum of 0 (one that `cig
    /// __feedback` wrote): it has no volume, and nothing was weighed.
    pub no_volume: bool,
    /// The plan gives no function of the script machine code, so there
    /// was nothing to weigh: another "no" than a script whose machine
    /// code does not pay.
    pub nothing_planned: bool,
    /// What the rule went by: its figures, or a model that is wrong on
    /// purpose ([`crate::tries::Model`]).
    pub model: Model,
    /// The function whose body was to be in the answer whatever the rule
    /// says, and what the answer holds for it ([`crate::tries`]).
    pub tried: Option<Try>,
}

impl Judged {
    /// A profile with no volume: nothing is weighed and nothing
    /// compiled.
    pub(crate) fn no_volume() -> Judged {
        Judged {
            functions: Vec::new(),
            saves: 0,
            carries: 0,
            costs: 0,
            pays: false,
            no_volume: true,
            nothing_planned: false,
            model: Model::Counted,
            tried: None,
        }
    }
}

/// One loop of a function as the volumes see it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Span {
    start: u32,
    end: u32,
    /// The turns a run; `None` with no sample at a `steps` of its own, and no call in it that
    /// the profile has a count of ([`ran_at`]).
    turns: Option<u64>,
    /// The `steps` of its own, in none of the loops inside it: each
    /// one's pc and the steps it counts.
    steps: Vec<(u32, u32)>,
    /// Of those, the pcs every turn runs ([`every_turn`]).
    every: Vec<u32>,
    /// The turns as the greatest single `steps` gives them
    /// ([`Turns::greatest`]).
    greatest: Option<u64>,
}

/// What a profile says of one function's volume.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Volume {
    /// Its loops, an outer loop before the loops inside it.
    spans: Vec<Span>,
    /// The calls of it a run: `None` with no sample at a `steps`
    /// outside its loops, where its callers say nothing either
    /// ([`Volumes::count_by_the_callers`]). The top level runs once.
    calls: Option<u64>,
    /// The bytecode instructions of it a run executes, by the turns
    /// and the calls that are known.
    run: u64,
    /// How many bytecode instructions it has.
    instrs: u64,
    /// The `steps` outside its loops: each one's pc and the steps it
    /// counts.
    steps: Vec<(u32, u32)>,
    /// Of those, the pcs every call runs ([`every_turn`]).
    every: Vec<u32>,
    /// The calls as the greatest single `steps` gives them
    /// ([`Turns::greatest`]).
    greatest: Option<u64>,
    /// Its calls by index (`callf`), by pc: the function each one calls,
    /// by its index in the module, and how often a run makes the call
    /// (the turns of the loop it is in, or the function's own calls);
    /// `None` where that has no sample.
    sites: Vec<(u32, u32, Option<u64>)>,
    /// Its calls through a value and of functions that a map has, by pc, each with
    /// how often a run makes it.
    through: Vec<(u32, Option<u64>)>,
    /// It has a `steps` that counts a step: a sample can fall in it by the steps it takes.
    counts: bool,
}

impl Span {
    /// A sample fell at a `steps` of its own.
    fn is_sampled(&self) -> bool {
        self.greatest.is_some()
    }
}

/// The steps that one turn counts, or one call: those that `every` one of them runs. One at
/// the least.
fn counted_by_all(steps: &[(u32, u32)], every: &[u32]) -> u64 {
    let all = steps.iter().filter(|(pc, _)| every.contains(pc));
    all.map(|(_, n)| u64::from(*n)).sum::<u64>().max(1)
}

/// The volumes of a module's functions, by a profile of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Volumes {
    by_function: Vec<Volume>,
    /// The top level's loops are compiled for what they call ([`Volumes::top_rides`]).
    top_rides: bool,
}

/// How often a run executes the `steps` at `pc`, which counts
/// `counted` steps: the lower edge of its bucket of samples, times the
/// quantum, over what it counts. `None` where no sample fell there.
fn times(record: Option<&Function>, quantum: u64, pc: u32, counted: u32) -> Option<u64> {
    let at = record?.loops.iter().find(|l| l.pc == pc)?;
    let samples = 1u64.checked_shl(u32::from(at.bucket))?;
    let steps = samples.saturating_mul(quantum);
    Some(steps / u64::from(counted.max(1)))
}

/// How often the most a run's bytecode ran each instruction of a function that the profile has
/// a place for and that is no `steps`: the lower edge of its bucket.
///
/// - **A call that went into machine code.** `for i in 0..n { step() }` counts two steps a turn
///   and `step` a hundred. So the loop has hardly a sample, and was left to the VM, which went
///   into `step` and came out of it in each turn, for ten times what the call costs otherwise.
/// - **The first instruction of a function that counts no step,** where builtins called it.
fn ran_at(code: &[Option<DecodedInstr>], record: Option<&Function>) -> Vec<(u32, u64)> {
    let is_other = |pc: u32| {
        let d = code.get(pc as usize).and_then(Option::as_ref);
        d.is_some_and(|d| d.op != Op::STEPS)
    };
    let places = record.into_iter().flat_map(|record| &record.loops);
    let others = places.filter(|place| is_other(place.pc));
    others
        .filter_map(|place| Some((place.pc, 1u64.checked_shl(u32::from(place.bucket))?)))
        .collect()
}

impl Volumes {
    /// The volumes of `functions` (a module's, in its own order) by
    /// `profile`. A function that does not decode has none.
    pub(crate) fn of(functions: &[&BcFunction], profile: &Profile) -> Volumes {
        let mut records = BTreeMap::new();
        for function in &profile.functions {
            records.entry(function.index).or_insert(function);
        }
        let quantum = u64::from(profile.quantum);
        let by_function = functions
            .iter()
            .zip(0u32..)
            .map(|(f, func)| {
                let Ok((_, code)) = decode_table(&f.instrs) else {
                    return Volume::default();
                };
                let record = records.get(&func).copied();
                volume(&code, &f.callees, record, quantum, func == 0)
            })
            .collect();
        let mut volumes = Volumes {
            by_function,
            top_rides: false,
        };
        let has_run = |func: u32| func == 0 || records.contains_key(&func);
        // Reading the program for this takes a while.
        let reach = LazyCell::new(|| Often::reach_of(functions));
        volumes.count_by_the_callers(&reach, has_run, quantum);
        volumes.top_rides = volumes.top_rides(&reach, has_run);
        volumes
    }

    /// Whether the loops of the top level are compiled for what they call, with no sample in any.
    ///
    /// A script has its work at the top: `for i in 0..n { advance() }`. That counts two steps a
    /// turn, and `advance` two hundred. So the loop may have turned 30,000 times with no sample
    /// that a profile has. Left out, it goes into the machine code of `advance` from the bytecode
    /// in each turn, until the runs have counted that ([`ran_at`]) and somebody makes another
    /// build of everything.
    ///
    /// Such loops **ride along** where they are small beside what is compiled anyway: a quarter
    /// of its instructions, or [`RIDES`] where that's more.
    ///
    /// - Somebody has to have more calls than the counted ones explain. Each count may be half of
    ///   what it was. One that calls itself hides how often others do.
    /// - The loops call nobody who has run and isn't machine code. The VM would make those calls
    ///   for them, which is dearer than leaving the loops to it.
    ///
    /// Nobody believes a number here, and nothing of it is in the script's sum. Functions that
    /// call what is hot don't ride. In a large program that's half of them, and the first build
    /// of Havlak took five times as long with all of these.
    fn top_rides<R: FnOnce() -> Reach>(
        &self,
        reach: &LazyCell<Reach, R>,
        has_run: impl Fn(u32) -> bool,
    ) -> bool {
        let Some(top) = self.by_function.first().filter(|top| !top.is_hot(0)) else {
            return false;
        };
        let numbered = || (0u32..).zip(&self.by_function);
        let pays = |func: u32| self.at(func).is_some_and(|volume| volume.is_hot(func));
        let theirs = numbered().filter(|(func, _)| pays(*func));
        let theirs: u64 = theirs.map(|(_, volume)| volume.instrs).sum();
        if top.in_loops() > (theirs / 4).max(RIDES) {
            return false;
        }
        // Whose calls the counted ones don't explain.
        let is_open = |func: u32| {
            let others = numbered().filter(|(caller, _)| *caller != func);
            let sites = others.flat_map(|(_, volume)| &volume.sites);
            let its = sites.filter(|(_, callee, _)| *callee == func);
            let counted: u64 = its.map(|(_, _, times)| times.unwrap_or(0)).sum();
            let calls = self.at(func).and_then(|volume| volume.calls);
            pays(func) && calls.is_none_or(|calls| calls > counted.saturating_mul(2))
        };
        let named = top.sites.iter().map(|site| (site.0, vec![site.1]));
        let through = top.through.iter().map(|site| (site.0, Vec::new()));
        let mut asks = false;
        for (pc, mut to) in named.chain(through).filter(|(pc, _)| top.is_in_a_loop(*pc)) {
            if to.is_empty() {
                to.extend(reach.at(0, pc));
            }
            if to.is_empty() || to.iter().any(|callee| has_run(*callee) && !pays(*callee)) {
                return false;
            }
            asks |= to.iter().any(|callee| is_open(*callee));
        }
        asks
    }

    /// The functions in which no sample fell are called as often as a run comes to the calls
    /// of them. Where one of these may reach several functions, as far as the program says
    /// ([`crate::reach`]), each has its part.
    ///
    /// - **A function of one expression** counts no step: `pack(self) => self.name`. What
    ///   builtins had of it the profile says ([`ran_at`]), and that is added to this. No
    ///   sample falls in it however often it is called.
    /// - **A short one that is called often** may have had none so far, and a run that asks
    ///   for its machine code asks early. It counted about as many steps as may lie between two
    ///   samples ([`UNSEEN`]) at the most, and was called no more often than that makes.
    ///   Only one that ran is meant, which the profile knows (`has_run`): a call that stands
    ///   behind a condition says nothing of how often that holds.
    ///
    /// Without this the callers became machine code and such a function didn't, and each call
    /// of it was one of the VM's: ten times what a call costs otherwise.
    fn count_by_the_callers<R: FnOnce() -> Reach>(
        &mut self,
        reach: &LazyCell<Reach, R>,
        has_run: impl Fn(u32) -> bool,
        quantum: u64,
    ) {
        let unseen = quantum.saturating_mul(UNSEEN);
        let most = |func: u32, v: &Volume| match v.counts {
            _ if func == 0 || v.instrs == 0 => None,
            false => Some(u64::MAX),
            true if v.calls.is_some() => None,
            true if has_run(func) => Some(unseen / counted_by_all(&v.steps, &v.every)),
            true => None,
        };
        let had: Vec<Option<u64>> = self.by_function.iter().map(|v| v.calls).collect();
        let numbered = (0u32..).zip(&self.by_function);
        let bare = numbered.filter_map(|(func, v)| Some((func, most(func, v)?)));
        let bare: BTreeMap<u32, u64> = bare.collect();
        if bare.is_empty() {
            return;
        }
        // One may call another: each round goes a call deeper.
        for _ in 0..splice::DEEP {
            let mut calls: BTreeMap<u32, u64> = BTreeMap::new();
            let mut goes = |callee: u32, times: u64| {
                if times > 0 && bare.contains_key(&callee) {
                    let all = calls.entry(callee).or_insert(0);
                    *all = all.saturating_add(times);
                }
            };
            for (caller, volume) in (0u32..).zip(&self.by_function) {
                for (_, callee, times) in &volume.sites {
                    goes(*callee, times.unwrap_or(0));
                }
                for (pc, times) in &volume.through {
                    let to = reach.at(caller, *pc);
                    let part = times.unwrap_or(0) / to.len().max(1) as u64;
                    to.iter().for_each(|callee| goes(*callee, part));
                }
            }
            let mut is_settled = true;
            for ((func, volume), had) in (0u32..).zip(&mut self.by_function).zip(&had) {
                let Some(most) = bare.get(&func) else {
                    continue;
                };
                let calls = calls.get(&func).map(|calls| *calls.min(most));
                let calls = match (calls, had) {
                    (Some(calls), Some(had)) => Some(calls.saturating_add(*had)),
                    (calls, had) => calls.or(*had),
                };
                if volume.calls == calls {
                    continue;
                }
                is_settled = false;
                volume.called(calls, quantum);
            }
            if is_settled {
                break;
            }
        }
    }

    /// How often a run comes to each place, for whoever settles which
    /// functions of the module `functions` become machine code. What has no
    /// sample has none.
    pub(crate) fn often(&self, functions: &[&BcFunction]) -> Often {
        let runs = self.by_function.iter().map(|volume| {
            let loops = volume.spans.iter();
            Runs {
                calls: volume.calls.unwrap_or(0),
                loops: loops
                    .map(|span| (span.start, span.end, span.turns.unwrap_or(0)))
                    .collect(),
            }
        });
        Often::counted(functions, runs.collect())
    }

    fn at(&self, func: u32) -> Option<&Volume> {
        self.by_function.get(func as usize)
    }

    /// The turns a run of the loop of `func` from `start` to `end`.
    #[cfg(test)]
    pub(crate) fn turns(&self, func: u32, start: u32, end: u32) -> Option<u64> {
        self.at(func)?.turns(start, end)
    }

    /// The calls a run of `func`.
    #[cfg(test)]
    pub(crate) fn calls(&self, func: u32) -> Option<u64> {
        self.at(func)?.calls
    }

    /// What the body of `func` saves a run by its plan's `rings`.
    fn body_saves(&self, func: u32, rings: &[Ring]) -> Milli {
        let Some(volume) = self.at(func) else {
            return 0;
        };
        let unit = Milli::from(FIGURES.unit_milli);
        let mut units: Milli = 0;
        for ring in rings {
            let turns = match ring.line {
                true => volume.calls,
                false => volume.turns(ring.start, ring.end),
            };
            let Some(turns) = turns else {
                continue;
            };
            let turn = Milli::from(ring.weighed.left) - Milli::from(ring.weighed.planned);
            units += Milli::from(turns) * turn;
            // The top level has no line: a loop of it that machine
            // code would run into is entered from the VM and left to
            // it, once.
            if func == 0 && ring.outer && ring.runs_in && !ring.line {
                units -= Milli::from(COSTS.enter + COSTS.out);
            }
        }
        units * unit
    }

    /// The calls of `func` a run at the sites `which` names by the
    /// caller and the pc: each site as often as the profile says its
    /// loop turns, and one with no sample not at all.
    fn calls_at(&self, func: u32, which: impl Fn(u32, u32) -> bool) -> u64 {
        let mut calls = 0u64;
        for (volume, caller) in self.by_function.iter().zip(0u32..) {
            for (pc, callee, times) in &volume.sites {
                if *callee == func && which(caller, *pc) {
                    calls = calls.saturating_add(times.unwrap_or(0));
                }
            }
        }
        calls
    }

    /// The calls of `func` a run that the VM makes: those from the
    /// functions that have no typed entry themselves
    /// ([`Compiled::with_entry`] holds the ones that have) that no body
    /// has in place or makes by itself. No more than the function is called,
    /// where that is known.
    fn vm_calls(&self, func: u32, compiled: &Compiled) -> u64 {
        let calls = self.calls_at(func, |caller, pc| !compiled.is_made_there(caller, pc));
        match self.at(func).and_then(|v| v.calls) {
            Some(all) => calls.min(all),
            None => calls,
        }
    }

    /// What the typed entries of `func` save a run: for each
    /// instruction it runs what an entry saves, less the VM's side of
    /// each call the VM makes of it ([`Volumes::vm_calls`]). What it runs
    /// in the place of a call is no entry's: that part of its calls and of
    /// its instructions is the caller's.
    fn entry_saves(&self, func: u32, compiled: &Compiled) -> Milli {
        let Some(volume) = self.at(func) else {
            return 0;
        };
        let there = self.calls_at(func, |caller, pc| compiled.is_in_place(caller, pc));
        let every = self.calls_at(func, |_, _| true).max(1);
        let run = u128::from(volume.run) * u128::from(every - there.min(every));
        let run = Milli::try_from(run / u128::from(every)).unwrap_or(Milli::MAX);
        let saved = run.saturating_mul(Milli::from(COSTS.entry_instr));
        let calls = Milli::from(self.vm_calls(func, compiled)) * Milli::from(COSTS.entry);
        (saved - calls) * Milli::from(FIGURES.unit_milli)
    }

    /// A sample can fall in `func`: it has a `steps` that counts.
    fn counts(&self, func: u32) -> bool {
        self.at(func).is_some_and(|v| v.counts)
    }

    /// The bytecode instructions of the module.
    fn module_instrs(&self) -> u64 {
        self.by_function.iter().map(|v| v.instrs).sum()
    }
}

impl Volume {
    /// It is hot, as far as somebody can say so: function `func` is called often, or a loop of it
    /// turns often.
    fn is_hot(&self, func: u32) -> bool {
        let calls = self.calls.filter(|_| func != 0);
        let turns = self.spans.iter().filter_map(|span| span.turns);
        turns.chain(calls).any(|times| times >= HOT)
    }

    fn is_in_a_loop(&self, pc: u32) -> bool {
        let mut spans = self.spans.iter();
        spans.any(|span| (span.start..span.end).contains(&pc))
    }

    /// About so many instructions of it stand in loops.
    fn in_loops(&self) -> u64 {
        let (mut all, mut end) = (0, 0);
        // An outer one comes before those inside it.
        for span in &self.spans {
            all += u64::from(span.end.saturating_sub(span.start.max(end)));
            end = end.max(span.end);
        }
        all
    }

    /// Nobody knows how often it is called but by the calls of it: `calls`. Whatever stands
    /// in it runs as often. A loop turns as often in each call as the plan takes one to that
    /// nobody has seen, but no more often than makes a sample either. Where one of its loops
    /// has had a sample, those without turn seldom.
    fn called(&mut self, calls: Option<u64>, quantum: u64) {
        let is_unseen = !self.spans.iter().any(Span::is_sampled);
        for span in self.spans.iter_mut().filter(|_| is_unseen) {
            let most = quantum.saturating_mul(UNSEEN) / counted_by_all(&span.steps, &span.every);
            let turns = calls.map(|calls| calls.saturating_mul(u64::from(COSTS.turns)).min(most));
            span.turns = turns;
        }
        self.calls = calls;
        let ran = |pc: u32| {
            let around = { self.spans.iter() }.rfind(|span| (span.start..span.end).contains(&pc));
            around.map_or(calls, |span| span.turns)
        };
        self.sites.iter_mut().for_each(|site| site.2 = ran(site.0));
        self.through
            .iter_mut()
            .for_each(|site| site.1 = ran(site.0));
        if is_unseen {
            self.run = calls.unwrap_or(0).saturating_mul(self.instrs);
        }
    }

    fn turns(&self, start: u32, end: u32) -> Option<u64> {
        let span = self
            .spans
            .iter()
            .find(|s| (s.start, s.end) == (start, end))?;
        span.turns
    }
}

/// One function's volume: its loops' turns, its calls, and the
/// instructions a run executes of it.
fn volume(
    code: &[Option<DecodedInstr>],
    callees: &[u32],
    record: Option<&Function>,
    quantum: u64,
    top: bool,
) -> Volume {
    let mut spans: Vec<Span> = plan::loop_spans(code)
        .into_iter()
        .map(|(start, end)| Span {
            start,
            end,
            turns: None,
            steps: Vec::new(),
            every: Vec::new(),
            greatest: None,
        })
        .collect();
    // The innermost loop around a pc: the spans lie outer first, so
    // the last that holds it.
    let innermost =
        |spans: &[Span], pc: u32| spans.iter().rposition(|s| (s.start..s.end).contains(&pc));
    let mut line = Vec::new();
    for d in code.iter().flatten().filter(|d| d.op == Op::STEPS) {
        match innermost(&spans, d.pc) {
            Some(at) => {
                if let Some(span) = spans.get_mut(at) {
                    span.steps.push((d.pc, d.b_u));
                }
            }
            None => line.push((d.pc, d.b_u)),
        }
    }
    // Where control goes other than on: each jump with its target,
    // and each instruction that ends the frame.
    let jumps: Vec<(u32, u32)> = code
        .iter()
        .flatten()
        .filter_map(|d| Some((d.pc, crate::flow::target_of(d)?)))
        .collect();
    let ends: Vec<u32> = code
        .iter()
        .flatten()
        .filter(|d| matches!(d.op, Op::RET | Op::TAILCALL))
        .map(|d| d.pc)
        .collect();
    let read = |steps: &[(u32, u32)], every: &[u32]| {
        let of = |pcs: &dyn Fn(u32) -> bool| {
            let among: Vec<(u32, u32)> = steps.iter().copied().filter(|(pc, _)| pcs(*pc)).collect();
            pooled(record, quantum, &among)
        };
        // Where every turn passes, if a sample fell there; otherwise
        // over all of them, which no branch can make too many.
        let turns = of(&|pc| every.contains(&pc)).or_else(|| of(&|_| true));
        let greatest = steps
            .iter()
            .filter_map(|(pc, counted)| times(record, quantum, *pc, *counted))
            .max();
        (turns, greatest)
    };
    for span in &mut spans {
        let (start, end) = (span.start, span.end);
        span.every = every_turn(&span.steps, &jumps, &[], start, end);
        (span.turns, span.greatest) = read(&span.steps, &span.every);
    }
    let end = code.len() as u32;
    let every = every_turn(&line, &jumps, &ends, 0, end);
    let (mut calls, mut greatest) = read(&line, &every);
    for (pc, times) in ran_at(code, record) {
        let around = innermost(&spans, pc).and_then(|at| spans.get_mut(at));
        let (turns, most) = match around {
            Some(span) => (&mut span.turns, &mut span.greatest),
            None => (&mut calls, &mut greatest),
        };
        *turns = (*turns).max(Some(times));
        *most = (*most).max(Some(times));
    }
    // The top level runs once, whatever a sample says.
    if top {
        calls = Some(1);
    }
    let carried = plan::carried_nops(code);
    let (mut run, mut instrs) = (0u64, 0u64);
    let (mut sites, mut through) = (Vec::new(), Vec::new());
    for d in code.iter().flatten() {
        if carried.contains(&d.pc) {
            continue;
        }
        instrs += 1;
        let ran = match innermost(&spans, d.pc) {
            Some(at) => spans.get(at).and_then(|s| s.turns),
            None => calls,
        };
        run = run.saturating_add(ran.unwrap_or(0));
        if d.op == Op::CALLF {
            if let Some(callee) = callees.get(d.c as usize) {
                sites.push((d.pc, *callee, ran));
            }
        } else if matches!(d.op, Op::CALL | Op::CALLM | Op::CALLM_L) {
            through.push((d.pc, ran));
        }
    }
    let counts = spans
        .iter()
        .flat_map(|s| &s.steps)
        .chain(&line)
        .any(|(_, n)| *n > 0);
    Volume {
        spans,
        calls,
        run,
        instrs,
        steps: line,
        every,
        greatest,
        sites,
        through,
        counts,
    }
}

/// The `steps` among `steps` (a loop's own from `start` to `end`, or
/// a function's outside its loops) that every turn runs: no jump
/// before one, from inside the span, lands past it and still inside,
/// and none of `ends` (where the frame ends) lies before it. A jump
/// out of a loop ends its last turn and skips nothing of the others.
fn every_turn(
    steps: &[(u32, u32)],
    jumps: &[(u32, u32)],
    ends: &[u32],
    start: u32,
    end: u32,
) -> Vec<u32> {
    let passed = |pc: u32| {
        let over = |(from, to): &(u32, u32)| (start..pc).contains(from) && pc < *to && *to < end;
        jumps.iter().any(over) || ends.iter().any(|at| *at < pc)
    };
    steps
        .iter()
        .map(|(pc, _)| *pc)
        .filter(|pc| !passed(*pc))
        .collect()
}

/// How often a run takes the turn that the `steps` of `among` all
/// lie in: the samples that fell at them (each one's lower edge),
/// times the quantum, over the steps they count together. `None`
/// where no sample fell at any of them.
///
/// Taken together and not one by one: of several `steps` that ran
/// equally often one took the most samples by chance, and the
/// greatest of them is over the turns more often than under
/// (`docs/research/data/plan-costs`, "Measured on 2026-12-23: volumes
/// from a profile").
fn pooled(record: Option<&Function>, quantum: u64, among: &[(u32, u32)]) -> Option<u64> {
    let loops = &record?.loops;
    let mut samples: Option<u64> = None;
    let mut counted = 0u64;
    for (pc, steps) in among {
        counted += u64::from(*steps);
        if let Some(at) = loops.iter().find(|l| l.pc == *pc) {
            let edge = 1u64.checked_shl(u32::from(at.bucket)).unwrap_or(u64::MAX);
            samples = Some(samples.unwrap_or(0).saturating_add(edge));
        }
    }
    Some(samples?.saturating_mul(quantum) / counted.max(1))
}

/// How often one loop of a module turns in a run, or how often one of
/// its functions is called, as [`volumes`] reads it from a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turns {
    /// The function's index in the bytecode module (0 is the top level).
    pub func: u32,
    /// The loop's first pc and the pc after its last; `None` for the
    /// function's own code outside its loops, which turns once a call.
    pub span: Option<(u32, u32)>,
    /// The turns a run (for a function's own code: the calls). `None`
    /// where no sample fell at a `steps` of its own.
    pub turns: Option<u64>,
    /// The `steps` instructions the count is read at: each one's pc
    /// and the steps it counts.
    pub steps: Vec<(u32, u32)>,
    /// Of those, the pcs every turn runs: no jump of the loop passes
    /// over them. The count is read there where a sample fell there.
    pub every: Vec<u32>,
    /// The count as the greatest single `steps` gives it: what the
    /// rule read before it was held to exact counts, kept so that the
    /// two can be set side by side.
    pub greatest: Option<u64>,
}

/// The volume `profile` holds of each loop and each function of
/// `module`, in the module's order, a function's own code before its
/// loops and an outer loop before the loops inside it: what the rule
/// of [`crate::script_section_auto`] sets a saving against. It is how
/// the volumes are held to exact counts
/// (`docs/research/data/plan-costs`).
pub fn volumes(module: &BcModule, profile: &Profile) -> Vec<Turns> {
    let functions = crate::body::functions(module);
    let volumes = Volumes::of(&functions, profile);
    let mut out = Vec::new();
    for (volume, func) in volumes.by_function.iter().zip(0u32..) {
        out.push(Turns {
            func,
            span: None,
            turns: volume.calls,
            steps: volume.steps.clone(),
            every: volume.every.clone(),
            greatest: volume.greatest,
        });
        out.extend(volume.spans.iter().map(|span| Turns {
            func,
            span: Some((span.start, span.end)),
            turns: span.turns,
            steps: span.steps.clone(),
            every: span.every.clone(),
            greatest: span.greatest,
        }));
    }
    out
}

/// What the plan would compile of one function, as the rule weighs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Parts {
    /// The bytes of its body; `None` where it has none.
    pub body: Option<u32>,
    /// The bytes of its typed entries together; `None` where it has
    /// none.
    pub entries: Option<u32>,
}

/// `saves > (1 + E) x carries`, both in thousandths of an instruction.
fn clears(saves: Milli, carries: Milli) -> bool {
    saves * 100 > carries * Milli::from(100 + FIGURES.error)
}

/// Thousandths of an instruction as whole instructions, towards zero.
fn whole(milli: Milli) -> i64 {
    i64::try_from(milli / 1_000).unwrap_or(match milli < 0 {
        true => i64::MIN,
        false => i64::MAX,
    })
}

/// Where the calls go that bodies make.
#[derive(Debug, Clone, Default)]
pub(crate) struct ByBodies {
    /// The ones that are written in place, by the caller and their pcs
    /// ([`crate::calls`], [`crate::splice`]).
    pub(crate) in_place: BTreeMap<u32, BTreeSet<u32>>,
    /// The ones that go to a typed entry ([`crate::entries`]).
    pub(crate) to_entries: BTreeMap<u32, BTreeSet<u32>>,
    /// The functions whose bodies each one enters by itself
    /// ([`crate::together`]).
    pub(crate) enter: BTreeMap<u32, BTreeSet<u32>>,
}

impl ByBodies {
    /// Whether the plans of functions that are kept rest on the machine code of
    /// one that is `out`: they enter its body, or it was to enter theirs.
    pub(crate) fn rest_on(&self, out: &BTreeSet<u32>) -> bool {
        let mut calls = self.enter.iter().flat_map(|(caller, callees)| {
            let callees = callees.iter();
            callees.map(move |callee| (caller, callee))
        });
        calls.any(|(caller, callee)| out.contains(caller) != out.contains(callee))
    }
}

/// Where a call goes in what was compiled: what an entry's saving is told
/// from.
struct Compiled<'a> {
    /// The functions that have a typed entry.
    with_entry: BTreeSet<u32>,
    by_bodies: &'a ByBodies,
}

impl Compiled<'_> {
    fn is_in_place(&self, caller: u32, pc: u32) -> bool {
        let calls = self.by_bodies.in_place.get(&caller);
        calls.is_some_and(|pcs| pcs.contains(&pc))
    }

    /// Whether machine code makes the call: an entry's own, or a body's.
    fn is_made_there(&self, caller: u32, pc: u32) -> bool {
        let calls = self.by_bodies.to_entries.get(&caller);
        self.with_entry.contains(&caller)
            || self.is_in_place(caller, pc)
            || calls.is_some_and(|pcs| pcs.contains(&pc))
    }

    /// Whether a body has each call of `func` a run makes in place.
    fn are_in_place(&self, volumes: &Volumes, func: u32) -> bool {
        let there = volumes.calls_at(func, |caller, pc| self.is_in_place(caller, pc));
        there > 0 && there == volumes.calls_at(func, |_, _| true)
    }
}

/// The rule over a module's functions.
pub(crate) struct Rule<'a> {
    volumes: &'a Volumes,
    /// What the plan weighed of each function it gives a body.
    rings: &'a BTreeMap<u32, Vec<Ring>>,
    /// Where the calls of those bodies go.
    by_bodies: &'a ByBodies,
}

impl<'a> Rule<'a> {
    pub(crate) fn new(
        volumes: &'a Volumes,
        rings: &'a BTreeMap<u32, Vec<Ring>>,
        by_bodies: &'a ByBodies,
    ) -> Rule<'a> {
        Rule {
            volumes,
            rings,
            by_bodies,
        }
    }

    /// What `func` saves a run with `parts` compiled: a turn runs in
    /// its body or in its entry and not in both, so the greater.
    fn saves(&self, func: u32, parts: Parts, compiled: &Compiled) -> Milli {
        let body = parts.body.map(|_| {
            let rings = self.rings.get(&func).map_or(&[][..], Vec::as_slice);
            self.volumes.body_saves(func, rings)
        });
        let entries = parts
            .entries
            .map(|_| self.volumes.entry_saves(func, compiled));
        body.into_iter().chain(entries).max().unwrap_or(0)
    }

    /// [`Rule::judge_given`], with each root's answer given and not weighed:
    /// `left_out` says of a root whether it goes. What compiled code
    /// calls stays with a root that reaches it, the roots that go are
    /// given back, and the whole counts as paying wherever any code is
    /// kept. The figures are the profile's all the same, and say
    /// nothing where it has no volume
    /// ([`crate::script_section_leaving`]).
    pub(crate) fn judge_told(
        &self,
        parts: &BTreeMap<u32, Parts>,
        compiled: u64,
        calls: &BTreeMap<u32, BTreeSet<u32>>,
        left_out: &dyn Fn(u32) -> bool,
    ) -> (Judged, BTreeSet<u32>) {
        self.judge_given(parts, compiled, calls, &|func| Some(!left_out(func)))
    }

    /// Weigh every function of `parts` (what the plan compiles of
    /// each, by its index); `calls` is, for each function with a typed
    /// entry, the functions its entries call.
    ///
    /// **An entry is weighed with what it calls.** A function nothing
    /// compiled calls from outside (a root) is set against the rule
    /// with every entry its own reach to: what they save is added to
    /// what it saves, and what they carry to what it carries. An entry
    /// that compiled code calls is not set against the rule by itself:
    /// it stays while a root that reaches it does. The roots that do
    /// not clear the rule are given back beside the judgment; when
    /// their entries are gone, what they called is weighed again as
    /// what the VM calls ([`Volumes::vm_calls`]).
    ///
    /// Then the whole is set against what is paid once: the process,
    /// the `compiled` bytes of machine code that were made to be
    /// weighed, and, where anything is kept, what `cig` pays to take
    /// the answer.
    ///
    /// **Some roots' answers may be given and not weighed:**
    /// `given` says of a root `Some(true)` where it stays whatever its
    /// figures are, `Some(false)` where it goes, and `None` where it is
    /// set against the rule. What compiled code calls stays with a root
    /// that reaches it, and the roots that go are given back.
    ///
    /// **A root that is given to stay pays for the whole.** Where one is
    /// kept, the script counts as paying, whatever the sum says: such a
    /// root is one a trial found faster, or one a test has kept, and
    /// neither is a claim the sum could overrule
    /// ([`crate::tries`]).
    pub(crate) fn judge_given(
        &self,
        parts: &BTreeMap<u32, Parts>,
        compiled: u64,
        calls: &BTreeMap<u32, BTreeSet<u32>>,
        given: &dyn Fn(u32) -> Option<bool>,
    ) -> (Judged, BTreeSet<u32>) {
        let byte = Milli::from(FIGURES.byte_milli);
        let where_calls_go = Compiled {
            with_entry: parts
                .iter()
                .filter(|(_, part)| part.entries.is_some())
                .map(|(func, _)| *func)
                .collect(),
            by_bodies: self.by_bodies,
        };
        // Each function's own saving, carrying and bytes.
        let own: BTreeMap<u32, (Milli, Milli, u32)> = parts
            .iter()
            .map(|(func, part)| {
                let bytes = part
                    .body
                    .unwrap_or(0)
                    .saturating_add(part.entries.unwrap_or(0));
                let s = self.saves(*func, *part, &where_calls_go);
                (*func, (s, Milli::from(bytes) * byte, bytes))
            })
            .collect();
        // What each function's entries reach through calls, itself
        // not among them unless it is all there is.
        let reach: BTreeMap<u32, BTreeSet<u32>> = parts
            .keys()
            .map(|func| (*func, reached(*func, calls, &where_calls_go.with_entry)))
            .collect();
        // A root: every compiled caller of it is one it reaches
        // itself (none, or the others of its own ring of calls).
        let root = |func: u32| {
            let mine = reach.get(&func);
            calls
                .iter()
                .filter(|(caller, callees)| **caller != func && callees.contains(&func))
                .all(|(caller, _)| mine.is_some_and(|mine| mine.contains(caller)))
        };
        let mut pays_by_root: BTreeMap<u32, bool> = BTreeMap::new();
        let mut whole_of: BTreeMap<u32, (Milli, u32)> = BTreeMap::new();
        for func in parts.keys().copied().filter(|func| root(*func)) {
            let (mut s, mut l, mut bytes) = own.get(&func).copied().unwrap_or((0, 0, 0));
            for other in reach
                .get(&func)
                .into_iter()
                .flatten()
                .filter(|o| **o != func)
            {
                let (so, lo, bo) = own.get(other).copied().unwrap_or((0, 0, 0));
                s += so;
                l += lo;
                bytes = bytes.saturating_add(bo);
            }
            let rings = self.rings.get(&func).map_or(&[][..], Vec::as_slice);
            let pays = || clears(s, l) || Rule::rides_along(self.volumes, func, rings);
            pays_by_root.insert(func, given(func).unwrap_or_else(pays));
            whole_of.insert(func, (s, bytes));
        }
        let kept = |func: u32| match pays_by_root.get(&func) {
            Some(pays) => *pays,
            // What compiled code calls stays while a root that
            // reaches it does.
            None => pays_by_root
                .iter()
                .any(|(r, pays)| *pays && reach.get(r).is_some_and(|set| set.contains(&func))),
        };
        let mut functions = Vec::with_capacity(parts.len());
        let (mut saves, mut carries): (Milli, Milli) = (0, 0);
        let mut code = 0u64;
        let mut alone = BTreeSet::new();
        for (func, (s, l, bytes)) in &own {
            let pays = kept(*func);
            if pays {
                saves += *s;
                carries += *l;
                code += u64::from(*bytes);
            } else if pays_by_root.contains_key(func) {
                alone.insert(*func);
            }
            let why = match (pays, whole_of.get(func)) {
                (true, _) => String::new(),
                (false, Some(_)) if given(*func) == Some(false) => {
                    "it was told to be left out".to_string()
                }
                (false, Some((0, _))) if where_calls_go.are_in_place(self.volumes, *func) => {
                    "every call of it is written in place".to_string()
                }
                (false, Some((whole, all))) => why_not(*whole, *all, self.volumes.counts(*func)),
                (false, None) => "what calls its typed entry is left out".to_string(),
            };
            functions.push(Weighing {
                func: *func,
                saves: whole(*s),
                carries: whole(*l).unsigned_abs(),
                bytes: *bytes,
                compiled: pays,
                why,
            });
        }
        if code > 0 {
            carries += Milli::from(FIGURES.section) * 1_000;
        }
        let f = &FIGURES;
        let mut costs = f
            .process
            .saturating_add(f.process_instr.saturating_mul(self.volumes.module_instrs()))
            .saturating_add(f.compile_byte.saturating_mul(compiled));
        // An answer with no code is not kept: nothing is paid for it.
        if code > 0 {
            costs = costs
                .saturating_add(f.keep)
                .saturating_add(f.keep_byte_milli.saturating_mul(code) / 1_000);
        }
        let kept_as_given = pays_by_root
            .iter()
            .any(|(root, pays)| *pays && given(*root) == Some(true));
        let pays = code > 0
            && (kept_as_given
                || clears(
                    Milli::from(f.runs) * (saves - carries),
                    Milli::from(costs) * 1_000,
                ));
        if !pays {
            for w in functions.iter_mut().filter(|w| w.compiled) {
                w.compiled = false;
                w.why = "the script's saving does not pay for the warm".to_string();
            }
        }
        let judged = Judged {
            functions,
            saves: whole(saves),
            carries: whole(carries).unsigned_abs(),
            costs,
            pays,
            no_volume: false,
            nothing_planned: parts.is_empty(),
            model: Model::Counted,
            tried: None,
        };
        (judged, alone)
    }

    /// Whether a body of `func` is worth compiling to be weighed, by
    /// its plan's `rings` alone: one that saves nothing clears no
    /// rule, whatever its size. But it may ride along.
    pub(crate) fn worth_weighing(volumes: &Volumes, func: u32, rings: &[Ring]) -> bool {
        volumes.body_saves(func, rings) > 0 || Rule::rides_along(volumes, func, rings)
    }

    /// Whether `func` is compiled for what it calls ([`Volumes::top_rides`]): a turn of it is
    /// quicker as machine code, and nobody knows how many there are.
    fn rides_along(volumes: &Volumes, func: u32, rings: &[Ring]) -> bool {
        let gains = |ring: &Ring| ring.weighed.left > ring.weighed.planned;
        func == 0 && volumes.top_rides && rings.iter().any(gains)
    }
}

/// So many quanta may lie between two samples of a run. The first few hundred of them are a
/// quantum apart, and the others stand for eight (cig's `feedback::COUNTS`).
const UNSEEN: u64 = 8;

/// What happens so often in a run is hot ([`Volume::is_hot`]).
const HOT: u64 = 1_000;

/// The bytecode instructions that ride along at the least ([`Volumes::top_rides`]).
const RIDES: u64 = 60;

/// What the entries of `func` reach through calls: every function
/// with an entry that one of them calls, and what those call. `func`
/// itself is among them only where it is called back.
fn reached(
    func: u32,
    calls: &BTreeMap<u32, BTreeSet<u32>>,
    with_entry: &BTreeSet<u32>,
) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    let mut next = vec![func];
    while let Some(at) = next.pop() {
        for callee in calls.get(&at).into_iter().flatten() {
            if with_entry.contains(callee) && out.insert(*callee) {
                next.push(*callee);
            }
        }
    }
    out
}

/// Why a function that does not clear the rule is left out: by what
/// it saves with what it calls, the bytes of all of that, and whether
/// a step of its own can bring it a sample (`counts`).
fn why_not(saves: Milli, bytes: u32, counts: bool) -> String {
    let e = FIGURES.error;
    match (saves, bytes) {
        (0, _) if !counts => {
            "it counts no step of its own, and no builtin calls it often".to_string()
        }
        (0, _) => "the profile has no sample in what would be machine code".to_string(),
        (s, _) if s < 0 => "by the profile it would lose".to_string(),
        _ => format!("it does not save 1.{e:02} times what it carries"),
    }
}

/// The functions `judged` keeps.
pub(crate) fn kept(judged: &Judged) -> BTreeSet<u32> {
    judged
        .functions
        .iter()
        .filter(|w| w.compiled)
        .map(|w| w.func)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mode;
    use cig_native::profile::{Bucket, Loop};
    use cig_native::Arch;
    use cigscript::cig_bytecode as bc;

    /// Three pulls that take a list, so none has a typed entry: one
    /// loop, one loop, and two loops one after the other.
    const SCRIPT: &str = "pull hot(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 7\n  }\n  snuff t + xs[0]\n}\npull cold(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 5\n  }\n  snuff t + xs[0]\n}\npull both(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 3\n  }\n  for j in 0..n {\n    t += j * j % 11\n  }\n  snuff t + xs[0]\n}\nexhale hot([1], 1000) + cold([1], 10) + both([1], 5)\n";
    const HOT: u32 = 1;
    const COLD: u32 = 2;
    const BOTH: u32 = 3;
    /// The quantum of the profiles here. (That of a `cig run` is an eighth of it.)
    const QUANTUM: u32 = 16_381;

    fn lowered() -> cigscript::lower::Lowered {
        lowered_of(SCRIPT)
    }

    fn lowered_of(script: &str) -> cigscript::lower::Lowered {
        let program = cigscript::syntax::parse(script).expect("the script parses");
        let level = cigscript::lower::DEFAULT_LEVEL;
        cigscript::lower::lowered_with_cir(&program, "", level).expect("the script lowers")
    }

    fn module(lowered: &cigscript::lower::Lowered) -> BcModule {
        bc::parse_module(&lowered.bytes).expect("a module")
    }

    /// A profile of `lowered` measured with `quantum`, with a bucket at
    /// each (function, pc) of `loops`.
    fn profile(
        lowered: &cigscript::lower::Lowered,
        quantum: u32,
        loops: &[(u32, u32, u8)],
    ) -> Profile {
        let hash = bc::module_hash(&lowered.bytes).expect("the module's hash");
        let mut functions: BTreeMap<u32, Function> = BTreeMap::new();
        for (func, pc, bucket) in loops {
            let f = functions
                .entry(*func)
                .or_insert_with(|| Function::new(*func, Bucket::Samples(*bucket)));
            f.loops.push(Loop {
                pc: *pc,
                bucket: *bucket,
            });
            f.loops.sort_by_key(|l| l.pc);
        }
        Profile {
            functions: functions.into_values().collect(),
            ..Profile::new(hash, quantum, 256, 4)
        }
    }

    /// The loops of `func`, first to last: each one's span and the pcs
    /// of the `steps` every turn of it runs.
    fn loops_of(module: &BcModule, func: u32) -> Vec<((u32, u32), Vec<u32>)> {
        let none = Profile::new([0; 32], QUANTUM, 256, 4);
        volumes(module, &none)
            .into_iter()
            .filter(|row| row.func == func)
            .filter_map(|row| Some((row.span?, row.every)))
            .collect()
    }

    /// The first `steps` every turn of loop `at` of `func` runs.
    fn head(module: &BcModule, func: u32, at: usize) -> ((u32, u32), u32) {
        let (span, every) = loops_of(module, func).swap_remove(at);
        (
            span,
            *every.first().expect("a loop counts a step every turn"),
        )
    }

    /// A loop a sample fell in turns, and a loop of the same function
    /// that no sample fell in has no turns: a count is the loop's, not
    /// the function's.
    #[test]
    fn a_loop_with_a_bucket_turns_and_the_loop_beside_it_without_one_does_not() {
        let lowered = lowered();
        let module = module(&lowered);
        assert_eq!(loops_of(&module, BOTH).len(), 2);
        let ((start, end), pc) = head(&module, BOTH, 0);
        let (second, _) = head(&module, BOTH, 1);
        let p = profile(&lowered, QUANTUM, &[(BOTH, pc, 5)]);
        let functions = crate::body::functions(&module);
        let v = Volumes::of(&functions, &p);
        assert!(v.turns(BOTH, start, end).is_some());
        assert_eq!(v.turns(BOTH, second.0, second.1), None);
        // And no other function's loop turns by it.
        let ((start, end), _) = head(&module, HOT, 0);
        assert_eq!(v.turns(HOT, start, end), None);
        assert_eq!(v.calls(0), Some(1), "the top level runs once");
        assert_eq!(v.calls(BOTH), Some(1), "and calls it once");
    }

    /// No sample can fall in a function of one expression. A run calls it as often as it
    /// comes to the calls that reach it, whoever makes them, and one of these may be such
    /// a function too. Where a call may reach two of them each has half.
    #[test]
    fn a_function_that_counts_no_step_is_called_as_often_as_its_calls_are_made() {
        let script = "stick NAMED = {name: pack(self) => self.n}\n\
            stick KIND = {twice: pack(self) => NAMED.name(self)}\n\
            stick PAIR = [{size: pack(self) => 1}, {size: pack(self) => 2}]\n\
            pull work(n) {\n  roll t = 0\n  for i in 0..n {\n    t += KIND.twice({n: i})\n    \
            t += PAIR[i % 2].size(i)\n  }\n  snuff t\n}\n\
            stick never = pack(x) => x\nexhale work(3000000)\n";
        let lowered = lowered_of(script);
        let module = module(&lowered);
        let functions = crate::body::functions(&module);
        let work = functions.iter().position(|f| f.name == "work");
        let work = work.expect("the function with the loop") as u32;
        let ((start, end), pc) = head(&module, work, 0);
        let p = profile(&lowered, QUANTUM, &[(work, pc, 7)]);
        let v = Volumes::of(&functions, &p);
        let turns = v.turns(work, start, end).expect("the loop turns");
        assert!(turns > 0);
        let bare: Vec<u32> = (1..functions.len() as u32)
            .filter(|func| !v.counts(*func))
            .collect();
        let calls: Vec<Option<u64>> = bare.iter().map(|func| v.calls(*func)).collect();
        let (whole, half) = (Some(turns), Some(turns / 2));
        assert_eq!(calls, [whole, whole, half, half, None], "{bare:?}");
        // Without a sample in the loop nobody knows of a call.
        let v = Volumes::of(&functions, &profile(&lowered, QUANTUM, &[]));
        assert!(bare.iter().all(|func| v.calls(*func).is_none()));
    }

    /// The bytecode calls machine code in a loop that no sample fell in, and the profile says how
    /// often: so often the loop turned, and it is machine code beside the function that it calls.
    /// Where the call stands in a function's own line, so often that function was called, and
    /// whoever calls it is asked no more.
    #[test]
    fn a_call_that_went_into_machine_code_says_how_often_its_loop_turned() {
        let script =
            "pull work(xs, n) {\n  roll t = 0\n  for i in 0..n { t += xs[i % 3] }\n  snuff t\n}\n\
            pull twice(xs) {\n  stick t = work(xs, 100)\n  snuff t + work(xs, 100)\n}\n\
            roll s = 0\nfor i in 0..20000 { s += work([1, 2, 3], 200) }\n\
            for i in 0..9 { s += twice([1, 2, 3]) }\nexhale s\n";
        let lowered = lowered_of(script);
        let module = module(&lowered);
        let functions = crate::body::functions(&module);
        let named = |name: &str| functions.iter().position(|f| f.name == name);
        let named = |name: &str| named(name).expect("the function") as u32;
        let (work, twice) = (named("work"), named("twice"));
        let ((start, end), _) = head(&module, 0, 0);
        let (second, _) = head(&module, 0, 1);
        let (_, in_work) = head(&module, work, 0);
        let none = Volumes::of(&functions, &profile(&lowered, QUANTUM, &[]));
        let call = |func: u32, at: usize| none.by_function[func as usize].sites[at].0;
        // The callee was sampled in its loop alone, so nobody can say how often it was called.
        let sampled = |more: &[(u32, u32, u8)]| {
            let mut p = profile(&lowered, QUANTUM, &[(work, in_work, 6)]);
            for (func, pc, bucket) in more {
                let mut f = Function::new(*func, Bucket::Reached);
                f.loops.push(Loop {
                    pc: *pc,
                    bucket: *bucket,
                });
                p.functions.push(f);
            }
            p.functions.sort_by_key(|f| f.index);
            p
        };
        let v = Volumes::of(&functions, &sampled(&[]));
        assert_eq!((v.calls(work), v.turns(0, start, end)), (None, None));
        let p = sampled(&[(0, call(0, 0), 14)]);
        let v = Volumes::of(&functions, &p);
        assert_eq!(v.turns(0, start, end), Some(1 << 14));
        assert_eq!(v.turns(0, second.0, second.1), None, "it has no such call");
        assert_eq!(v.calls(0), Some(1), "the top level runs once");
        assert_eq!(v.calls_at(work, |_, _| true), 1 << 14);
        let v = Volumes::of(&functions, &sampled(&[(twice, call(twice, 1), 13)]));
        assert_eq!(v.calls(twice), Some(1 << 13));
        assert_eq!(v.turns(0, start, end), None);
        // (Without the count it would ride along with what it calls.)
        for (p, is_kept) in [(p, true), (sampled(&[]), true)] {
            let made = crate::script_section_auto(&lowered, Arch::X86_64, Mode::SHIPS, &p);
            let (_, judged) = made.expect("made");
            let kept = kept(&judged);
            assert!(kept.contains(&work), "{judged:?}");
            assert_eq!(kept.contains(&0), is_kept, "{judged:?}");
        }
    }

    /// A loop at the top has no sample and calls what is hot, so nobody can say how often it
    /// turned. It's machine code with that from the first build on, if it's small and calls nobody
    /// who ran and isn't machine code. What nobody knows is no saving of the script's.
    #[test]
    fn a_small_loop_at_the_top_rides_along_with_what_it_calls() {
        let script = |beside: &str, lines: usize| {
            let more = "  s += i % 7\n".repeat(lines);
            format!(
                "pull work(xs, n) {{\n  roll t = 0\n  for i in 0..n {{ t += xs[i % 3] }}\n  snuff t\n}}\n\
                 pull tiny(xs, i) {{\n  if i % 2 == 0 {{ snuff xs[1] }}\n  snuff xs[0]\n}}\n\
                 stick xs = [1, 2, 3]\nroll s = 0\n\
                 for i in 0..9000 {{\n  s += work(xs, 200) + {beside}\n{more}}}\n\
                 exhale s + tiny(xs, 1)\n"
            )
        };
        let judge = |text: &str, ran: &[&str], bucket: u8| {
            let lowered = lowered_of(text);
            let module = module(&lowered);
            let functions = crate::body::functions(&module);
            let index = |name: &str| functions.iter().position(|f| f.name == name);
            let index = |name: &str| index(name).expect("the function") as u32;
            let (_, in_work) = head(&module, index("work"), 0);
            let mut p = profile(&lowered, QUANTUM, &[(index("work"), in_work, bucket)]);
            let ran = ran
                .iter()
                .map(|name| Function::new(index(name), Bucket::Reached));
            p.functions.extend(ran);
            p.functions.sort_by_key(|f| f.index);
            let made = crate::script_section_auto(&lowered, Arch::X86_64, Mode::SHIPS, &p);
            let (_, judged) = made.expect("made");
            (
                kept(&judged).into_iter().collect::<Vec<u32>>(),
                judged.saves,
            )
        };
        let (plain, calls) = (script("i % 2", 0), script("tiny(xs, i)", 0));
        let (kept, saves) = judge(&plain, &["tiny"], 6);
        assert_eq!(kept, [0, 1]);
        // `tiny` would be the VM's to call. If it has never run, no call of it is.
        assert_eq!(judge(&calls, &["tiny"], 6), (vec![1], saves));
        assert_eq!(judge(&calls, &[], 6).0, [0, 1]);
        // A loop of thirty lines is no trifle beside `work`.
        assert_eq!(judge(&script("i % 2", 30), &["tiny"], 6).0, [1]);
        // It pays for nothing: where what is hot doesn't, nobody is compiled.
        assert_eq!(judge(&plain, &["tiny"], 0).0, [0u32; 0]);
    }

    /// The loop at the top is asked for by whom the counted calls don't explain. One that calls
    /// itself hides how often others do.
    #[test]
    fn a_loop_at_the_top_rides_for_calls_that_nobody_explains() {
        let script =
            "pull down(n) {\n  if n == 0 { snuff 0 }\n  snuff 1 + down(n - 1) + down(n - 1)\n}\n\
            pull work(xs) {\n  if xs[0] == 0 { snuff 1 }\n  snuff xs[1]\n}\n\
            pull calls(xs, n) {\n  roll t = 0\n  for i in 0..n { t += work(xs) }\n  snuff t\n}\n\
            stick xs = [1, 2, 3]\nroll s = calls(xs, 1000000)\n";
        let rides = |top: &str, sampled: &[(&str, bool, u8)]| {
            let lowered = lowered_of(&format!("{script}{top}\nexhale s\n"));
            let module = module(&lowered);
            let functions = crate::body::functions(&module);
            let index = |name: &str| functions.iter().position(|f| f.name == name);
            let index = |name: &str| index(name).expect("the function") as u32;
            let none = Volumes::of(&functions, &profile(&lowered, QUANTUM, &[]));
            let at = |name: &str, in_a_loop: bool| match in_a_loop {
                true => head(&module, index(name), 0).1,
                false => none.by_function[index(name) as usize].every[0],
            };
            let sampled = sampled.iter();
            let sampled = sampled.map(|(name, loops, n)| (index(name), at(name, *loops), *n));
            let p = profile(&lowered, QUANTUM, &sampled.collect::<Vec<_>>());
            Volumes::of(&functions, &p).top_rides
        };
        let down = "for i in 0..90 { s += down(9) }";
        assert!(rides(down, &[("down", false, 5)]));
        // As many calls of `work` as `calls` makes of it are explained, and twice as many could be.
        let work = "for i in 0..90 { s += work(xs) }";
        assert!(!rides(work, &[("calls", true, 6), ("work", false, 6)]));
        assert!(rides(work, &[("calls", true, 6), ("work", false, 9)]));
        assert!(rides(work, &[("work", false, 6)]));
        // Nothing hot is called, or no loop does it.
        assert!(!rides("for i in 0..90 { s += i }", &[("work", false, 6)]));
        assert!(!rides("s += work(xs)", &[("work", false, 6)]));
    }

    /// A function of one expression that a builtin calls has how often in the profile, at its
    /// first instruction. What the script calls itself comes to that.
    #[test]
    fn what_a_builtin_calls_is_called_as_often_as_the_profile_has_it() {
        let script = "stick KEY = {of: pack(p) => [p.city, -p.age, p.name]}\n\
            pull work(people, n) {\n  roll t = 0\n  for i in 0..n {\n    \
            t += KEY.of(people[0]).len()\n  }\n  snuff t\n}\n\
            stick people = [{city: \"a\", age: 1, name: \"b\"}]\n\
            exhale people.sort_by(KEY.of).len() + work(people, 100000)\n";
        let lowered = lowered_of(script);
        let module = module(&lowered);
        let functions = crate::body::functions(&module);
        let work = functions.iter().position(|f| f.name == "work");
        let work = work.expect("the function with the loop") as u32;
        let ((start, end), pc) = head(&module, work, 0);
        let v = Volumes::of(&functions, &profile(&lowered, QUANTUM, &[(work, pc, 2)]));
        let turns = v.turns(work, start, end).expect("the loop turns");
        let key = (1..functions.len() as u32).find(|func| !v.counts(*func));
        let key = key.expect("the function of one expression");
        assert_eq!(v.calls(key), Some(turns));
        let by_builtins = |bucket: u8, more: &[(u32, u32, u8)]| {
            let all: Vec<_> = more.iter().copied().chain([(key, 0, bucket)]).collect();
            profile(&lowered, QUANTUM, &all)
        };
        let v = Volumes::of(&functions, &by_builtins(17, &[]));
        assert_eq!(v.calls(key), Some(1 << 17));
        let v = Volumes::of(&functions, &by_builtins(17, &[(work, pc, 2)]));
        assert_eq!(v.calls(key), Some((1 << 17) + turns));
        // It pays if that is often enough.
        for (bucket, is_kept) in [(19, true), (4, false)] {
            let p = by_builtins(bucket, &[]);
            let made = crate::script_section_auto(&lowered, Arch::X86_64, Mode::SHIPS, &p);
            let (_, judged) = made.expect("made");
            assert_eq!(kept(&judged).contains(&key), is_kept, "{judged:?}");
        }
    }

    /// No sample may have fallen yet in a short function that a hot loop calls. The loop says
    /// how often that was. Had it been more than what makes a sample, one would have fallen. A
    /// function that the profile doesn't know has never run, though a loop has a call of it.
    #[test]
    fn a_function_without_a_sample_is_called_as_often_as_its_callers_say() {
        let script = "pull is_end(c) {\n  if c == 7 { snuff true }\n  snuff false\n}\n\
            pull fails(c) {\n  roll t = c + 1\n  cough \"${t}\"\n}\n\
            pull sums(xs) {\n  roll t = 0\n  for x in xs { t += x }\n  snuff t\n}\n\
            pull work(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    \
            if is_end(xs[0]) { fails(i) }\n    t += sums(xs)\n  }\n  snuff t\n}\n\
            exhale work([1], 3000000)\n";
        let lowered = lowered_of(script);
        let module = module(&lowered);
        let functions = crate::body::functions(&module);
        let named = |name: &str| functions.iter().position(|f| f.name == name);
        let named = |name: &str| named(name).expect("the function") as u32;
        let (is_end, fails, work) = (named("is_end"), named("fails"), named("work"));
        let ((start, end), pc) = head(&module, work, 0);
        let sampled = |bucket: u8, ran: &[u32]| {
            let mut p = profile(&lowered, QUANTUM, &[(work, pc, bucket)]);
            let ran = ran.iter().map(|func| Function::new(*func, Bucket::Reached));
            p.functions.extend(ran);
            p.functions.sort_by_key(|f| f.index);
            p
        };
        let calls = |bucket: u8, ran: &[u32]| {
            let v = Volumes::of(&functions, &sampled(bucket, ran));
            let turns = v.turns(work, start, end).expect("the loop turns");
            (turns, v.calls(is_end), v.calls(fails))
        };
        // Each call of it counts two steps, or one.
        let v = Volumes::of(&functions, &sampled(0, &[]));
        let of = &v.by_function[is_end as usize];
        let steps = counted_by_all(&of.steps, &of.every);
        let most = UNSEEN * u64::from(QUANTUM) / steps;
        let (turns, is_called, is_not) = calls(7, &[is_end]);
        assert!(turns > most, "{turns} turns");
        assert_eq!((is_called, is_not), (Some(most), None));
        let (turns, is_called, _) = calls(0, &[is_end]);
        assert_eq!(is_called, Some(turns.min(most)));
        assert_eq!(calls(7, &[]).1, None, "it has never run");
        // A loop in such a function turns as often as the plan takes one to, and no more
        // often than makes a sample either.
        let sums = named("sums");
        let ((start, end), _) = head(&module, sums, 0);
        let v = Volumes::of(&functions, &sampled(7, &[sums]));
        let span = &v.by_function[sums as usize].spans[0];
        let most = UNSEEN * u64::from(QUANTUM) / counted_by_all(&span.steps, &span.every);
        assert!(v.calls(sums).is_some_and(|calls| calls > most / 20));
        assert_eq!(v.turns(sums, start, end), Some(most));
        // So it is machine code like its caller, and what has never run is not.
        let p = sampled(7, &[is_end, sums]);
        let made = crate::script_section_auto(&lowered, Arch::X86_64, Mode::SHIPS, &p);
        let (_, judged) = made.expect("made");
        let kept = kept(&judged);
        let all = [work, is_end, sums];
        assert!(all.iter().all(|func| kept.contains(func)), "{judged:?}");
        assert!(!kept.contains(&fails), "{judged:?}");
    }

    /// The samples of a bucket are its lower edge, and a `steps` that
    /// counts two steps ran half as often for the same samples.
    #[test]
    fn turns_are_the_lower_edge_times_the_quantum_over_the_steps_counted() {
        let record = Function {
            loops: vec![Loop { pc: 7, bucket: 4 }, Loop { pc: 9, bucket: 0 }],
            ..Function::new(3, Bucket::Samples(4))
        };
        let q = u64::from(QUANTUM);
        // 16 to 31 samples: 16, not the 24 in the middle and not 31.
        assert_eq!(times(Some(&record), q, 7, 1), Some(16 * q));
        assert_eq!(times(Some(&record), q, 7, 2), Some(8 * q));
        assert_eq!(times(Some(&record), q, 9, 1), Some(q));
        assert_eq!(times(Some(&record), q, 8, 1), None, "no sample fell there");
        assert_eq!(times(None, q, 7, 1), None);
        assert_eq!(pooled(Some(&record), q, &[(7, 1)]), Some(16 * q));
        assert_eq!(pooled(Some(&record), q, &[(7, 2)]), Some(8 * q));
        // Together: the samples of both over the steps of both, and a
        // `steps` no sample fell at still counts its steps.
        assert_eq!(
            pooled(Some(&record), q, &[(7, 1), (9, 1)]),
            Some(17 * q / 2)
        );
        assert_eq!(pooled(Some(&record), q, &[(7, 1), (8, 3)]), Some(4 * q));
        assert_eq!(pooled(Some(&record), q, &[(8, 1)]), None);
        assert_eq!(pooled(Some(&record), 0, &[(7, 1)]), Some(0));
    }

    /// A `steps` a jump of the loop passes over is not one every turn
    /// runs; one a jump lands at is, and so is one after a jump that
    /// leaves the loop. In a function's own code a return before a
    /// `steps` is a turn that never reaches it.
    #[test]
    fn the_steps_every_turn_runs_are_those_no_jump_passes_over() {
        let steps = [(10, 1), (15, 1), (20, 1), (25, 1)];
        // From 12 over 15 to 20; from 22 out of the loop.
        let jumps = [(12, 20), (22, 99), (28, 8)];
        assert_eq!(every_turn(&steps, &jumps, &[], 8, 30), [10, 20, 25]);
        // The same jumps in a function's own code: the one that leaves
        // passes over what follows it too.
        assert_eq!(every_turn(&steps, &jumps, &[], 0, 100), [10, 20]);
        assert_eq!(every_turn(&steps, &[], &[17], 0, 100), [10, 15]);
        // A jump before the loop is none of its own.
        assert_eq!(every_turn(&steps, &[(3, 26)], &[], 8, 30), [10, 15, 20, 25]);
    }

    /// The error is on the side of what is carried: a saving has to
    /// be more than 1.19 times it.
    #[test]
    fn a_saving_clears_what_is_carried_only_beyond_the_models_error() {
        assert_eq!(FIGURES.error, 19);
        assert!(!clears(100, 100));
        assert!(!clears(119, 100));
        assert!(clears(120, 100));
        assert!(!clears(0, 0), "nothing saved clears nothing");
        assert!(!clears(-5, 0));
        assert!(clears(1, 0));
    }

    /// What a function saves is in machine instructions: the turns the
    /// profile gives its loop, times what the plan leaves to the VM
    /// less what it plans, a unit at 2.580 instructions.
    #[test]
    fn a_saving_is_the_loops_turns_times_what_the_plan_wins_in_machine_instructions() {
        let lowered = lowered();
        let module = module(&lowered);
        let ((start, end), pc) = head(&module, HOT, 0);
        let p = profile(&lowered, QUANTUM, &[(HOT, pc, 10)]);
        let (_, judged) =
            crate::script_section_auto(&lowered, Arch::X86_64, Mode::Promoted, &p).expect("made");
        let functions = crate::body::functions(&module);
        let v = Volumes::of(&functions, &p);
        let turns = v.turns(HOT, start, end).expect("it turns");
        assert_eq!(v.calls(HOT), Some(1), "the top level calls it once");
        let all = |_: u32, _: &[Ring]| true;
        let frames = crate::body::Frames::NONE;
        let bodied = crate::body::bodies_worth(
            &module,
            Arch::X86_64.into(),
            Mode::Promoted,
            &p,
            frames,
            &all,
        )
        .expect("bodies");
        let ring = bodied.rings[&HOT]
            .iter()
            .find(|r| (r.start, r.end) == (start, end))
            .expect("the loop's ring");
        let wins = |r: &Ring| i128::from(r.weighed.left) - i128::from(r.weighed.planned);
        let turn = wins(ring);
        assert!(turn > 0, "{ring:?}");
        // What stands outside the loop runs once.
        let line: i128 = { bodied.rings[&HOT].iter() }
            .filter(|r| r.line)
            .map(wins)
            .sum();
        let unit = i128::from(FIGURES.unit_milli);
        let w = judged
            .functions
            .iter()
            .find(|w| w.func == HOT)
            .expect("weighed");
        let want = (i128::from(turns) * turn + line) * unit / 1_000;
        assert_eq!(i128::from(w.saves), want);
        assert_ne!(
            i128::from(w.saves),
            i128::from(turns) * turn,
            "units are not instructions"
        );
        assert!(w.compiled, "{w:?}");
        assert!(judged.pays, "{judged:?}");
    }

    /// A run that goes on while its code is made has a frame in the loop of
    /// a function whose calls all go to its typed entry. The frame makes no
    /// call any more: the function gets a body beside the entry, with a way
    /// in at the loop's first pc, though no guess is held there.
    #[test]
    fn a_function_that_runs_has_a_way_into_its_loop_beside_its_typed_entry() {
        const WORK: u32 = 1;
        let lowered = lowered_of(
            "pull work(n) {\n  roll t = 0\n  roll j = 0\n  while j < n {\n    t = (t * 31 + j) % 1000003\n    j += 1\n  }\n  snuff t\n}\nexhale work(60000000)\n",
        );
        let ((start, _), pc) = head(&module(&lowered), WORK, 0);
        let p = profile(&lowered, QUANTUM, &[(WORK, pc, 10)]);
        let made = |running: &[u32]| {
            let running = running.iter().copied().collect();
            let (arch, mode) = (Arch::X86_64, Mode::Promoted);
            let (made, _) =
                crate::script_section_running(&lowered, arch, mode, &p, &running).expect("made");
            let bodies = made.section.bodies.iter();
            let ways: Vec<_> = bodies.map(|b| (b.func, b.resumes.clone())).collect();
            (made.section.entries.len(), ways)
        };
        assert_eq!(made(&[]), (1, vec![]));
        // The top level runs too, and has no loop to get into.
        assert_eq!(made(&[0]), (1, vec![]));
        let (entries, ways) = made(&[0, WORK]);
        assert_eq!(entries, 1);
        assert_eq!(ways, [(WORK, vec![0, start])]);
    }

    /// A function whose saving does not clear what its code carries is
    /// left out, the one beside it stays, and what the script carries
    /// is the kept function's and the section's alone.
    #[test]
    fn a_function_under_what_it_carries_is_left_out_and_its_neighbor_stays() {
        let lowered = lowered();
        let module = module(&lowered);
        let (_, hot) = head(&module, HOT, 0);
        let (_, cold) = head(&module, COLD, 0);
        // A quantum of 16 steps: one sample is a few turns.
        let p = profile(&lowered, 16, &[(HOT, hot, 31), (COLD, cold, 0)]);
        let (made, judged) =
            crate::script_section_auto(&lowered, Arch::X86_64, Mode::Promoted, &p).expect("made");
        let of = |func: u32| {
            judged
                .functions
                .iter()
                .find(|w| w.func == func)
                .expect("weighed")
        };
        assert!(of(HOT).compiled, "{:?}", of(HOT));
        let left = of(COLD);
        assert!(
            !left.compiled && left.saves > 0 && left.bytes > 0,
            "{left:?}"
        );
        assert!(
            i128::from(left.saves) * 100 <= i128::from(left.carries) * 157,
            "{left:?}"
        );
        assert_eq!(left.why, "it does not save 1.19 times what it carries");
        assert!(judged.pays);
        let bodies: Vec<u32> = made.section.bodies.iter().map(|b| b.func).collect();
        assert_eq!(bodies, [HOT]);
        // What is carried: the kept function's bytes and the section,
        // and nothing of the one left out.
        assert_eq!(judged.carries, of(HOT).carries + FIGURES.section);
        assert_eq!(judged.saves, of(HOT).saves);
        let said = made
            .bodies
            .iter()
            .find(|o| o.func == COLD)
            .expect("its outcome");
        assert!(
            !said.compiled && said.why.starts_with("left out"),
            "{said:?}"
        );
        // The function with no sample was not compiled to be weighed.
        let unweighed = of(BOTH);
        assert_eq!(
            (unweighed.saves, unweighed.carries, unweighed.bytes),
            (0, 0, 0)
        );
        assert_eq!(
            unweighed.why,
            "the profile has no sample in what would be machine code"
        );
    }

    /// A script whose functions each clear their own rule, and whose
    /// saving over the runs to come is under what the warm costs once,
    /// gets a section with nothing in it.
    #[test]
    fn a_script_whose_saving_does_not_pay_for_the_warm_gets_nothing() {
        let lowered = lowered();
        let module = module(&lowered);
        let (_, hot) = head(&module, HOT, 0);
        let p = profile(&lowered, QUANTUM, &[(HOT, hot, 0)]);
        let (made, judged) =
            crate::script_section_auto(&lowered, Arch::X86_64, Mode::Promoted, &p).expect("made");
        let w = judged
            .functions
            .iter()
            .find(|w| w.func == HOT)
            .expect("weighed");
        assert!(
            i128::from(w.saves) * 100 > i128::from(w.carries) * 157,
            "{w:?}"
        );
        assert!(!w.compiled, "{w:?}");
        assert_eq!(w.why, "the script's saving does not pay for the warm");
        assert!(!judged.pays);
        assert_eq!(FIGURES.runs, 16);
        let runs = i128::from(FIGURES.runs);
        let net = i128::from(judged.saves) - i128::from(judged.carries);
        assert!(
            runs * net * 100 <= i128::from(judged.costs) * 157,
            "{judged:?}"
        );
        // What is paid once: the process, the bytes compiled to be
        // weighed, and the answer taken.
        let compiled = u64::from(w.bytes);
        let least = FIGURES.process + FIGURES.compile_byte * compiled + FIGURES.keep;
        assert!(judged.costs >= least && w.bytes > 0, "{judged:?}");
        let s = &made.section;
        assert!(s.code.is_empty() && s.entries.is_empty() && s.bodies.is_empty());
        assert_eq!(Some(s.module), bc::module_hash(&lowered.bytes));
        assert!(made.bodies.iter().all(|o| !o.compiled));
    }

    /// A profile measured with a quantum of 0 has no volume: nothing
    /// is weighed, and the section holds nothing.
    #[test]
    fn a_quantum_of_zero_is_no_volume_and_nothing_is_compiled() {
        let lowered = lowered();
        let module = module(&lowered);
        let (_, hot) = head(&module, HOT, 0);
        let p = profile(&lowered, 0, &[(HOT, hot, 31)]);
        let (made, judged) =
            crate::script_section_auto(&lowered, Arch::X86_64, Mode::Promoted, &p).expect("made");
        assert!(judged.no_volume && !judged.pays && judged.functions.is_empty());
        assert!(made.section.code.is_empty() && made.section.bodies.is_empty());
        assert_eq!(Some(made.section.module), bc::module_hash(&lowered.bytes));
    }

    /// Where every function the plan compiles pays, the section is the
    /// plan's own, byte for byte; and where one is left out, the body
    /// that stays has the bytes it has there.
    #[test]
    fn what_is_kept_is_compiled_as_without_the_rule() {
        let lowered = lowered();
        let module = module(&lowered);
        let mut hot = Vec::new();
        for func in [HOT, COLD, BOTH] {
            for (_, every) in loops_of(&module, func) {
                hot.push((func, every[0], 20));
            }
        }
        let p = profile(&lowered, QUANTUM, &hot);
        let rule = cig_native::Rule::Loops;
        let plain =
            crate::script_section_from(&lowered, Arch::X86_64, rule, Mode::Promoted, Some(&p))
                .expect("made");
        assert_eq!(plain.section.bodies.len(), 3);
        let (made, judged) =
            crate::script_section_auto(&lowered, Arch::X86_64, Mode::Promoted, &p).expect("made");
        assert!(
            judged.pays && judged.functions.iter().all(|w| w.compiled),
            "{judged:?}"
        );
        assert_eq!(made.section.to_bytes().ok(), plain.section.to_bytes().ok());
        // One left out: the other two bodies, each with its own bytes.
        hot.retain(|(func, _, _)| *func != COLD);
        let p = profile(&lowered, QUANTUM, &hot);
        let plain =
            crate::script_section_from(&lowered, Arch::X86_64, rule, Mode::Promoted, Some(&p))
                .expect("made");
        let (made, _) =
            crate::script_section_auto(&lowered, Arch::X86_64, Mode::Promoted, &p).expect("made");
        let code = |s: &cig_native::Section, func: u32| {
            let at = s.bodies.iter().position(|b| b.func == func)?;
            let from = s.bodies[at].offset as usize;
            let to = s
                .bodies
                .get(at + 1)
                .map_or(s.code.len(), |b| b.offset as usize);
            Some((s.bodies[at].resumes.clone(), s.code[from..to].to_vec()))
        };
        assert_eq!(code(&made.section, COLD), None);
        for func in [HOT, BOTH] {
            let kept = code(&made.section, func);
            assert!(kept.is_some());
            assert_eq!(kept, code(&plain.section, func), "fn{func}");
        }
    }

    /// A one-line pull that a pull with a loop calls: both get a typed
    /// entry, and the short one has its entry because compiled code
    /// calls it.
    const CALLS: &str = "pull sq(x) { snuff x * x }\npull sum(n) {\n  roll t = 0\n  for i in 0..n {\n    t += sq(i)\n  }\n  snuff t\n}\nexhale sum(3000000)\n";
    const SQ: u32 = 1;
    const SUM: u32 = 2;

    /// The profile of a run of [`CALLS`]: `bucket` samples at `sq`'s
    /// one `steps` and at a `steps` every turn of `sum`'s loop runs.
    fn called(lowered: &cigscript::lower::Lowered, quantum: u32, bucket: u8) -> Profile {
        let module = module(lowered);
        let (_, turn) = head(&module, SUM, 0);
        profile(lowered, quantum, &[(SQ, 0, bucket), (SUM, turn, bucket)])
    }

    /// An entry that compiled code calls pays nothing for the VM's way
    /// in, and is kept with its caller: the section is the plan's own.
    #[test]
    fn a_short_entry_compiled_code_calls_is_kept_with_its_caller() {
        let lowered = lowered_of(CALLS);
        let p = called(&lowered, QUANTUM, 7);
        let rule = cig_native::Rule::Loops;
        let plain =
            crate::script_section_from(&lowered, Arch::X86_64, rule, Mode::Promoted, Some(&p))
                .expect("made");
        let entries: Vec<u32> = plain.section.entries.iter().map(|e| e.func).collect();
        assert_eq!(entries, [SQ, SUM], "the plan gives both an entry");
        let (made, judged) =
            crate::script_section_auto(&lowered, Arch::X86_64, Mode::Promoted, &p).expect("made");
        let of = |func: u32| {
            judged
                .functions
                .iter()
                .find(|w| w.func == func)
                .expect("weighed")
        };
        // `sq` runs three instructions a call and no call of it is the
        // VM's: it saves what an entry saves an instruction, and loses
        // nothing to the way in.
        let parsed = module(&lowered);
        let functions = crate::body::functions(&parsed);
        let v = Volumes::of(&functions, &p);
        let calls = v.calls(SQ).expect("a sample at its `steps`");
        let none = ByBodies::default();
        let compiled = |with_entry: &[u32]| Compiled {
            with_entry: with_entry.iter().copied().collect(),
            by_bodies: &none,
        };
        let both = compiled(&[SQ, SUM]);
        assert_eq!(v.vm_calls(SQ, &both), 0);
        assert_eq!(v.vm_calls(SUM, &both), 1, "the top level calls it once");
        let unit = i128::from(FIGURES.unit_milli);
        let want = i128::from(calls) * 3 * i128::from(COSTS.entry_instr) * unit / 1_000;
        assert_eq!(i128::from(of(SQ).saves), want);
        assert!(
            of(SQ).compiled && of(SUM).compiled && judged.pays,
            "{judged:?}"
        );
        assert_eq!(made.section.to_bytes().ok(), plain.section.to_bytes().ok());
        // With `sum` run by the VM, every call of `sq` would be the
        // VM's, and a call of three instructions loses by it.
        let alone = compiled(&[SQ]);
        let ((start, end), _) = head(&parsed, SUM, 0);
        let turns = v.turns(SUM, start, end).expect("the loop turns");
        assert_eq!(v.vm_calls(SQ, &alone), turns.min(calls));
        assert!(turns > 0);
        assert!(v.entry_saves(SQ, &alone) < 0);
        // And with the call in place in a body of `sum`, its entry is never
        // entered: it saves nothing and pays for nothing.
        let pc = v.by_function[SUM as usize].sites[0].0;
        let there = || BTreeMap::from([(SUM, BTreeSet::from([pc]))]);
        let by_bodies = ByBodies {
            in_place: there(),
            ..ByBodies::default()
        };
        let in_place = Compiled {
            by_bodies: &by_bodies,
            ..compiled(&[SQ])
        };
        assert_eq!(v.vm_calls(SQ, &in_place), 0);
        assert_eq!(v.entry_saves(SQ, &in_place), 0);
        // Where that body calls the entry, it saves what it does for `sum`'s
        // own, and the VM has no way in to pay for.
        let by_bodies = ByBodies {
            to_entries: there(),
            ..ByBodies::default()
        };
        let called = Compiled {
            by_bodies: &by_bodies,
            ..compiled(&[SQ])
        };
        assert_eq!(v.vm_calls(SQ, &called), 0);
        assert_eq!(v.entry_saves(SQ, &called), v.entry_saves(SQ, &both));
    }

    /// When the caller does not clear the rule with what it calls, its
    /// entry goes, and the entry only it called goes after it: the caller
    /// is planned again as one that has a body, with the call in place, so
    /// nothing would enter that entry.
    #[test]
    fn a_short_entry_goes_when_its_last_compiled_caller_goes() {
        let lowered = lowered_of(CALLS);
        // A quantum of four steps: a sample is two turns of the loop.
        let p = called(&lowered, 4, 0);
        let (made, judged) =
            crate::script_section_auto(&lowered, Arch::X86_64, Mode::Promoted, &p).expect("made");
        let of = |func: u32| {
            judged
                .functions
                .iter()
                .find(|w| w.func == func)
                .expect("weighed")
        };
        assert!(
            !of(SUM).compiled && !of(SQ).compiled && !judged.pays,
            "{judged:?}"
        );
        assert_eq!(of(SUM).why, "it does not save 1.19 times what it carries");
        assert_eq!(of(SQ).why, "every call of it is written in place");
        assert_eq!(of(SQ).saves, 0, "{:?}", of(SQ));
        let s = &made.section;
        assert!(s.entries.is_empty() && s.bodies.is_empty() && s.code.is_empty());
        assert!(made.entries.iter().all(|o| !o.compiled));
        // The same answer every time, however many rounds it took.
        let (again, _) =
            crate::script_section_auto(&lowered, Arch::X86_64, Mode::Promoted, &p).expect("made");
        assert_eq!(again.section.to_bytes().ok(), s.to_bytes().ok());
    }

    /// What a root reaches through its entries' calls, and what makes
    /// a function a root: two functions that call each other are one
    /// ring, and an entry called from outside is reached, not a root.
    #[test]
    fn an_entrys_reach_is_what_its_calls_lead_to() {
        let calls: BTreeMap<u32, BTreeSet<u32>> = [
            (1, [2].into()),
            (2, [3, 2].into()),
            (4, [5].into()),
            (5, [4].into()),
        ]
        .into();
        let with: BTreeSet<u32> = [1, 2, 3, 4, 5].into();
        assert_eq!(reached(1, &calls, &with), [2, 3].into());
        assert_eq!(reached(2, &calls, &with), [2, 3].into());
        assert_eq!(reached(3, &calls, &with), BTreeSet::new());
        assert_eq!(reached(4, &calls, &with), [4, 5].into());
        // A callee with no entry is not reached.
        let with: BTreeSet<u32> = [1, 2].into();
        assert_eq!(reached(1, &calls, &with), [2].into());
    }

    /// A function with no `steps` of its own can take no sample, and
    /// its reason says so; one that has a `steps` and took none says
    /// that the profile has none.
    #[test]
    fn a_function_no_sample_can_fall_in_says_so() {
        let said = why_not(0, 100, false);
        assert_eq!(
            said,
            "it counts no step of its own, and no builtin calls it often"
        );
        let said = why_not(0, 100, true);
        assert_eq!(
            said,
            "the profile has no sample in what would be machine code"
        );
        assert_eq!(why_not(-1, 100, false), "by the profile it would lose");
    }

    /// An answer with no code is not kept, so its cost has nothing for
    /// keeping it; and a script the plan compiles nothing of is told
    /// from one whose code does not pay.
    #[test]
    fn an_answer_with_no_code_costs_nothing_to_keep() {
        let lowered = lowered();
        let p = profile(&lowered, QUANTUM, &[]);
        let (_, judged) =
            crate::script_section_auto(&lowered, Arch::X86_64, Mode::Promoted, &p).expect("made");
        assert!(!judged.pays && !judged.nothing_planned && !judged.functions.is_empty());
        let parsed = module(&lowered);
        let functions = crate::body::functions(&parsed);
        let instrs = Volumes::of(&functions, &p).module_instrs();
        assert_eq!(
            judged.costs,
            FIGURES.process + FIGURES.process_instr * instrs
        );
        // No loop and no pull: the plan names nothing.
        let hello = lowered_of("exhale \"hello\"\n");
        let p = profile(&hello, QUANTUM, &[]);
        let (made, judged) =
            crate::script_section_auto(&hello, Arch::X86_64, Mode::Promoted, &p).expect("made");
        assert!(judged.nothing_planned && !judged.pays && judged.functions.is_empty());
        assert!(made.section.code.is_empty());
    }
}
