// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Comparisons, and what counts as true.

use super::*;
use cig_native::layout::{EQUAL, LESS, LESS_OR_EQUAL, NO_ORDER};

/// Of so many values at a time it's known which character they are.
const ASKED: usize = 8;

impl Walk<'_> {
    /// Whether what `d` asks of `x` and `y` holds: that they are equal, or in order.
    /// Nothing where the runtime has to say.
    pub(super) fn compare(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        x: Of,
        y: Of,
    ) -> Made<Option<Value>> {
        let pc = d.pc;
        if matches!(d.op, Op::EQ | Op::EQJ | Op::NEJ | Op::EQK) {
            return self.equal(b, d, x, y);
        }
        let or_equal = matches!(d.op, Op::LE | Op::LEJ | Op::LEK);
        match (self.is_of(x)?, self.is_of(y)?) {
            (Is::Number(p), Is::Number(q)) => {
                let (x, y) = (self.get(b, pc, x, p)?, self.get(b, pc, y, q)?);
                self.ordered(b, pc, x, y, or_equal).map(Some)
            }
            // Two texts, by all that is known.
            (Is::Another(value::STR), Is::Another(value::STR) | Is::Nobody)
            | (Is::Nobody, Is::Another(value::STR)) => {
                let x = self.a_text_or_an_error(b, pc, x)?;
                let y = self.a_text_or_an_error(b, pc, y)?;
                let how = match or_equal {
                    true => IntCC::UnsignedLessThanOrEqual,
                    false => IntCC::UnsignedLessThan,
                };
                let (x, y) = (self.parts(b, x), self.parts(b, y));
                let is = self.by_the_byte(b, how, (x.1, y.1), |w, b| {
                    Ok(w.in_order(b, pc, x, y, or_equal))
                })?;
                Ok(Some(is))
            }
            (Is::Another(_), _) | (_, Is::Another(_)) => Ok(None),
            (p, q)
                if ![p, q].contains(&Is::Either)
                    && self.goes_on_with(b, pc, &[(x, value::INT), (y, value::INT)])? =>
            {
                let x = self.get(b, pc, x, value::INT)?;
                let y = self.get(b, pc, y, value::INT)?;
                self.ordered(b, pc, x, y, or_equal).map(Some)
            }
            (p, q) => {
                let (x, y) = (self.whole_of(b, x)?, self.whole_of(b, y)?);
                let ((tx, bx), (ty, by)) = (self.parts(b, x), self.parts(b, y));
                let is = |b: &mut Builder, tag: Value| {
                    b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::INT))
                };
                let (px, py) = (is(b, tx), is(b, ty));
                let holds = b.declare_var(types::I8);
                let [ints, rest, on] = [(); 3].map(|()| b.create_block());
                let (floats, others) = (b.create_block(), b.create_block());
                for aside in [rest, floats, others] {
                    b.set_cold_block(aside);
                }
                let both = b.ins().band(px, py);
                b.ins().brif(both, ints, rest);
                b.switch_to_block(ints);
                let v = self.ordered(b, pc, What::Int(bx), What::Int(by), or_equal)?;
                b.def_var(holds, v);
                b.ins().jump(on, &[]);
                b.switch_to_block(rest);
                let number = |b: &mut Builder, tag: Value| {
                    let from = b.ins().iadd_imm_s(tag, -i64::from(value::INT));
                    b.ins().icmp_imm_s(IntCC::UnsignedLessThan, from, 2)
                };
                let (nx, ny) = (number(b, tx), number(b, ty));
                let numbers = b.ins().band(nx, ny);
                b.ins().brif(numbers, floats, others);
                // Two texts have an order too, and the runtime knows it. Anything
                // else is an error.
                b.switch_to_block(others);
                if matches!((p, q), (Is::Nobody, _) | (_, Is::Nobody)) {
                    let v = self.in_order(b, pc, (tx, bx), (ty, by), or_equal);
                    b.def_var(holds, v);
                    b.ins().jump(on, &[]);
                } else {
                    let yes = b.ins().iconst(types::I8, 1);
                    self.leave_if(b, yes, pc, true);
                    b.def_var(holds, yes);
                    b.ins().jump(on, &[]);
                }
                b.switch_to_block(floats);
                let (p, q) = (as_float(b, px, bx), as_float(b, py, by));
                let v = self.ordered(b, pc, What::Float(p), What::Float(q), or_equal)?;
                b.def_var(holds, v);
                b.ins().jump(on, &[]);
                b.switch_to_block(on);
                Ok(Some(b.use_var(holds)))
            }
        }
    }

    /// The text that `of` is, which is held against another or put behind one. Nothing else has
    /// an order or a sum with a text. So where it's something else the script has an error, for
    /// which the body leaves: that is no guess that failed.
    pub(super) fn a_text_or_an_error(&mut self, b: &mut Builder, pc: u32, of: Of) -> Made<What> {
        if let Of::Reg(r) = of {
            if self.what(r)?.tag().is_none() {
                let (is, text) = self.look(b, r)?;
                let other = b
                    .ins()
                    .icmp_imm_s(IntCC::NotEqual, is, i64::from(value::STR));
                self.leave_if(b, other, pc, false);
                self.is_seen_as(r, What::of(value::STR, text));
            }
        }
        self.get(b, pc, of, value::STR)
    }

    /// What the runtime says of two values, each a tag and a word: whether they are as `how`
    /// has it, 1 or 0, or [`NO_ORDER`] where the bytecode has an error to raise. It looks at
    /// nothing else and changes nothing, so the body goes on with all that it knows and holds
    /// ([`cig_native::Helpers::compares`]).
    fn said_of(
        &mut self,
        b: &mut Builder,
        how: u32,
        (tx, bx): (Value, Value),
        (ty, by): (Value, Value),
    ) -> Value {
        let how = b.ins().iconst(types::I32, i64::from(how));
        let [tx, ty] = [tx, ty].map(|tag| b.ins().uextend(types::I32, tag));
        self.helper(b, HLP_COMPARES, self.compares_sig, &[how, tx, bx, ty, by])
    }

    /// Whether `x` is in order with `y`, which the runtime says. The body leaves at `pc` where
    /// a script has an error there: that is no guess that failed.
    fn in_order(
        &mut self,
        b: &mut Builder,
        pc: u32,
        x: (Value, Value),
        y: (Value, Value),
        or_equal: bool,
    ) -> Value {
        let how = if or_equal { LESS_OR_EQUAL } else { LESS };
        let said = self.said_of(b, how, x, y);
        let error = i64::from(NO_ORDER);
        let error = b.ins().icmp_imm_s(IntCC::Equal, said, error);
        self.leave_if(b, error, pc, false);
        b.ins().icmp_imm_s(IntCC::Equal, said, 1)
    }

    /// Whether two numbers are in order. A NaN is in none, and an error.
    fn ordered(
        &mut self,
        b: &mut Builder,
        pc: u32,
        x: What,
        y: What,
        or_equal: bool,
    ) -> Made<Value> {
        if let (What::Int(x), What::Int(y)) = (x, y) {
            let how = match or_equal {
                true => IntCC::SignedLessThanOrEqual,
                false => IntCC::SignedLessThan,
            };
            return Ok(b.ins().icmp(how, x, y));
        }
        let (x, y) = (self.float(b, x)?, self.float(b, y)?);
        let nan = b.ins().fcmp(FloatCC::Unordered, x, y);
        self.leave_if(b, nan, pc, false);
        let how = match or_equal {
            true => FloatCC::LessThanOrEqual,
            false => FloatCC::LessThan,
        };
        Ok(b.ins().fcmp(how, x, y))
    }

    /// Whether two values are equal, as the runtime has it. It is asked where two
    /// lists or two maps have to be looked through, and where nobody knows either.
    fn equal(&mut self, b: &mut Builder, d: &DecodedInstr, x: Of, y: Of) -> Made<Option<Value>> {
        let pc = d.pc;
        let (kx, ky) = (self.kinds_of(x)?, self.kinds_of(y)?);
        let null = |of: Of| match of {
            Of::Reg(r) => self.what(r).map(|what| what == What::Null),
            Of::Const(_) => Ok(false),
        };
        for (is_null, other) in [(null(x)?, y), (null(y)?, x)] {
            if is_null {
                let other = self.whole_of(b, other)?;
                let (tag, _) = self.parts(b, other);
                let is = i64::from(value::NULL);
                return Ok(Some(b.ins().icmp_imm_s(IntCC::Equal, tag, is)));
            }
        }
        // One of them is of one kind: the other is asked whether it is the same.
        let (one, other) = match (tag_of(kx), tag_of(ky)) {
            (Some(tag), _) if tag != value::NULL => ((x, tag), y),
            (_, Some(tag)) if tag != value::NULL => ((y, tag), x),
            _ => return self.alike(b, x, y).map(Some),
        };
        let (one, tag) = one;
        if matches!(tag, value::LIST | value::MAP) {
            return self.alike(b, x, y).map(Some);
        }
        let others = tag_of(self.kinds_of(other)?).filter(|tag| *tag != value::NULL);
        let one = self.get(b, pc, one, tag)?;
        if let Some(tag) = others {
            self.get(b, pc, other, tag)?;
        }
        let other = self.whole_of(b, other)?;
        Ok(Some(self.same(b, one, other)?))
    }

    /// Whether two values of any kinds are equal. Two lists or two maps that are not one are
    /// the runtime's to look through.
    fn alike(&mut self, b: &mut Builder, x: Of, y: Of) -> Made<Value> {
        let likely = self.kinds_of(x)?.or(self.kinds_of(y)?);
        let (kx, ky) = (self.can_be(x)?, self.can_be(y)?);
        let number = |kinds: Kinds| kinds.may_be(Kinds::INT.or(Kinds::FLOAT));
        let numbers = number(kx) && number(ky);
        let (x, y) = (self.whole_of(b, x)?, self.whole_of(b, y)?);
        let ((tx, bx), (ty, by)) = (self.parts(b, x), self.parts(b, y));
        let holds = b.declare_var(types::I8);
        let on = b.create_block();
        let gives = |b: &mut Builder, v: Value| {
            b.def_var(holds, v);
            b.ins().jump(on, &[]);
        };
        let is = |b: &mut Builder, one: u8| b.ins().icmp_imm_s(IntCC::Equal, tx, i64::from(one));
        let [same, differ, one, two] = [(); 4].map(|()| b.create_block());
        let alike = b.ins().icmp(IntCC::Equal, tx, ty);
        b.ins().brif(alike, same, differ);
        // Of two kinds: equal where one is an int and the other the float of it.
        b.switch_to_block(differ);
        if numbers {
            let from = |b: &mut Builder, tag: Value| {
                let from = b.ins().iadd_imm_s(tag, -i64::from(value::INT));
                b.ins().icmp_imm_s(IntCC::UnsignedLessThan, from, 2)
            };
            let (nx, ny) = (from(b, tx), from(b, ty));
            let numbers = b.ins().band(nx, ny);
            let (mixed, no) = (b.create_block(), b.create_block());
            b.set_cold_block(mixed);
            b.ins().brif(numbers, mixed, no);
            b.switch_to_block(mixed);
            let px = is(b, value::INT);
            let py = b.ins().icmp_imm_s(IntCC::Equal, ty, i64::from(value::INT));
            let (p, q) = (as_float(b, px, bx), as_float(b, py, by));
            let v = b.ins().fcmp(FloatCC::Equal, p, q);
            gives(b, v);
            b.switch_to_block(no);
        }
        let no = b.ins().iconst(types::I8, 0);
        gives(b, no);
        b.switch_to_block(same);
        if kx.may_be(Kinds::FLOAT) && ky.may_be(Kinds::FLOAT) {
            // Two floats: a NaN is not equal to itself, and 0.0 is to -0.0.
            let (floats, others) = (b.create_block(), b.create_block());
            if !likely.may_be(Kinds::FLOAT) {
                b.set_cold_block(floats);
            }
            let float = is(b, value::FLOAT);
            b.ins().brif(float, floats, others);
            b.switch_to_block(floats);
            let (p, q) = (
                b.ins().bitcast(types::F64, bx),
                b.ins().bitcast(types::F64, by),
            );
            let v = b.ins().fcmp(FloatCC::Equal, p, q);
            gives(b, v);
            b.switch_to_block(others);
        }
        let equal = b.ins().icmp(IntCC::Equal, bx, by);
        b.ins().brif(equal, one, two);
        b.switch_to_block(one);
        let yes = b.ins().iconst(types::I8, 1);
        gives(b, yes);
        b.switch_to_block(two);
        let owns = Self::owns(b, tx);
        let (plain, has) = (b.create_block(), b.create_block());
        b.set_cold_block(has);
        b.ins().brif(owns, has, plain);
        // Two nulls, whatever lies behind them, and two bools.
        b.switch_to_block(plain);
        let null = is(b, value::NULL);
        let (p, q) = (
            b.ins().ireduce(types::I8, bx),
            b.ins().ireduce(types::I8, by),
        );
        let bools = b.ins().icmp(IntCC::Equal, p, q);
        let is_bool = is(b, value::BOOL);
        let bools = b.ins().band(bools, is_bool);
        let v = b.ins().bor(null, bools);
        gives(b, v);
        b.switch_to_block(has);
        let [texts, no_text, many, other] = [(); 4].map(|()| b.create_block());
        for aside in [texts, no_text, many, other] {
            b.set_cold_block(aside);
        }
        let is_text = is(b, value::STR);
        b.ins().brif(is_text, texts, no_text);
        b.switch_to_block(texts);
        let (yes, not) = (b.create_block(), b.create_block());
        b.set_cold_block(yes);
        b.set_cold_block(not);
        texts::say_the_same(b, bx, by, (yes, not));
        for (way, is) in [(yes, 1), (not, 0)] {
            b.switch_to_block(way);
            let v = b.ins().iconst(types::I8, is);
            gives(b, v);
        }
        b.switch_to_block(no_text);
        let from = b.ins().iadd_imm_s(tx, -i64::from(value::LIST));
        let has_items = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, from, 2);
        b.ins().brif(has_items, many, other);
        b.switch_to_block(other);
        let no = b.ins().iconst(types::I8, 0);
        gives(b, no);
        // What is in two lists or two maps is the runtime's to compare.
        b.switch_to_block(many);
        let said = self.said_of(b, EQUAL, (tx, bx), (ty, by));
        let v = b.ins().icmp_imm_s(IntCC::Equal, said, 1);
        gives(b, v);
        b.switch_to_block(on);
        self.read_anew(b);
        Ok(b.use_var(holds))
    }

    /// Whether `other` is equal to `one`, whose kind is known and no list's or map's.
    pub(super) fn same(&mut self, b: &mut Builder, one: What, other: What) -> Made<Value> {
        let is = |b: &mut Builder, tag: Value, one: u8| {
            b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(one))
        };
        match (one, other) {
            (What::Int(x), What::Int(y)) => Ok(b.ins().icmp(IntCC::Equal, x, y)),
            (What::Int(_) | What::Float(_), What::Int(_) | What::Float(_)) => {
                let (x, y) = (self.float(b, one)?, self.float(b, other)?);
                Ok(b.ins().fcmp(FloatCC::Equal, x, y))
            }
            (What::Bool(x), What::Bool(y)) => Ok(b.ins().icmp(IntCC::Equal, x, y)),
            (What::Int(_) | What::Float(_), What::Any(tag, bits)) => {
                let int = is(b, tag, value::INT);
                let float = is(b, tag, value::FLOAT);
                let x = self.float(b, one)?;
                let y = b.ins().bitcast(types::F64, bits);
                let floats = b.ins().fcmp(FloatCC::Equal, x, y);
                let floats = b.ins().band(float, floats);
                let ints = match one {
                    What::Int(x) => b.ins().icmp(IntCC::Equal, x, bits),
                    _ => {
                        let y = b.ins().fcvt_from_sint(bits);
                        b.ins().fcmp(FloatCC::Equal, x, y)
                    }
                };
                Ok(b.ins().select(int, ints, floats))
            }
            (What::Bool(x), What::Any(tag, bits)) => {
                let is_bool = is(b, tag, value::BOOL);
                let y = b.ins().ireduce(types::I8, bits);
                let same = b.ins().icmp(IntCC::Equal, x, y);
                Ok(b.ins().band(is_bool, same))
            }
            (What::Block(value::STR, x), other) => self.same_text(b, x, other),
            (other, What::Block(value::STR, x)) => self.same_text(b, x, other),
            (What::Block(tag, x), What::Block(of, y)) if tag == of => {
                Ok(b.ins().icmp(IntCC::Equal, x, y))
            }
            (What::Block(tag, x), What::Any(of, y)) => {
                let alike = is(b, of, tag);
                let same = b.ins().icmp(IntCC::Equal, x, y);
                Ok(b.ins().band(alike, same))
            }
            _ => Ok(b.ins().iconst(types::I8, 0)),
        }
    }

    /// Whether [`Walk::byte_of`] knows the byte of the text at `text`, and if so whether
    /// it's one for certain.
    pub(super) fn knows_byte(&self, text: Value) -> Option<bool> {
        if let Some((_, sure)) = self.letters.get(&text.index()) {
            return Some(*sure);
        }
        let k = self.texts.get(&text.index()).copied();
        let is_one = texts::known_text(self.g.f, k)?.len() == 1;
        is_one.then_some(true)
    }

    /// The byte of a text that is one character, if the picture knows of one that `text` is
    /// that ([`Walk::letters`]), and whether it's a byte for certain: one of the program's
    /// texts is, and in the first version of a block so is one that was read out of another.
    pub(super) fn byte_of(&mut self, b: &mut Builder, text: Value) -> Option<(Value, bool)> {
        if let Some(byte) = self.letters.get(&text.index()) {
            return Some(*byte);
        }
        let k = self.texts.get(&text.index()).copied();
        match texts::known_text(self.g.f, k)?.as_bytes() {
            [one] => Some((self.int(b, i64::from(*one)), true)),
            _ => None,
        }
    }

    /// Whether two texts are as `how` has it, which a character's byte says of two that are
    /// one character each. One that is no byte alone comes behind all that are, and is equal
    /// to none of them. So the texts are asked only where both are such, and where one of the
    /// two may be longer.
    fn by_the_byte(
        &mut self,
        b: &mut Builder,
        how: IntCC,
        (x, y): (Value, Value),
        texts: impl FnOnce(&mut Self, &mut Builder) -> Made<Value>,
    ) -> Made<Value> {
        let (p, is_one, q, is_other) = match (self.byte_of(b, x), self.byte_of(b, y)) {
            (Some((p, is_one)), Some((q, is_other))) => (p, is_one, q, is_other),
            // One for certain, and whatever the other text says, in an order.
            (None, Some((q, true))) if how != IntCC::Equal => {
                return Ok(Self::beside_a_byte(
                    b,
                    x,
                    q,
                    how == IntCC::UnsignedLessThanOrEqual,
                ));
            }
            (Some((p, true)), None) if how != IntCC::Equal => {
                let is = Self::beside_a_byte(b, y, p, how == IntCC::UnsignedLessThan);
                return Ok(b.ins().bxor_imm_s(is, 1));
            }
            _ => return texts(self, b),
        };
        let is = b.ins().icmp(how, p, q);
        if is_one || is_other {
            return Ok(is);
        }
        let holds = b.declare_var(types::I8);
        b.def_var(holds, is);
        let (longer, on) = (b.create_block(), b.create_block());
        b.set_cold_block(longer);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        let both = b.ins().band(p, q);
        let bytes = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, both, NO_BYTE);
        b.ins().brif(bytes, on, longer);
        b.switch_to_block(longer);
        let is = texts(self, b)?;
        b.def_var(holds, is);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.read_anew(b);
        Ok(b.use_var(holds))
    }

    /// Whether the text at `text` comes before the one that is the byte `byte`, or is that
    /// one too where `or_equal` says so. Its first byte says it, or that it has none, and how
    /// long it is where that byte is the same.
    fn beside_a_byte(b: &mut Builder, text: Value, byte: Value, or_equal: bool) -> Value {
        let said = b.ins().load(types::I64, text, texts::SAID);
        let first = b.ins().load(types::I8, text, texts::BYTES);
        let first = b.ins().uextend(types::I64, first);
        let len = |n: i64| n << 1;
        let none = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, said, len(1));
        let before = match or_equal {
            false => b.ins().icmp(IntCC::UnsignedLessThan, first, byte),
            // Twice the byte, and one more where there's another behind it.
            true => {
                let more = b
                    .ins()
                    .icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, said, len(2));
                let more = b.ins().uextend(types::I64, more);
                let first = b.ins().iadd(first, first);
                let first = b.ins().bor(first, more);
                let byte = b.ins().iadd(byte, byte);
                b.ins().icmp(IntCC::UnsignedLessThanOrEqual, first, byte)
            }
        };
        b.ins().bor(none, before)
    }

    /// The byte that `what` is, if it's a text of one byte, and [`NO_BYTE`] if it's anything else. It is
    /// looked up once: a script that asks which character it has asks for several.
    fn which_byte(&mut self, b: &mut Builder, what: What) -> Option<Value> {
        if let Some((_, byte)) = self.picture.bytes.iter().find(|(of, _)| *of == what) {
            return Some(*byte);
        }
        if self.picture.bytes.len() >= ASKED {
            self.picture.bytes.remove(0);
        }
        let is = match what {
            What::Block(value::STR, text) => Self::only_byte(b, text),
            What::Any(tag, bits) => {
                let one = b.declare_var(types::I64);
                let [text, other, on] = [(); 3].map(|()| b.create_block());
                b.set_cold_block(other);
                if b.is_cold() {
                    b.set_cold_block(text);
                    b.set_cold_block(on);
                }
                let is_text = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::STR));
                b.ins().brif(is_text, text, other);
                b.switch_to_block(text);
                let v = Self::only_byte(b, bits);
                b.def_var(one, v);
                b.ins().jump(on, &[]);
                b.switch_to_block(other);
                let none = b.ins().iconst(types::I64, NO_BYTE);
                b.def_var(one, none);
                b.ins().jump(on, &[]);
                b.switch_to_block(on);
                let is = b.use_var(one);
                self.vars.insert(is.index(), one);
                self.picture.bytes.push((what, is));
                self.read_anew(b);
                return self.picture.bytes.last().map(|(_, byte)| *byte);
            }
            _ => return None,
        };
        self.picture.bytes.push((what, is));
        Some(is)
    }

    /// Whether `other` is the text at `x`.
    fn same_text(&mut self, b: &mut Builder, x: Value, other: What) -> Made<Value> {
        let asked = match other {
            What::Block(value::STR, y) if self.knows_byte(x) == Some(true) => {
                self.knows_byte(y).is_none().then_some(other)
            }
            What::Block(value::STR, y) if self.knows_byte(y) == Some(true) => {
                (self.knows_byte(x).is_none()).then_some(What::Block(value::STR, x))
            }
            What::Any(..) if self.knows_byte(x) == Some(true) => Some(other),
            _ => None,
        };
        if let Some(what) = asked {
            let letter = match (other, self.knows_byte(x)) {
                (What::Block(_, y), None) => y,
                _ => x,
            };
            let (letter, _) = self.byte_of(b, letter).ok_or("a character of no byte")?;
            let byte = self.which_byte(b, what).ok_or("no text")?;
            return Ok(b.ins().icmp(IntCC::Equal, byte, letter));
        }
        match other {
            What::Block(value::STR, y) => {
                self.by_the_byte(b, IntCC::Equal, (x, y), |w, b| w.says_as(b, x, other))
            }
            _ => self.says_as(b, x, other),
        }
    }

    /// The same by what the two say.
    fn says_as(&mut self, b: &mut Builder, x: Value, other: What) -> Made<Value> {
        let y = match other {
            What::Block(value::STR, y) => y,
            What::Any(_, y) => y,
            _ => return Ok(b.ins().iconst(types::I8, 0)),
        };
        // One that stands in the program is compared with its bytes in the code.
        let known = |v: Value| {
            let k = self.texts.get(&v.index()).copied();
            let text = texts::known_text(self.g.f, k)?;
            texts::is_in_the_code(text).then(|| text.to_string())
        };
        let (known, asked) = match (known(x), known(y)) {
            (Some(text), _) => (Some(text), y),
            (None, Some(text)) => (Some(text), x),
            (None, None) => (None, y),
        };
        let holds = b.declare_var(types::I8);
        let [no, yes, on] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(no);
        if let What::Any(tag, _) = other {
            let is = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::STR));
            only_if(b, is, no);
        }
        match known {
            Some(text) => {
                let same = texts::is_the_text(b, asked, &text, no);
                b.def_var(holds, same);
                b.ins().jump(on, &[]);
                b.switch_to_block(yes);
                b.ins().jump(on, &[]);
            }
            None => {
                let one = b.ins().icmp(IntCC::NotEqual, x, y);
                only_if(b, one, yes);
                texts::say_the_same(b, x, y, (yes, no));
                b.switch_to_block(yes);
                let v = b.ins().iconst(types::I8, 1);
                b.def_var(holds, v);
                b.ins().jump(on, &[]);
            }
        }
        b.switch_to_block(no);
        let v = b.ins().iconst(types::I8, 0);
        b.def_var(holds, v);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.read_anew(b);
        Ok(b.use_var(holds))
    }

    /// Whether the value in register `r` is a true one. Nothing where the runtime
    /// has to say.
    pub(super) fn truth(&mut self, b: &mut Builder, pc: u32, r: u32) -> Made<Option<Value>> {
        if self.what(r)?.tag().is_none() {
            let likely = self.picture.regs[r as usize].likely;
            if let Some(tag) = tag_of(likely) {
                self.as_one(b, pc, r, tag)?;
            } else if let Some(tag) = tag_of(likely.without(Kinds::NULL)) {
                // Null, or one other kind.
                let (is, bits) = self.look(b, r)?;
                let holds = b.declare_var(types::I8);
                let [some, none, on] = [(); 3].map(|()| b.create_block());
                let null = b.ins().icmp_imm_s(IntCC::Equal, is, i64::from(value::NULL));
                b.ins().brif(null, none, some);
                b.switch_to_block(some);
                self.has_to_be(b, pc, is, tag);
                let v = narrowed(b, tag, bits);
                let v = self.is_true(b, pc, What::of(tag, v));
                b.def_var(holds, v);
                b.ins().jump(on, &[]);
                b.switch_to_block(none);
                let v = b.ins().iconst(types::I8, 0);
                b.def_var(holds, v);
                b.ins().jump(on, &[]);
                b.switch_to_block(on);
                self.read_anew(b);
                return Ok(Some(b.use_var(holds)));
            } else {
                let (tag, bits) = self.look(b, r)?;
                let holds = self.is_true_whatever(b, pc, tag, bits);
                self.read_anew(b);
                return Ok(Some(holds));
            }
        }
        let what = self.what(r)?;
        Ok(Some(self.is_true(b, pc, what)))
    }

    /// Whether a value of any kind is a true one. A bool first, then what owns no
    /// memory, and the others aside. Of a map alone the body may leave: where the runtime has to
    /// count its keys, and no mark says that such a one has come before.
    fn is_true_whatever(&mut self, b: &mut Builder, pc: u32, tag: Value, bits: Value) -> Value {
        let holds = b.declare_var(types::I8);
        let is = |b: &mut Builder, one: u8| b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(one));
        let gives = |b: &mut Builder, v: Value, on: Block| {
            b.def_var(holds, v);
            b.ins().jump(on, &[]);
        };
        let [a_bool, other, plain, owns, on] = [(); 5].map(|()| b.create_block());
        let [text, no_text, list, no_list, map, one] = [(); 6].map(|()| b.create_block());
        for aside in [owns, text, no_text, list, no_list, map, one] {
            b.set_cold_block(aside);
        }
        let is_bool = is(b, value::BOOL);
        b.ins().brif(is_bool, a_bool, other);
        b.switch_to_block(a_bool);
        let v = b.ins().ireduce(types::I8, bits);
        gives(b, v, on);
        b.switch_to_block(other);
        let has = Self::owns(b, tag);
        b.ins().brif(has, owns, plain);
        b.switch_to_block(plain);
        let some = b.ins().icmp_imm_s(IntCC::NotEqual, bits, 0);
        let float = b.ins().bitcast(types::F64, bits);
        let zero = b.ins().f64const(0.0);
        let float = b.ins().fcmp(FloatCC::NotEqual, float, zero);
        let is_float = is(b, value::FLOAT);
        let v = b.ins().select(is_float, float, some);
        let not_null = b
            .ins()
            .icmp_imm_s(IntCC::NotEqual, tag, i64::from(value::NULL));
        let v = b.ins().band(v, not_null);
        gives(b, v, on);
        b.switch_to_block(owns);
        let is_text = is(b, value::STR);
        b.ins().brif(is_text, text, no_text);
        b.switch_to_block(text);
        let v = self.is_true(b, pc, What::Block(value::STR, bits));
        gives(b, v, on);
        b.switch_to_block(no_text);
        let is_list = is(b, value::LIST);
        b.ins().brif(is_list, list, no_list);
        b.switch_to_block(list);
        let v = self.is_true(b, pc, What::Block(value::LIST, bits));
        gives(b, v, on);
        b.switch_to_block(no_list);
        let is_map = is(b, value::MAP);
        b.ins().brif(is_map, map, one);
        b.switch_to_block(map);
        let v = match self.g.sites.is_left(pc) {
            true => self.is_true(b, pc, What::Block(value::MAP, bits)),
            false => self.has_keys(b, pc, bits),
        };
        gives(b, v, on);
        b.switch_to_block(one);
        let v = b.ins().iconst(types::I8, 1);
        gives(b, v, on);
        b.switch_to_block(on);
        b.use_var(holds)
    }

    /// Whether the map at `at` has keys, as its block says. The body leaves at `pc` where that
    /// says nothing.
    fn has_keys(&mut self, b: &mut Builder, pc: u32, at: Value) -> Value {
        let len = b.ins().uload32(at, MAP_LEN);
        let word = self.word_of(b, at);
        let shape = self.bare_shape(b, word);
        let either = b.ins().bor(len, shape);
        let nobody_says = b.ins().icmp_imm_s(IntCC::Equal, either, 0);
        self.leave_if(b, nobody_says, pc, self.g.sites.has_a_next());
        b.ins().icmp_imm_s(IntCC::NotEqual, len, 0)
    }

    /// Whether a value whose kind is known is a true one.
    fn is_true(&mut self, b: &mut Builder, pc: u32, what: What) -> Value {
        match what {
            What::Null => b.ins().iconst(types::I8, 0),
            What::Bool(v) => v,
            What::Int(v) => b.ins().icmp_imm_s(IntCC::NotEqual, v, 0),
            What::Float(v) => {
                let zero = b.ins().f64const(0.0);
                b.ins().fcmp(FloatCC::NotEqual, v, zero)
            }
            What::Block(value::STR, at) => {
                let said = b.ins().load(types::I64, at, texts::SAID);
                let len = b.ins().ushr_imm_u(said, 1);
                b.ins().icmp_imm_s(IntCC::NotEqual, len, 0)
            }
            What::Block(value::LIST, at) => {
                let len = b.ins().load(types::I64, at, LIST_LEN);
                b.ins().icmp_imm_s(IntCC::NotEqual, len, 0)
            }
            // One that has no shape may keep its entries elsewhere, and then its block has no
            // length ([`block::SHAPE`]): a dictionary of more than a few keys, or one that has
            // lost its last. The runtime counts them.
            What::Block(value::MAP, at) => {
                let n = b.declare_var(types::I64);
                let [miss, on] = [(); 2].map(|()| b.create_block());
                b.set_cold_block(miss);
                if b.is_cold() {
                    b.set_cold_block(on);
                }
                self.keys(b, at, n, (miss, on));
                b.switch_to_block(miss);
                let (_, len) = self.called_alone(b, pc, crate::alone::len(), &[what]);
                b.def_var(n, len);
                b.ins().jump(on, &[]);
                b.switch_to_block(on);
                let len = b.use_var(n);
                b.ins().icmp_imm_s(IntCC::NotEqual, len, 0)
            }
            _ => b.ins().iconst(types::I8, 1),
        }
    }
}
