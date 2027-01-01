// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The IR, run: what each step does is written here once more, as plainly
//! as it can be, and every back end is held to it (decision 0011,
//! section 3).
//!
//! It runs a [`Function`] on numbers. Memory, and what is called, are a
//! [`World`]'s: a test makes one up, and compares what is left in it with
//! what machine code left in the same world.
//!
//! It is for tests. It is slow, it checks what it is given as it goes, and
//! where the IR leaves something unsaid (a divisor of zero, a byte of a slot
//! nobody wrote) it stops and says so.

use super::check::bytes;
use super::{
    Block, Callee, CheckedOp, End, FloatCC, FloatOp, Function, IntCC, IntImmOp, IntOp, Op, Sig,
    Step, Type, Value, COMMON, CONTEXT_STEPS, TWO_TO_63,
};
use crate::backend::Fault;

/// What a function reaches beside its own values.
pub trait World {
    /// The `n` bytes at an address, the low one first.
    fn load(&mut self, at: u64, n: u32) -> Result<u64, String>;
    /// Put the low `n` bytes of `v` there.
    fn store(&mut self, at: u64, n: u32, v: u64) -> Result<(), String>;
    /// Call a function by its name.
    fn call(&mut self, callee: Callee, args: &[u64]) -> Result<Vec<u64>, String>;
    /// Call the function at an address.
    fn call_at(&mut self, at: u64, args: &[u64]) -> Result<Vec<u64>, String>;
}

/// Why a function did not come back.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Stopped {
    /// It stopped the machine.
    Fault(Fault),
    /// It took more steps than it was given.
    Fuel,
    /// It did what the IR says nothing of, or what its world refused.
    Unsaid(String),
}

/// Run `f` on `args`: what it returns. `fuel` is how many steps it may take,
/// and has what it did not when it comes back.
///
/// A value is its bits, the low ones, with zeros above them.
pub fn run(
    f: &Function,
    args: &[u64],
    world: &mut impl World,
    fuel: &mut u64,
) -> Result<Vec<u64>, Stopped> {
    let mut state = State {
        values: vec![0; f.values.len()],
        variables: vec![0; f.variables.len()],
        slots: f
            .slots
            .iter()
            .map(|n| vec![None; *n as usize / 8])
            .collect(),
        f,
    };
    let first = f.steps.iter().find_map(|(step, _)| match step {
        Step::To(block) => Some(*block),
        _ => None,
    });
    let mut here = first.ok_or_else(|| unsaid("nothing is filled"))?;
    state.enter(here, args);
    loop {
        for at in f.blocks[here.index()].steps.clone() {
            *fuel = fuel.checked_sub(1).ok_or(Stopped::Fuel)?;
            let (step, makes) = &f.steps[at];
            let first = makes.start as usize;
            match step {
                Step::Params(_) | Step::Param(..) | Step::To(_) => {}
                Step::Read(var) => {
                    state.values[first] = state.variables[var.index()];
                }
                Step::Write(var, v) => state.variables[var.index()] = state.of(*v),
                Step::Op(op) => {
                    for (n, made) in state.op(op, world)?.into_iter().enumerate() {
                        let v = first + n;
                        state.values[v] = low(made, bytes(f.values[v]));
                    }
                }
                Step::End(End::Return(with)) => return Ok(state.all(with)),
                Step::End(End::Jump(to, with)) => {
                    let with = state.all(with);
                    state.enter(*to, &with);
                    here = *to;
                }
                Step::End(End::Branch(c, then, other)) => {
                    here = if state.of(*c) != 0 { *then } else { *other };
                }
                Step::End(End::Table(n, default, to)) => {
                    let n = state.of(*n) as usize;
                    here = *to.get(n).unwrap_or(default);
                }
            }
        }
    }
}

fn unsaid(what: impl Into<String>) -> Stopped {
    Stopped::Unsaid(what.into())
}

/// The address, which `n` divides.
fn aligned(at: u64, n: u32) -> Result<u64, Stopped> {
    match at % u64::from(n) {
        0 => Ok(at),
        _ => Err(unsaid(format!("{n} bytes at {at:#x}"))),
    }
}

/// The low `n` bytes.
fn low(v: u64, n: u32) -> u64 {
    match n {
        8 => v,
        n => v & ((1 << (8 * n)) - 1),
    }
}

/// The low `n` bytes as an int with a sign.
fn signed(v: u64, n: u32) -> i64 {
    let above = 64 - 8 * n;
    (v << above) as i64 >> above
}

struct State<'a> {
    f: &'a Function,
    values: Vec<u64>,
    variables: Vec<u64>,
    /// The slots' words, where one was written.
    slots: Vec<Vec<Option<u64>>>,
}

impl State<'_> {
    fn of(&self, v: Value) -> u64 {
        self.values[v.index()]
    }

    fn all(&self, vs: &[Value]) -> Vec<u64> {
        vs.iter().map(|v| self.of(*v)).collect()
    }

    /// A call by that signature, which `call` makes. A body has what is common to all of them
    /// [further on](super::Signature::further) for as long as it takes.
    fn called(
        &self,
        sig: Sig,
        args: &[Value],
        call: impl FnOnce(&[u64]) -> Result<Vec<u64>, String>,
    ) -> Result<Vec<u64>, Stopped> {
        let sig = &self.f.signatures[sig.index()];
        let mut args = self.all(args);
        if !sig.is_a_body {
            return call(&args).map_err(unsaid);
        }
        let further = sig.further.map(|n| i64::from(n) as u64);
        let common = args.iter_mut().zip(further);
        common.for_each(|(v, more)| *v = v.wrapping_add(more));
        let mut gave = call(&args).map_err(unsaid)?;
        let own = gave.len() - COMMON;
        let common = gave[own..].iter_mut().zip(further);
        common.for_each(|(v, more)| *v = v.wrapping_sub(more));
        Ok(gave)
    }

    fn float(&self, v: Value) -> f64 {
        f64::from_bits(self.of(v))
    }

    fn size(&self, v: Value) -> u32 {
        bytes(self.f.type_of(v))
    }

    fn enter(&mut self, block: Block, with: &[u64]) {
        for (param, v) in self.f.blocks[block.index()].params.iter().zip(with) {
            self.values[param.index()] = *v;
        }
    }

    fn word(&mut self, slot: usize, offset: i32) -> Result<&mut Option<u64>, Stopped> {
        let at = usize::try_from(offset).ok().filter(|at| at % 8 == 0);
        let word = at.and_then(|at| self.slots[slot].get_mut(at / 8));
        word.ok_or_else(|| unsaid("no word of the slot"))
    }

    /// What an operation gives. A caller cuts each result to its type.
    fn op(&mut self, op: &Op, world: &mut impl World) -> Result<Vec<u64>, Stopped> {
        let place = |at: Value, offset: i32| self.of(at).wrapping_add_signed(offset.into());
        Ok(vec![match op {
            Op::Int(_, n) => *n as u64,
            Op::Float(bits) => *bits,
            Op::IntOp(op, x, y) => {
                let (n, ty) = (self.size(*x), self.f.type_of(*x));
                let (x, y) = (signed(self.of(*x), n), signed(self.of(*y), n));
                of_two_ints(*op, x, y, ty).map_err(Stopped::Fault)? as u64
            }
            Op::IntImmOp(op, x, imm) => with_a_constant(*op, self.of(*x), *imm),
            Op::IntNeg(x) => self.of(*x).wrapping_neg(),
            Op::Checked(op, x, y) => {
                let (x, y) = (self.of(*x) as i64, self.of(*y) as i64);
                let (made, over) = match op {
                    CheckedOp::Add => x.overflowing_add(y),
                    CheckedOp::Sub => x.overflowing_sub(y),
                    CheckedOp::Mul => x.overflowing_mul(y),
                    CheckedOp::Take => (x.wrapping_sub(y), x < y),
                };
                return Ok(vec![made as u64, u64::from(over)]);
            }
            Op::FloatOp(op, x, y) => {
                let (x, y) = (self.float(*x), self.float(*y));
                let made = match op {
                    FloatOp::Add => x + y,
                    FloatOp::Sub => x - y,
                    FloatOp::Mul => x * y,
                    FloatOp::Div => x / y,
                };
                made.to_bits()
            }
            Op::FloatNeg(x) => self.of(*x) ^ 1 << 63,
            Op::Sqrt(x) => self.float(*x).sqrt().to_bits(),
            Op::IntCmp(cc, x, y) => {
                let n = self.size(*x);
                u64::from(holds(*cc, self.of(*x), self.of(*y), n))
            }
            Op::IntCmpImm(cc, x, imm) => {
                let n = self.size(*x);
                u64::from(holds(*cc, self.of(*x), low(*imm as u64, n), n))
            }
            Op::FloatCmp(cc, x, y) => {
                let (x, y) = (self.float(*x), self.float(*y));
                u64::from(match cc {
                    FloatCC::Equal => x == y,
                    FloatCC::NotEqual => x != y,
                    FloatCC::LessThan => x < y,
                    FloatCC::LessThanOrEqual => x <= y,
                    FloatCC::GreaterThan => x > y,
                    FloatCC::GreaterThanOrEqual => x >= y,
                    FloatCC::Unordered => x.is_nan() || y.is_nan(),
                })
            }
            Op::ToFloat(x) => (self.of(*x) as i64 as f64).to_bits(),
            Op::ToInt(x) => {
                let x = f64::from_bits(self.of(*x));
                assert!(
                    x > -TWO_TO_63 && x < TWO_TO_63,
                    "{x} is no int: nobody looked"
                );
                x as i64 as u64
            }
            Op::Bits(_, x) | Op::Widen(_, x) | Op::Narrow(_, x) => self.of(*x),
            Op::Select(c, x, y) => match self.of(*c) {
                0 => self.of(*y),
                _ => self.of(*x),
            },
            Op::Load(ty, at, offset) => {
                let (at, n) = (place(*at, *offset), bytes(*ty));
                world.load(aligned(at, n)?, n).map_err(unsaid)?
            }
            Op::AddTo(at, offset, more) | Op::AddToCmp(_, at, offset, more) => {
                let at = aligned(place(*at, *offset), 8)?;
                let is = world
                    .load(at, 8)
                    .map_err(unsaid)?
                    .wrapping_add(*more as u64);
                world.store(at, 8, is).map_err(unsaid)?;
                match op {
                    Op::AddToCmp(IntCC::Equal, ..) => u64::from(is == 0),
                    Op::AddToCmp(..) => u64::from(is != 0),
                    _ => return Ok(Vec::new()),
                }
            }
            Op::LoadBy(ty, at, index, offset) => {
                let at = self.of(*at).wrapping_add(self.of(*index).wrapping_mul(8));
                let (at, n) = (at.wrapping_add(*offset as i64 as u64), bytes(*ty));
                world.load(aligned(at, n)?, n).map_err(unsaid)?
            }
            Op::Load16(at, offset) => {
                let at = aligned(place(*at, *offset), 2)?;
                world.load(at, 2).map_err(unsaid)?
            }
            Op::Load32(at, offset) => {
                let at = aligned(place(*at, *offset), 4)?;
                world.load(at, 4).map_err(unsaid)?
            }
            Op::Store(v, at, offset) => {
                let n = self.size(*v);
                let at = aligned(place(*at, *offset), n)?;
                world.store(at, n, self.of(*v)).map_err(unsaid)?;
                return Ok(Vec::new());
            }
            Op::HandBack(steps, ctx) => {
                let at = aligned(place(*ctx, CONTEXT_STEPS), 8)?;
                world.store(at, 8, self.of(*steps)).map_err(unsaid)?;
                return Ok(Vec::new());
            }
            Op::SlotLoad(slot, offset) => {
                let word = *self.word(slot.index(), *offset)?;
                word.ok_or_else(|| unsaid("a slot nobody wrote to"))?
            }
            Op::SlotStore(v, slot, offset) => {
                let v = self.of(*v);
                *self.word(slot.index(), *offset)? = Some(v);
                return Ok(Vec::new());
            }
            Op::Call(func, args) => {
                let (callee, sig) = self.f.callees[func.index()];
                return self.called(sig, args, |args| world.call(callee, args));
            }
            Op::CallAt(sig, at, args) => {
                let at = self.of(*at);
                return self.called(*sig, args, |args| world.call_at(at, args));
            }
        }])
    }
}

/// What an operation on two ints of a type gives, each with its sign above
/// it. The result's low bits are it.
pub(crate) fn of_two_ints(op: IntOp, x: i64, y: i64, ty: Type) -> Result<i64, Fault> {
    let least = signed(1 << (8 * bytes(ty) - 1), bytes(ty));
    match op {
        IntOp::Add => Ok(x.wrapping_add(y)),
        IntOp::Sub => Ok(x.wrapping_sub(y)),
        IntOp::And => Ok(x & y),
        IntOp::Or => Ok(x | y),
        IntOp::Div | IntOp::Rem if y == 0 => Err(Fault::DivisionByZero),
        IntOp::Div | IntOp::Rem if y == -1 && x == least => Err(Fault::DivisionOverflow),
        IntOp::Div => Ok(x.wrapping_div(y)),
        IntOp::Rem => Ok(x.wrapping_rem(y)),
    }
}

/// What an operation on an int and a constant gives. The result's low bits
/// are it.
pub(crate) fn with_a_constant(op: IntImmOp, x: u64, imm: i64) -> u64 {
    let imm = imm as u64;
    match op {
        IntImmOp::Add => x.wrapping_add(imm),
        IntImmOp::Mul => x.wrapping_mul(imm),
        IntImmOp::Or => x | imm,
        IntImmOp::Xor => x ^ imm,
        IntImmOp::ShiftDown => x >> (imm & 63),
    }
}

/// Whether `cc` holds of two ints of a type.
pub(crate) fn whether(cc: IntCC, x: i64, y: i64, ty: Type) -> bool {
    let n = bytes(ty);
    holds(cc, low(x as u64, n), low(y as u64, n), n)
}

/// Whether `cc` holds of two ints of `n` bytes.
fn holds(cc: IntCC, x: u64, y: u64, n: u32) -> bool {
    let (sx, sy) = (signed(x, n), signed(y, n));
    match cc {
        IntCC::Equal => x == y,
        IntCC::NotEqual => x != y,
        IntCC::SignedLessThan => sx < sy,
        IntCC::SignedLessThanOrEqual => sx <= sy,
        IntCC::SignedGreaterThan => sx > sy,
        IntCC::SignedGreaterThanOrEqual => sx >= sy,
        IntCC::UnsignedLessThan => x < y,
        IntCC::UnsignedLessThanOrEqual => x <= y,
        IntCC::UnsignedGreaterThan => x > y,
        IntCC::UnsignedGreaterThanOrEqual => x >= y,
    }
}

/// A world of nothing: for a function that reaches nothing.
impl World for () {
    fn load(&mut self, at: u64, _: u32) -> Result<u64, String> {
        Err(format!("nothing lies at {at:#x}"))
    }

    fn store(&mut self, at: u64, _: u32, _: u64) -> Result<(), String> {
        Err(format!("nothing lies at {at:#x}"))
    }

    fn call(&mut self, callee: Callee, _: &[u64]) -> Result<Vec<u64>, String> {
        Err(format!("no function is {callee:?}"))
    }

    fn call_at(&mut self, at: u64, _: &[u64]) -> Result<Vec<u64>, String> {
        Err(format!("no function lies at {at:#x}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{types, Builder, Signature, ADDRESS};
    use super::*;
    use types::{F64, I32, I64, I8};

    /// What the function of two values that `make` makes gives for two.
    fn given(
        takes: [Type; 2],
        gives: Type,
        make: impl FnOnce(&mut Builder, Value, Value) -> Value,
        x: u64,
        y: u64,
    ) -> Result<u64, Stopped> {
        let mut b = Builder::new(Signature::new(&takes, &[gives]));
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let made = make(&mut b, params[0], params[1]);
        b.ins().return_(&[made]);
        let f = b.finish();
        assert_eq!(f.check(), Ok(()));
        run(&f, &[x, y], &mut (), &mut 100).map(|got| got[0])
    }

    #[test]
    fn an_int_is_as_wide_as_its_type() {
        let add = |ty, x| given([ty, ty], ty, |b, x, _| b.ins().iadd_imm_s(x, 2), x, 0);
        assert_eq!(add(I64, u64::MAX), Ok(1));
        assert_eq!(add(I32, 0xffff_ffff), Ok(1));
        assert_eq!(add(I8, 0xff), Ok(1));
        // -1 of four bytes is below 0 and, without a sign, above it.
        let less = |cc| {
            given(
                [I32, I32],
                I8,
                |b, x, y| b.ins().icmp(cc, x, y),
                0xffff_ffff,
                0,
            )
        };
        assert_eq!(less(IntCC::SignedLessThan), Ok(1));
        assert_eq!(less(IntCC::UnsignedLessThan), Ok(0));
        // A constant is one of the int's type.
        let is = given(
            [I32, I32],
            I8,
            |b, x, _| b.ins().icmp_imm_s(IntCC::Equal, x, -1),
            0xffff_ffff,
            0,
        );
        assert_eq!(is, Ok(1));
        let wide = |x| given([I32, I32], I64, |b, x, _| b.ins().uextend(I64, x), x, 0);
        assert_eq!(wide(0xffff_ffff), Ok(0xffff_ffff), "zeros above it");
        let small = |x| given([I64, I64], I8, |b, x, _| b.ins().ireduce(I8, x), x, 0);
        assert_eq!(small(0x1234), Ok(0x34));
    }

    #[test]
    fn a_division_stops_the_machine_where_its_result_is_not_said() {
        let div = |x: i64, y: i64| {
            let div = |b: &mut Builder, x, y| b.ins().sdiv(x, y);
            given([I64, I64], I64, div, x as u64, y as u64).map(|got| got as i64)
        };
        let rem = |x: i64, y: i64| {
            let rem = |b: &mut Builder, x, y| b.ins().srem(x, y);
            given([I64, I64], I64, rem, x as u64, y as u64).map(|got| got as i64)
        };
        assert_eq!((div(-7, 2), rem(-7, 2)), (Ok(-3), Ok(-1)));
        let zero = Err(Stopped::Fault(Fault::DivisionByZero));
        assert_eq!((div(1, 0), rem(1, 0)), (zero.clone(), zero));
        let over = Err(Stopped::Fault(Fault::DivisionOverflow));
        assert_eq!((div(i64::MIN, -1), rem(i64::MIN, -1)), (over.clone(), over));
        assert_eq!((div(7, -1), rem(7, -1)), (Ok(-7), Ok(0)));
    }

    #[test]
    fn a_float_is_its_bits() {
        let of = |make: fn(&mut Builder, Value, Value) -> Value, x: f64, y: f64| {
            given([F64, F64], F64, make, x.to_bits(), y.to_bits()).map(f64::from_bits)
        };
        assert_eq!(
            of(|b, x, y| b.ins().fdiv(x, y), 1.0, 0.0),
            Ok(f64::INFINITY)
        );
        assert_eq!(of(|b, x, _| b.ins().sqrt(x), 2.0, 0.0), Ok(2f64.sqrt()));
        let minus = of(|b, x, _| b.ins().fneg(x), 0.0, 0.0).unwrap();
        assert!(minus.is_sign_negative());
        let holds = |cc| {
            let cmp = |b: &mut Builder, x, y| b.ins().fcmp(cc, x, y);
            given([F64, F64], I8, cmp, f64::NAN.to_bits(), 0)
        };
        assert_eq!(holds(FloatCC::NotEqual), Ok(1));
        assert_eq!(holds(FloatCC::Unordered), Ok(1));
        assert_eq!(holds(FloatCC::GreaterThanOrEqual), Ok(0));
        let near = |b: &mut Builder, x, _| b.ins().fcvt_from_sint(x);
        let big = given([I64, I64], F64, near, i64::MAX as u64, 0);
        assert_eq!(big.map(f64::from_bits), Ok(9_223_372_036_854_775_808.0));
    }

    #[test]
    fn a_checked_operation_gives_both() {
        let over =
            |op: fn(super::super::Ins<'_>, Value, Value) -> (Value, Value), x: i64, y: i64| {
                let make = |b: &mut Builder, x, y| {
                    let (made, over) = op(b.ins(), x, y);
                    let over = b.ins().uextend(I64, over);
                    let made = b.ins().imul_imm_s(made, 2);
                    b.ins().bor(made, over)
                };
                given([I64, I64], I64, make, x as u64, y as u64).map(|got| got as i64)
            };
        assert_eq!(over(|i, x, y| i.sadd_overflow(x, y), 3, 4), Ok(14));
        assert_eq!(over(|i, x, y| i.ssub_overflow(x, y), i64::MIN, 1), Ok(-1));
        assert_eq!(over(|i, x, y| i.smul_overflow(x, y), 1 << 62, 2), Ok(1));
    }

    #[test]
    fn a_loop_ends_and_one_that_does_not_runs_out() {
        // The sum of 1 to n.
        let mut b = Builder::new(Signature::new(&[I64], &[I64]));
        let first = b.create_block();
        let n = b.take_params(first)[0];
        b.switch_to_block(first);
        let (head, body, done) = (b.create_block(), b.create_block(), b.create_block());
        let (i, sum) = (b.declare_var(I64), b.declare_var(I64));
        // `sum` is read before it is written: it holds zero.
        b.def_var(i, n);
        b.ins().jump(head, &[]);
        b.switch_to_block(head);
        let now = b.use_var(i);
        b.ins().brif(now, body, done);
        b.switch_to_block(body);
        let was = b.use_var(sum);
        let is = b.ins().iadd(was, now);
        b.def_var(sum, is);
        let next = b.ins().iadd_imm_s(now, -1);
        b.def_var(i, next);
        b.ins().jump(head, &[]);
        b.switch_to_block(done);
        let sum = b.use_var(sum);
        b.ins().return_(&[sum]);
        let f = b.finish();
        assert_eq!(f.check(), Ok(()));
        let mut fuel = 100;
        assert_eq!(run(&f, &[10], &mut (), &mut fuel), Ok(vec![55]));
        // A step each: two before the loop, two at its head eleven times,
        // six in each turn, two behind it.
        assert_eq!(fuel, 100 - (2 + 11 * 2 + 10 * 6 + 2));
        assert_eq!(run(&f, &[10], &mut (), &mut 50), Err(Stopped::Fuel));
    }

    #[test]
    fn what_nobody_wrote_is_not_read() {
        let slot = |wrote| {
            let make = |b: &mut Builder, x, _| {
                let slot = b.create_slot(16);
                if wrote {
                    b.ins().stack_store(x, slot, 8);
                }
                b.ins().stack_load(slot, 8)
            };
            given([I64, I64], I64, make, 7, 0)
        };
        assert_eq!(slot(true), Ok(7));
        assert!(matches!(slot(false), Err(Stopped::Unsaid(_))));
        let load = |b: &mut Builder, at, _| b.ins().load(I64, at, 8);
        let nothing = |at| match given([ADDRESS, I64], I64, load, at, 0) {
            Err(Stopped::Unsaid(what)) => what,
            other => panic!("{other:?}"),
        };
        assert_eq!(nothing(0x10), "nothing lies at 0x18");
        assert_eq!(nothing(0x14), "8 bytes at 0x1c", "not where eight divides");
    }
}
