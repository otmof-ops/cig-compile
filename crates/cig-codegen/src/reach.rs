// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which functions of a module a call through a value may reach.
//!
//! `f(x)` where `f` is a parameter, `o.go(x)` where `o` is a map, and a call of
//! a function that is declared further down the file: each calls a value, and
//! the bytecode does not say which function that is. This follows the module's
//! functions from the `closure` that makes a value of one to the calls that may
//! find it there: through variables, into the functions that capture one, as an
//! argument and as a result, and into a map or a list.
//!
//! **It is an estimate, and nothing may rest on it but a price.** The plan asks
//! it whom a call goes to ([`crate::often`], [`crate::together`]); the machine
//! code of a call looks at the value it has. So this may miss a function (one of
//! a module that the program imports) and may name one that never comes: all maps
//! are one map to it, and so are all lists.
//!
//! A place is what an instruction leaves in a register, what is stored under a
//! name, the items of the lists, a parameter, or what a function returns. What a
//! place holds goes on to the places that its value is copied to, until nothing
//! is new. Which parameters a call hands its arguments to hangs on whom it calls,
//! so those roads are laid as the functions arrive.
//!
//! A register holds one thing after another. So a read of one is of what was
//! written last on each way to it: where ways come together there is a place for
//! what the register holds there, with a road from each.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{
    Constant, Function as BcFunction, Operand, UpvalKind, RESERVED_U32,
};
use cigscript::cig_bytecode::opcode::Op;

use crate::body;
use crate::flow::{self, HandlerFlow};
use crate::methods;
use crate::types as typed;

/// How many functions a place may hold before it says nothing of any.
const MOST: usize = 16;

/// A function as it is read here.
#[derive(Clone, Copy)]
pub(crate) struct Part<'f> {
    pub(crate) f: &'f BcFunction,
    pub(crate) code: &'f [Option<DecodedInstr>],
    /// The functions that its `closure`s make values of, by their numbers.
    pub(crate) children: &'f [u32],
    /// The pc from which on its code only gives its names to whoever imports the
    /// module.
    pub(crate) end: u32,
}

/// The functions that each call through a value may reach.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Reach {
    /// The program's own calls, by the function they are in and their pc.
    calls: BTreeMap<(u32, u32), Vec<u32>>,
    /// The calls of a builtin or a method that calls what it is given
    /// (`xs.map(f)`).
    given: BTreeMap<(u32, u32), Vec<u32>>,
}

impl Reach {
    /// The functions that the call of a value at `pc` of function `func` may
    /// reach: those that take as many arguments as it has. None where nothing is
    /// known, or too many are.
    pub(crate) fn at(&self, func: u32, pc: u32) -> &[u32] {
        self.calls.get(&(func, pc)).map_or(&[], Vec::as_slice)
    }

    /// The functions that the runtime calls in the call at `pc` of `func`.
    pub(crate) fn given(&self, func: u32, pc: u32) -> &[u32] {
        self.given.get(&(func, pc)).map_or(&[], Vec::as_slice)
    }

    /// All that some call is known to reach.
    pub(crate) fn all(&self) -> BTreeSet<u32> {
        let all = self.calls.values().chain(self.given.values());
        all.flatten().copied().collect()
    }

    /// What is so of the module whose functions are `parts`, in the VM's order.
    pub(crate) fn of(parts: &[Part<'_>]) -> Reach {
        let mut roads = Roads::between(parts);
        for func in 0..parts.len() as u32 {
            roads.read(func);
        }
        roads.go();
        let mut reach = Reach::default();
        for site in &roads.sites {
            let held = roads.held.get(site.callee).cloned().unwrap_or_default();
            if held.many {
                continue;
            }
            let args = site.args.len();
            let takes = |func: &u32| roads.arity(*func) == args;
            let (to, functions) = match site.by_the_runtime {
                true => (&mut reach.given, held.few),
                false => (
                    &mut reach.calls,
                    held.few.into_iter().filter(takes).collect(),
                ),
            };
            if functions.is_empty() {
                continue;
            }
            // The runtime may be given more than one.
            let all = to.entry((site.func, site.pc)).or_default();
            all.extend(functions);
            all.sort_unstable();
            all.dedup();
        }
        reach
    }
}

/// A place that a function value may be in, by its number.
type Place = usize;

/// A register of a function that functions inside it have captured.
type Variable = (u32, u32);

/// The place that nothing is ever in: what an instruction leaves that makes no
/// function.
const NOWHERE: Place = 0;

/// The functions in a place.
#[derive(Debug, Clone, Default)]
struct Held {
    /// In order. Of a place that holds many, what came before that was known.
    few: Vec<u32>,
    /// More than [`MOST`].
    many: bool,
}

/// What goes from a place to the next.
#[derive(Debug, Clone, Copy)]
enum Goes {
    One(u32),
    Many,
}

/// A call of what is in a place.
struct Site {
    func: u32,
    pc: u32,
    callee: Place,
    args: Vec<Place>,
    /// Where its result goes.
    result: Place,
    /// The program does not call what is there. It hands it to the runtime,
    /// which does: with the items of a list, as far as that is known.
    by_the_runtime: bool,
}

struct Roads<'f> {
    parts: &'f [Part<'f>],
    /// The function around each.
    around: Vec<Option<u32>>,
    /// The place of whatever each function's register 0 holds at any time. The
    /// other registers follow.
    registers: Vec<Place>,
    /// The place of each function's first parameter. The others follow.
    parameters: Vec<Place>,
    /// The places of what the functions return, in their order.
    results: Place,
    /// The places that hold one function each, from the beginning.
    made: Place,
    /// The items of every list, and what is in a map under a key that the code
    /// does not say.
    items: Place,
    /// What is in some map under some name.
    any_name: Place,
    /// Whatever comes out of a list or a map: of either.
    out_of_one: Place,
    names: BTreeMap<&'f str, Place>,
    /// What the functions inside see of a variable that they have captured, by the
    /// function it is in and its register.
    variables: BTreeMap<Variable, Place>,
    /// The variables that a function inside writes, whenever it runs.
    written: BTreeSet<Variable>,
    held: Vec<Held>,
    /// Where what is in a place goes on to.
    to: Vec<Vec<Place>>,
    sites: Vec<Site>,
    /// The sites that call what is in a place.
    called: BTreeMap<Place, Vec<usize>>,
}

impl<'f> Roads<'f> {
    fn between(parts: &'f [Part<'f>]) -> Roads<'f> {
        let mut around = vec![None; parts.len()];
        for (func, part) in (0u32..).zip(parts) {
            for child in part.children {
                if let Some(of) = around.get_mut(*child as usize) {
                    *of = Some(func);
                }
            }
        }
        let mut next = NOWHERE + 1;
        let mut take = |n: usize| {
            next += n;
            next - n
        };
        let mut each = |n: fn(&BcFunction) -> usize| -> Vec<Place> {
            parts.iter().map(|part| take(n(part.f))).collect()
        };
        let registers = each(|f| f.reg_count as usize);
        let parameters = each(|f| usize::from(f.arity));
        let (results, made) = (take(parts.len()), take(parts.len()));
        let (items, any_name, out_of_one) = (take(1), take(1), take(1));
        let mut roads = Roads {
            parts,
            around,
            registers,
            parameters,
            results,
            made,
            items,
            any_name,
            out_of_one,
            names: BTreeMap::new(),
            variables: BTreeMap::new(),
            written: BTreeSet::new(),
            held: vec![Held::default(); next],
            to: vec![Vec::new(); next],
            sites: Vec::new(),
            called: BTreeMap::new(),
        };
        roads.road(items, out_of_one);
        roads.road(any_name, out_of_one);
        for (func, part) in (0u32..).zip(parts) {
            let code = part.code.iter().flatten();
            let writes = code.filter(|d| matches!(d.op, Op::SETUP | Op::CELLSET));
            let writes = writes.filter_map(|d| roads.captured(func, d.a));
            let writes: Vec<Variable> = writes.collect();
            roads.written.extend(writes);
        }
        roads
    }

    fn arity(&self, func: u32) -> usize {
        let part = self.parts.get(func as usize);
        part.map_or(0, |part| usize::from(part.f.arity))
    }

    fn register(&self, func: u32, r: u32) -> Place {
        let first = self.registers.get(func as usize);
        first.map_or(NOWHERE, |first| first + r as usize)
    }

    fn parameter(&self, func: u32, n: usize) -> Place {
        let first = self.parameters.get(func as usize);
        let first = first.filter(|_| n < self.arity(func));
        first.map_or(NOWHERE, |first| first + n)
    }

    /// The variable that function `func` has captured as its upvalue `up`: a
    /// register of a function around it.
    fn captured(&self, func: u32, up: u32) -> Option<Variable> {
        let (mut func, mut up) = (func, up);
        loop {
            let of = self.parts.get(func as usize)?.f;
            let desc = of.upvalues.get(up as usize)?;
            let around = self.around.get(func as usize).copied().flatten()?;
            match desc.kind {
                UpvalKind::ParentLocal => return Some((around, desc.index.into())),
                UpvalKind::ParentUpvalue => (func, up) = (around, desc.index.into()),
            }
        }
    }

    /// What the functions inside see of a variable.
    fn variable(&mut self, of: Variable) -> Place {
        if let Some(place) = self.variables.get(&of) {
            return *place;
        }
        let place = self.from(&[]);
        self.variables.insert(of, place);
        place
    }

    /// What is in a map under `name`.
    fn name(&mut self, name: &'f str) -> Place {
        if let Some(place) = self.names.get(name) {
            return *place;
        }
        let place = self.from(&[]);
        self.names.insert(name, place);
        self.road(place, self.any_name);
        place
    }

    /// A place that has what is in each of these.
    fn from(&mut self, places: &[Place]) -> Place {
        let place = self.held.len();
        self.held.push(Held::default());
        self.to.push(Vec::new());
        for from in places {
            self.road(*from, place);
        }
        place
    }

    /// What is in `from` goes on to `to`.
    fn road(&mut self, from: Place, to: Place) {
        if from == NOWHERE || to == NOWHERE || from == to {
            return;
        }
        if let Some(roads) = self.to.get_mut(from) {
            roads.push(to);
        }
    }

    fn site(&mut self, site: Site) {
        if site.callee == NOWHERE {
            return;
        }
        let at = self.sites.len();
        self.called.entry(site.callee).or_default().push(at);
        self.sites.push(site);
    }

    /// The roads of one function's code.
    fn read(&mut self, func: u32) {
        let Some(part) = self.parts.get(func as usize).copied() else {
            return;
        };
        let f = part.f;
        let own = self.register(func, 0);
        for n in 0..self.arity(func) {
            self.road(self.parameter(func, n), own + n);
        }
        let elsewhere = (func, 0)..=(func, u32::MAX);
        let elsewhere = self.written.range(elsewhere).map(|(_, r)| *r);
        let elsewhere: BTreeSet<u32> = elsewhere.collect();
        let mut ways = Ways::of(part);
        // What each register holds that was written since the block began, and the
        // text it holds.
        let mut now: BTreeMap<u32, Place> = BTreeMap::new();
        let mut texts: BTreeMap<u32, &'f str> = BTreeMap::new();
        // The registers that a function made so far has captured. Before that
        // they held other things, which it never sees.
        let mut shared: BTreeSet<u32> = BTreeSet::new();
        let mut block = 0;
        for d in part.code.iter().flatten().take_while(|d| d.pc < part.end) {
            if ways.come_from.contains_key(&d.pc) {
                ways.ends.insert(block, std::mem::take(&mut now));
                texts.clear();
                block = d.pc;
            }
            // What it reads that the block has not written lies where the ways to
            // the block come together.
            for r in typed::reads(d, f) {
                if elsewhere.contains(&r) {
                    now.insert(r, own + r as usize);
                } else if let Entry::Vacant(free) = now.entry(r) {
                    free.insert(self.at_the_start_of(block, r, &mut ways));
                }
            }
            let read = |r: u32| now.get(&r).copied().unwrap_or(NOWHERE);
            let operand = |o: &Operand| match o {
                Operand::Reg(r) => read(u32::from(*r)),
                Operand::Const(_) => NOWHERE,
            };
            let window = |from: u32, n: u32| (from..from.saturating_add(n)).map(read).collect();
            let text = |r: u32| texts.get(&r).copied();
            // Where the value is that the instruction leaves in its `A`.
            let mut gives = NOWHERE;
            match d.op {
                Op::MOV => gives = read(d.b_u),
                // Where it jumps it writes nothing.
                Op::TESTSET => {
                    let (from, had) = (read(d.b_u), now.get(&d.a).copied());
                    let had = match had {
                        Some(had) => had,
                        None => self.at_the_start_of(block, d.a, &mut ways),
                    };
                    gives = self.from(&[from, had]);
                }
                // The value stays, in a variable of its own.
                Op::CELLNEW => gives = read(d.a),
                Op::GETUP | Op::CELLGET => {
                    if let Some(of) = self.captured(func, d.b_u) {
                        gives = self.variable(of);
                    }
                }
                Op::SETUP | Op::CELLSET => {
                    let from = read(d.b_u);
                    if let Some(of) = self.captured(func, d.a) {
                        let seen = self.variable(of);
                        self.road(from, seen);
                        self.road(from, self.register(of.0, of.1));
                    }
                }
                Op::CLOSURE => {
                    let child = part.children.get(d.b_u as usize).copied();
                    let inside = child.and_then(|child| self.parts.get(child as usize));
                    let upvalues = inside.into_iter().flat_map(|inside| &inside.f.upvalues);
                    let captured = upvalues.filter(|up| up.kind == UpvalKind::ParentLocal);
                    let captured = captured.map(|up| u32::from(up.index));
                    let captured: Vec<(u32, Place)> = captured.map(|r| (r, read(r))).collect();
                    for (r, from) in captured {
                        let seen = self.variable((func, r));
                        self.road(from, seen);
                        shared.insert(r);
                    }
                    gives = child.map_or(NOWHERE, |child| self.made + child as usize);
                }
                Op::GETFIELD => {
                    if let Some(Constant::Str(name)) = f.constants.get(d.c as usize) {
                        gives = self.name(name);
                    }
                }
                Op::SETFIELD => {
                    let from = read(d.c);
                    if let Some(Constant::Str(name)) = f.constants.get(d.b_u as usize) {
                        let to = self.name(name);
                        self.road(from, to);
                    }
                }
                Op::GETINDEX => {
                    gives = match text(d.c) {
                        Some(name) => self.name(name),
                        None => self.out_of_one,
                    }
                }
                Op::SETINDEX | Op::INSERTMAP => {
                    let from = read(d.c);
                    let to = text(d.b_u).map_or(self.items, |name| self.name(name));
                    self.road(from, to);
                }
                Op::APPENDLIST => {
                    let from = read(d.b_u);
                    self.road(from, self.items);
                }
                Op::LISTOF => {
                    let each: Vec<Place> = typed::operands(d, f).iter().map(operand).collect();
                    each.iter().for_each(|from| self.road(*from, self.items));
                }
                Op::MAPOF => {
                    let (pairs, _) = typed::operands(d, f).as_chunks::<2>();
                    let of = |pair: &[Operand; 2]| match pair {
                        [Operand::Const(k), value] => {
                            let Some(Constant::Str(name)) = f.constants.get(usize::from(*k)) else {
                                return None;
                            };
                            Some((name.as_str(), operand(value)))
                        }
                        _ => None,
                    };
                    let pairs: Vec<(&'f str, Place)> = pairs.iter().filter_map(of).collect();
                    for (name, from) in pairs {
                        let to = self.name(name);
                        self.road(from, to);
                    }
                }
                Op::RET => {
                    let from = read(d.a);
                    self.road(from, self.results + func as usize);
                }
                Op::CALLF => {
                    let args: Vec<Place> = window(d.a + 1, d.b_u);
                    if let Some(callee) = f.callees.get(d.c as usize) {
                        self.hand_over(&args, *callee);
                        gives = self.results + *callee as usize;
                    }
                }
                Op::CALL | Op::TAILCALL => {
                    let (callee, args) = (read(d.a), window(d.a + 1, d.b_u));
                    let result = match d.op {
                        Op::TAILCALL => self.results + func as usize,
                        _ => self.from(&[]),
                    };
                    gives = result;
                    self.site(Site {
                        func,
                        pc: d.pc,
                        callee,
                        args,
                        result,
                        by_the_runtime: false,
                    });
                }
                Op::CALLM | Op::CALLM_L if methods::call_of(f, d).is_some() => {
                    let name = match f.constants.get(d.b_u as usize) {
                        Some(Constant::Str(name)) => name.as_str(),
                        _ => "",
                    };
                    let (_, args) = methods::call_of(f, d).unwrap_or_default();
                    let args = args.iter().map(operand).collect();
                    let result = self.from(&[]);
                    gives = result;
                    let callee = self.name(name);
                    self.site(Site {
                        func,
                        pc: d.pc,
                        callee,
                        args,
                        result,
                        by_the_runtime: false,
                    });
                }
                // The runtime's own. What it is given it may keep in a list or a
                // map, and what it gives may come out of one.
                Op::CALLM | Op::CALLB | Op::CALLM_L | Op::CALLB_L => {
                    let args: Vec<Place> = match d.op {
                        Op::CALLM | Op::CALLB => window(d.a + 1, d.c),
                        _ => typed::operands(d, f).iter().map(operand).collect(),
                    };
                    let calls = body::calls_back(f, d);
                    for from in args {
                        match calls {
                            true => self.site(Site {
                                func,
                                pc: d.pc,
                                callee: from,
                                args: Vec::new(),
                                result: self.items,
                                by_the_runtime: true,
                            }),
                            false => self.road(from, self.items),
                        }
                    }
                    gives = self.out_of_one;
                }
                _ => {}
            }
            // What it leaves goes to the register for whoever reads that after
            // the code came together.
            for (r, _) in typed::writes(d).regs {
                let place = match d.op {
                    Op::ITERNEXT if r == d.a + 3 => self.items,
                    _ if r == d.a => gives,
                    _ => NOWHERE,
                };
                self.road(place, own + r as usize);
                if shared.contains(&r) {
                    let seen = self.variable((func, r));
                    self.road(place, seen);
                }
                now.insert(r, place);
                texts.remove(&r);
            }
            if let (Op::LOADK, Some(Constant::Str(name))) = (d.op, f.constants.get(d.b_u as usize))
            {
                texts.insert(d.a, name);
            }
        }
        ways.ends.insert(block, now);
        self.lead_together(func, &mut ways);
    }

    /// What register `r` holds where `block` begins.
    fn at_the_start_of(&mut self, block: u32, r: u32, ways: &mut Ways) -> Place {
        if let Some(place) = ways.starts.get(&(block, r)) {
            return *place;
        }
        let place = self.from(&[]);
        ways.starts.insert((block, r), place);
        ways.left.push((block, r));
        place
    }

    /// The roads to where the ways of a function's code come together, from what
    /// each of them has written.
    fn lead_together(&mut self, func: u32, ways: &mut Ways) {
        while let Some((block, r)) = ways.left.pop() {
            let to = self.at_the_start_of(block, r, ways);
            let from = ways.come_from.get(&block).cloned().unwrap_or_default();
            if block == 0 {
                let parameter = self.parameter(func, r as usize);
                self.road(parameter, to);
            }
            for from in from {
                let place = match from {
                    // An error may come from anywhere in what it handles.
                    From::Anywhere => self.register(func, r),
                    From::Block(block) => {
                        let written = ways.ends.get(&block).and_then(|now| now.get(&r));
                        match written.copied() {
                            Some(place) => place,
                            None => self.at_the_start_of(block, r, ways),
                        }
                    }
                };
                self.road(place, to);
            }
        }
    }

    fn hand_over(&mut self, args: &[Place], func: u32) {
        for (n, from) in args.iter().enumerate() {
            self.road(*from, self.parameter(func, n));
        }
    }

    /// Let every function go where the roads lead.
    fn go(&mut self) {
        let each = (0..self.parts.len() as u32).rev();
        let mut on_their_way: Vec<(Place, Goes)> = each
            .map(|func| (self.made + func as usize, Goes::One(func)))
            .collect();
        while let Some((place, goes)) = on_their_way.pop() {
            let Some(goes) = self.arrives(place, goes) else {
                continue;
            };
            let on = self.to.get(place).into_iter().flatten();
            on_their_way.extend(on.map(|to| (*to, goes)));
            // Whom a call reaches is known only now, and so is where its
            // arguments and its result go: with what is there already.
            let Goes::One(callee) = goes else { continue };
            for at in self.called.get(&place).cloned().unwrap_or_default() {
                for (from, to) in self.roads_of(at, callee) {
                    self.road(from, to);
                    let held = self.held.get(from);
                    let few = held.into_iter().flat_map(|held| &held.few);
                    on_their_way.extend(few.map(|func| (to, Goes::One(*func))));
                    if held.is_some_and(|held| held.many) {
                        on_their_way.push((to, Goes::Many));
                    }
                }
            }
        }
    }

    /// The roads that there are because the call number `at` reaches `callee`.
    fn roads_of(&self, at: usize, callee: u32) -> Vec<(Place, Place)> {
        let Some(site) = self.sites.get(at) else {
            return Vec::new();
        };
        let takes = self.arity(callee);
        let mut roads: Vec<(Place, Place)> = Vec::new();
        let params = (0..takes).map(|n| self.parameter(callee, n));
        match site.by_the_runtime {
            true => roads.extend(params.map(|to| (self.items, to))),
            // Any other number of arguments is an error.
            false if takes != site.args.len() => return roads,
            false => roads.extend(site.args.iter().copied().zip(params)),
        }
        roads.push((self.results + callee as usize, site.result));
        roads
    }

    /// What is new in `place` when this arrives there.
    fn arrives(&mut self, place: Place, goes: Goes) -> Option<Goes> {
        let held = self.held.get_mut(place).filter(|held| !held.many)?;
        if let Goes::One(func) = goes {
            let at = held.few.binary_search(&func).err()?;
            if held.few.len() < MOST {
                held.few.insert(at, func);
                return Some(goes);
            }
        }
        held.many = true;
        Some(Goes::Many)
    }
}

/// Where a way to a block comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum From {
    /// The end of the block that begins at this pc.
    Block(u32),
    /// Somewhere inside a `try`.
    Anywhere,
}

/// The ways through a function's code, and what the registers hold on them.
#[derive(Default)]
struct Ways {
    /// The blocks by the pc each begins at, with where they are come to from.
    come_from: BTreeMap<u32, Vec<From>>,
    /// What each block has read or written by its end.
    ends: BTreeMap<u32, BTreeMap<u32, Place>>,
    /// What a register holds where a block begins, for those that are read there
    /// or after it.
    starts: BTreeMap<(u32, u32), Place>,
    /// The ones of those that no road leads to yet.
    left: Vec<(u32, u32)>,
}

impl Ways {
    fn of(part: Part<'_>) -> Ways {
        let handlers: Vec<HandlerFlow> = part.f.handlers.iter().map(HandlerFlow::of).collect();
        let code = part.code.iter().flatten();
        let code = code.map(|d| (d.pc, d.pc + d.width, flow::successors(d, &handlers)));
        let code: Vec<(u32, u32, Vec<u32>)> = code.collect();
        // A block begins at the top, where a jump goes and behind one, and where an
        // error is handled.
        let mut come_from: BTreeMap<u32, Vec<From>> = BTreeMap::from([(0, Vec::new())]);
        for (_, next, to) in code.iter().filter(|(_, next, to)| to[..] != [*next]) {
            for pc in to.iter().chain([next]) {
                come_from.entry(*pc).or_default();
            }
        }
        for h in &handlers {
            let entries = [h.handler_pc, h.finally_pc];
            for pc in entries.into_iter().filter(|pc| *pc != RESERVED_U32) {
                come_from.entry(pc).or_default().push(From::Anywhere);
            }
        }
        let mut block = 0;
        for (pc, _, to) in &code {
            if come_from.contains_key(pc) {
                block = *pc;
            }
            for to in to {
                if let Some(ways) = come_from.get_mut(to) {
                    ways.push(From::Block(block));
                }
            }
        }
        Ways {
            come_from,
            ..Ways::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::often::Often;
    use cigscript::cig_bytecode::instr::decode_table;

    /// Every call of a value that `src` makes, in the order of the code and the
    /// top level's first: the function it is in, and what it may reach.
    fn reached(src: &str) -> Vec<(String, Vec<String>)> {
        calls(src, |of, func, f, d| {
            let is_one = d.op == Op::CALL || methods::call_of(f, d).is_some();
            is_one.then(|| of.reach.at(func, d.pc).to_vec())
        })
    }

    /// The calls of `src` that `of` says something about, with the names.
    fn calls(
        src: &str,
        of: impl Fn(&Often, u32, &BcFunction, &DecodedInstr) -> Option<Vec<u32>>,
    ) -> Vec<(String, Vec<String>)> {
        let ast = cigscript::syntax::parse(src).expect("parses");
        let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let often = Often::guessed(&functions);
        let name = |func: u32| functions[func as usize].name.clone();
        let mut out = Vec::new();
        for (func, f) in (0u32..).zip(&functions) {
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            for d in code.iter().flatten() {
                if let Some(to) = of(&often, func, f, d) {
                    out.push((name(func), to.into_iter().map(name).collect()));
                }
            }
        }
        out
    }

    /// Of three functions that take one argument and one that takes two.
    const FOUR: &str = "pull one(x) { snuff x }\npull other(x) { snuff x }\npull third(x) { snuff x }\npull both(x, y) { snuff x }\n";

    /// What the calls in `code` reach, which has [`FOUR`] in front of it.
    fn of_four(code: &str) -> Vec<Vec<String>> {
        let all = reached(&format!("{FOUR}{code}"));
        all.into_iter().map(|(_, to)| to).collect()
    }

    #[test]
    fn a_function_that_is_declared_further_down() {
        // A function that has captured something is called through a value, and
        // one that captures such a function has.
        let of = reached("roll seen = 0\npull even(n) {\n  if n == 0 { snuff true }\n  snuff odd(n - 1) or zero(n)\n}\npull odd(n) {\n  seen += 1\n  if n == 0 { snuff false }\n  snuff even(n - 1)\n}\npull zero(n) {\n  seen += 1\n  snuff n == 0\n}\neven(4)\n");
        let call = |of: &str, to: &str| (of.to_string(), vec![to.to_string()]);
        // The first is the top level's, which has no name. The two that the other
        // needs are made before it.
        let expected = [
            call("", "even"),
            call("odd", "even"),
            call("even", "odd"),
            call("even", "zero"),
        ];
        assert_eq!(of, expected);
    }

    #[test]
    fn a_captured_variable_is_not_what_its_register_held_before() {
        // The register that `kept` gets had `other` in it, for the length of a
        // call.
        let code = "type_of(other)\nstick a = 1\nstick kept = one\npull call() { snuff kept(a) }\ncall()\n";
        assert_eq!(of_four(code), [["call"], ["one"]]);
    }

    #[test]
    fn an_argument_and_a_result() {
        let each =
            "pull each(xs, f) {\n  for x in xs { f(x) }\n}\neach([1], one)\neach([1], other)\n";
        assert_eq!(of_four(each), [["one", "other"]]);
        let through =
            "pull twice(f, x) { snuff f(f(x)) }\npull on(g, x) { snuff twice(g, x) }\non(one, 1)\n";
        assert_eq!(of_four(through), [["one"], ["one"]]);
        let result = "pull pick() { snuff one }\nstick f = pick()\nf(1)\n";
        assert_eq!(of_four(result), [["pick"], ["one"]]);
        // The call that finds a function is itself of one that came from a call.
        let made = "pull make(g) { snuff pack(x) => g(x) }\nmake(other)(3)\n";
        assert_eq!(of_four(made), [[""], ["other"]]);
        // One with another number of arguments is an error, and no call.
        assert_eq!(
            of_four("pull call(f) { snuff f(1) }\ncall(one)\ncall(both)\n"),
            [["one"]]
        );
    }

    #[test]
    fn a_map_and_a_list() {
        // Every map is one map, each name is a place.
        let maps = "stick o = { go: one, run: both }\nroll p = { a: 1 }\np.go = other\np[\"stay\"] = third\no.go(1)\no.run(1, 2)\no.stay(1)\no.gone(1)\n";
        assert_eq!(
            of_four(maps),
            [vec!["one", "other"], vec!["both"], vec!["third"], vec![]]
        );
        // A field that is read first.
        let read = "stick o = { go: one }\nstick f = o.go\nf(1)\no[\"go\"](1)\n";
        assert_eq!(of_four(read), [["one"], ["one"]]);
        let lists = "roll fs = [one]\nfs.push(other)\nfs[0](1)\nfor f in fs { f(1) }\n";
        assert_eq!(of_four(lists), [["one", "other"], ["one", "other"]]);
        // By a name that the code does not say.
        let table = "stick by_name = { a: one, b: other, c: both }\npull call(name) { snuff by_name[name](1) }\ncall(\"a\")\n";
        assert_eq!(of_four(table), [vec!["call"], vec!["one", "other"]]);
        // What is called with a function calls it.
        let within = "stick o = { go: pack(f, x) => f(x) }\no.go(third, 1)\n";
        assert_eq!(of_four(within), [[""], ["third"]]);
    }

    #[test]
    fn a_variable_that_is_written_again() {
        let one_by_one = "roll f = one\nf(1)\nf = other\nf(1)\n";
        assert_eq!(of_four(one_by_one), [["one"], ["other"]]);
        let either = "roll f = one\nif len(\"a\") > 0 { f = other }\nf(1)\n";
        assert_eq!(of_four(either), [["one", "other"]]);
        let around = "roll f = one\nfor i in 0..2 {\n  f(1)\n  f = third\n}\n";
        assert_eq!(of_four(around), [["one", "third"]]);
        // One that a function inside writes, whenever that runs; and one that is
        // written when a function inside has it already.
        let inside = "roll f = one\npull swap() { f = other }\nf(1)\nswap()\nf(1)\n";
        let either = vec!["one", "other"];
        assert_eq!(of_four(inside), [either.clone(), vec!["swap"], either]);
        let outside = "roll f = one\npull call() { snuff f(1) }\ncall()\nf = third\ncall()\n";
        let to = of_four(outside);
        assert_eq!(to, [vec!["call"], vec!["call"], vec!["one", "third"]]);
        // One that is written on some ways only, where an error may come from any
        // place, and where a loop comes around.
        let caught = "roll f = one\ntry {\n  f = other\n  cough \"e\"\n} ashtray e {\n  f(1)\n}\nf = third\nf(1)\n";
        assert_eq!(of_four(caught).pop(), Some(vec!["third".to_string()]));
        assert!(of_four(caught)[0].contains(&"other".to_string()));
        let chosen = "stick f = null or one\nf(1)\nstick g = one and other\ng(1)\n";
        assert_eq!(of_four(chosen), [vec!["one"], vec!["one", "other"]]);
    }

    #[test]
    fn what_the_runtime_calls() {
        let given = |code: &str| -> Vec<Vec<String>> {
            let all = calls(&format!("{FOUR}{code}"), |of, func, _, d| {
                Some(of.reach.given(func, d.pc).to_vec()).filter(|to| !to.is_empty())
            });
            all.into_iter().map(|(_, to)| to).collect()
        };
        let src = "[1].map(one)\n[1].reduce(both, 0)\npull all_of(xs, f) { snuff xs.map(f) }\nall_of([1], other)\nall_of([1], third)\n";
        assert_eq!(
            given(src),
            [vec!["one"], vec!["both"], vec!["other", "third"]]
        );
        let two = "[1].reduce(both, one)\n";
        assert_eq!(given(two), [["one", "both"]]);
        // It calls it with what is in the list, and the results are in one.
        let items = "[one].map(pack(f) => f(1))\n[1].map(pack(x) => other)[0](1)\n";
        assert_eq!(of_four(items), [["one", "other"], ["one", "other"]]);
        // Such a method is no call of a map's function.
        assert!(reached("[1].map(pack(x) => x)\n").is_empty());
    }

    #[test]
    fn nothing_is_said_where_nothing_is_known() {
        // A parameter that nobody gives a function, and a name that only the
        // module's own functions have: they are given to whoever imports it.
        let nobody = "pull call(o, f) {\n  o.one(1)\n  f(1)\n}\ncall({ a: 1 }, 2)\n";
        assert_eq!(of_four(nobody), [Vec::<String>::new(), vec![]]);
        // More than a place holds.
        let few = |n: usize| {
            let each = (0..n).map(|i| format!("pull f{i}(x) {{ snuff x }}\neach([1], f{i})\n"));
            let all: String = each.collect();
            reached(&format!(
                "pull each(xs, f) {{\n  for x in xs {{ f(x) }}\n}}\n{all}"
            ))
        };
        assert_eq!(few(MOST)[0].1.len(), MOST);
        assert!(few(MOST + 1)[0].1.is_empty());
    }
}
