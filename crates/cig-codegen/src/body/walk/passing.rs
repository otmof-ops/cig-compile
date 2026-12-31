// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A value that moves takes its holder along (decision 0054).
//!
//! Whoever stores a value counts a holder more for it, and one less for what lay there. Where a
//! value goes from one place to another, both are of the same one, and nobody has to count:
//!
//! - **The place that gives it up lent it to a register** that is read again, as in
//!   `t = xs[i]; xs[i] = y`. The register has the holder from there on ([`Taker::Reg`]). Its own place
//!   gets the value where somebody may look there ([`Picture::unwritten`]), and often the register
//!   gives it away before that.
//! - **Another place has got it a moment ago**, as in `a.next = b.next; b.next = null`. Between the
//!   two there is one holder for two places ([`Picture::unheld`]), and only instructions that let go
//!   of nothing and ask nobody ([`Walk::lets_nothing_go`]). Every way out of them counts first, and
//!   so does every way that comes together with another.
//! - **The register that a value is stored from has done with it**, or the one that lent it to that
//!   one has ([`Walk::giver`]).

use super::holders::DEEP;
use super::*;
use crate::ir::CheckedOp;

/// How many instructions are looked at for the one that writes over a value's old place.
const SOON: usize = 16;

/// Who has the holder of a value whose place gets another one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Taker {
    /// Another place, which was given the value without one ([`Picture::unheld`]).
    Place,
    /// The register that was lent it: its own place has the value from there on.
    Reg(u32),
}

impl Walk<'_> {
    /// Each value that some place was given without a holder gets one.
    pub(super) fn count_the_unheld(&mut self, b: &mut Builder) {
        for what in std::mem::take(&mut self.picture.unheld) {
            self.count(b, what);
        }
    }

    /// The places of the registers that hold something which nobody has written there get it, but
    /// for those of `but`.
    pub(super) fn write_the_unwritten(&mut self, b: &mut Builder, but: &[u32]) {
        let all = std::mem::take(&mut self.picture.unwritten);
        let (stay, due): (Vec<u32>, Vec<u32>) = all.into_iter().partition(|r| but.contains(r));
        self.picture.unwritten = stay;
        for r in due {
            self.write(b, r);
        }
    }

    /// Somebody is about to look into the place of register `r`, and it has been written by now. If
    /// not, there is no body.
    pub(super) fn is_written_home(&mut self, r: u32) {
        if self.picture.unwritten.contains(&r) {
            self.refuses(format!("R{r}'s place is read, and nobody has written it"));
        }
    }

    /// Register `r` is lent a value by a place that gives it up, and has its holder from here on. Its
    /// own place gets it when somebody may look there. If something older lies there that goes, and so
    /// it's written at once.
    fn takes_it(&mut self, b: &mut Builder, next: u32, r: u32) {
        let reg = &mut self.picture.regs[r as usize];
        if reg.owns || b.is_cold() {
            reg.counted = true;
            return self.store(b, next, r);
        }
        (reg.stored, reg.owns) = (true, reg.what.may_own());
        self.picture.unwritten.push(r);
    }

    /// Register `to` was given what `from` has by an instruction that goes on at `next`. If nobody
    /// reads `from` again, and its holder isn't written yet, it is the other one's.
    pub(super) fn goes_along(&mut self, next: u32, from: u32, to: u32) {
        let mut waits = self.picture.unwritten.iter();
        let n = waits.position(|r| *r == from);
        let is_free = from != to && !self.picture.regs[to as usize].owns;
        let Some(n) = n.filter(|_| is_free && !self.is_live(next, from)) else {
            return;
        };
        self.picture.unwritten[n] = to;
        self.picture.regs[from as usize] = Reg {
            owns: false,
            ..Reg::DEAD
        };
        let reg = &mut self.picture.regs[to as usize];
        (reg.stored, reg.owns) = (true, reg.what.may_own());
        (reg.by, reg.from) = (By::Nobody, None);
        for reg in &mut self.picture.regs {
            if reg.by == By::Place(from) {
                reg.by = By::Place(to);
            }
        }
    }

    /// Something is about to go. That may be the one holder of a value that two places have, and
    /// so all of them have been counted by now ([`Walk::lets_nothing_go`]). If one hasn't, there
    /// is no body.
    pub(super) fn all_are_held(&mut self) {
        if !self.picture.unheld.is_empty() {
            self.refuses("something goes while a value lies where nobody has counted it".into());
        }
    }

    /// The place that holds `old` is about to get something else, by an instruction that goes on at
    /// `next`: who has the old value's holder from there on, if anybody needs one. Nothing goes
    /// then, and whoever was lent it from there is lent it by somebody else.
    pub(super) fn who_takes(&mut self, next: u32, old: Holds) -> Option<Taker> {
        let old = old.what().filter(|old| old.may_own())?;
        let waits = self.picture.unheld.iter().position(|what| *what == old);
        let taker = match waits {
            Some(n) => {
                self.picture.unheld.remove(n);
                Taker::Place
            }
            None => {
                let is_lent = |r: &u32| {
                    let reg = &self.picture.regs[*r as usize];
                    let by = matches!(reg.by, By::Item | By::Field(_) | By::Nobody);
                    reg.what == old && by && reg.is_lent() && !reg.counted
                };
                let mut all = (0..self.g.flow.reg_count).filter(is_lent);
                Taker::Reg(all.find(|r| self.is_live(next, *r))?)
            }
        };
        // As [`Reg::root`] says it of the taker.
        let root = match old {
            What::Block(_, at) => Some(at),
            _ => None,
        };
        for r in 0..self.g.flow.reg_count {
            if taker == Taker::Reg(r) || !self.hangs_on(r, old) {
                continue;
            }
            let reg = &mut self.picture.regs[r as usize];
            (reg.by, reg.from) = match taker {
                Taker::Reg(q) if reg.what == old => (By::Place(q), root),
                Taker::Reg(_) => (reg.by, root),
                Taker::Place => (By::Nobody, None),
            };
        }
        Some(taker)
    }

    /// Whether register `r` is lent `what` by a field, an item or nobody knows whom, or something
    /// that was reached by way of it.
    fn hangs_on(&self, r: u32, what: What) -> bool {
        let reg = &self.picture.regs[r as usize];
        if !reg.may_lose_it() || reg.counted {
            return false;
        }
        let mut at = reg.what.at();
        for _ in 0..DEEP {
            let Some(block) = at else { return false };
            if what.at() == at {
                return true;
            }
            at = self.out_of.get(&block.index()).map(|(of, _)| *of);
        }
        false
    }

    /// The value `what`, which register `r` has, is stored at `at` by the instruction `d`, and nothing
    /// goes from there: what `had` says of the older value owns nothing, or `taker` has its holder.
    pub(super) fn moves_in(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (at, had): (Value, Older),
        (r, what): (u32, What),
        taker: Option<Taker>,
    ) {
        let next = d.pc + d.width;
        // What waits in the place of the one who takes it goes, and that may hold anything.
        let is_quiet = match taker {
            Some(Taker::Reg(r)) => !self.picture.regs[r as usize].owns,
            Some(Taker::Place) | None => true,
        };
        if is_quiet && self.can_wait(next, r, what) {
            self.picture.unheld.push(what);
        } else {
            self.holds_too(b, next, Some(r), what);
        }
        self.put_over(b, what, at, had);
        if let Some(Taker::Reg(r)) = taker {
            self.takes_it(b, next, r);
        }
    }

    /// Whether `what`, which register `r` has and an instruction that goes on at `next` stores, needs no
    /// holder of its own for now: the place where it lies gets something else soon, and it has the
    /// holder of that one then.
    pub(super) fn can_wait(&self, next: u32, r: u32, what: What) -> bool {
        let needs_one = what.may_own() && !self.picture.is_a_number(what);
        let needs_one = needs_one && self.is_held_without(what);
        needs_one && self.giver(next, r, what).is_none() && self.is_over_soon(next, what)
    }

    /// The register whose place gives its holder of `what` to whoever gets the value from register
    /// `r`: that one, or the one that lent it. Nobody reads either from `next` on.
    ///
    /// None where it would hold itself then, and nobody else would have it ([`Walk::is_held_without`]).
    pub(super) fn giver(&self, next: u32, r: u32, what: What) -> Option<u32> {
        if !self.is_held_without(what) {
            return None;
        }
        self.lender(r, what, |r| self.is_live(next, r))
    }

    /// Whether the list or the map that gets `what` just now is held by something that `what` doesn't
    /// lead to, as far as anybody can say.
    ///
    /// `r = x.v; r.back = x`, and nobody reads `x` again. If its register gave the holder away `x` would
    /// be held by what it holds, and by nothing else, while `r` is still read. The runtime looks for
    /// such rings (cig-script's decision 0050), knows of no register that is only lent something, and
    /// would let go of this one. So whoever is lent something hangs on a holder that isn't in there: a
    /// register's place, or whoever called.
    fn is_held_without(&self, what: What) -> bool {
        let Some(reg) = self.into.map(|r| &self.picture.regs[r as usize]) else {
            return true;
        };
        if reg.what.at().is_some() && reg.what.at() == what.at() {
            return false;
        }
        match reg.by {
            _ if !reg.is_lent() => true,
            By::Always | By::Place(_) => true,
            By::Item | By::Field(_) => reg.from.is_some() && reg.from != what.at(),
            By::Nobody => false,
        }
    }

    /// The register whose place has the holder of `what`, which register `r` has: that one, or one
    /// that it is lent it from. There's none if one of them `is_read` again.
    pub(super) fn lender(&self, r: u32, what: What, is_read: impl Fn(u32) -> bool) -> Option<u32> {
        let mut r = r;
        for _ in 0..DEEP {
            let reg = &self.picture.regs[r as usize];
            if !what.may_own() || reg.what != what || is_read(r) {
                return None;
            }
            match reg.by {
                _ if reg.stored => return Some(r),
                By::Place(of) if of != r => r = of,
                _ => return None,
            }
        }
        None
    }

    /// Whether a field or an item that is known to hold `what` gets something else soon: by an
    /// instruction from `from` on, with nothing in front of it but what lets go of nothing.
    fn is_over_soon(&self, from: u32, what: What) -> bool {
        // Nobody looks for the place of a value that has none.
        let is = |holds: Holds| holds == Holds::This(what);
        let picture = &self.picture;
        let lies = picture.items.iter().any(|item| is(item.holds))
            || picture.fields.iter().any(|field| is(field.holds));
        if !lies {
            return false;
        }
        // What the registers have there that are written on the way. Nobody knows that of all.
        let mut now: BTreeMap<u32, What> = BTreeMap::new();
        let mut pc = from;
        for _ in 0..SOON {
            let is_met = self.g.flow.leaders.binary_search(&pc).is_ok();
            let Some(d) = self.g.code.get(pc as usize).copied().flatten() else {
                return false;
            };
            let has = |r: u32| match now.get(&r) {
                Some(what) => *what,
                None => self.picture.regs[r as usize].what,
            };
            let holds = self.place_of(&d, &has);
            let is_store = matches!(d.op, Op::SETFIELD | Op::SETINDEX);
            if is_met || !self.is_native(pc) {
                return false;
            }
            if is_store && holds == Some(Holds::This(what)) {
                return true;
            }
            if !self.lets_nothing_go(&d, &has) {
                return false;
            }
            let gives = match d.op {
                Op::MOV => has(d.b_u),
                Op::GETFIELD | Op::GETINDEX => holds.and_then(Holds::what).unwrap_or(What::Dead),
                Op::LOADNULL => What::Null,
                _ => self.is_worked_out(&d, &has).map_or(What::Dead, What::Int),
            };
            for (r, _) in typed::writes(&d).regs {
                now.insert(r, gives);
            }
            pc += d.width;
        }
        false
    }

    /// The int that `d` puts into its register, if that's one of the program's, or a sum that the way
    /// here has worked out: the index of an item is read before the item, and again to write it.
    fn is_worked_out(&self, d: &DecodedInstr, has: &dyn Fn(u32) -> What) -> Option<Value> {
        let int = |n: i64| self.everywhere.get(&(value::INT, n as u64)).copied();
        let of = |r: u32| match has(r) {
            What::Int(v) => Some(v),
            _ => None,
        };
        let op = match d.op {
            Op::LOADINT => return int(i64::from(d.b_s)),
            Op::ADD | Op::ADDK => CheckedOp::Add,
            Op::SUB | Op::SUBK => CheckedOp::Sub,
            _ => return None,
        };
        let by = match d.op {
            Op::ADD | Op::SUB => of(d.c)?,
            _ => match self.g.f.constants.get(d.c as usize)? {
                Constant::Int(n) => int(*n)?,
                _ => return None,
            },
        };
        self.worked_out(op, of(d.b_u)?, by)
    }

    fn is_native(&self, pc: u32) -> bool {
        matches!(self.g.plan.how(pc), How::Native)
    }

    /// What the field or the item holds that `d` reads or writes, where the picture knows it. `has`
    /// says what the registers have there.
    fn place_of(&self, d: &DecodedInstr, has: &dyn Fn(u32) -> What) -> Option<Holds> {
        let (of, by) = match d.op {
            Op::SETFIELD => (d.a, d.b_u),
            Op::SETINDEX => (d.a, d.b_u),
            Op::GETFIELD | Op::GETINDEX => (d.b_u, d.c),
            _ => return None,
        };
        match (d.op, has(of)) {
            (Op::SETFIELD | Op::GETFIELD, What::Block(value::MAP, map)) => {
                let field = self.field_of(map, self.name(by))?;
                (!field.or_nowhere).then_some(field.holds)
            }
            (Op::SETINDEX | Op::GETINDEX, What::Block(value::LIST, list)) => {
                let What::Int(index) = has(by) else {
                    return None;
                };
                let mut items = self.picture.items.iter();
                let is = |item: &&Item| item.block == list && self.is_same(item.index, index);
                items.find(is).map(|item| item.holds)
            }
            _ => None,
        }
    }

    /// Whether `d` lets go of nothing on its ordinary way, and asks of nothing how many hold it. (Where
    /// it leaves, or the runtime does it, all is counted first.) `has` says what the registers have
    /// there.
    pub(super) fn lets_nothing_go(&self, d: &DecodedInstr, has: &dyn Fn(u32) -> What) -> bool {
        let pc = d.pc;
        let is_its_own = !self.g.left_out.contains(&pc)
            && self.g.one.is_none_or(|one| {
                // What a call in place is given on a way aside takes the place of something older. If
                // that's known it goes in front of the instruction.
                let mut given = one.read(pc).iter().chain(one.framed(pc));
                let goes = given.any(|lent| {
                    let reg = &self.picture.regs[lent.to as usize];
                    reg.owns && !reg.is_left()
                });
                let does_a_part = one.part(pc).is_some() || one.asks_for(pc).is_some();
                !goes && !does_a_part && one.begins_to_turn(pc).is_none()
            });
        // A list that a number is written over goes at once ([`Walk::set`]). What a register had
        // before its last value waits.
        let is_free = |r: u32| {
            let reg = &self.picture.regs[r as usize];
            !self.is_shared(r) && !(reg.owns && reg.what.may_own())
        };
        let is_number = |r: u32| matches!(has(r), What::Int(_) | What::Float(_));
        let writes = typed::writes(d);
        if !is_its_own || writes.above.is_some() || !writes.regs.iter().all(|(r, _)| is_free(*r)) {
            return false;
        }
        match d.op {
            _ if self.g.flow.names.ended_at(pc).is_some() => true,
            Op::NOP | Op::STEPS | Op::LOADNULL | Op::LOADINT | Op::LOADBOOL | Op::LOADK => true,
            Op::MOV => !self.is_shared(d.b_u),
            Op::GETFIELD => true,
            Op::GETINDEX => has(d.b_u).tag() == Some(value::LIST),
            Op::ADD | Op::SUB | Op::MUL => is_number(d.b_u) && is_number(d.c),
            Op::ADDK | Op::SUBK | Op::MULK => is_number(d.b_u),
            Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ | Op::TEST | Op::TESTN | Op::JMP => true,
            Op::SETFIELD | Op::SETINDEX => self.place_of(d, has).is_some_and(|holds| {
                let waits = holds
                    .what()
                    .is_some_and(|x| self.picture.unheld.contains(&x));
                waits || !self.older(holds).may_own()
            }),
            _ => self.g.flow.is_nothing(d),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tried::{made_by, on_the_way, walked};
    use super::*;
    use crate::ir::{IntImmOp, Op as Does, Step};

    /// How often the body of `name`, a function of the script `src`, writes how many hold something,
    /// on the ways that mostly run.
    fn counts(src: &str, name: &str) -> usize {
        let f = walked(src, name, Rule::Every);
        // A count is read, gets one more or one less, and is written there.
        let is_count = |step: &&Step| {
            let Step::Op(Does::Store(v, to, COUNT)) = step else {
                return false;
            };
            let Some(Does::IntImmOp(IntImmOp::Add, had, 1 | -1)) = made_by(&f, *v) else {
                return false;
            };
            matches!(made_by(&f, *had), Some(Does::Load(_, from, COUNT)) if from == to)
        };
        on_the_way(&f).filter(is_count).count()
    }

    /// Records in a list, whose fields have a record each, too.
    const DATA: &str = "stick a = {v: 1, next: {v: 2, next: null}}\n\
        stick b = {v: 3, next: {v: 4, next: null}}\n\
        stick l = [a, b, {v: 5, next: null}]\n\
        stick o = {x: {v: 6, next: null}, y: {v: 7, next: null}, z: {v: 8, next: null}}\n";

    #[test]
    fn nobody_counts_a_value_that_moves() {
        let all = [
            ("swaps_two(l, i, j) { stick was = l[i]; l[i] = l[j]; l[j] = was }", "l, 0, 1", 0),
            // The index is worked out once more between the halves.
            (
                "neighbors(l, i) { stick was = l[i]; l[i] = l[i + 1]; l[i + 1] = was }",
                "l, 0",
                0,
            ),
            ("goes_round(o) { stick x = o.x; o.x = o.y; o.y = o.z; o.z = x }", "o", 0),
            // The first of a chain goes, and the second one has two places for a moment.
            (
                "takes_one(l, i) { stick top = l[i]; if top == null { snuff null }; l[i] = top.next; \
                 top.next = null; snuff top }",
                "l, 0",
                0,
            ),
            // The caller holds what it hands over, and the list needs a holder of its own. Nobody knows
            // what `one.next` had, and that goes.
            (
                "puts_one(l, i, one) { stick top = l[i]; one.next = top; l[i] = one }",
                "l, 0, {v: 9, next: null}",
                2,
            ),
            // Nobody reads the old value again, and it goes.
            ("lets_go(o) { o.x = o.y; o.y = null }", "o", 1),
            // `too` takes the item's holder, and gives it away where the other name of it is stored. So
            // it's `y` that is counted, and what `o.x` had.
            (
                "by_two_names(l, o, y) { stick was = l[0]; roll too = was; l[0] = y; \
                 stick v = too.v; o.x = was; snuff v == 2 }",
                "l, o, [1]",
                2,
            ),
            // Between the halves somebody asks what it is, and it's still the same one.
            (
                "asks_meanwhile(l) { stick u = l[0]; stick x = l[1]; l[0] = x; stick v = x.v; \
                 l[1] = u; snuff v == 2 }",
                "[a, 1, \"x\", b]",
                0,
            ),
        ];
        for (f, args, n) in all {
            let name = f.split('(').next().expect("a name");
            let src = format!("{DATA}pull {f}\n{name}({args})\nexhale l, o\n");
            assert_eq!(counts(&src, name), n, "{f}");
        }
    }

    /// What one function gives another one puts away, and both lie in place: the value goes through
    /// three registers, and none of them writes it home. (The VM may come into the function that
    /// calls the two behind the first one, so there the places know less of each other.)
    #[test]
    fn nor_where_it_goes_through_functions_in_place() {
        let src = format!(
            "{DATA}\
             pull first_of(l, i) {{ stick top = l[i]; l[i] = top.next; top.next = null; snuff top }}\n\
             pull in_front(l, i, one) {{ stick top = l[i]; one.next = top; l[i] = one }}\n\
             pull goes_over(l, i, j) {{ in_front(l, j, first_of(l, i)) }}\n\
             pull moves_one(l) {{ goes_over(l, 0, 1) }}\n\
             moves_one(l)\nexhale l\n"
        );
        assert_eq!(counts(&src, "moves_one"), 0);
    }

    /// Something is made between the two halves of the move, and the runtime may look for rings then:
    /// each place has a holder of its own by that time.
    #[test]
    fn whoever_looks_between_two_halves_finds_a_holder_for_each_place() {
        let of = |between: &str| {
            let name = if between.is_empty() {
                "at_once"
            } else {
                "with_a_list"
            };
            let src = format!(
                "{DATA}pull {name}(l, i, j) {{ stick was = l[i]; l[i] = l[j]; {between}l[j] = was; \
                 snuff was }}\nexhale {name}(l, 0, 1), l\n"
            );
            counts(&src, name)
        };
        // What it gives back is a holder more in both.
        assert_eq!(of(""), 1);
        assert!(of("stick made = [i]; made.push(j); ") > 2);
    }
}
