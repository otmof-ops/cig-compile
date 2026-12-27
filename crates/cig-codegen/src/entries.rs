// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The typed entries of a module's functions, as the bodies know them that
//! call one (decision 0026, "A call of a typed entry").
//!
//! A function that works on numbers alone is compiled for the types of its
//! arguments, with no frame and no value in memory ([`crate::link`]). The VM
//! calls such an entry for a call whose arguments fit it. Where a body knows
//! what its arguments are it can do the same by itself: the function's row says
//! where the entry is, once the VM has called it.
//!
//! An entry works on its arguments and on nothing else. So a call of one takes
//! nothing out of view, needs no frame whole, and can be made again: when it
//! comes back with an error the runtime makes the call, and raises that error
//! where the interpreter would.

use std::collections::BTreeMap;
use std::sync::Arc;

use cig_native::frames::signature;
use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::Function as BcFunction;
use cigscript::cig_bytecode::opcode::Op;

use crate::flow::Flow;
use crate::types::Ty;

/// A typed entry of a function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The function, by its number in the module.
    pub(crate) func: u32,
    /// What its arguments have to be, and what it gives.
    pub(crate) takes: Vec<Ty>,
    pub(crate) gives: Ty,
    /// The number the function's row has beside an entry of this kind
    /// ([`signature`]).
    pub(crate) signature: u32,
}

/// The entries a section has, by the function each is of.
#[derive(Debug, Clone, Default)]
pub(crate) struct Entries(BTreeMap<u32, Vec<Arc<Entry>>>);

impl Entries {
    /// None: a section of bodies alone.
    pub(crate) const NONE: Entries = Entries(BTreeMap::new());

    /// Those of the rows of a section.
    pub(crate) fn of(rows: &[cig_native::Entry]) -> Entries {
        let ty = |t: &cig_native::Ty| match t {
            cig_native::Ty::Null => Ty::Null,
            cig_native::Ty::Bool => Ty::Bool,
            cig_native::Ty::Int => Ty::Int,
            cig_native::Ty::Float => Ty::Float,
        };
        let mut each: BTreeMap<u32, Vec<Arc<Entry>>> = BTreeMap::new();
        for row in rows {
            each.entry(row.func).or_default().push(Arc::new(Entry {
                func: row.func,
                takes: row.args.iter().map(ty).collect(),
                gives: ty(&row.ret),
                signature: signature(&row.args, row.ret),
            }));
        }
        Entries(each)
    }

    /// Those of the functions `f` calls by their indexes, by their places in
    /// its table of callees.
    pub(crate) fn known_to(&self, f: &BcFunction) -> BTreeMap<u32, Vec<Arc<Entry>>> {
        let callees = (0u32..).zip(&f.callees);
        let theirs = callees.filter_map(|(k, func)| Some((k, self.0.get(func)?.clone())));
        theirs.collect()
    }
}

/// The entry the call `d` goes to, where its registers are of the types of
/// `row` and one takes just those.
pub(crate) fn called<'a>(flow: &'a Flow, d: &DecodedInstr, row: &[Ty]) -> Option<&'a Arc<Entry>> {
    if d.op != Op::CALLF {
        return None;
    }
    let first = d.a as usize + 1;
    let args = row.get(first..first + d.b_u as usize)?;
    flow.typed
        .get(&d.c)?
        .iter()
        .find(|entry| entry.takes == args)
}
