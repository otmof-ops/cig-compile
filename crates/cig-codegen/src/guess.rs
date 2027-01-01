// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Guesses from a profile: which operand guess a record gives a site,
//! and which registers a function holds on a guess (decision 0010,
//! sections 1 and 2).
//!
//! A profile ([`cig_native::profile`]) says what earlier runs of the
//! module saw at a pc. For an arithmetic, comparison or index
//! instruction that is one set of tags an operand. This module reads
//! those records and answers one question for the emitter
//! ([`crate::body`]): does this site get a guess, and of which tags?
//! It emits nothing.
//!
//! ## The cap
//!
//! A site gets a guess only where **each set of its record holds
//! exactly one tag** and the generator has an inline form for the pair
//! those tags make. A site with no record, a set of two tags, a pair
//! with no inline form (two strings at a `+`, a map at an index), and a
//! pc whose record is a field's, a call's or a method's get none: the
//! emitter compiles there what it compiles with no profile.
//!
//! ## What the generator already knows stands
//!
//! An operand whose type the type pass proved, and a constant, is
//! **known**: its tag is the generator's own and the record's set for
//! it is not read past the cap. Only an operand that is in the frame
//! is guessed. So a record that says otherwise of a proven operand
//! changes nothing about it, and a site none of whose operands is in
//! the frame has nothing to guess.
//!
//! ## Held guesses
//!
//! A register the type pass has as "anything" can be held in a machine
//! register on the type the profile saw it read as ([`webs`]). The unit
//! is a **web**: the definitions of one register (an instruction that
//! writes it, or the call, for what the frame holds at pc 0) that reach
//! a common read. The lowering uses one register for values of other
//! types in other statements, and a web keeps those apart. Two
//! definitions are of one web where they meet at a pc the register is
//! still read from; where it is dead they are not joined.
//!
//! The cap is the operand guess's, on **the join of the sets of every
//! site that reads the web**: exactly one tag, and one a machine
//! register holds (an int, a float, a bool). A method's record joins its
//! receiver's set. A field's record and a call's hold no set, and what
//! they read (a map, a callee) is never one of the three: their web is
//! never held. A `callf` reads no callee (the instruction names it), so
//! its record is of no web. **A `mov` reads for whoever reads its copy**: what
//! they saw joins the set of the web it copies, through as many as lie one
//! behind another. A read with no record (an argument, a `ret`, a site no run
//! reached) takes any value and joins nothing.
//!
//! And a web is held only where **each of its definitions that is
//! guarded reaches a recorded read on every way** ([`held_webs`]): a
//! record is of what its site read, and says nothing of a value a test
//! sent past the site.
//!
//! No web is held in a function with a `try` or a burn, and none of a
//! register that carries a captured cell. A web the type pass proves a
//! type of keeps the proof ([`crate::types::infer_with`] takes a guess
//! only where it has "anything").
//!
//! ## A profile is a hint
//!
//! Nothing here is trusted for what the code does: every guess the
//! emitter compiles is behind a test of the tag, and a profile of
//! another module or one that says what no run saw costs calls of the
//! runtime and nothing else. This module reads a [`Profile`] as plain
//! data and allocates no more than the profile holds.

use std::collections::{BTreeMap, BTreeSet};

use cig_native::profile::{Function, Profile, Seen};
use cig_native::tagset::TagSet;
use cig_native::value;
use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::module::{Constant, Function as BcFunction, Module as BcModule};
use cigscript::cig_bytecode::opcode::Op;

use crate::calls::Smalls;
use crate::flow::{self, Flow};
use crate::live::{self, Live};
use crate::marks::{self, Marks, Met};
use crate::plan::Told;
use crate::splice::Place;
use crate::types::{self as typed, Seeds, Ty};

/// A profile's function records.
pub(crate) struct Records<'a> {
    /// By the function's index in the module.
    by_index: BTreeMap<u32, &'a Function>,
    /// By the function's index: the pcs of the sites that a body takes at their word
    /// ([`Records::of_runs`]).
    sure: BTreeMap<u32, BTreeSet<u32>>,
    /// Runs made the profile, so there's a next build, which reads what this one loses.
    is_of_runs: bool,
}

impl<'a> Records<'a> {
    /// The records of `profile`; none without one. Of two records of
    /// one index (the profile's reader gives no such profile) the first
    /// is read.
    pub(crate) fn of(profile: Option<&'a Profile>) -> Records<'a> {
        let mut by_index = BTreeMap::new();
        for function in profile.into_iter().flat_map(|p| &p.functions) {
            by_index.entry(function.index).or_insert(function);
        }
        Records {
            by_index,
            sure: BTreeMap::new(),
            is_of_runs: false,
        }
    }

    /// The same, where runs of `functions` made the profile. A body takes at its word a site that
    /// met one kind of thing: it goes on with that, and leaves with any other, where it would
    /// have a second version of what follows otherwise ([`Sites::is_sure`]).
    ///
    /// - **One kind** is one on each side of an operation, one for the receiver of a method, and
    ///   for a field maps of one shape that have it. A write that adds the field does so in every
    ///   turn.
    /// - **A guess that left says where:** at the instruction, or behind it with what that gave.
    ///   The next build takes whatever comes there, and what the runs met elsewhere.
    /// - **A function that lost a way into its machine code** has none any more. Its next build
    ///   takes whatever comes everywhere, for as long as the profile has that mark.
    ///
    /// A profile of declared types says nothing of what a run met.
    pub(crate) fn of_runs(mut self, functions: &[&BcFunction]) -> Records<'a> {
        self.is_of_runs = !self.by_index.is_empty();
        let is_one = |set: &TagSet| set.len() == 1;
        for (index, function) in &self.by_index {
            let Some(f) = functions.get(*index as usize) else {
                continue;
            };
            let marks = Marks::of(function);
            if marks.has_lost() {
                continue;
            }
            let at = |pc: u32| cigscript::cig_bytecode::decode(&f.instrs, pc).ok();
            let left = |pc: u32| {
                let next = at(pc).map(|d| d.pc + d.width);
                marks.left.contains(&pc) || next.is_some_and(|next| marks.left.contains(&next))
            };
            let has = |pc: u32, keys: &[String]| {
                let Some(d) = at(pc) else {
                    return false;
                };
                let name = match d.op {
                    Op::GETFIELD => d.c,
                    Op::SETFIELD => d.b_u,
                    _ => return false,
                };
                let name = f.constants.get(name as usize);
                matches!(name, Some(Constant::Str(name)) if keys.contains(name))
            };
            let sure = function.sites.iter().filter(|site| match &site.seen {
                // The other operand is a constant where only one was looked at.
                Seen::Operands { left, right, .. } => {
                    let is_asked = at(site.pc).is_some_and(|d| operand_registers(&d).0.is_some());
                    is_asked && left.len() <= 1 && right.len() <= 1
                }
                Seen::Method { receiver, .. } => {
                    let is_method = |d: DecodedInstr| matches!(d.op, Op::CALLM | Op::CALLM_L);
                    at(site.pc).is_some_and(is_method) && is_one(receiver)
                }
                Seen::Field { shapes, more } => {
                    matches!(&shapes[..], [keys] if !more && has(site.pc, keys))
                }
                Seen::Call { .. } => false,
            });
            let sure = sure.map(|site| site.pc).filter(|pc| !left(*pc));
            self.sure.insert(*index, sure.collect());
        }
        self
    }

    /// What the profile says the native code of earlier builds of
    /// function `func` lost ([`Marks`]); nothing with no record.
    pub(crate) fn marks(&self, func: u32) -> Marks {
        self.by_index
            .get(&func)
            .map_or_else(Marks::default, |f| Marks::of(f))
    }

    /// The calls through a value whose every callee is in the profile, each by
    /// its function and its pc there. One that called more functions than a
    /// record holds is not among them: any of those may be the next.
    pub(crate) fn callees(&self) -> impl Iterator<Item = (Place, Vec<u32>)> + '_ {
        let sites = self.by_index.iter().flat_map(|(func, f)| {
            let sites = f.sites.iter();
            sites.map(move |site| ((*func, site.pc), &site.seen))
        });
        sites.filter_map(|(place, seen)| match seen {
            Seen::Call {
                callees,
                more: false,
            } => Some((place, callees.clone())),
            _ => None,
        })
    }

    /// Where machine code of `func` has left, with what the runs met there.
    fn left(&self, func: u32) -> BTreeMap<u32, Option<Met>> {
        let Some(of) = self.by_index.get(&func) else {
            return BTreeMap::new();
        };
        let met = |pc: u32| {
            let mut sites = of.sites.iter().filter(|site| site.pc == pc);
            sites.find_map(|site| marks::met_at(&site.seen))
        };
        of.left.iter().map(|left| (left.pc, met(left.pc))).collect()
    }

    /// The records of a function that takes each of its instructions' from the function that one is of
    /// ([`Sites::take`]): none yet. What's true of all of them, whose records they are, is said here.
    pub(crate) fn none(&self) -> Sites {
        Sites {
            is_of_runs: self.is_of_runs,
            ..Sites::default()
        }
    }

    /// The operand sites of function `func`, and what its other
    /// records say of the value each reads.
    pub(crate) fn sites(&self, func: u32) -> Sites {
        let mut sites = Sites {
            sure: self.sure.get(&func).cloned().unwrap_or_default(),
            left: self.left(func),
            ..self.none()
        };
        let own = self.by_index.get(&func).into_iter();
        for site in own.flat_map(|f| &f.sites) {
            match &site.seen {
                Seen::Operands { left, right, .. } => {
                    sites.operands.entry(site.pc).or_insert((*left, *right));
                }
                // A field's, a call's and a method's record are no
                // operand record: the pc gets no operand guess
                // (decision 0010, section 2). They still say what was
                // read there.
                Seen::Method { receiver, .. } => {
                    sites.objects.entry(site.pc).or_insert(Some(*receiver));
                }
                Seen::Field { shapes, more } => {
                    sites.objects.entry(site.pc).or_insert(None);
                    let several = *more || shapes.len() > 1;
                    sites.fields.entry(site.pc).or_insert(several);
                }
                Seen::Call { .. } => {
                    sites.objects.entry(site.pc).or_insert(None);
                }
            }
        }
        sites
    }
}

/// What a profile says of one function's sites. Empty for a function
/// with no record, and with no profile.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Sites {
    /// An operand site's two sets, by pc.
    operands: BTreeMap<u32, (TagSet, TagSet)>,
    /// By the pc of a method call, a field instruction and a call: the
    /// set of the receiver, or `None` for a map and a callee, of which
    /// no set is recorded and neither is ever held.
    objects: BTreeMap<u32, Option<TagSet>>,
    /// By the pc of a field instruction: whether its maps had more than one
    /// shape.
    fields: BTreeMap<u32, bool>,
    /// The pcs of those that a body takes at their word ([`Records::of_runs`]).
    sure: BTreeSet<u32>,
    /// Where machine code has left, since somebody took something for granted there, and what
    /// the runs met there by now, if a record says it.
    left: BTreeMap<u32, Option<Met>>,
    /// Runs made them, and what this build loses the next one reads.
    is_of_runs: bool,
}

impl Sites {
    /// The record of the instruction at `pc`: its left set and its
    /// right set.
    pub(crate) fn at(&self, pc: u32) -> Option<(TagSet, TagSet)> {
        self.operands.get(&pc).copied()
    }

    /// The set of the receiver of the method call at `pc`; `None`
    /// with no record there, and for a field's and a call's.
    pub(crate) fn receiver(&self, pc: u32) -> Option<TagSet> {
        self.objects.get(&pc).copied().flatten()
    }

    /// Whether the field instruction at `pc` met maps of more than one shape:
    /// `None` with no record there.
    pub(crate) fn several_shapes(&self, pc: u32) -> Option<bool> {
        self.fields.get(&pc).copied()
    }

    /// Whether runs met one kind of thing at `pc`, so that a body leaves with any other.
    pub(crate) fn is_sure(&self, pc: u32) -> bool {
        self.sure.contains(&pc)
    }

    /// Whether a body that leaves for something rare is to say so, as at a guess that failed. The
    /// next build has code for it then, where the mark is. Where there is no next one, since the
    /// program is compiled once, the loop would only lose its machine code for it.
    pub(crate) fn has_a_next(&self) -> bool {
        self.is_of_runs
    }

    /// Whether machine code has left at `pc`: what was believed there wasn't so.
    pub(crate) fn is_left(&self, pc: u32) -> bool {
        self.left.contains_key(&pc)
    }

    /// Whether a record says what runs met at `pc`: some run has come by.
    pub(crate) fn has_met(&self, pc: u32) -> bool {
        self.at(pc).is_some() || self.met_where_left(pc).is_some()
    }

    /// What the runs met at `pc`, where machine code has left. The build has no guess of it any
    /// more, and still it says what may come.
    pub(crate) fn met_where_left(&self, pc: u32) -> Option<Met> {
        self.left.get(&pc).copied().flatten()
    }

    /// Whether a run recorded an operation, a method or a field in the pcs `from..to`.
    pub(crate) fn has_any(&self, from: u32, to: u32) -> bool {
        self.operands.range(from..to).next().is_some()
            || self.objects.range(from..to).next().is_some()
            || self.fields.range(from..to).next().is_some()
    }

    /// The body holds what runs met, and none of them came by the pcs `from..to` while somebody
    /// watched: it's cold there, or a guess has failed there and its record is gone.
    pub(crate) fn is_passed_by(&self, from: u32, to: u32) -> bool {
        !self.sure.is_empty() && !self.has_any(from, to)
    }

    /// No record of any kind.
    pub(crate) fn is_empty(&self) -> bool {
        self.operands.is_empty() && self.objects.is_empty()
    }

    /// Take the records `of` has at `from` for this function's instruction at
    /// `pc`: it is that function's, written here ([`crate::splice`]).
    pub(crate) fn take(&mut self, pc: u32, of: &Sites, from: u32) {
        if let Some(seen) = of.operands.get(&from) {
            self.operands.insert(pc, *seen);
        }
        if let Some(receiver) = of.objects.get(&from) {
            self.objects.insert(pc, *receiver);
        }
        if let Some(several) = of.fields.get(&from) {
            self.fields.insert(pc, *several);
        }
        if of.is_sure(from) {
            self.sure.insert(pc);
        }
        if let Some(met) = of.left.get(&from) {
            self.left.insert(pc, *met);
        }
    }

    /// The same records, less the operand record of every pc `barred`
    /// says: no operand guess is compiled there, and nothing is taken at
    /// its word, whichever function it's of. A method's, a field's and a
    /// call's record give no guess anyway, and stay.
    pub(crate) fn without(&self, barred: impl Fn(u32) -> bool) -> Sites {
        let mut sites = self.clone();
        sites.operands.retain(|pc, _| !barred(*pc));
        sites.sure.retain(|pc| !barred(*pc));
        sites
    }
}

/// The one tag of a set that holds exactly one.
fn one(set: TagSet) -> Option<u8> {
    (set.len() == 1).then(|| set.bits().trailing_zeros() as u8)
}

fn number(tag: u8) -> bool {
    tag == value::INT || tag == value::FLOAT
}

/// The guess of an instruction of two operands (`+ - * / %`, a
/// comparison, a comparison that jumps): the tag of each operand, or
/// `None` when the site gets no guess.
///
/// `known` is what the generator knows of each operand without the
/// profile: its tag when the type pass proved it or it is a constant,
/// `None` when it is in the frame. `same` says both operands are one
/// register. `seen` is the site's record.
///
/// - Each set of the record holds exactly one tag.
/// - A known operand's tag is the generator's, not the record's.
/// - An operand is in the frame: two for an equality, since with one
///   side known the form compiled with no profile covers every tag of
///   the other and has no miss to move.
/// - One register has one tag: a record that says two of it guesses
///   nothing.
/// - The generator has an inline form for the pair: two numbers for
///   `+ - * /` and an ordering, two ints for `%`, and any two of null,
///   a bool, an int and a float for an equality.
pub(crate) fn pair(
    op: Op,
    known: (Option<u8>, Option<u8>),
    same: bool,
    seen: (TagSet, TagSet),
) -> Option<(u8, u8)> {
    let (left, right) = (one(seen.0)?, one(seen.1)?);
    let (left, right) = (known.0.unwrap_or(left), known.1.unwrap_or(right));
    let in_frame = usize::from(known.0.is_none()) + usize::from(known.1.is_none());
    if same && left != right {
        return None;
    }
    let has_form = match op {
        Op::ADD
        | Op::SUB
        | Op::MUL
        | Op::DIV
        | Op::ADDK
        | Op::SUBK
        | Op::MULK
        | Op::DIVK
        | Op::LT
        | Op::LE
        | Op::LTK
        | Op::LEK
        | Op::LTJ
        | Op::LEJ => in_frame >= 1 && number(left) && number(right),
        // A float's remainder is the interpreter's.
        Op::MOD | Op::MODK => in_frame >= 1 && left == value::INT && right == value::INT,
        Op::EQ | Op::EQK | Op::EQJ | Op::NEJ => {
            in_frame == 2 && left < value::OWNS && right < value::OWNS
        }
        _ => false,
    };
    has_form.then_some((left, right))
}

/// What the record of the instruction `d` tells the plan of its
/// operands, where the instruction's inline form covers none of them
/// ([`Told`]): two strings at an equality, an ordering or a `+`, two
/// lists at a `+`, a map and a string at an index, a map as a
/// method's receiver. Each set of the record holds exactly one tag,
/// as for a guess: a site that saw two tells nothing, and neither does
/// one with no record. No guess comes of it and no code changes: the
/// plan weighs the site as what it is told to be.
pub(crate) fn told(d: &DecodedInstr, sites: &Sites) -> Option<Told> {
    let pair = || {
        let (left, right) = sites.at(d.pc)?;
        Some((one(left)?, one(right)?))
    };
    match d.op {
        Op::EQ | Op::EQJ | Op::NEJ => (pair()? == (value::STR, value::STR)).then_some(Told::StrEq),
        Op::LT | Op::LE | Op::LTJ | Op::LEJ => {
            (pair()? == (value::STR, value::STR)).then_some(Told::StrOrd)
        }
        Op::ADD => match pair()? {
            (value::STR, value::STR) => Some(Told::StrAdd),
            (value::LIST, value::LIST) => Some(Told::ListAdd),
            _ => None,
        },
        // The left set is the object's and the right the index's, for
        // a read and a write alike.
        Op::GETINDEX => (pair()? == (value::MAP, value::STR)).then_some(Told::KeyGet),
        Op::SETINDEX => (pair()? == (value::MAP, value::STR)).then_some(Told::KeySet),
        Op::CALLM | Op::CALLM_L => {
            (one(sites.receiver(d.pc)?)? == value::MAP).then_some(Told::MapMethod)
        }
        _ => None,
    }
}

/// What the program's own text says of an instruction's operands ([`written`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Written {
    /// What it tells of both.
    pub(crate) told: Told,
    /// Which constant the first and the second are, where they are one.
    pub(crate) is: [Option<u32>; 2],
}

/// What the program's own text tells of operands that no record does, by the pc
/// of the instruction ([`told`]): one that takes a string written in the program
/// is taken to have two of them, or a map and its key. The string is looked for
/// in the instructions before it that always run first.
pub(crate) fn written(
    f: &BcFunction,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
) -> BTreeMap<u32, Written> {
    let text = |k: u32| match f.constants.get(k as usize) {
        Some(Constant::Str(text)) => Some(text.as_str()),
        _ => None,
    };
    let is_text = |k: u32| text(k).is_some();
    let order = |is: [Option<u32>; 2]| {
        let told = is
            .iter()
            .flatten()
            .filter_map(|k| text(*k))
            .map(Told::order);
        let mut a_byte = told.filter(|told| *told == Told::StrByte);
        (a_byte.next().unwrap_or(Told::StrOrd), is)
    };
    // Which registers hold which constant.
    let mut texts: BTreeMap<u32, u32> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for d in code.iter().flatten() {
        if flow.leaders.binary_search(&d.pc).is_ok() {
            texts.clear();
        }
        let is = |r: u32| texts.get(&r).copied();
        let (told, is) = match d.op {
            Op::EQ => (Told::StrEq, [is(d.b_u), is(d.c)]),
            Op::EQK => (Told::StrEq, [None, Some(d.c).filter(|k| is_text(*k))]),
            Op::EQJ | Op::NEJ => (Told::StrEq, [is(d.a), is(d.b_u)]),
            Op::LT | Op::LE => order([is(d.b_u), is(d.c)]),
            Op::LTJ | Op::LEJ => order([is(d.a), is(d.b_u)]),
            Op::ADD => (Told::StrAdd, [is(d.b_u), is(d.c)]),
            Op::GETINDEX => (Told::KeyGet, [None, is(d.c)]),
            Op::SETINDEX => (Told::KeySet, [None, is(d.b_u)]),
            _ => (Told::StrEq, [None, None]),
        };
        if is != [None, None] {
            out.insert(d.pc, Written { told, is });
        }
        let gives = match d.op {
            Op::LOADK => Some(d.b_u).filter(|k| is_text(*k)),
            Op::MOV => texts.get(&d.b_u).copied(),
            _ => None,
        };
        for (r, _) in typed::writes(d).regs {
            texts.remove(&r);
        }
        texts.extend(gives.map(|k| (d.a, k)));
    }
    out
}

/// The guess of a negation: the operand's tag, an int's or a float's,
/// or `None`. The operand is in the frame (`known` is `None`), the
/// record's left set holds exactly one tag, and its right set is empty,
/// as a negation's is.
pub(crate) fn negated(known: Option<u8>, seen: (TagSet, TagSet)) -> Option<u8> {
    if known.is_some() || !seen.1.is_empty() {
        return None;
    }
    one(seen.0).filter(|tag| number(*tag))
}

/// Whether an index instruction (`xs[i]` read or written) gets a
/// guess: its record is one list and one int, the one pair the
/// generator has an inline form for. `index` is what the generator
/// knows of the index operand; one it knows to be no int has no form.
/// The object is always in the frame. `same` says the object and the
/// index are one register, which holds one value and so is never a
/// list and an int at once: no guess there could hold.
pub(crate) fn indexed(index: Option<u8>, same: bool, seen: (TagSet, TagSet)) -> bool {
    !same
        && one(seen.0) == Some(value::LIST)
        && one(seen.1) == Some(value::INT)
        && index.is_none_or(|tag| tag == value::INT)
}

/// Whether the instruction `d` gets an operand guess from the record
/// `seen` where its registers have the types `types` gives them: what
/// the emitter asks ([`pair`], [`negated`], [`indexed`]) with what it
/// knows of each operand, said without emitting anything. `promoted`
/// says the body holds registers of known type in machine registers;
/// in the other modes every register is in the frame, and only a
/// constant is known.
pub(crate) fn given(
    d: &DecodedInstr,
    types: &typed::Types,
    promoted: bool,
    seen: (TagSet, TagSet),
) -> bool {
    let tag = |t: Ty| match t {
        Ty::Null => Some(value::NULL),
        Ty::Bool => Some(value::BOOL),
        Ty::Int => Some(value::INT),
        Ty::Float => Some(value::FLOAT),
        Ty::None | Ty::Any => None,
    };
    let reg = |r: u32| match promoted {
        true => types.before(d.pc).get(r as usize).copied().and_then(tag),
        false => None,
    };
    let two = |x: u32, y: u32| {
        let known = (reg(x), reg(y));
        let same = x == y && known.0.is_none();
        pair(d.op, known, same, seen).is_some()
    };
    match d.op {
        Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD | Op::EQ | Op::LT | Op::LE => {
            two(d.b_u, d.c)
        }
        Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK | Op::EQK | Op::LTK | Op::LEK => {
            match tag(types.konst(d.c)) {
                Some(k) => pair(d.op, (reg(d.b_u), Some(k)), false, seen).is_some(),
                // A constant with no inline form: the instruction has none.
                None => false,
            }
        }
        Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ => two(d.a, d.b_u),
        Op::NEG => negated(reg(d.b_u), seen).is_some(),
        Op::GETINDEX => indexed(reg(d.c), d.b_u == d.c, seen),
        Op::SETINDEX => indexed(reg(d.b_u), d.a == d.b_u, seen),
        _ => false,
    }
}

// ----- held guesses ----------------------------------------------------------

/// The definition "what the call left in the register": a web's
/// definition at pc 0.
const ENTRY: u32 = u32::MAX;
/// No definition reaches, or the register is not read again.
const UNSET: u32 = u32::MAX - 1;

/// Whether a function holds a `try` or a burn: an error and a
/// compensation go to code the type pass does not follow, so nothing in
/// it is held on a guess (decision 0010, section 3) and none of its
/// loops has scratch registers.
pub(crate) fn tries_or_burns(f: &BcFunction, flow: &Flow, code: &[Option<DecodedInstr>]) -> bool {
    let burns = code.iter().flatten().any(|d| {
        matches!(
            d.op,
            Op::BURN_ENTER
                | Op::BURN_OP
                | Op::BURN_LEAVE
                | Op::COMP_ENTER
                | Op::COMP_LEAVE
                | Op::TRY_ENTER
                | Op::TRY_LEAVE
        )
    });
    flow.handlers || burns || !f.regions.is_empty() || f.requires_burn
}

/// The registers an operands record's two sets are of, at the
/// instruction `d`: the left set's and the right set's. `None` for a
/// side that is a constant or that the instruction does not have, and
/// both for an instruction that leaves no operands record.
pub(crate) fn operand_registers(d: &DecodedInstr) -> (Option<u32>, Option<u32>) {
    match d.op {
        Op::ADD
        | Op::SUB
        | Op::MUL
        | Op::DIV
        | Op::MOD
        | Op::POW
        | Op::EQ
        | Op::LT
        | Op::LE
        | Op::GETINDEX => (Some(d.b_u), Some(d.c)),
        Op::ADDK
        | Op::SUBK
        | Op::MULK
        | Op::DIVK
        | Op::MODK
        | Op::POWK
        | Op::EQK
        | Op::LTK
        | Op::LEK
        | Op::NEG => (Some(d.b_u), None),
        Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ | Op::SETINDEX => (Some(d.a), Some(d.b_u)),
        // What a `for` goes over, where it begins and in each turn.
        Op::ITERPREP => (Some(d.a), None),
        Op::ITERNEXT => (Some(d.a + 1), None),
        _ => (None, None),
    }
}

/// The register a method's, a field's and a call's record is of: the
/// receiver, the map, the callee. A `callf`'s record is of no register:
/// its callee is in the instruction, and `R(A)` is only written there,
/// so the record keeps no web from being held. A `callm.l`'s receiver is
/// the first operand of its list, and of no register where that is a
/// constant.
pub(crate) fn object_register(d: &DecodedInstr, f: &BcFunction) -> Option<u32> {
    match d.op {
        Op::GETFIELD => Some(d.b_u),
        Op::SETFIELD | Op::CALLM | Op::CALL | Op::TAILCALL => Some(d.a),
        Op::CALLM_L => typed::operands(d, f).first().and_then(|o| o.reg()),
        Op::CALLF => None,
        _ => None,
    }
}

/// One web a function holds on a guess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Web {
    /// The register.
    pub(crate) reg: u32,
    /// The one tag its readers saw: an int's, a float's or a bool's.
    pub(crate) tag: u8,
    /// The call left the value there: a definition at pc 0.
    pub(crate) entry: bool,
    /// The pcs of the instructions that write it, ascending.
    pub(crate) defs: Vec<u32>,
    /// The operand sites that read it: each one's pc, and whether the
    /// web is the site's right operand. Ascending.
    pub(crate) sites: Vec<(u32, bool)>,
    /// The pcs it is held across: each instruction it reaches with its
    /// value still to be read. Where the body lands at one of them, or
    /// comes to one from the instruction that wrote it, the value is
    /// compared, and that is where a guess leaves. Ascending.
    pub(crate) across: Vec<u32>,
}

impl Web {
    /// Whether the web is held across `pc`.
    pub(crate) fn is_across(&self, pc: u32) -> bool {
        self.across.binary_search(&pc).is_ok()
    }

    /// Whether the web is in the pcs `from..to`: held across one of
    /// them, or written by an instruction there.
    pub(crate) fn is_in(&self, from: u32, to: u32) -> bool {
        let within = |pcs: &[u32]| {
            let at = pcs.partition_point(|pc| *pc < from);
            pcs.get(at).is_some_and(|pc| *pc < to)
        };
        within(&self.across) || within(&self.defs)
    }
}

/// The webs a build holds on no guess, whatever the records say of
/// them: what a profile's marks take ([`crate::marks`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Deny {
    /// No web is held across one of these pcs.
    pub(crate) across: BTreeSet<u32>,
    /// No web is in one of these runs of pcs ([`Web::is_in`]).
    pub(crate) within: Vec<(u32, u32)>,
    /// No guess is taken from the records of what the function calls.
    pub(crate) calls: bool,
    /// No web is held but one of these, by their registers and definitions, if so. Where a
    /// record is gone, what it said may have been why nobody held a register that it was of.
    pub(crate) but: Option<BTreeSet<(u32, Vec<u32>)>>,
}

impl Deny {
    /// Whether `web` is one a build does not hold.
    pub(crate) fn takes(&self, web: &Web) -> bool {
        let is_one = |of: &BTreeSet<_>| of.contains(&(web.reg, web.defs.clone()));
        web.across.iter().any(|pc| self.across.contains(pc))
            || self.within.iter().any(|(from, to)| web.is_in(*from, *to))
            || !self.but.as_ref().is_none_or(is_one)
    }

    /// Whether the call `d` is one at which a build does not believe the
    /// callee's records: what it gives is a guess where the call is and where
    /// the bytecode goes on.
    fn takes_call(&self, d: &DecodedInstr) -> bool {
        self.calls
            || self.across.contains(&(d.pc + d.width))
            || self
                .within
                .iter()
                .any(|(from, to)| (*from..*to).contains(&d.pc))
    }
}

/// The arguments of `d` that the records of the function it calls say the
/// type of, where that is a small one ([`crate::calls`]): each register with
/// the one tag the function reads it as. A call reads its arguments, and the
/// record of what it read is the callee's.
fn arguments<'a>(d: &DecodedInstr, flow: &'a Flow) -> impl Iterator<Item = (u32, TagSet)> + 'a {
    let small = (d.op == Op::CALLF).then(|| flow.small.get(&d.c)).flatten();
    let read_as = small.map_or(&[][..], |small| small.read_as());
    (d.a + 1..)
        .zip(read_as)
        .filter_map(|(reg, set)| Some((reg, (*set)?)))
}

/// Which definition of each register reaches each pc, with the
/// definitions that meet where the register is still read made one.
struct Reaching {
    /// The pcs the rows are of, ascending.
    pcs: Vec<u32>,
    /// One row a pc, one behind the other, a slot a register: a
    /// definition's pc, [`ENTRY`] or [`UNSET`].
    rows: Vec<u32>,
    /// How many registers there are.
    regs: usize,
    /// For a definition `(register, pc)` joined with another: the one
    /// it was joined to. A definition that is not here stands for
    /// itself.
    parent: BTreeMap<(u32, u32), u32>,
}

impl Reaching {
    fn row(&self, i: usize) -> &[u32] {
        &self.rows[i * self.regs..][..self.regs]
    }

    /// The definition that stands for the web of `def` of `reg`.
    fn web(&self, reg: u32, mut def: u32) -> u32 {
        while let Some(up) = self.parent.get(&(reg, def)) {
            def = *up;
        }
        def
    }

    /// The web of `reg` as the instruction at `pc` reads it: `None`
    /// where no definition reaches.
    fn read(&self, pc: u32, reg: u32) -> Option<u32> {
        let i = self.pcs.binary_search(&pc).ok()?;
        let def = self.row(i).get(reg as usize).copied()?;
        (def != UNSET).then(|| self.web(reg, def))
    }

    fn of(flow: &Flow, code: &[Option<DecodedInstr>], live: &Live) -> Reaching {
        let (regs, n) = (flow.reg_count as usize, flow.pcs.len());
        let mut this = Reaching {
            pcs: flow.pcs.clone(),
            rows: vec![UNSET; regs * n],
            regs,
            parent: BTreeMap::new(),
        };
        if n > 0 {
            this.rows[..regs].fill(ENTRY);
        }
        // Each slot is set once, so there comes a time when nobody waits.
        let mut waits = vec![true; n];
        let mut first = 0;
        let mut out = Vec::with_capacity(regs);
        while let Some(i) = (first..n).find(|i| waits[*i]) {
            (waits[i], first) = (false, i);
            let pc = this.pcs[i];
            let Some(d) = code.get(pc as usize).copied().flatten() else {
                continue;
            };
            let above = typed::writes(&d).above;
            for to in flow.succs.get(&pc).into_iter().flatten().copied() {
                let Ok(j) = this.pcs.binary_search(&to) else {
                    continue;
                };
                out.clear();
                out.extend_from_slice(this.row(i));
                for r in typed::written_on(&d, to) {
                    if let Some(slot) = out.get_mut(r as usize) {
                        *slot = pc;
                    }
                }
                // What a call leaves undefined is a definition too: it
                // ends the value that was there.
                if let Some(tail) = above.and_then(|a| out.get_mut(a as usize..)) {
                    tail.fill(pc);
                }
                let alive = live.row(to);
                let is_live = |r: usize| {
                    let word = alive.and_then(|row| row.get(r / 64));
                    word.is_none_or(|word| word & (1 << (r % 64)) != 0)
                };
                let mut changed = false;
                for (r, def) in out.iter().copied().enumerate() {
                    let reg = r as u32;
                    if def == UNSET || !is_live(r) {
                        continue;
                    }
                    let held = this.rows[j * regs + r];
                    if held == UNSET {
                        this.rows[j * regs + r] = def;
                        changed = true;
                        continue;
                    }
                    if held == def {
                        continue;
                    }
                    let (a, b) = (this.web(reg, held), this.web(reg, def));
                    if a != b {
                        // The smaller stands for both: the same webs
                        // whatever order the edges are met in.
                        this.parent.insert((reg, a.max(b)), a.min(b));
                    }
                }
                if changed {
                    waits[j] = true;
                    first = first.min(j);
                }
            }
        }
        this
    }
}

/// The webs of `f` a profile's records give a guess (the module's doc
/// says the rule), by register and then by their first definition.
/// None in a function with a `try` or a burn, and none with no record.
pub(crate) fn webs(
    f: &BcFunction,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    sites: &Sites,
) -> Vec<Web> {
    let read = |d: &DecodedInstr| arguments(d, flow).next().is_some();
    let none = sites.operands.is_empty() && !code.iter().flatten().any(read);
    if none || tries_or_burns(f, flow, code) {
        return Vec::new();
    }
    // Read again, way by way: the item a loop takes at each turn is
    // not one value with what its register held before the loop.
    let live = live::live_by_way(f, flow);
    let reaching = Reaching::of(flow, code, &live);
    // What each web's readers saw: the join of their sets, whether a
    // field or a call read it, and the operand sites.
    struct Read {
        set: TagSet,
        never: bool,
        sites: Vec<(u32, bool)>,
    }
    let mut read: BTreeMap<(u32, u32), Read> = BTreeMap::new();
    let mut note = |pc: u32, reg: u32, set: Option<TagSet>, site: Option<bool>| {
        let Some(web) = reaching.read(pc, reg) else {
            return;
        };
        let entry = read.entry((reg, web)).or_insert(Read {
            set: TagSet::NONE,
            never: false,
            sites: Vec::new(),
        });
        match set {
            Some(set) => entry.set = entry.set.join(set),
            None => entry.never = true,
        }
        if let Some(right) = site {
            entry.sites.push((pc, right));
        }
    };
    for d in code.iter().flatten() {
        if let Some((left, right)) = sites.at(d.pc) {
            let (l, r) = operand_registers(d);
            if let Some(reg) = l {
                note(d.pc, reg, Some(left), Some(false));
            }
            if let Some(reg) = r {
                note(d.pc, reg, Some(right), Some(true));
            }
        }
        if let (Some(seen), Some(reg)) = (sites.objects.get(&d.pc), object_register(d, f)) {
            note(d.pc, reg, *seen, None);
        }
        for (reg, set) in arguments(d, flow) {
            note(d.pc, reg, Some(set), None);
        }
    }
    // What is copied is read by who reads the copy. One copy may be of
    // another, so until nothing new is known.
    let copies: Vec<&DecodedInstr> = code.iter().flatten().filter(|d| d.op == Op::MOV).collect();
    loop {
        let mut more = false;
        for d in &copies {
            let to = (d.a, reaching.web(d.a, d.pc));
            let of = reaching.read(d.pc, d.b_u).map(|web| (d.b_u, web));
            let (Some(of), Some((set, never))) = (of, read.get(&to).map(|r| (r.set, r.never)))
            else {
                continue;
            };
            let entry = read.entry(of).or_insert(Read {
                set: TagSet::NONE,
                never: false,
                sites: Vec::new(),
            });
            let known = (entry.set.join(set), entry.never || never);
            more |= known != (entry.set, entry.never);
            (entry.set, entry.never) = known;
        }
        if !more {
            break;
        }
    }
    let mut out: BTreeMap<(u32, u32), Web> = BTreeMap::new();
    for ((reg, web), r) in read {
        let held = one(r.set).filter(|tag| {
            matches!(*tag, value::INT | value::FLOAT | value::BOOL)
                && !r.never
                && !flow.cells.contains(&reg)
        });
        if let Some(tag) = held {
            out.insert(
                (reg, web),
                Web {
                    reg,
                    tag,
                    entry: false,
                    defs: Vec::new(),
                    sites: r.sites,
                    across: Vec::new(),
                },
            );
        }
    }
    // Each held web's definitions.
    for reg in 0..flow.reg_count {
        if let Some(web) = out.get_mut(&(reg, reaching.web(reg, ENTRY))) {
            web.entry = true;
        }
    }
    for d in code.iter().flatten() {
        for (reg, _) in typed::writes(d).regs {
            if let Some(web) = out.get_mut(&(reg, reaching.web(reg, d.pc))) {
                web.defs.push(d.pc);
            }
        }
    }
    // And the pcs each is held across: a row holds a definition only
    // where the register is read again.
    for (i, pc) in reaching.pcs.iter().enumerate() {
        for (reg, def) in (0u32..).zip(reaching.row(i)) {
            if *def == UNSET {
                continue;
            }
            if let Some(web) = out.get_mut(&(reg, reaching.web(reg, *def))) {
                web.across.push(*pc);
            }
        }
    }
    out.into_values().collect()
}

/// Whether the instruction works something out of its operands, whose kinds say which kind that is.
fn reckons(op: Op) -> bool {
    matches!(
        op,
        Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD | Op::POW | Op::NEG
    ) || matches!(
        op,
        Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK | Op::POWK
    )
}

/// Whether it asks which of its operands is the larger one, or whether they are equal.
fn compares(op: Op) -> bool {
    matches!(op, Op::EQ | Op::LT | Op::LE | Op::EQK | Op::LTK | Op::LEK)
        || matches!(op, Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ)
}

/// Whether it gets a value from somewhere, which has the kind that it's of there.
fn fetches(op: Op) -> bool {
    matches!(op, Op::GETFIELD | Op::GETINDEX | Op::GETUP)
        || matches!(op, Op::CALL | Op::CALLF | Op::CALLM | Op::CALLM_L)
}

/// The pcs at which a build believes no record, where guesses left at `left`
/// ([`crate::marks::Marks::left`]): each of those, and wherever else a value is read that was read
/// there, or one that is worked out of it. What is of another kind there is so here as well, and
/// would leave here next: another run that loses, and another build, for each of them. So is what
/// was fetched there, and by the instruction in front, which leaves behind itself if that is of
/// another kind than whoever reads it has met.
///
/// A value is told by its way through the registers, and what is read from fields of one name, or
/// from one list, is taken to be alike.
pub(crate) fn in_doubt(
    f: &BcFunction,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    left: &BTreeSet<u32>,
) -> BTreeSet<u32> {
    let asks = |op: Op| reckons(op) || compares(op);
    let at = |pc: &u32| code.get(*pc as usize).and_then(Option::as_ref);
    let mut out = left.clone();
    let has_left = |d: &DecodedInstr| left.contains(&d.pc) || left.contains(&(d.pc + d.width));
    let fetched = |d: &&DecodedInstr| fetches(d.op) && has_left(d);
    let has_fetched = code.iter().flatten().any(|d| fetched(&d));
    if !has_fetched && !left.iter().filter_map(at).any(|d| asks(d.op)) {
        return out;
    }
    let live = live::live_by_way(f, flow);
    let reaching = Reaching::of(flow, code, &live);
    let read = |d: &DecodedInstr, reg: u32| Some((reg, reaching.read(d.pc, reg)?));
    let operands = |d: &DecodedInstr| {
        let (left, right) = operand_registers(d);
        let read = [left, right].map(|reg| read(d, reg?));
        read.into_iter().flatten()
    };
    let written = |d: &DecodedInstr| (d.a, reaching.web(d.a, d.pc));
    let name = |k: u32| match f.constants.get(k as usize) {
        Some(Constant::Str(name)) => Some(name.as_str()),
        _ => None,
    };
    let asked = left.iter().filter_map(at).filter(|d| asks(d.op));
    let mut webs: BTreeSet<(u32, u32)> = asked.flat_map(operands).collect();
    webs.extend(code.iter().flatten().filter(fetched).map(written));
    let (mut names, mut lists) = (BTreeSet::new(), BTreeSet::new());
    loop {
        let before = (webs.len(), names.len(), lists.len());
        for d in code.iter().flatten() {
            match d.op {
                Op::MOV => {
                    let both = [Some(written(d)), read(d, d.b_u)];
                    if both.iter().flatten().any(|web| webs.contains(web)) {
                        webs.extend(both.into_iter().flatten());
                    }
                }
                Op::GETFIELD if webs.contains(&written(d)) => names.extend(name(d.c)),
                Op::GETFIELD if name(d.c).is_some_and(|name| names.contains(name)) => {
                    webs.insert(written(d));
                }
                Op::GETINDEX if webs.contains(&written(d)) => lists.extend(read(d, d.b_u)),
                Op::GETINDEX if read(d, d.b_u).is_some_and(|list| lists.contains(&list)) => {
                    webs.insert(written(d));
                }
                op if reckons(op) && operands(d).any(|web| webs.contains(&web)) => {
                    webs.insert(written(d));
                }
                _ => {}
            }
        }
        if before == (webs.len(), names.len(), lists.len()) {
            break;
        }
    }
    let reads = |d: &&DecodedInstr| asks(d.op) && operands(d).any(|web| webs.contains(&web));
    out.extend(code.iter().flatten().filter(reads).map(|d| d.pc));
    out
}

/// For each pc, the registers a recorded read reaches on every way
/// from there before anything writes them: an operand site with a
/// record, or a method call's receiver. One that is copied is reached
/// where its copy is.
///
/// A backward pass to the greatest fixed point over the bytecode's own
/// flow. A register is reached before an instruction that has a record
/// of reading it, and before one that does not write it where it is
/// reached on every way out; a way that writes it, and the function's
/// end, reach nothing. **Two ways are not counted: a loop is taken to
/// turn once it is reached.** They are a counted loop's way past its
/// turns (`forprep`'s jump), and a walk's end met where the walk is
/// come to from before it (`iternext` reached by a forward way). The
/// way out of a loop after its turns is counted like any other, and so
/// is every way of a `while` loop, whose first look this cannot tell
/// from its last.
struct Reached {
    pcs: Vec<u32>,
    /// One row a pc, one behind the other, a slot a register.
    before: Vec<bool>,
    /// How many registers there are.
    regs: usize,
}

impl Reached {
    fn of(f: &BcFunction, flow: &Flow, code: &[Option<DecodedInstr>], sites: &Sites) -> Reached {
        let regs = flow.reg_count as usize;
        let n = flow.pcs.len();
        let mut this = Reached {
            pcs: flow.pcs.clone(),
            before: vec![true; regs * n],
            regs,
        };
        // What each instruction has a record of reading.
        let mut reads = vec![false; regs * n];
        for (i, pc) in flow.pcs.iter().enumerate() {
            let Some(d) = code.get(*pc as usize).copied().flatten() else {
                continue;
            };
            let mut read = |reg: Option<u32>, set: TagSet| {
                let its = &mut reads[i * regs..][..regs];
                if let Some(slot) = reg.and_then(|r| its.get_mut(r as usize)) {
                    *slot |= !set.is_empty();
                }
            };
            if let Some((left, right)) = sites.at(*pc) {
                let (l, r) = operand_registers(&d);
                read(l, left);
                read(r, right);
            }
            if let Some(Some(receiver)) = sites.objects.get(pc) {
                read(object_register(&d, f), *receiver);
            }
            for (reg, set) in arguments(&d, flow) {
                read(Some(reg), set);
            }
        }
        // What is reached behind one way on from an instruction, and before the instruction.
        let (mut way, mut row) = (Vec::with_capacity(regs), Vec::with_capacity(regs));
        loop {
            let mut changed = false;
            for (i, pc) in flow.pcs.iter().enumerate().rev() {
                row.clear();
                if let Some(d) = code.get(*pc as usize).copied().flatten() {
                    for to in flow.succs.get(pc).into_iter().flatten().copied() {
                        // A counted loop's way past its turns.
                        if d.op == Op::FORPREP && flow::target_of(&d) == Some(to) {
                            continue;
                        }
                        this.coming_to(code, *pc, to, &mut way);
                        // A copy is read for what it is of.
                        let copied = d.op == Op::MOV && way.get(d.a as usize) == Some(&true);
                        for r in typed::written_on(&d, to) {
                            if let Some(slot) = way.get_mut(r as usize) {
                                *slot = false;
                            }
                        }
                        if let Some(tail) = typed::writes(&d)
                            .above
                            .and_then(|a| way.get_mut(a as usize..))
                        {
                            tail.fill(false);
                        }
                        if let Some(slot) = way.get_mut(d.b_u as usize).filter(|_| copied) {
                            *slot = true;
                        }
                        match row.is_empty() {
                            true => row.extend_from_slice(&way),
                            false => row.iter_mut().zip(&way).for_each(|(r, w)| *r &= *w),
                        }
                    }
                    // With no way on nothing is reached but what the instruction reads.
                    row.resize(regs, false);
                    let its = &reads[i * regs..][..regs];
                    row.iter_mut().zip(its).for_each(|(r, reads)| *r |= *reads);
                }
                row.resize(regs, false);
                let had = &mut this.before[i * regs..][..regs];
                if row != *had {
                    had.copy_from_slice(&row);
                    changed = true;
                }
            }
            if !changed {
                return this;
            }
        }
    }

    fn row(&self, pc: u32) -> Option<&[bool]> {
        let i = self.pcs.binary_search(&pc).ok()?;
        self.before.get(i * self.regs..)?.get(..self.regs)
    }

    /// What is reached where the bytecode comes to `to` from `from`, put
    /// into `way`: what is reached before `to`, but for a walk come to
    /// from before it, which is taken to find an item.
    fn coming_to(&self, code: &[Option<DecodedInstr>], from: u32, to: u32, way: &mut Vec<bool>) {
        way.clear();
        let Some(before) = self.row(to) else {
            way.resize(self.regs, false);
            return;
        };
        let walk = code
            .get(to as usize)
            .copied()
            .flatten()
            .filter(|d| d.op == Op::ITERNEXT && from < to);
        let found = walk.and_then(|d| Some((d, self.row(to + d.width)?)));
        let Some((d, found)) = found else {
            way.extend_from_slice(before);
            return;
        };
        way.extend_from_slice(found);
        for r in typed::written_on(&d, to + d.width) {
            if let Some(slot) = way.get_mut(r as usize) {
                *slot = false;
            }
        }
    }

    /// Whether a recorded read of `reg` is reached on every way from
    /// the function's first instruction.
    fn at_the_call(&self, reg: u32) -> bool {
        let first = self.before.get(..self.regs);
        let slot = first.and_then(|row| row.get(reg as usize));
        slot.copied().unwrap_or(false)
    }

    /// Whether one is reached on every way on from the instruction at
    /// `pc`, which wrote `reg`, where the bytecode goes on at the next
    /// pc.
    fn after(&self, code: &[Option<DecodedInstr>], pc: u32, reg: u32) -> bool {
        let Some(d) = code.get(pc as usize).copied().flatten() else {
            return false;
        };
        let mut way = Vec::with_capacity(self.regs);
        self.coming_to(code, pc, pc + d.width, &mut way);
        way.get(reg as usize).copied().unwrap_or(false)
    }
}

/// The webs `f` holds on a guess, and the types the pass gives with
/// them: [`webs`], less every web one of whose guards would compare a
/// value no recorded read is sure to follow. `None` for the types when
/// no guess is taken.
///
/// **A web is held only where each definition that is guarded reaches
/// a recorded read on every way** ([`Reached`]). A record says what
/// its site read, and nothing of a value that went another way: in
/// `for x in items { if type(x) == "float" { t = t + x } }` the add saw
/// floats alone, truthfully, while the walk takes strings too. The
/// guard of a held value is where the value is written, so `x` held as
/// a float would fail there on every string. Where every way from the
/// definition comes to a recorded read, every value the definition
/// made in the recorded runs was seen by one, and the join of the
/// sets is of all of them.
///
/// It is asked of the definitions the pass takes a guess at (the call,
/// for what it left; an instruction whose result the pass has as
/// anything): those are the ones compared. A definition the pass types
/// from held operands is compared nowhere, so a sum kept in a loop is
/// held with what it is made of. Dropping a web can leave another's
/// definition untyped, so the pass is run again until none goes.
///
/// **A web `deny` takes is never held,** and goes before any other is
/// asked: what a profile's marks say of earlier builds' guesses
/// ([`crate::marks`]). The webs are cut by the bytecode's flow alone
/// and a web only ever goes, so a `deny` that takes more holds no web
/// that one that takes less did not. A mark takes records, too, and with
/// fewer of those a web may look better than it is. So it names the ones
/// that all of them allow ([`Deny::but`]).
///
/// What a small function gives may rest on its own records
/// ([`crate::calls`]). They are believed at every call `deny` does not take,
/// and a type that rests on them is a guess as a held web's is.
pub(crate) fn held_webs(
    f: &BcFunction,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    sites: &Sites,
    deny: &Deny,
) -> (Vec<Web>, Option<typed::Types>) {
    let mut held = webs(f, flow, code, sites);
    held.retain(|web| !deny.takes(web));
    let calls = believed(f, flow, code, deny);
    if held.is_empty() && calls.is_empty() {
        return (held, None);
    }
    let reached = Reached::of(f, flow, code, sites);
    loop {
        let mut seeds = seeds(&held);
        seeds.calls.clone_from(&calls);
        if seeds.is_empty() {
            return (held, None);
        }
        let types = typed::infer_given(f, flow, &seeds);
        let (entry, after) = types.taken();
        let keep: Vec<bool> = held
            .iter()
            .map(|web| {
                let call = !(web.entry && entry.contains(&web.reg)) || reached.at_the_call(web.reg);
                let defs = web.defs.iter().all(|pc| {
                    !after.contains(&(*pc, web.reg)) || reached.after(code, *pc, web.reg)
                });
                call && defs
            })
            .collect();
        if keep.iter().all(|k| *k) {
            let types = Some(types).filter(typed::Types::guessed);
            return (held, types.map(|types| types.and_proven(f, flow)));
        }
        let mut keep = keep.into_iter();
        held.retain(|_| keep.next().unwrap_or(false));
    }
}

/// The calls at which a build believes the records of the small function that
/// is called ([`Seeds::calls`]): those whose callee has any that say more than
/// its types, less the ones `deny` takes. None in a function in which nothing
/// is held on a guess.
pub(crate) fn believed(
    f: &BcFunction,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    deny: &Deny,
) -> BTreeSet<u32> {
    if flow.small.is_empty() || tries_or_burns(f, flow, code) {
        return BTreeSet::new();
    }
    let says = |d: &&DecodedInstr| {
        d.op == Op::CALLF && flow.small.get(&d.c).is_some_and(|small| small.guesses())
    };
    let calls = code.iter().flatten().filter(says);
    calls
        .filter(|d| !deny.takes_call(d))
        .map(|d| d.pc)
        .collect()
}

/// The type a held web's tag is.
fn type_of(tag: u8) -> Ty {
    match tag {
        value::INT => Ty::Int,
        value::FLOAT => Ty::Float,
        _ => Ty::Bool,
    }
}

/// `webs` as the type pass takes them ([`typed::infer_with`]).
pub(crate) fn seeds(webs: &[Web]) -> Seeds {
    let mut seeds = Seeds::default();
    for web in webs {
        let t = type_of(web.tag);
        if web.entry {
            seeds.entry.insert(web.reg, t);
        }
        for pc in &web.defs {
            seeds.after.insert((*pc, web.reg), t);
        }
    }
    seeds
}

/// One register a body of a function holds in a machine register on a
/// guess, where the function has a body: a web a profile's records
/// give one tag, at least one of whose definitions the type pass has
/// no type for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldGuess {
    /// The function's index in the module (0 is the top level).
    pub func: u32,
    /// The register.
    pub reg: u32,
    /// The tag it is held as: [`value::INT`], [`value::FLOAT`] or
    /// [`value::BOOL`].
    pub tag: u8,
    /// The operand sites whose records gave the tag: each one's pc, and
    /// whether the register is the site's right operand (its left
    /// otherwise).
    pub sites: Vec<(u32, bool)>,
}

/// The guesses a body of each function of `module` holds registers on
/// when it is compiled from `profile` ([`crate::bodies_from`] with
/// [`crate::Mode::Promoted`]), by function, register and first
/// definition. A register the profile's marks take is not among them
/// ([`crate::marks`]): none where a guess left, none in a closed
/// region, and none in a function two builds of which lost.
///
/// It reads no plan and compiles nothing, so it answers for every
/// function, with a body or without: with a body for every function
/// ([`crate::Rule::Every`]) these are the guesses the bodies hold, and
/// under the plan those of the functions it gives a body. What a test
/// needs to make a profile that lies about one of them.
pub fn held_guesses(module: &BcModule, profile: &Profile) -> Vec<HeldGuess> {
    fn walk<'a>(f: &'a BcFunction, out: &mut Vec<&'a BcFunction>) {
        out.push(f);
        for child in &f.children {
            walk(child, out);
        }
    }
    let mut functions = Vec::new();
    walk(&module.main, &mut functions);
    let records = Records::of(Some(profile));
    let smalls = Smalls::of(&functions, &records);
    let mut out = Vec::new();
    for (index, f) in functions.iter().enumerate() {
        let func = index as u32;
        let sites = records.sites(func);
        let Ok(flow) = flow::flow(f) else {
            continue;
        };
        let flow = smalls.known_to(f, flow);
        let Ok((_, code)) = decode_table(&f.instrs) else {
            continue;
        };
        let marks = records.marks(func);
        if marks.no_body() {
            continue;
        }
        let made = marks::narrowed(f, &flow, &code, &sites, &marks, true);
        let (webs, types) = (made.webs, made.types);
        let Some(types) = types else {
            continue;
        };
        let (entry, after) = types.taken();
        for web in webs {
            let taken = (web.entry && entry.contains(&web.reg))
                || web.defs.iter().any(|pc| after.contains(&(*pc, web.reg)));
            if taken {
                out.push(HeldGuess {
                    func,
                    reg: web.reg,
                    tag: web.tag,
                    sites: web.sites,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cig_native::profile::{Bucket, Left, Site};
    use cig_native::tagset::Lists;

    const INT: TagSet = TagSet::INT;
    const FLOAT: TagSet = TagSet::FLOAT;
    const STR: TagSet = TagSet::STR;
    const NONE: TagSet = TagSet::NONE;

    fn both() -> TagSet {
        INT.join(FLOAT)
    }

    const FRAME: (Option<u8>, Option<u8>) = (None, None);

    /// One tag a side, both operands in the frame, a pair the
    /// generator has a form for: the guess is the record's two tags.
    #[test]
    fn one_tag_a_side_gives_the_guess() {
        let (i, f) = (value::INT, value::FLOAT);
        for op in [Op::ADD, Op::SUB, Op::MUL, Op::DIV, Op::LT, Op::LE] {
            assert_eq!(pair(op, FRAME, false, (INT, INT)), Some((i, i)), "{op:?}");
            assert_eq!(pair(op, FRAME, false, (INT, FLOAT)), Some((i, f)), "{op:?}");
            assert_eq!(pair(op, FRAME, false, (FLOAT, INT)), Some((f, i)), "{op:?}");
            assert_eq!(
                pair(op, FRAME, false, (FLOAT, FLOAT)),
                Some((f, f)),
                "{op:?}"
            );
        }
        for op in [Op::LTJ, Op::LEJ, Op::EQJ, Op::NEJ, Op::EQ, Op::MOD] {
            assert_eq!(pair(op, FRAME, false, (INT, INT)), Some((i, i)), "{op:?}");
        }
        // An equality has a form for null and a bool too.
        let (n, t) = (value::NULL, value::BOOL);
        assert_eq!(
            pair(Op::EQ, FRAME, false, (TagSet::NULL, TagSet::BOOL)),
            Some((n, t))
        );
        assert_eq!(
            pair(Op::NEJ, FRAME, false, (TagSet::BOOL, TagSet::BOOL)),
            Some((t, t))
        );
        assert_eq!(negated(None, (INT, NONE)), Some(i));
        assert_eq!(negated(None, (FLOAT, NONE)), Some(f));
        assert!(indexed(None, false, (TagSet::LIST, INT)));
        assert!(indexed(Some(i), false, (TagSet::LIST, INT)));
    }

    /// A set of two tags, on either side, is past the cap: no guess.
    #[test]
    fn two_tags_in_a_set_give_none() {
        for op in [Op::ADD, Op::MOD, Op::EQ, Op::LT, Op::LTJ, Op::EQJ] {
            assert_eq!(pair(op, FRAME, false, (both(), INT)), None, "{op:?}");
            assert_eq!(pair(op, FRAME, false, (INT, both())), None, "{op:?}");
            assert_eq!(pair(op, FRAME, false, (both(), both())), None, "{op:?}");
        }
        // Past the cap for a constant's set too: the record is read
        // under the cap before what the generator knows is.
        let k = (None, Some(value::INT));
        assert_eq!(pair(Op::ADDK, k, false, (INT, both())), None);
        assert_eq!(negated(None, (both(), NONE)), None);
        assert!(!indexed(None, false, (TagSet::LIST.join(TagSet::MAP), INT)));
        assert!(!indexed(None, false, (TagSet::LIST, INT.join(STR))));
    }

    /// A set with no tag where one is due is no record of this site.
    #[test]
    fn an_empty_set_gives_none() {
        assert_eq!(pair(Op::ADD, FRAME, false, (INT, NONE)), None);
        assert_eq!(pair(Op::ADD, FRAME, false, (NONE, INT)), None);
        assert_eq!(negated(None, (NONE, NONE)), None);
        // A negation's right set is empty: one that is not is another
        // instruction's record.
        assert_eq!(negated(None, (INT, INT)), None);
        assert!(!indexed(None, false, (TagSet::LIST, NONE)));
    }

    /// One tag a side, and no inline form for the pair: no guess.
    #[test]
    fn a_pair_with_no_inline_form_gives_none() {
        // Two strings at a `+`, a string and a number, a float's
        // remainder, strings in order.
        assert_eq!(pair(Op::ADD, FRAME, false, (STR, STR)), None);
        assert_eq!(pair(Op::ADD, FRAME, false, (STR, INT)), None);
        assert_eq!(pair(Op::MOD, FRAME, false, (FLOAT, FLOAT)), None);
        assert_eq!(pair(Op::MOD, FRAME, false, (INT, FLOAT)), None);
        assert_eq!(pair(Op::LT, FRAME, false, (STR, STR)), None);
        assert_eq!(pair(Op::LEJ, FRAME, false, (TagSet::NULL, INT)), None);
        // A value that owns memory at an equality.
        assert_eq!(pair(Op::EQ, FRAME, false, (STR, STR)), None);
        assert_eq!(
            pair(Op::EQJ, FRAME, false, (TagSet::LIST, TagSet::NULL)),
            None
        );
        // An instruction that has no inline form at all.
        assert_eq!(pair(Op::POW, FRAME, false, (INT, INT)), None);
        assert_eq!(pair(Op::GETFIELD, FRAME, false, (INT, INT)), None);
        assert_eq!(negated(None, (STR, NONE)), None);
        assert_eq!(negated(None, (TagSet::BOOL, NONE)), None);
        // A map by a string, a string by an int, a list by a float.
        assert!(!indexed(None, false, (TagSet::MAP, STR)));
        assert!(!indexed(None, false, (STR, INT)));
        assert!(!indexed(None, false, (TagSet::LIST, FLOAT)));
    }

    /// What the generator knows of an operand stands, whatever the
    /// record says of it; and a site with nothing in the frame has
    /// nothing to guess.
    #[test]
    fn a_known_operand_keeps_its_own_tag() {
        let (i, f) = (value::INT, value::FLOAT);
        // The left is a proven int: the record's float for it is not
        // read, and the right is guessed.
        assert_eq!(
            pair(Op::ADD, (Some(i), None), false, (FLOAT, FLOAT)),
            Some((i, f))
        );
        // A constant on the right.
        assert_eq!(
            pair(Op::MULK, (None, Some(f)), false, (INT, STR)),
            Some((i, f))
        );
        // A known operand that has no form: a proven bool at a `+`.
        assert_eq!(
            pair(Op::ADD, (Some(value::BOOL), None), false, (INT, INT)),
            None
        );
        // Both known: nothing is in the frame.
        assert_eq!(pair(Op::ADD, (Some(i), Some(i)), false, (INT, INT)), None);
        assert_eq!(negated(Some(i), (INT, NONE)), None);
        // An index the generator knows to be no int has no form.
        assert!(!indexed(Some(f), false, (TagSet::LIST, INT)));
    }

    /// With one side known, the equality compiled with no profile has
    /// no miss: a guess would add one.
    #[test]
    fn an_equality_with_a_known_side_gives_none() {
        let i = Some(value::INT);
        for op in [Op::EQ, Op::EQK, Op::EQJ, Op::NEJ] {
            assert_eq!(pair(op, (None, i), false, (INT, INT)), None, "{op:?}");
            assert_eq!(pair(op, (i, None), false, (INT, INT)), None, "{op:?}");
        }
        // An ordering with a known side has one, and is guessed.
        assert!(pair(Op::LTK, (None, i), false, (INT, INT)).is_some());
    }

    /// One register as the object and the index of an index holds one
    /// value, never a list and an int at once.
    #[test]
    fn one_register_as_object_and_index_gives_none() {
        assert!(!indexed(None, true, (TagSet::LIST, INT)));
        assert!(indexed(None, false, (TagSet::LIST, INT)));
    }

    /// One register read twice has one tag.
    #[test]
    fn one_register_with_two_tags_gives_none() {
        assert_eq!(pair(Op::MUL, FRAME, true, (INT, FLOAT)), None);
        assert_eq!(
            pair(Op::MUL, FRAME, true, (FLOAT, FLOAT)),
            Some((value::FLOAT, value::FLOAT))
        );
    }

    fn function(index: u32, sites: Vec<Site>) -> Function {
        Function {
            sites,
            ..Function::new(index, Bucket::Reached)
        }
    }

    fn profile(functions: Vec<Function>) -> Profile {
        Profile {
            functions,
            ..Profile::new([0; 32], 0, 0, 0)
        }
    }

    /// The sites of a function are its operand records and no other: a
    /// field's, a call's and a method's record are no site, and neither
    /// is another function's record.
    #[test]
    fn a_fields_a_calls_and_a_methods_record_are_no_site() {
        let operands = |pc: u32| Site {
            pc,
            seen: Seen::Operands {
                left: INT,
                right: FLOAT,
                lists: Lists::NONE,
            },
        };
        let p = profile(vec![
            function(
                1,
                vec![
                    operands(2),
                    Site {
                        pc: 3,
                        seen: Seen::Field {
                            shapes: vec![vec!["x".to_string()]],
                            more: false,
                        },
                    },
                    Site {
                        pc: 4,
                        seen: Seen::Call {
                            callees: vec![2],
                            more: false,
                        },
                    },
                    Site {
                        pc: 5,
                        seen: method(INT),
                    },
                ],
            ),
            function(4, vec![operands(9)]),
        ]);
        let records = Records::of(Some(&p));
        let sites = records.sites(1);
        assert_eq!(sites.at(2), Some((INT, FLOAT)));
        for pc in [0, 3, 4, 5, 9] {
            assert_eq!(sites.at(pc), None, "pc {pc}");
        }
        assert_eq!(records.sites(4).at(9), Some((INT, FLOAT)));
        // A function with no record, and no profile at all.
        assert_eq!(records.sites(0), Sites::default());
        assert_eq!(Records::of(None).sites(1), Sites::default());
    }

    // ----- held guesses ------------------------------------------------------

    use cigscript::cig_bytecode::instr::Instr;
    use cigscript::cig_bytecode::module::{Constant, FuncKind, HandlerEntry, SpanBase};

    fn code_of(reg_count: u32, instrs: Vec<Instr>) -> BcFunction {
        BcFunction {
            name: String::new(),
            kind: FuncKind::Pull,
            reg_count,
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
            span_base: SpanBase::default(),
            lines: Vec::new(),
            region_rows: Vec::new(),
        }
    }

    fn seen(pc: u32, left: TagSet, right: TagSet) -> Site {
        Site {
            pc,
            seen: Seen::Operands {
                left,
                right,
                lists: Lists::NONE,
            },
        }
    }

    fn method(receiver: TagSet) -> Seen {
        Seen::Method {
            receiver,
            lists: Lists::NONE,
        }
    }

    /// A stretch of a function has a record where a run recorded an operation, a method or a
    /// field in it, and nowhere else.
    #[test]
    fn a_record_of_each_kind_is_one_of_its_stretch() {
        let shapes = vec![vec!["name".to_string()]];
        let kinds = [
            seen(5, INT, INT).seen,
            method(TagSet::MAP),
            Seen::Field {
                shapes,
                more: false,
            },
        ];
        for seen in kinds {
            let said = format!("{seen:?}");
            let p = profile(vec![function(0, vec![Site { pc: 5, seen }])]);
            let sites = Records::of(Some(&p)).sites(0);
            let has = [(0, 5), (0, 6), (5, 6), (6, 9)].map(|(from, to)| sites.has_any(from, to));
            assert_eq!(has, [false, true, true, false], "{said}");
        }
    }

    /// A site is taken at its word where every run met one kind of thing there: one on each side
    /// of an operation, one of receiver, and maps of one shape that have the field. No longer if
    /// a guess left there, and nowhere in a function that lost a way into its machine code.
    #[test]
    fn a_site_that_met_one_kind_of_thing_is_sure_until_it_loses() {
        let field = |op: Op, shapes: &[&[&str]], more: bool| {
            let of = |keys: &&[&str]| keys.iter().map(|key| key.to_string()).collect();
            let shapes = shapes.iter().map(of).collect();
            (op, Seen::Field { shapes, more })
        };
        let operands = |op: Op, left: TagSet, right: TagSet| (op, seen(0, left, right).seen);
        let of_a_method = |receiver: TagSet| (Op::CALLM, method(receiver));
        let call = Seen::Call {
            callees: vec![1],
            more: false,
        };
        let plain = seen(0, INT, INT);
        let (get, set) = (Op::GETFIELD, Op::SETFIELD);
        let each = [
            (operands(Op::ADD, INT, INT), true),
            (operands(Op::ADD, INT, FLOAT), true),
            (operands(Op::NEG, INT, NONE), true),
            (operands(Op::ADD, both(), INT), false),
            (operands(Op::ADD, INT, both()), false),
            (of_a_method(TagSet::MAP), true),
            (of_a_method(TagSet::MAP.join(TagSet::LIST)), false),
            (of_a_method(NONE), false),
            (field(get, &[&["b", "name"]], false), true),
            (field(set, &[&["b", "name"]], false), true),
            // It gives null, or an error, and a write adds it: in every turn.
            (field(get, &[&["b"]], false), false),
            (field(set, &[&["b"]], false), false),
            (field(get, &[&["b", "name"], &["name"]], false), false),
            (field(get, &[&["b", "name"]], true), false),
            (field(get, &[], true), false),
            ((Op::CALL, call), false),
            // A record that no run leaves at such an instruction.
            ((Op::MOV, seen(0, INT, INT).seen), false),
            ((Op::ADD, method(INT)), false),
            ((Op::ADD, field(get, &[&["name"]], false).1), false),
        ];
        for ((op, seen), is_sure) in each {
            // `R0.name`, `R0.name = R1`: which operand has the name is the instruction's.
            let instr = match op {
                Op::GETFIELD => Instr::abc(op, 2, 0, 2),
                Op::SETFIELD => Instr::abc(op, 0, 2, 1),
                _ => Instr::abc(op, 2, 0, 1),
            };
            let mut f = code_of(3, vec![Instr::abc(Op::ADD, 2, 0, 1), instr]);
            f.constants = ["b", "other", "name"]
                .map(|s| Constant::Str(s.into()))
                .into();
            let said = format!("{op:?} {seen:?}");
            let sites = vec![plain.clone(), Site { pc: 1, seen }];
            let of = |p: &Profile| {
                let sites = Records::of(Some(p)).of_runs(&[&f]).sites(0);
                (sites.is_sure(0), sites.is_sure(1), sites.is_sure(2))
            };
            let whole = profile(vec![function(0, sites)]);
            assert_eq!(of(&whole), (true, is_sure, false), "{said}");
            // A guess that left says where: at the instruction, or behind it.
            let left = |pc: u32| {
                let mut p = whole.clone();
                p.functions[0].left = vec![Left { pc, count: 1 }];
                of(&p)
            };
            assert_eq!(left(0), (false, is_sure, false), "{said}");
            assert_eq!(left(1), (false, false, false), "{said}: behind the first");
            assert_eq!(left(2), (true, false, false), "{said}: behind the second");
            assert_eq!(left(7), (true, is_sure, false), "{said}: elsewhere");
            // A way in that was closed doesn't, nor does a build that lost.
            let (mut closed, mut lost) = (whole.clone(), whole.clone());
            closed.functions[0].closed = vec![7];
            lost.functions[0].lost = 1;
            for lost in [closed, lost] {
                assert_eq!(of(&lost), (false, false, false), "{said}");
            }
            // Of declared types nobody asks it.
            assert!(!Records::of(Some(&whole)).sites(0).is_sure(0), "{said}");
        }
    }

    /// The pcs in doubt where a guess left at `left`.
    fn doubted(f: &BcFunction, left: &[u32]) -> Vec<u32> {
        let flow = flow::flow(f).expect("a flow");
        let (_, code) = decode_table(&f.instrs).expect("code");
        let left = left.iter().copied().collect();
        in_doubt(f, &flow, &code, &left).into_iter().collect()
    }

    /// What was of another kind where a guess left is so wherever it is read, and so is what comes
    /// of it. Else each of those sites would lose a build of its own, one after the other.
    #[test]
    fn a_value_that_a_guess_left_with_is_in_doubt_wherever_it_goes() {
        // 0: R2 = R0 * 7; 1: R3 = R0 * 7; 2: R4 = R2 + R3; 3: R5 = R4; 4: R5 < R1; 5: R1 * 7
        let f = code_of(
            7,
            vec![
                Instr::abc(Op::MULK, 2, 0, 0),
                Instr::abc(Op::MULK, 3, 0, 0),
                Instr::abc(Op::ADD, 4, 2, 3),
                Instr::abc(Op::MOV, 5, 4, 0),
                Instr::abc(Op::LT, 6, 5, 1),
                Instr::abc(Op::MULK, 3, 1, 0),
                Instr::abc(Op::RET, 6, 0, 0),
            ],
        );
        assert_eq!(doubted(&f, &[]), Vec::<u32>::new());
        assert_eq!(doubted(&f, &[0]), [0, 1, 2, 4]);
        assert_eq!(doubted(&f, &[1]), [0, 1, 2, 4]);
        // Nobody knows which of the two it was: both are read elsewhere.
        assert_eq!(doubted(&f, &[2]), [2, 4]);
        assert_eq!(doubted(&f, &[4]), [4, 5]);
        // One that is of no operation, and one that is none.
        assert_eq!(doubted(&f, &[3]), [3]);
        assert_eq!(doubted(&f, &[99]), [99]);
    }

    /// Two reads of one field find one kind, and so do two items of one list. The next value in a
    /// register is another one. What left where a value was fetched may have been its kind.
    #[test]
    fn a_field_and_an_item_are_in_doubt_by_where_they_are_from() {
        let read = |op: Op, to: u8, key: u8| Instr::abc(op, to, 0, key);
        let asks = |r: u8| Instr::abc(Op::EQK, 3, r, 2);
        for (op, one, other) in [(Op::GETFIELD, 0, 1), (Op::GETINDEX, 1, 1)] {
            let mut f = code_of(
                4,
                vec![
                    read(op, 2, one),
                    asks(2),
                    read(op, 2, one),
                    asks(2),
                    read(Op::GETFIELD, 2, other),
                    asks(2),
                    Instr::abc(Op::RET, 3, 0, 0),
                ],
            );
            f.constants = ["name", "other", "text"]
                .map(|s| Constant::Str(s.into()))
                .into();
            f.arity = 2;
            assert_eq!(doubted(&f, &[1]), [1, 3], "{op:?}");
            assert_eq!(doubted(&f, &[3]), [1, 3], "{op:?}");
            assert_eq!(doubted(&f, &[5]), [5], "{op:?}");
            assert_eq!(doubted(&f, &[0]), [0, 1, 3], "{op:?}: at the read");
            assert_eq!(doubted(&f, &[4]), [4, 5], "{op:?}: at the third read");
        }
    }

    /// A sum that a loop carries is what it was the turn before.
    #[test]
    fn a_sum_that_a_loop_carries_is_in_doubt_with_what_is_added() {
        // R1 = 0; for i in 0..R0 { R6 = i * 7; R1 = R1 + R6 }; return R1 + R0
        let f = code_of(
            7,
            vec![
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::asbx(Op::LOADINT, 2, 0),
                Instr::abc(Op::MOV, 3, 0, 0),
                Instr::asbx(Op::LOADINT, 4, 1),
                Instr::asbx(Op::FORPREP, 2, 4),
                Instr::abx(Op::STEPS, 1, 1),
                Instr::abc(Op::MULK, 6, 5, 0),
                Instr::abc(Op::ADD, 1, 1, 6),
                Instr::asbx(Op::FORLOOP, 2, -4),
                Instr::abc(Op::ADD, 1, 1, 0),
                Instr::abc(Op::RET, 1, 0, 0),
            ],
        );
        assert_eq!(doubted(&f, &[6]), [6, 7, 9]);
        // What left at the sum had come through the product, so it was the sum's own.
        assert_eq!(doubted(&f, &[7]), [7, 9]);
    }

    /// A call in place goes by the records and the marks of the function that it is of.
    #[test]
    fn what_is_in_place_is_as_sure_as_where_it_is_from() {
        let f = || code_of(3, vec![Instr::abc(Op::ADD, 2, 0, 1)]);
        let (caller, callee) = (f(), f());
        let mut p = profile(vec![
            function(0, vec![seen(0, INT, INT)]),
            function(1, vec![seen(0, FLOAT, FLOAT)]),
        ]);
        for lost in [0, 1] {
            p.functions[0].lost = lost;
            let records = Records::of(Some(&p)).of_runs(&[&caller, &callee]);
            // Whether there's a next build is known before any of the records are taken.
            assert!(records.none().has_a_next());
            assert!(!Records::of(Some(&p)).none().has_a_next());
            let mut sites = records.sites(0);
            sites.take(5, &records.sites(1), 0);
            assert_eq!((sites.is_sure(0), sites.is_sure(5)), (lost == 0, true));
            assert_eq!(sites.at(5), Some((FLOAT, FLOAT)));
            // In the region of a closed point nothing is, whichever function it's of.
            let sites = sites.without(|pc| pc >= 5);
            assert_eq!((sites.is_sure(0), sites.is_sure(5)), (lost == 0, false));
        }
    }

    /// `R2 = R0 + R1; R3 = R0 + 1; R4 = R1 + 1`: the first one saw a float in `R0` and the second one an
    /// int, so nobody holds that. A guess that left at the third one is about `R1`, and takes the
    /// first one's record along. What the second one saw is still not all that there was.
    #[test]
    fn a_record_that_a_mark_takes_lets_nobody_hold_a_register() {
        let mut f = code_of(
            5,
            vec![
                Instr::abc(Op::ADD, 2, 0, 1),
                Instr::abc(Op::ADDK, 3, 0, 0),
                Instr::abc(Op::ADDK, 4, 1, 0),
                Instr::abc(Op::ADD, 2, 2, 3),
                Instr::abc(Op::ADD, 2, 2, 4),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        f.constants = vec![Constant::Int(1)];
        let flow = flow::flow(&f).expect("a flow");
        let (_, code) = decode_table(&f.instrs).expect("code");
        let of = [seen(0, FLOAT, INT), seen(1, INT, NONE), seen(2, INT, NONE)];
        let p = profile(vec![function(0, of.to_vec())]);
        let sites = Records::of(Some(&p)).sites(0);
        for (left, held) in [(None, vec![1]), (Some(2), vec![])] {
            let marks = Marks {
                left: left.into_iter().collect(),
                ..Marks::default()
            };
            let is = marks::narrowed(&f, &flow, &code, &sites, &marks, true).webs;
            let is: Vec<u32> = is.iter().map(|web| web.reg).collect();
            assert_eq!(is, held, "a guess that left at {left:?}");
        }
    }

    /// The webs `f` holds from a profile of `sites`: each one's
    /// register, tag, whether the call defines it, and its defining
    /// pcs.
    fn held(f: &BcFunction, sites: Vec<Site>) -> Vec<(u32, u8, bool, Vec<u32>)> {
        let p = profile(vec![function(0, sites)]);
        let flow = flow::flow(f).expect("a flow");
        let (_, code) = decode_table(&f.instrs).expect("code");
        held_webs(
            f,
            &flow,
            &code,
            &Records::of(Some(&p)).sites(0),
            &Deny::default(),
        )
        .0
        .into_iter()
        .map(|w| (w.reg, w.tag, w.entry, w.defs))
        .collect()
    }

    /// `R2 = R0 + R1; return R2`.
    fn add_args() -> BcFunction {
        code_of(
            3,
            vec![Instr::abc(Op::ADD, 2, 0, 1), Instr::abc(Op::RET, 2, 0, 0)],
        )
    }

    /// The cap: one tag, and one a machine register holds. The value
    /// the call left in a register is a web of its own.
    #[test]
    fn a_web_whose_readers_saw_one_holdable_tag_is_held() {
        let f = add_args();
        for (set, tag) in [
            (INT, value::INT),
            (FLOAT, value::FLOAT),
            (TagSet::BOOL, value::BOOL),
        ] {
            assert_eq!(
                held(&f, vec![seen(0, set, set)]),
                vec![(0, tag, true, vec![]), (1, tag, true, vec![])],
                "{set}"
            );
        }
        // Each side by its own set.
        assert_eq!(
            held(&f, vec![seen(0, INT, FLOAT)]),
            vec![
                (0, value::INT, true, vec![]),
                (1, value::FLOAT, true, vec![])
            ]
        );
        // Past the cap: two tags, no tag, and a tag no machine register
        // holds.
        assert_eq!(
            held(&f, vec![seen(0, both(), INT)]),
            vec![(1, value::INT, true, vec![])]
        );
        assert_eq!(held(&f, vec![seen(0, NONE, NONE)]), vec![]);
        for set in [STR, TagSet::LIST, TagSet::MAP, TagSet::NULL] {
            assert_eq!(held(&f, vec![seen(0, set, set)]), vec![], "{set}");
        }
        // No record: nothing.
        assert_eq!(held(&f, vec![]), vec![]);
        assert_eq!(held(&f, vec![seen(1, INT, INT)]), vec![], "a `ret`'s pc");
    }

    /// The join is over every site that reads the web: two sites that
    /// agree hold it, and one that saw another tag ends the guess.
    #[test]
    fn the_join_is_over_every_site_that_reads_the_web() {
        // R2 = R0 + R1; R3 = R0 * R1; R4 = R0 < R2.
        let f = code_of(
            5,
            vec![
                Instr::abc(Op::ADD, 2, 0, 1),
                Instr::abc(Op::MUL, 3, 0, 1),
                Instr::abc(Op::LT, 4, 0, 2),
                Instr::abc(Op::RET, 4, 0, 0),
            ],
        );
        let agree = held(
            &f,
            vec![seen(0, INT, INT), seen(1, INT, INT), seen(2, INT, INT)],
        );
        assert_eq!(
            agree,
            vec![
                (0, value::INT, true, vec![]),
                (1, value::INT, true, vec![]),
                (2, value::INT, false, vec![0]),
            ]
        );
        // The third reader of R0 saw a float: R0 is past the cap, and
        // R1 and R2 are as they were.
        let third = held(
            &f,
            vec![seen(0, INT, INT), seen(1, INT, INT), seen(2, FLOAT, INT)],
        );
        assert_eq!(
            third,
            vec![
                (1, value::INT, true, vec![]),
                (2, value::INT, false, vec![0]),
            ]
        );
        // The second reader of R1 saw a float.
        let second = held(&f, vec![seen(0, INT, INT), seen(1, INT, FLOAT)]);
        assert_eq!(second, vec![(0, value::INT, true, vec![])]);
        // The sites of a held web are its readers, each with its side.
        let p = profile(vec![function(
            0,
            vec![seen(0, INT, INT), seen(1, INT, INT)],
        )]);
        let flow = flow::flow(&f).expect("a flow");
        let (_, code) = decode_table(&f.instrs).expect("code");
        let found = webs(&f, &flow, &code, &Records::of(Some(&p)).sites(0));
        assert_eq!(found[0].sites, vec![(0, false), (1, false)]);
        assert_eq!(found[1].sites, vec![(0, true), (1, true)]);
    }

    /// One register used for two values is two webs: a string a `ret`
    /// reads and a number an `add` reads do not share a guess, and two
    /// definitions that reach one read are one web.
    #[test]
    fn a_register_is_cut_into_the_values_it_holds() {
        // R1 = R0 (read by the exhale, no record); R1 = -R0 (read by
        // the add, an int).
        let f = code_of(
            3,
            vec![
                Instr::abc(Op::MOV, 1, 0, 0),
                Instr::abc(Op::EXHALE, 1, 1, 0),
                Instr::abc(Op::NEG, 1, 0, 0),
                Instr::abc(Op::ADD, 2, 1, 1),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        assert_eq!(
            held(&f, vec![seen(3, INT, INT)]),
            vec![(1, value::INT, false, vec![2])],
            "the negation's value alone: not the copy before it"
        );
        // if R0 { R1 = -R0 } else { R1 = R0 }; R2 = R1 + R1: both
        // definitions reach the add.
        let f = code_of(
            3,
            vec![
                Instr::asbx(Op::TESTN, 0, 2),
                Instr::abc(Op::NEG, 1, 0, 0),
                Instr::asbx(Op::JMP, 0, 1),
                Instr::abc(Op::MOV, 1, 0, 0),
                Instr::abc(Op::ADD, 2, 1, 1),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        assert_eq!(
            held(&f, vec![seen(4, FLOAT, FLOAT)]),
            vec![(1, value::FLOAT, false, vec![1, 3])]
        );
        // The item a walk takes is not one value with what its register
        // held before the loop: the call's value is not in the web.
        let f = code_of(
            6,
            vec![
                Instr::asbx(Op::LOADINT, 1, 0),
                Instr::abc(Op::MOV, 2, 0, 0),
                Instr::abc(Op::ITERPREP, 2, 0, 0),
                Instr::asbx(Op::ITERNEXT, 2, 3),
                Instr::abx(Op::STEPS, 1, 1),
                Instr::abc(Op::ADD, 1, 1, 5),
                Instr::asbx(Op::LOOP, 0, -4),
                Instr::abc(Op::RET, 1, 0, 0),
            ],
        );
        let found = held(&f, vec![seen(5, INT, INT)]);
        assert!(
            found.contains(&(5, value::INT, false, vec![3])),
            "{found:?}"
        );
    }

    /// A register that carries a captured cell is never held.
    #[test]
    fn a_register_that_carries_a_cell_is_never_held() {
        let mut f = add_args();
        assert_eq!(held(&f, vec![seen(0, INT, INT)]).len(), 2);
        // `cellnew R0` makes R0 a cell for the whole function.
        f.instrs.insert(0, Instr::abc(Op::CELLNEW, 0, 0, 0));
        let found = held(&f, vec![seen(1, INT, INT)]);
        assert_eq!(found, vec![(1, value::INT, true, vec![])], "R1 alone");
    }

    /// No web is held in a function with a `try` or a burn.
    #[test]
    fn a_function_with_a_try_or_a_burn_holds_nothing() {
        let sites = || vec![seen(0, INT, INT)];
        assert_eq!(held(&add_args(), sites()).len(), 2);
        let mut burns = add_args();
        burns.requires_burn = true;
        assert_eq!(held(&burns, sites()), vec![]);
        // A handler over the add.
        let mut tries = add_args();
        tries.handlers = vec![HandlerEntry {
            pc_start: 0,
            pc_end: 1,
            handler_pc: 1,
            finally_pc: u32::MAX,
            catch_reg: u32::MAX,
        }];
        assert_eq!(held(&tries, sites()), vec![]);
        // An instruction of a burn or of a `try`, after the add.
        for op in [
            Op::BURN_ENTER,
            Op::BURN_LEAVE,
            Op::COMP_LEAVE,
            Op::TRY_ENTER,
            Op::TRY_LEAVE,
        ] {
            let mut f = add_args();
            f.instrs.insert(1, Instr::abc(op, 0, 0, 0));
            let flow = flow::flow(&f).expect("a flow");
            let (_, code) = decode_table(&f.instrs).expect("code");
            assert!(tries_or_burns(&f, &flow, &code), "{op:?}");
            assert_eq!(held(&f, sites()), vec![], "{op:?}");
        }
    }

    /// What a field's, a call's and a method's record say of what they
    /// read: a map and a callee are never held, and a receiver's set
    /// joins like an operand's.
    #[test]
    fn a_map_and_a_callee_are_never_held_and_a_receivers_set_joins() {
        // R2 = R0 + R1; R3 = R0.k.
        let f = code_of(
            4,
            vec![
                Instr::abc(Op::ADD, 2, 0, 1),
                Instr::abc(Op::GETFIELD, 3, 0, 0),
                Instr::abc(Op::RET, 3, 0, 0),
            ],
        );
        let field = Site {
            pc: 1,
            seen: Seen::Field {
                shapes: vec![vec!["k".to_string()]],
                more: false,
            },
        };
        assert_eq!(
            held(&f, vec![seen(0, INT, INT), field]),
            vec![(1, value::INT, true, vec![])],
            "R0 was read as a map"
        );
        // R2 = R0 + R1; R0.m().
        let f = code_of(
            4,
            vec![
                Instr::abc(Op::ADD, 2, 0, 1),
                Instr::abc(Op::CALLM, 0, 0, 0),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        let method = |receiver: TagSet| Site {
            pc: 1,
            seen: method(receiver),
        };
        assert_eq!(held(&f, vec![seen(0, INT, INT), method(INT)]).len(), 2);
        assert_eq!(
            held(&f, vec![seen(0, INT, INT), method(STR)]),
            vec![(1, value::INT, true, vec![])]
        );
        // The same call with its receiver where it lies: R3 = R0.m(),
        // whose record is of the list's first operand and not of R3.
        use cigscript::cig_bytecode::Operand::{Const, Reg};
        let mut f = code_of(
            4,
            vec![
                Instr::abc(Op::ADD, 2, 0, 1),
                Instr::abc(Op::CALLM_L, 3, 0, 0),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        f.constants = vec![Constant::Str("m".into())];
        f.lists = vec![vec![Reg(0)]];
        assert_eq!(held(&f, vec![seen(0, INT, INT), method(INT)]).len(), 2);
        assert_eq!(
            held(&f, vec![seen(0, INT, INT), method(STR)]),
            vec![(1, value::INT, true, vec![])]
        );
        // A constant's method says nothing of any register.
        f.lists = vec![vec![Const(0)]];
        assert_eq!(held(&f, vec![seen(0, INT, INT), method(STR)]).len(), 2);
    }

    /// What the type pass takes of a web: a guess where it has
    /// "anything", and its own proof where it has one.
    #[test]
    fn the_pass_takes_a_guess_only_where_it_proves_nothing() {
        // R1 = 7 (a proven int); R2 = R0 + R1; R3 = R2 + R2.
        let f = code_of(
            4,
            vec![
                Instr::asbx(Op::LOADINT, 1, 7),
                Instr::abc(Op::ADD, 2, 0, 1),
                Instr::abc(Op::ADD, 3, 2, 2),
                Instr::abc(Op::RET, 3, 0, 0),
            ],
        );
        let p = profile(vec![function(
            0,
            vec![seen(1, FLOAT, FLOAT), seen(2, FLOAT, FLOAT)],
        )]);
        let flow = flow::flow(&f).expect("a flow");
        let (_, code) = decode_table(&f.instrs).expect("code");
        let found = webs(&f, &flow, &code, &Records::of(Some(&p)).sites(0));
        let types = typed::infer_with(&f, &flow, &seeds(&found));
        assert!(types.guessed());
        // R0 is a float by the guess of what the call left.
        assert_eq!(types.before(1)[0], Ty::Float);
        // R1 is the int the pass proved, whatever its reader's record.
        assert_eq!(types.before(1)[1], Ty::Int);
        // R2 is a float the pass derives: no guard after the add.
        assert_eq!(types.before(2)[2], Ty::Float);
        assert_eq!(types.guarded_on(1, 2), vec![]);
        let (entry, after) = types.taken();
        assert_eq!(entry.iter().copied().collect::<Vec<_>>(), vec![0]);
        assert!(after.is_empty());
        // With no guess, the pass's own types.
        let plain = typed::infer(&f, &flow);
        assert!(!plain.guessed());
        assert_eq!(plain.before(1)[0], Ty::Any);
        assert_eq!(plain.before(2)[2], Ty::Any);
        // A result the pass has as anything is guarded where it is
        // written: R1 = R0.k; R2 = R1 + R1.
        let f = code_of(
            3,
            vec![
                Instr::abc(Op::GETFIELD, 1, 0, 0),
                Instr::abc(Op::ADD, 2, 1, 1),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
        );
        let p = profile(vec![function(0, vec![seen(1, FLOAT, FLOAT)])]);
        let flow = flow::flow(&f).expect("a flow");
        let (_, code) = decode_table(&f.instrs).expect("code");
        let found = webs(&f, &flow, &code, &Records::of(Some(&p)).sites(0));
        let types = typed::infer_with(&f, &flow, &seeds(&found));
        assert_eq!(types.guarded_on(0, 1), vec![(1, Ty::Float)]);
        assert_eq!(types.before(1)[1], Ty::Float);
        assert_eq!(types.before(2)[2], Ty::Float, "derived from the guess");
        assert_eq!(types.guarded_on(1, 2), vec![]);
        assert_eq!(typed::infer(&f, &flow).guarded_on(0, 1), vec![]);
    }
}
