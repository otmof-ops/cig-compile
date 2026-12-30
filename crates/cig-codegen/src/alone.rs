// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The builtins and methods of the runtime's that are given their arguments and nothing else
//! ([`cigscript::stdlib::Alone`]): `t.slice(0, 3)`, `m.has(k)`, `str(x)`.
//!
//! They can't know who calls them. So machine code does, with the values as it has them
//! (`body/walk/alone.rs`), and the runtime stands no frame up for that. Which ones they are the
//! runtime says by their type.

use cig_native::layout::BUILTIN_TAKES;
use cig_native::value;
use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{Constant, Function as BcFunction, Operand};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::stdlib::Alone;

use crate::types as typed;

/// A call of such a one.
pub(crate) struct Asks {
    what: Alone,
    /// It is a method: what it's called on says which.
    pub(crate) is_method: bool,
    /// What it's called with. A method's first is what it is called on.
    pub(crate) args: Vec<Operand>,
}

/// The builtin or the method that `d` calls, if it is such a one, takes so many arguments,
/// and they fit into the machine's registers.
pub(crate) fn call_of(f: &BcFunction, d: &DecodedInstr) -> Option<Asks> {
    let window = |from: u32, n: u32| {
        let regs = (from..from + n).map(|r| u16::try_from(r).ok().map(Operand::Reg));
        regs.collect::<Option<Vec<_>>>()
    };
    let args = match d.op {
        Op::CALLB => window(d.a + 1, d.c)?,
        Op::CALLM => window(d.a, d.c + 1)?,
        Op::CALLB_L | Op::CALLM_L => typed::operands(d, f).to_vec(),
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
        what,
        is_method,
        args,
    })
}

impl Asks {
    /// What the runtime knows it by.
    pub(crate) fn number(&self) -> u32 {
        self.what.number()
    }

    /// Whether there is one for a first argument with this tag.
    pub(crate) fn is_there(&self, tag: u8) -> bool {
        self.what.on(tag).is_some()
    }

    /// Whether it may change a list or a map that it is given, whose tag is this, if anybody
    /// knows.
    pub(crate) fn changes(&self, tag: Option<u8>) -> bool {
        let changes = |tag| self.what.on(tag).is_some_and(|b| b.changes);
        match tag {
            Some(tag) => changes(tag),
            None => [value::STR, value::LIST, value::MAP]
                .into_iter()
                .any(changes),
        }
    }
}

/// Whether `d` is such a call and may change a list or a map, as `m.inc(k)` does. `None` where
/// it is none.
pub(crate) fn changes(f: &BcFunction, d: &DecodedInstr) -> Option<bool> {
    call_of(f, d).map(|asks| asks.changes(None))
}

/// Whether nothing that `d` does is seen by anybody who has read something of a list, of a map
/// or of a variable: it gives something, and changes nothing. A map that has a function of its
/// own under a method's name goes another way.
pub(crate) fn is_quiet(f: &BcFunction, d: &DecodedInstr) -> bool {
    changes(f, d) == Some(false)
}
