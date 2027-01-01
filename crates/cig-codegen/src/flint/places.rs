// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Where an item lies is said by whoever reads it.
//!
//! An item of a list lies sixteen bytes times its index behind the first one. x86-64 adds a
//! register times eight at most to an address, so what is made ahead is twice the index: one
//! instruction, where a move, a shift and a sum were three. Each read says the rest
//! ([`Op::LoadBy`]). Of two lists that are read at one index nothing more is made for the
//! second. A number that lies in its list as such (cig-script's decision 0050) takes eight bytes,
//! and there the index says it all.
//!
//! **Only where nobody writes an item:** in the innermost loop that the read is in, or in the
//! whole function if it's in none. A word that was written a moment ago costs the next read of
//! it nothing on a Lion Cove core, if both say where it lies by a register and a constant. With
//! an index on either side the read waits five cycles for the store. Programs that change two
//! items over and read them again in the next step do hardly anything else.
//!
//! The address is still made where somebody wants it for itself: the runtime is told where the
//! item lies that it lets go of. That's nearly always in a cold block, and it's made there
//! ([`super::late`]), since nobody wants it on the way that runs.

use super::fold::Folded;
use super::ways::Ways;
use crate::ir::{value, Function, IntImmOp, IntOp, Op, Said, Step, Type, Value};

/// How long an item is, and by what an address multiplies. An item that's a number is as long as
/// that.
const ITEM: i64 = 16;
const TIMES: i64 = 8;

const NONE: u32 = u32::MAX;

struct Places<'a> {
    f: &'a Function,
    /// For each value the step that makes it.
    from: Vec<u32>,
    /// For each value that is an index times [`ITEM`] the one that is it times what's left.
    twice: Vec<Option<Value>>,
    /// How many values there are, those counted that are to be made.
    values: u32,
}

impl Places<'_> {
    fn made_by(&self, v: Value) -> Option<&Op> {
        match self.from[v.index()] {
            NONE => None,
            at => match self.f.step(at as usize).0 {
                Step::Op(op) => Some(op),
                _ => None,
            },
        }
    }

    /// The number of items that `v` is so many bytes of, and how long each is.
    fn items(&self, v: Value) -> Option<(Value, i64)> {
        match self.made_by(v) {
            Some(Op::IntImmOp(IntImmOp::Mul, n, size @ (ITEM | TIMES))) => Some((*n, *size)),
            _ => None,
        }
    }

    /// The address that `at` is so many items behind of, and how many bytes they are.
    fn sum(&self, at: Value) -> Option<(Value, Value)> {
        let Some(Op::IntOp(IntOp::Add, x, y)) = self.made_by(at) else {
            return None;
        };
        match (self.items(*x), self.items(*y)) {
            (_, Some(_)) => Some((*x, *y)),
            (Some(_), _) => Some((*y, *x)),
            _ => None,
        }
    }

    /// The address and the index that `at` is the sum of, if it's an item's.
    fn parts(&mut self, at: Value) -> Option<(Value, Value)> {
        let (base, items) = self.sum(at)?;
        if let Some((index, TIMES)) = self.items(items) {
            return Some((base, index));
        }
        let twice = &mut self.twice[items.index()];
        let index = *twice.get_or_insert_with(|| {
            self.values += 1;
            value(self.values - 1)
        });
        Some((base, index))
    }

    /// For each loop, by its first block, whether code of it that runs writes an item, and the
    /// same of the function.
    fn written(&self, ways: &Ways) -> (Vec<bool>, bool) {
        let (mut loops, mut any) = (vec![false; self.f.blocks()], false);
        for block in ways.order.iter().filter(|block| !self.f.is_cold(**block)) {
            let writes = |at| match self.f.step(at).0 {
                Step::Op(Op::Store(_, place, _)) => self.sum(*place).is_some(),
                _ => false,
            };
            if !self.f.steps_of(*block).any(writes) {
                continue;
            }
            any = true;
            let mut own = ways.inside(*block);
            while let Some(first) = own {
                loops[first.index()] = true;
                own = ways.around(first);
            }
        }
        (loops, any)
    }
}

/// The items of `folded` are read by their index from here on. `idle` says which of its steps
/// are to be left out.
pub(super) fn by_index(folded: &mut Folded, idle: &mut Vec<bool>) {
    let f = &folded.f;
    let mut from = vec![NONE; f.values()];
    let mut has_items = false;
    for (at, (step, makes)) in f.steps().enumerate() {
        makes.for_each(|v| from[v as usize] = at as u32);
        let is =
            |step: &Step| matches!(step, Step::Op(Op::IntImmOp(IntImmOp::Mul, _, ITEM | TIMES)));
        has_items |= is(step);
    }
    if !has_items {
        return;
    }
    let mut places = Places {
        f,
        from,
        twice: vec![None; f.values()],
        values: f.values() as u32,
    };
    let (loops, any) = places.written(&folded.ways);
    let mut said: Vec<(usize, Op)> = Vec::new();
    for block in &folded.ways.order {
        let is_written = match folded.ways.inside(*block) {
            Some(first) => loops[first.index()],
            None => any,
        };
        if is_written {
            continue;
        }
        for at in f.steps_of(*block).filter(|at| !idle[*at]) {
            if let Step::Op(Op::Load(ty, place, on)) = f.step(at).0 {
                let by_index = places.parts(*place);
                said.extend(by_index.map(|(x, i)| (at, Op::LoadBy(*ty, x, i, *on))));
            }
        }
    }
    if said.is_empty() {
        return;
    }
    let Places { twice, from, .. } = places;
    let f = &mut folded.f;
    // Twice an index is made right behind what it's made in place of.
    let mut more: Vec<(usize, Said)> = Vec::new();
    for (items, own) in (0..).zip(&twice) {
        let Some(own) = own else { continue };
        let at = from[items] as usize;
        let Step::Op(Op::IntImmOp(_, index, _)) = *f.step(at).0 else {
            continue;
        };
        let number = own.index() as u32;
        let op = Op::IntImmOp(IntImmOp::Mul, index, ITEM / TIMES);
        more.push((at + 1, (Step::Op(op), number..number + 1)));
    }
    more.iter().for_each(|_| {
        f.add_value(Type::I64);
    });
    folded.constants.resize(f.values(), None);
    for (at, op) in said {
        f.put_step(at, Step::Op(op));
    }
    more.sort_unstable_by_key(|(at, _)| *at);
    let mut new = more.iter().map(|(at, _)| *at).peekable();
    let mut left_out = Vec::with_capacity(idle.len() + more.len());
    for (at, is) in idle.iter().enumerate() {
        if new.next_if_eq(&at).is_some() {
            left_out.push(false);
        }
        left_out.push(*is);
    }
    *idle = left_out;
    f.edit(Vec::new(), more);
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use crate::flint::fold::folded_by_index;
    use crate::ir::{random, Op, Step};

    /// The random functions that hold what is made to the interpreter read items by an index.
    #[test]
    fn random_functions_reach_items_by_their_index() {
        let mut read = 0;
        for f in (0..400).flat_map(random::unit) {
            for (step, _) in folded_by_index(&f).f.steps() {
                read += usize::from(matches!(step, Step::Op(Op::LoadBy(..))));
            }
        }
        println!("{read} words are read by an index");
        assert!(read > 60, "{read}");
    }
}
