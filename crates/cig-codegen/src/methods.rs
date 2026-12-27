// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! `o.f(x)` where `o` is a map with a function under that name: how a script
//! writes an object. It is a call of a function value that lies in a map, and
//! machine code makes it by itself (`body/called.rs`).
//!
//! **Only of a name that the runtime has no method under.** `xs.len()` is
//! written the same way, and what `xs` is shows when the code runs. A name that
//! no text, no list and no map has a method of can be nothing but a function of
//! the script's, or an error.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{Constant, Function as BcFunction, Operand};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::value::Value;

use crate::types as typed;

/// The register of the map that `d` calls a function of by its name, and what
/// that is called with. `None` where the name may be a method of the runtime's,
/// for a receiver that is a constant, and for any other instruction.
pub(crate) fn call_of(f: &BcFunction, d: &DecodedInstr) -> Option<(u32, Vec<Operand>)> {
    let (map, args) = match d.op {
        Op::CALLM => {
            let args = (1..=d.c).map(|n| u16::try_from(d.a + n).ok().map(Operand::Reg));
            (d.a, args.collect::<Option<Vec<_>>>()?)
        }
        Op::CALLM_L => match typed::operands(d, f) {
            [Operand::Reg(map), args @ ..] => (u32::from(*map), args.to_vec()),
            _ => return None,
        },
        _ => return None,
    };
    match f.constants.get(d.b_u as usize)? {
        Constant::Str(name) if !is_the_runtimes(name) => Some((map, args)),
        _ => None,
    }
}

/// Whether a text, a list or a map has a method under this name.
fn is_the_runtimes(name: &str) -> bool {
    static NAMES: OnceLock<BTreeSet<&'static str>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let each = [
            Value::str(""),
            Value::list(Vec::new()),
            Value::map(Default::default()),
        ];
        let names = each.iter().flat_map(cigscript::stdlib::method_names);
        names
            .map(|name| name.rsplit('.').next().unwrap_or(name))
            .collect()
    });
    names.contains(name)
}
