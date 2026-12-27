// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The builtins that work on numbers alone, and that machine code does by
//! itself: a conversion, a rounding, the smaller of two. Each is a few machine
//! instructions, where a trip to the runtime is a hundred and more.
//!
//! What is here is which calls those are, and what type each gives by the types
//! of what it is given. The code is in `body/on_numbers.rs`. It covers what the
//! builtin does with numbers it has an answer for; an error, a text that is
//! turned into a number, and an int among floats where that shows in the result
//! are the runtime's.

use std::collections::BTreeMap;

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{Constant, Function as BcFunction, Operand};
use cigscript::cig_bytecode::opcode::Op;

use crate::types::{self as typed, Ty};

/// What such a builtin does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Number {
    /// `float(x)`.
    Float,
    /// `int(x)`: without what is behind the point.
    Int,
    /// `math.floor(x)`, `math.ceil(x)` and `math.round(x)`: an int.
    Floor,
    Ceil,
    Round,
    /// `math.sqrt(x)`: a float.
    Sqrt,
    /// `math.abs(x)`, `math.min(x, y)` and `math.max(x, y)`: what they are
    /// given.
    Abs,
    Min,
    Max,
    /// `math.clamp(x, low, high)`: an int of three, and a float of any others.
    Clamp,
}

/// The builtin on numbers that `d` calls, and what it is called with: in the
/// window behind the result for a `callb`, and where its list says for a
/// `callb.l`. `None` where one of them is a constant and no number.
pub(crate) fn call_of(f: &BcFunction, d: &DecodedInstr) -> Option<(Number, Vec<Operand>)> {
    let args = match d.op {
        Op::CALLB => {
            let args = (1..=d.c).map(|n| u16::try_from(d.a + n).ok().map(Operand::Reg));
            args.collect::<Option<Vec<_>>>()?
        }
        Op::CALLB_L => typed::operands(d, f).to_vec(),
        _ => return None,
    };
    let builtin = cigscript::stdlib::builtin_catalogue().get(d.b_u as usize)?;
    let does = match (builtin.name, args.len()) {
        ("float", 1) => Number::Float,
        ("int", 1) => Number::Int,
        ("math.floor", 1) => Number::Floor,
        ("math.ceil", 1) => Number::Ceil,
        ("math.round", 1) => Number::Round,
        ("math.sqrt", 1) => Number::Sqrt,
        ("math.abs", 1) => Number::Abs,
        ("math.min", 2) => Number::Min,
        ("math.max", 2) => Number::Max,
        ("math.clamp", 3) => Number::Clamp,
        _ => return None,
    };
    let is_number = |arg: &Operand| match arg {
        Operand::Reg(_) => true,
        Operand::Const(k) => matches!(
            f.constants.get(usize::from(*k)),
            Some(Constant::Int(_) | Constant::Float(_))
        ),
    };
    args.iter().all(is_number).then_some((does, args))
}

/// The calls of these builtins in a function, by their pcs.
pub(crate) type Calls = BTreeMap<u32, (Number, Vec<Operand>)>;

/// Those of `f`, whose instructions `code` are.
pub(crate) fn calls<'a>(f: &BcFunction, code: impl Iterator<Item = &'a DecodedInstr>) -> Calls {
    code.filter_map(|d| Some((d.pc, call_of(f, d)?))).collect()
}

impl Number {
    /// The type of what it gives, of arguments of these types: whatever way the
    /// call was made, where it did not raise.
    pub(crate) fn gives(self, args: &[Ty]) -> Ty {
        let all = |ty: Ty| args.iter().all(|arg| *arg == ty);
        match self {
            Number::Float | Number::Sqrt => Ty::Float,
            Number::Int | Number::Floor | Number::Ceil | Number::Round => Ty::Int,
            // Nothing is known of one of them yet.
            _ if args.contains(&Ty::None) => Ty::None,
            _ if all(Ty::Int) => Ty::Int,
            _ if all(Ty::Float) => Ty::Float,
            // One that is no int makes all of them floats.
            Number::Clamp if args.contains(&Ty::Float) => Ty::Float,
            _ => Ty::Any,
        }
    }

    /// Whether machine code has a form for arguments of these types.
    pub(crate) fn covers(self, args: &[Ty]) -> bool {
        let numbers = args.iter().all(|arg| matches!(arg, Ty::Int | Ty::Float));
        match self {
            // Which of the two it is decides the type.
            Number::Min | Number::Max => numbers && args.windows(2).all(|two| two[0] == two[1]),
            _ => numbers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Number; 10] = [
        Number::Float,
        Number::Int,
        Number::Floor,
        Number::Ceil,
        Number::Round,
        Number::Sqrt,
        Number::Abs,
        Number::Min,
        Number::Max,
        Number::Clamp,
    ];

    /// How many arguments one takes.
    fn takes(does: Number) -> usize {
        match does {
            Number::Min | Number::Max => 2,
            Number::Clamp => 3,
            _ => 1,
        }
    }

    #[test]
    fn a_form_is_there_for_numbers_whose_result_has_one_type() {
        for does in ALL {
            let each = |ty: Ty| vec![ty; takes(does)];
            for ty in [Ty::Int, Ty::Float] {
                assert!(does.covers(&each(ty)), "{does:?} of {ty:?}");
            }
            // One that is no number, or that nobody knows, among numbers.
            for ty in [Ty::Null, Ty::Bool, Ty::Any] {
                let mut args = each(Ty::Int);
                args[0] = ty;
                assert!(!does.covers(&args), "{does:?} of {args:?}");
            }
        }
        // Of an int and a float it is one or the other, by which is less. The
        // bounds of a clamp make floats of all three.
        for does in [Number::Min, Number::Max] {
            for args in [[Ty::Int, Ty::Float], [Ty::Float, Ty::Int]] {
                assert!(!does.covers(&args), "{does:?} of {args:?}");
                assert_eq!(does.gives(&args), Ty::Any, "{does:?} of {args:?}");
            }
        }
        let mixed = [Ty::Int, Ty::Float, Ty::Int];
        assert!(Number::Clamp.covers(&mixed));
        assert_eq!(Number::Clamp.gives(&mixed), Ty::Float);
    }
}
