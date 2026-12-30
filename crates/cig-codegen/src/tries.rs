// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Machine code that no rule asked for (decision 0021; cig-script's
//! decision 0023).
//!
//! The rule of volume ([`crate::pays`]) says no to a function whose
//! machine code would not pay by the model's figures. Mostly that is
//! right, and sometimes it is not, and only a run can tell. So `cig` may
//! name one function to be built all the same, and time it against its
//! bytecode. Three things are read here beside a profile's volume:
//!
//! - **a function to try** ([`Asked::tries`]): its *body* is in the
//!   answer whatever the rule of volume or the plan says of it. It is the
//!   body the plan gives where the plan has one for it, made as for a
//!   frame that waits, with a way in at the first pc of each native loop;
//!   otherwise the body [`Rule::Every`] gives. No typed entry is made for
//!   it: a run has a body off for a turn and on again, and an entry it
//!   cannot leave. Every other body in the answer has the bytes it has
//!   without this, and the entries' code is the same;
//! - **an answer** ([`Tried::Yes`] in the function's record): a trial
//!   found its machine code faster. It is compiled whatever the rule of
//!   volume says, with everything the plan has for it, typed entries
//!   included, and with the body [`Rule::Every`] gives where the plan has
//!   nothing. No other stage of a trial is read;
//! - **a model that is wrong on purpose** ([`Model`]), for tests: one
//!   that says nothing pays, and one that says everything does.
//!
//! Nothing here makes code. It chooses which of the bodies that
//! [`crate::body`] makes are in an answer, and lays them side by side as
//! [`Bodies::only`] does: a body's code names nothing outside itself, so
//! one more beside it changes no byte of another.

use std::collections::BTreeSet;

use cig_native::profile::{Profile, Tried};
use cig_native::{Body, Rule};
use cigscript::cig_bytecode::module::Module as BcModule;

use crate::body::{self, Bodies, Frames, Mode};
use crate::entries::Entries;
use crate::{Error, For};

/// What the rule of volume goes by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Model {
    /// Its figures ([`crate::FIGURES`]).
    #[default]
    Counted,
    /// Nothing pays: no function is compiled but the one that is to be
    /// tried and those a trial found faster. For tests.
    None,
    /// Everything pays: every function the plan compiles is kept, and one
    /// the plan gives nothing gets the body [`Rule::Every`] gives. For
    /// tests.
    All,
}

/// What an answer for what pays is asked beside the profile.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    /// The functions a run has a frame of while the code is made
    /// ([`crate::script_section_running`]).
    pub running: &'a BTreeSet<u32>,
    /// The function whose body is to be in the answer whatever the rule
    /// says, by its index in the module.
    pub tries: Option<u32>,
    /// What the rule of volume goes by.
    pub model: Model,
}

/// What became of the function that was to be tried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Try {
    /// The function's index in the bytecode module.
    pub func: u32,
    /// What the answer holds for it.
    pub came: Came,
}

/// What an answer holds for a function that no rule asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Came {
    /// The answer had its body, or its typed entry, without being asked:
    /// nothing was added.
    Had,
    /// Its body as the plan gives it, of so many bytes.
    ByThePlan(u32),
    /// Its body as [`Rule::Every`] gives it, of so many bytes: the plan has
    /// none for it.
    AsEvery(u32),
    /// No body: why the generator makes none of it.
    None(String),
}

/// The functions of `profile` a trial found faster with their machine
/// code, by their index.
pub(crate) fn found_faster(profile: &Profile) -> BTreeSet<u32> {
    let faster = profile.functions.iter().filter(|f| f.tried == Tried::Yes);
    faster.map(|f| f.index).collect()
}

/// What is given of a root's answer and not weighed, under `model` and
/// with the functions of `faster` kept whatever the rule says: `Some(true)`
/// stays, `Some(false)` goes, and `None` is set against its figures.
pub(crate) fn given(model: Model, faster: &BTreeSet<u32>, func: u32) -> Option<bool> {
    match model {
        _ if faster.contains(&func) => Some(true),
        Model::Counted => None,
        Model::None => Some(false),
        Model::All => Some(true),
    }
}

/// The bodies no rule asked for, made when the first is wanted.
pub(crate) struct Unasked<'a> {
    pub(crate) parsed: &'a BcModule,
    pub(crate) to: For,
    pub(crate) mode: Mode,
    pub(crate) profile: &'a Profile,
    /// The module's bodies as [`Rule::Every`] gives them, once they were
    /// made.
    every: Option<Bodies>,
    /// The typed entries that are in the answer beside them.
    typed: Entries,
}

impl<'a> Unasked<'a> {
    pub(crate) fn of(
        parsed: &'a BcModule,
        (to, mode): (For, Mode),
        profile: &'a Profile,
        typed: Entries,
    ) -> Self {
        Unasked {
            parsed,
            to,
            mode,
            profile,
            every: None,
            typed,
        }
    }

    /// What divides a body's offset in an answer for this machine by this
    /// back end, as [`crate::body`] lays bodies out.
    fn align(&self) -> Result<usize, Error> {
        let verified = cfg!(debug_assertions) || self.mode != Mode::Promoted;
        let back_end = self.to.back_end(verified)?;
        Ok(back_end.round().max(self.to.arch.code_align() as usize))
    }

    /// The body of `func` as the plan gives it to a frame that waits, where
    /// the plan has one for it: put into `bodies`.
    fn by_the_plan(&self, bodies: &mut Bodies, func: u32) -> Result<Option<u32>, Error> {
        // A run's profile, never a file's declared types.
        let frames = Frames {
            running: &BTreeSet::from([func]),
            typed: &self.typed,
            is_left: true,
            ..Frames::NONE
        };
        // No other function is compiled to find out.
        let worth = |other: u32, _: &[crate::plan::Ring]| other == func;
        let (parsed, to, mode) = (self.parsed, self.to, self.mode);
        let planned = body::bodies_worth(parsed, to, mode, self.profile, frames, &worth)?;
        Ok(put_in(bodies, &planned, func, self.align()?))
    }

    /// The body of `func` as [`Rule::Every`] gives it: put into `bodies`,
    /// or why there is none.
    fn as_every(&mut self, bodies: &mut Bodies, func: u32) -> Result<Result<u32, String>, Error> {
        let align = self.align()?;
        let (parsed, to, mode) = (self.parsed, self.to, self.mode);
        let every = match &mut self.every {
            Some(every) => every,
            slot => {
                let frames = Frames {
                    typed: &self.typed,
                    ..Frames::NONE
                };
                let seen = Some(self.profile);
                slot.insert(body::bodies_but(
                    parsed,
                    Rule::Every,
                    to,
                    mode,
                    seen,
                    frames,
                )?)
            }
        };
        Ok(put_in(bodies, every, func, align).ok_or_else(|| {
            let outcome = every.report.iter().find(|o| o.func == func);
            outcome.map_or_else(
                || "the module has no such function".to_string(),
                |o| o.why.clone(),
            )
        }))
    }

    /// Have `bodies` hold a body of `func` whatever the rule says: the
    /// plan's where the plan has one, and [`Rule::Every`]'s otherwise.
    pub(crate) fn hold(&mut self, bodies: &mut Bodies, func: u32) -> Result<Came, Error> {
        if bodies.bodies.iter().any(|body| body.func == func) {
            return Ok(Came::Had);
        }
        if let Some(bytes) = self.by_the_plan(bodies, func)? {
            return Ok(Came::ByThePlan(bytes));
        }
        Ok(match self.as_every(bodies, func)? {
            Ok(bytes) => Came::AsEvery(bytes),
            Err(why) => Came::None(why),
        })
    }
}

/// Put the body `from` has for `func` among those of `bodies`, in function
/// order, each one's bytes as they are: the bodies are laid out again as
/// [`Bodies::only`] lays them, so every other body keeps its bytes and
/// those after the new one lie further on. The outcome of `func` in the
/// report becomes `from`'s. Gives the body's length; `None`, with nothing
/// changed, where `from` has no body for `func` or `bodies` has one.
pub(crate) fn put_in(bodies: &mut Bodies, from: &Bodies, func: u32, align: usize) -> Option<u32> {
    let align = align.max(1);
    let len_in = |all: &Bodies, of: u32| {
        let compiled = all.report.iter().find(|o| o.func == of && o.compiled);
        compiled.map(|o| o.code_bytes as usize)
    };
    let code_in = |all: &Bodies, body: &Body| {
        let from = body.offset as usize;
        let len = len_in(all, body.func)?;
        Some(all.code.get(from..from.checked_add(len)?)?.to_vec())
    };
    if bodies.bodies.iter().any(|body| body.func == func) {
        return None;
    }
    let new = from.bodies.iter().find(|body| body.func == func)?;
    let own = code_in(from, new)?;
    let bytes = u32::try_from(own.len()).ok()?;
    let mut all: Vec<(Body, Vec<u8>)> = Vec::with_capacity(bodies.bodies.len() + 1);
    for body in &bodies.bodies {
        all.push((body.clone(), code_in(bodies, body)?));
    }
    all.push((new.clone(), own));
    all.sort_by_key(|(body, _)| body.func);
    let mut code = Vec::with_capacity(bodies.code.len() + bytes as usize + align);
    let mut rows = Vec::with_capacity(all.len());
    for (body, own) in all {
        while !code.len().is_multiple_of(align) {
            code.push(0);
        }
        let offset = u32::try_from(code.len()).ok()?;
        code.extend_from_slice(&own);
        rows.push(Body { offset, ..body });
    }
    while !code.len().is_multiple_of(align) {
        code.push(0);
    }
    bodies.code = code;
    bodies.bodies = rows;
    if let Some(theirs) = from.report.iter().find(|o| o.func == func) {
        match bodies.report.iter_mut().find(|o| o.func == func) {
            Some(mine) => *mine = theirs.clone(),
            // A report that had no line for it has one now, in its place.
            None => {
                let at = bodies.report.partition_point(|o| o.func < func);
                bodies.report.insert(at, theirs.clone());
            }
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cig_native::profile::{Bucket, Function};
    use cig_native::Arch;
    use cigscript::cig_bytecode as bc;

    /// Three pulls with a loop each and a top level with none.
    const SCRIPT: &str = "pull one(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 7\n  }\n  snuff t + xs[0]\n}\npull two(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 5\n  }\n  snuff t + xs[0]\n}\npull three(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 3\n  }\n  snuff t + xs[0]\n}\nexhale one([1], 9) + two([1], 9) + three([1], 9)\n";

    fn parsed() -> (BcModule, Profile) {
        let program = cigscript::syntax::parse(SCRIPT).expect("the script parses");
        let level = cigscript::lower::DEFAULT_LEVEL;
        let lowered =
            cigscript::lower::lowered_with_cir(&program, "", level).expect("the script lowers");
        let hash = bc::module_hash(&lowered.bytes).expect("the module's hash");
        let module = bc::parse_module(&lowered.bytes).expect("a module");
        (module, Profile::new(hash, 16_381, 256, 4))
    }

    fn host() -> For {
        Arch::host().unwrap_or(Arch::X86_64).into()
    }

    fn funcs(bodies: &Bodies) -> Vec<u32> {
        bodies.bodies.iter().map(|body| body.func).collect()
    }

    #[test]
    fn a_body_put_in_lies_where_it_would_if_it_had_never_been_left_out() {
        let (module, profile) = parsed();
        let unasked = Unasked::of(&module, (host(), Mode::Promoted), &profile, Entries::NONE);
        let align = unasked.align().expect("the back end is there");
        let every = body::bodies_from(&module, Rule::Every, host(), Mode::Promoted, Some(&profile))
            .expect("bodies");
        assert_eq!(funcs(&every), [0, 1, 2, 3]);
        let only = |kept: &[u32]| {
            let kept: BTreeSet<u32> = kept.iter().copied().collect();
            every.clone().only(&kept, |_| "left out".to_string())
        };
        // Each body that was left out, put in again: the code, the rows and
        // the report are those of bodies it was never taken from.
        for gone in [0u32, 1, 2, 3] {
            let rest: Vec<u32> = (0..4).filter(|func| *func != gone).collect();
            let mut bodies = only(&rest);
            assert_eq!(funcs(&bodies), rest);
            let whole = only(&[0, 1, 2, 3]);
            let bytes = put_in(&mut bodies, &every, gone, align);
            let said = whole.report.iter().find(|o| o.func == gone);
            assert_eq!(bytes, said.map(|o| o.code_bytes), "{gone}");
            assert_eq!(bodies.code, whole.code, "{gone}");
            assert_eq!(bodies.bodies, whole.bodies, "{gone}");
            assert_eq!(bodies.report, whole.report, "{gone}");
            // A second time there is nothing to put in.
            let once = (bodies.code.clone(), bodies.bodies.clone());
            assert_eq!(put_in(&mut bodies, &every, gone, align), None);
            assert_eq!((bodies.code, bodies.bodies), once);
        }
        // What `from` has no body for changes nothing.
        let mut bodies = only(&[1]);
        let was = (
            bodies.code.clone(),
            bodies.bodies.clone(),
            bodies.report.clone(),
        );
        assert_eq!(put_in(&mut bodies, &only(&[1, 3]), 2, align), None);
        assert_eq!(put_in(&mut bodies, &every, 9, align), None);
        assert_eq!((bodies.code, bodies.bodies, bodies.report), was);
    }

    #[test]
    fn a_function_no_rule_asked_for_gets_the_plans_body_or_everys() {
        let (module, profile) = parsed();
        let mut unasked = Unasked::of(&module, (host(), Mode::Promoted), &profile, Entries::NONE);
        let mut bodies = Bodies::none(host().arch);
        // The plan has a body for a function with a loop, and none for a
        // top level without one.
        assert!(matches!(unasked.hold(&mut bodies, 2), Ok(Came::ByThePlan(bytes)) if bytes > 0));
        assert!(matches!(unasked.hold(&mut bodies, 0), Ok(Came::AsEvery(bytes)) if bytes > 0));
        assert_eq!(funcs(&bodies), [0, 2]);
        // One it holds already is not made again, and one the module has
        // not is none.
        assert_eq!(unasked.hold(&mut bodies, 2).ok(), Some(Came::Had));
        let none = unasked.hold(&mut bodies, 9).ok();
        assert!(matches!(none, Some(Came::None(_))), "{none:?}");
        assert_eq!(funcs(&bodies), [0, 2]);
    }

    #[test]
    fn only_an_answer_of_yes_is_read_and_a_model_gives_every_other_answer() {
        let (_, mut profile) = parsed();
        let stages = [
            Tried::Never,
            Tried::Unanswered(1),
            Tried::Unanswered(2),
            Tried::Unanswered(3),
            Tried::No,
            Tried::Yes,
            Tried::Yes,
        ];
        for (index, tried) in stages.into_iter().enumerate() {
            profile.functions.push(Function {
                tried,
                ..Function::new(index as u32, Bucket::Samples(3))
            });
        }
        let faster = found_faster(&profile);
        assert_eq!(faster.iter().copied().collect::<Vec<u32>>(), [5, 6]);
        // A function a trial found faster stays under every model; any
        // other is weighed, or goes, or stays, as the model says.
        for model in [Model::Counted, Model::None, Model::All] {
            assert_eq!(given(model, &faster, 5), Some(true), "{model:?}");
        }
        assert_eq!(given(Model::Counted, &faster, 4), None);
        assert_eq!(given(Model::None, &faster, 4), Some(false));
        assert_eq!(given(Model::All, &faster, 4), Some(true));
        assert_eq!(Model::default(), Model::Counted);
    }
}
