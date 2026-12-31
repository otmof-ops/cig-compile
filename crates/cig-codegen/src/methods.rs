// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! `o.f(x)` where `o` is a map with a function under that name: how a script
//! writes an object. It is a call of a function value that lies in a map, and
//! machine code makes it by itself (`body/called.rs`).
//!
//! A name that no text, no list and no map has a method of can be nothing but a function of
//! the script's, or an error. So can one whose methods all take another number of arguments:
//! `o.cls.contains(o, x)` is no list's ([`call_of`]). `xs.len()` is written the same way, and
//! what `xs` is shows when the code runs. But a script may give its objects a function
//! `len`, and then the program says which calls go to that, as far as anybody knows
//! ([`crate::reach::Reach::own`]). Such a call asks what it is on, and the runtime makes
//! it where that is no map, or one with no such function ([`Flow::method`]).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{Constant, Function as BcFunction, Operand};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::value::Value;

use crate::flow::Flow;
use crate::types as typed;

/// The register of the map that `d` calls a function of by its name, and what
/// that is called with. `None` where that may be a method of the runtime's,
/// for a receiver that is a constant, and for any other instruction.
pub(crate) fn call_of(f: &BcFunction, d: &DecodedInstr) -> Option<(u32, Vec<Operand>)> {
    let (map, args) = parts_of(f, d)?;
    match f.constants.get(d.b_u as usize)? {
        Constant::Str(name) if !is_the_runtimes(name, args.len()) => Some((map, args)),
        _ => None,
    }
}

impl Flow {
    /// [`call_of`], and the calls of a function that a map has under a name of the
    /// runtime's ([`Flow::own`]).
    pub(crate) fn method(&self, f: &BcFunction, d: &DecodedInstr) -> Option<(u32, Vec<Operand>)> {
        match self.own.contains(&d.pc) {
            true => parts_of(f, d),
            false => call_of(f, d),
        }
    }
}

/// The register that `d` calls a method of, whoever has that, and what it is called with.
/// `None` where it is a constant, and for any other instruction.
fn parts_of(f: &BcFunction, d: &DecodedInstr) -> Option<(u32, Vec<Operand>)> {
    Some(match d.op {
        Op::CALLM => {
            let args = (1..=d.c).map(|n| u16::try_from(d.a + n).ok().map(Operand::Reg));
            (d.a, args.collect::<Option<Vec<_>>>()?)
        }
        Op::CALLM_L => match typed::operands(d, f) {
            [Operand::Reg(map), args @ ..] => (u32::from(*map), args.to_vec()),
            _ => return None,
        },
        _ => return None,
    })
}

/// How many arguments a method takes, with what it is called on: at least, and at most.
type Takes = (usize, Option<usize>);

/// Whether a text, a list or a map has a method under this name that takes so many arguments.
fn is_the_runtimes(name: &str, args: usize) -> bool {
    takes_so_many(name, args).next().is_some()
}

/// [`is_the_runtimes`] of a map alone: it has a `len` and a `get`, but no `sum` and no `join`.
pub(crate) fn a_map_has(name: &str, args: usize) -> bool {
    takes_so_many(name, args).any(|of_a_map| of_a_map)
}

/// The runtime's methods under this name that take so many arguments: whether each is a map's.
fn takes_so_many(name: &str, args: usize) -> impl Iterator<Item = bool> {
    static NAMES: OnceLock<BTreeMap<&'static str, Vec<(bool, Takes)>>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let each = [
            Value::str(""),
            Value::list(Vec::new()),
            Value::map(Default::default()),
        ];
        let mut all: BTreeMap<&'static str, Vec<(bool, Takes)>> = BTreeMap::new();
        for of in &each {
            let of_a_map = matches!(of, Value::Map(_));
            for name in cigscript::stdlib::method_names(of) {
                let method = cigscript::stdlib::method(of, name);
                let takes = method.map(|method| (of_a_map, (method.min_args, method.max_args)));
                all.entry(name).or_default().extend(takes);
            }
        }
        all
    });
    let takes = move |(_, (least, most)): &&(bool, Takes)| {
        args + 1 >= *least && most.is_none_or(|most| args < most)
    };
    let all = names.get(name).into_iter().flatten();
    all.filter(takes).map(|(of_a_map, _)| *of_a_map)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whose method it is the name says, and the number of its arguments.
    #[test]
    fn a_method_is_the_runtimes_where_one_of_that_name_takes_so_many_arguments() {
        for (name, takes) in [
            ("no_such_method", &[][..]),
            // One value: of a text and of a list.
            ("contains", &[1]),
            // A list's takes one, or a map's a second for what isn't there.
            ("get", &[1, 2]),
            ("len", &[0]),
            // A list takes a place and a value, a map a key and a value.
            ("insert", &[2]),
            ("set", &[2]),
            // As many as there are.
            ("push", &[1, 2, 3, 4]),
            // A text's takes where from, and where to if one likes.
            ("slice", &[1, 2]),
        ] {
            for args in 0..=4 {
                assert_eq!(
                    is_the_runtimes(name, args),
                    takes.contains(&args),
                    "{name} {args}"
                );
            }
        }
    }

    /// Which of them a map has: under another name, or with another number of arguments, only
    /// a function of its own can be meant.
    #[test]
    fn a_map_has_some_of_them() {
        for (name, args) in [("len", 0), ("get", 1), ("get", 2), ("has", 1), ("keys", 0)] {
            assert!(a_map_has(name, args), "{name} {args}");
        }
        for (name, args) in [
            ("sum", 0),
            ("join", 1),
            ("max", 0),
            ("upper", 0),
            ("len", 1),
        ] {
            assert!(!a_map_has(name, args), "{name} {args}");
        }
    }
}
