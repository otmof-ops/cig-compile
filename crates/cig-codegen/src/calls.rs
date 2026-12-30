// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Small functions, written where they are called (decision 0017).
//!
//! A `callf` names the function it calls, so where it goes is no guess. Where
//! that function is small and reckons with numbers alone, machine code can do
//! in the call's place what the function does: no frame is made, no argument
//! is stored for it, and its result is in a machine register. On the VM a call
//! and its return cost ten times what the instruction beside them does, and a
//! loop that made one had to leave its machine code for it.
//!
//! This module says which functions are small ([`Small`]) and what a call of
//! one is for the types its arguments have ([`Small::written`]). It emits
//! nothing: [`crate::body`] does.
//!
//! ## Which functions
//!
//! One is small when
//!
//! - it has [`MOST`] instructions at most, with those of the small functions
//!   it calls counted in;
//! - it has no loop, no `try`, no burn and no closure of its own;
//! - every instruction it has works on numbers, bools and null alone
//!   ([`on_values`]), so it has no effect but its result.
//!
//! A check of a value's type by its name (`type_of(n) == "int"`,
//! [`crate::names`]) works on such a value too: where the value has a type
//! the answer is known when the call is written. A function that has one may
//! have anything on a way that only raises ([`raising`]): the `cough` behind a
//! check that failed. A call is written in place where the types of its
//! arguments say that no such way is taken, and none of it is written then.
//!
//! A function is looked at once those it calls are ([`Smalls::of`]), so one
//! that comes back to itself is never small. Calls nest [`DEEP`] deep at most.
//!
//! ## Which calls
//!
//! A call is written in place where every argument the function reads has a
//! known type at it, and with those the type pass gives one to everything else
//! it reads and to what it gives. The pass is the caller's own ([`crate::types`]), run on the
//! callee with the arguments' types for what the call leaves in its registers.
//! So a call's result has a type in the caller as well.
//!
//! ## What the callee's records add
//!
//! An int divided by an int gives an int where it divides exactly and a float
//! otherwise, which no type says. A profile's records do: which of the two the
//! instruction that reads the quotient saw. Where that is one of the callee's,
//! it is taken at every call at which the caller believes the callee's records
//! ([`crate::types::Seeds::calls`]). Where the quotient is what the function
//! gives, whoever reads the call's result saw it, and the caller holds that on
//! a guess of its own ([`Asked::wants`]). Either is tested at the division.
//!
//! ## When it goes otherwise
//!
//! An overflow, a division by zero, a guess that fails, a step budget that
//! does not hold the call, or calls nested too deep: nothing the function did
//! by then can be seen from outside, so machine code forgets it and has the
//! runtime make the call, from its first instruction, as the VM does. The
//! error and the step it is raised at are the VM's own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cig_native::tagset::TagSet;
use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::module::{Constant, Function as BcFunction};
use cigscript::cig_bytecode::opcode::Op;
use cigscript::cig_bytecode::Operand;

use crate::entries;
use crate::flow::{self, Flow};
use crate::guess::{self, Records};
use crate::live;
use crate::marks;
use crate::numbers;
use crate::types::{self as typed, Seeds, Ty, Types};

/// The instructions a small function has at most, with those of what it calls.
///
/// Nearly every call the measured programs make goes to a function of 2 to 27
/// instructions with no loop in it.
pub(crate) const MOST: u32 = 40;

/// How deep calls nest in one that is written in place: 1 is a function that
/// calls none.
pub(crate) const DEEP: u32 = 3;

/// A function a call of which can be written where it is made.
#[derive(Debug)]
pub(crate) struct Small {
    f: BcFunction,
    flow: Flow,
    code: Vec<Option<DecodedInstr>>,
    /// What its own records say of the values in it, but for the arguments:
    /// those have the types a call gives them.
    guesses: Seeds,
    /// The divisions whose quotient is what it gives, on one way or on all of
    /// them, and that no instruction of its own with a record reads: by pc and
    /// register.
    open: Vec<(u32, u32)>,
    /// What its records say each argument is read as.
    read_as: Vec<Option<TagSet>>,
    /// The arguments it reads.
    reads: Vec<bool>,
    /// Its instructions, and those of what it calls.
    size: u32,
    /// How deep the frames of one call of it would nest, its own counted.
    deep: u32,
}

/// The small functions of a module, by their index in it.
pub(crate) struct Smalls(Vec<Option<Arc<Small>>>);

impl Smalls {
    /// None of so many functions.
    pub(crate) fn none(count: usize) -> Smalls {
        Smalls(vec![None; count])
    }

    /// Those of `functions`, the module's in the VM's order. `records` are a
    /// profile's; none are known without one.
    pub(crate) fn of(functions: &[&BcFunction], records: &Records) -> Smalls {
        let named: BTreeSet<u32> = functions.iter().flat_map(|f| &f.callees).copied().collect();
        let mut table = Smalls(vec![None; functions.len()]);
        // Round by round, from the ones that call nothing: a function is
        // looked at with what is known of those it calls. So one that comes
        // back to itself is never found, and none that nests deeper than there
        // are rounds.
        for _ in 0..DEEP {
            let found: Vec<(usize, Small)> = named
                .iter()
                .filter_map(|func| Some((*func, functions.get(*func as usize)?)))
                .filter(|(func, _)| table.at(*func).is_none())
                .filter_map(|(func, f)| Some((func as usize, table.small(f, func, records)?)))
                .collect();
            if found.is_empty() {
                break;
            }
            for (func, small) in found {
                table.0[func] = Some(Arc::new(small));
            }
        }
        table
    }

    fn at(&self, func: u32) -> Option<&Arc<Small>> {
        self.0.get(func as usize)?.as_ref()
    }

    /// `flow`, which is `f`'s, with the small functions `f` calls in it: what
    /// the type pass and the plan know of a call ([`Flow::small`]).
    ///
    /// None where a call ends a cell of the function's: one written in place
    /// would not.
    pub(crate) fn known_to(&self, f: &BcFunction, mut flow: Flow) -> Flow {
        if !flow.ends_a_cell {
            let callees = f.callees.iter().zip(0u32..);
            let small = callees.filter_map(|(func, k)| Some((k, self.at(*func)?.clone())));
            flow.small = small.collect();
        }
        flow
    }

    /// `f`, where it is small and every function it calls is known to be.
    fn small(&self, f: &BcFunction, func: u32, records: &Records) -> Option<Small> {
        let plain = f.handlers.is_empty()
            && f.regions.is_empty()
            && f.children.is_empty()
            && f.upvalues.is_empty()
            && !f.requires_burn;
        // A `wide` takes a word more: no function of more words has so few
        // instructions.
        if !plain || f.instrs.len() as u32 > 2 * MOST {
            return None;
        }
        let (_, code) = decode_table(&f.instrs).ok()?;
        let flow = self.known_to(f, flow::flow(f).ok()?);
        // What only raises, in a function that checks a type: not run by a
        // call in place, and so no instruction of its size.
        let raising = match flow.names.is_empty() {
            true => BTreeSet::new(),
            false => raising(&flow, &code),
        };
        let own = |d: &&DecodedInstr| !raising.contains(&d.pc);
        let fits = |d: &DecodedInstr| on_values(d, f, &flow);
        let turns = !flow.loop_heads.is_empty() || flow::has_loops(&code);
        if turns || !code.iter().flatten().filter(own).all(fits) {
            return None;
        }
        let (mut size, mut deep) = (0, 1);
        for d in code.iter().flatten().filter(own) {
            size += 1;
            if d.op == Op::CALLF {
                let inner = flow.small.get(&d.c)?;
                size += inner.size;
                deep = deep.max(1 + inner.deep);
            }
        }
        if size > MOST {
            return None;
        }
        // What its records say of its values, less what the marks of its own
        // builds take: a guess that kept failing there would fail here.
        let sites = records.sites(func);
        let known = marks::narrowed(f, &flow, &code, &sites, &records.marks(func), true);
        let mut guesses = guess::seeds(&known.webs);
        let read_as = (0..u32::from(f.arity)).map(|r| {
            let tag = guesses.entry.get(&r).copied().and_then(tag_of);
            tag.and_then(TagSet::of)
        });
        let read_as = read_as.collect();
        let live = live::live(f, &flow);
        let reads = (0..u32::from(f.arity)).map(|r| live.before(0, r)).collect();
        guesses.entry.clear();
        guesses.calls = known.calls;
        let divisions = code.iter().flatten().filter(|d| divides(d.op));
        let given = divisions.filter(|d| is_given(d, &flow, &code));
        let open = given.map(|d| (d.pc, d.a));
        let open = open.filter(|at| !guesses.after.contains_key(at)).collect();
        Some(Small {
            f: f.clone(),
            flow,
            code,
            guesses,
            open,
            read_as,
            reads,
            size,
            deep,
        })
    }
}

/// What a caller knows of a call beside the types of its arguments.
#[derive(Clone, Copy, Default)]
pub(crate) struct Asked {
    /// The callee's own records are believed.
    pub(crate) believed: bool,
    /// The type the caller holds what the call gives as, on a guess: what the
    /// instructions that read it saw.
    pub(crate) wants: Option<Ty>,
}

/// The tag of a type a machine register holds.
fn tag_of(t: Ty) -> Option<u8> {
    match t {
        Ty::Bool => Some(cig_native::value::BOOL),
        Ty::Int => Some(cig_native::value::INT),
        Ty::Float => Some(cig_native::value::FLOAT),
        Ty::Null | Ty::None | Ty::Any => None,
    }
}

/// A call of a small function for one row of argument types: everything
/// machine code needs to write it in place.
#[derive(Debug)]
pub(crate) struct Written {
    pub(crate) small: Arc<Small>,
    /// The types of the function's registers, from the arguments' on.
    pub(crate) types: Types,
    /// The arguments' types.
    takes: Vec<Ty>,
    /// The type of what it gives.
    pub(crate) gives: Ty,
    /// The steps it counts on the way that counts most.
    pub(crate) steps: u32,
    /// The instructions it runs on the shortest way, those of the calls in it
    /// counted: what the plan weighs it by.
    pub(crate) run: u32,
}

impl Written {
    /// The arguments it reads, by their numbers, each with its type.
    pub(crate) fn args(&self) -> impl Iterator<Item = (u32, Ty)> + '_ {
        let every = (0..).zip(self.takes.iter().copied());
        every.filter(|(r, _)| self.small.is_read(*r))
    }

    pub(crate) fn f(&self) -> &BcFunction {
        &self.small.f
    }

    pub(crate) fn flow(&self) -> &Flow {
        &self.small.flow
    }

    pub(crate) fn code(&self) -> &[Option<DecodedInstr>] {
        &self.small.code
    }

    /// How deep the frames of the call would nest.
    pub(crate) fn deep(&self) -> u32 {
        self.small.deep
    }
}

impl Small {
    /// What the records say the arguments are read as, each a set of one tag
    /// or nothing.
    pub(crate) fn read_as(&self) -> &[Option<TagSet>] {
        &self.read_as
    }

    /// Whether it reads its argument number `r`: one it does not may be
    /// anything.
    pub(crate) fn is_read(&self, r: u32) -> bool {
        self.reads.get(r as usize).copied().unwrap_or(true)
    }

    /// Whether its records say anything of the values in it that the types do
    /// not.
    pub(crate) fn guesses(&self) -> bool {
        !self.guesses.is_empty()
    }

    /// Its types for arguments of the types `takes`, with what `asked` says is
    /// known beside them.
    fn typed(&self, takes: &[Ty], asked: Asked) -> Types {
        let mut seeds = match asked.believed {
            true => self.guesses.clone(),
            false => Seeds::default(),
        };
        if let Some(t) = asked.wants {
            seeds.after.extend(self.open.iter().map(|at| (*at, t)));
        }
        seeds.entry = (0u32..).zip(takes.iter().copied()).collect();
        seeds.entry.retain(|r, _| self.is_read(*r));
        typed::infer_small(&self.f, &self.flow, &seeds)
    }

    /// The type of everything it gives, whichever way it returns.
    fn gives(&self, types: &Types) -> Ty {
        let rets = self.code.iter().flatten().filter(|d| d.op == Op::RET);
        let each = rets.filter_map(|d| types.before(d.pc).get(d.a as usize));
        match each.fold(Ty::None, |t, one| t.join(*one)) {
            Ty::None => Ty::Any,
            t => t,
        }
    }

    /// A call of it with arguments of the types `takes` as it is written in
    /// place, or `None` where something it reads or gives has no one type.
    fn written(self: &Arc<Small>, takes: &[Ty], asked: Asked) -> Option<Written> {
        let types = self.typed(takes, asked);
        let gives = self.gives(&types);
        if !gives.is_scalar() {
            return None;
        }
        // From the last instruction back: there is no jump back, so what
        // follows one was looked at. The steps a way counts, and the
        // instructions the shortest one runs.
        let mut ahead: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
        for d in self.code.iter().flatten().rev() {
            if !types.reached(d.pc) {
                continue;
            }
            if !has_form(d, &self.f, &self.flow, &self.code, &types) {
                return None;
            }
            let (mut steps, mut run) = match (d.op, types.call(d.pc)) {
                (Op::STEPS, _) => (d.b_u, 1),
                (_, Some(call)) => (call.steps, 1 + call.run),
                _ => (0, 1),
            };
            let ways = self.flow.succs.get(&d.pc).into_iter().flatten();
            let ways: Vec<(u32, u32)> = ways.filter_map(|to| ahead.get(to).copied()).collect();
            steps += ways.iter().map(|(steps, _)| *steps).max().unwrap_or(0);
            run += ways.iter().map(|(_, run)| *run).min().unwrap_or(0);
            ahead.insert(d.pc, (steps, run));
        }
        let (steps, run) = ahead.get(&0).copied()?;
        Some(Written {
            small: self.clone(),
            types,
            takes: takes.to_vec(),
            gives,
            steps,
            run,
        })
    }
}

/// The small function the instruction `d` calls and the types its arguments
/// have where the registers have those of `row`; `None` for anything else, and
/// where an argument's is not known.
fn called<'a>(
    flow: &'a Flow,
    d: &DecodedInstr,
    row: &'a [Ty],
) -> Option<(&'a Arc<Small>, &'a [Ty])> {
    if d.op != Op::CALLF {
        return None;
    }
    let small = flow.small.get(&d.c)?;
    let first = d.a as usize + 1;
    let takes = row.get(first..first + d.b_u as usize)?;
    let known = |(r, t): (u32, &Ty)| t.is_scalar() || !small.is_read(r);
    (takes.len() == small.f.arity as usize && (0..).zip(takes).all(known)).then_some((small, takes))
}

/// The type of what the instruction `d` gives where it calls a small function
/// and the registers have the types of `row`: whoever makes the call, where
/// `asked` says nothing beside.
///
/// Where it is no small one, a function with a typed entry for these types
/// gives what the entry does.
pub(crate) fn gives(flow: &Flow, d: &DecodedInstr, row: &[Ty], asked: Asked) -> Ty {
    match called(flow, d, row) {
        Some((small, takes)) => small.gives(&small.typed(takes, asked)),
        None => entries::called(flow, d, row).map_or(Ty::Any, |entry| entry.gives),
    }
}

/// The call `d` as it is written in place ([`Small::written`]).
pub(crate) fn written(flow: &Flow, d: &DecodedInstr, row: &[Ty], asked: Asked) -> Option<Written> {
    let (small, takes) = called(flow, d, row)?;
    small.written(takes, asked)
}

fn divides(op: Op) -> bool {
    matches!(op, Op::DIV | Op::DIVK)
}

/// Whether a `ret` hands on what the division `d` gives: then whoever reads
/// the call's result has seen the quotient itself.
///
/// Asked, and not taken for granted where no record says who reads it. A
/// profile a run recorded has a record for every reader a run came to. One
/// that is made of declared types has none for an instruction whose operands
/// nobody declared, and `x / 2 + 1` is read as a float by whoever adds a half
/// to it, whatever `x / 2` was.
fn is_given(d: &DecodedInstr, flow: &Flow, code: &[Option<DecodedInstr>]) -> bool {
    // The registers that hold it before each instruction. A small function has
    // no jump back, so one pass over what follows meets every way.
    let mut holds: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let go_on = |from: u32, held: &BTreeSet<u32>, holds: &mut BTreeMap<u32, BTreeSet<u32>>| {
        for to in flow.succs.get(&from).into_iter().flatten() {
            holds.entry(*to).or_default().extend(held);
        }
    };
    go_on(d.pc, &BTreeSet::from([d.a]), &mut holds);
    while let Some((pc, mut held)) = holds.pop_first() {
        let Some(at) = code.get(pc as usize).copied().flatten() else {
            continue;
        };
        if at.op == Op::RET {
            if held.contains(&at.a) {
                return true;
            }
            continue;
        }
        let copied = matches!(at.op, Op::MOV | Op::TESTSET) && held.contains(&at.b_u);
        let writes = typed::writes(&at);
        held.retain(|r| {
            let above = writes.above.is_some_and(|from| *r >= from);
            !above && writes.regs.iter().all(|(w, _)| w != r)
        });
        if copied {
            held.insert(at.a);
        }
        if !held.is_empty() {
            go_on(pc, &held, &mut holds);
        }
    }
    false
}

/// The pcs of `code` that no way leads from to a `ret`: what only raises.
fn raising(flow: &Flow, code: &[Option<DecodedInstr>]) -> BTreeSet<u32> {
    let mut before: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (from, ways) in &flow.succs {
        for to in ways {
            before.entry(*to).or_default().push(*from);
        }
    }
    let rets = code.iter().flatten().filter(|d| d.op == Op::RET);
    let mut work: Vec<u32> = rets.map(|d| d.pc).collect();
    let mut returns = BTreeSet::new();
    while let Some(pc) = work.pop() {
        if returns.insert(pc) {
            work.extend(before.get(&pc).into_iter().flatten());
        }
    }
    let every = code.iter().flatten().map(|d| d.pc);
    every.filter(|pc| !returns.contains(pc)).collect()
}

/// Whether `d` is an instruction of a function that can be small: it works on
/// numbers, bools and null in the function's own registers, and leaves nothing
/// but what it writes there. Each instruction of a check of a value's type is
/// one ([`crate::names`]): the check reads a tag, and what it leaves is a bool
/// or the way it goes on.
fn on_values(d: &DecodedInstr, f: &BcFunction, flow: &Flow) -> bool {
    if flow.names.at(d.pc).is_some() {
        return true;
    }
    let konst = |k: u32| {
        matches!(
            f.constants.get(k as usize),
            Some(Constant::Bool(_) | Constant::Int(_) | Constant::Float(_))
        )
    };
    match d.op {
        Op::NOP
        | Op::MOV
        | Op::LOADNULL
        | Op::LOADBOOL
        | Op::LOADINT
        | Op::ADD
        | Op::SUB
        | Op::MUL
        | Op::DIV
        | Op::MOD
        | Op::NEG
        | Op::NOT
        | Op::EQ
        | Op::LT
        | Op::LE
        | Op::EQJ
        | Op::NEJ
        | Op::LTJ
        | Op::LEJ
        | Op::JMP
        | Op::TEST
        | Op::TESTN
        | Op::TESTSET
        | Op::STEPS
        | Op::CALLF
        | Op::RET => true,
        Op::LOADK => konst(d.b_u),
        Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK | Op::EQK | Op::LTK | Op::LEK => {
            konst(d.c)
        }
        Op::CALLB | Op::CALLB_L => numbers::call_of(f, d).is_some(),
        _ => false,
    }
}

fn is_number(t: Ty) -> bool {
    matches!(t, Ty::Int | Ty::Float)
}

/// Whether machine code can do the instruction `d` of a small function on
/// values alone, where its registers have the types `types` gives: everything
/// it reads has one, and one its form takes. An instruction of a check has a
/// form where the type of what is checked says how the check comes out.
fn has_form(
    d: &DecodedInstr,
    f: &BcFunction,
    flow: &Flow,
    code: &[Option<DecodedInstr>],
    types: &Types,
) -> bool {
    if let Some(named) = flow.names.at(d.pc) {
        let last = code.get(named.last as usize).copied().flatten();
        let comes_out = |last| typed::checked(f, flow, &last, types.before(named.last));
        return last.and_then(comes_out).is_some();
    }
    let row = types.before(d.pc);
    let ty = |r: u32| row.get(r as usize).copied().unwrap_or(Ty::Any);
    let konst = |k: u32| types.konst(k);
    let reckons = |x: Ty, y: Ty| {
        let ints = (x, y) == (Ty::Int, Ty::Int);
        match d.op {
            // A float's remainder is the interpreter's.
            Op::MOD | Op::MODK => ints,
            // Which of the two an int by an int gives is a guess, or it has
            // no type and no form.
            op if divides(op) && ints => is_number(types.after(d.pc, d.a)),
            _ => is_number(x) && is_number(y),
        }
    };
    match d.op {
        Op::NOP | Op::JMP | Op::STEPS => true,
        Op::LOADNULL | Op::LOADBOOL | Op::LOADINT => true,
        Op::LOADK => konst(d.b_u).is_scalar(),
        Op::MOV | Op::TESTSET | Op::NOT => ty(d.b_u).is_scalar(),
        Op::TEST | Op::TESTN | Op::RET => ty(d.a).is_scalar(),
        Op::NEG => is_number(ty(d.b_u)),
        Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD => reckons(ty(d.b_u), ty(d.c)),
        Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK => reckons(ty(d.b_u), konst(d.c)),
        Op::EQ => ty(d.b_u).is_scalar() && ty(d.c).is_scalar(),
        Op::EQK => ty(d.b_u).is_scalar() && konst(d.c).is_scalar(),
        Op::EQJ | Op::NEJ => ty(d.a).is_scalar() && ty(d.b_u).is_scalar(),
        Op::LT | Op::LE => is_number(ty(d.b_u)) && is_number(ty(d.c)),
        Op::LTK | Op::LEK => is_number(ty(d.b_u)) && is_number(konst(d.c)),
        Op::LTJ | Op::LEJ => is_number(ty(d.a)) && is_number(ty(d.b_u)),
        Op::CALLF => types.call(d.pc).is_some(),
        Op::CALLB | Op::CALLB_L => numbers::call_of(f, d).is_some_and(|(does, args)| {
            let of = |arg: &Operand| match arg {
                Operand::Reg(r) => ty(u32::from(*r)),
                Operand::Const(k) => konst(u32::from(*k)),
            };
            does.covers(&args.iter().map(of).collect::<Vec<_>>())
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::functions;
    use cigscript::cig_bytecode::module::Module;

    fn module(text: &str) -> Module {
        let program = cigscript::syntax::parse(text).map_err(|d| d.message);
        let program = program.expect("it parses");
        let bytes = cigscript::lower::module_bytes(&program, "").expect("it is lowered");
        cigscript::cig_bytecode::parse_module(&bytes).expect("its module reads")
    }

    /// The small functions of a script, by name.
    fn small(text: &str) -> BTreeMap<String, Arc<Small>> {
        let module = module(text);
        let functions = functions(&module);
        let smalls = Smalls::of(&functions, &Records::of(None));
        let named = functions.iter().zip(0u32..);
        named
            .filter_map(|(f, func)| Some((f.name.clone(), smalls.at(func)?.clone())))
            .collect()
    }

    const NUMBERS: &str = "
pull one(x) { snuff x + 1 }
pull two(x) { snuff one(x) * 2 }
pull three(x) { snuff two(x) - one(x) }
pull four(x) { snuff three(x) }
pull least(a, b) {
  if a < b { snuff a }
  snuff b
}
pull itself(n) {
  if n == 0 { snuff 0 }
  snuff itself(n - 1)
}
pull there(n) {
  if n == 0 { snuff 0 }
  snuff back(n - 1)
}
pull back(n) { snuff there(n) }
pull turns(n) {
  roll t = 0
  for i in 0..n { t += i }
  snuff t
}
pull once(n) {
  while true { snuff n }
}
pull text(x) { snuff \"a\" }
pull list(x) { snuff [x] }
pull caught(x) {
  try { snuff one(x) } ashtray { snuff 0 }
}
pull rooted(x) { snuff math.sqrt(x) }
pull between(x) { snuff math.clamp(math.abs(x), 0, 9) }
pull other(x) { snuff math.pow(x, 2) }
pull unnamed(x) { snuff x }
exhale four(1), least(1, 2), itself(1), there(1), turns(1), once(1), text(1), list(1), caught(1), rooted(1.0), between(1.0), other(1.0)
";

    /// Every instruction on numbers, no loop (not one that always ends in its
    /// first turn either), no way back to itself, no more than [`DEEP`] calls
    /// one in another, and somebody names it.
    #[test]
    fn a_function_is_small_by_what_it_does_and_what_it_calls() {
        let names: Vec<String> = small(NUMBERS).into_keys().collect();
        assert_eq!(names, ["between", "least", "one", "rooted", "three", "two"]);
        // And by its length, with those it calls.
        let sum = |n: usize| vec!["x"; n].join(" + ");
        let text = |n: usize| {
            let calls = "exhale long(1), around(1)";
            format!(
                "pull long(x) {{ snuff {} }}\npull around(x) {{ snuff long(x) + 1 }}\n{calls}\n",
                sum(n)
            )
        };
        // `steps`, the sums and `ret`; around it `steps`, a `mov`, the call,
        // a sum and `ret`.
        let most = MOST as usize - 1;
        assert!(small(&text(most)).contains_key("long"));
        assert!(!small(&text(most)).contains_key("around"));
        assert!(!small(&text(most + 1)).contains_key("long"));
        assert!(small(&text(most - 5)).contains_key("around"));
    }

    const CHECKED: &str = "
pull inc(n) {
  if not (type_of(n) == \"int\") { cough \"inc: ${type_of(n)}\" }
  snuff n + 1
}
pull half(x) {
  if not (type_of(x) == \"float\" or type_of(x) == \"int\") { cough \"half\" }
  snuff x / 2.0
}
pull is_int(x) { snuff type_of(x) == \"int\" }
pull maybe(x) {
  if not (type_of(x) == \"null\" or type_of(x) == \"int\") { cough \"maybe\" }
  snuff x
}
pull raises(x) {
  if x < 0 { cough \"below\" }
  snuff x
}
pull listed(x) {
  if not (type_of(x) == \"int\") { cough \"no\" }
  snuff [x]
}
exhale inc(1), half(1), is_int(1), maybe(1), raises(1), listed(1)
";

    /// A check of a value's type works on a value, and what only raises
    /// behind one is not the function's as a call in place runs it: neither
    /// counted, nor asked whether it works on values. A function that raises
    /// with no check, and one that makes a list where it returns, are not
    /// small.
    #[test]
    fn a_function_with_a_check_is_small_and_what_only_raises_is_not_counted() {
        let found = small(CHECKED);
        let names: Vec<&str> = found.keys().map(String::as_str).collect();
        assert_eq!(names, ["half", "inc", "is_int", "maybe"]);
        // `steps`, the call, the load and the comparison, `steps`, the sum
        // and `ret`: the `cough` and what it says are six more.
        let inc = &found["inc"];
        assert_eq!(inc.size, 7, "{:?}", inc.code);
        assert!(inc.code.iter().flatten().count() > 7);
    }

    /// A call is written in place where the argument's type says which way
    /// every check goes, and the way it goes is the one that returns.
    #[test]
    fn a_check_is_decided_by_the_type_of_the_argument() {
        let found = small(CHECKED);
        let written = |name: &str, takes: Ty| found[name].written(&[takes], Asked::default());
        let inc = written("inc", Ty::Int).expect("an int passes");
        assert_eq!((inc.gives, inc.steps), (Ty::Int, 2));
        // Nothing behind the check that failed is reached.
        let reached = inc
            .code()
            .iter()
            .flatten()
            .filter(|d| inc.types.reached(d.pc));
        assert_eq!(reached.count() as u32, inc.small.size);
        for other in [Ty::Float, Ty::Bool, Ty::Null] {
            assert!(written("inc", other).is_none(), "{other:?}");
        }
        // An argument of no known type: nobody can say.
        assert!(written("inc", Ty::Any).is_none());
        assert_eq!(written("half", Ty::Int).map(|w| w.gives), Some(Ty::Float));
        assert_eq!(written("half", Ty::Float).map(|w| w.gives), Some(Ty::Float));
        assert!(written("half", Ty::Bool).is_none());
        for (takes, gives) in [(Ty::Null, Ty::Null), (Ty::Int, Ty::Int)] {
            assert_eq!(written("maybe", takes).map(|w| w.gives), Some(gives));
        }
        assert!(written("maybe", Ty::Float).is_none());
        // As a value it is a bool for any type that is known.
        for takes in [Ty::Null, Ty::Bool, Ty::Int, Ty::Float] {
            assert_eq!(written("is_int", takes).map(|w| w.gives), Some(Ty::Bool));
        }
        // And for one that is not, the call is made: what the check comes
        // to is not known where the call would be written.
        assert!(written("is_int", Ty::Any).is_none());
    }

    /// A call ends the cells of the registers above it, and one written in place
    /// would not. The lowering puts such variables below every call
    /// ([`flow::ends_a_cell`]).
    #[test]
    fn a_function_that_shares_a_variable_knows_small_ones_too() {
        let known = |text: &str| {
            let module = module(text);
            let functions = functions(&module);
            let smalls = Smalls::of(&functions, &Records::of(None));
            let caller = functions.iter().find(|f| f.name == "caller");
            let caller = caller.expect("the caller");
            let flow = flow::flow(caller).expect("flows");
            smalls.known_to(caller, flow).small.len()
        };
        let one = "pull one(x) { snuff x + 1 }\n";
        let none = "pull caller(x) { snuff one(x) }\nexhale caller(1)\n";
        assert_eq!(known(&format!("{one}{none}")), 1);
        // The variable lies below the only call.
        let below = "pull caller(x) {
  roll k = x
  stick later = pack() => k
  k = one(k)
  snuff later()
}
exhale caller(1)
";
        assert_eq!(known(&format!("{one}{below}")), 1);
    }

    #[test]
    fn what_a_call_gives_is_by_the_types_of_its_arguments() {
        let small = small(NUMBERS);
        let given = |name: &str, takes: &[Ty]| {
            let f = &small[name];
            let types = f.typed(takes, Asked::default());
            let call = f.written(takes, Asked::default());
            (f.gives(&types), call.map(|c| (c.steps, c.run, c.deep())))
        };
        assert_eq!(given("one", &[Ty::Int]), (Ty::Int, Some((1, 3, 1))));
        assert_eq!(given("one", &[Ty::Float]), (Ty::Float, Some((1, 3, 1))));
        // No number: an error, and the runtime's to raise.
        assert_eq!(given("one", &[Ty::Null]), (Ty::Any, None));
        assert_eq!(given("one", &[Ty::Any]).1, None);
        // The calls in it are counted in it.
        let (gives, call) = given("three", &[Ty::Int]);
        let (steps, run, deep) = call.expect("written");
        assert_eq!((gives, steps, deep), (Ty::Int, 4, 3));
        assert!(run > 9, "{run}");
        // Two ways, and one type where the arguments have one.
        assert_eq!(given("least", &[Ty::Int, Ty::Int]).0, Ty::Int);
        assert_eq!(given("least", &[Ty::Int, Ty::Float]), (Ty::Any, None));
    }

    /// An int by an int is what the caller's own guess says, where nothing in
    /// the function reads it, and what the function's records say otherwise.
    #[test]
    fn a_quotient_is_what_a_record_says_or_nothing() {
        let small = small(
            "pull half(x) { snuff x / 2 }\npull more(x) { snuff x / 2 + 1 }\npull ways(x, y) {\n  roll q = x / 2\n  roll p = q\n  q = y\n  if y > 1 { snuff p }\n  snuff q\n}\npull written(x, y) {\n  roll q = x / 2\n  roll p = q + 1\n  q = y\n  snuff q\n}\nexhale half(2), more(2), ways(2, 2), written(2, 1)\n",
        );
        let given = |name: &str, wants| {
            let asked = Asked {
                believed: true,
                wants,
            };
            small[name].written(&[Ty::Int], asked).map(|c| c.gives)
        };
        assert_eq!(given("half", None), None);
        assert_eq!(given("half", Some(Ty::Int)), Some(Ty::Int));
        assert_eq!(given("half", Some(Ty::Float)), Some(Ty::Float));
        assert_eq!(small["half"].open.len(), 1);
        // The caller has seen the sum and not the quotient in it. With no
        // record of the sum nobody has.
        assert_eq!(small["more"].open, []);
        for wants in [None, Some(Ty::Int), Some(Ty::Float)] {
            assert_eq!(given("more", wants), None, "{wants:?}");
        }
        // Through a copy, on one of two ways, with the first name written over.
        assert_eq!(small["ways"].open.len(), 1);
        // And one whose register the function gives something else in.
        assert_eq!(small["written"].open, []);
        // Two floats need no guess.
        let floats = small["half"].written(&[Ty::Float], Asked::default());
        assert_eq!(floats.map(|c| c.gives), Some(Ty::Float));
    }

    /// An argument the function does not read may be anything.
    #[test]
    fn an_argument_nobody_reads_needs_no_type() {
        let small = small("pull pick(a, unused) { snuff a * a }\nexhale pick(1, \"a\")\n");
        let pick = &small["pick"];
        assert!(pick.is_read(0) && !pick.is_read(1));
        let call = pick.written(&[Ty::Int, Ty::Any], Asked::default());
        let args: Vec<(u32, Ty)> = call.expect("written").args().collect();
        assert_eq!(args, [(0, Ty::Int)]);
    }
}
