// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The builtins on numbers ([`crate::numbers`]) as machine code.
//!
//! **A float becomes an int only where there is one.** The machines differ in
//! what they give for a float past the last int, and for a NaN, so each such
//! float is looked at first, and the runtime has the error. It is the same with
//! the least int, which `math.abs` has no answer for.
//!
//! **Rounding goes by what is cut off.** Rounding down in one instruction came
//! to x86-64 with SSE4.1, which a program built for any such machine can't take
//! for granted. The int a float is cut to and one compare say the same: the
//! int as a float is exact here, since it came from one.

use super::*;
use crate::ir::TWO_TO_63;
use crate::numbers::{self, Number};

impl Emit<'_> {
    /// `callb` and `callb.l` of a builtin on numbers.
    ///
    /// Of a register whose type nobody knows the tag is read when the code runs:
    /// the ints are looked for first, and then the floats. A call of both at once
    /// is the runtime's.
    pub(super) fn on_numbers(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let (does, args) = numbers::call_of(self.f, d).ok_or("no builtin on numbers")?;
        let (fb, join) = (b.create_block(), b.create_block());
        b.set_cold_block(fb);
        let mut given = Vec::new();
        for arg in &args {
            given.push(match arg {
                Operand::Reg(r) => self.operand(b, pc, u32::from(*r)),
                Operand::Const(k) => self.konst(b, u32::from(*k))?,
            });
        }
        let is = |given: &[Opd], kind: fn(&Opd) -> bool| given.iter().any(kind);
        let (ints, floats) = (
            is(&given, |x| matches!(x, Opd::Int(_))),
            is(&given, |x| matches!(x, Opd::Float(_))),
        );
        let unknown = is(&given, |x| matches!(x, Opd::Reg(_)));
        if is(&given, |x| matches!(x, Opd::Null | Opd::Bool(_))) {
            b.ins().jump(fb, &[]);
        } else if !unknown {
            match self.number(b, does, &given, fb)? {
                Some(v) => {
                    self.put(b, pc, next, d.a, fb, v);
                    b.ins().jump(join, &[]);
                }
                None => {
                    b.ins().jump(fb, &[]);
                }
            }
        } else {
            // What is known of one says which the others have to be.
            let ways = [(value::INT, !floats), (value::FLOAT, !ints)];
            let mut ways = ways.into_iter().filter(|(_, may)| *may).peekable();
            if ways.peek().is_none() {
                b.ins().jump(fb, &[]);
            }
            while let Some((tag, _)) = ways.next() {
                let other = match ways.peek() {
                    Some(_) => b.create_block(),
                    None => fb,
                };
                for x in &given {
                    if let Opd::Reg(r) = x {
                        let is_one = self.tag_is(b, *r, tag);
                        self.only_if(b, is_one, other);
                    }
                }
                let mut each = Vec::new();
                for x in &given {
                    each.push(match (x, tag) {
                        (Opd::Reg(r), value::INT) => Opd::Int(self.bits(b, *r)),
                        (Opd::Reg(r), _) => {
                            let bits = self.bits(b, *r);
                            Opd::Float(b.ins().bitcast(types::F64, bits))
                        }
                        (known, _) => *known,
                    });
                }
                let v = self.number(b, does, &each, fb)?;
                let v = v.ok_or("numbers of one type with no form")?;
                self.put(b, pc, next, d.a, fb, v);
                b.ins().jump(join, &[]);
                if other != fb {
                    b.switch_to_block(other);
                }
            }
        }
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// What the builtin gives of `args`, ints and floats: to `fb` where it raises.
    /// `None` where it has no form for ints beside floats.
    pub(super) fn number(
        &mut self,
        b: &mut Builder,
        does: Number,
        args: &[Opd],
        fb: Block,
    ) -> Result<Option<Opd>, String> {
        Ok(Some(match (does, args) {
            (Number::Float, [x]) => Opd::Float(self.float_of(b, *x)),
            (Number::Sqrt, [x]) => self.root_of(b, *x, fb),
            (Number::Int | Number::Floor | Number::Ceil | Number::Round, [x @ Opd::Int(_)]) => *x,
            (Number::Int | Number::Floor | Number::Ceil | Number::Round, [Opd::Float(x)]) => {
                Opd::Int(self.rounded(b, does, *x, fb))
            }
            (Number::Abs, [Opd::Int(x)]) => {
                let zero = b.ins().iconst(types::I64, 0);
                let (other, over) = b.ins().ssub_overflow(zero, *x);
                let below = b.ins().icmp_imm_s(IntCC::SignedLessThan, *x, 0);
                // Only the least int has none, and that is below zero.
                let fits = b.ins().icmp_imm_s(IntCC::Equal, over, 0);
                self.only_if(b, fits, fb);
                Opd::Int(b.ins().select(below, other, *x))
            }
            (Number::Abs, [Opd::Float(x)]) => {
                let bits = b.ins().bitcast(types::I64, *x);
                let all_but_the_sign = b.ins().iconst(types::I64, i64::MAX);
                let bits = b.ins().band(bits, all_but_the_sign);
                Opd::Float(b.ins().bitcast(types::F64, bits))
            }
            // The first one, unless the second is less, or more: so of two that
            // can't be told apart, and beside a NaN, it is the first.
            (Number::Min | Number::Max, [Opd::Int(x), Opd::Int(y)]) => {
                let how = match does {
                    Number::Min => IntCC::SignedLessThan,
                    _ => IntCC::SignedGreaterThan,
                };
                let second = b.ins().icmp(how, *y, *x);
                Opd::Int(b.ins().select(second, *y, *x))
            }
            (Number::Min | Number::Max, [Opd::Float(x), Opd::Float(y)]) => {
                let how = match does {
                    Number::Min => FloatCC::LessThan,
                    _ => FloatCC::GreaterThan,
                };
                let second = b.ins().fcmp(how, *y, *x);
                Opd::Float(b.ins().select(second, *y, *x))
            }
            (Number::Min | Number::Max, _) => return Ok(None),
            (Number::Clamp, [Opd::Int(x), Opd::Int(low), Opd::Int(high)]) => {
                let is_range = b.ins().icmp(IntCC::SignedLessThanOrEqual, *low, *high);
                self.only_if(b, is_range, fb);
                let under = b.ins().icmp(IntCC::SignedLessThan, *x, *low);
                let x = b.ins().select(under, *low, *x);
                let over = b.ins().icmp(IntCC::SignedGreaterThan, x, *high);
                Opd::Int(b.ins().select(over, *high, x))
            }
            (Number::Clamp, [x, low, high]) => {
                let [x, low, high] = [x, low, high].map(|x| self.float_of(b, *x));
                // A bound that is a NaN is no bound either.
                let is_range = b.ins().fcmp(FloatCC::LessThanOrEqual, low, high);
                self.only_if(b, is_range, fb);
                let under = b.ins().fcmp(FloatCC::LessThan, x, low);
                let x = b.ins().select(under, low, x);
                let over = b.ins().fcmp(FloatCC::GreaterThan, x, high);
                Opd::Float(b.ins().select(over, high, x))
            }
            _ => return Err(format!("{does:?} of {} arguments", args.len())),
        }))
    }

    /// The float `x` as the int `does` makes of it: to `fb` where there is none.
    fn rounded(&mut self, b: &mut Builder, does: Number, x: Value, fb: Block) -> Value {
        let (low, high) = (b.ins().f64const(-TWO_TO_63), b.ins().f64const(TWO_TO_63));
        let over = b.ins().fcmp(FloatCC::GreaterThan, x, low);
        self.only_if(b, over, fb);
        let under = b.ins().fcmp(FloatCC::LessThan, x, high);
        self.only_if(b, under, fb);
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
