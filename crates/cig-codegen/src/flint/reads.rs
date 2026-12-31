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
//!   operation may be blocks further on, if nothing writes on any way there.
//! - **A cold block reads again.** It mostly wants what the way that runs has just looked at:
//!   the kind of a value that isn't the expected one, the length of a list that is too short.
//!   Where nothing writes on any way there, such a block has a read of its own at its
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
    matches!(
        op,
        Op::Load(..) | Op::LoadBy(..) | Op::Load16(..) | Op::Load32(..)
    )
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
    let (Op::Load(ty, ..) | Op::LoadBy(ty, ..), Step::Op(op)) = (read, step) else {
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
        Op::Checked(CheckedOp::Sub | CheckedOp::Take, x, y) => is_second(x, y),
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
    /// The step that uses it on a way that runs, if there is one, and how many there are.
    warm: Option<(Block, usize)>,
    warms: u32,
    /// The first one in [`Reads::cold`] that uses it in a cold block, and the last one.
    cold: (u32, u32),
}

/// A step in a cold block uses what is read, once.
struct Cold {
    block: Block,
    at: usize,
    /// The next one that uses it, by its place.
    next: u32,
}

struct Reads<'a> {
    f: &'a Function,
    ways: &'a Ways,
    /// Whether anything in the block writes.
    writes: &'a [bool],
    all: Vec<Read>,
    cold: Vec<Cold>,
}

/// What is done about the reads.
#[derive(Default)]
struct Moves {
    /// The steps that go right in front of another one: that one's number, and theirs.
    to: Vec<(usize, usize)>,
    /// The steps that read as a float what they took the bits of, and what they read.
    floats: Vec<(usize, Op)>,
    /// What is read again, each at the beginning of a block, and the step that reads it.
    again: Vec<(Value, usize, Block)>,
    /// The steps that use what is read there, and which of those that is.
    instead: Vec<(usize, usize)>,
}

/// `folded` with its reads where they are wanted.
pub(super) fn beside(mut folded: Folded) -> Folded {
    let Folded { f, ways, .. } = &mut folded;
    let mut own = vec![false; f.blocks()];
    for block in &ways.order {
        own[block.index()] = f.steps_of(*block).any(|at| writes(f.step(at).0));
    }
    // A float that is read as one may be read by who reckons with it.
    for floats in [true, false] {
        let moves = Reads::of(f, ways, &own).moves(floats);
        if !moves.is_none() {
            carry_out(f, moves);
        }
    }
    folded.constants.resize(folded.f.values(), None);
    folded
}

impl Moves {
    fn is_none(&self) -> bool {
        self.to.is_empty() && self.floats.is_empty() && self.again.is_empty()
    }
}

impl Reads<'_> {
    fn of<'a>(f: &'a Function, ways: &'a Ways, writes: &'a [bool]) -> Reads<'a> {
        let mut this = Reads {
            f,
            ways,
            writes,
            all: Vec::new(),
            cold: Vec::new(),
        };
        let mut number = vec![NONE; f.values()];
        for block in &ways.order {
            let is_cold = f.is_cold(*block);
            for at in f.steps_of(*block) {
                let (step, makes) = f.step(at);
                step.each_use(|v| {
                    let Some(read) = this.all.get_mut(number[v.index()] as usize) else {
                        return;
                    };
                    if is_cold {
                        let own = this.cold.len() as u32;
                        match this.cold.get_mut(read.cold.1 as usize) {
                            Some(last) => last.next = own,
                            None => read.cold.0 = own,
                        }
                        read.cold.1 = own;
                        this.cold.push(Cold {
                            block: *block,
                            at,
                            next: NONE,
                        });
                    } else {
                        read.warm = Some((*block, at));
                        read.warms += 1;
                    }
                });
                if !is_cold && matches!(step, Step::Op(op) if reads(op)) {
                    number[makes.start as usize] = this.all.len() as u32;
                    this.all.push(Read {
                        v: value(makes.start),
                        at: (*block, at),
                        warm: None,
                        warms: 0,
                        cold: (NONE, NONE),
                    });
                }
            }
        }
        this
    }

    /// The steps in cold blocks that use what is read.
    fn colds(&self, read: &Read) -> impl Iterator<Item = &Cold> {
        let at = |place: u32| self.cold.get(place as usize);
        std::iter::successors(at(read.cold.0), move |cold| at(cold.next))
    }

    fn moves(&self, floats: bool) -> Moves {
        let (mut moves, mut has_one) = (Moves::default(), vec![false; self.f.len()]);
        for read in &self.all {
            let at = read.at.1;
            let op = self.f.step(at).0;
            let Step::Op(op) = op else { continue };
            let user = match (read.warms, read.warm) {
                (0, _) if read.cold.0 != NONE => None,
                (1, user) => user,
                _ => continue,
            };
            if let Some((block, by)) = user {
                let step = self.f.step(by).0;
                let is_wanted = match (floats, op, step) {
                    (
                        true,
                        Op::Load(Type::I64, ..) | Op::LoadBy(Type::I64, ..),
                        Step::Op(Op::Bits(Type::F64, _)),
                    ) => true,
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
            if !self.again(read, &mut moves) {
                continue;
            }
            match (user, op) {
                (Some((_, by)), Op::Load(_, place, on)) if floats => {
                    moves.floats.push((by, Op::Load(Type::F64, *place, *on)));
                }
                (Some((_, by)), Op::LoadBy(_, place, index, on)) if floats => {
                    let op = Op::LoadBy(Type::F64, *place, *index, *on);
                    moves.floats.push((by, op));
                }
                (Some((_, by)), _) => {
                    has_one[by] = true;
                    moves.to.push((by, at));
                }
                (None, _) => {}
            }
        }
        moves
    }

    fn writes_between(&self, from: usize, to: usize) -> bool {
        (from..to).any(|at| writes(self.f.step(at).0))
    }

    /// Whether nothing writes on any way from a read to a step, and that is in no loop which the
    /// read is not in.
    fn is_as_it_was(&self, (from, at): (Block, usize), (block, by): (Block, usize)) -> bool {
        if from == block {
            return by - at <= FAR && !self.writes_between(at + 1, by);
        }
        let begins = self.f.steps_of(block).start;
        by - begins <= FAR
            && !self.writes_between(begins, by)
            && self.ways.out_of_loops(block, from) == block
            && self.is_let_alone((from, at), block)
    }

    /// Whether nothing writes on any way from a read to a block's beginning. Every way there
    /// passes the read.
    fn is_let_alone(&self, (from, at): (Block, usize), block: Block) -> bool {
        if self.writes_between(at + 1, self.f.steps_of(from).end) {
            return false;
        }
        let mut ways: Vec<Block> = self.ways.into[block.index()].to_vec();
        let mut n = 0;
        while let Some(way) = ways.get(n).copied() {
            n += 1;
            if way == from {
                continue;
            }
            if self.writes[way.index()] || n > FAR {
                return false;
            }
            for next in &self.ways.into[way.index()] {
                if !ways.contains(next) {
                    ways.push(*next);
                }
            }
        }
        true
    }

    /// The cold blocks that use what is read read it again: the first ones on the ways there.
    /// It is not so, and nothing is changed, if one of them can't.
    fn again(&self, read: &Read, moves: &mut Moves) -> bool {
        let (had, uses) = (moves.again.len(), moves.instead.len());
        for cold in self.colds(read) {
            let own = |again: &(Value, usize, Block)| self.ways.passes(again.2, cold.block);
            let which = match moves.again[had..].iter().position(own) {
                Some(n) => had + n,
                None => {
                    let mut first = cold.block;
                    while self.f.is_cold(self.ways.above(first)) {
                        first = self.ways.above(first);
                    }
                    if !self.is_let_alone(read.at, first) {
                        moves.again.truncate(had);
                        moves.instead.truncate(uses);
                        return false;
                    }
                    moves.again.push((read.v, read.at.1, first));
                    moves.again.len() - 1
                }
            };
            moves.instead.push((cold.at, which));
        }
        true
    }
}

fn carry_out(f: &mut Function, moves: Moves) {
    let Moves {
        to,
        floats,
        again,
        instead,
    } = moves;
    for (at, op) in floats {
        f.put_step(at, Step::Op(op));
    }
    // What is read again has a number of its own there, and in all that comes behind it alone.
    let mut order: Vec<usize> = (0..again.len()).collect();
    order.sort_by_key(|n| again[*n].0.index());
    let mut more: Vec<(usize, Said)> = Vec::with_capacity(again.len() + to.len());
    let mut numbers = vec![value(NONE); again.len()];
    for n in order {
        let (v, at, block) = again[n];
        numbers[n] = f.add_value(f.type_of(v));
        let own = numbers[n].index() as u32;
        more.push((f.steps_of(block).start, (f.said(at).0, own..own + 1)));
    }
    for (at, which) in instead {
        let (was, is) = (again[which].0, numbers[which]);
        f.step_mut(at).each_use_mut(|v| {
            if *v == was {
                *v = is;
            }
        });
    }
    more.extend(to.iter().map(|(by, at)| (*by, f.said(*at))));
    f.edit(to.into_iter().map(|(_, at)| at).collect(), more);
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
