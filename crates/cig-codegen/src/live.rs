// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which registers are read again, and which a loop only ever writes
//! numbers to.
//!
//! Machine code may store a number over a register only when what the
//! register held owns no memory: a string, a list or a map has to be
//! freed, and only the runtime can. An inline write therefore tests the
//! register's old value first, at every write, in every turn of a loop.
//!
//! Two facts make most of those tests unnecessary, and this module
//! computes both from the bytecode alone:
//!
//! - **[`Live`]: whether a register is read again before it is
//!   written.** A register nobody reads again holds a value nobody can
//!   see, so that value can be freed early, where a loop is entered,
//!   by one call of the runtime outside the loop.
//! - **[`plain_writer`]: whether an instruction can only leave a value
//!   that owns no memory in a register**, whoever runs it and whatever
//!   its operands turn out to be. `a - b` is a number or an error;
//!   `a + b` is a string when both are.
//!
//! A register that is dead where a loop starts, and that every
//! instruction of the loop that writes it writes plainly, owns no
//! memory anywhere in the loop once it has been freed at the entry:
//! every later write to it is a plain store.
//!
//! Both lean to the safe side: a register is live unless every path
//! shows it is not, and a writer is plain only when its own rules say
//! so for every operand it could meet.

use std::collections::BTreeMap;

use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::module::Function;
use cigscript::cig_bytecode::opcode::Op;
use cigscript::cig_bytecode::registers_read;

use crate::few::Few;
use crate::finally::{finallys, Finallys};
use crate::flow::Flow;
use crate::types::{writes, written_on, Ty};

/// For each instruction, the registers that are read again before they
/// are written, on some path from it.
#[derive(Clone, Debug)]
pub struct Live {
    /// By pc, which row is the one of the instruction that begins there:
    /// [`NONE`] where none does.
    at: Vec<u32>,
    /// The function's register count.
    reg_count: u32,
    /// One row a pc, one behind the other: a bit a register, set when it is
    /// live before the instruction runs.
    before: Vec<u64>,
    /// How many words a row has.
    words: usize,
}

/// No row.
const NONE: u32 = u32::MAX;

impl Live {
    /// Whether register `r` is live before the instruction at `pc`: it
    /// is read, on some path from there, before anything writes it. A
    /// pc or a register the function does not have is live.
    pub fn before(&self, pc: u32, r: u32) -> bool {
        if r >= self.reg_count {
            return true;
        }
        let Some(row) = self.row(pc) else {
            return true;
        };
        row.get((r / 64) as usize)
            .is_none_or(|w| w & (1 << (r % 64)) != 0)
    }

    /// The registers that are live before the instruction at `pc`, a bit a register.
    pub(crate) fn row(&self, pc: u32) -> Option<&[u64]> {
        let i = *self.at.get(pc as usize).filter(|i| **i != NONE)? as usize;
        self.before.get(i * self.words..)?.get(..self.words)
    }

    /// The registers that are not live before the instruction at `pc`, a
    /// bit a register: [`Live::before`] of them all, said once. None for a
    /// pc the function does not have.
    pub(crate) fn dead(&self, pc: u32) -> Vec<u64> {
        self.row(pc).into_iter().flatten().map(|w| !w).collect()
    }
}

fn set(row: &mut [u64], r: u32) {
    if let Some(w) = row.get_mut((r / 64) as usize) {
        *w |= 1 << (r % 64);
    }
}

/// The registers `f`'s instructions keep alive.
///
/// A backward pass to a fixed point over the bytecode's own flow. An
/// instruction keeps alive what it reads; one that writes a register
/// on every way out of it ends that register's life before it. A
/// `closure` reads the registers its function captures. Where the flow
/// or the code cannot be read every register is live everywhere.
///
/// An error leaves the frame as it was before the instruction that raised
/// it, and goes on where it is caught. So what is alive there is alive
/// before every instruction that its `try` guards, written by that one or
/// not. Each counts as one that can raise: there is a `steps` before every
/// statement, and that raises where the budget ends. The register that the
/// error itself is put into is nobody's until then.
///
/// A `finally` goes on behind whoever came into it ([`crate::finally`]). What
/// any of them reads there is alive all through it. But for each of them it is
/// what the `finally` reads and what that one reads behind it: an error goes on
/// behind nobody, and has no use for the value that a `snuff` left there. So a
/// `finally` is looked at twice, once as a part of the function and once for
/// who comes into it, for whom it ends at its end. Where the code doesn't say
/// who comes into it, every register is live everywhere.
pub fn live(f: &Function, flow: &Flow) -> Live {
    live_as(f, flow, false)
}

/// [`live`], with what an instruction writes on one of its two ways out
/// counted on that way: the item `iternext` writes when it finds one is
/// not read again before the `iternext`, nor a counted loop's variable
/// before its `forloop`.
///
/// [`live`] keeps such a register alive there, which is the safe side
/// for freeing what it holds. This is the exact side, for telling two
/// values that use one register apart: in a web a guess is held for
/// ([`crate::guess`]), and in a function that is compiled with the ones it
/// calls ([`crate::splice`]), whose registers a call leaves undefined.
pub fn live_by_way(f: &Function, flow: &Flow) -> Live {
    live_as(f, flow, true)
}

/// Where an error may go on.
#[derive(Clone)]
struct Caught {
    /// The `finally` that begins there, if one does, by its place in [`Finallys::all`].
    into: Option<usize>,
    /// The instruction, by its place among all of them.
    at: usize,
    /// The registers that it finds as they are: all but the one that the error is put into.
    found: Vec<u64>,
}

fn live_as(f: &Function, flow: &Flow, by_way: bool) -> Live {
    let words = (f.reg_count as usize).div_ceil(64).max(1);
    let of = |before: Vec<u64>| {
        let end = flow.pcs.last().map_or(0, |last| *last as usize + 1);
        let mut at = vec![NONE; end];
        for (i, pc) in (0u32..).zip(&flow.pcs) {
            at[*pc as usize] = i;
        }
        Live {
            at,
            reg_count: f.reg_count,
            before,
            words,
        }
    };
    let every = |n: usize| of(vec![u64::MAX; n * words]);
    let n = flow.pcs.len();
    let Ok((_, table)) = decode_table(&f.instrs) else {
        return every(n);
    };
    let finallys = match flow.has_a_finally() {
        true => finallys(&table, flow),
        false => Some(Finallys::default()),
    };
    let Some(finallys) = finallys else {
        return every(n);
    };
    let index: BTreeMap<u32, usize> = flow
        .pcs
        .iter()
        .enumerate()
        .map(|(i, pc)| (*pc, i))
        .collect();
    // What each instruction reads, and what it writes whichever way it
    // goes on. Rows of words, as [`Live`] has them.
    let mut uses = vec![0u64; n * words];
    let mut kills = vec![0u64; n * words];
    let of_row = |i: usize| i * words..(i + 1) * words;
    // With `by_way`: what a two-way instruction writes on its way to
    // one pc, by the instruction and that pc.
    let mut on_way: BTreeMap<(usize, u32), Vec<u64>> = BTreeMap::new();
    let mut read = Vec::new();
    for (i, pc) in flow.pcs.iter().enumerate() {
        let Some(Some(d)) = table.get(*pc as usize) else {
            return every(n);
        };
        // What a `closure` captures is its child's to say, and what a
        // list form reads its list's. A module that has neither is no
        // verified one, and says nothing of what it reads.
        let child = d.op != Op::CLOSURE || f.children.get(d.b_u as usize).is_some();
        let list = d.list().is_none_or(|l| f.lists.get(l as usize).is_some());
        if !child || !list {
            return every(n);
        }
        read.clear();
        registers_read(d, f, &mut read);
        for r in &read {
            set(&mut uses[of_row(i)], *r);
        }
        // The comparison of a check of a value's type reads that value's
        // tag as machine code ([`crate::names`]): the bytecode's reads the
        // name `type_of` made of it.
        let asked = flow.names.ended_at(*pc).and_then(|named| named.of.reg());
        if let Some(r) = asked {
            set(&mut uses[of_row(i)], r);
        }
        let w = writes(d);
        // These write on one of their ways out only (the turn taken,
        // the item found): on the other the register is what it was.
        if !matches!(d.op, Op::TESTSET | Op::FORPREP | Op::FORLOOP | Op::ITERNEXT) {
            for (r, _) in &w.regs {
                set(&mut kills[of_row(i)], *r);
            }
        } else if by_way {
            for to in flow.succs.get(pc).map(Vec::as_slice).unwrap_or(&[]) {
                let mut row = vec![0u64; words];
                for r in written_on(d, *to) {
                    set(&mut row, r);
                }
                on_way.insert((i, *to), row);
            }
        }
        // A call leaves the registers above its row undefined: what
        // they held is gone.
        if let Some(above) = w.above {
            for r in above..f.reg_count {
                set(&mut kills[of_row(i)], r);
            }
        }
    }
    // Where an error at each instruction may be caught.
    let mut caught: Vec<Vec<Caught>> = vec![Vec::new(); n];
    for h in &flow.handler_entries {
        let Some(at) = index.get(&h.handler_pc) else {
            return every(n);
        };
        let into = finallys.all.iter().position(|first| *first == h.handler_pc);
        let mut found = vec![0u64; words];
        set(&mut found, h.catch_reg);
        found.iter_mut().for_each(|word| *word = !*word);
        for (_, i) in index.range(h.pc_start..h.pc_end) {
            let (at, found) = (*at, found.clone());
            caught[*i].push(Caught { into, at, found });
        }
    }
    for (pc, to) in &finallys.by_error {
        let ways = to.iter().filter_map(|which| {
            Some(Caught {
                into: Some(*which),
                at: *index.get(&finallys.all[*which])?,
                found: vec![u64::MAX; words],
            })
        });
        if let Some(i) = index.get(pc) {
            caught[*i].extend(ways);
        }
    }
    // Where each instruction goes on, and into which `finally` where it does that. The flow
    // has a way from a `try.leave` into every `finally` around it, whosever it is.
    let ways = flow.pcs.iter().map(|pc| {
        let on = |to: &[u32]| to.iter().map(|to| (None, *to)).collect();
        match (finallys.into.get(pc), finallys.ends.get(pc)) {
            (Some((which, behind)), _) => {
                let both = [(Some(*which), finallys.all[*which]), (None, *behind)];
                both.into_iter().collect()
            }
            // The flow goes on to the next instruction from there, though it may be that
            // nobody does: each way into it is a `snuff`, say. Code is made for that way
            // too, and what it reads has to be there.
            (None, Some((_, behind))) => {
                let next = flow.succs.get(pc).map_or(&[][..], Vec::as_slice);
                on(&[behind, next].concat())
            }
            (None, None) => match table.get(*pc as usize) {
                Some(Some(d)) if d.op == Op::TRY_LEAVE => on(&[pc + d.width]),
                _ => on(flow.succs.get(pc).map_or(&[], Vec::as_slice)),
            },
        }
    });
    let ways: Vec<Few<(Option<usize>, u32)>> = ways.collect();
    // The whole function first, and behind it each `finally` for who comes into it.
    let views = 1 + finallys.all.len();
    let mut before = vec![0u64; views * n * words];
    // A way that goes into no `finally` stays in the view it's in.
    let there = |into: Option<usize>, view: usize, at: usize| {
        of_row(into.map_or(view, |which| 1 + which) * n + at)
    };
    let mut row = vec![0u64; words];
    loop {
        let mut changed = false;
        for view in 0..views {
            for (i, pc) in flow.pcs.iter().enumerate().rev() {
                row.fill(0);
                let is_over = finallys.ends.get(pc).is_some_and(|(of, _)| 1 + of == view);
                for (into, s) in ways[i].iter().filter(|_| !is_over) {
                    match index.get(s) {
                        Some(j) => {
                            let there = &before[there(*into, view, *j)];
                            match on_way.get(&(i, *s)) {
                                Some(written) => {
                                    for ((w, x), k) in row.iter_mut().zip(there).zip(written) {
                                        *w |= x & !k;
                                    }
                                }
                                None => {
                                    for (w, x) in row.iter_mut().zip(there) {
                                        *w |= x;
                                    }
                                }
                            }
                        }
                        // Somewhere this pass cannot see: everything lives.
                        None => row.fill(u64::MAX),
                    }
                }
                let its = kills[of_row(i)].iter().zip(&uses[of_row(i)]);
                for (w, (k, u)) in row.iter_mut().zip(its) {
                    *w = (*w & !k) | u;
                }
                for by in &caught[i] {
                    let there = &before[there(by.into, view, by.at)];
                    for ((w, x), f) in row.iter_mut().zip(there).zip(&by.found) {
                        *w |= x & f;
                    }
                }
                let had = &mut before[there(None, view, i)];
                if row != *had {
                    had.copy_from_slice(&row);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    before.truncate(n * words);
    of(before)
}

/// Whether `d`, when it writes register `r`, can only leave there a
/// value that owns no memory: null, a bool, an int or a float.
///
/// It holds for whoever runs the instruction (machine code, or the
/// interpreter where the inline form does not cover the operands) and
/// for any operands of the types `before` has, the function's register
/// types just before `d`; `konst` is the type of a constant of its
/// pool. An instruction that raises writes nothing.
///
/// - `-`, `/`, `%`, negation, the comparisons and `not` give a number
///   or a bool, or raise.
/// - `+` joins two strings and two lists: it is plain when one operand
///   is known to be neither.
/// - `*` repeats a string by an int: it is plain when one operand is a
///   float, a bool or null, or both are known to be no string.
/// - A constant, and a copy of a register, are what they copy.
/// - A counted loop writes ints; a walk over a list writes its index.
/// - A call leaves null in the rest of its row. A `callf` has no row:
///   its one write is its result, which may be anything.
///
/// Everything else may write anything.
pub fn plain_writer(d: &DecodedInstr, r: u32, before: &[Ty], konst: &dyn Fn(u32) -> Ty) -> bool {
    let ty = |x: u32| before.get(x as usize).copied().unwrap_or(Ty::Any);
    // A string times an int is a string: neither side may be both
    // unknown and able to be the string.
    let no_text = |t: Ty| matches!(t, Ty::Float | Ty::Bool | Ty::Null);
    let times = |a: Ty, b: Ty| (a.is_scalar() && b.is_scalar()) || no_text(a) || no_text(b);
    match d.op {
        Op::LOADNULL | Op::LOADBOOL | Op::LOADINT => true,
        Op::LOADK => konst(d.b_u).is_scalar(),
        Op::MOV => ty(d.b_u).is_scalar(),
        Op::SUB | Op::DIV | Op::MOD | Op::SUBK | Op::DIVK | Op::MODK | Op::NEG => true,
        Op::NOT | Op::EQ | Op::LT | Op::LE | Op::EQK | Op::LTK | Op::LEK => true,
        Op::ADD => ty(d.b_u).is_scalar() || ty(d.c).is_scalar(),
        Op::ADDK => ty(d.b_u).is_scalar() || konst(d.c).is_scalar(),
        Op::MUL => times(ty(d.b_u), ty(d.c)),
        Op::MULK => times(ty(d.b_u), konst(d.c)),
        Op::FORPREP => r == d.a.saturating_add(3),
        Op::FORLOOP => r == d.a || r == d.a.saturating_add(3),
        Op::ITERPREP | Op::ITERNEXT => r == d.a.saturating_add(2),
        Op::CALL => r > d.a && r <= d.a.saturating_add(d.c),
        // Its `C` is the callee's place in the function's table, no
        // count of registers: nothing it writes is plain.
        Op::CALLF => false,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::flow;
    use crate::types::infer;
    use cigscript::cig_bytecode::instr::Instr;
    use cigscript::cig_bytecode::module::{
        BurnRegion, Constant, FuncKind, Function, HandlerEntry, RegionLabel, SpanBase, UpvalDesc,
        UpvalKind, RESERVED_U32,
    };
    use cigscript::cig_bytecode::Operand;

    fn mk(instrs: Vec<Instr>, constants: Vec<Constant>, reg_count: u32) -> Function {
        Function {
            name: String::new(),
            kind: FuncKind::Pull,
            reg_count,
            arity: 0,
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

    fn alive(f: &Function, pc: u32) -> Vec<u32> {
        let l = live(f, &flow(f).expect("flows"));
        (0..f.reg_count).filter(|r| l.before(pc, *r)).collect()
    }

    #[test]
    fn a_register_lives_from_its_write_to_its_last_read() {
        // 0 loadint r0, 1; 1 loadint r1, 2; 2 add r2, r0, r1; 3 ret r2
        let f = mk(
            vec![
                Instr::asbx(Op::LOADINT, 0, 1),
                Instr::asbx(Op::LOADINT, 1, 2),
                Instr::abc(Op::ADD, 2, 0, 1),
                Instr::abc(Op::RET, 2, 0, 0),
            ],
            vec![],
            4,
        );
        assert_eq!(alive(&f, 0), Vec::<u32>::new());
        assert_eq!(alive(&f, 1), [0]);
        assert_eq!(alive(&f, 2), [0, 1]);
        assert_eq!(alive(&f, 3), [2]);
        // A pc and a register the function does not have are live.
        let l = live(&f, &flow(&f).expect("flows"));
        assert!(l.before(99, 0) && l.before(0, 99));
    }

    #[test]
    fn a_loop_keeps_alive_what_a_later_turn_reads() {
        // r0 = 0; r1 = 3; r2 = 1 (the counted loop's three registers);
        // r5 = 0, the sum.
        //  4 forprep r0, -> 8
        //  5 add r4, r3, r3      a scratch value, written before it is read
        //  6 add r5, r5, r4      the sum is read at every turn
        //  7 forloop r0, -> 5
        //  8 ret r5
        let f = mk(
            vec![
                Instr::asbx(Op::LOADINT, 0, 0),
                Instr::asbx(Op::LOADINT, 1, 3),
                Instr::asbx(Op::LOADINT, 2, 1),
                Instr::asbx(Op::LOADINT, 5, 0),
                Instr::asbx(Op::FORPREP, 0, 3),
                Instr::abc(Op::ADD, 4, 3, 3),
                Instr::abc(Op::ADD, 5, 5, 4),
                Instr::asbx(Op::FORLOOP, 0, -3),
                Instr::abc(Op::RET, 5, 0, 0),
            ],
            vec![],
            6,
        );
        // Where the loop starts: the loop's own three registers, its
        // variable and the sum live; the scratch register does not (it
        // is written before it is read, at every turn).
        assert_eq!(alive(&f, 5), [0, 1, 2, 3, 5]);
        // The loop's variable is written by the turn taken only: where
        // no turn is taken it is what it was, so it is not ended there.
        assert!(alive(&f, 4).contains(&0));
        // After the loop only the sum.
        assert_eq!(alive(&f, 8), [5]);
    }

    #[test]
    fn a_closure_reads_the_registers_its_function_captures() {
        //  0 closure r1, fn0   (captures this frame's r3)
        //  1 ret r1
        let mut f = mk(
            vec![Instr::abx(Op::CLOSURE, 1, 0), Instr::abc(Op::RET, 1, 0, 0)],
            vec![],
            4,
        );
        let mut child = mk(vec![Instr::abc(Op::RET, 0, 0, 0)], vec![], 1);
        child.upvalues = vec![
            UpvalDesc {
                kind: UpvalKind::ParentLocal,
                index: 3,
            },
            UpvalDesc {
                kind: UpvalKind::ParentUpvalue,
                index: 2,
            },
        ];
        f.children = vec![child];
        // The parent's register 3, and not its register 2: the second
        // capture is of the parent's own upvalue 2.
        assert_eq!(alive(&f, 0), [3]);
    }

    #[test]
    fn a_call_ends_the_registers_above_its_row() {
        //  0 call r1, n=0, c=0    r1 = the result; r2 and up are undefined after
        //  1 ret r1
        let f = mk(
            vec![Instr::abc(Op::CALL, 1, 0, 0), Instr::abc(Op::RET, 1, 0, 0)],
            vec![],
            5,
        );
        // Before the call only the callee is read; what r2..r4 held is
        // gone after it whoever would have read it.
        assert_eq!(alive(&f, 0), [1]);
    }

    #[test]
    fn a_callf_reads_its_arguments_and_never_the_register_it_writes() {
        //  0 callf r1, n=2, K=0   r1 = fn(r2, r3); r2 and up are undefined after
        //  1 ret r1
        let f = mk(
            vec![Instr::abc(Op::CALLF, 1, 2, 0), Instr::abc(Op::RET, 1, 0, 0)],
            vec![],
            6,
        );
        // The two arguments and nothing else: r1 is written, and what
        // r4 and r5 held is gone after it.
        assert_eq!(alive(&f, 0), [2, 3]);
        // A `call` over the same window reads its callee in r1 too.
        let g = mk(
            vec![Instr::abc(Op::CALL, 1, 2, 0), Instr::abc(Op::RET, 1, 0, 0)],
            vec![],
            6,
        );
        assert_eq!(alive(&g, 0), [1, 2, 3]);
        //  0 loadint r1, 7        a value nobody reads:
        //  1 callf r1, n=0, K=0   the `callf` writes over it
        //  2 ret r1
        let h = mk(
            vec![
                Instr::asbx(Op::LOADINT, 1, 7),
                Instr::abc(Op::CALLF, 1, 0, 0),
                Instr::abc(Op::RET, 1, 0, 0),
            ],
            vec![],
            3,
        );
        assert_eq!(alive(&h, 1), Vec::<u32>::new());
        assert_eq!(alive(&h, 2), [1]);
    }

    #[test]
    fn a_list_form_keeps_the_registers_of_its_list_alive_and_no_other() {
        use cigscript::cig_bytecode::Operand::{Const, Reg};
        //  0 loadint r1, 7     a value nobody reads: the list form
        //  1 <form> r1, L0     writes over it. L0 is r4, constant 2, r3
        //  2 ret r1
        for form in [
            Instr::abc(Op::CALLB_L, 1, 0, 0),
            Instr::abc(Op::CALLM_L, 1, 0, 0),
            Instr::abc(Op::INTERP_L, 1, 0, 0),
            Instr::abc(Op::LISTOF, 1, 0, 0),
            Instr::abc(Op::MAPOF, 1, 0, 0),
        ] {
            let mut f = mk(
                vec![
                    Instr::asbx(Op::LOADINT, 1, 7),
                    form,
                    Instr::abc(Op::RET, 1, 0, 0),
                ],
                vec![Constant::Str("a".into()); 3],
                6,
            );
            f.lists = vec![vec![Reg(4), Const(2), Reg(3)]];
            // The registers of its list, and neither the register the
            // constant's index would be nor the one it writes.
            assert_eq!(alive(&f, 1), [3, 4], "{:?}", form.op());
            assert_eq!(alive(&f, 0), [3, 4], "{:?}", form.op());
            assert_eq!(alive(&f, 2), [1], "{:?}", form.op());
            // A list the function does not have: nothing is known of
            // what is read.
            f.lists.clear();
            assert_eq!(alive(&f, 1), [0, 1, 2, 3, 4, 5], "{:?}", form.op());
        }
    }

    #[test]
    fn a_burn_reads_the_register_its_label_is_in() {
        //  0 loadnull r1; 1 burn.enter region 0 (its label is r3); 2 ret r1
        let mut f = mk(
            vec![
                Instr::abc(Op::LOADNULL, 1, 0, 0),
                Instr::abx(Op::BURN_ENTER, 0, 0),
                Instr::abc(Op::RET, 1, 0, 0),
            ],
            vec![],
            5,
        );
        f.regions = vec![BurnRegion {
            class: 0,
            label: RegionLabel::Reg(3),
        }];
        assert_eq!(alive(&f, 0), [3]);
        assert_eq!(alive(&f, 1), [1, 3]);
        assert_eq!(alive(&f, 2), [1]);
    }

    /// `try { R1 = R0; R2 = R1; R1 = R2 } ashtray R3 { return [R1, R3] }`, and behind it
    /// `return R2`.
    fn with_a_try(finally_pc: u32) -> Function {
        let copy = |to, from| Instr::abc(Op::MOV, to, from, 0);
        let mut f = mk(
            vec![
                Instr::abc(Op::TRY_ENTER, 0, 0, 0),
                copy(1, 0),
                copy(2, 1),
                copy(1, 2),
                Instr::abc(Op::TRY_LEAVE, 0, 0, 0),
                Instr::abc(Op::RET, 2, 0, 0),
                Instr::abc(Op::LISTOF, 3, 0, 0),
                Instr::abc(Op::RET, 3, 0, 0),
            ],
            vec![],
            4,
        );
        f.lists = vec![vec![Operand::Reg(1), Operand::Reg(3)]];
        f.handlers = vec![HandlerEntry {
            pc_start: 1,
            pc_end: 5,
            handler_pc: 6,
            catch_reg: 3,
            finally_pc,
        }];
        f
    }

    #[test]
    fn what_a_catch_reads_is_alive_as_long_as_an_error_may_go_there() {
        let f = with_a_try(RESERVED_U32);
        // In front of the `try` too: the first instruction in it may raise before it writes.
        assert_eq!(alive(&f, 0), [0, 1]);
        assert_eq!(alive(&f, 1), [0, 1]);
        assert_eq!(alive(&f, 2), [1]);
        // Written by the instruction itself, which may raise first.
        assert_eq!(alive(&f, 3), [1, 2]);
        assert_eq!(alive(&f, 4), [1, 2]);
        // Behind it nobody catches anything.
        assert_eq!(alive(&f, 5), [2]);
        // The error lies in the register it is put into, which nobody reads before.
        assert_eq!(alive(&f, 6), [1, 3]);
    }

    /// `try { if R0 { return R3 = R0 } } finally { R2 = R1 }`, and behind it `return R4`: the
    /// `finally` goes on to either, and for an error to none of them.
    #[test]
    fn what_is_read_behind_a_finally_is_alive_in_it() {
        let copy = |to, from| Instr::abc(Op::MOV, to, from, 0);
        let leave = Instr::abc(Op::TRY_LEAVE, 0, 0, 0);
        let mut f = mk(
            vec![
                Instr::abc(Op::TRY_ENTER, 0, 0, 0),
                Instr::asbx(Op::TESTN, 0, 3),
                copy(3, 0),
                leave,
                Instr::abc(Op::RET, 3, 0, 0),
                leave,
                Instr::asbx(Op::JMP, 0, 2),
                copy(2, 1), // the `finally`
                leave,
                Instr::abc(Op::RET, 4, 0, 0),
            ],
            vec![],
            5,
        );
        f.handlers = vec![HandlerEntry {
            pc_start: 1,
            pc_end: 6,
            handler_pc: 7,
            catch_reg: RESERVED_U32,
            finally_pc: 7,
        }];
        assert_eq!(alive(&f, 9), [4]);
        // At its end; and `R1`, since the first `return` stands between the instructions that
        // the `try` guards.
        assert_eq!(alive(&f, 8), [1, 3, 4]);
        assert_eq!(alive(&f, 7), [1, 3, 4]);
        // Out of the `try`, each on a way of its own.
        assert_eq!(alive(&f, 3), [1, 3]);
        assert_eq!(alive(&f, 5), [1, 4]);
        // An error leads there too, from in front of the write, and finds no use for `R3`.
        assert_eq!(alive(&f, 2), [0, 1]);
        assert_eq!(alive(&f, 0), [0, 1, 4]);
    }

    /// `try { try { R1 = R0 } finally { R2 = R0 }; return R1 } finally { R3 = R0 }`: the value
    /// that is returned is alive from where it's written, in both `finally`s too, and an error
    /// in front of that has no use for it. Nor has one in the inner `finally`.
    #[test]
    fn what_is_returned_through_two_finallys_is_no_errors() {
        let copy = |to, from| Instr::abc(Op::MOV, to, from, 0);
        let enter = |h| Instr::abc(Op::TRY_ENTER, 0, h, 0);
        let leave = Instr::abc(Op::TRY_LEAVE, 0, 0, 0);
        let mut f = mk(
            vec![
                enter(0),
                enter(1),
                copy(1, 0),
                leave,
                Instr::asbx(Op::JMP, 0, 2),
                copy(2, 0), // the inner `finally`
                leave,
                copy(1, 1),
                leave,
                Instr::abc(Op::RET, 1, 0, 0),
                copy(3, 0), // the outer one
                leave,
                Instr::abc(Op::RET, 0, 0, 0),
            ],
            vec![],
            4,
        );
        let with = |pc_start, pc_end, finally_pc| HandlerEntry {
            pc_start,
            pc_end,
            handler_pc: finally_pc,
            catch_reg: RESERVED_U32,
            finally_pc,
        };
        f.handlers = vec![with(1, 9, 10), with(2, 4, 5)];
        assert_eq!([0, 1, 2].map(|pc| alive(&f, pc)), [[0], [0], [0]]);
        for pc in [3, 4, 5, 6, 7, 8, 10] {
            assert_eq!(alive(&f, pc), [0, 1], "{pc}");
        }
        assert_eq!(alive(&f, 9), [1]);
        // Nobody goes on from the outer one's end to what stands behind it. The flow has a way
        // there, and code is made for that.
        assert_eq!(alive(&f, 11), [0, 1]);
    }

    /// `try { try { R1 = R0 } ashtray { }; return R2 = R1 } finally { R3 = R0 }`: the end of
    /// the inner `try` leads into nobody's `finally`, and has no use for what is returned.
    #[test]
    fn a_try_without_a_finally_goes_on_behind_itself() {
        let copy = |to, from| Instr::abc(Op::MOV, to, from, 0);
        let enter = |h| Instr::abc(Op::TRY_ENTER, 0, h, 0);
        let leave = Instr::abc(Op::TRY_LEAVE, 0, 0, 0);
        let mut f = mk(
            vec![
                enter(0),
                enter(1),
                copy(1, 0),
                leave,
                Instr::asbx(Op::JMP, 0, 1),
                leave, // the inner one's catch
                copy(2, 1),
                leave,
                Instr::abc(Op::RET, 2, 0, 0),
                copy(3, 0), // the `finally`
                leave,
                Instr::abc(Op::RET, 0, 0, 0),
            ],
            vec![],
            4,
        );
        let with = |pc_start, pc_end, handler_pc, finally_pc| HandlerEntry {
            pc_start,
            pc_end,
            handler_pc,
            catch_reg: RESERVED_U32,
            finally_pc,
        };
        f.handlers = vec![with(1, 8, 9, 9), with(2, 4, 5, RESERVED_U32)];
        for pc in [3, 4, 5, 6] {
            assert_eq!(alive(&f, pc), [0, 1], "{pc}");
        }
        assert_eq!(alive(&f, 7), [0, 2]);
        assert_eq!(alive(&f, 9), [0, 2]);
    }

    /// `try { R2 = R0 } ashtray R3 { R1 = R0; cough R3 } finally { R2 = R1 }; return R2`.
    /// Nobody but the `finally` reads what the catch wrote, and an error leads there.
    #[test]
    fn what_a_finally_reads_is_alive_where_a_catch_raises() {
        let copy = |to, from| Instr::abc(Op::MOV, to, from, 0);
        let leave = Instr::abc(Op::TRY_LEAVE, 0, 0, 0);
        let mut f = mk(
            vec![
                Instr::abc(Op::TRY_ENTER, 0, 0, 0),
                copy(2, 0),
                leave,
                Instr::asbx(Op::JMP, 0, 4),
                copy(1, 0), // the catch
                Instr::abc(Op::THROW, 3, 0, 0),
                copy(2, 1), // the `finally`
                leave,
                Instr::abc(Op::RET, 2, 0, 0),
            ],
            vec![],
            4,
        );
        f.handlers = vec![HandlerEntry {
            pc_start: 1,
            pc_end: 3,
            handler_pc: 4,
            catch_reg: 3,
            finally_pc: 6,
        }];
        assert_eq!(alive(&f, 6), [1]);
        assert_eq!(alive(&f, 5), [1, 3]);
        // In front of the write: that may raise as well.
        assert_eq!(alive(&f, 4), [0, 1, 3]);
    }

    #[test]
    fn everything_is_alive_beside_a_finally_that_is_not_understood() {
        // The catch runs into it with its `try` open.
        let f = with_a_try(7);
        for pc in 0..8 {
            assert_eq!(alive(&f, pc), [0, 1, 2, 3], "{pc}");
        }
    }

    #[test]
    fn what_an_instruction_can_leave_in_a_register() {
        // The types before an instruction, as the pass would have them.
        let any = [Ty::Any, Ty::Any, Ty::Any];
        let int_first = [Ty::Any, Ty::Int, Ty::Any];
        let float_first = [Ty::Any, Ty::Float, Ty::Any];
        let ints = [Ty::Any, Ty::Int, Ty::Int];
        let konst = |i: u32| match i {
            0 => Ty::Int,
            1 => Ty::Float,
            _ => Ty::Any, // a string
        };
        let d = |op, a, b, c| {
            let (_, t) = decode_table(&[Instr::abc(op, a, b, c)]).expect("decodes");
            t[0].expect("an instruction")
        };
        let plain = |x: &DecodedInstr, before: &[Ty]| plain_writer(x, x.a, before, &konst);

        // A number or an error, whatever the operands.
        for op in [
            Op::SUB,
            Op::DIV,
            Op::MOD,
            Op::NEG,
            Op::NOT,
            Op::EQ,
            Op::LT,
            Op::LE,
        ] {
            assert!(plain(&d(op, 0, 1, 2), &any), "{op:?}");
        }
        // `+` joins two strings: plain only with a side that is none.
        assert!(!plain(&d(Op::ADD, 0, 1, 2), &any));
        assert!(plain(&d(Op::ADD, 0, 1, 2), &int_first));
        assert!(plain(&d(Op::ADDK, 0, 1, 0), &any), "a number is added");
        assert!(!plain(&d(Op::ADDK, 0, 1, 2), &any), "a string is added");
        assert!(plain(&d(Op::ADDK, 0, 1, 2), &int_first));
        // `*` repeats a string by an int: an int on one side is not
        // enough, a float is, and so are two that are no string.
        assert!(!plain(&d(Op::MUL, 0, 1, 2), &any));
        assert!(!plain(&d(Op::MUL, 0, 1, 2), &int_first));
        assert!(plain(&d(Op::MUL, 0, 1, 2), &float_first));
        assert!(plain(&d(Op::MUL, 0, 1, 2), &ints));
        assert!(!plain(&d(Op::MULK, 0, 1, 0), &any), "an int constant");
        assert!(plain(&d(Op::MULK, 0, 1, 1), &any), "a float constant");
        assert!(plain(&d(Op::MULK, 0, 1, 0), &int_first));
        // A copy is what it copies; a constant what it is.
        assert!(!plain(&d(Op::MOV, 0, 1, 0), &any));
        assert!(plain(&d(Op::MOV, 0, 1, 0), &int_first));
        let k = |i: u16| {
            let (_, t) = decode_table(&[Instr::abx(Op::LOADK, 0, i)]).expect("decodes");
            t[0].expect("an instruction")
        };
        assert!(plain(&k(0), &any) && !plain(&k(2), &any));
        // A field, an element, a call's result, a string built: anything.
        for op in [
            Op::GETFIELD,
            Op::GETINDEX,
            Op::CALLB,
            Op::INTERP,
            Op::NEWLIST,
        ] {
            assert!(!plain(&d(op, 0, 1, 2), &ints), "{op:?}");
        }
        // A counted loop writes its counter and its variable, ints; a
        // walk writes its index, and its item may be anything.
        let turn = d(Op::FORLOOP, 4, 0, 0);
        assert!(plain_writer(&turn, 4, &any, &konst) && plain_writer(&turn, 7, &any, &konst));
        let walk = d(Op::ITERNEXT, 4, 0, 0);
        assert!(plain_writer(&walk, 6, &any, &konst) && !plain_writer(&walk, 7, &any, &konst));
        // A call: null in the rest of its row, anything as its result.
        let call = d(Op::CALL, 3, 1, 2);
        assert!(!plain_writer(&call, 3, &any, &konst));
        assert!(plain_writer(&call, 4, &any, &konst) && plain_writer(&call, 5, &any, &konst));
        assert!(!plain_writer(&call, 6, &any, &konst));
        // A `callf`'s third operand is its callee's place in the
        // function's table, no row: its result may be anything, and it
        // leaves null nowhere.
        let callf = d(Op::CALLF, 3, 1, 2);
        for r in 3..=6 {
            assert!(!plain_writer(&callf, r, &any, &konst), "r{r}");
        }
    }

    #[test]
    fn the_pass_and_the_writers_agree_on_a_real_loop() {
        // The loop of `a_loop_keeps_alive_what_a_later_turn_reads`: the
        // scratch register is dead where the loop starts and both
        // writers of the loop's registers are plain once the pass has
        // the sum and the variable as ints.
        let f = mk(
            vec![
                Instr::asbx(Op::LOADINT, 0, 0),
                Instr::asbx(Op::LOADINT, 1, 3),
                Instr::asbx(Op::LOADINT, 2, 1),
                Instr::asbx(Op::LOADINT, 5, 0),
                Instr::asbx(Op::FORPREP, 0, 3),
                Instr::abc(Op::ADD, 4, 3, 3),
                Instr::abc(Op::ADD, 5, 5, 4),
                Instr::asbx(Op::FORLOOP, 0, -3),
                Instr::abc(Op::RET, 5, 0, 0),
            ],
            vec![],
            6,
        );
        let fl = flow(&f).expect("flows");
        let types = infer(&f, &fl);
        let (_, table) = decode_table(&f.instrs).expect("decodes");
        let konst = |_: u32| Ty::Any;
        for pc in [5u32, 6] {
            let d = table[pc as usize].expect("an instruction");
            assert!(plain_writer(&d, d.a, types.before(pc), &konst), "pc {pc}");
        }
        assert!(!live(&f, &fl).before(5, 4));
    }
}
