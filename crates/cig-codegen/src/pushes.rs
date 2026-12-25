// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! `xs.push(v)` without the copies the bytecode makes for it.
//!
//! The lowering puts the list and the value in the two registers of the
//! call's window, and the call gives the list back in the first, where nobody
//! reads it. So a value that a loop pushes is counted, moved and freed three
//! times on its way, each time by the runtime. The runtime can add to the list
//! where the script has it, and take the value from where that is
//! ([`cig_native::layout::PUSH_NOWHERE`] and what stands with it), so machine
//! code leaves the copies out where nothing between them and the call could
//! tell ([`pushes`]). The two may come in either order.
//!
//! **A copy that is left out is made late,** on the ways out of the body
//! between it and the call: the bytecode goes on there, and finds it where the
//! lowering puts it. No instruction between the two reads it.

use std::collections::{BTreeMap, BTreeSet};

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{Constant, Function as BcFunction};
use cigscript::cig_bytecode::opcode::Op;

use crate::flow;
use crate::live::Live;
use crate::splice::Lent;
use crate::types as typed;

/// How many instructions in front of the call are looked at: what a value is
/// computed with. Past that the walk back ends.
const MOST_AHEAD: usize = 24;

/// What a `push` adds to its list, and from where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Adds {
    /// The value in the call's own second register, which moves.
    Argument,
    /// A constant of the function, by its number. The instruction that loads
    /// it for the call is left out.
    Constant(u32),
    /// What another register holds, and goes on holding.
    Shared(u32),
}

/// A `push` onto the list in the register the script has it in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pushed {
    pub(crate) list: u32,
    pub(crate) adds: Adds,
}

/// The pushes of a function that copy nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pushes {
    /// Each by its call's pc.
    pub(crate) at: BTreeMap<u32, Pushed>,
    /// The pcs of the copies and loads that are left out.
    pub(crate) dropped: BTreeSet<u32>,
    /// The copies that are to be made where the bytecode goes on at a pc.
    pub(crate) late: BTreeMap<u32, Vec<Lent>>,
    /// The loads of constants that are to be made there, by their own pcs.
    pub(crate) loads: BTreeMap<u32, Vec<u32>>,
}

impl Pushes {
    /// The registers the runtime reads in the frame where no instruction of the
    /// function says so, each with the pc it does so at.
    pub(crate) fn reads(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let late = self.late.iter();
        let late = late.flat_map(|(pc, lent)| lent.iter().map(|lent| (*pc, lent.from)));
        let of_calls = self.at.iter().flat_map(|(pc, pushed)| {
            let shared = match pushed.adds {
                Adds::Shared(from) => Some(from),
                Adds::Argument | Adds::Constant(_) => None,
            };
            [Some(pushed.list), shared]
                .into_iter()
                .flatten()
                .map(|r| (*pc, r))
        });
        late.chain(of_calls)
    }
}

/// What [`pushes`] asks about the function.
pub(crate) struct Asked<'a> {
    /// Machine code runs the instruction at the pc.
    pub(crate) native: &'a dyn Fn(u32) -> bool,
    /// The register holds a number, a bool or null before the pc, by proof or on
    /// a guess: its value may be in a machine register alone.
    pub(crate) plain: &'a dyn Fn(u32, u32) -> bool,
    /// The call in place the instruction at the pc is of, 0 for the
    /// function's own; `None` for one that was added to it.
    pub(crate) within: &'a dyn Fn(u32) -> Option<u32>,
    /// The registers that can carry a cell.
    pub(crate) cells: &'a dyn Fn(u32) -> bool,
}

/// The pushes of `f` whose copies are left out.
pub(crate) fn pushes(
    f: &BcFunction,
    code: &[Option<DecodedInstr>],
    live: &Live,
    is_push: &dyn Fn(&DecodedInstr) -> bool,
    asked: &Asked,
) -> Pushes {
    let line: Vec<&DecodedInstr> = code.iter().flatten().collect();
    let targets: BTreeSet<u32> = line.iter().filter_map(|d| flow::target_of(d)).collect();
    let mut out = Pushes::default();
    for (i, call) in line.iter().enumerate().filter(|(_, d)| is_push(d)) {
        let (window, next) = (call.a, call.pc + call.width);
        let carried = [window, window + 1].into_iter().any(asked.cells);
        // What the call gives, or its value's register, is read after it.
        let read = live.before(next, window) || live.before(next, window + 1);
        if carried || read || !(asked.native)(call.pc) {
            continue;
        }
        let ahead = straight(&line[..i], call, &targets, asked);
        let Some((copy, list)) = copied(f, ahead, call, window, asked) else {
            continue;
        };
        out.dropped.insert(ahead[copy].pc);
        let behind = |n: usize| ahead[n + 1..].iter().map(|d| d.pc).chain([call.pc]);
        for pc in behind(copy) {
            let to_the_window = Lent {
                to: window,
                from: list,
            };
            out.late.entry(pc).or_default().push(to_the_window);
        }
        let mut adds = Adds::Argument;
        if let Some((copy, from)) = copied(f, ahead, call, window + 1, asked) {
            out.dropped.insert(ahead[copy].pc);
            for pc in behind(copy) {
                let to = window + 1;
                out.late.entry(pc).or_default().push(Lent { to, from });
            }
            adds = Adds::Shared(from);
        } else if let Some((load, number)) = loaded(f, ahead, call, window + 1, asked) {
            out.dropped.insert(ahead[load].pc);
            for pc in behind(load) {
                out.loads.entry(pc).or_default().push(ahead[load].pc);
            }
            adds = Adds::Constant(number);
        }
        out.at.insert(call.pc, Pushed { list, adds });
    }
    out
}

/// The last instructions in front of the push `call` that run one after the
/// other: none of them leads anywhere else, no other way leads in behind the
/// first, and all are of the call's own function.
fn straight<'l, 'd>(
    ahead: &'l [&'d DecodedInstr],
    call: &DecodedInstr,
    targets: &BTreeSet<u32>,
    asked: &Asked,
) -> &'l [&'d DecodedInstr] {
    let of = (asked.within)(call.pc);
    let mut from = ahead.len();
    let mut reached = targets.contains(&call.pc) || of.is_none();
    while let Some(d) = from.checked_sub(1).map(|n| ahead[n]) {
        let away = flow::target_of(d).is_some() || matches!(d.op, Op::RET | Op::TAILCALL);
        if reached || away || (asked.within)(d.pc) != of || ahead.len() - from == MOST_AHEAD {
            break;
        }
        reached = targets.contains(&d.pc);
        from -= 1;
    }
    &ahead[from..]
}

/// The instruction of `ahead` that gave register `r` what it has at the push
/// `call`, where none of the ones behind it reads it, and none finds it in a
/// machine register: a guess can hold the copy where it does not hold what is
/// copied, and the body then counts on both the machine register and the frame
/// having it.
fn giver(
    f: &BcFunction,
    ahead: &[&DecodedInstr],
    call: &DecodedInstr,
    r: u32,
    asked: &Asked,
) -> Option<usize> {
    let mut behind = call.pc;
    for (n, d) in ahead.iter().enumerate().rev() {
        if (asked.plain)(behind, r) {
            return None;
        }
        behind = d.pc;
        let writes = typed::writes(d);
        if writes.regs.iter().any(|(w, _)| *w == r) {
            return Some(n);
        }
        if writes.above.is_some_and(|above| above <= r) || typed::reads(d, f).contains(&r) {
            return None;
        }
    }
    None
}

/// Where `ahead` copies a register to `to`, of the window of the push `call`, and
/// which: one that nothing behind the copy writes, and that is in the frame from
/// there to the call. (A number is in a machine register, and is put into the
/// window from there.)
fn copied(
    f: &BcFunction,
    ahead: &[&DecodedInstr],
    call: &DecodedInstr,
    to: u32,
    asked: &Asked,
) -> Option<(usize, u32)> {
    let n = giver(f, ahead, call, to, asked)?;
    let (d, from) = (ahead[n], ahead[n].b_u);
    if d.op != Op::MOV || !(asked.native)(d.pc) {
        return None;
    }
    let mut until = ahead[n..].iter().map(|d| d.pc).chain([call.pc]);
    if until.any(|pc| (asked.plain)(pc, from)) {
        return None;
    }
    let kept = ahead[n + 1..].iter().all(|d| {
        let writes = typed::writes(d);
        let above = writes.above.is_some_and(|above| above <= from);
        !above && writes.regs.iter().all(|(w, _)| *w != from)
    });
    let elsewhere = from != call.a && from != call.a + 1;
    (kept && elsewhere && !(asked.cells)(from)).then_some((n, from))
}

/// Where `ahead` loads a text of the function's constants into `to`, and its
/// number. The runtime counts by the function it knows, the body's own.
fn loaded(
    f: &BcFunction,
    ahead: &[&DecodedInstr],
    call: &DecodedInstr,
    to: u32,
    asked: &Asked,
) -> Option<(usize, u32)> {
    let n = giver(f, ahead, call, to, asked)?;
    let d = ahead[n];
    let own = (asked.within)(d.pc) == Some(0) && (asked.native)(d.pc);
    let is_text = matches!(f.constants.get(d.b_u as usize), Some(Constant::Str(_)));
    (d.op == Op::LOADK && own && is_text).then_some((n, d.b_u))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cigscript::cig_bytecode::instr::{decode_table, Instr};
    use cigscript::cig_bytecode::module::{FuncKind, SpanBase};

    /// `R0.push(R6)`, and the copy of the list for it.
    fn push() -> Instr {
        Instr::abc(Op::CALLM, 5, 0, 1)
    }

    fn list() -> Instr {
        Instr::abc(Op::MOV, 5, 0, 0)
    }

    /// `code` and a return of `R(ret)`, with constants "push", "text" and 7,
    /// and the pushes found in it where `about` changes what is asked.
    fn found(code: &[Instr], ret: u8, about: impl Fn(&mut About)) -> Pushes {
        let mut instrs = code.to_vec();
        instrs.push(Instr::abc(Op::RET, ret, 0, 0));
        let text = |s: &str| Constant::Str(s.to_string());
        let f = BcFunction {
            name: String::new(),
            kind: FuncKind::Pull,
            reg_count: 9,
            arity: 0,
            requires_burn: false,
            upvalues: Vec::new(),
            constants: vec![text("push"), text("text"), Constant::Int(7)],
            callees: Vec::new(),
            lists: Vec::new(),
            children: Vec::new(),
            regions: Vec::new(),
            handlers: Vec::new(),
            instrs,
            span_base: SpanBase::default(),
            lines: Vec::new(),
            region_rows: Vec::new(),
        };
        let (_, code) = decode_table(&f.instrs).expect("it decodes");
        let live = crate::live::live(&f, &flow::flow(&f).expect("it flows"));
        let mut is = About::default();
        about(&mut is);
        let asked = Asked {
            native: &|pc| !is.interpreted.contains(&pc),
            plain: &|pc, r| is.plain.iter().any(|(since, p)| *p == r && *since <= pc),
            within: &|pc| Some(u32::from(is.inside.contains(&pc))),
            cells: &|r| is.cells.contains(&r),
        };
        pushes(&f, &code, &live, &|d| d.op == Op::CALLM, &asked)
    }

    /// The pcs and registers that are not as the others.
    #[derive(Default)]
    struct About {
        interpreted: Vec<u32>,
        inside: Vec<u32>,
        /// Each with the pc from which on it is.
        plain: Vec<(u32, u32)>,
        cells: Vec<u32>,
    }

    fn as_they_are(_: &mut About) {}

    /// What is added, whether the value is there before the list or after it,
    /// and what is made late at the call and in front of it.
    #[test]
    fn what_a_push_adds_is_a_constant_a_shared_value_or_the_argument() {
        let of_the_list = Lent { to: 5, from: 0 };
        let of_a_value = Lent { to: 6, from: 1 };
        for (value, adds) in [
            (Instr::abx(Op::LOADK, 6, 1), Adds::Constant(1)),
            (Instr::abc(Op::MOV, 6, 1, 0), Adds::Shared(1)),
            // A number is put there by machine code.
            (Instr::abx(Op::LOADK, 6, 2), Adds::Argument),
            (Instr::asbx(Op::LOADINT, 6, 3), Adds::Argument),
            (Instr::abc(Op::GETINDEX, 6, 1, 2), Adds::Argument),
            // Into another register: the value was there already.
            (Instr::abx(Op::LOADK, 7, 1), Adds::Argument),
        ] {
            for (line, value_at) in [([list(), value, push()], 1), ([value, list(), push()], 0)] {
                let out = found(&line, 0, as_they_are);
                assert_eq!(out.at, BTreeMap::from([(2, Pushed { list: 0, adds })]));
                let whole = adds != Adds::Argument;
                let mut dropped = BTreeSet::from([1 - value_at]);
                dropped.extend(whole.then_some(value_at));
                assert_eq!(out.dropped, dropped, "{adds:?} at {value_at}");
                let shared = adds == Adds::Shared(1);
                let copies: Vec<Lent> = [(true, of_the_list), (shared, of_a_value)]
                    .into_iter()
                    .filter_map(|(is, lent)| is.then_some(lent))
                    .collect();
                assert_eq!(out.late[&2], copies, "{adds:?} at {value_at}");
                let first = match value_at {
                    1 => Some(of_the_list),
                    _ => shared.then_some(of_a_value),
                };
                assert_eq!(out.late.get(&1).cloned(), first.map(|lent| vec![lent]));
                let constant = matches!(adds, Adds::Constant(_)).then(|| vec![value_at]);
                assert_eq!(out.loads.get(&2).cloned(), constant);
                assert_eq!(
                    out.loads.contains_key(&1),
                    constant.is_some() && value_at == 0
                );
            }
        }
        let shared = Instr::abc(Op::MOV, 6, 1, 0);
        for about in [
            &(|is: &mut About| is.plain.push((0, 1))) as &dyn Fn(&mut About),
            // Not where it is copied, and at the call: the runtime reads it there.
            &|is| is.plain.push((2, 1)),
            // The copy alone, held on a guess of its own.
            &|is| is.plain.push((1, 6)),
            &|is| is.plain.push((2, 6)),
            &|is| is.cells.push(1),
            &|is| is.interpreted.push(0),
        ] {
            let out = found(&[shared, list(), push()], 0, |is| about(is));
            assert_eq!(out.at[&2].adds, Adds::Argument);
            assert_eq!(out.dropped, BTreeSet::from([1]));
        }
        // It is written in between, and then the call's is the older one.
        let written = Instr::asbx(Op::LOADINT, 1, 3);
        let out = found(&[shared, written, list(), push()], 0, as_they_are);
        assert_eq!(out.at[&3].adds, Adds::Argument);
        // In a function in place the number is of another function's constants.
        let load = Instr::abx(Op::LOADK, 6, 1);
        let inside = found(&[load, list(), push()], 0, |is| is.inside = vec![0, 1, 2]);
        assert_eq!(inside.at[&2].adds, Adds::Argument);
    }

    #[test]
    fn a_push_copies_its_list_where_something_could_tell() {
        let value = Instr::asbx(Op::LOADINT, 6, 3);
        let line = [list(), value, push()];
        let is_found = |code: &[Instr], ret, about: &dyn Fn(&mut About)| {
            !found(code, ret, |is| about(is)).at.is_empty()
        };
        assert!(is_found(&line, 0, &as_they_are), "the control");
        // Somebody reads what the call gives, or its other register.
        assert!(!is_found(&line, 5, &as_they_are));
        assert!(!is_found(&line, 6, &as_they_are));
        // The list's register is written in between, or left undefined.
        let writes = [list(), Instr::asbx(Op::LOADINT, 0, 1), value, push()];
        assert!(!is_found(&writes, 1, &as_they_are));
        // The copy is read in between.
        let reads = [list(), Instr::abc(Op::MOV, 6, 5, 0), push()];
        assert!(!is_found(&reads, 0, &as_they_are));
        // Another way leads to the call, or away from in front of it.
        let to_the_call = [Instr::asbx(Op::TEST, 1, 2), list(), value, push()];
        assert!(!is_found(&to_the_call, 0, &as_they_are));
        let to_the_load = [Instr::asbx(Op::TEST, 1, 1), list(), value, push()];
        assert!(!is_found(&to_the_load, 0, &as_they_are));
        let away = [list(), Instr::asbx(Op::TEST, 1, 1), value, push()];
        assert!(!is_found(&away, 0, &as_they_are));
        // Past the call: what lies there finds no copy in the window.
        let past = [list(), Instr::asbx(Op::TEST, 1, 2), value, push()];
        assert!(!is_found(&past, 0, &as_they_are));
        // One that leads to the copy itself is no other way.
        let to_the_copy = [Instr::asbx(Op::TEST, 1, 0), list(), value, push()];
        assert!(is_found(&to_the_copy, 0, &as_they_are));
        // The copy is the interpreter's, or the call; it holds no list for
        // sure, or a guess says so of the copy; one of the registers carries a
        // cell; the two are of different functions.
        let off: [&dyn Fn(&mut About); 9] = [
            &|is| is.interpreted.push(0),
            &|is| is.interpreted.push(2),
            &|is| is.plain.push((0, 0)),
            &|is| is.plain.push((1, 5)),
            &|is| is.plain.push((2, 5)),
            &|is| is.cells.push(0),
            &|is| is.cells.push(5),
            &|is| is.cells.push(6),
            &|is| is.inside.push(0),
        ];
        for (i, about) in off.into_iter().enumerate() {
            assert!(!is_found(&line, 0, about), "{i}");
        }
        // The list is what is pushed, and moves out of the register it is in.
        let element = Instr::abc(Op::GETINDEX, 6, 0, 1);
        let itself = [element, Instr::abc(Op::MOV, 5, 6, 0), push()];
        assert!(!is_found(&itself, 0, &as_they_are));
        // A list that is taken from somewhere else than a register.
        let from_a_field = [Instr::abc(Op::GETINDEX, 5, 0, 1), value, push()];
        assert!(!is_found(&from_a_field, 0, &as_they_are));
    }
}
