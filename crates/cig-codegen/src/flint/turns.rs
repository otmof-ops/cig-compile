// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A loop asks at the end of a turn whether there is another one.
//!
//! The generator asks it in the loop's first block, as the bytecode does, and each turn ends
//! with a jump back there. A processor gets the code of one place a cycle, and no more once
//! it has to go on elsewhere: where a turn is short, or has jumps of its own, that jump costs a
//! cycle of its own and not only a step.
//!
//! So the block with the question is there twice: once in front of the loop, and once at the end
//! of a turn, where its answer goes on in the next turn or leaves. What it makes and others use
//! is read again where they begin, if it's what a variable holds, and has a variable of its own
//! otherwise.
//!
//! Between the first question and the loop there is a block for whoever has to bring the
//! loop's variables into their registers, and one behind the last question for bringing them back.

use super::ways::Ways;
use crate::ir::{value, Block, End, Function, Op, Said, Step, Type, Value, Variable};

/// How many steps the first block has at the most that are more than reading a variable.
const SHORT: usize = 8;

/// How many of its values get a variable at the most.
const FEW: usize = 3;

/// How many ways back it is put at the end of at the most, those that seldom run counted.
const ENDS: usize = 3;

struct Turns<'a> {
    f: &'a mut Function,
    ways: &'a Ways,
    steps: &'a mut Vec<Vec<Said>>,
    types: &'a mut Vec<Type>,
    /// The blocks in the order they lie in.
    filled: &'a mut Vec<Block>,
    /// For each value that a loop's first block makes the other blocks that use it.
    uses: Vec<Vec<Block>>,
}

/// Do so with every loop where that's possible, and say how many those were. The ways are others
/// behind this.
pub(super) fn at_their_ends(
    f: &mut Function,
    ways: &Ways,
    steps: &mut Vec<Vec<Said>>,
    types: &mut Vec<Type>,
    filled: &mut Vec<Block>,
) -> usize {
    #[cfg(test)]
    if super::one::tests::KEEP.get() {
        return 0;
    }
    let firsts: Vec<Block> = (ways.order.iter().copied())
        .filter(|block| ways.begins(*block) && !f.is_cold(*block))
        .collect();
    if firsts.is_empty() {
        return 0;
    }
    let mut made: Vec<Option<Block>> = vec![None; types.len()];
    for first in &firsts {
        for (_, makes) in &steps[first.index()] {
            makes.clone().for_each(|v| made[v as usize] = Some(*first));
        }
    }
    let mut uses = vec![Vec::new(); types.len()];
    for block in &ways.order {
        for (step, _) in &steps[block.index()] {
            step.each_use(|v| {
                let uses: &mut Vec<Block> = &mut uses[v.index()];
                if made[v.index()].is_some_and(|first| first != *block)
                    && uses.last() != Some(block)
                {
                    uses.push(*block);
                }
            });
        }
    }
    let mut this = Turns {
        f,
        ways,
        steps,
        types,
        filled,
        uses,
    };
    // A loop before those inside: what its first block makes they may use in theirs.
    firsts.into_iter().filter(|first| this.turn(*first)).count()
}

/// How what a loop's first block makes gets to who uses it.
enum How {
    /// It's what this variable holds behind the block.
    Read(Variable),
    /// It gets a variable.
    Own,
}

impl Turns<'_> {
    /// Whether there's a way from `from` back to the loop's first block on which none seldom runs.
    fn turns_from(&self, from: Block, first: Block) -> bool {
        let (mut seen, mut open) = (vec![first], vec![first]);
        while let Some(to) = open.pop() {
            for way in &self.ways.into[to.index()] {
                if *way == from {
                    return !self.f.is_cold(from);
                }
                let is_new = !self.f.is_cold(*way) && self.ways.is_in(*way, first);
                if is_new && !seen.contains(way) {
                    seen.push(*way);
                    open.push(*way);
                }
            }
        }
        false
    }

    fn turn(&mut self, first: Block) -> bool {
        let own = &self.steps[first.index()];
        let Some((Step::End(End::Branch(_, then, other)), _)) = own.last() else {
            return false;
        };
        let stays = |to: Block| self.ways.is_in(to, first);
        let (body, out) = match (stays(*then), stays(*other)) {
            (true, false) => (*then, *other),
            (false, true) => (*other, *then),
            // The loop may go on where it's left, by a block that seldom runs: a list has its items
            // another way than they were looked for.
            (true, true) => match (
                self.turns_from(*then, first),
                self.turns_from(*other, first),
            ) {
                (true, false) => (*then, *other),
                (false, true) => (*other, *then),
                _ => return false,
            },
            _ => return false,
        };
        let reckons = |(step, _): &&Said| !matches!(step, Step::Read(_));
        let calls = |(step, _): &Said| matches!(step, Step::Op(Op::Call(..) | Op::CallAt(..)));
        // A question that a cold block answers isn't the loop's: it's asked in each turn, and the
        // loop goes on by another one.
        if self.f.is_cold(out)
            || self.f.is_cold(body)
            || self.ways.into[body.index()][..] != [first]
            || own.iter().filter(reckons).count() > SHORT
            || own.iter().any(calls)
        {
            return false;
        }
        let ends: Vec<Block> = (self.ways.into[first.index()].iter().copied())
            .filter(|way| self.ways.passes(first, *way))
            .collect();
        let jumps = |end: &Block| {
            let last = self.steps[end.index()].last();
            matches!(last, Some((Step::End(End::Jump(..)), _)))
        };
        let is_warm = ends.iter().any(|end| !self.f.is_cold(*end));
        // A turn that does everything before its question asks at its end already: what goes on
        // there only leads back.
        let leads_back = |(step, _): &Said| !matches!(step, Step::Op(_));
        let is_last = ends[..] == [body] && self.steps[body.index()].iter().all(leads_back);
        if ends.len() > ENDS || !is_warm || is_last || !ends.iter().all(jumps) {
            return false;
        }
        // Whoever uses what the block makes has it from where the loop goes on, or from where it
        // was left.
        let is_left_by_it = self.ways.into[out.index()][..] == [first];
        let mut used: Vec<(Value, How)> = Vec::new();
        for (at, (step, makes)) in own.iter().enumerate() {
            for v in makes.clone() {
                let has_it = |b: &Block| {
                    self.ways.passes(body, *b) || is_left_by_it && self.ways.passes(out, *b)
                };
                let uses = &self.uses[v as usize];
                if uses.is_empty() {
                    continue;
                }
                if !uses.iter().all(has_it) {
                    return false;
                }
                let how = match step {
                    Step::Read(var) => {
                        let writes =
                            |(step, _): &Said| matches!(step, Step::Write(x, _) if x == var);
                        match own[at..].iter().any(writes) {
                            true => How::Own,
                            false => How::Read(*var),
                        }
                    }
                    _ => How::Own,
                };
                used.push((value(v), how));
            }
        }
        let own = used.iter().filter(|(_, how)| matches!(how, How::Own));
        if own.count() > FEW {
            return false;
        }
        self.make(first, (body, out), ends, used);
        true
    }

    fn make(
        &mut self,
        first: Block,
        (body, out): (Block, Block),
        ends: Vec<Block>,
        used: Vec<(Value, How)>,
    ) {
        // What each of them is read of, in front of who uses it.
        let mut reads: Vec<(Value, Variable)> = Vec::new();
        for (v, how) in used {
            let var = match how {
                How::Read(var) => var,
                How::Own => {
                    let var = self.f.add_variable(self.types[v.index()]);
                    let own = &mut self.steps[first.index()];
                    own.insert(own.len() - 1, (Step::Write(var, v), 0..0));
                    var
                }
            };
            reads.push((v, var));
        }
        for (v, var) in reads {
            let uses = std::mem::take(&mut self.uses[v.index()]);
            for from in [body, out] {
                let below = |b: &&Block| self.ways.passes(from, **b);
                let below: Vec<Block> = uses.iter().filter(below).copied().collect();
                if below.is_empty() {
                    continue;
                }
                let again = self.another(v);
                for block in below {
                    for (step, _) in &mut self.steps[block.index()] {
                        step.each_use_mut(|x| {
                            if *x == v {
                                *x = again;
                            }
                        });
                    }
                }
                let number = again.index() as u32;
                self.steps[from.index()].insert(0, (Step::Read(var), number..number + 1));
            }
        }
        // The question once more at each end.
        for end in ends {
            let mut names: Vec<(Value, Value)> = Vec::new();
            let mut own = self.steps[first.index()].clone();
            for (step, makes) in &mut own {
                step.each_use_mut(|v| {
                    if let Some((_, again)) = names.iter().find(|(x, _)| x == v) {
                        *v = *again;
                    }
                });
                let from = self.types.len() as u32;
                for v in makes.clone() {
                    let again = self.another(value(v));
                    names.push((value(v), again));
                }
                *makes = from..from + makes.len() as u32;
            }
            let behind = self.block_behind(end, out);
            if let Some((Step::End(End::Branch(_, then, other)), _)) = own.last_mut() {
                let to = if *then == out { then } else { other };
                *to = behind;
            }
            let steps = &mut self.steps[end.index()];
            steps.pop();
            steps.append(&mut own);
        }
        let front = self.block_behind(first, body);
        if let Some((Step::End(End::Branch(_, then, other)), _)) =
            self.steps[first.index()].last_mut()
        {
            let to = if *then == body { then } else { other };
            *to = front;
        }
    }

    /// A value more, of the type that `like` has.
    fn another(&mut self, like: Value) -> Value {
        self.types.push(self.types[like.index()]);
        self.uses.push(Vec::new());
        value(self.types.len() as u32 - 1)
    }

    /// A block more, which lies behind `from` and goes on in `to`.
    fn block_behind(&mut self, from: Block, to: Block) -> Block {
        let block = self.f.add_block(self.f.is_cold(from));
        let on = (Step::End(End::Jump(to, Vec::new())), 0..0);
        self.steps.push(vec![on]);
        let at = self.filled.iter().position(|own| *own == from);
        self.filled
            .insert(at.map_or(self.filled.len(), |at| at + 1), block);
        block
    }
}
