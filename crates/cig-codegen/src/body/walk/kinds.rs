// SPDX-FileCopyrightText: 2027 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Two numbers are asked once which kind they are.
//!
//! `if a == b { .. }  if a < b { .. }  if a > b { .. }` is three questions about the same two
//! values. Where the program only says that they are numbers, each of them had to find out first
//! whether both are ints, or both floats, or one of each. What the first one had found was lost
//! where its ways came together: behind it nobody knew what only one of them had been told.
//!
//! So two ints and two floats each go a way of their own through such a comparison, and know what
//! they are wherever it leads ([`Walk::compares_and_jumps`]). And where it leads to another
//! comparison, those who know don't come together with those who don't: that one has a version for
//! two ints, one for two floats, and one for whoever has to ask ([`Walk::those_who_know`]). There
//! are no more than these three of any, however many follow one another.

use super::*;
use std::collections::btree_map::Entry;

/// How many instructions there may be in front of the comparison, which each version makes anew.
const BEFORE: usize = 4;

/// The kinds of two numbers.
type Kinds2 = (u8, u8);

/// Which kinds these two registers have, if both are known to be numbers.
fn kinds_known(picture: &Picture, both: [u32; 2]) -> Option<Kinds2> {
    let kind = |r: u32| {
        let tag = picture.regs[r as usize].what.tag();
        tag.filter(|tag| matches!(*tag, value::INT | value::FLOAT))
    };
    Some((kind(both[0])?, kind(both[1])?))
}

impl Walk<'_> {
    /// Whether two ints and two floats go ways of their own through `d`, a comparison that jumps: each
    /// of what it compares may be a number, and of one nobody knows which.
    fn goes_by_kind(&self, d: &DecodedInstr) -> Made<bool> {
        if self.is_aside {
            return Ok(false);
        }
        let both = [self.is(d.a)?, self.is(d.b_u)?];
        let may_be = |is: &Is| matches!(is, Is::Number(_) | Is::Either | Is::Nobody);
        let open = |is: &Is| matches!(is, Is::Either | Is::Nobody);
        Ok(both.iter().all(may_be) && both.iter().any(open))
    }

    /// `d` compares two registers, and jumps to `target` or goes on at `next`.
    pub(super) fn compares_and_jumps(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (next, target): (u32, u32),
    ) -> Made<()> {
        if !self.goes_by_kind(d)? {
            return self.compares(b, d, (next, target));
        }
        let mut open: Vec<u32> = Vec::new();
        for r in [d.a, d.b_u] {
            if self.what(r)?.tag().is_none() && !open.contains(&r) {
                self.look(b, r)?;
                open.push(r);
            }
        }
        // An int and a float, or no numbers at all. Where both are expected to be some, that's seldom.
        // And what is put in order with a number is one too, or the script hears of it.
        let rest = b.create_block();
        let both = [self.is(d.a)?, self.is(d.b_u)?];
        let in_order = matches!(d.op, Op::LTJ | Op::LEJ);
        let is_seldom = match in_order {
            true => both != [Is::Nobody; 2],
            false => !both.contains(&Is::Nobody),
        };
        if is_seldom {
            b.set_cold_block(rest);
        }
        let mut tags = Vec::new();
        for r in &open {
            tags.push(self.look(b, *r)?.0);
        }
        if let [one, other] = tags[..] {
            let alike = b.create_block();
            let are = b.ins().icmp(IntCC::Equal, one, other);
            b.ins().brif(are, alike, rest);
            b.switch_to_block(alike);
        }
        let known = [d.a, d.b_u].map(|r| self.picture.regs[r as usize].what.tag());
        // Beside a number that is known the other one is asked first whether it is of that kind.
        let kinds = match known.contains(&Some(value::FLOAT)) {
            true => [value::FLOAT, value::INT],
            false => [value::INT, value::FLOAT],
        };
        for kind in kinds {
            // If it is of the other one, both are put in order as floats.
            let is_mixed = known.iter().flatten().any(|is| *is != kind);
            if is_mixed && !in_order {
                continue;
            }
            let (own, on) = (b.create_block(), b.create_block());
            let is = b.ins().icmp_imm_s(IntCC::Equal, tags[0], i64::from(kind));
            b.ins().brif(is, own, on);
            let was = self.picture.clone();
            b.switch_to_block(own);
            for r in &open {
                if self.what(*r)?.tag().is_none() {
                    let (_, bits) = self.look(b, *r)?;
                    let v = narrowed(b, kind, bits);
                    self.is_seen_as(*r, What::of(kind, v));
                }
            }
            self.compares(b, d, (next, target))?;
            self.picture = was;
            self.filled = false;
            b.switch_to_block(on);
        }
        b.ins().jump(rest, &[]);
        b.switch_to_block(rest);
        self.compares(b, d, (next, target))
    }

    /// The same by one way, whatever the two are.
    fn compares(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (next, target): (u32, u32),
    ) -> Made<()> {
        let pc = d.pc;
        if matches!(d.op, Op::LTJ | Op::LEJ) && self.are_floats(d)? {
            let of = |w: &Self, r: u32| match w.is(r) {
                Ok(Is::Number(tag)) => tag,
                _ => value::FLOAT,
            };
            let (p, q) = (of(self, d.a), of(self, d.b_u));
            let x = self.get(b, pc, Of::Reg(d.a), p)?;
            let y = self.get(b, pc, Of::Reg(d.b_u), q)?;
            let (x, y) = (self.float(b, x)?, self.float(b, y)?);
            let how = match d.op {
                Op::LEJ => FloatCC::LessThanOrEqual,
                _ => FloatCC::LessThan,
            };
            let holds = b.ins().fcmp(how, x, y);
            let (yes, no) = (b.create_block(), b.create_block());
            b.ins().brif(holds, yes, no);
            // Two that are in order are no NaN.
            b.switch_to_block(no);
            let nan = b.ins().fcmp(FloatCC::Unordered, x, y);
            self.leave_if(b, nan, pc, false);
            let on = b.create_block();
            b.ins().jump(on, &[]);
            self.comes_to(b, next, on)?;
            self.comes_to(b, target, yes)?;
            self.filled = true;
            return Ok(());
        }
        let (x, y) = (Of::Reg(d.a), Of::Reg(d.b_u));
        match self.compare(b, d, x, y)? {
            Some(yes) => match d.op {
                Op::NEJ => self.branch(b, yes, next, target),
                _ => self.branch(b, yes, target, next),
            },
            None => self.by_the_runtime(b, d),
        }
    }

    /// The two registers, as they are where the block at `pc` begins, that a comparison is of in front
    /// of which there's hardly anything in that block.
    fn compares_at(&self, pc: u32) -> Option<[u32; 2]> {
        // Where each register that is written in front of it has its value from.
        let mut from: Vec<(u32, Option<u32>)> = Vec::new();
        let mut at = pc;
        for _ in 0..=BEFORE {
            let d = self.g.code.get(at as usize).copied().flatten()?;
            let turns = self.g.flow.loop_heads.contains(&at) || self.g.is_sealed(at);
            let is_met = at != pc && self.g.flow.leaders.binary_search(&at).is_ok();
            let does = matches!(self.g.plan.how(at), How::Native) && self.is_plain(at);
            if turns || is_met || !does {
                return None;
            }
            let was = |r: u32| match from.iter().rev().find(|(of, _)| *of == r) {
                Some((_, was)) => *was,
                None => Some(r),
            };
            match d.op {
                Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ => {
                    let both = [was(d.a)?, was(d.b_u)?];
                    return both.iter().all(|r| !self.is_shared(*r)).then_some(both);
                }
                Op::NOP | Op::STEPS => {}
                Op::MOV if !self.is_shared(d.a) && !self.is_shared(d.b_u) => {
                    let of = was(d.b_u);
                    from.push((d.a, of));
                }
                Op::LOADNULL | Op::LOADBOOL => from.push((d.a, None)),
                _ => return None,
            }
            at += d.width;
        }
        None
    }

    /// Whether the way from here doesn't come together with the others at `pc`, or goes past what stands
    /// there.
    fn goes_apart_at(&self, pc: u32) -> bool {
        let knows = |both: [u32; 2]| kinds_known(&self.picture, both).is_some();
        self.leads_past(pc).is_some() || self.compares_at(pc).is_some_and(knows)
    }

    /// The jump in the block at `to` and where it leads, if there's nothing else in that and the way from
    /// here has something of its own to go by behind it. It makes the jump by itself then: who comes
    /// together there forgets what only one of them knows.
    pub(super) fn leads_apart(&self, to: u32) -> Option<(u32, u32)> {
        let (jump, on) = self.only_leads_on(to)?;
        let is = self.goes_apart_at(on) || self.leads_apart(on).is_some();
        is.then_some((jump, on))
    }

    /// Of the ways to the block at `pc`, if that is a comparison of two numbers and some of them
    /// know of both which kind they are and others don't, or know another: those who do, for each
    /// two kinds together. The others stay.
    pub(super) fn those_who_know(&mut self, pc: u32) -> Vec<Vec<Way>> {
        let Some(both) = self.compares_at(pc) else {
            return Vec::new();
        };
        let Entry::Occupied(mut ways) = self.ways.entry(pc) else {
            return Vec::new();
        };
        let knows = |way: &Way| match way.unseen {
            true => None,
            false => kinds_known(&way.picture, both),
        };
        let first = ways.get().first().and_then(knows);
        if ways.get().iter().all(|way| knows(way) == first) {
            return Vec::new();
        }
        let mut sorts: Vec<(Kinds2, Vec<Way>)> = Vec::new();
        let mut others = Vec::new();
        for way in ways.insert(Vec::new()) {
            match knows(&way) {
                None => others.push(way),
                Some(kinds) => match sorts.iter_mut().find(|(of, _)| *of == kinds) {
                    Some((_, its)) => its.push(way),
                    None => sorts.push((kinds, vec![way])),
                },
            }
        }
        match others.is_empty() {
            true => drop(ways.remove()),
            false => drop(ways.insert(others)),
        }
        sorts.into_iter().map(|(_, ways)| ways).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tried::{given_by, shown, walked};
    use crate::ir::{End, Function, IntCC, Op as Does, Step, Type, Value};
    use cig_native::value::{FLOAT, INT};
    use cig_native::Rule;

    /// How many questions about the kind of a value somebody is asked who brings two numbers of
    /// `kind`, that are in no order if they are asked for one, from where `f` begins to where it
    /// comes back.
    fn asked(f: &Function, kind: u8) -> usize {
        let is_kind = |v: &Value| f.type_of(*v) == Type::I8;
        let mut block = f.filled().next().expect("a block is filled");
        let mut asked = 0;
        for _ in 0..f.blocks() {
            let end = f.steps_of(block).next_back().expect("a block has an end");
            block = match f.step(end).0 {
                Step::End(End::Jump(to, _)) => *to,
                Step::End(End::Branch(c, yes, no)) => {
                    let (is, about_a_kind) = match given_by(f, *c) {
                        Step::Op(Does::IntCmp(IntCC::Equal, x, y)) if is_kind(x) && is_kind(y) => {
                            (true, true)
                        }
                        Step::Op(Does::IntCmpImm(IntCC::Equal, x, n)) if is_kind(x) => {
                            (*n == i64::from(kind), true)
                        }
                        Step::Op(Does::IntCmp(IntCC::Equal | IntCC::SignedLessThan, ..)) => {
                            (false, false)
                        }
                        Step::Op(Does::FloatCmp(..)) => (false, false),
                        _ => (!f.is_cold(*yes), false),
                    };
                    asked += usize::from(about_a_kind);
                    if is {
                        *yes
                    } else {
                        *no
                    }
                }
                _ => return asked,
            };
        }
        panic!("it goes round and round\n{}", shown(f));
    }

    /// Two floats are compared as such, and where the variable stays what it was nobody writes it:
    /// it lies in a word, and would go back there from the float, which the next turn waits for.
    /// What it's given in the other case is the word of the other one.
    #[test]
    fn a_number_that_stays_is_left_where_it_lies() {
        let all = [
            (
                "the_largest",
                "roll m = xs[0]\nfor x in xs { if x > m { m = x } }\nsnuff m",
            ),
            (
                "the_smallest",
                "roll m = xs[0]\nfor x in xs { if x < m { m = x } }\nsnuff m",
            ),
            (
                "over_zero",
                "roll m = 0\nfor x in xs { if m < x { m = x } }\nsnuff m",
            ),
            (
                "the_last_over",
                "roll m = xs[0]\nfor x in xs { if x >= n { m = x } }\nsnuff m",
            ),
            (
                "the_two_largest",
                "roll a = xs[0]\nroll b = xs[1]\n\
                 for x in xs { if x > a { b = a; a = x } else if x > b { b = x } }\nsnuff a - b",
            ),
        ];
        for (name, does) in all {
            let src = format!(
                "pull {name}(xs, n) {{\n{does}\n}}\n\
                 exhale {name}(json.parse(\"[1, 2.5, 0.5]\"), 1.5)\n"
            );
            let f = walked(&src, name, Rule::Loops);
            for arch in [cig_native::Arch::X86_64, cig_native::Arch::Aarch64] {
                let back = crate::flint::floats_for_bits(&f, arch);
                assert_eq!(back, 0, "{name}, {arch:?}\n{}", shown(&f));
            }
        }
    }

    /// Two values of which nobody knows anything are asked whether they are of one kind, and which
    /// that is. Behind that each comparison of them knows.
    #[test]
    fn who_knows_both_kinds_is_asked_no_more() {
        let all = [
            // One after the other, a jump between them.
            (
                "one_by_one",
                "if a == b { snuff 0 }\nif a < b { snuff -1 }\nif a > b { snuff 1 }\nsnuff 2",
            ),
            (
                "one_or_the_other",
                "if a < b { snuff 1 } else if b < a { snuff 2 } else if a != b { snuff 3 }\nsnuff 4",
            ),
            // Beside a number that is known, of the one kind or the other.
            ("beside_an_int", "if a < 5 { snuff 0 }\nsnuff 2"),
            ("beside_a_float", "if a >= 1.5 { snuff 0 }\nsnuff 2"),
            // Under other names.
            (
                "by_another_name",
                "if a == b { snuff 0 }\nstick c = b\nif a < c { snuff -1 }\nsnuff 2",
            ),
        ];
        for (name, does) in all {
            let src = format!(
                "pull {name}(a, b) {{\n{does}\n}}\n\
                 for x in [1, 2.5, \"c\"] {{ exhale {name}(x, x) }}\n"
            );
            let f = walked(&src, name, Rule::Every);
            let asks = (asked(&f, INT), asked(&f, FLOAT));
            let are = match name {
                "beside_an_int" => (1, 2),
                "beside_a_float" => (2, 1),
                _ => (2, 3),
            };
            assert_eq!(asks, are, "{name}\n{}", shown(&f));
        }
    }
}
