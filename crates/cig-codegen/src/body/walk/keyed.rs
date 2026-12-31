// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What a map has under a text: `m[k]`, `m[k] = v`, `m.has(k)`, `m.get(k)` and `m.inc(k)`.
//!
//! The runtime says once where the value lies ([`cig_native::Helpers::at_key`]), and the
//! picture remembers it until some map may have got a key or lost one. So
//! `if m.has(k) { m[k] += 1 }` looks for the key once, and what comes of it is read and written
//! as a field is.
//!
//! **A key is known by its block.** Two texts of the same letters are two keys to the picture,
//! and the runtime is asked for each. The block of a text that somebody reads isn't given to
//! another one, and a text that grows where it lies is another value from there on. So as long
//! as a register can name the key, it is the one that was asked for.
//!
//! **Nobody is lent a value from under a key.** It would have to be held before any field of
//! any map is written, since nobody can say which one it is. Most often it's a number.

use super::*;
use cig_native::layout::{BY_KEY, GET, HAS, INC, NOT_BY_KEY, NO_KEY, SET};

/// So many keys are remembered at the most.
const REMEMBERED: usize = 16;

/// Of so many other maps it's asked at the most whether they are the one that is written.
const OTHERS: usize = 2;

/// So far behind a write somebody looks for the next read of a field.
const AHEAD: u32 = 200;

impl Walk<'_> {
    /// Whether register `map` is a map and `key` a text, as far as anybody can say.
    pub(super) fn is_by_key(&self, map: Of, key: Of) -> Made<bool> {
        let is = |of: Of, tag: u8| -> Made<bool> {
            let likely = match of {
                Of::Reg(r) => tag_but_null(self.picture.regs[r as usize].likely),
                Of::Const(_) => None,
            };
            Ok(self.tag_of_operand(of)?.or(likely) == Some(tag))
        };
        Ok(is(map, value::MAP)? && is(key, value::STR)?)
    }

    /// The operand `of`, which has to be of the kind `tag`: the body leaves at `pc` where it
    /// isn't.
    pub(super) fn one_of(&mut self, b: &mut Builder, pc: u32, of: Of, tag: u8) -> Made<Value> {
        match of {
            Of::Reg(r) => self.as_one(b, pc, r, tag),
            Of::Const(_) => match self.whole_of(b, of)? {
                What::Block(is, at) if is == tag => Ok(at),
                _ => Err("a constant of another kind".to_string()),
            },
        }
    }

    /// The runtime is asked for the key, for what `how` says. The body leaves at `pc` where it
    /// can't say.
    fn looks_for(&mut self, b: &mut Builder, pc: u32, how: u32, of: (Value, Value)) -> Value {
        self.nobody_borrows(b, of.0);
        let how = b.ins().iconst(types::I32, i64::from(how));
        let at = self.helper(b, HLP_AT_KEY, self.at_key_sig, &[how, of.0, of.1]);
        let other = b.ins().icmp_imm_s(IntCC::Equal, at, NOT_BY_KEY as i64);
        self.leave_if(b, other, pc, true);
        at
    }

    /// Where the value under `key` lies in the map at `block`, if there is one.
    fn under(&mut self, b: &mut Builder, pc: u32, how: u32, of: (Value, Value)) -> Keyed {
        let known = self.picture.keys.iter().find(|x| (x.block, x.key) == of);
        if let Some(known) = known.copied() {
            self.audit_keyed(b, known);
            return known;
        }
        Keyed {
            block: of.0,
            key: of.1,
            at: self.looks_for(b, pc, how, of),
            is_there: false,
            holds: Holds::Nobody,
        }
    }

    /// The other maps that something is known of, where `d` is about to write to the one at `block`
    /// by a key: those of which a field is known that is read again behind it, before the loop's
    /// next turn. The code asks whether one of them is that very map, and goes on in the second
    /// version if so. So what is known of them stays, whatever the key is.
    ///
    /// A body that holds what the runs met has no second version, and one for this alone made the
    /// first compile of a script that reads a log a fifth longer. So it leaves there, as with any
    /// other guess that fails. And where no run came by, or that guess has failed, nobody asks,
    /// and what was known is forgotten.
    ///
    /// `if not m.has(o.k) { m[o.k] = [] }` is such a place. Without this nobody would know behind it
    /// that `o.k` is the text it was.
    ///
    /// Nothing of `d` may be done yet: the second version begins with it.
    fn others_stay(&mut self, b: &mut Builder, d: &DecodedInstr, block: Value) -> Vec<Value> {
        let mut others: Vec<Value> = Vec::new();
        let next = d.pc + d.width;
        if self.is_aside || self.g.sites.is_passed_by(d.pc, next) {
            return others;
        }
        // The registers with another map that a field is known of.
        let known = |what: What| match what {
            What::Block(value::MAP, of) if of != block => {
                let mut all = self.picture.fields.iter();
                all.any(|field| field.block == of).then_some(of)
            }
            _ => None,
        };
        let regs = (0u32..).zip(&self.picture.regs);
        let mut maps: BTreeMap<u32, Value> = regs
            .filter_map(|(r, reg)| Some((r, known(reg.what)?)))
            .collect();
        let around = self.loops.iter().filter(|(a, z)| (*a..*z).contains(&d.pc));
        let end = around.map(|(_, z)| *z).min().unwrap_or(u32::MAX);
        let end = end.min(next.saturating_add(AHEAD));
        for pc in next..end {
            if maps.is_empty() {
                break;
            }
            let Some(it) = self.g.code.get(pc as usize).copied().flatten() else {
                continue;
            };
            if let (Op::GETFIELD, Some(of)) = (it.op, maps.get(&it.b_u)) {
                let is_known = self.field_of(*of, self.name(it.c)).is_some();
                if is_known && !others.contains(of) {
                    others.push(*of);
                }
            }
            let its = typed::writes(&it);
            maps.retain(|r, _| {
                let is_written = its.regs.iter().any(|(x, _)| x == r);
                !is_written && its.above.is_none_or(|above| *r < above)
            });
        }
        others.truncate(OTHERS);
        let sure = self.is_sure(d.pc);
        for other in &others {
            let is_another = b.ins().icmp(IntCC::NotEqual, *other, block);
            self.or_away(b, is_another, d.pc, sure);
        }
        others
    }

    /// Some map got a key, and what lies in it may have moved. It's none of those that `stay`
    /// ([`Walk::others_stay`]): what is known of them is as true as it was.
    fn a_key_more(&mut self, stay: &[Value]) {
        self.picture.maps.retain(|x| stay.contains(&x.block));
        self.picture.fields.retain(|x| stay.contains(&x.block));
        self.picture.keys.retain(|x| stay.contains(&x.block));
    }

    /// The same as [`Walk::under`], and a key that isn't there is made, with what `how` puts under
    /// it. Then no other value of any map is known to lie where it lay, but in those that `stay`.
    fn made_under(
        &mut self,
        b: &mut Builder,
        (pc, how): (u32, u32),
        of: (Value, Value),
        stay: &[Value],
    ) -> Keyed {
        let known = self.picture.keys.iter().find(|x| (x.block, x.key) == of);
        let at = match known.copied() {
            Some(known) if known.is_there => {
                self.audit_keyed(b, known);
                return known;
            }
            Some(known) => {
                self.audit_keyed(b, known);
                let at = b.declare_var(ADDRESS);
                b.def_var(at, known.at);
                let (makes, on) = (b.create_block(), b.create_block());
                if b.is_cold() {
                    b.set_cold_block(makes);
                    b.set_cold_block(on);
                }
                let none = b.ins().icmp_imm_s(IntCC::Equal, known.at, NO_KEY as i64);
                b.ins().brif(none, makes, on);
                b.switch_to_block(makes);
                let made = self.looks_for(b, pc, how, of);
                b.def_var(at, made);
                b.ins().jump(on, &[]);
                b.switch_to_block(on);
                b.use_var(at)
            }
            None => self.looks_for(b, pc, how, of),
        };
        self.a_key_more(stay);
        Keyed {
            block: of.0,
            key: of.1,
            at,
            is_there: true,
            holds: Holds::Nobody,
        }
    }

    /// This is known of a key now. If somebody wrote what is under it, any other key and any
    /// field of any map may be the same one, but for the maps that `stay`.
    fn now_under(&mut self, now: Keyed, is_written: Option<&[Value]>) {
        if let Some(stay) = is_written {
            let fields = self.picture.fields.iter_mut();
            for field in fields.filter(|x| !stay.contains(&x.block)) {
                field.holds = Holds::Nobody;
            }
            let keys = self.picture.keys.iter_mut();
            for known in keys.filter(|x| !stay.contains(&x.block)) {
                known.holds = Holds::Nobody;
            }
        }
        let is = |x: &Keyed| (x.block, x.key) == (now.block, now.key);
        self.picture.keys.retain(|x| !is(x));
        if self.picture.keys.len() >= REMEMBERED {
            self.picture.keys.remove(0);
        }
        self.picture.keys.push(now);
    }

    /// The code goes on where `answer` is true. If a map said so that it has a key, that is
    /// there. (Another question about the same key has another place, so an answer from before
    /// the key went says nothing of it.)
    pub(super) fn said_yes(&mut self, answer: Value) {
        if let Some(of) = self.answers.get(&answer.index()) {
            let mut all = self.picture.keys.iter_mut();
            if let Some(known) = all.find(|x| (x.block, x.key, x.at) == *of) {
                known.is_there = true;
            }
        }
    }

    /// The keys that each of the ways `own` to `pc` knows the place of by itself, though not the
    /// same one: `if not m.has(k) { m[k] = [] }` has it from the question on the one way, and from
    /// the writing on the other. `head` has those already that all of them know alike. Nobody asks
    /// for one whose map or key no register and no field has any more.
    pub(super) fn placed_by_each(
        &self,
        b: &mut Builder,
        pc: u32,
        own: &[&Way],
        head: &Head,
    ) -> Vec<(Keyed, Variable)> {
        let regs = (0u32..).zip(&head.regs);
        let read = regs.filter(|(r, _)| self.is_live(pc, *r));
        let mut read: Vec<What> = read.map(|(_, (reg, _))| reg.what).collect();
        read.extend(head.fields.iter().filter_map(|field| field.holds.what()));
        let is_read = |tag: u8, v: Value| read.contains(&What::Block(tag, v));
        let mut all = Vec::new();
        for first in &own[0].picture.keys {
            let is = |x: &&Keyed| (x.block, x.key) == (first.block, first.key);
            let wanted = is_read(value::MAP, first.block) && is_read(value::STR, first.key);
            if !wanted || head.keys.iter().any(|x| is(&x)) {
                continue;
            }
            let mut here = *first;
            let by_all = own[1..].iter().all(|way| {
                let same = way.picture.keys.iter().find(is);
                if let Some(same) = same {
                    here.holds = self.by_both(here.holds, same.holds);
                    here.is_there &= same.is_there;
                }
                same.is_some()
            });
            if by_all {
                all.push((here, b.declare_var(ADDRESS)));
            }
        }
        all
    }

    /// Some field of some map was written.
    pub(super) fn nobody_knows_what_is_under_a_key(&mut self) {
        for known in &mut self.picture.keys {
            known.holds = Holds::Nobody;
        }
    }

    /// In a build that audits: the runtime says the same as when it was asked, and what was
    /// said to lie there does.
    fn audit_keyed(&mut self, b: &mut Builder, known: Keyed) {
        if !self.g.audits {
            return;
        }
        let how = b.ins().iconst(types::I32, i64::from(BY_KEY));
        let args = [how, known.block, known.key];
        let at = self.helper(b, HLP_AT_KEY, self.at_key_sig, &args);
        let other = b.ins().icmp(IntCC::NotEqual, at, known.at);
        self.is_so(b, other);
        if known.is_there {
            self.audit_holds(b, known.at, known.holds);
        }
    }

    /// `m[k]` of a map and a text. One that isn't there is an error, which is the bytecode's
    /// to raise.
    pub(super) fn item_by_key(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let block = self.one_of(b, pc, Of::Reg(d.b_u), value::MAP)?;
        let key = self.one_of(b, pc, Of::Reg(d.c), value::STR)?;
        let mut it = self.under(b, pc, BY_KEY, (block, key));
        if !it.is_there {
            let none = b.ins().icmp_imm_s(IntCC::Equal, it.at, NO_KEY as i64);
            self.leave_if(b, none, pc, false);
            it.is_there = true;
        }
        let likely = match self.is_aside {
            true => Kinds::ANY,
            false => self.g.leaves(pc),
        };
        let what = match it.holds {
            Holds::This(what) => what,
            holds => self.read(b, pc, it.at, likely, holds),
        };
        it.holds = Holds::This(what);
        self.now_under(it, None);
        self.count(b, what);
        self.gives_what_it_holds(b, next, d.a, what, likely);
        Ok(())
    }

    /// Register `r` gets `what`, which was counted for it if it owns memory.
    fn gives_what_it_holds(
        &mut self,
        b: &mut Builder,
        next: u32,
        r: u32,
        what: What,
        likely: Kinds,
    ) {
        match what.may_own() {
            true => self.gets(b, next, r, what, likely),
            false => self.set(b, next, r, what, likely),
        }
    }

    /// `m[k] = v` of a map and a text.
    pub(super) fn set_by_key(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let block = self.one_of(b, pc, Of::Reg(d.a), value::MAP)?;
        let key = self.one_of(b, pc, Of::Reg(d.b_u), value::STR)?;
        self.look_if_unseen(b, d.c)?;
        let what = self.what(d.c)?;
        let stay = self.others_stay(b, d, block);
        let it = self.made_under(b, (pc, SET), (block, key), &stay);
        let had = self.older(it.holds);
        if had.may_own() {
            self.hold_what_may_go(b, (pc, next), [d.a, d.b_u, d.c].into_iter());
        }
        self.replaces(b, d, (it.at, had), what, (Some(d.c), None));
        let holds = Holds::This(what);
        self.now_under(Keyed { holds, ..it }, Some(&stay));
        Ok(())
    }

    /// `m.has(k)`, `m.get(k)`, `m.get(k, other)`, `m.inc(k)` and `m.inc(k, n)` with an int, of a
    /// map and a text. False with nothing made for any other call, and where the program puts
    /// a function of its own under that name in some map.
    pub(super) fn method_by_key(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<bool> {
        if !matches!(d.op, Op::CALLM | Op::CALLM_L) {
            return Ok(false);
        }
        let how = match self.named(d.b_u) {
            "has" => HAS,
            "get" => GET,
            "inc" => INC,
            _ => return Ok(false),
        };
        let may_be_its_own = self.g.reach.name(self.named(d.b_u)).may_be(Kinds::FUNCTION);
        let Some(asks) = crate::alone::call_of(self.g.f, d).filter(|_| !may_be_its_own) else {
            return Ok(false);
        };
        let of = |arg: &Operand| match arg {
            Operand::Reg(r) => Of::Reg(u32::from(*r)),
            Operand::Const(k) => Of::Const(u32::from(*k)),
        };
        let args: Vec<Of> = asks.args.iter().map(of).collect();
        let (map, key, third) = match args[..] {
            [map, key] => (map, key, None),
            [map, key, third] => (map, key, Some(third)),
            _ => return Ok(false),
        };
        if !self.is_by_key(map, key)? {
            return Ok(false);
        }
        let by_an_int = |of: Of| -> Made<bool> { Ok(self.tag_of_operand(of)? == Some(value::INT)) };
        if how == INC && !third.map_or(Ok(true), by_an_int)? {
            return Ok(false);
        }
        let (pc, next) = (d.pc, d.pc + d.width);
        let of = (
            self.one_of(b, pc, map, value::MAP)?,
            self.one_of(b, pc, key, value::STR)?,
        );
        match how {
            HAS => {
                let it = self.under(b, pc, how, of);
                self.now_under(it, None);
                let is = b.ins().icmp_imm_s(IntCC::NotEqual, it.at, NO_KEY as i64);
                self.answers.insert(is.index(), (it.block, it.key, it.at));
                self.set(b, next, d.a, What::Bool(is), Kinds::BOOL);
            }
            GET => self.get_by_key(b, d, of, third)?,
            _ => self.inc_by_key(b, d, of, third)?,
        }
        Ok(true)
    }

    /// `m.get(k)`, which is null or `other` where the map has no such key.
    fn get_by_key(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        of: (Value, Value),
        other: Option<Of>,
    ) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let other = match other {
            Some(other) => self.whole_of(b, other)?,
            None => What::Null,
        };
        let it = self.under(b, pc, GET, of);
        self.now_under(it, None);
        let gives = (b.declare_var(types::I8), b.declare_var(types::I64));
        let [there, none, on] = [(); 3].map(|()| b.create_block());
        if b.is_cold() {
            for block in [there, none, on] {
                b.set_cold_block(block);
            }
        }
        let is = b.ins().icmp_imm_s(IntCC::NotEqual, it.at, NO_KEY as i64);
        b.ins().brif(is, there, none);
        b.switch_to_block(there);
        let tag = b.ins().load(types::I8, it.at, TAG);
        let bits = b.ins().load(types::I64, it.at, PAYLOAD);
        b.def_var(gives.0, tag);
        b.def_var(gives.1, bits);
        b.ins().jump(on, &[]);
        b.switch_to_block(none);
        let (tag, bits) = self.parts(b, other);
        b.def_var(gives.0, tag);
        b.def_var(gives.1, bits);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let what = What::Any(b.use_var(gives.0), b.use_var(gives.1));
        self.count(b, what);
        self.gives_what_it_holds(b, next, d.a, what, self.g.leaves(pc));
        Ok(())
    }

    /// `m.inc(k)` and `m.inc(k, by)`, where an int lies: the sum goes there, and is what the
    /// call gives. Where something else lies or the sum is no int the body leaves, and the
    /// bytecode does it.
    fn inc_by_key(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        of: (Value, Value),
        by: Option<Of>,
    ) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let by = match by.map(|by| self.whole_of(b, by)).transpose()? {
            None => self.int(b, 1),
            Some(What::Int(by)) => by,
            Some(_) => return Err("a number to add that is none".to_string()),
        };
        let stay = self.others_stay(b, d, of.0);
        let it = self.made_under(b, (pc, INC), of, &stay);
        let n = match it.holds {
            Holds::This(What::Int(n)) => n,
            _ => {
                let tag = b.ins().load(types::I8, it.at, TAG);
                self.has_to_be(b, pc, tag, value::INT);
                b.ins().load(types::I64, it.at, PAYLOAD)
            }
        };
        let (sum, over) = b.ins().sadd_overflow(n, by);
        self.leave_if(b, over, pc, false);
        b.ins().store(sum, it.at, PAYLOAD);
        let holds = Holds::This(What::Int(sum));
        self.now_under(Keyed { holds, ..it }, Some(&stay));
        self.set(b, next, d.a, What::Int(sum), Kinds::INT);
        Ok(())
    }
}
