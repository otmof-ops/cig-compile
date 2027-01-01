// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What a profile says the native code of earlier builds lost, and what
//! a build takes from it (decision 0010, section 5).
//!
//! A run on native code learns which of the compiler's guesses did not
//! hold, and a kept profile hands that on as **marks**
//! ([`cig_native::profile`], format 2): a pc at which a held guess kept
//! leaving (`left`), a resume point the runtime closed (`closed`), and
//! how many builds of the function lost (`lost`). This module reads
//! them for one function and says what the next build is made without.
//! It emits nothing.
//!
//! | the profile says | the build |
//! |---|---|
//! | a `left` at a pc | no register is held on a guess across that pc, and nothing the runs met there is a guess, nor where the same value is read again ([`guess::in_doubt`]) |
//! | a `closed` pc, and its records give a guess in that point's region | the region with no guess |
//! | the same, and no guess there | the region as it is, once more, which takes whatever comes now ("Lean first") |
//! | either of the two, or `lost` is 1 | nothing that the program's text says of the function counts by itself (`Reach::doubts`) |
//! | `lost` is 2 | no guess anywhere in the function, and every closed region is the interpreter's |
//! | `lost` is 3 | no body |
//!
//! Where that leaves the plan with nothing that would run faster as
//! machine code, the plan's own rule gives the function no body
//! ([`crate::plan`]).
//!
//! ## Lean first
//!
//! A function is compiled lean: where runs recorded one kind of thing at a
//! site, the body leaves with any other
//! ([`crate::guess::Records::of_runs`]). A `left` ends that where it is, and a
//! `closed` or a `lost` everywhere: the next build has a second version of
//! what follows such a site, for whatever comes. So a closed point is owed
//! that build before its region goes to the interpreter, whatever is
//! recorded there: the records are wider by now and don't say whether the
//! body that lost was lean, and none says that it believed the program's text.
//! One that lost for another reason has one build more to show it, and the
//! second loss takes the region.
//!
//! ## A closed point's region
//!
//! The runtime counts a body's misses against the resume point it was
//! entered at, so a closed point says "the code the body runs from
//! here lost", and not which instruction. The region is read from the
//! bytecode alone ([`region`]): **the innermost loop that holds the
//! pc, whole; and for a pc outside every loop, the code from it to the
//! end of the first loop after it,** or to the function's end where no
//! loop follows. It is not read from the plan: a plan changes with what
//! the marks take, and a region that moved with it could hand back to
//! one build what an earlier one lost.
//!
//! ## "A guess in its region"
//!
//! Asked of the profile's records with no mark read: a register they
//! hold on a guess that is in the region ([`Web::is_in`]), or an
//! operand guess at one of its pcs ([`guess::given`]), or a call written in
//! place there ([`crate::calls`]). A point that
//! closed under a guess is given one build without it. So is one that
//! closed with no guess to drop: the body that lost there may have been
//! lean, or have believed what the program's text says, and that's in
//! doubt from then on (`Reach::doubts`). Behind the second build that
//! lost, the region is the interpreter's.
//!
//! ## Nothing comes back
//!
//! Each row takes something away, and a profile that says more takes
//! at least what one that says less took. The pcs no register is held
//! across, the regions with no guess and the regions that are the
//! interpreter's are each a union over the marks, read from the
//! bytecode's flow; `lost` only rises; and a register that goes takes
//! with it only others ([`guess::held_webs`]). A site's sets only
//! widen too, which gives no guess a region did not have. So for one
//! module **no mark and no wider set brings back a guess, a held
//! register or a region the interpreter has.**
//!
//! One thing is outside that, and is bounded by `lost`: **the plan is asked
//! again of what is left, and may find another body pays,** an outer loop
//! around a region that is now the interpreter's, say. That body is machine
//! code the last build did not have. It is made under every mark the profile
//! holds, so it has no guess, held register or region a mark took, and what
//! the marks took may have been earned by another shape of body.
//!
//! ## A mark is a hint
//!
//! A mark at a pc the function does not have, or that starts no
//! instruction, is nothing. Nothing here is trusted for what the code
//! does: a mark only ever takes a guess or machine code away, and the
//! interpreter is always right.

use std::collections::{BTreeMap, BTreeSet};

use cig_native::profile::{Function, Profile, Seen, LOST_MOST};
use cig_native::tagset::{Lists, TagSet};
use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::Function as BcFunction;
use cigscript::cig_bytecode::opcode::Op;

use crate::flow::Flow;
use crate::guess::{self, Deny, Sites, Web};
use crate::plan;
use crate::types::{self as typed, Types};

/// Where machine code has left, in every function of a program, each place by its function and pc,
/// and what the runs have met at the operations of those functions by now. Somebody had taken
/// something for granted at such a place, and it wasn't so.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Left {
    at: BTreeSet<(u32, u32)>,
    /// An operation's two sets, and a method's receiver as the first.
    met: BTreeMap<(u32, u32), Met>,
    /// The functions whose machine code lost a way in.
    lost: BTreeSet<u32>,
    /// How the lists lay that an instruction looked into, where one of them had memory.
    lay: BTreeMap<(u32, u32), Lists>,
    /// There were runs, and they met something.
    is_of_runs: bool,
    /// The program is compiled once and goes out, and nobody learns from its runs.
    is_shipped: bool,
}

/// The sets of what the runs met on both sides of an operation. Of a method there's the receiver
/// alone.
pub(crate) type Met = (TagSet, TagSet);

impl Left {
    pub(crate) fn of(profile: Option<&Profile>) -> Left {
        let has_any = |of: &Function| !of.sites.is_empty();
        let mut all = Left {
            is_of_runs: profile.is_some_and(|profile| profile.functions.iter().any(has_any)),
            ..Left::default()
        };
        for of in profile.into_iter().flat_map(|profile| &profile.functions) {
            let has_lost = Marks::of(of).has_lost();
            all.lost.extend(has_lost.then_some(of.index));
            let at = of.left.iter().map(|left| (of.index, left.pc));
            all.at.extend(at);
            let met = of.sites.iter().filter_map(|site| {
                let met = met_at(&site.seen)?;
                Some(((of.index, site.pc), met))
            });
            all.met.extend(met);
            let lay = of.sites.iter().filter_map(|site| {
                let (Seen::Operands { lists, .. } | Seen::Method { lists, .. }) = &site.seen else {
                    return None;
                };
                (!lists.is_empty()).then_some(((of.index, site.pc), *lists))
            });
            all.lay.extend(lay);
        }
        all
    }

    /// The program goes out as this build makes it.
    pub(crate) fn is_for_good(&mut self) {
        self.is_shipped = true;
    }

    /// Whether what the runs met is what lists out of data are like in the build. In a program that
    /// goes out they lie as values, and where the profile was made they lay as their items did.
    pub(crate) fn has_the_same_data(&self) -> bool {
        !self.is_shipped
    }

    /// How the lists lay that the instruction at `pc` of `func` looked into. `None` where no run came
    /// by, or with no list that had anything yet.
    pub(crate) fn lay(&self, func: u32, pc: u32) -> Option<Lists> {
        self.lay.get(&(func, pc)).copied()
    }

    /// The profile that this was made of is of no run, if so.
    pub(crate) fn nobody_ran(&mut self, is_so: bool) {
        self.is_of_runs &= !is_so;
    }

    /// Whether this says what `profile` does.
    pub(crate) fn is_of(&self, profile: Option<&Profile>) -> bool {
        let its = Left::of(profile);
        let says = |of: &Left| {
            (
                of.at.clone(),
                of.met.clone(),
                of.lay.clone(),
                of.lost.clone(),
            )
        };
        says(self) == says(&its)
    }

    /// Whether there were runs, so that a place of which no record says anything is one that none
    /// of them came to.
    pub(crate) fn is_of_runs(&self) -> bool {
        self.is_of_runs
    }

    pub(crate) fn is_at(&self, func: u32, pc: u32) -> bool {
        self.at.contains(&(func, pc))
    }

    /// The functions whose machine code lost a way in ([`Marks::has_lost`]).
    pub(crate) fn lost(&self) -> impl Iterator<Item = u32> + '_ {
        self.lost.iter().copied()
    }

    /// What the runs met in register `r` where `d` reads it, an instruction of `func`, whose code
    /// `f` has. `None` where no record says.
    pub(crate) fn met(
        &self,
        func: u32,
        f: &BcFunction,
        d: &DecodedInstr,
        r: u32,
    ) -> Option<TagSet> {
        met_in(f, d, *self.met.get(&(func, d.pc))?, r)
    }
}

/// What a record says of the kinds of what was there, if it says any.
pub(crate) fn met_at(seen: &Seen) -> Option<Met> {
    match seen {
        Seen::Operands { left, right, .. } => Some((*left, *right)),
        Seen::Method { receiver, .. } => Some((*receiver, TagSet::NONE)),
        _ => None,
    }
}

/// What `met`, the record of the instruction `d`, says of its register `r`.
pub(crate) fn met_in(f: &BcFunction, d: &DecodedInstr, met: Met, r: u32) -> Option<TagSet> {
    let (left, right) = match d.op {
        Op::CALLM | Op::CALLM_L => (guess::object_register(d, f), None),
        _ => guess::operand_registers(d),
    };
    let its = [(left, met.0), (right, met.1)];
    let its = its.into_iter().filter(|(of, _)| *of == Some(r));
    let met = its.fold(TagSet::NONE, |all, (_, met)| all.join(met));
    Some(met).filter(|met| *met != TagSet::NONE)
}

/// The losing builds after which a function is compiled with no guess,
/// and every closed region of it is the interpreter's.
const LOST_BARE: u8 = 2;

/// What a profile says the native code of earlier builds of one
/// function lost.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Marks {
    /// The pcs at which a held guess left, a window of leaves or more
    /// in one run. The count is not read: one window is the threshold.
    pub(crate) left: BTreeSet<u32>,
    /// The pcs of the resume points the runtime closed.
    pub(crate) closed: BTreeSet<u32>,
    /// How many builds of the function lost.
    pub(crate) lost: u8,
}

impl Marks {
    /// The marks of one function's record.
    pub(crate) fn of(function: &Function) -> Marks {
        Marks {
            left: function.left.iter().map(|left| left.pc).collect(),
            closed: function.closed.iter().copied().collect(),
            lost: function.lost,
        }
    }

    /// The function's machine code lost a way in, or a build of it did. Something that somebody
    /// took for granted wasn't so, and where that was is no more than a guess: a loop asks for the
    /// kinds of all its registers at once.
    pub(crate) fn has_lost(&self) -> bool {
        self.lost != 0 || !self.closed.is_empty()
    }

    /// Three builds lost: the function gets no body.
    pub(crate) fn no_body(&self) -> bool {
        self.lost >= LOST_MOST
    }

    /// Two builds lost: no guess anywhere in the function.
    fn bare(&self) -> bool {
        self.lost >= LOST_BARE
    }

    /// The marks at pcs that start an instruction of the function: the
    /// rest are nothing.
    fn within(&self, flow: &Flow) -> Marks {
        let starts = |pc: &u32| flow.pcs.binary_search(pc).is_ok();
        Marks {
            left: self.left.iter().copied().filter(starts).collect(),
            closed: self.closed.iter().copied().filter(starts).collect(),
            lost: self.lost,
        }
    }
}

/// The region of the resume point at `pc`: the pcs `from..to` (the
/// module's doc, "A closed point's region"). `spans` are the function's
/// loops, an outer loop before the loops inside it
/// ([`plan::loop_spans`]), and `end` is its length in words.
pub(crate) fn region(spans: &[(u32, u32)], end: u32, pc: u32) -> (u32, u32) {
    let holds = |(from, to): &&(u32, u32)| (*from..*to).contains(&pc);
    if let Some(innermost) = spans
        .iter()
        .filter(holds)
        .min_by_key(|(from, to)| to - from)
    {
        return *innermost;
    }
    // Outside every loop: the first loop after it, the outermost of
    // those that start there.
    match spans.iter().find(|(from, _)| *from > pc) {
        Some((_, to)) => (pc, *to),
        None => (pc, end),
    }
}

/// One closed point's region, and what the build does with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Region {
    /// The closed resume point.
    pub(crate) closed: u32,
    /// The region's pcs: `from..to`.
    pub(crate) from: u32,
    pub(crate) to: u32,
    /// It is the interpreter's; otherwise it is compiled with no guess.
    pub(crate) interp: bool,
}

/// What one function is built from once its marks are read.
#[derive(Debug, Clone)]
pub(crate) struct Narrowed {
    /// The records an operand guess is compiled from: the profile's,
    /// less every pc a mark takes the guess of.
    pub(crate) sites: Sites,
    /// The registers held on a guess, and the types the pass gives with
    /// them ([`guess::held_webs`]); `None` when no guess is held.
    pub(crate) webs: Vec<Web>,
    pub(crate) types: Option<Types>,
    /// The closed points' regions, by the closed pc.
    pub(crate) regions: Vec<Region>,
    /// The calls at which the callee's own records are believed
    /// ([`guess::believed`]).
    pub(crate) calls: BTreeSet<u32>,
    /// No guess is made anywhere: two builds lost.
    bare: bool,
    /// What the marks took, a clause each: the report's words.
    pub(crate) said: Vec<String>,
}

impl Narrowed {
    /// Whether the instruction at `pc` is the interpreter's by a mark:
    /// it gets no inline form, and no resume point.
    pub(crate) fn interp(&self, pc: u32) -> bool {
        self.regions
            .iter()
            .any(|r| r.interp && (r.from..r.to).contains(&pc))
    }

    /// Whether the call at `pc` may be written in place ([`crate::calls`]).
    /// That is a guess as an operand's is: the values the function meets may
    /// be ones its machine code leaves to the runtime at every call. So none
    /// is in a closed point's region, and none after two lost builds.
    pub(crate) fn in_place(&self, pc: u32) -> bool {
        !self.bare && !self.regions.iter().any(|r| (r.from..r.to).contains(&pc))
    }
}

/// A run of pcs as the report says it, with its verb: `pc 4 is`, or
/// `pcs 4 to 19 are`, the last being the last instruction in it.
fn pcs(flow: &Flow, from: u32, to: u32) -> String {
    let at = flow.pcs.partition_point(|pc| *pc < to);
    let last = flow.pcs[..at].last().copied().unwrap_or(from).max(from);
    match last == from {
        true => format!("pc {from} is"),
        false => format!("pcs {from} to {last} are"),
    }
}

/// Registers as the report says them: `R3`, `R3 and R5`, `R1, R3 and R5`.
fn registers(regs: &BTreeSet<u32>) -> String {
    all_of(regs.iter().map(|r| format!("R{r}")))
}

/// Single pcs as the report says them, with their verb: `pc 5 is`, `pcs 5, 8 and 11 are`.
fn each_pc(pcs: &[u32]) -> String {
    let all = all_of(pcs.iter().map(u32::to_string));
    match pcs.len() {
        1 => format!("pc {all} is"),
        _ => format!("pcs {all} are"),
    }
}

fn all_of(names: impl Iterator<Item = String>) -> String {
    let names: Vec<String> = names.collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// What `f` is built from: `sites` are its records, `marks` what the
/// profile says earlier builds of it lost, and `promoted` says the
/// body holds registers of known type in machine registers
/// ([`crate::Mode::Promoted`]), the one mode that holds any on a
/// guess. With no mark it is the records as they are and the registers
/// [`guess::held_webs`] gives them.
///
/// Not asked for a function whose marks say no body
/// ([`Marks::no_body`]): the caller gives it none.
pub(crate) fn narrowed(
    f: &BcFunction,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    sites: &Sites,
    marks: &Marks,
    promoted: bool,
) -> Narrowed {
    let marks = marks.within(flow);
    let known = !sites.is_empty() || !flow.small.is_empty();
    let held = |sites: &Sites, deny: &Deny| match promoted && known {
        true => guess::held_webs(f, flow, code, sites, deny),
        false => (Vec::new(), None),
    };
    let believed = |deny: &Deny| match promoted {
        true => guess::believed(f, flow, code, deny),
        false => BTreeSet::new(),
    };
    if marks == Marks::default() {
        let (webs, types) = held(sites, &Deny::default());
        return Narrowed {
            sites: sites.clone(),
            webs,
            types,
            regions: Vec::new(),
            calls: believed(&Deny::default()),
            bare: false,
            said: Vec::new(),
        };
    }
    let mut said = Vec::new();
    let bare = marks.bare();
    if bare {
        said.push(format!(
            "{} builds of it lost, so it is compiled with no guess",
            marks.lost
        ));
    }
    let none = Sites::default();
    let records = match bare {
        true => &none,
        false => sites,
    };
    // What the records give with no mark read: what a mark is said to
    // take, and what "a guess in its region" is asked of.
    let mut deny = Deny {
        calls: bare,
        ..Deny::default()
    };
    let (unmarked, unmarked_types) = held(records, &deny);
    let end = f.instrs.len() as u32;
    let spans = plan::loop_spans(code);
    let mut regions = Vec::with_capacity(marks.closed.len());
    if !marks.closed.is_empty() {
        let types = match unmarked_types {
            Some(types) => types,
            None => typed::infer(f, flow),
        };
        let guessed_at = |d: &DecodedInstr| {
            records
                .at(d.pc)
                .is_some_and(|seen| guess::given(d, &types, promoted, seen))
                || (!bare && types.call(d.pc).is_some())
        };
        for closed in &marks.closed {
            let (from, to) = region(&spans, end, *closed);
            let guess = unmarked.iter().any(|web| web.is_in(from, to))
                || code
                    .iter()
                    .flatten()
                    .any(|d| (from..to).contains(&d.pc) && guessed_at(d));
            // With no guess there the body that lost may have been lean, or have believed what the
            // program's text says. This one does neither.
            let interp = bare && !guess;
            let run = pcs(flow, from, to);
            let is = match (interp, guess) {
                (true, _) => "the interpreter's",
                (false, true) => "compiled with no guess",
                (false, false) => "compiled for whatever comes",
            };
            said.push(format!(
                "{run} {is}: the resume point at pc {closed} was closed"
            ));
            regions.push(Region {
                closed: *closed,
                from,
                to,
                interp,
            });
        }
    }
    for pc in &marks.left {
        let regs: BTreeSet<u32> = unmarked
            .iter()
            .filter(|web| web.is_across(*pc))
            .map(|web| web.reg)
            .collect();
        // A mark no held register is across took nothing.
        if !regs.is_empty() {
            let verb = match regs.len() {
                1 => "is",
                _ => "are",
            };
            said.push(format!(
                "{} {verb} held on no guess: a guess left at pc {pc}",
                registers(&regs)
            ));
        }
        // What runs met there was a guess of its own, whoever has the value.
        if records.at(*pc).is_some() {
            said.push(format!(
                "pc {pc} is compiled with no guess: a guess left there"
            ));
        }
    }
    let doubted = guess::in_doubt(f, flow, code, &marks.left);
    let others = { doubted.iter() }.filter(|pc| !marks.left.contains(*pc));
    let others: Vec<u32> = others
        .filter(|pc| records.at(**pc).is_some())
        .copied()
        .collect();
    if !others.is_empty() {
        said.push(format!(
            "{} compiled with no guess: what is read there comes from where a guess left",
            each_pc(&others)
        ));
    }
    deny.across.clone_from(&marks.left);
    deny.within = regions.iter().map(|r| (r.from, r.to)).collect();
    let in_a_region = |pc: u32| regions.iter().any(|r| (r.from..r.to).contains(&pc));
    let barred = |pc: u32| doubted.contains(&pc) || in_a_region(pc);
    let sites = records.without(barred);
    // No register is held on what such a site saw of it either, nor for want of that.
    let place = |web: &Web| (web.reg, web.defs.clone());
    deny.but = Some(unmarked.iter().map(place).collect());
    let (webs, types) = held(&sites, &deny);
    Narrowed {
        sites,
        webs,
        types,
        calls: believed(&deny),
        bare,
        regions,
        said,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed point's region is the innermost loop that holds it,
    /// whole; outside every loop, the code from it through the first
    /// loop after it, or to the function's end.
    #[test]
    fn a_closed_points_region_is_read_from_the_loops() {
        // An outer loop 4..40 around 10..20 and 24..30, then one at
        // 50..60; the function ends at 70.
        let spans = [(4, 40), (10, 20), (24, 30), (50, 60)];
        for (pc, want) in [
            (10, (10, 20)),
            (19, (10, 20)),
            (4, (4, 40)),
            (20, (4, 40)),
            (39, (4, 40)),
            (0, (0, 40)),
            (3, (3, 40)),
            (40, (40, 60)),
            (55, (50, 60)),
            (60, (60, 70)),
            (69, (69, 70)),
        ] {
            assert_eq!(region(&spans, 70, pc), want, "pc {pc}");
        }
        assert_eq!(region(&[], 9, 3), (3, 9));
    }

    #[test]
    fn registers_are_said_as_a_list() {
        let of = |regs: &[u32]| registers(&regs.iter().copied().collect());
        assert_eq!(of(&[3]), "R3");
        assert_eq!(of(&[5, 3]), "R3 and R5");
        assert_eq!(of(&[1, 3, 5]), "R1, R3 and R5");
    }
}
