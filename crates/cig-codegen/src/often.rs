// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! How often each function of a module is called and each loop in it turns, in
//! one run: what a call is worth to whoever decides who becomes machine code
//! ([`crate::together`]).
//!
//! A profile of the module's runs says it ([`crate::pays::Volumes`]). Where
//! there is none it is read from the shape of the program: a loop is taken to
//! turn [`Costs::turns`](crate::plan::Costs) times, one in another so many times
//! as often, and a function runs as often as the places that call it. A call
//! through a value may reach every function that is one and takes as many
//! arguments ([`Values`]). Such numbers say nothing of how long a run is. They
//! say which of two places runs more often, and whether a function is called more
//! than once.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use cigscript::cig_bytecode::instr::{decode_table, DecodedInstr};
use cigscript::cig_bytecode::module::{FuncKind, Function as BcFunction};
use cigscript::cig_bytecode::opcode::Op;

use crate::body;
use crate::plan::{self, COSTS};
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

/// Every function's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Often {
    by_function: Vec<Runs>,
    values: Values,
}

/// The functions that a program has as values, by how many arguments they take:
/// what a call through a value may reach, where no profile says what it does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Values {
    by_arguments: BTreeMap<u32, Vec<u32>>,
}

impl Values {
    /// How many functions a call may reach before it says nothing of any.
    const MOST: usize = 16;

    /// The ones that a call with so many arguments may reach. None where there
    /// are too many.
    fn taking(&self, arguments: u32) -> &[u32] {
        match self.by_arguments.get(&arguments) {
            Some(functions) if functions.len() <= Values::MOST => functions,
            _ => &[],
        }
    }
}

/// Once, in the counts that are read from a program's shape: a function that is
/// called in one of two ways only is called less than once.
const ONCE: u64 = plan::WHOLE as u64;

/// How deep calls are followed from the top level: a function that calls itself
/// is taken to do so as often as a loop turns.
const DEEP: usize = COSTS.turns as usize + 1;

/// No count is more, so that none overflows when it is multiplied.
const MOST: u64 = 1 << 40;

impl Often {
    /// What a profile says.
    pub(crate) fn counted(by_function: Vec<Runs>) -> Often {
        Often {
            by_function,
            values: Values::default(),
        }
    }

    /// The functions that a call through a value with so many arguments may
    /// reach, as far as the program's shape says. A profile says which it did.
    pub(crate) fn may_reach(&self, arguments: u32) -> &[u32] {
        self.values.taking(arguments)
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
    pub(crate) fn guessed(functions: &[&BcFunction]) -> Often {
        let read: Vec<Read<'_>> = functions
            .iter()
            .zip(children_of(functions))
            .filter_map(|(f, children)| Read::of(f, children))
            .collect();
        if read.len() != functions.len() {
            // One that does not decode: nothing is said of any.
            return Often::default();
        }
        let mut values = Values::default();
        for of in &read {
            for func in of.kept.iter().filter_map(|(pc, by)| of.made(*pc, *by)) {
                let takes = functions.get(func as usize).map_or(0, |f| f.arity);
                let all = values.by_arguments.entry(u32::from(takes)).or_default();
                if let Err(at) = all.binary_search(&func) {
                    all.insert(at, func);
                }
            }
        }
        let called: BTreeSet<u32> = read.iter().flat_map(Read::calls_values_with).collect();
        let shapes: Vec<Shape> = read
            .iter()
            .map(|of| of.shape(functions, &values, &called))
            .collect();
        // From the top level on, a call at a time: a function that comes back to
        // itself is called more often with each round.
        let mut calls = vec![0u64; functions.len()];
        let mut came = vec![0u64; functions.len()];
        if let Some(top) = came.first_mut() {
            *top = ONCE;
        }
        for _ in 0..DEEP {
            if came.iter().all(|n| *n == 0) {
                break;
            }
            let mut next = vec![0u64; functions.len()];
            for ((shape, n), all) in shapes.iter().zip(&came).zip(&mut calls) {
                *all = all.saturating_add(*n).min(MOST);
                if *n == 0 {
                    continue;
                }
                for (callee, times) in &shape.goes_to {
                    if let Some(next) = next.get_mut(*callee as usize) {
                        let more = n.saturating_mul(*times) / ONCE;
                        *next = next.saturating_add(more).min(MOST);
                    }
                }
            }
            came = next;
        }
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
            values,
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

/// Who calls a function that is a value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct By {
    /// The runtime, for a method that it was given to (`xs.map(f)`).
    runtime: bool,
    /// The program, wherever the value goes.
    program: bool,
}

/// A function as it is read for its shape.
struct Read<'f> {
    f: &'f BcFunction,
    code: Vec<Option<DecodedInstr>>,
    children: Vec<u32>,
    /// Its `closure`s whose function is read as a value, by their pcs.
    kept: BTreeMap<u32, By>,
}

impl<'f> Read<'f> {
    fn of(f: &'f BcFunction, children: Vec<u32>) -> Option<Read<'f>> {
        let (_, code) = decode_table(&f.instrs).ok()?;
        Some(Read {
            f,
            kept: values(f, &code),
            code,
            children,
        })
    }

    /// The function that the `closure` at `pc` makes a value of, where the
    /// program calls that.
    fn made(&self, pc: u32, by: By) -> Option<u32> {
        let d = self.code.get(pc as usize)?.as_ref()?;
        let child = self.children.get(d.b_u as usize)?;
        by.program.then_some(*child)
    }

    /// With how many arguments it calls whatever is in a register.
    fn calls_values_with(&self) -> impl Iterator<Item = u32> + '_ {
        let calls = self.code.iter().flatten().filter(|d| d.op == Op::CALL);
        calls.map(|d| d.b_u)
    }

    /// Its shape in a program that has these `values` and calls some with as
    /// many arguments as `called` has.
    fn shape(&self, functions: &[&BcFunction], values: &Values, called: &BTreeSet<u32>) -> Shape {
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
                Op::CALL => {
                    let to = values.taking(d.b_u);
                    let each = here.checked_div(to.len() as u64).unwrap_or(0);
                    to.iter().for_each(|callee| goes(*callee, each));
                }
                Op::CLOSURE => {
                    let Some(callee) = self.children.get(d.b_u as usize) else {
                        continue;
                    };
                    let by = self.kept.get(&d.pc).copied().unwrap_or_default();
                    let takes = functions.get(*callee as usize).map_or(0, |f| f.arity);
                    let takes = u32::from(takes);
                    let somewhere = called.contains(&takes) && !values.taking(takes).is_empty();
                    // How often a value is called that no place in the program
                    // is known to call nobody knows. Once would be no reason to
                    // make one.
                    let times = match by.program {
                        _ if by.runtime => turns,
                        true if !somewhere => SOME,
                        _ => u64::from(by.program),
                    };
                    goes(*callee, here.saturating_mul(times));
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

/// The `closure`s of `f` whose function somebody reads as a value, by their pcs,
/// and who calls it then. Every function that is declared is made one, and most
/// are only called, by their indexes.
///
/// The map of its names that a module's top level returns reads each of them.
/// That is for whoever imports the module, and runs that do have a profile: who
/// builds a program builds its first module, which nobody imports.
fn values(f: &BcFunction, code: &[Option<DecodedInstr>]) -> BTreeMap<u32, By> {
    let names = names_given_out(f, code);
    let mut kept: BTreeMap<u32, By> = BTreeMap::new();
    // Which registers hold the function of which `closure`, in the order of the
    // code: a declaration is in front of whatever reads it.
    let mut held: BTreeMap<u32, u32> = BTreeMap::new();
    for d in code.iter().flatten() {
        if names.contains(&d.pc) {
            break;
        }
        let read = match d.op {
            Op::MOV => Vec::new(),
            _ => typed::reads(d, f),
        };
        for closure in read.iter().filter_map(|r| held.get(r)) {
            let by = kept.entry(*closure).or_default();
            match body::calls_back(f, d) {
                true => by.runtime = true,
                false => by.program = true,
            }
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
fn children_of(functions: &[&BcFunction]) -> Vec<Vec<u32>> {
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
        let deep = DEEP as u32 - 1;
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
        // What the runtime alone calls is nothing a call in the program reaches.
        let func = |name: &str| of.0.iter().position(|n| n == name).expect("one") as u32;
        assert_eq!(of.1.may_reach(1), [2, func("half")]);
        assert!(of.1.may_reach(0).is_empty() && of.1.may_reach(2).is_empty());
    }

    #[test]
    fn a_call_of_a_value_may_be_of_any_that_takes_as_much() {
        // `each` calls what it is given in a loop: a function of one argument,
        // and there are two. Nobody calls one of two.
        let src = "pull each(xs, f) {\n  for x in xs { f(x) }\n}\npull one(x) { snuff x }\npull other(x) { snuff x }\npull both(x, y) { snuff x }\neach([1], one)\neach([1], other)\nexhale both(1, 2)\nstick kept = both\nexhale kept\n";
        let of = guessed(src);
        let turns = u64::from(COSTS.turns);
        let func = |name: &str| of.0.iter().position(|n| n == name).expect("one") as u32;
        assert_eq!(of.1.may_reach(1), [func("one"), func("other")]);
        assert_eq!(of.1.may_reach(2), [func("both")]);
        // Two calls of `each`, and half of its turns each.
        assert_eq!(calls(&of, "one"), (1 + 2 * turns / 2) * ONCE);
        assert_eq!(calls(&of, "one"), calls(&of, "other"));
        assert_eq!(calls(&of, "both"), (SOME + 1) * ONCE);
        // Where many are values a call says nothing of any of them.
        let many: String = (0..17)
            .map(|i| format!("pull f{i}(x) {{ snuff x }}\neach([1], f{i})\n"))
            .collect();
        let of = guessed(&format!(
            "pull each(xs, f) {{\n  for x in xs {{ f(x) }}\n}}\n{many}"
        ));
        assert!(of.1.may_reach(1).is_empty());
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
