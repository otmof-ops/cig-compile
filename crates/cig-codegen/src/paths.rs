// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which instructions reach one value inside a list or a map, and how the
//! way to it is named.
//!
//! `rows[i].x` is two instructions: one gives the row to a register, the
//! next reads the row's field and nobody reads the row again. Run one by
//! one, the runtime counts a share of the row for the register, frees what
//! the register held, and counts the share down when the register is written
//! next, all for a value nobody keeps. An [`Access`] is such a run of
//! instructions taken as one: machine code looks at each list and map on
//! the way where it lies ([`crate::body`], "A value inside a value"), and
//! no register takes any of them.
//!
//! What is on the way is named by a [`Path`]: the register that holds the
//! outermost list or map, and a [`Step`] for each value inside another. Two
//! accesses with one path look at one list or map, so what machine code
//! knows of it after the first holds for the second, for as long as nothing
//! the path names is written. An index that was computed just before is
//! named by what it was computed from, down to the variables
//! ([`Index::Made`]): `grid[(y + 1) % h]` is the same row in every turn of a
//! loop over `x`, whatever registers the sum and the remainder are put in.
//!
//! **What an access does not write, it still counts as written.** The
//! registers of what lies on the way, and of an index computed there, keep
//! what they held. Where a name has to stop at one of them, it names a value
//! of the script that changed all the same: so an access starts with
//! forgetting every path that names one ([`Access::unwritten`]).
//!
//! This is bytecode alone: which instructions are machine code and what is
//! held in machine registers is the caller's to say.

use std::collections::BTreeSet;

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{Constant, Function};
use cigscript::cig_bytecode::opcode::Op;

use crate::flow::Flow;
use crate::live::Live;
use crate::plan::past_nops;
use crate::types;

/// How many instructions an access may have, and how far back an index is
/// looked for. Both are far over what a statement of a script lowers to.
const MOST: usize = 16;

/// How an index is named: by what it cannot change without.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Index {
    /// An int the script says.
    Int(i64),
    /// What the register holds.
    Reg(u32),
    /// What this opcode (`add`, `sub`, `mul` or `mod`) gives of two ints.
    Made(u8, Box<Index>, Box<Index>),
}

impl Index {
    fn names(&self, r: u32) -> bool {
        match self {
            Index::Int(_) => false,
            Index::Reg(x) => *x == r,
            Index::Made(_, x, y) => x.names(r) || y.names(r),
        }
    }
}

/// One step from a list or a map to a value in it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    /// A field, by the constant that is its name.
    Field(u32),
    /// An element.
    Element(Index),
}

/// The way to a list or a map inside another.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Path {
    /// The register that holds the outermost one.
    pub root: u32,
    /// The steps from there, one at least.
    pub steps: Vec<Step>,
}

impl Path {
    /// Whether writing register `r` ends what is known of what lies here:
    /// it holds the outermost list or map, or an index was read from it.
    pub fn names(&self, r: u32) -> bool {
        self.root == r
            || self.steps.iter().any(|step| match step {
                Step::Element(index) => index.names(r),
                Step::Field(_) => false,
            })
    }
}

/// Instructions that reach one value inside a list or a map, in the order
/// they run.
#[derive(Clone, Debug)]
pub(crate) struct Access {
    /// The reads and, last, the read or the store of the value: each but
    /// the first looks into what the one before it gave.
    pub steps: Vec<DecodedInstr>,
    /// The instructions between them that compute an index on the way.
    pub between: Vec<DecodedInstr>,
    /// What the last one looks into.
    pub path: Path,
}

impl Access {
    /// The instruction that reads or stores the value.
    pub fn last(&self) -> &DecodedInstr {
        // An access has two steps at least.
        &self.steps[self.steps.len() - 1]
    }

    /// The way to what step `n` looks into, for a step after the first.
    pub fn into(&self, n: usize) -> Path {
        Path {
            root: self.path.root,
            steps: self.path.steps[..n].to_vec(),
        }
    }

    /// The registers its instructions write that it leaves as they were:
    /// every one's but the last's.
    pub fn unwritten(&self) -> impl Iterator<Item = u32> + '_ {
        let on_the_way = &self.steps[..self.steps.len() - 1];
        on_the_way.iter().chain(&self.between).map(|d| d.a)
    }

    /// Every instruction, in the order they run.
    pub fn in_order(&self) -> Vec<DecodedInstr> {
        let mut all = self.steps.clone();
        all.extend(self.between.iter().copied());
        all.sort_by_key(|d| d.pc);
        all
    }
}

/// The register an instruction that reads or stores a value inside a list
/// or a map finds that in; none for any other instruction.
pub(crate) fn object(d: &DecodedInstr) -> Option<u32> {
    match d.op {
        Op::GETFIELD | Op::GETINDEX => Some(d.b_u),
        Op::SETFIELD | Op::SETINDEX => Some(d.a),
        _ => None,
    }
}

/// The register of its index, where it has one.
pub(crate) fn index(d: &DecodedInstr) -> Option<u32> {
    match d.op {
        Op::GETINDEX => Some(d.c),
        Op::SETINDEX => Some(d.b_u),
        _ => None,
    }
}

/// The register of the value it stores, where it stores one.
pub(crate) fn stored(d: &DecodedInstr) -> Option<u32> {
    match d.op {
        Op::SETFIELD | Op::SETINDEX => Some(d.c),
        _ => None,
    }
}

fn is_read(d: &DecodedInstr) -> bool {
    matches!(d.op, Op::GETFIELD | Op::GETINDEX)
}

/// The accesses of a function, by the pc of their first instruction, each as
/// long as it can be. One that starts at another's second step is an access
/// too: it is what is left when the first step has to be run by itself.
///
/// `native` says which instructions are machine code: all of an access are.
/// `alike` says whether a register is held in the same way before two
/// instructions, which every register the access does not write has to be:
/// going from the first instruction to past the last is one step for them.
pub(crate) fn accesses(
    f: &Function,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    live: &Live,
    native: &dyn Fn(u32) -> bool,
    alike: &dyn Fn(u32, u32, u32) -> bool,
) -> Vec<Access> {
    code.iter()
        .flatten()
        .filter(|d| is_read(d) && native(d.pc))
        .filter_map(|d| from(f, flow, code, live, native, alike, d))
        .collect()
}

/// The access that starts with `first`.
fn from(
    f: &Function,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    live: &Live,
    native: &dyn Fn(u32) -> bool,
    alike: &dyn Fn(u32, u32, u32) -> bool,
    first: &DecodedInstr,
) -> Option<Access> {
    let root = object(first)?;
    let after = |d: &DecodedInstr| past_nops(code, d).unwrap_or(d.pc + d.width);
    let mut steps = vec![*first];
    let mut between: Vec<DecodedInstr> = Vec::new();
    // How long the longest whole access found so far is: its steps and
    // what is between them.
    let mut whole: Option<(usize, usize)> = None;
    // The registers of what is on the way: each is read by the next step
    // alone.
    let mut on_the_way = BTreeSet::from([first.a]);
    let mut pc = after(first);
    for _ in 0..MOST {
        let Some(Some(d)) = code.get(pc as usize) else {
            break;
        };
        if !native(pc) || flow.leaders.binary_search(&pc).is_ok() {
            break;
        }
        let from = steps[steps.len() - 1].a;
        let mut others = types::reads(d, f);
        if object(d) == Some(from) {
            // The next step. What it looks into is read by nothing else, and
            // by nothing after.
            others = [index(d), stored(d)].into_iter().flatten().collect();
            let kept = live.before(d.pc + d.width, from) && !(is_read(d) && d.a == from);
            let made = |r: &u32| between.iter().any(|b| b.a == *r);
            if kept
                || others.iter().any(|r| on_the_way.contains(r))
                || stored(d).is_some_and(|r| made(&r))
            {
                break;
            }
            steps.push(*d);
            whole = Some((steps.len(), between.len()));
            if !is_read(d) {
                break;
            }
            on_the_way.insert(d.a);
        } else {
            // An index computed on the way, of numbers and of plain reads.
            let made = |r: u32| between.iter().any(|b| b.a == r);
            let plain = match d.op {
                Op::LOADINT | Op::MOV => true,
                Op::LOADK => matches!(f.constants.get(d.b_u as usize), Some(Constant::Int(_))),
                Op::ADD | Op::SUB | Op::MUL | Op::MOD => true,
                Op::ADDK | Op::SUBK | Op::MULK | Op::MODK => {
                    matches!(f.constants.get(d.c as usize), Some(Constant::Int(_)))
                }
                Op::GETFIELD | Op::GETINDEX => !made(d.b_u),
                _ => false,
            };
            let reads_the_way = others.iter().any(|r| on_the_way.contains(r));
            if !plain || reads_the_way || on_the_way.contains(&d.a) || d.a == root {
                break;
            }
            between.push(*d);
        }
        pc = after(d);
    }
    let (n, m) = whole?;
    steps.truncate(n);
    between.truncate(m);
    let last = steps[n - 1];
    let next = last.pc + last.width;
    // What the access leaves out writing is read by nothing after it. What
    // the last instruction writes, it writes.
    let written = is_read(&last).then_some(last.a);
    let unwritten: BTreeSet<u32> = steps[..n - 1]
        .iter()
        .chain(&between)
        .map(|d| d.a)
        .filter(|r| Some(*r) != written)
        .collect();
    if unwritten.iter().any(|r| live.before(next, *r)) {
        return None;
    }
    let rest = (0..flow.reg_count).filter(|r| !unwritten.contains(r) && Some(*r) != written);
    if !rest
        .filter(|r| live.before(next, *r))
        .all(|r| alike(first.pc, last.pc, r))
    {
        return None;
    }
    let path = Path {
        root,
        steps: steps[..n - 1]
            .iter()
            .map(|d| match index(d) {
                Some(r) => Step::Element(
                    Line {
                        f,
                        flow,
                        code,
                        end: d.pc,
                    }
                    .name(r),
                ),
                None => Step::Field(d.c),
            })
            .collect(),
    };
    Some(Access {
        steps,
        between,
        path,
    })
}

/// The straight line of instructions that ends before the one at `end`, which
/// reads an index.
struct Line<'a> {
    f: &'a Function,
    flow: &'a Flow,
    code: &'a [Option<DecodedInstr>],
    end: u32,
}

impl Line<'_> {
    /// How the index the last instruction reads from `r` is named.
    fn name(&self, r: u32) -> Index {
        self.value(r, self.end, MOST).unwrap_or(Index::Reg(r))
    }

    /// How what `r` holds before the instruction at `at` is named, by what
    /// still holds it before the last one. `None` when nothing does.
    fn value(&self, r: u32, at: u32, depth: usize) -> Option<Index> {
        let made = self.written_by(r, at).filter(|_| depth > 0);
        made.and_then(|d| self.made(&d, depth - 1))
            .or_else(|| self.kept(r, at).then_some(Index::Reg(r)))
    }

    /// What the instruction `d` puts in its register, by what it reads.
    fn made(&self, d: &DecodedInstr, depth: usize) -> Option<Index> {
        let konst = |i: u32| match self.f.constants.get(i as usize) {
            Some(Constant::Int(n)) => Some(Index::Int(*n)),
            _ => None,
        };
        let value = |r: u32| self.value(r, d.pc, depth);
        let (op, y) = match d.op {
            Op::LOADINT => return Some(Index::Int(i64::from(d.b_s))),
            Op::LOADK => return konst(d.b_u),
            Op::MOV => return value(d.b_u),
            Op::ADD | Op::SUB | Op::MUL | Op::MOD => (d.op, value(d.c)?),
            Op::ADDK => (Op::ADD, konst(d.c)?),
            Op::SUBK => (Op::SUB, konst(d.c)?),
            Op::MULK => (Op::MUL, konst(d.c)?),
            Op::MODK => (Op::MOD, konst(d.c)?),
            _ => return None,
        };
        let x = value(d.b_u)?;
        Some(Index::Made(op as u8, Box::new(x), Box::new(y)))
    }

    /// The instruction before the one at `at` in the line, if any.
    fn before(&self, at: u32) -> Option<&DecodedInstr> {
        if self.flow.leaders.binary_search(&at).is_ok() {
            return None;
        }
        let here = (0..at).rev().take(2);
        here.filter_map(|pc| self.code.get(pc as usize))
            .find_map(Option::as_ref)
    }

    /// The instruction of the line that last wrote `r` before the one at
    /// `at`.
    fn written_by(&self, r: u32, at: u32) -> Option<DecodedInstr> {
        let mut at = at;
        for _ in 0..MOST {
            let d = self.before(at)?;
            let w = types::writes(d);
            if w.above.is_some() {
                return None;
            }
            if w.regs.iter().any(|(x, _)| *x == r) {
                return Some(*d);
            }
            at = d.pc;
        }
        None
    }

    /// Whether nothing writes `r` from the instruction at `at` to the last.
    fn kept(&self, r: u32, at: u32) -> bool {
        let mut pc = self.end;
        while pc > at {
            let Some(d) = self.before(pc) else {
                return false;
            };
            let w = types::writes(d);
            if w.above.is_some() || w.regs.iter().any(|(x, _)| *x == r) {
                return false;
            }
            pc = d.pc;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    //! Which instructions are one access, and what its path is. `R0` holds
    //! the outermost list or map in each; `R1` and `R2` are numbers, and what
    //! comes after the instructions reads those three alone.

    use super::*;
    use crate::flow::flow;
    use crate::live::live;
    use cigscript::cig_bytecode::instr::{decode_table, Instr};
    use cigscript::cig_bytecode::module::{FuncKind, SpanBase};

    fn abc(op: Op, a: u8, b: u8, c: u8) -> Instr {
        Instr::abc(op, a, b, c)
    }

    fn nop() -> Instr {
        abc(Op::NOP, 0, 0, 0)
    }

    /// `code`, then a store into the list in `R0` of `R2` by `R1`, which
    /// reads all three, and a return.
    fn function(code: Vec<Instr>, constants: Vec<Constant>) -> Function {
        let mut instrs = code;
        instrs.extend([
            abc(Op::SETINDEX, 0, 1, 2),
            nop(),
            nop(),
            abc(Op::RET, 1, 0, 0),
        ]);
        Function {
            name: String::new(),
            kind: FuncKind::Pull,
            reg_count: 8,
            arity: 3,
            requires_burn: false,
            upvalues: Vec::new(),
            constants,
            children: Vec::new(),
            callees: Vec::new(),
            lists: Vec::new(),
            regions: Vec::new(),
            handlers: Vec::new(),
            instrs,
            span_base: SpanBase::default(),
            lines: Vec::new(),
            region_rows: Vec::new(),
        }
    }

    /// The accesses of `code`, each as the pcs of its steps, the pcs between
    /// them and its path, where every instruction is machine code.
    fn found(code: Vec<Instr>, constants: Vec<Constant>) -> Vec<(Vec<u32>, Vec<u32>, Path)> {
        found_where(code, constants, &|_| true, &|_, _, _| true)
    }

    fn accesses_of(
        code: Vec<Instr>,
        constants: Vec<Constant>,
        native: &dyn Fn(u32) -> bool,
        alike: &dyn Fn(u32, u32, u32) -> bool,
    ) -> Vec<Access> {
        let f = function(code, constants);
        let flow = flow(&f).expect("flows");
        let (_, table) = decode_table(&f.instrs).expect("decodes");
        let live = live(&f, &flow);
        accesses(&f, &flow, &table, &live, native, alike)
    }

    fn found_where(
        code: Vec<Instr>,
        constants: Vec<Constant>,
        native: &dyn Fn(u32) -> bool,
        alike: &dyn Fn(u32, u32, u32) -> bool,
    ) -> Vec<(Vec<u32>, Vec<u32>, Path)> {
        accesses_of(code, constants, native, alike)
            .into_iter()
            .map(|a| {
                let pcs = |of: &[DecodedInstr]| of.iter().map(|d| d.pc).collect();
                (pcs(&a.steps), pcs(&a.between), a.path)
            })
            .collect()
    }

    fn path(root: u32, steps: Vec<Step>) -> Path {
        Path { root, steps }
    }

    fn made(op: Op, x: Index, y: Index) -> Index {
        Index::Made(op as u8, Box::new(x), Box::new(y))
    }

    /// `R2 = R0[R1].x`.
    fn row_x() -> Vec<Instr> {
        vec![
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::GETFIELD, 2, 4, 0),
        ]
    }

    #[test]
    fn a_field_of_a_row_is_one_access_and_so_is_a_store_there() {
        let row = path(0, vec![Step::Element(Index::Reg(1))]);
        assert_eq!(found(row_x(), vec![]), [(vec![0, 2], vec![], row.clone())]);
        let mut store = row_x();
        store[2] = abc(Op::SETFIELD, 4, 0, 2);
        assert_eq!(found(store, vec![]), [(vec![0, 2], vec![], row.clone())]);
        assert!(row.names(0) && row.names(1) && !row.names(2) && !row.names(4));
    }

    #[test]
    fn what_reads_the_row_too_keeps_it_in_its_register() {
        // `r.x` and then `r.y`; the row stored somewhere; the row as the
        // index of itself.
        for after in [
            abc(Op::GETFIELD, 5, 4, 1),
            abc(Op::MOV, 1, 4, 0),
            abc(Op::EQ, 1, 4, 2),
        ] {
            let mut code = row_x();
            code.push(after);
            assert_eq!(found(code, vec![]), [], "{after:?}");
        }
        let code = vec![
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::GETINDEX, 2, 4, 4),
            nop(),
        ];
        assert_eq!(found(code, vec![]), []);
        // A step that writes the row's own register over is the last to
        // read it.
        let mut code = row_x();
        code[2] = abc(Op::GETFIELD, 4, 4, 0);
        code.push(abc(Op::MOV, 2, 4, 0));
        assert_eq!(found(code, vec![])[0].0, [0, 2]);
        // `r = m.rows[k]; r.x; r.y`: the row is its register's, and the way
        // to it is an access all the same.
        let code = vec![
            abc(Op::GETFIELD, 4, 0, 0),
            abc(Op::GETINDEX, 5, 4, 1),
            nop(),
            abc(Op::GETFIELD, 2, 5, 1),
            abc(Op::GETFIELD, 1, 5, 2),
        ];
        let rows = path(0, vec![Step::Field(0)]);
        assert_eq!(found(code, vec![]), [(vec![0, 1], vec![], rows)]);
    }

    #[test]
    fn what_is_computed_on_the_way_reads_and_writes_nothing_that_is_on_it() {
        // The list is in `R3`, which nobody reads later.
        for (why, computed, index) in [
            ("reads the row", abc(Op::GETINDEX, 5, 6, 4), 5),
            ("writes the row's", Instr::asbx(Op::LOADINT, 4, 1), 1),
            ("writes the list's", abc(Op::ADDK, 3, 1, 0), 3),
        ] {
            let code = vec![
                abc(Op::GETINDEX, 4, 3, 1),
                nop(),
                computed,
                nop(),
                abc(Op::GETINDEX, 2, 4, index),
                nop(),
            ];
            // A `nop` ends an access unless it is an index's own.
            let code: Vec<Instr> = match computed.op() == Some(Op::GETINDEX) {
                true => code,
                false => [&code[..3], &code[4..]].concat(),
            };
            assert_eq!(found(code, vec![Constant::Int(1)]), [], "{why}");
        }
    }

    #[test]
    fn an_access_leaves_every_register_but_its_lasts_unwritten() {
        // `grid[k][(k + 1) % 3]`: the row's, and the index's two.
        let code = vec![
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::ADDK, 5, 1, 0),
            abc(Op::MODK, 6, 5, 1),
            abc(Op::GETINDEX, 2, 4, 6),
            nop(),
        ];
        let constants = vec![Constant::Int(1), Constant::Int(3)];
        let all = accesses_of(code, constants, &|_| true, &|_, _, _| true);
        assert_eq!(all[0].unwritten().collect::<Vec<_>>(), [4, 5, 6]);
    }

    #[test]
    fn an_access_is_as_long_as_its_steps_go_and_each_later_step_starts_one() {
        // `m.rows[k].l[0]`.
        let code = vec![
            abc(Op::GETFIELD, 4, 0, 0),
            abc(Op::GETINDEX, 4, 4, 1),
            nop(),
            abc(Op::GETFIELD, 5, 4, 1),
            Instr::asbx(Op::LOADINT, 6, 0),
            abc(Op::GETINDEX, 2, 5, 6),
            nop(),
        ];
        let of =
            |i: usize| [Step::Field(0), Step::Element(Index::Reg(1)), Step::Field(1)][i..].to_vec();
        assert_eq!(
            found(code, vec![]),
            [
                (vec![0, 1, 3, 5], vec![4], path(0, of(0))),
                (vec![1, 3, 5], vec![4], path(4, of(1))),
                (vec![3, 5], vec![4], path(4, of(2))),
            ]
        );
    }

    #[test]
    fn an_index_is_named_by_the_variables_it_comes_from() {
        // `rows[(k + 1) % 3].x`, with the sum and the remainder in one
        // register, and the constants in the pool or loaded.
        let constants = vec![Constant::Int(1), Constant::Int(3)];
        let sum = made(
            Op::MOD,
            made(Op::ADD, Index::Reg(1), Index::Int(1)),
            Index::Int(3),
        );
        let read = [
            abc(Op::GETINDEX, 4, 0, 5),
            nop(),
            abc(Op::GETFIELD, 2, 4, 0),
        ];
        for first in [
            vec![abc(Op::ADDK, 5, 1, 0), abc(Op::MODK, 5, 5, 1)],
            vec![
                Instr::asbx(Op::LOADINT, 6, 1),
                abc(Op::ADD, 6, 1, 6),
                Instr::abx(Op::LOADK, 7, 1),
                abc(Op::MOD, 5, 6, 7),
            ],
        ] {
            let mut code = first;
            code.extend(read);
            let all = found(code, constants.clone());
            assert_eq!(all[0].2, path(0, vec![Step::Element(sum.clone())]));
        }
        assert!(sum.names(1) && !sum.names(5) && !sum.names(6));
        // Each computation is named by what it is and by both its sides.
        let of = |op, y| made(op, Index::Reg(1), y);
        for (by, name) in [
            (abc(Op::ADD, 5, 1, 2), of(Op::ADD, Index::Reg(2))),
            (abc(Op::SUB, 5, 1, 2), of(Op::SUB, Index::Reg(2))),
            (abc(Op::MUL, 5, 1, 2), of(Op::MUL, Index::Reg(2))),
            (abc(Op::MOD, 5, 1, 2), of(Op::MOD, Index::Reg(2))),
            (abc(Op::ADDK, 5, 1, 1), of(Op::ADD, Index::Int(3))),
            (abc(Op::SUBK, 5, 1, 1), of(Op::SUB, Index::Int(3))),
            (abc(Op::MULK, 5, 1, 1), of(Op::MUL, Index::Int(3))),
            (abc(Op::MODK, 5, 1, 1), of(Op::MOD, Index::Int(3))),
        ] {
            let mut code = vec![by];
            code.extend(read);
            assert!(name.names(1), "{by:?}");
            assert_eq!(name.names(2), name == of(by.op().unwrap(), Index::Reg(2)));
            let row = path(0, vec![Step::Element(name)]);
            assert_eq!(found(code, constants.clone())[0].2, row, "{by:?}");
        }
        // Where another way comes in between, what computed the index on
        // this one says nothing of it.
        let mut code = vec![Instr::asbx(Op::TEST, 1, 1), abc(Op::ADDK, 5, 1, 0)];
        code.extend(read);
        let named = found(code, constants.clone())[0].2.clone();
        assert_eq!(named, path(0, vec![Step::Element(Index::Reg(5))]));
        // What it comes from is written again before the read: it is the
        // register's, whose value nothing has changed.
        let mut code = vec![abc(Op::ADDK, 5, 1, 0), Instr::asbx(Op::LOADINT, 1, 9)];
        code.extend(read);
        let named = found(code, constants.clone())[0].2.clone();
        assert_eq!(named, path(0, vec![Step::Element(Index::Reg(5))]));
        // `k = k + 1; rows[k].x`: the sum is of what `k` was.
        let mut code = vec![abc(Op::ADDK, 5, 5, 0)];
        code.extend(read);
        let named = found(code, constants.clone())[0].2.clone();
        assert_eq!(named, path(0, vec![Step::Element(Index::Reg(5))]));
        // A copy is what it was copied from, and a computation machine code
        // has no index of is the register's.
        let mut code = vec![abc(Op::MOV, 5, 1, 0)];
        code.extend(read);
        let named = found(code, vec![])[0].2.clone();
        assert_eq!(named, path(0, vec![Step::Element(Index::Reg(1))]));
        let mut code = vec![abc(Op::DIV, 5, 1, 2)];
        code.extend(read);
        let named = found(code, vec![])[0].2.clone();
        assert_eq!(named, path(0, vec![Step::Element(Index::Reg(5))]));
    }

    #[test]
    fn an_index_computed_between_two_steps_is_part_of_the_access() {
        // `grid[k][(k + 1) % 3]`.
        let code = vec![
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::ADDK, 5, 1, 0),
            abc(Op::MODK, 6, 5, 1),
            abc(Op::GETINDEX, 2, 4, 6),
            nop(),
        ];
        let constants = vec![Constant::Int(1), Constant::Int(3)];
        let row = path(0, vec![Step::Element(Index::Reg(1))]);
        assert_eq!(
            found(code.clone(), constants.clone()),
            [(vec![0, 4], vec![2, 3], row)]
        );
        // Not one whose register is read again, one a script's function
        // computes, or one by something else than numbers.
        let mut again = code.clone();
        again.push(abc(Op::MOV, 1, 6, 0));
        assert_eq!(found(again, constants.clone()), []);
        for other in [
            abc(Op::DIV, 5, 1, 2),
            abc(Op::CALL, 5, 0, 0),
            abc(Op::ADDK, 5, 1, 2),
        ] {
            let mut code = code.clone();
            code[2] = other;
            let mut constants = constants.clone();
            constants.push(Constant::Str("a".to_string()));
            assert_eq!(found(code, constants), [], "{other:?}");
        }
        // Nor one that writes the outermost list's register.
        let mut code = code;
        code[2] = abc(Op::ADDK, 0, 1, 0);
        code[3] = abc(Op::MODK, 6, 0, 1);
        assert_eq!(found(code, constants), []);
    }

    #[test]
    fn an_access_is_machine_code_throughout_and_is_entered_at_its_start_alone() {
        assert_eq!(
            found_where(row_x(), vec![], &|pc| pc != 2, &|_, _, _| true),
            []
        );
        assert_eq!(
            found_where(row_x(), vec![], &|pc| pc != 0, &|_, _, _| true),
            []
        );
        // A register the script reads later is held in another way at the
        // end than at the start.
        let other = |from: u32, to: u32, r: u32| (from, to, r) != (0, 2, 1);
        assert_eq!(found_where(row_x(), vec![], &|_| true, &other), []);
        // One that is not read later may be.
        let other = |_: u32, _: u32, r: u32| r != 7;
        assert_eq!(found_where(row_x(), vec![], &|_| true, &other).len(), 1);
        // A jump goes to the second instruction: the row is in its register
        // on that way.
        let code = vec![
            Instr::asbx(Op::TEST, 1, 2),
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::GETFIELD, 2, 4, 0),
        ];
        assert_eq!(found(code, vec![]), []);
    }

    #[test]
    fn a_value_computed_after_the_row_was_read_is_not_stored_by_an_access() {
        // `rows[k].x = k + 1` with the sum taken last: what is computed on
        // the way is an int or the access is not taken, and a value may be
        // anything.
        let code = vec![
            abc(Op::GETINDEX, 4, 0, 1),
            nop(),
            abc(Op::ADDK, 5, 1, 0),
            abc(Op::SETFIELD, 4, 1, 5),
        ];
        assert_eq!(found(code, vec![Constant::Int(1)]), []);
    }
}
