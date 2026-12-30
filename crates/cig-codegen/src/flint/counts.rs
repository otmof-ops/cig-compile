// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What is added to a word in memory is added there.
//!
//! Every block of cig's heap counts its holders in a word of its own. One more is a read, a sum
//! and a store, and one less has a question between: whether that was the last one. x86-64 has
//! an instruction for the first ([`Op::AddTo`]), and the flags of the same one answer the
//! second ([`Op::AddToCmp`]).
//!
//! So the count is taken down before it's known whether anybody else holds the block. On the way
//! where nobody does the word is put back, since whoever lets go of the block reads it again.

use super::fold::{Constant, Folded};
use super::ways::Ways;
use crate::ir::{value, Block, End, Function, IntCC, IntImmOp, Op, Said, Step, Type, Value};

/// One word that is read, changed and written.
struct Word {
    at: Value,
    on: i32,
}

struct Counts<'a> {
    f: &'a Function,
    ways: &'a Ways,
    from: Vec<u32>,
    uses: Vec<u32>,
}

#[derive(Default)]
struct Changes {
    /// What stands in a step's place.
    instead: Vec<(usize, Op)>,
    /// The steps that go.
    gone: Vec<usize>,
    /// The blocks that begin with putting this number back.
    back: Vec<(Block, Word, i64)>,
}

impl Counts<'_> {
    fn op(&self, v: Value) -> Option<(usize, &Op)> {
        let at = self.from[v.index()] as usize;
        match self.f.step(at).0 {
            Step::Op(op) => Some((at, op)),
            _ => None,
        }
    }

    /// The read that makes `v`, if it's of a whole word.
    fn read(&self, v: Value) -> Option<(usize, Word)> {
        match self.op(v)? {
            (step, Op::Load(Type::I64, at, on)) => Some((step, Word { at: *at, on: *on })),
            _ => None,
        }
    }

    /// Whether the steps between do nothing but make values, and read nothing if `silent`.
    fn only_makes(&self, mut steps: std::ops::Range<usize>, silent: bool) -> bool {
        steps.all(|at| match self.f.step(at).0 {
            Step::Op(Op::Load(..) | Op::Load16(..) | Op::Load32(..)) => !silent,
            step => step.only_makes(),
        })
    }

    /// The store at `at` in a block that begins at `begins` puts there what a word was and a
    /// constant more: what it was, the sum's step, the word and the constant.
    fn sum(&self, at: usize) -> Option<(Value, usize, Word, i64)> {
        let Step::Op(Op::Store(sum, to, on)) = self.f.step(at).0 else {
            return None;
        };
        let (made, Op::IntImmOp(IntImmOp::Add, was, n)) = self.op(*sum)? else {
            return None;
        };
        let word = Word { at: *to, on: *on };
        let is_its = self.uses[sum.index()] == 1 && i32::try_from(*n).is_ok();
        is_its.then_some((*was, made, word, *n))
    }

    fn is_that(&self, read: &Word, word: &Word) -> bool {
        (read.at, read.on) == (word.at, word.on)
    }

    /// The changes of a block that ends with a question about a count.
    fn one_less(&self, block: Block, changes: &mut Changes) -> Option<()> {
        let steps = self.f.steps_of(block);
        let end = steps.clone().next_back()?;
        let Step::End(End::Branch(c, then, other)) = self.f.step(end).0 else {
            return None;
        };
        let (asks, Op::IntCmpImm(how, was, last)) = self.op(*c)? else {
            return None;
        };
        let (is, isnt) = match how {
            IntCC::Equal => (*then, *other),
            IntCC::NotEqual => (*other, *then),
            _ => return None,
        };
        let has_one_way = |to: Block| self.ways.into[to.index()][..] == [block];
        if is == isnt || !has_one_way(is) || !has_one_way(isnt) || asks + 1 != end {
            return None;
        }
        let (read, word) = self.read(*was)?;
        if !steps.contains(&read) || !self.only_makes(read + 1..asks, false) {
            return None;
        }
        // The first thing that is done where others hold it is that there's one less.
        let begins = self.f.steps_of(isnt);
        let store = begins.clone().find(|at| !self.f.step(*at).0.only_makes())?;
        let (its, made, to, n) = self.sum(store)?;
        let is_all = its == *was
            && n == -last
            && self.is_that(&word, &to)
            && begins.contains(&made)
            && self.uses[was.index()] == 2
            && self.uses[c.index()] == 1
            && self.only_makes(begins.start..store, true);
        if !is_all {
            return None;
        }
        changes
            .instead
            .push((asks, Op::AddToCmp(*how, word.at, word.on, n)));
        changes.gone.extend([read, made, store]);
        changes.back.push((is, word, *last));
        Some(())
    }

    /// The changes of a store that puts back what was read and a constant more.
    fn more(&self, block: Block, at: usize, changes: &mut Changes) -> Option<()> {
        let (was, made, to, n) = self.sum(at)?;
        let (read, word) = self.read(was)?;
        let is_all = self.is_that(&word, &to)
            && self.uses[was.index()] == 1
            && self.f.steps_of(block).contains(&read)
            && self.only_makes(read + 1..at, false);
        if !is_all {
            return None;
        }
        changes.instead.push((at, Op::AddTo(word.at, word.on, n)));
        changes.gone.extend([read, made]);
        Some(())
    }
}

/// `folded` with what is added to memory added there.
pub(super) fn in_memory(mut folded: Folded) -> Folded {
    let f = &folded.f;
    let (mut from, mut uses) = (vec![0; f.values()], vec![0; f.values()]);
    for (at, (step, makes)) in f.steps().enumerate() {
        makes.for_each(|v| from[v as usize] = at as u32);
        step.each_use(|v| uses[v.index()] += 1);
    }
    let counts = Counts {
        ways: &folded.ways,
        f,
        from,
        uses,
    };
    let mut changes = Changes::default();
    for block in &counts.ways.order {
        counts.one_less(*block, &mut changes);
        for at in f.steps_of(*block) {
            counts.more(*block, at, &mut changes);
        }
    }
    if !changes.instead.is_empty() {
        carry_out(&mut folded, changes);
    }
    folded
}

fn carry_out(folded: &mut Folded, changes: Changes) {
    let Changes {
        instead,
        gone,
        back,
    } = changes;
    let f = &mut folded.f;
    for (at, op) in instead {
        f.put_step(at, Step::Op(op));
    }
    let mut goes = vec![false; f.len()];
    gone.into_iter().for_each(|at| goes[at] = true);
    let mut steps: Vec<Vec<Said>> = vec![Vec::new(); f.blocks()];
    for (block, word, last) in back {
        let number = f.add_value(Type::I64).index() as u32;
        folded.constants.push(Some(Constant::Int(last)));
        steps[block.index()].extend([
            (Step::Op(Op::Int(Type::I64, last)), number..number + 1),
            (Step::Op(Op::Store(value(number), word.at, word.on)), 0..0),
        ]);
    }
    let mut filled = Vec::new();
    for block in f.filled().collect::<Vec<_>>() {
        let mut own = std::mem::take(&mut steps[block.index()]);
        let left = f.steps_of(block).filter(|at| !goes[*at]);
        own.extend(left.map(|at| f.said(at)));
        filled.push((block, own));
    }
    f.fill_anew(filled);
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::flint::fold::folded;
    use crate::ir::random;

    /// The random functions that hold what is made to the interpreter have words that get one
    /// more, and words that get one less with a question about it.
    #[test]
    fn random_functions_count_in_memory() {
        let (mut more, mut less) = (0, 0);
        for f in (0..400).flat_map(random::unit) {
            for (step, _) in in_memory(folded(&f)).f.steps() {
                more += usize::from(matches!(step, Step::Op(Op::AddTo(..))));
                less += usize::from(matches!(step, Step::Op(Op::AddToCmp(..))));
            }
        }
        println!("{more} words get a constant more in memory, {less} with a question");
        assert!(more > 25, "{more}");
        assert!(less > 25, "{less}");
    }
}
