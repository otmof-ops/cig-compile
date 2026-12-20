// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Operand guesses: which a profile's record gives a site (decision
//! 0010, sections 1 and 2).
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
//! ## A profile is a hint
//!
//! Nothing here is trusted for what the code does: every guess the
//! emitter compiles is behind a test of the tag, and a profile of
//! another module or one that says what no run saw costs calls of the
//! runtime and nothing else. This module reads a [`Profile`] as plain
//! data and allocates no more than the profile holds.

use std::collections::BTreeMap;

use cig_native::profile::{Function, Profile, Seen};
use cig_native::tagset::TagSet;
use cig_native::value;
use cigscript::cig_bytecode::opcode::Op;

/// A profile's function records, by the function's index in the
/// module.
pub(crate) struct Records<'a>(BTreeMap<u32, &'a Function>);

impl<'a> Records<'a> {
    /// The records of `profile`; none without one. Of two records of
    /// one index (the profile's reader gives no such profile) the first
    /// is read.
    pub(crate) fn of(profile: Option<&'a Profile>) -> Records<'a> {
        let mut by_index = BTreeMap::new();
        for function in profile.into_iter().flat_map(|p| &p.functions) {
            by_index.entry(function.index).or_insert(function);
        }
        Records(by_index)
    }

    /// The operand sites of function `func`.
    pub(crate) fn sites(&self, func: u32) -> Sites {
        let mut by_pc = BTreeMap::new();
        for site in self.0.get(&func).into_iter().flat_map(|f| &f.sites) {
            // A field's, a call's and a method's record are no operand
            // record: the pc gets no guess (decision 0010, section 2).
            if let Seen::Operands { left, right } = site.seen {
                by_pc.entry(site.pc).or_insert((left, right));
            }
        }
        Sites(by_pc)
    }
}

/// What a profile says of one function's operand sites: the two sets,
/// by pc. Empty for a function with no record, and with no profile.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Sites(BTreeMap<u32, (TagSet, TagSet)>);

impl Sites {
    /// The record of the instruction at `pc`: its left set and its
    /// right set.
    pub(crate) fn at(&self, pc: u32) -> Option<(TagSet, TagSet)> {
        self.0.get(&pc).copied()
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

#[cfg(test)]
mod tests {
    use super::*;
    use cig_native::profile::{Bucket, Site};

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
            index,
            bucket: Bucket::Reached,
            started: false,
            sites,
        }
    }

    fn profile(functions: Vec<Function>) -> Profile {
        Profile {
            module: [0; 32],
            quantum: 0,
            window: 0,
            warm: 0,
            functions,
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
                            callee: Some(2),
                            more: false,
                        },
                    },
                    Site {
                        pc: 5,
                        seen: Seen::Method { receiver: INT },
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
}
