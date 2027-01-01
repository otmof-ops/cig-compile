// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Arithmetic, and the functions of numbers.

use super::*;
use crate::ir::CheckedOp;

/// So many sums are remembered at the most: what is reckoned again is soon.
const SUMS: usize = 32;

impl Walk<'_> {
    /// Whether `d` compares two numbers of which one is a float.
    pub(super) fn are_floats(&self, d: &DecodedInstr) -> Made<bool> {
        let of = |r: u32| -> Made<Option<u8>> {
            Ok(match self.is(r)? {
                Is::Number(tag) => Some(tag),
                _ => None,
            })
        };
        let (x, y) = (of(d.a)?, of(d.b_u)?);
        Ok(x.is_some() && y.is_some() && (x, y) != (Some(value::INT), Some(value::INT)))
    }

    pub(super) fn arithmetic(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        x: Of,
        y: Of,
    ) -> Made<()> {
        if let Some(does) = self.rounds(d) {
            if self.divides_and_rounds(b, d, (x, y), does)? {
                return Ok(());
            }
        }
        let text = Is::Another(value::STR);
        match (self.is_of(x)?, self.is_of(y)?) {
            // Beside a text only another has a sum.
            (p, q)
                if [p, q].contains(&text)
                    && [p, q].iter().all(|is| [text, Is::Nobody].contains(is))
                    && x == Of::Reg(d.a)
                    && matches!(d.op, Op::ADD | Op::ADDK) =>
            {
                self.grows(b, d, y)
            }
            (Is::Another(_), _) | (_, Is::Another(_)) => self.by_the_runtime(b, d),
            (Is::Number(p), Is::Number(q)) => {
                if (p, q) != (value::INT, value::INT) && matches!(d.op, Op::MOD | Op::MODK) {
                    return self.by_the_runtime(b, d);
                }
                let x = self.get(b, d.pc, x, p)?;
                let y = self.get(b, d.pc, y, q)?;
                self.reckon(b, d, x, y)
            }
            (Is::Number(value::FLOAT), _) | (_, Is::Number(value::FLOAT))
                if !matches!(d.op, Op::MOD | Op::MODK) =>
            {
                let (x, y) = (self.as_a_float(b, d.pc, x)?, self.as_a_float(b, d.pc, y)?);
                self.reckon(b, d, What::Float(x), What::Float(y))
            }
            // Numbers of which nobody knows whether they are ints are floats, if the program has any
            // that get here.
            (p, q)
                if !self.is_aside
                    && self.g.seen.is_some()
                    && self.has_floats(d.pc)
                    && [p, q].contains(&Is::Either)
                    && [p, q]
                        .iter()
                        .all(|is| matches!(is, Is::Either | Is::Number(_)))
                    && !matches!(d.op, Op::MOD | Op::MODK) =>
            {
                let (x, y) = self.takes_floats(b, d.pc, x, y)?;
                self.reckon(b, d, What::Float(x), What::Float(y))
            }
            // Where the program is seen to have both, both are done here.
            (p, q)
                if ![p, q].contains(&Is::Either)
                    && self.goes_on_with(b, d.pc, &[(x, value::INT), (y, value::INT)])? =>
            {
                let x = self.get(b, d.pc, x, value::INT)?;
                let y = self.get(b, d.pc, y, value::INT)?;
                self.reckon(b, d, x, y)
            }
            _ => self.mixed(b, d, x, y),
        }
    }

    /// Whether floats get to the instruction at `pc`, as far as anybody has seen: in the program's
    /// text ([`crate::reach::Reach::has_floats`]), or in its runs. Those out of data are in no text.
    fn has_floats(&self, pc: u32) -> bool {
        let (func, at) = (self.g.function_at(pc), self.g.at(pc).pc);
        let has_met = self
            .g
            .sites
            .at(pc)
            .is_some_and(|(x, y)| [x, y].iter().any(|set| set.has(value::FLOAT)));
        has_met || self.g.reach.has_floats(func, at)
    }

    /// The function that rounds the quotient `d` makes, right behind it, if nobody else reads
    /// that.
    fn rounds(&self, d: &DecodedInstr) -> Option<Number> {
        let next = d.pc + d.width;
        let is_one = matches!(d.op, Op::DIV | Op::DIVK) && !self.is_aside;
        if !is_one || self.g.plan.leaders.binary_search(&next).is_ok() {
            return None;
        }
        let next = self.g.code.get(next as usize).copied().flatten()?;
        let (does, args) = crate::numbers::call_of(self.g.f, &next)?;
        let its = args.iter().all(|arg| *arg == Operand::Reg(d.a as u16));
        let is_last = next.a == d.a || !self.is_live(next.pc + next.width, d.a);
        let goes = matches!(does, Number::Floor | Number::Int) && its && is_last;
        goes.then_some(does)
    }

    /// `x / y` of two ints, rounded as the function behind it does: that finds an int, and so has
    /// nothing to do. False where they are none, as far as anybody knows.
    ///
    /// The program's quotient is a float where `y` leaves a rest. Of an `x` of up to 52 bits it
    /// lies between the same two ints as the exact one, which is at least `1 / y` away from
    /// either. With any other `x`, and with a `y` that isn't above zero, the code goes on aside
    /// and makes the quotient itself.
    fn divides_and_rounds(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (x, y): (Of, Of),
        does: Number,
    ) -> Made<bool> {
        const MOST: i64 = 1 << 52;
        let either = [self.is_of(x)?, self.is_of(y)?].contains(&Is::Either);
        let ints = [(x, value::INT), (y, value::INT)];
        if either || !self.goes_on_with(b, d.pc, &ints)? {
            return Ok(false);
        }
        let sure = self.met(d.pc, &ints);
        let (What::Int(x), What::Int(y)) = (
            self.get(b, d.pc, x, value::INT)?,
            self.get(b, d.pc, y, value::INT)?,
        ) else {
            return Err("two ints that are none".to_string());
        };
        let known = self.constants.get(&y.index()).copied();
        if known.is_some_and(|y| y <= 0) {
            return Ok(false);
        }
        // From zero on, where a shift to the right is a division.
        let up = b.ins().iadd_imm_s(x, MOST);
        let high = b.ins().ushr_imm_u(up, 53);
        let mut fine = b.ins().icmp_imm_s(IntCC::Equal, high, 0);
        if known.is_none() {
            let above = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, y, 0);
            fine = b.ins().band(fine, above);
        }
        self.or_away(b, fine, d.pc, sure);
        let shift = known.filter(|y| y.count_ones() == 1 && *y < MOST);
        let v = if let Some(y) = shift {
            let up = match does {
                // To zero is up, for what lies below it.
                Number::Int => {
                    let below = b.ins().ushr_imm_u(x, 63);
                    let more = b.ins().imul_imm_s(below, y - 1);
                    b.ins().iadd(up, more)
                }
                _ => up,
            };
            let down = b.ins().ushr_imm_u(up, i64::from(y.trailing_zeros()));
            b.ins().iadd_imm_s(down, -(MOST / y))
        } else {
            let v = b.ins().sdiv(x, y);
            match does {
                Number::Int => v,
                _ => {
                    // It's no more than `x`.
                    let (whole, _) = b.ins().smul_overflow(v, y);
                    let left = b.ins().isub(x, whole);
                    let below = b.ins().ushr_imm_u(left, 63);
                    b.ins().isub(v, below)
                }
            }
        };
        self.set(b, d.pc + d.width, d.a, What::Int(v), Kinds::INT);
        Ok(true)
    }

    /// The loop that the instruction at `pc` is in, by its first pc, if it has no others inside. One
    /// that has turns seldom beside those.
    pub(super) fn innermost(&self, pc: u32) -> Option<u32> {
        let around = self.loops.iter().filter(|(a, z)| (*a..*z).contains(&pc));
        let (first, end) = around.min_by_key(|(a, z)| z - a)?;
        let is_inside = |(a, z): &(u32, u32)| first < a && z <= end;
        (!self.loops.iter().any(is_inside)).then_some(*first)
    }

    /// Two numbers that may be ints or floats are taken for floats, where one of them is a float:
    /// what comes of them is one then, and nobody has to ask it. Two ints go on aside, with the
    /// instruction at `pc`, and stay aside until the loop ends that this is in.
    fn takes_floats(&mut self, b: &mut Builder, pc: u32, x: Of, y: Of) -> Made<(Value, Value)> {
        self.seen.bets.extend(self.innermost(pc));
        let (one, other) = (self.whole_of(b, x)?, self.whole_of(b, y)?);
        let ((tx, bx), (ty, _)) = (self.parts(b, one), self.parts(b, other));
        let gives = b.declare_var(types::F64);
        let [float, another, on] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(another);
        if b.is_cold() {
            b.set_cold_block(float);
            b.set_cold_block(on);
        }
        let is = |b: &mut Builder, tag: Value, of: u8| {
            b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(of))
        };
        let is_float = is(b, tx, value::FLOAT);
        b.ins().brif(is_float, float, another);
        b.switch_to_block(float);
        let v = b.ins().bitcast(types::F64, bx);
        b.def_var(gives, v);
        b.ins().jump(on, &[]);
        b.switch_to_block(another);
        let (int, beside) = (is(b, tx, value::INT), is(b, ty, value::FLOAT));
        let fine = b.ins().band(int, beside);
        let sure = self.met(pc, &[(x, value::FLOAT)]) || self.met(pc, &[(y, value::FLOAT)]);
        self.or_away(b, fine, pc, sure);
        let v = b.ins().fcvt_from_sint(bx);
        b.def_var(gives, v);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.picture.is_number(tx);
        let p = b.use_var(gives);
        Ok((p, self.as_a_float(b, pc, y)?))
    }

    /// The operand as a float, which another number becomes beside one: the body
    /// leaves at `pc` where it is no number.
    fn as_a_float(&mut self, b: &mut Builder, pc: u32, of: Of) -> Made<Value> {
        if let Is::Number(tag) = self.is_of(of)? {
            let what = self.get(b, pc, of, tag)?;
            return self.float(b, what);
        }
        let what = self.whole_of(b, of)?;
        let (tag, bits) = self.parts(b, what);
        let gives = b.declare_var(types::F64);
        let [float, other, on] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(other);
        let is = b
            .ins()
            .icmp_imm_s(IntCC::Equal, tag, i64::from(value::FLOAT));
        b.ins().brif(is, float, other);
        b.switch_to_block(float);
        let v = b.ins().bitcast(types::F64, bits);
        b.def_var(gives, v);
        b.ins().jump(on, &[]);
        b.switch_to_block(other);
        self.has_to_be(b, pc, tag, value::INT);
        let v = b.ins().fcvt_from_sint(bits);
        b.def_var(gives, v);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.picture.is_number(tag);
        Ok(b.use_var(gives))
    }

    /// Two operands that may be ints or floats, or something else: ints are added
    /// as ints, other numbers as floats, and anything else is the runtime's.
    fn mixed(&mut self, b: &mut Builder, d: &DecodedInstr, x: Of, y: Of) -> Made<()> {
        let pc = d.pc;
        let is_number = |is: Is| matches!(is, Is::Either | Is::Number(_));
        let are_numbers = is_number(self.is_of(x)?) && is_number(self.is_of(y)?);
        let is_rest = matches!(d.op, Op::MOD | Op::MODK);
        // Or runs met nothing but numbers here, and of a remainder nothing but ints.
        let met = |tag: u8| self.met(pc, &[(x, tag), (y, tag)]);
        let met_numbers = met(value::INT) || !is_rest && self.met_numbers(pc);
        let only_numbers = self.is_aside && are_numbers && !is_rest || met_numbers;
        // The text says that one of them is a number, and nobody knows which. With a number only
        // another number has a sum.
        let gives_one = matches!(d.op, Op::ADD | Op::ADDK) && !only_numbers && {
            let (func, at) = (self.g.function_at(pc), self.g.at(pc).pc);
            let kinds = self.g.reach.leaves(func, at);
            !kinds.is_none() && kinds.or(Kinds::NUMBER) == Kinds::NUMBER
        };
        let (x, y) = (self.whole_of(b, x)?, self.whole_of(b, y)?);
        let is_one = [x, y].iter().any(|what| {
            let is = matches!(what.tag(), Some(value::INT | value::FLOAT));
            is || self.picture.is_a_number(*what)
        });
        let ((tx, bx), (ty, by)) = (self.parts(b, x), self.parts(b, y));
        let gives = (b.declare_var(types::I8), b.declare_var(types::I64));
        // Ints are the likelier ones where nobody knows. With all other ways aside,
        // what is in registers stays there.
        let [ints, rest, floats, miss, on] = [(); 5].map(|()| b.create_block());
        for aside in [rest, floats, miss] {
            b.set_cold_block(aside);
        }
        let is = |b: &mut Builder, tag: Value, one: u8| {
            b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(one))
        };
        let (px, py) = (is(b, tx, value::INT), is(b, ty, value::INT));
        let both = b.ins().band(px, py);
        b.ins().brif(both, ints, rest);

        b.switch_to_block(ints);
        let int = |b: &mut Builder, v: Value| {
            let tag = b.ins().iconst(types::I8, i64::from(value::INT));
            b.def_var(gives.0, tag);
            b.def_var(gives.1, v);
            b.ins().jump(on, &[]);
        };
        let float = |b: &mut Builder, v: Value| {
            let tag = b.ins().iconst(types::I8, i64::from(value::FLOAT));
            let bits = b.ins().bitcast(types::I64, v);
            b.def_var(gives.0, tag);
            b.def_var(gives.1, bits);
            b.ins().jump(on, &[]);
        };
        match d.op {
            Op::MOD | Op::MODK => {
                let left = self.remainder(b, pc, bx, by);
                int(b, left);
            }
            Op::DIV | Op::DIVK => {
                let whole = self.divides(b, pc, bx, by);
                let (exact, part) = (b.create_block(), b.create_block());
                b.set_cold_block(part);
                b.ins().brif(whole, exact, part);
                b.switch_to_block(exact);
                let v = b.ins().sdiv(bx, by);
                int(b, v);
                b.switch_to_block(part);
                let (p, q) = (b.ins().fcvt_from_sint(bx), b.ins().fcvt_from_sint(by));
                let v = b.ins().fdiv(p, q);
                float(b, v);
            }
            op => {
                let (v, over) = match op {
                    Op::ADD | Op::ADDK => b.ins().sadd_overflow(bx, by),
                    Op::SUB | Op::SUBK => b.ins().ssub_overflow(bx, by),
                    _ => b.ins().smul_overflow(bx, by),
                };
                self.leave_if(b, over, pc, false);
                int(b, v);
            }
        }

        b.switch_to_block(rest);
        if matches!(d.op, Op::MOD | Op::MODK) {
            b.ins().jump(miss, &[]);
            b.switch_to_block(floats);
            b.ins().jump(on, &[]);
        } else {
            let number = |b: &mut Builder, tag: Value| {
                let from = b.ins().iadd_imm_s(tag, -i64::from(value::INT));
                b.ins().icmp_imm_s(IntCC::UnsignedLessThan, from, 2)
            };
            let (nx, ny) = (number(b, tx), number(b, ty));
            let numbers = b.ins().band(nx, ny);
            b.ins().brif(numbers, floats, miss);
            b.switch_to_block(floats);
            let (p, q) = (as_float(b, px, bx), as_float(b, py, by));
            let v = match d.op {
                Op::ADD | Op::ADDK => b.ins().fadd(p, q),
                Op::SUB | Op::SUBK => b.ins().fsub(p, q),
                Op::MUL | Op::MULK => b.ins().fmul(p, q),
                _ => {
                    let zero = b.ins().f64const(0.0);
                    let nothing = b.ins().fcmp(FloatCC::Equal, q, zero);
                    self.leave_if(b, nothing, pc, false);
                    b.ins().fdiv(p, q)
                }
            };
            float(b, v);
        }

        b.switch_to_block(miss);
        let next = self.g.code.get((pc + d.width) as usize).copied().flatten();
        let grows = next.is_some_and(|next| typed::grows_where_it_goes(d, &next, self.g.f));
        // A number and anything else have no sum, and only numbers have a difference or a quotient.
        let is_a_sum = matches!(d.op, Op::ADD | Op::ADDK);
        let is_error = match d.op {
            Op::ADD | Op::ADDK => is_one || gives_one,
            Op::SUB | Op::SUBK | Op::DIV | Op::DIVK => true,
            _ => false,
        };
        if only_numbers {
            // Everybody says that these are numbers. So whatever comes of them is one, and nobody
            // has to ask whether it owns memory.
            self.guessed_wrong(b, pc);
        } else if is_error {
            if is_a_sum && !is_one {
                // If neither is a number the text was wrong.
                let [p, q] = [tx, ty].map(|tag| {
                    let from = b.ins().iadd_imm_s(tag, -i64::from(value::INT));
                    b.ins().icmp_imm_s(IntCC::UnsignedLessThan, from, 2)
                });
                let one = b.ins().bor(p, q);
                let none = b.ins().bxor_imm_s(one, 1);
                self.leave_if(b, none, pc, true);
            }
            // The runtime says what's wrong, and nobody goes on from there. So it's no way that
            // comes together with the others, and what they know stays known.
            let was = self.picture.clone();
            self.done_aside(b, d);
            self.ends(b, self.g.at(pc).pc);
            self.picture = was;
        } else if grows {
            // A long text that grows where it goes is the interpreter's, who sees that place.
            // That's no failed guess. Behind it the second version takes whatever comes.
            let was = self.picture.clone();
            self.by_the_runtime(b, d)?;
            b.set_cold_block(b.current_block().ok_or("no block is filled")?);
            self.goes_aside(b, pc + d.width);
            self.picture = was;
        } else {
            self.aside_gives(b, d, gives, None)?;
            b.ins().jump(on, &[]);
        }
        b.switch_to_block(on);
        let what = What::Any(b.use_var(gives.0), b.use_var(gives.1));
        // Where anything else is an error or has gone aside, these are numbers. A remainder is one,
        // whoever finds it.
        let of_numbers = match d.op {
            Op::MOD | Op::MODK => true,
            _ => only_numbers || is_error || grows,
        };
        if of_numbers {
            let (gives, _) = self.parts(b, what);
            for tag in [tx, ty, gives] {
                self.picture.is_number(tag);
            }
        }
        self.gives(b, d, what);
        Ok(())
    }

    /// The three ints of a loop that counts: where it is, and its limit. Its step is
    /// one.
    pub(super) fn window(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<(Value, Value)> {
        let now = self.as_one(b, d.pc, d.a, value::INT)?;
        let limit = self.as_one(b, d.pc, d.a + 1, value::INT)?;
        let step = self.as_one(b, d.pc, d.a + 2, value::INT)?;
        if self.constants.get(&step.index()) != Some(&1) {
            let other = b.ins().icmp_imm_s(IntCC::NotEqual, step, 1);
            self.leave_if(b, other, d.pc, false);
        }
        Ok((now, limit))
    }

    /// What is left of `x` divided by `y`, with the sign of `x`. The body leaves at
    /// `pc` where `y` is zero.
    fn remainder(&mut self, b: &mut Builder, pc: u32, x: Value, y: Value) -> Value {
        if self
            .constants
            .get(&y.index())
            .is_some_and(|y| !matches!(y, -1 | 0))
        {
            return b.ins().srem(x, y);
        }
        let by = b.declare_var(types::I64);
        b.def_var(by, y);
        self.by_no_positive(b, pc, y, |b| {
            // The machine can't divide the least int by -1. By 1 as much is left.
            let less = b.ins().icmp_imm_s(IntCC::Equal, y, -1);
            let one = b.ins().iconst(types::I64, 1);
            let v = b.ins().select(less, one, y);
            b.def_var(by, v);
            None
        });
        let by = b.use_var(by);
        b.ins().srem(x, by)
    }

    /// Whether `y` divides `x`. The body leaves at `pc` where it is zero, and where
    /// the quotient is no int: that of the least one and -1.
    fn divides(&mut self, b: &mut Builder, pc: u32, x: Value, y: Value) -> Value {
        if self
            .constants
            .get(&y.index())
            .is_none_or(|y| matches!(y, -1 | 0))
        {
            self.by_no_positive(b, pc, y, |b| {
                let less = b.ins().icmp_imm_s(IntCC::Equal, y, -1);
                let least = b.ins().icmp_imm_s(IntCC::Equal, x, i64::MIN);
                Some(b.ins().band(less, least))
            });
        }
        let left = b.ins().srem(x, y);
        b.ins().icmp_imm_s(IntCC::Equal, left, 0)
    }

    /// Where `y` is not above zero, `aside` runs in a block that seldom does. The
    /// body leaves at `pc` where it is zero, and where that says so.
    fn by_no_positive(
        &mut self,
        b: &mut Builder,
        pc: u32,
        y: Value,
        aside: impl FnOnce(&mut Builder) -> Option<Value>,
    ) {
        let (other, on) = (b.create_block(), b.create_block());
        b.set_cold_block(other);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        let above = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, y, 0);
        b.ins().brif(above, on, other);
        b.switch_to_block(other);
        let zero = b.ins().icmp_imm_s(IntCC::Equal, y, 0);
        self.leave_if(b, zero, pc, false);
        if let Some(leaves) = aside(b) {
            self.leave_if(b, leaves, pc, false);
        }
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
    }

    /// `x / y` of two ints, where nobody knows which of both it is: an int where `y`
    /// divides `x` and a float where not.
    fn quotient(b: &mut Builder, x: Value, y: Value, whole: Value) -> What {
        let gives = (b.declare_var(types::I8), b.declare_var(types::I64));
        let [exact, part, on] = [(); 3].map(|()| b.create_block());
        if b.is_cold() {
            for block in [exact, part, on] {
                b.set_cold_block(block);
            }
        }
        b.ins().brif(whole, exact, part);
        b.switch_to_block(exact);
        let tag = b.ins().iconst(types::I8, i64::from(value::INT));
        let bits = b.ins().sdiv(x, y);
        b.def_var(gives.0, tag);
        b.def_var(gives.1, bits);
        b.ins().jump(on, &[]);
        b.switch_to_block(part);
        let tag = b.ins().iconst(types::I8, i64::from(value::FLOAT));
        let (p, q) = (b.ins().fcvt_from_sint(x), b.ins().fcvt_from_sint(y));
        let v = b.ins().fdiv(p, q);
        let bits = b.ins().bitcast(types::I64, v);
        b.def_var(gives.0, tag);
        b.def_var(gives.1, bits);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        What::Any(b.use_var(gives.0), b.use_var(gives.1))
    }

    /// `x / y` of two ints, of which one kind is expected: a float where it `is_part`, by a thousand or
    /// more, and an int otherwise. The other one goes on aside. Where this is aside already both
    /// come together again, and nobody made what isn't wanted.
    fn mostly(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (x, y): (Value, Value),
        whole: Value,
        is_part: bool,
    ) -> What {
        let (exact, part) = (b.create_block(), b.create_block());
        let (usual, other) = match is_part {
            true => (part, exact),
            false => (exact, part),
        };
        b.set_cold_block(other);
        if b.is_cold() {
            b.set_cold_block(usual);
        }
        b.ins().brif(whole, exact, part);
        let makes = |b: &mut Builder, block: Block| {
            if block == exact {
                return What::Int(b.ins().sdiv(x, y));
            }
            let (p, q) = (b.ins().fcvt_from_sint(x), b.ins().fcvt_from_sint(y));
            What::Float(b.ins().fdiv(p, q))
        };
        if self.is_aside {
            let gives = (b.declare_var(types::I8), b.declare_var(types::I64));
            let on = b.create_block();
            if b.is_cold() {
                b.set_cold_block(on);
            }
            for block in [other, usual] {
                b.switch_to_block(block);
                let what = makes(b, block);
                let (tag, bits) = self.parts(b, what);
                b.def_var(gives.0, tag);
                b.def_var(gives.1, bits);
                b.ins().jump(on, &[]);
            }
            b.switch_to_block(on);
            return What::Any(b.use_var(gives.0), b.use_var(gives.1));
        }
        b.switch_to_block(other);
        let was = self.picture.clone();
        let what = makes(b, other);
        self.gives(b, d, what);
        self.goes_aside(b, d.pc + d.width);
        self.picture = was;
        b.switch_to_block(usual);
        makes(b, usual)
    }

    fn reckon(&mut self, b: &mut Builder, d: &DecodedInstr, x: What, y: What) -> Made<()> {
        let pc = d.pc;
        if let (What::Int(x), What::Int(y)) = (x, y) {
            let op = match d.op {
                Op::ADD | Op::ADDK => CheckedOp::Add,
                Op::SUB | Op::SUBK => CheckedOp::Sub,
                Op::MUL | Op::MULK => CheckedOp::Mul,
                Op::MOD | Op::MODK => {
                    let v = self.remainder(b, pc, x, y);
                    self.gives(b, d, What::Int(v));
                    return Ok(());
                }
                _ => {
                    let whole = self.divides(b, pc, x, y);
                    let what = match tag_of(self.g.leaves(pc)) {
                        Some(value::FLOAT) => {
                            self.leave_if(b, whole, pc, true);
                            let (x, y) = (b.ins().fcvt_from_sint(x), b.ins().fcvt_from_sint(y));
                            What::Float(b.ins().fdiv(x, y))
                        }
                        Some(value::INT) => {
                            let part = b.ins().icmp_imm_s(IntCC::Equal, whole, 0);
                            self.leave_if(b, part, pc, true);
                            What::Int(b.ins().sdiv(x, y))
                        }
                        _ => {
                            // Nobody knows which: with an int the rest needs no question. But seldom
                            // is it one where that is in a thousand parts or more.
                            let (func, at) = (self.g.function_at(pc), self.g.at(pc).pc);
                            let is_part = self.g.reach.is_part(func, at);
                            if self.is_aside && !is_part {
                                Self::quotient(b, x, y, whole)
                            } else {
                                self.mostly(b, d, (x, y), whole, is_part)
                            }
                        }
                    };
                    if let What::Any(tag, _) = what {
                        self.picture.is_number(tag);
                    }
                    self.gives(b, d, what);
                    return Ok(());
                }
            };
            // The same of the same two is asked once.
            if let Some(v) = self.worked_out(op, x, y) {
                self.gives(b, d, What::Int(v));
                return Ok(());
            }
            let (v, over) = b.ins().checked(op, x, y);
            self.leave_if(b, over, pc, false);
            if self.picture.sums.len() == SUMS {
                self.picture.sums.remove(0);
            }
            self.picture.sums.push(Sum {
                op,
                of: (x, y),
                is: v,
            });
            self.gives(b, d, What::Int(v));
            return Ok(());
        }
        let (x, y) = (self.float(b, x)?, self.float(b, y)?);
        let v = match d.op {
            Op::ADD | Op::ADDK => b.ins().fadd(x, y),
            Op::SUB | Op::SUBK => b.ins().fsub(x, y),
            Op::MUL | Op::MULK => b.ins().fmul(x, y),
            Op::DIV | Op::DIVK => {
                let zero = b.ins().f64const(0.0);
                let nothing = b.ins().fcmp(FloatCC::Equal, y, zero);
                self.leave_if(b, nothing, pc, false);
                b.ins().fdiv(x, y)
            }
            _ => return Err("the remainder of floats".to_string()),
        };
        self.gives(b, d, What::Float(v));
        Ok(())
    }

    pub(super) fn float(&self, b: &mut Builder, x: What) -> Made<Value> {
        match x {
            What::Float(v) => Ok(v),
            What::Int(v) => Ok(b.ins().fcvt_from_sint(v)),
            _ => Err("no number".to_string()),
        }
    }

    pub(super) fn builtin(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        does: Number,
        args: &[Operand],
    ) -> Made<()> {
        let mut of = Vec::new();
        for arg in args {
            let arg = match arg {
                Operand::Reg(r) => Of::Reg(u32::from(*r)),
                Operand::Const(k) => Of::Const(u32::from(*k)),
            };
            of.push(arg);
        }
        let mut tags = Vec::new();
        for arg in &of {
            tags.push(match self.is_of(*arg)? {
                Is::Number(tag) => Some(tag),
                _ => None,
            });
        }
        // What the function gives of one is an int, or a float, whatever that is.
        let floats_first = [value::FLOAT, value::INT];
        let ints_first = [value::INT, value::FLOAT];
        let first = match does {
            Number::Int | Number::Floor | Number::Ceil | Number::Round => floats_first,
            _ => ints_first,
        };
        let mut others = false;
        for arg in &of {
            others |= matches!(self.is_of(*arg)?, Is::Another(_));
        }
        let all: Vec<(Of, u8)> = of.iter().map(|arg| (*arg, first[0])).collect();
        let is_known = tags.iter().all(Option::is_some);
        let what = match &of[..] {
            _ if others => return self.asks(b, d),
            _ if !is_known && self.goes_on_with(b, d.pc, &all)? => {
                let mut values = Vec::new();
                for (arg, tag) in all {
                    values.push(self.get(b, d.pc, arg, tag)?);
                }
                self.number_of(b, d.pc, does, &values)?
            }
            _ if !is_known => {
                let pc = d.pc;
                self.of_either(b, d, &of, first, |w, b, x| w.number_of(b, pc, does, x))?
            }
            _ => {
                let mixed = tags.iter().any(|tag| *tag != tags[0]);
                if mixed && matches!(does, Number::Min | Number::Max) {
                    return self.asks(b, d);
                }
                let mut values = Vec::new();
                for (arg, tag) in of.iter().zip(&tags) {
                    let tag = tag.ok_or("a number of no kind")?;
                    values.push(self.get(b, d.pc, *arg, tag)?);
                }
                self.number_of(b, d.pc, does, &values)?
            }
        };
        self.gives(b, d, what);
        Ok(())
    }

    /// What `gives` says of operands that may be all ints or all floats, the first
    /// of these kinds first. Of anything else it is the runtime's.
    pub(super) fn of_either(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        of: &[Of],
        [first, second]: [u8; 2],
        gives: impl Fn(&mut Self, &mut Builder, &[What]) -> Made<What>,
    ) -> Made<What> {
        let mut parts = Vec::new();
        for x in of {
            let x = self.whole_of(b, *x)?;
            parts.push(self.parts(b, x));
        }
        let to = (b.declare_var(types::I8), b.declare_var(types::I64));
        let [ours, rest, others, miss, on] = [(); 5].map(|()| b.create_block());
        for aside in [rest, others, miss] {
            b.set_cold_block(aside);
        }
        if b.is_cold() {
            b.set_cold_block(ours);
            b.set_cold_block(on);
        }
        let all_are = |b: &mut Builder, tag: u8| {
            let mut all: Option<Value> = None;
            for (is, _) in &parts {
                let one = b.ins().icmp_imm_s(IntCC::Equal, *is, i64::from(tag));
                all = Some(match all {
                    None => one,
                    Some(so_far) => b.ins().band(so_far, one),
                });
            }
            all.ok_or("a number of nothing")
        };
        let is = all_are(b, first)?;
        b.ins().brif(is, ours, rest);
        b.switch_to_block(rest);
        let is = all_are(b, second)?;
        b.ins().brif(is, others, miss);
        let mut kinds = Vec::new();
        for (way, tag) in [(ours, first), (others, second)] {
            b.switch_to_block(way);
            let mut values = Vec::new();
            for (_, bits) in &parts {
                let v = narrowed(b, tag, *bits);
                values.push(What::of(tag, v));
            }
            let what = gives(self, b, &values)?;
            kinds.push(what.tag());
            let (tag, bits) = self.parts(b, what);
            b.def_var(to.0, tag);
            b.def_var(to.1, bits);
            b.ins().jump(on, &[]);
        }
        b.switch_to_block(miss);
        // Where both ways give one kind, so does the runtime.
        let same = kinds[0].filter(|tag| kinds[1] == Some(*tag));
        if self.met_numbers(d.pc) {
            self.guessed_wrong(b, d.pc);
        } else {
            self.aside_gives(b, d, to, same)?;
            b.ins().jump(on, &[]);
        }
        b.switch_to_block(on);
        let (tag, bits) = (b.use_var(to.0), b.use_var(to.1));
        Ok(match same {
            None => What::Any(tag, bits),
            Some(is) => {
                let v = narrowed(b, is, bits);
                What::of(is, v)
            }
        })
    }

    /// The number with the other sign: the body leaves at `pc` where there is none.
    pub(super) fn negated(&mut self, b: &mut Builder, pc: u32, x: What) -> Made<What> {
        Ok(match x {
            What::Int(v) => {
                let zero = self.int(b, 0);
                let (v, over) = b.ins().ssub_overflow(zero, v);
                self.leave_if(b, over, pc, false);
                What::Int(v)
            }
            What::Float(v) => What::Float(b.ins().fneg(v)),
            _ => return Err("the negation of no number".to_string()),
        })
    }

    /// What `op` makes of the ints `x` and `y`, if the way here has worked that out.
    pub(super) fn worked_out(&self, op: CheckedOp, x: Value, y: Value) -> Option<Value> {
        let is =
            |sum: &&Sum| sum.op == op && self.is_same(sum.of.0, x) && self.is_same(sum.of.1, y);
        self.picture.sums.iter().find(is).map(|sum| sum.is)
    }

    /// What the function gives of numbers whose kinds are known: the body leaves at
    /// `pc` where it raises.
    fn number_of(&mut self, b: &mut Builder, pc: u32, does: Number, of: &[What]) -> Made<What> {
        Ok(match (does, of) {
            (Number::Float, [x]) => What::Float(self.float(b, *x)?),
            (Number::Sqrt, [x]) => {
                let x = self.float(b, *x)?;
                let zero = b.ins().f64const(0.0);
                let below = b.ins().fcmp(FloatCC::LessThan, x, zero);
                self.leave_if(b, below, pc, false);
                What::Float(b.ins().sqrt(x))
            }
            (Number::Int | Number::Floor | Number::Ceil | Number::Round, [x @ What::Int(_)]) => *x,
            (Number::Int | Number::Floor | Number::Ceil | Number::Round, [What::Float(x)]) => {
                What::Int(self.rounded(b, pc, does, *x))
            }
            (Number::Abs, [What::Int(x)]) => {
                let zero = self.int(b, 0);
                let (other, over) = b.ins().ssub_overflow(zero, *x);
                self.leave_if(b, over, pc, false);
                let below = b.ins().icmp_imm_s(IntCC::SignedLessThan, *x, 0);
                What::Int(b.ins().select(below, other, *x))
            }
            (Number::Abs, [What::Float(x)]) => {
                // The sign is the first bit.
                let bits = b.ins().bitcast(types::I64, *x);
                let all = b.ins().iconst(types::I64, i64::MAX);
                let bits = b.ins().band(bits, all);
                What::Float(b.ins().bitcast(types::F64, bits))
            }
            // The first one, unless the second is less, or more: so of two that
            // can't be told apart, and beside a NaN, it is the first.
            (Number::Min | Number::Max, [What::Int(x), What::Int(y)]) => {
                let how = match does {
                    Number::Min => IntCC::SignedLessThan,
                    _ => IntCC::SignedGreaterThan,
                };
                let second = b.ins().icmp(how, *y, *x);
                What::Int(b.ins().select(second, *y, *x))
            }
            (Number::Min | Number::Max, [What::Float(x), What::Float(y)]) => {
                let how = match does {
                    Number::Min => FloatCC::LessThan,
                    _ => FloatCC::GreaterThan,
                };
                let second = b.ins().fcmp(how, *y, *x);
                What::Float(b.ins().select(second, *y, *x))
            }
            (Number::Clamp, [What::Int(x), What::Int(low), What::Int(high)]) => {
                let none = b.ins().icmp(IntCC::SignedGreaterThan, *low, *high);
                self.leave_if(b, none, pc, false);
                let under = b.ins().icmp(IntCC::SignedLessThan, *x, *low);
                let x = b.ins().select(under, *low, *x);
                let over = b.ins().icmp(IntCC::SignedGreaterThan, x, *high);
                What::Int(b.ins().select(over, *high, x))
            }
            (Number::Clamp, [x, low, high]) => {
                let (x, low) = (self.float(b, *x)?, self.float(b, *low)?);
                let high = self.float(b, *high)?;
                // A bound that is a NaN is no bound either.
                let is_range = b.ins().fcmp(FloatCC::LessThanOrEqual, low, high);
                let none = b.ins().bxor_imm_s(is_range, 1);
                self.leave_if(b, none, pc, false);
                let under = b.ins().fcmp(FloatCC::LessThan, x, low);
                let x = b.ins().select(under, low, x);
                let over = b.ins().fcmp(FloatCC::GreaterThan, x, high);
                What::Float(b.ins().select(over, high, x))
            }
            _ => return Err(format!("{does:?} of {} arguments", of.len())),
        })
    }

    /// The float `x` as the int `does` makes of it: the body leaves at `pc` where
    /// there is none.
    fn rounded(&mut self, b: &mut Builder, pc: u32, does: Number, x: Value) -> Value {
        const TWO_TO_63: f64 = 9_223_372_036_854_775_808.0;
        let (low, high) = (b.ins().f64const(-TWO_TO_63), b.ins().f64const(TWO_TO_63));
        for (how, bound) in [(FloatCC::GreaterThan, low), (FloatCC::LessThan, high)] {
            let is = b.ins().fcmp(how, x, bound);
            let not = b.ins().bxor_imm_s(is, 1);
            self.leave_if(b, not, pc, false);
        }
        let cut = b.ins().fcvt_to_sint(x);
        if does == Number::Int {
            return cut;
        }
        let back = b.ins().fcvt_from_sint(cut);
        let one_if = |b: &mut Builder, how: FloatCC, x: Value, y: Value| {
            let is = b.ins().fcmp(how, x, y);
            b.ins().uextend(types::I64, is)
        };
        match does {
            Number::Floor => {
                let past = one_if(b, FloatCC::GreaterThan, back, x);
                b.ins().isub(cut, past)
            }
            Number::Ceil => {
                let short = one_if(b, FloatCC::LessThan, back, x);
                b.ins().iadd(cut, short)
            }
            // The half goes away from zero. What was cut off is exact.
            _ => {
                let rest = b.ins().fsub(x, back);
                let (half, other) = (b.ins().f64const(0.5), b.ins().f64const(-0.5));
                let up = one_if(b, FloatCC::GreaterThanOrEqual, rest, half);
                let down = one_if(b, FloatCC::LessThanOrEqual, rest, other);
                let more = b.ins().iadd(cut, up);
                b.ins().isub(more, down)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tried::{on_the_way, shown, walked, walked_after};
    use super::*;
    use crate::ir::{Function, Op as Does, Step};

    /// How often ints are reckoned with on the way that mostly runs, and how often floats.
    fn reckons(f: &Function) -> (usize, usize) {
        let count = |is: fn(&Does) -> bool| {
            let all = on_the_way(f).filter(|step| matches!(step, Step::Op(op) if is(op)));
            all.count()
        };
        (
            // (The steps of the budget are taken in the same way.)
            count(|op| matches!(op, Does::Checked(op, ..) if *op != CheckedOp::Take)),
            count(|op| matches!(op, Does::FloatOp(..))),
        )
    }

    /// What comes out of data is in no text, and only runs can say that there are floats among it.
    /// If they met some, a number is taken for one, and nobody asks the next sum.
    #[test]
    fn floats_that_runs_have_met_are_a_reason_to_take_a_number_for_one() {
        let rows = |name: &str| {
            format!(
                "pull {name}(row) {{
  stick a = row[0]
  roll s = a * 2 + row[1]
  s = s * 3 - a
  snuff s + row[2]
}}
for row in json.parse(\"[[1, 2, 3]]\") {{ {name}(row) }}"
            )
        };
        let (int, float) = (TagSet::INT, TagSet::FLOAT);
        for (name, met, has_floats) in [
            ("reckons_with_data", None, false),
            ("reckons_with_wholes", Some(int), false),
            ("reckons_with_floats", Some(float), true),
            ("reckons_with_both", Some(int.join(float)), true),
        ] {
            let src = rows(name);
            let f = match met {
                None => walked(&src, name, Rule::Loops),
                Some(met) => walked_after(met, &src, name, Rule::Loops),
            };
            let (ints, floats) = reckons(&f);
            let said = format!("{name}, {ints} ints, {floats} floats:\n{}", shown(&f));
            assert_eq!((ints == 0, floats > 0), (has_floats, has_floats), "{said}");
        }
    }
}
