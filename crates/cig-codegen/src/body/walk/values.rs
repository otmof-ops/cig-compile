// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Values: what a register has, asked where nobody has asked yet, and the checks that
//! leave the body where it is something else.

use super::*;

/// How many texts of the program are read where a function begins, at the most.
const MOST_READ: usize = 32;

impl Walk<'_> {
    /// What register `r` holds.
    pub(super) fn what(&self, r: u32) -> Made<What> {
        match self.picture.regs[r as usize].what {
            What::Dead => Err(format!("R{r} is read at {}, which nobody wrote", self.here)),
            what => Ok(what),
        }
    }

    /// More is known of what `r` holds: `what`. So it is of every register that
    /// has the same, and of every field.
    pub(super) fn is_seen_as(&mut self, r: u32, what: What) {
        let was = self.picture.regs[r as usize].what;
        if let (What::Any(..), Some(v)) = (was, payload(what)) {
            self.unasked.insert(v.index(), was);
            for field in &mut self.picture.fields {
                if field.holds == Holds::This(was) {
                    field.holds = Holds::This(what);
                }
            }
            for item in &mut self.picture.items {
                if item.holds == Holds::This(was) {
                    item.holds = Holds::This(what);
                }
            }
            for known in &mut self.picture.keys {
                if known.holds == Holds::This(was) {
                    known.holds = Holds::This(what);
                }
            }
            for (known, _) in &mut self.picture.bytes {
                if *known == was {
                    *known = what;
                }
            }
            for unheld in &mut self.picture.unheld {
                if *unheld == was {
                    *unheld = what;
                }
            }
        }
        for (n, reg) in self.picture.regs.iter_mut().enumerate() {
            let same = n == r as usize || reg.what == was && was != What::Unseen;
            if same {
                reg.null_of = match (what, reg.what) {
                    (What::Null, What::Null) => reg.null_of,
                    (What::Null, was) => Some(was),
                    _ => None,
                };
                reg.what = what;
                if reg.stored {
                    reg.owns = what.may_own();
                }
            }
        }
    }

    /// The tag and the payload of a register, looked at where nobody has.
    pub(super) fn look(&mut self, b: &mut Builder, r: u32) -> Made<(Value, Value)> {
        let what = self.what(r)?;
        if what != What::Unseen {
            return Ok(self.parts(b, what));
        }
        let frame = b.use_var(self.frame);
        let tag = b.ins().load(types::I8, frame, Self::slot(r) + TAG);
        let bits = b.ins().load(types::I64, frame, Self::slot(r) + PAYLOAD);
        if self.picture.regs[r as usize].is_new {
            self.made.insert(bits);
        }
        self.is_seen_as(r, What::Any(tag, bits));
        Ok((tag, bits))
    }

    pub(super) fn parts(&mut self, b: &mut Builder, what: What) -> (Value, Value) {
        let tag = |b: &mut Builder, tag: u8| b.ins().iconst(types::I8, i64::from(tag));
        match what {
            What::Null | What::Unseen | What::Dead => {
                let zero = self.int(b, 0);
                (tag(b, value::NULL), zero)
            }
            What::Bool(v) => {
                let bits = b.ins().uextend(types::I64, v);
                (tag(b, value::BOOL), bits)
            }
            What::Int(v) => (tag(b, value::INT), v),
            What::Float(v) => {
                let bits = b.ins().bitcast(types::I64, v);
                (tag(b, value::FLOAT), bits)
            }
            What::Block(is, v) => (tag(b, is), v),
            What::Any(tag, bits) => (tag, bits),
        }
    }

    pub(super) fn int(&mut self, b: &mut Builder, n: i64) -> Value {
        let v = match self.everywhere.get(&(value::INT, n as u64)) {
            Some(v) => *v,
            None => b.ins().iconst(types::I64, n),
        };
        self.constants.insert(v.index(), n);
        v
    }

    pub(super) fn bool(&mut self, b: &mut Builder, is: bool) -> Value {
        let v = match self.everywhere.get(&(value::BOOL, u64::from(is))) {
            Some(v) => *v,
            None => b.ins().iconst(types::I8, i64::from(is)),
        };
        self.others.insert(v.index(), u64::from(is));
        v
    }

    /// The constants that the code names are made where the function begins. A loop
    /// may go on with one that not every way to it has seen.
    pub(super) fn make_constants(&mut self, b: &mut Builder) {
        let mut all: BTreeSet<(u8, u64)> = [0, 1].map(|n| (value::INT, n)).into();
        all.extend([0, 1].map(|is| (value::BOOL, is)));
        for d in self.g.code.iter().flatten().filter(|d| d.op == Op::LOADINT) {
            all.insert((value::INT, i64::from(d.b_s) as u64));
        }
        all.extend(self.g.f.constants.iter().filter_map(|k| match k {
            Constant::Int(n) => Some((value::INT, *n as u64)),
            Constant::Float(n) => Some((value::FLOAT, n.to_bits())),
            _ => None,
        }));
        for (tag, bits) in all {
            let v = match tag {
                value::INT => b.ins().iconst(types::I64, bits as i64),
                value::BOOL => b.ins().iconst(types::I8, bits as i64),
                _ => b.ins().f64const(f64::from_bits(bits)),
            };
            self.everywhere.insert((tag, bits), v);
        }
    }

    /// The texts of the program that a loop goes on with are read there too, so the loop
    /// knows each for what it is, and a comparison with one has its bytes in the code. The
    /// bytecode loads them in front of the loop. Of more than [`MOST_READ`] the others are
    /// texts like any in the loops: whoever calls the function pays for each that is read.
    pub(super) fn read_texts(&mut self, b: &mut Builder) -> Made<()> {
        let loads = self.g.code.iter().flatten();
        let loads = loads.filter(|d| d.op == Op::LOADK).filter(|d| {
            let text = texts::known_text(self.g.f, Some(d.b_u));
            text.is_some_and(texts::is_in_the_code)
        });
        let loads: Vec<(u32, u32, u32)> = loads.map(|d| (d.pc, d.a, d.b_u)).collect();
        if loads.is_empty() {
            return Ok(());
        }
        // Where each loop begins and ends, what it writes in a turn, and from which register
        // on it writes them all.
        let starts: BTreeSet<u32> = self.loops.iter().map(|(start, _)| *start).collect();
        let turns = starts.into_iter().map(|start| {
            let (mut own, mut above) = (BTreeSet::new(), u32::MAX);
            for its in self.turn(start).map(typed::writes) {
                own.extend(its.regs.iter().map(|(r, _)| *r));
                above = above.min(its.above.unwrap_or(u32::MAX));
            }
            (start..self.loop_end(start), own, above)
        });
        let turns: Vec<(std::ops::Range<u32>, BTreeSet<u32>, u32)> = turns.collect();
        let goes_on = |(pc, r, _): &&(u32, u32, u32)| {
            turns.iter().any(|(own, writes, above)| {
                let writes = r >= above || writes.contains(r);
                !own.contains(pc) && self.is_live(own.start, *r) && !writes
            })
        };
        let all: BTreeSet<u32> = loads.iter().filter(goes_on).map(|(.., k)| *k).collect();
        for k in all.into_iter().take(MOST_READ) {
            if let What::Block(_, text) = self.konst(b, k)? {
                self.read.insert(k, text);
            }
        }
        Ok(())
    }

    /// The constants that registers hold wherever the loop at `head` begins ([`loaded`]).
    pub(super) fn loaded_before(&self, head: u32) -> loaded::Known {
        let all = || loaded::loaded(self.g.code, self.g.flow, &self.g.f.constants);
        let all = self.g.loaded.get_or_init(all);
        all.get(&head).cloned().unwrap_or_default()
    }

    /// The value of `loaded`, if it was made where the function begins: every number, and the
    /// texts that a loop goes on with ([`Walk::read_texts`]).
    pub(super) fn made_before(&mut self, loaded: Loaded) -> Option<What> {
        let number = |w: &Self, tag: u8, bits: u64| w.everywhere.get(&(tag, bits)).copied();
        let constant = match loaded {
            Loaded::Null => return Some(What::Null),
            Loaded::Natural => return None,
            Loaded::Bool(is) => Constant::Bool(is),
            Loaded::Int(n) => Constant::Int(n),
            Loaded::Constant(k) => match self.g.f.constants.get(k as usize)? {
                Constant::Str(_) => return Some(What::Block(value::STR, *self.read.get(&k)?)),
                number => number.clone(),
            },
        };
        match constant {
            Constant::Int(n) => {
                let v = number(self, value::INT, n as u64)?;
                self.constants.insert(v.index(), n);
                Some(What::Int(v))
            }
            Constant::Bool(is) => {
                let v = number(self, value::BOOL, u64::from(is))?;
                self.others.insert(v.index(), u64::from(is));
                Some(What::Bool(v))
            }
            Constant::Float(n) => {
                let v = number(self, value::FLOAT, n.to_bits())?;
                self.others.insert(v.index(), n.to_bits());
                Some(What::Float(v))
            }
            _ => None,
        }
    }

    /// Whether `v` is a constant that is made where the function begins.
    pub(super) fn is_everywhere(&self, v: Value) -> bool {
        let mut all = self.everywhere.values().chain(self.read.values());
        all.any(|made| *made == v)
    }

    /// The payload of register `r`, which is a value of `tag`: the body leaves at
    /// `pc` where it is not.
    pub(super) fn as_one(&mut self, b: &mut Builder, pc: u32, r: u32, tag: u8) -> Made<Value> {
        let what = self.what(r)?;
        if what.tag() == Some(tag) {
            return match payload(what) {
                Some(v) => Ok(v),
                None => Ok(self.int(b, 0)),
            };
        }
        if what.tag().is_some() {
            // Never what it is expected to be: whatever comes, the body leaves here. What
            // the instruction still makes is never run.
            let yes = b.ins().iconst(types::I8, 1);
            self.leave_if(b, yes, pc, true);
            self.picture.is_over = true;
            return Ok(match type_of(tag) {
                types::F64 => b.ins().f64const(0.0),
                types::I8 => b.ins().iconst(types::I8, 0),
                _ => self.int(b, 0),
            });
        }
        if what == What::Unseen {
            // The payload is read as wide as it is.
            let frame = b.use_var(self.frame);
            let is = b.ins().load(types::I8, frame, Self::slot(r) + TAG);
            self.has_to_be(b, pc, is, tag);
            let v = b.ins().load(type_of(tag), frame, Self::slot(r) + PAYLOAD);
            self.is_seen_as(r, What::of(tag, v));
            return Ok(v);
        }
        let (is, bits) = self.look(b, r)?;
        self.has_to_be(b, pc, is, tag);
        let v = narrowed(b, tag, bits);
        self.is_seen_as(r, What::of(tag, v));
        Ok(v)
    }

    /// The code goes on with a value of the tag beside each of these operands, which
    /// nobody knows. With any other it goes on in the block's second version, where
    /// the instruction at `pc` takes whatever comes. False where that is being made,
    /// or where one of them can't be of its tag.
    pub(super) fn goes_on_with(&mut self, b: &mut Builder, pc: u32, of: &[(Of, u8)]) -> Made<bool> {
        let mut asked: Vec<(u32, u8)> = Vec::new();
        for (of, tag) in of {
            if self.is_aside || !self.kinds_of(*of)?.may_be(kinds_with(*tag)) {
                return Ok(false);
            }
            match of {
                Of::Reg(r) if self.what(*r)?.tag().is_none() && !asked.contains(&(*r, *tag)) => {
                    asked.push((*r, *tag));
                }
                _ => {}
            }
        }
        let mut seen = Vec::new();
        for (r, tag) in asked {
            let (is, bits) = self.look(b, r)?;
            seen.push((r, tag, is, bits));
        }
        let sure = self.met(pc, of);
        let how = if sure { IntCC::NotEqual } else { IntCC::Equal };
        let said = match &seen[..] {
            [] => return Ok(true),
            [(_, tag, is, _)] => b.ins().icmp_imm_s(how, *is, i64::from(*tag)),
            all => {
                let mut odd: Option<Value> = None;
                for (_, tag, is, _) in all {
                    let other = b.ins().bxor_imm_s(*is, i64::from(*tag));
                    odd = Some(match odd {
                        None => other,
                        Some(so_far) => b.ins().bor(so_far, other),
                    });
                }
                let odd = odd.ok_or("nothing is asked")?;
                b.ins().icmp_imm_s(how, odd, 0)
            }
        };
        match sure {
            true => self.leave_if(b, said, pc, true),
            false => self.or_aside(b, said, pc),
        }
        for (r, tag, _, bits) in seen {
            let v = narrowed(b, tag, bits);
            self.is_seen_as(r, What::of(tag, v));
        }
        Ok(true)
    }

    /// Whether runs met one kind of thing where the instruction at `pc` is
    /// ([`Sites::is_sure`]). What takes whatever comes leaves with nothing.
    pub(super) fn is_sure(&self, pc: u32) -> bool {
        !self.is_aside && self.g.sites.is_sure(pc)
    }

    /// [`Walk::is_sure`], and each of these operands was of the tag beside it.
    pub(super) fn met(&self, pc: u32, of: &[(Of, u8)]) -> bool {
        let d = self.g.code.get(pc as usize).copied().flatten();
        let Some(d) = d.filter(|_| self.is_sure(pc)) else {
            return false;
        };
        let seen = self.g.seen(&d);
        of.iter().all(|(of, tag)| match of {
            Of::Reg(r) => {
                let mut its = seen.iter().filter(|(of, _)| of == r).peekable();
                its.peek().is_some() && its.all(|(_, kinds)| *kinds == kinds_with(*tag))
            }
            Of::Const(_) => true,
        })
    }

    /// [`Walk::is_sure`], and what the instruction read were ints or floats.
    pub(super) fn met_numbers(&self, pc: u32) -> bool {
        let d = self.g.code.get(pc as usize).copied().flatten();
        let seen = d.filter(|_| self.is_sure(pc)).map(|d| self.g.seen(&d));
        let is_number = |kinds: &Kinds| [Kinds::INT, Kinds::FLOAT].contains(kinds);
        seen.is_some_and(|seen| !seen.is_empty() && seen.iter().all(|(_, of)| is_number(of)))
    }

    /// [`Walk::or_aside`], but that the body leaves at `pc` where it was `sure`.
    pub(super) fn or_away(&mut self, b: &mut Builder, fine: Value, pc: u32, sure: bool) {
        if !sure {
            return self.or_aside(b, fine, pc);
        }
        let other = b.ins().icmp_imm_s(IntCC::Equal, fine, 0);
        self.leave_if(b, other, pc, true);
    }

    /// Where `fine`, the code goes on. Where not, it goes on in the block's second
    /// version, with the instruction at `pc`, of which nothing was done.
    pub(super) fn or_aside(&mut self, b: &mut Builder, fine: Value, pc: u32) {
        let (on, other) = (b.create_block(), b.create_block());
        b.set_cold_block(other);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(fine, on, other);
        b.switch_to_block(other);
        self.goes_aside(b, pc);
        b.switch_to_block(on);
    }

    /// The body leaves at `pc` where a tag is another one than was expected.
    pub(super) fn has_to_be(&mut self, b: &mut Builder, pc: u32, is: Value, tag: u8) {
        let other = b.ins().icmp_imm_s(IntCC::NotEqual, is, i64::from(tag));
        self.leave_if(b, other, pc, true);
    }

    /// The body leaves at `pc`, in a block that seldom runs: a guess was wrong.
    pub(super) fn guessed_wrong(&mut self, b: &mut Builder, pc: u32) {
        let out = b.create_block();
        b.set_cold_block(out);
        b.ins().jump(out, &[]);
        self.exits.push(Exit {
            block: out,
            pc,
            picture: self.picture.of_a_way_out(self.g.audits),
            counts: true,
        });
    }

    /// The body leaves at `pc` where `no`: a guess failed there or, if it isn't `guessed`,
    /// the bytecode has an error.
    pub(super) fn leave_if(&mut self, b: &mut Builder, no: Value, pc: u32, guessed: bool) {
        let counts = guessed || self.g.flow.catches(pc);
        self.leave_where(b, no, pc, counts);
    }

    /// The body leaves at `pc` where `no`, and nothing went wrong: the steps end there, or
    /// it's the interpreter's turn.
    pub(super) fn hand_over_if(&mut self, b: &mut Builder, no: Value, pc: u32) {
        self.leave_where(b, no, pc, false);
    }

    /// The body leaves at `pc` where `no`, and the runtime counts that if it `counts`.
    fn leave_where(&mut self, b: &mut Builder, no: Value, pc: u32, counts: bool) {
        let on = b.create_block();
        if b.is_cold() {
            b.set_cold_block(on);
        }
        // Another way out of the same instruction with the same registers is this one. One
        // that nobody reads again is nothing to it, unless its value is written home on the way out,
        // and but for a build that audits itself: that looks into every place.
        let in_hand = &self.picture.unwritten;
        let leaves_alike = |exit: &&Exit| {
            let (one, other) = (&exit.picture.regs, &self.picture.regs);
            let mut regs = (0u32..).zip(one.iter().zip(other));
            one.len() == other.len()
                && regs.all(|(r, (one, other))| {
                    let is_told = one.counted || other.counted || self.is_live(pc, r);
                    let is_told = is_told || in_hand.contains(&r);
                    !(is_told || self.g.audits) || one.leaves_as(other)
                })
        };
        let same = |exit: &&Exit| {
            (exit.pc, exit.counts) == (pc, counts)
                && leaves_alike(exit)
                // (Two that differ in this alone are there where a way aside finds a last holder
                // gone, and nothing that may stand between two halves takes one.)
                && exit.picture.unheld == self.picture.unheld
                && exit.picture.unwritten == self.picture.unwritten
                && exit.picture.ahead == self.picture.ahead
        };
        let mut last = self.exits.iter().enumerate().rev().take(8);
        if let Some(n) = last.find(|(_, exit)| same(exit)).map(|(n, _)| n) {
            // It takes for a number what both ways to it do, and for a list of values. So it does with
            // what was answered on the way, which a build that audits itself holds to what is there.
            let (now, out) = (&self.picture, &mut self.exits[n]);
            out.picture.numbers.retain(|tag| now.numbers.contains(tag));
            out.picture.plain.retain_mut(|known| {
                let is = now.is_plain(known.block);
                known.for_good &= is == Some(true);
                is.is_some()
            });
            out.picture.truths.retain(|told| now.truths.contains(told));
            out.picture.bytes.retain(|known| now.bytes.contains(known));
            // What a call in place was lent is put where the call has it, and what lies there goes
            // first ([`Walk::give`]). If one of the ways has left something there, the exit looks.
            for lent in self.g.one.map_or(&[][..], |one| one.due(pc)) {
                let r = lent.to as usize;
                let reg = &mut out.picture.regs[r];
                if self.picture.regs[r].owns && !reg.owns {
                    *reg = Reg {
                        likely: Kinds::ANY,
                        ..Reg::LEFT
                    };
                }
            }
            b.ins().brif(no, out.block, on);
            b.switch_to_block(on);
            return;
        }
        let out = b.create_block();
        b.set_cold_block(out);
        self.exits.push(Exit {
            block: out,
            pc,
            picture: self.picture.of_a_way_out(self.g.audits),
            counts,
        });
        b.ins().brif(no, out, on);
        b.switch_to_block(on);
    }
}

/// The code goes on in a block of its own where `yes`, and in `no` where not.
pub(super) fn only_if(b: &mut Builder, yes: Value, no: Block) {
    let on = b.create_block();
    if b.is_cold() {
        b.set_cold_block(on);
    }
    b.ins().brif(yes, on, no);
    b.switch_to_block(on);
}

/// A number's float: of the int that `bits` is where it `is_int`.
pub(super) fn as_float(b: &mut Builder, is_int: Value, bits: Value) -> Value {
    let of_int = b.ins().fcvt_from_sint(bits);
    let float = b.ins().bitcast(types::F64, bits);
    b.ins().select(is_int, of_int, float)
}

/// One holder more of the block at `at`.
pub(super) fn one_more(b: &mut Builder, at: Value) {
    let holders = b.ins().load(types::I64, at, COUNT);
    let more = b.ins().iadd_imm_s(holders, 1);
    b.ins().store(more, at, COUNT);
}

/// The payload of a value of `tag` from its eight bytes.
pub(super) fn narrowed(b: &mut Builder, tag: u8, bits: Value) -> Value {
    match type_of(tag) {
        types::F64 => b.ins().bitcast(types::F64, bits),
        types::I8 => b.ins().ireduce(types::I8, bits),
        _ => bits,
    }
}
