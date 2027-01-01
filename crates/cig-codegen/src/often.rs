// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! How often each function of a module is called and each loop in it turns, in
//! one run: what a call is worth to whoever decides who becomes machine code
//! ([`crate::together`]).
//!
//! A profile of the module's runs says it ([`crate::pays::Volumes`]). Where
//! there is none it is read from the shape of the program: a loop is taken to
//! turn [`Costs::turns`](crate::plan::Costs) times, one in another so many times
//! as often, and a function runs as often as the places that call it. Which
//! functions a call through a value reaches is read from the program
//! ([`crate::reach`]), each as often as the next. Such numbers say nothing of how
//! long a run is. They say which of two places runs more often, and whether a
//! function is called more than once.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, Range};
use std::sync::{Arc, OnceLock};

use cig_native::profile::Profile;
use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::module::{FuncKind, Function as BcFunction};
use cigscript::cig_bytecode::opcode::Op;

use crate::marks::Left;
use crate::plan::{self, COSTS};
use crate::reach::{Part, Reach};
use crate::types as typed;

/// One function's part of a run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Runs {
    /// How often it is called.
    pub(crate) calls: u64,
    /// Each loop, by its first pc and the pc after its last, with its turns in
    /// all of the calls together. An outer loop before the ones inside it.
    pub(crate) loops: Vec<(u32, u32, u64)>,
}

impl Runs {
    /// How often a run comes to `pc`: as often as the innermost loop around it
    /// turns, or as the function is called.
    fn at(&self, pc: u32) -> u64 {
        let around = self.loops.iter().rev();
        let mut around = around.filter(|(from, to, _)| (*from..*to).contains(&pc));
        around.next().map_or(self.calls, |(.., turns)| *turns)
    }
}

/// The functions of a module, in the VM's order, with what is read out of them alone.
///
/// Whoever plans machine code asks for that several times: what a profile says of the functions
/// that have no sample, what is written in a call's place, what kinds of value there are. So it's
/// worked out once, when somebody first wants it.
///
/// What machine code of earlier builds has lost belongs to it: the program's text isn't taken at
/// its word where that has left ([`Reach::of`]).
pub(crate) struct Functions<'f> {
    all: Vec<&'f BcFunction>,
    left: Left,
    read: OnceLock<Option<Vec<Read<'f>>>>,
    reach: OnceLock<Arc<Reach>>,
}

impl<'f> Functions<'f> {
    pub(crate) fn of(all: Vec<&'f BcFunction>) -> Functions<'f> {
        Functions {
            all,
            left: Left::default(),
            read: OnceLock::new(),
            reach: OnceLock::new(),
        }
    }

    /// The same behind the runs that made `profile`, which says where their machine code left.
    pub(crate) fn after(self, profile: Option<&Profile>) -> Functions<'f> {
        Functions {
            left: Left::of(profile),
            reach: OnceLock::new(),
            ..self
        }
    }

    /// The same, where nobody ran: that profile says which types the program declares. So a place
    /// of which it says nothing isn't one that no run came to.
    pub(crate) fn if_declared(mut self, is_declared: bool) -> Functions<'f> {
        self.left.nobody_ran(is_declared);
        self
    }

    /// The same, of a program that goes out as this build makes it.
    pub(crate) fn for_good(mut self) -> Functions<'f> {
        self.left.is_for_good();
        self
    }

    /// Whether it's `profile` that they were told of, or one that says the same.
    pub(crate) fn are_after(&self, profile: Option<&Profile>) -> bool {
        self.left.is_of(profile)
    }

    /// `None` where one does not decode.
    fn read(&self) -> Option<&[Read<'f>]> {
        self.read.get_or_init(|| Read::all(&self.all)).as_deref()
    }

    /// Whom each call through a value may reach, and what kinds of value there are where.
    /// Nothing is known where a function does not decode.
    pub(crate) fn reach(&self) -> &Arc<Reach> {
        let reach = || Arc::new(Read::reach(self.read().unwrap_or_default(), &self.left));
        self.reach.get_or_init(reach)
    }
}

impl<'f> Deref for Functions<'f> {
    type Target = [&'f BcFunction];

    fn deref(&self) -> &Self::Target {
        &self.all
    }
}

/// Every function's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Often {
    by_function: Vec<Runs>,
    /// Whom its calls through a value may reach.
    pub(crate) reach: Arc<Reach>,
}

/// Once, in the counts that are read from a program's shape: a function that is
/// called in one of two ways only is called less than once.
const ONCE: u64 = plan::WHOLE as u64;

/// No count is more, so that none overflows when it is multiplied.
const MOST: u64 = 1 << 40;

impl Often {
    /// What a profile says of the functions `functions`: `by_function`.
    pub(crate) fn counted(functions: &Functions<'_>, by_function: Vec<Runs>) -> Often {
        Often {
            by_function,
            reach: functions.reach().clone(),
        }
    }

    /// The functions that the call through a value at `pc` of function `func` may
    /// reach, as far as the program says. A profile says which it did.
    pub(crate) fn may_reach(&self, func: u32, pc: u32) -> &[u32] {
        self.reach.at(func, pc)
    }

    /// How often a run comes to `pc` of function `func`.
    pub(crate) fn at(&self, func: u32, pc: u32) -> u64 {
        self.by_function
            .get(func as usize)
            .map_or(0, |runs| runs.at(pc))
    }

    /// How often function `func` is called.
    pub(crate) fn calls(&self, func: u32) -> u64 {
        self.by_function
            .get(func as usize)
            .map_or(0, |runs| runs.calls)
    }

    /// What the shape of a program says whose functions are `functions`, in the
    /// VM's order.
    pub(crate) fn guessed(functions: &Functions<'_>) -> Often {
        let Some(read) = functions.read() else {
            // One that does not decode: nothing is said of any.
            return Often::default();
        };
        let reach = functions.reach();
        let reached = reach.all();
        let shapes = (0u32..).zip(read);
        let shapes = shapes.map(|(func, of)| of.shape(func, reach, &reached));
        let shapes: Vec<Shape> = shapes.collect();
        let calls = calls_of(&shapes);
        let by_function = shapes.iter().zip(calls).map(|(shape, calls)| {
            let loops = shape.loops.iter().map(|(from, to, turns)| {
                let all = calls.saturating_mul(*turns).min(MOST);
                (*from, *to, all)
            });
            Runs {
                calls,
                loops: loops.collect(),
            }
        });
        Often {
            by_function: by_function.collect(),
            reach: reach.clone(),
        }
    }

    /// What the program's shape says of how often function `func` is called.
    pub(crate) fn called(&self, func: u32) -> Called {
        match self.calls(func) {
            0 => Called::Never,
            n if n < ONCE * SOME => Called::Seldom,
            n if n < ONCE * u64::from(COSTS.turns) => Called::Some,
            _ => Called::Again,
        }
    }
}

/// How often a function is called, as far as anybody knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Called {
    /// Nothing in the program calls it.
    Never,
    /// Once, or a few times: machine code for what is around its loops costs
    /// each start more than it saves.
    Seldom,
    /// Often enough for that to pay.
    Some,
    /// Over and over: by a loop, by itself, or as a value that others call.
    Again,
}

/// The calls that a function's code outside its loops pays from.
const SOME: u64 = 4;

/// What one call of a function does, as far as its shape says.
struct Shape {
    /// Each loop with its turns a call.
    loops: Vec<(u32, u32, u64)>,
    /// The functions it calls by their indexes or makes a value of, and how
    /// often, in [`ONCE`]s.
    goes_to: BTreeMap<u32, u64>,
}

/// How often each function of a program is called whose functions have these
/// shapes, in [`ONCE`]s: the top level once, and each other by the ones that call
/// it, which are counted first.
///
/// Functions that call each other in a ring have no first. There the calls that
/// come from outside go around: for as many rounds as a loop is taken to turn,
/// and so many more that the last of them is reached.
fn calls_of(shapes: &[Shape]) -> Vec<u64> {
    let goes_to = |func: u32| {
        let shape = shapes.get(func as usize);
        shape.into_iter().flat_map(|shape| &shape.goes_to)
    };
    let more = |n: u64, times: u64| (u128::from(n) * u128::from(times) / u128::from(ONCE)) as u64;
    let add = |to: &mut u64, n: u64| *to = to.saturating_add(n).min(MOST);
    let mut calls = vec![0u64; shapes.len()];
    if let Some(top) = calls.first_mut() {
        *top = ONCE;
    }
    for ring in rings_of(shapes) {
        let is_ring = ring.len() > 1 || goes_to(ring[0]).any(|(callee, _)| *callee == ring[0]);
        if is_ring {
            let from_outside = |func: &u32| (*func, calls.get(*func as usize).copied());
            let mut came: BTreeMap<u32, u64> = ring
                .iter()
                .map(from_outside)
                .filter_map(|(func, n)| Some((func, n.filter(|n| *n > 0)?)))
                .collect();
            for _ in 1..COSTS.turns as usize + ring.len() - 1 {
                let mut next: BTreeMap<u32, u64> = BTreeMap::new();
                for (func, n) in &came {
                    let inside = goes_to(*func).filter(|(callee, _)| ring.contains(callee));
                    for (callee, times) in inside {
                        add(next.entry(*callee).or_default(), more(*n, *times));
                    }
                }
                for (func, n) in &next {
                    if let Some(all) = calls.get_mut(*func as usize) {
                        add(all, *n);
                    }
                }
                came = next;
            }
        }
        for func in &ring {
            let n = calls.get(*func as usize).copied().unwrap_or(0);
            for (callee, times) in goes_to(*func).filter(|(callee, _)| !ring.contains(callee)) {
                if let Some(all) = calls.get_mut(*callee as usize) {
                    add(all, more(n, *times));
                }
            }
        }
    }
    calls
}

/// The functions of a program in an order in which whoever calls one comes before
/// it. The ones that call each other in a ring are together.
fn rings_of(shapes: &[Shape]) -> Vec<Vec<u32>> {
    /// How far the search is in one function: the number it was found with, the
    /// lowest one it leads back to, and the callees that are left.
    struct Open {
        func: u32,
        lowest: usize,
        left: Vec<u32>,
    }
    let callees = |func: u32| -> Vec<u32> {
        let shape = shapes.get(func as usize);
        let callees = shape.into_iter().flat_map(|shape| shape.goes_to.keys());
        let known = callees.filter(|callee| (**callee as usize) < shapes.len());
        known.copied().collect()
    };
    let mut found: Vec<Option<usize>> = vec![None; shapes.len()];
    let mut closed = vec![false; shapes.len()];
    let (mut number, mut on_the_way) = (0, Vec::new());
    let mut rings: Vec<Vec<u32>> = Vec::new();
    for first in 0..shapes.len() as u32 {
        if found[first as usize].is_some() {
            continue;
        }
        let mut open: Vec<Open> = Vec::new();
        let mut next = Some(first);
        loop {
            if let Some(func) = next.take() {
                found[func as usize] = Some(number);
                on_the_way.push(func);
                let (lowest, left) = (number, callees(func));
                open.push(Open { func, lowest, left });
                number += 1;
            }
            let Some(at) = open.last_mut() else { break };
            if let Some(callee) = at.left.pop() {
                match found[callee as usize] {
                    None => next = Some(callee),
                    Some(n) if !closed[callee as usize] => at.lowest = at.lowest.min(n),
                    Some(_) => {}
                }
                continue;
            }
            let (func, lowest) = (at.func, at.lowest);
            open.pop();
            if let Some(caller) = open.last_mut() {
                caller.lowest = caller.lowest.min(lowest);
            }
            if found[func as usize] == Some(lowest) {
                let from = on_the_way.iter().rposition(|f| *f == func).unwrap_or(0);
                let mut ring = on_the_way.split_off(from);
                ring.iter().for_each(|f| closed[*f as usize] = true);
                ring.sort_unstable();
                rings.push(ring);
            }
        }
    }
    // Found from the callees on.
    rings.reverse();
    rings
}

/// A function as it is read for its shape.
struct Read<'f> {
    f: &'f BcFunction,
    code: Vec<Option<DecodedInstr>>,
    children: Vec<u32>,
    /// The pcs of its `closure`s whose function somebody reads as a value.
    kept: BTreeSet<u32>,
}

impl<'f> Read<'f> {
    /// The functions of a module, in the VM's order. `None` where one does not
    /// decode.
    fn all(functions: &[&'f BcFunction]) -> Option<Vec<Read<'f>>> {
        let each = functions.iter().zip(children_of(functions));
        let each = each.map(|(f, children)| {
            let (_, code) = decode_table(&f.instrs).ok()?;
            Some(Read {
                f,
                kept: values(f, &code),
                code,
                children,
            })
        });
        each.collect()
    }

    /// Whom each call through a value may reach in the module of these.
    fn reach(all: &[Read<'_>], left: &Left) -> Reach {
        let parts = all.iter().map(|of| Part {
            f: of.f,
            code: &of.code,
            children: &of.children,
            end: names_given_out(of.f, &of.code).start,
        });
        Reach::of(&parts.collect::<Vec<_>>(), left)
    }

    /// The shape of function `func`, which this is, in a program whose calls
    /// through a value reach what `reach` says, and `reached` in all.
    fn shape(&self, func: u32, reach: &Reach, reached: &BTreeSet<u32>) -> Shape {
        let turns = u64::from(COSTS.turns);
        let spans = plan::loop_spans(&self.code);
        let mut loops: Vec<(u32, u32, u64)> = Vec::with_capacity(spans.len());
        for (from, to) in spans {
            let around = loops.iter().filter(|(f, t, _)| *f <= from && to <= *t);
            let around = around.map(|(.., n)| *n).max().unwrap_or(1);
            loops.push((from, to, around.saturating_mul(turns).min(MOST)));
        }
        let shape = Runs { calls: 1, loops };
        let mut goes_to: BTreeMap<u32, u64> = BTreeMap::new();
        let mut goes = |callee: u32, times: u64| {
            let all = goes_to.entry(callee).or_insert(0);
            *all = all.saturating_add(times).min(MOST);
        };
        for d in self.code.iter().flatten() {
            let here = shape.at(d.pc).saturating_mul(ONCE);
            match d.op {
                Op::CALLF => {
                    if let Some(callee) = self.f.callees.get(d.c as usize) {
                        goes(*callee, here);
                    }
                }
                // How often a value is called that no place is known to call
                // nobody knows. Once would be no reason to make one.
                Op::CLOSURE if self.kept.contains(&d.pc) => {
                    let callee = self.children.get(d.b_u as usize);
                    if let Some(callee) = callee.filter(|callee| !reached.contains(callee)) {
                        goes(*callee, here.saturating_mul(SOME));
                    }
                }
                Op::CALL | Op::CALLM | Op::CALLM_L | Op::CALLB | Op::CALLB_L => {
                    let to = reach.at(func, d.pc);
                    // The runtime calls what it was given once for each item.
                    let given = reach.given(func, d.pc);
                    let share = |all: u64, among: &[u32]| all / among.len().max(1) as u64;
                    let each = share(here, to);
                    to.iter().for_each(|callee| goes(*callee, each));
                    let each = share(here.saturating_mul(turns), given);
                    given.iter().for_each(|callee| goes(*callee, each));
                }
                _ => {}
            }
        }
        Shape {
            loops: shape.loops,
            goes_to,
        }
    }
}

/// The `closure`s of `f` whose function somebody reads as a value, by their pcs.
/// Every function that is declared is made one, and most are only called, by
/// their indexes.
///
/// The map of its names that a module's top level returns reads each of them.
/// That is for whoever imports the module, and runs that do have a profile: who
/// builds a program builds its first module, which nobody imports.
fn values(f: &BcFunction, code: &[Option<DecodedInstr>]) -> BTreeSet<u32> {
    let names = names_given_out(f, code);
    let mut kept: BTreeSet<u32> = BTreeSet::new();
    // Which registers hold the function of which `closure`, in the order of the
    // code: a declaration is in front of whatever reads it.
    let mut held: BTreeMap<u32, u32> = BTreeMap::new();
    for d in code.iter().flatten() {
        if names.contains(&d.pc) {
            break;
        }
        if d.op != Op::MOV {
            let read = typed::reads(d, f);
            kept.extend(read.iter().filter_map(|r| held.get(r)));
        }
        let gives = match d.op {
            Op::CLOSURE => Some(d.pc),
            Op::MOV => held.get(&d.b_u).copied(),
            _ => None,
        };
        for (r, _) in typed::writes(d).regs {
            held.remove(&r);
        }
        held.extend(gives.map(|of| (d.a, of)));
    }
    kept
}

/// Where a module's top level makes the map of its names and returns it: from a
/// `newmap` to the last instruction, each name with a constant and a variable.
fn names_given_out(f: &BcFunction, code: &[Option<DecodedInstr>]) -> Range<u32> {
    let end = code.len() as u32;
    let mut back = code.iter().flatten().rev();
    let Some(map) = back.next().filter(|d| d.op == Op::RET).map(|d| d.a) else {
        return end..end;
    };
    for d in back {
        match d.op {
            Op::LOADK => {}
            Op::INSERTMAP if d.a == map => {}
            Op::NEWMAP if d.a == map && f.kind == FuncKind::Main => return d.pc..end,
            _ => break,
        }
    }
    end..end
}

/// The children of each function of a module, by their numbers: the functions
/// lie in the order the VM numbers them, each followed by its children and
/// theirs.
pub(crate) fn children_of(functions: &[&BcFunction]) -> Vec<Vec<u32>> {
    /// The number after the last function in `f`, which is number `func`.
    fn number(f: &BcFunction, func: u32, out: &mut Vec<Vec<u32>>) -> u32 {
        let at = func as usize;
        let mut next = func + 1;
        for child in &f.children {
            if let Some(children) = out.get_mut(at) {
                children.push(next);
            }
            next = number(child, next, out);
        }
        next
    }
    let mut out = vec![Vec::new(); functions.len()];
    if let Some(top) = functions.first() {
        number(top, 0, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The functions of `src` as they lower, and what its shape says.
    fn guessed(src: &str) -> (Vec<String>, Often) {
        let ast = cigscript::syntax::parse(src).expect("parses");
        let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let names = functions.iter().map(|f| f.name.clone()).collect();
        (names, Often::guessed(&functions))
    }

    fn calls(of: &(Vec<String>, Often), name: &str) -> u64 {
        let func = of.0.iter().position(|n| n == name).expect("a function");
        of.1.calls(func as u32)
    }

    #[test]
    fn a_function_runs_as_often_as_the_places_that_call_it() {
        let turns = u64::from(COSTS.turns);
        let of = guessed(
            "pull leaf(x) {\n  roll s = \"\"\n  for i in 0..x { s = s + \"a\" }\n  snuff s\n}\npull once(x) { snuff leaf(x) }\npull each(n) {\n  for i in 0..n { leaf(i) }\n}\nonce(1)\nfor i in 0..9 {\n  for k in 0..9 { each(k) }\n}\npull never(x) { snuff leaf(x) }\n",
        );
        assert_eq!(calls(&of, "never"), 0);
        assert_eq!(calls(&of, "once"), ONCE);
        let each = turns * turns;
        assert_eq!(calls(&of, "each"), each * ONCE);
        assert_eq!(calls(&of, "leaf"), (1 + each * turns) * ONCE);
        let called = |name: &str| {
            let func = of.0.iter().position(|n| n == name);
            of.1.called(func.expect("a function") as u32)
        };
        assert_eq!(called("never"), Called::Never);
        assert_eq!(called("once"), Called::Seldom);
        assert_eq!(called("each"), Called::Again);
        assert_eq!(called("leaf"), Called::Again);
        assert_eq!(of.1.calls(0), ONCE, "the top level");
    }

    #[test]
    fn a_function_that_calls_itself_is_called_again() {
        let of = guessed("pull down(xs, n) {\n  if n == 0 { snuff xs }\n  snuff down(xs, n - 1)\n}\npull both(xs, n) {\n  if n < 2 { snuff xs }\n  both(xs, n - 1)\n  snuff both(xs, n - 2)\n}\ndown([], 9)\nboth([], 9)\n");
        let deep = COSTS.turns;
        assert_eq!(calls(&of, "down"), ONCE * u64::from(deep));
        assert_eq!([1, 2].map(|func| of.1.called(func)), [Called::Again; 2]);
        // Twice as often with each round.
        assert_eq!(calls(&of, "both"), ONCE * ((1 << deep) - 1));
        // One that many roads lead to stays a number.
        let of = guessed("pull wide(xs) {\n  for a in 0..9 { for b in 0..9 { for c in 0..9 { wide(xs) } } }\n}\nwide([])\n");
        assert!(calls(&of, "wide") <= MOST);
        assert_eq!(of.1.called(1), Called::Again);
        // That it calls itself is nothing where nobody else does.
        let of =
            guessed("pull down(xs, n) {\n  if n == 0 { snuff xs }\n  snuff down(xs, n - 1)\n}\n");
        assert_eq!(calls(&of, "down"), 0);
    }

    /// The names of the functions that are called so often.
    fn called(of: &(Vec<String>, Often), often: Called) -> Vec<&str> {
        let all = (0u32..).zip(&of.0);
        let called = all.filter(|(func, _)| of.1.called(*func) == often);
        called.map(|(_, name)| name.as_str()).collect()
    }

    #[test]
    fn a_function_that_is_a_value_is_there_to_be_called() {
        // One that is made for its caller, one that is given to a method of the
        // runtime's, one that lies in a map, and one that is called and no more.
        // Nothing here calls a value, so nobody knows who does.
        let of = guessed("pull make(by) {\n  snuff pack(x) => x + by\n}\npull double(x) { snuff x * 2 }\npull half(x) { snuff x / 2 }\npull shown(x) { snuff x }\nstick f = make(2)\nexhale [1, 2].map(double)\nstick by_name = { half: half }\nexhale shown(1)\n");
        assert_eq!(called(&of, Called::Again), ["double"], "a method calls it");
        assert_eq!(called(&of, Called::Some), ["", "half"]);
    }

    #[test]
    fn a_function_far_from_the_top_level_is_reached() {
        // Forty functions, each calls the next, and the first of them is called in
        // a loop. In the order in which they are called and the other way around.
        let turns = u64::from(COSTS.turns);
        let next = |i: usize| match i {
            39 => {
                "pull f39(x) {\n  roll s = \"\"\n  for i in 0..x { s = s + \"a\" }\n  snuff s\n}\n"
                    .to_string()
            }
            i => format!("pull f{i}(x) {{ snuff f{}(x) }}\n", i + 1),
        };
        let forward: String = (0..40).map(next).collect();
        let backward: String = (0..40).rev().map(next).collect();
        for functions in [forward, backward] {
            let of = guessed(&format!("{functions}for i in 0..9 {{ f0(i) }}\n"));
            assert_eq!(calls(&of, "f0"), turns * ONCE);
            assert_eq!(calls(&of, "f39"), turns * ONCE);
        }
    }

    #[test]
    fn only_functions_that_call_each_other_are_a_ring() {
        // Two roads lead from the first to a ring of two, and one from the ring to
        // a function that calls itself.
        let goes: [&[u32]; 6] = [&[1, 2], &[3], &[3], &[4], &[3, 5], &[5]];
        let shapes = goes.map(|to| Shape {
            loops: Vec::new(),
            goes_to: to.iter().map(|callee| (*callee, ONCE)).collect(),
        });
        let rings = rings_of(&shapes);
        assert_eq!(rings.first(), Some(&vec![0]));
        assert_eq!(rings[3..], [vec![3, 4], vec![5]]);
        let mut between = rings[1..3].concat();
        between.sort_unstable();
        assert_eq!(between, [1, 2]);
        // Called twice from outside, once in each round.
        let calls = calls_of(&shapes);
        let turns = u64::from(COSTS.turns);
        assert_eq!(calls[..3], [ONCE; 3]);
        assert_eq!(calls[3] + calls[4], 2 * (turns + 1) * ONCE);
    }

    #[test]
    fn functions_that_call_each_other_go_around() {
        let turns = u64::from(COSTS.turns);
        // Each of the two is called in every second round.
        let ring = "pull even(n) {\n  if n == 0 { snuff true }\n  snuff odd(n - 1)\n}\npull odd(n) {\n  if n == 0 { snuff false }\n  snuff even(n - 1)\n}\n";
        let of = guessed(&format!(
            "{ring}pull after(n) {{ snuff even(n) }}\nafter(4)\n"
        ));
        assert_eq!(calls(&of, "even"), (turns / 2 + 1) * ONCE);
        assert_eq!(calls(&of, "odd"), turns / 2 * ONCE);
        // What one of them calls is called as often as that one is, in all of its
        // rounds together.
        let ring = ring.replace("snuff false", "snuff leaf(n)");
        let of = guessed(&format!("pull leaf(n) {{\n  roll s = \"\"\n  for i in 0..n {{ s = s + \"a\" }}\n  snuff s\n}}\n{ring}even(4)\n"));
        assert_eq!(calls(&of, "leaf"), calls(&of, "odd"));
        assert_eq!(calls(&of, "leaf"), turns / 2 * ONCE);
    }

    #[test]
    fn a_call_of_a_value_is_one_of_each_it_may_reach() {
        // `each` calls what it is given in a loop, and it is given two functions.
        // The third goes nowhere, and is called by its name once.
        let src = "pull each(xs, f) {\n  for x in xs { f(x) }\n}\npull one(x) { snuff x }\npull other(x) { snuff x }\npull both(x, y) { snuff x }\neach([1], one)\neach([1], other)\nexhale both(1, 2)\nstick kept = both\nexhale kept\n";
        let of = guessed(src);
        let turns = u64::from(COSTS.turns);
        // Two calls of `each`, and half of its turns each.
        assert_eq!(calls(&of, "one"), 2 * turns / 2 * ONCE);
        assert_eq!(calls(&of, "one"), calls(&of, "other"));
        assert_eq!(calls(&of, "both"), (SOME + 1) * ONCE);
        // Where many may come a call says nothing of any of them.
        let many: String = (0..17)
            .map(|i| format!("pull f{i}(x) {{ snuff x }}\neach([1], f{i})\n"))
            .collect();
        let of = guessed(&format!(
            "pull each(xs, f) {{\n  for x in xs {{ f(x) }}\n}}\n{many}"
        ));
        assert_eq!(calls(&of, "f3"), SOME * ONCE);
    }

    #[test]
    fn a_place_runs_as_often_as_the_innermost_loop_around_it() {
        let runs = Runs {
            calls: 3,
            loops: vec![(5, 50, 30), (10, 20, 300), (30, 40, 90)],
        };
        let at: Vec<u64> = [0, 5, 12, 25, 35, 49, 50].map(|pc| runs.at(pc)).to_vec();
        assert_eq!(at, [3, 30, 300, 30, 90, 30, 3]);
    }
}
