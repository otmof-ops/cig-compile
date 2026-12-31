// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The builtins and methods of the runtime's that are given their arguments and nothing else
//! ([`cigscript::stdlib::Alone`]): `t.slice(0, 3)`, `m.has(k)`, `str(x)`.
//!
//! They can't know who calls them. So machine code does, with the values as it has them
//! (`body/walk/alone.rs`), and the runtime stands no frame up for that. Which ones they are the
//! runtime says by their type.
//!
//! **A text in quotes** goes the same way: `"${name}: ${n}"`. Machine code hands over what lies
//! in registers, and which list of which function says what goes where.

use cig_native::layout::BUILTIN_TAKES;
use cig_native::value;
use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{Constant, Function as BcFunction, Operand};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::stdlib::{builtin_catalogue, Alone};
use cigscript::value::Builtin;

use crate::body::length_of;
use crate::numbers;
use crate::types as typed;

/// What the runtime is asked for.
#[derive(Clone, Copy)]
enum What {
    /// A builtin, or a method.
    Named(Alone),
    /// The text that the operands of this list make, one after another.
    Text(u32),
}

/// A call of such a one.
pub(crate) struct Asks {
    what: What,
    /// It is a method: what it's called on says which.
    pub(crate) is_method: bool,
    /// What it's called with. A method's first is what it is called on.
    pub(crate) args: Vec<Operand>,
}

/// The builtin or the method that `d` calls, if it is such a one, takes so many arguments,
/// and they fit into the machine's registers.
pub(crate) fn call_of(f: &BcFunction, d: &DecodedInstr) -> Option<Asks> {
    call_where(f, d, |_| false)
}

/// The same where more is known: `is_no_text` says of a register that it has none.
pub(crate) fn call_where(
    f: &BcFunction,
    d: &DecodedInstr,
    is_no_text: impl Fn(u32) -> bool,
) -> Option<Asks> {
    let window = |from: u32, n: u32| {
        let regs = (from..from + n).map(|r| u16::try_from(r).ok().map(Operand::Reg));
        regs.collect::<Option<Vec<_>>>()
    };
    let args = match d.op {
        Op::CALLB => window(d.a + 1, d.c)?,
        Op::CALLM => window(d.a, d.c + 1)?,
        Op::CALLB_L | Op::CALLM_L => typed::operands(d, f).to_vec(),
        Op::INTERP | Op::INTERP_L => return text_of(f, d, is_no_text),
        _ => return None,
    };
    let is_method = matches!(d.op, Op::CALLM | Op::CALLM_L);
    let what = match is_method {
        false => Alone::function(d.b_u, args.len()),
        true => match f.constants.get(d.b_u as usize)? {
            Constant::Str(name) => Alone::method(name, args.len()),
            _ => None,
        },
    };
    let what = what.filter(|_| args.len() <= BUILTIN_TAKES)?;
    Some(Asks {
        what: What::Named(what),
        is_method,
        args,
    })
}

/// The text that `d` puts together, if what it takes out of registers fits into the machine's.
///
/// `t = "${t}..."` is none of these: the runtime makes `t` longer where it lies, and for that it
/// has to have the register. But `"${a + 1}..."` looks the same, where the text takes the place
/// that the number was in.
fn text_of(f: &BcFunction, d: &DecodedInstr, is_no_text: impl Fn(u32) -> bool) -> Option<Asks> {
    let is_reg = |part: &&Operand| matches!(part, Operand::Reg(_));
    let (what, args) = match d.op {
        Op::INTERP => {
            let regs = (d.b_u..=d.b_u + d.c).map(|r| u16::try_from(r).ok().map(Operand::Reg));
            (
                What::Named(Alone::TEXT_OF_ALL),
                regs.collect::<Option<_>>()?,
            )
        }
        _ => {
            let parts = typed::operands(d, f);
            let grows = parts.first()?.reg() == Some(d.a) && !is_no_text(d.a);
            let args: Vec<Operand> = parts.iter().filter(is_reg).copied().collect();
            (What::Text(d.list().filter(|_| !grows)?), args)
        }
    };
    (args.len() <= BUILTIN_TAKES).then_some(Asks {
        what,
        is_method: false,
        args,
    })
}

impl Asks {
    /// What the runtime knows it by. A list has its number in the function that it's of, which
    /// `of` says. `None` where these are too large.
    pub(crate) fn number(&self, of: impl Fn(u32) -> (u32, u32)) -> Option<u32> {
        let what = match self.what {
            What::Named(what) => what,
            What::Text(list) => {
                let (func, list) = of(list);
                Alone::text(func, list)?
            }
        };
        Some(what.number())
    }

    /// The same where the text goes behind another one, which is handed over in front of what
    /// it's called with. `None` for all that isn't a text put together.
    pub(crate) fn number_behind(&self, of: impl Fn(u32) -> (u32, u32)) -> Option<u32> {
        let text = match self.what {
            What::Named(what) => what,
            What::Text(list) => {
                let (func, list) = of(list);
                Alone::text(func, list)?
            }
        };
        text.behind_another().map(Alone::number)
    }

    /// Whether it puts a text together, and so gives one whatever it's given.
    pub(crate) fn is_a_text(&self) -> bool {
        matches!(self.what, What::Text(_) | What::Named(Alone::TEXT_OF_ALL))
    }

    /// Whether there is one for a first argument with this tag.
    pub(crate) fn is_there(&self, tag: u8) -> bool {
        self.on(tag).is_some()
    }

    fn on(&self, tag: u8) -> Option<&'static Builtin> {
        match self.what {
            What::Named(what) => what.on(tag),
            What::Text(_) => None,
        }
    }

    /// Whether it may change a list or a map that it is given, whose tag is this, if anybody
    /// knows.
    pub(crate) fn changes(&self, tag: Option<u8>) -> bool {
        let changes = |tag| self.on(tag).is_some_and(|b| b.changes);
        match tag {
            Some(tag) => changes(tag),
            None => [value::STR, value::LIST, value::MAP]
                .into_iter()
                .any(changes),
        }
    }
}

/// What the runtime knows `len(x)` by: it counts a map's keys wherever they lie. (Zero is nobody's
/// number. With that the runtime does nothing, and the body leaves.)
pub(crate) fn len() -> u32 {
    let at = builtin_catalogue().iter().position(|b| b.name == "len");
    let at = at.and_then(|at| u32::try_from(at).ok());
    at.and_then(|at| Alone::function(at, 1))
        .map_or(0, Alone::number)
}

/// Whether `d` is such a call and may change a list or a map, as `m.inc(k)` does. `None` where
/// it is none.
pub(crate) fn changes(f: &BcFunction, d: &DecodedInstr) -> Option<bool> {
    call_of(f, d).map(|asks| asks.changes(None))
}

/// Whether the runtime is asked for what `d` does. What a builtin on numbers does machine code
/// does by itself, and so it finds how long something is: `math.abs(x)`, `len(x)`.
pub(crate) fn is_asked(f: &BcFunction, d: &DecodedInstr) -> bool {
    let is_done_here = numbers::call_of(f, d).is_some() || length_of(f, d).is_some();
    !is_done_here && call_of(f, d).is_some()
}

/// Whether nothing that `d` does is seen by anybody who has read something of a list, of a map
/// or of a variable: it gives something, and changes nothing. A map that has a function of its
/// own under a method's name goes another way.
pub(crate) fn is_quiet(f: &BcFunction, d: &DecodedInstr) -> bool {
    changes(f, d) == Some(false)
}
