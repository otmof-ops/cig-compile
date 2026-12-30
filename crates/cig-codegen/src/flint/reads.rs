// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What one operation alone wants to read, it reads itself.
//!
//! x86-64 compares a register with a word of memory, adds one to it or divides by it in one
//! instruction. The processor takes that for one step, where a read and the operation behind it
//! are two, and what was read needs no register. So a read whose value one operation uses
//! stands right in front of that one here, and the emitter says both at once.
//!
//! - **It goes past what reads and reckons, never past what writes:** a store, or a call. The
//!   operation may be blocks further on, if there's one way there and nothing on it writes.
//! - **A cold block reads again.** It mostly wants what the way that runs has just looked at:
//!   the kind of a value that isn't the expected one, the length of a list that is too short.
//!   Where nothing writes on the way there, such a block has a read of its own at its
//!   beginning, and the way that runs has one user left, or none.
//! - **The bits of a float are read as a float**, where nobody wants them as an int.
//!
//! A byte that is compared with a constant takes two steps either way, and three where its
//! address has an index. What is saved there is code, and a register.

use super::fold::Folded;
use super::ways::Ways;
use crate::ir::{value, Block, CheckedOp, FloatOp, Function, IntOp, Op, Said, Step, Type, Value};

/// How many blocks and steps lie between a read and its user at most: what is wanted is wanted
/// soon, and whoever looks for it looks at all that lies between.
const FAR: usize = 48;

const NONE: u32 = u32::MAX;

/// Whether the operation reads from memory what may be read elsewhere as well.
fn reads(op: &Op) -> bool {
    matches!(op, Op::Load(..) | Op::Load16(..) | Op::Load32(..))
}

/// Whether the step may change what a read reads.
fn writes(step: &Step) -> bool {
    matches!(
        step,
        Step::Op(Op::Store(..) | Op::AddTo(..) | Op::AddToCmp(..) | Op::Call(..) | Op::CallAt(..))
    )
}

/// Whether `step` can take from memory what `read` reads as `v`.
pub(super) fn is_read_by(read: &Op, v: Value, step: &Step) -> bool {
    let (Op::Load(ty, ..), Step::Op(op)) = (read, step) else {
        return false;
    };
    let is_one = |x: &Value, y: &Value| (*x == v) != (*y == v);
    let is_second = |x: &Value, y: &Value| *x != v && *y == v;
    let is_word = matches!(ty, Type::I32 | Type::I64);
    match op {
        Op::IntCmp(_, x, y) | Op::FloatCmp(_, x, y) => is_one(x, y),
        Op::IntOp(IntOp::Add | IntOp::And | IntOp::Or, x, y) => is_word && is_one(x, y),
        Op::IntOp(IntOp::Sub, x, y) => is_word && is_second(x, y),
        Op::Checked(CheckedOp::Add | CheckedOp::Mul, x, y) => is_one(x, y),
        Op::Checked(CheckedOp::Sub, x, y) => is_second(x, y),
        Op::FloatOp(FloatOp::Add | FloatOp::Mul, x, y) => is_one(x, y),
        Op::FloatOp(FloatOp::Sub | FloatOp::Div, x, y) => is_second(x, y),
        Op::Sqrt(x) | Op::ToFloat(x) | Op::Widen(_, x) => *x == v,
        _ => false,
    }
}

/// A read, and who wants what it reads.
struct Read {
    v: Value,
    at: (Block, usize),
    /// The steps that use it, each as often as it does.
    warm: Vec<(Block, usize)>,
    cold: Vec<(Block, usize)>,
}

struct Reads<'a> {
    f: &'a Function,
    ways: &'a Ways,
    /// Whether anything in the block writes.
    writes: Vec<bool>,
}

/// What is done about the reads.
#[derive(Default)]
struct Moves {
    /// The steps that go right in front of another one: that one's number, and theirs.
    to: Vec<(usize, usize)>,
    /// The steps that read as a float what they took the bits of, and what they read.
    floats: Vec<(usize, Op)>,
    /// The values that are read again, each at the beginning of a block.
    again: Vec<(Value, usize, Block)>,
}

/// `folded` with its reads where they are wanted.
pub(super) fn beside(mut folded: Folded) -> Folded {
    // A float that is read as one may be read by who reckons with it.
    for floats in [true, false] {
        let moves = Reads::of(&folded.f, &folded.ways).moves(floats);
        if !moves.is_none() {
            carry_out(&mut folded.f, &folded.ways, moves);
            folded.constants.resize(folded.f.values(), None);
        }
    }
    folded
}

impl Moves {
    fn is_none(&self) -> bool {
        self.to.is_empty() && self.floats.is_empty() && self.again.is_empty()
    }
}

impl Reads<'_> {
    fn of<'a>(f: &'a Function, ways: &'a Ways) -> Reads<'a> {
        let mut own = vec![false; f.blocks()];
        for block in &ways.order {
            own[block.index()] = f.steps_of(*block).any(|at| writes(f.step(at).0));
        }
        Reads {
            f,
            ways,
            writes: own,
        }
    }

    fn all(&self) -> Vec<Read> {
        let mut all: Vec<Read> = Vec::new();
        let mut number = vec![NONE; self.f.values()];
        for block in &self.ways.order {
            for at in self.f.steps_of(*block) {
                let (step, makes) = self.f.step(at);
                step.each_use(|v| {
                    if let Some(read) = all.get_mut(number[v.index()] as usize) {
                        match self.f.is_cold(*block) {
                            true => read.cold.push((*block, at)),
                            false => read.warm.push((*block, at)),
                        }
                    }
                });
                if matches!(step, Step::Op(op) if reads(op)) && !self.f.is_cold(*block) {
                    number[makes.start as usize] = all.len() as u32;
                    all.push(Read {
                        v: value(makes.start),
                        at: (*block, at),
                        warm: Vec::new(),
                        cold: Vec::new(),
                    });
                }
            }
        }
        all
    }

    fn moves(&self, floats: bool) -> Moves {
        let (mut moves, mut has_one) = (Moves::default(), vec![false; self.f.len()]);
        for read in self.all() {
            let (from, at) = read.at;
            let op = self.f.step(at).0;
            let Step::Op(op) = op else { continue };
            let user = match read.warm[..] {
                [] if !read.cold.is_empty() => None,
                [user] => Some(user),
                _ => continue,
            };
            if let Some((block, by)) = user {
                let step = self.f.step(by).0;
                let is_wanted = match (floats, op, step) {
                    (true, Op::Load(Type::I64, ..), Step::Op(Op::Bits(Type::F64, _))) => true,
                    (true, ..) => false,
                    // An operation has one word from memory.
                    (false, op, step) => is_read_by(op, read.v, step) && !has_one[by],
                };
                if !is_wanted || !self.is_as_it_was(read.at, (block, by)) {
                    continue;
                }
            } else if floats {
                continue;
            }
            let Some(again) = self.again((from, at), &read.cold) else {
                continue;
            };
            moves
                .again
                .extend(again.into_iter().map(|to| (read.v, at, to)));
            match (user, op) {
                (Some((_, by)), Op::Load(_, place, on)) if floats => {
                    moves.floats.push((by, Op::Load(Type::F64, *place, *on)));
                }
                (Some((_, by)), _) => {
                    has_one[by] = true;
                    moves.to.push((by, at));
                }
                (None, _) => {}
            }
        }
        moves.to.sort_unstable();
        moves.again.sort_by_key(|(v, ..)| v.index());
        moves
    }

    /// The block that is the one way into another.
    fn before(&self, block: Block) -> Option<Block> {
        match self.ways.into[block.index()][..] {
            [from] => Some(from),
            _ => None,
        }
    }

    fn writes_between(&self, from: usize, to: usize) -> bool {
        (from..to).any(|at| writes(self.f.step(at).0))
    }

    /// Whether there's one way from a read to a step, and nothing on it writes.
    fn is_as_it_was(&self, (from, at): (Block, usize), (block, by): (Block, usize)) -> bool {
        if from == block {
            return by - at <= FAR && !self.writes_between(at + 1, by);
        }
        let begins = self.f.steps_of(block).start;
        by - begins <= FAR
            && !self.writes_between(begins, by)
            && self.is_so_there((from, at), block)
    }

    /// Whether there's one way from a read to a block's beginning, and nothing on it writes.
    fn is_so_there(&self, (from, at): (Block, usize), block: Block) -> bool {
        let mut to = block;
        for _ in 0..FAR {
            let Some(before) = self.before(to) else {
                return false;
            };
            if before == from {
                return !self.writes_between(at + 1, self.f.steps_of(from).end);
            }
            if self.writes[before.index()] {
                return false;
            }
            to = before;
        }
        false
    }

    /// The cold blocks that read again what these cold steps use: the first ones on the ways
    /// there. None, if one of them can't.
    fn again(&self, read: (Block, usize), cold: &[(Block, usize)]) -> Option<Vec<Block>> {
        let mut again: Vec<Block> = Vec::new();
        for (block, _) in cold {
            if again.iter().any(|first| self.ways.passes(*first, *block)) {
                continue;
            }
            let mut first = *block;
            while self.f.is_cold(self.ways.above(first)) {
                first = self.ways.above(first);
            }
            if !self.is_so_there(read, first) {
                return None;
            }
            again.push(first);
        }
        Some(again)
    }
}

fn carry_out(f: &mut Function, ways: &Ways, moves: Moves) {
    let Moves { to, floats, again } = moves;
    for (at, op) in floats {
        f.put_step(at, Step::Op(op));
    }
    let mut steps: Vec<Vec<Said>> = vec![Vec::new(); f.blocks()];
    // What is read again has a number of its own there, and in all that comes behind it alone.
    let mut numbers: Vec<(Value, Block, Value)> = Vec::new();
    for (v, at, block) in again {
        let number = f.add_value(f.type_of(v));
        let own = number.index() as u32;
        steps[block.index()].push((f.said(at).0, own..own + 1));
        numbers.push((v, block, number));
    }
    let mut goes = vec![false; f.len()];
    to.iter().for_each(|(_, at)| goes[*at] = true);
    for block in f.filled().collect::<Vec<_>>() {
        let is_cold = f.is_cold(block);
        for at in f.steps_of(block) {
            if goes[at] {
                continue;
            }
            if let Ok(n) = to.binary_search_by_key(&at, |(by, _)| *by) {
                steps[block.index()].push(f.said(to[n].1));
            }
            let (mut step, makes) = f.said(at);
            if is_cold {
                step.each_use_mut(|v| {
                    let from = numbers.partition_point(|(x, ..)| x.index() < v.index());
                    let own = numbers[from..].iter().take_while(|(x, ..)| x == v);
                    let own = own
                        .copied()
                        .find(|(_, first, _)| ways.passes(*first, block));
                    if let Some((.., number)) = own {
                        *v = number;
                    }
                });
            }
            steps[block.index()].push((step, makes));
        }
    }
    let filled: Vec<Block> = f.filled().collect();
    let blocks = filled
        .into_iter()
        .map(|block| (block, std::mem::take(&mut steps[block.index()])));
    f.fill_anew(blocks.collect());
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::flint::fold::folded;
    use crate::ir::random;

    /// How many reads are left for the step behind them.
    fn left(f: &Function) -> usize {
        let mut uses = vec![0; f.values()];
        f.steps()
            .for_each(|(step, _)| step.each_use(|v| uses[v.index()] += 1));
        let mut left = 0;
        for block in f.filled() {
            for at in f.steps_of(block).skip(1) {
                let (step, makes) = f.step(at - 1);
                let Step::Op(op) = step else { continue };
                let v = value(makes.start);
                left += usize::from(
                    reads(op) && uses[v.index()] == 1 && is_read_by(op, v, f.step(at).0),
                );
            }
        }
        left
    }

    fn floats(f: &Function) -> usize {
        let is = |step: &Step| matches!(step, Step::Op(Op::Load(Type::F64, ..)));
        f.steps().filter(|(step, _)| is(step)).count()
    }

    /// The random functions that hold what is made to the interpreter have reads for one
    /// operation, reads that a cold block makes again, and bits that are a float's.
    #[test]
    fn random_functions_have_reads_of_each_kind() {
        let (mut before, mut after, mut again, mut as_floats) = (0, 0, 0, 0);
        for f in (0..400).flat_map(random::unit) {
            let folded = folded(&f);
            before += left(&folded.f);
            let (values, had) = (folded.f.values(), floats(&folded.f));
            let beside = beside(folded);
            after += left(&beside.f);
            again += beside.f.values() - values;
            as_floats += floats(&beside.f).saturating_sub(had);
        }
        println!("{before} reads stood in front of their one user, {after} do");
        println!("{again} are made again by a cold block, {as_floats} read a float at once");
        assert!(after > before + 50, "{before}, {after}");
        assert!(again > 60, "{again}");
        assert!(as_floats > 10, "{as_floats}");
    }
}
