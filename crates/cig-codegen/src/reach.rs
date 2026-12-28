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
//! **What kinds of value a place may hold** goes the same roads ([`Kinds`]): from
//! constants, literals, arithmetic and what the runtime's functions give. A sum
//! of two ints is an int, and what is read from a field is what somebody put in
//! one of that name.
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
use crate::numbers::{self, Number};
use crate::types::{self as typed, Ty};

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

/// Kinds of value, a bit for each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Kinds(u16);

impl Kinds {
    pub(crate) const NULL: Kinds = Kinds(1);
    pub(crate) const BOOL: Kinds = Kinds(1 << 1);
    pub(crate) const INT: Kinds = Kinds(1 << 2);
    pub(crate) const FLOAT: Kinds = Kinds(1 << 3);
    pub(crate) const TEXT: Kinds = Kinds(1 << 4);
    pub(crate) const LIST: Kinds = Kinds(1 << 5);
    pub(crate) const MAP: Kinds = Kinds(1 << 6);
    pub(crate) const FUNCTION: Kinds = Kinds(1 << 7);
    /// Nobody knows: one of these or something else.
    pub(crate) const ANY: Kinds = Kinds(u16::MAX);
    /// What [`Kinds::ANY`] alone may be.
    const ELSE: Kinds = Kinds(1 << 15);
    const NUMBER: Kinds = Kinds::INT.or(Kinds::FLOAT);
    /// The ones that have a place of their own, for what is known to be one.
    const EACH: [Kinds; 9] = [
        Kinds::NULL,
        Kinds::BOOL,
        Kinds::INT,
        Kinds::FLOAT,
        Kinds::TEXT,
        Kinds::LIST,
        Kinds::MAP,
        Kinds::NUMBER,
        Kinds::ANY,
    ];

    pub(crate) const fn or(self, other: Kinds) -> Kinds {
        Kinds(self.0 | other.0)
    }

    pub(crate) fn without(self, other: Kinds) -> Kinds {
        Kinds(self.0 & !other.0)
    }

    pub(crate) fn both(self, other: Kinds) -> Kinds {
        Kinds(self.0 & other.0)
    }

    pub(crate) fn may_be(self, kind: Kinds) -> bool {
        self.0 & kind.0 != 0
    }

    fn is_none(self) -> bool {
        self.0 == 0
    }
}

/// The functions that each call through a value may reach, and the kinds of what
/// the instructions leave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Reach {
    /// The program's own calls, by the function they are in and their pc.
    calls: BTreeMap<(u32, u32), Vec<u32>>,
    /// The calls of a builtin or a method that calls what it is given
    /// (`xs.map(f)`).
    given: BTreeMap<(u32, u32), Vec<u32>>,
    /// The kinds of what an instruction leaves in its first register (of what a
    /// loop takes from a list or a map, in the one for that).
    leaves: BTreeMap<(u32, u32), Kinds>,
    /// The kinds of each function's parameters.
    parameters: Vec<Vec<Kinds>>,
    /// The kinds of what a register holds where a block begins, by function, pc
    /// and register: of the ones that are read from there on.
    starts: BTreeMap<(u32, u32, u32), Kinds>,
    /// The kinds of what is stored under a name.
    names: BTreeMap<String, Kinds>,
    /// The captured variables, by the function that has captured one and its
    /// number there: the kinds of what each holds, and whether it is shared with
    /// the function it is in.
    ups: BTreeMap<(u32, u32), (Kinds, bool)>,
    /// The kinds of what each function returns.
    results: Vec<Kinds>,
}

impl Reach {
    /// The kinds of what the variable holds that `func` has captured as `up`.
    #[allow(dead_code)]
    pub(crate) fn up(&self, func: u32, up: u32) -> Kinds {
        self.ups
            .get(&(func, up))
            .map_or(Kinds::ANY, |(kinds, _)| *kinds)
    }

    /// The kinds of what `func` returns.
    #[allow(dead_code)]
    pub(crate) fn result(&self, func: u32) -> Kinds {
        self.results
            .get(func as usize)
            .copied()
            .unwrap_or(Kinds::ANY)
    }

    /// Whether somebody else may write it: it lies in a place of its own then, and
    /// else in the closure, for good.
    #[allow(dead_code)]
    pub(crate) fn is_shared(&self, func: u32, up: u32) -> bool {
        self.ups.get(&(func, up)).is_none_or(|(_, shared)| *shared)
    }

    /// The kinds of what the instruction at `pc` of `func` leaves. None at all
    /// where nobody is seen to put anything there.
    #[allow(dead_code)]
    pub(crate) fn leaves(&self, func: u32, pc: u32) -> Kinds {
        self.leaves.get(&(func, pc)).copied().unwrap_or_default()
    }

    /// The kinds of what function `func` is called with in its parameter `n`.
    #[allow(dead_code)]
    pub(crate) fn parameter(&self, func: u32, n: u32) -> Kinds {
        let of = self.parameters.get(func as usize);
        of.and_then(|of| of.get(n as usize))
            .copied()
            .unwrap_or_default()
    }

    /// The kinds of what register `r` of `func` holds where the block at `pc`
    /// begins. None at all for one that is not read from there on.
    #[allow(dead_code)]
    pub(crate) fn starts(&self, func: u32, pc: u32, r: u32) -> Kinds {
        let at = (func, pc, r);
        self.starts.get(&at).copied().unwrap_or_default()
    }

    /// The kinds of what is stored under `name` in a map.
    #[allow(dead_code)]
    pub(crate) fn name(&self, name: &str) -> Kinds {
        self.names.get(name).copied().unwrap_or_default()
    }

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
        let kinds = |place: Place| roads.held.get(place).map_or(Kinds::default(), |h| h.kinds);
        let leaves = roads.leaves.iter().map(|(at, place)| (*at, kinds(*place)));
        reach.leaves = leaves.filter(|(_, kinds)| !kinds.is_none()).collect();
        let starts = roads.starts.iter().map(|(at, place)| (*at, kinds(*place)));
        reach.starts = starts.filter(|(_, kinds)| !kinds.is_none()).collect();
        for (func, part) in (0u32..).zip(parts) {
            for up in 0..part.f.upvalues.len() as u32 {
                let Some(of) = roads.captured(func, up) else {
                    continue;
                };
                let place = roads.variables.get(&of).copied().unwrap_or(NOWHERE);
                let shared = roads.shared.contains(&of);
                reach.ups.insert((func, up), (kinds(place), shared));
            }
        }
        let results = (0..parts.len()).map(|func| kinds(roads.results + func));
        reach.results = results.collect();
        let names = roads.names.iter();
        reach.names = names
            .map(|(name, place)| (name.to_string(), kinds(*place)))
            .collect();
        for func in 0..parts.len() as u32 {
            let each = (0..roads.arity(func)).map(|n| kinds(roads.parameter(func, n)));
            reach.parameters.push(each.collect());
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
    /// The kinds of all that may be there.
    kinds: Kinds,
}

/// What goes from a place to the next.
#[derive(Debug, Clone, Copy)]
enum Goes {
    One(u32),
    Many,
    Kinds(Kinds),
}

/// What an instruction works out from other values, as far as the kinds go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    /// `x + y`, which joins texts and lists as well.
    Add,
    /// Any arithmetic that is an int of two ints.
    Reckon,
    /// Of two ints it is either, by which they are.
    Divide,
    /// A number as it is, with another sign or not.
    Same,
    /// An int of ints, and a float where one of them is.
    All,
    /// One of them.
    Either,
}

impl Does {
    /// The kinds of what comes out where these go in.
    fn gives(self, of: &[Kinds]) -> Kinds {
        let numbers = |of: &[Kinds]| {
            let ints = of.iter().all(|k| k.may_be(Kinds::INT));
            let all = of.iter().all(|k| k.may_be(Kinds::NUMBER));
            let floats = all && of.iter().any(|k| k.may_be(Kinds::FLOAT));
            let int = if ints { Kinds::INT } else { Kinds::default() };
            let float = if floats {
                Kinds::FLOAT
            } else {
                Kinds::default()
            };
            int.or(float)
        };
        if of.contains(&Kinds::ANY) {
            return match self {
                Does::Reckon | Does::Divide | Does::Same | Does::All => Kinds::NUMBER,
                _ => Kinds::ANY,
            };
        }
        let joined = Kinds::TEXT.or(Kinds::LIST);
        match self {
            Does::Add => {
                let joined = of.iter().fold(joined, |all, k| all.both(*k));
                numbers(of).or(joined)
            }
            Does::Reckon | Does::Same | Does::All => numbers(of),
            Does::Divide => match numbers(of).is_none() {
                true => Kinds::default(),
                false => Kinds::NUMBER,
            },
            Does::Either => of.iter().fold(Kinds::default(), |all, k| all.or(*k)),
        }
    }
}

/// A value that is worked out from others.
struct Worked {
    does: Does,
    of: Vec<Place>,
    gives: Place,
}

/// A road that is there once a place holds a value of a kind: an item comes out of
/// a list, and a letter out of a text.
struct Where {
    is: Kinds,
    from: Place,
    to: Place,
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
    /// The places that hold a value of one kind each, in the order of
    /// [`Kinds::EACH`].
    kinds: Place,
    worked: Vec<Worked>,
    /// Those that rest on what is in a place.
    rests: BTreeMap<Place, Vec<usize>>,
    /// The roads that hang on the kind of what is in a place.
    hangs: BTreeMap<Place, Vec<Where>>,
    /// What each instruction leaves.
    leaves: BTreeMap<(u32, u32), Place>,
    /// What each register holds where a block begins.
    starts: BTreeMap<(u32, u32, u32), Place>,
    /// The variables that lie in a place of their own.
    shared: BTreeSet<Variable>,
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
        let kinds = take(Kinds::EACH.len());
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
            kinds,
            worked: Vec::new(),
            rests: BTreeMap::new(),
            hangs: BTreeMap::new(),
            leaves: BTreeMap::new(),
            starts: BTreeMap::new(),
            shared: BTreeSet::new(),
        };
        roads.road(items, out_of_one);
        roads.road(any_name, out_of_one);
        for (func, part) in (0u32..).zip(parts) {
            let code = part.code.iter().flatten();
            let writes = code.filter(|d| matches!(d.op, Op::SETUP | Op::CELLSET));
            let writes = writes.filter_map(|d| roads.captured(func, d.a));
            let writes: Vec<Variable> = writes.collect();
            roads.written.extend(writes);
            let code = part.code.iter().flatten();
            let own = code.filter(|d| d.op == Op::CELLNEW).map(|d| (func, d.a));
            roads.shared.extend(own);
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

    /// The place of a value of these kinds, which are one of [`Kinds::EACH`].
    fn of_kind(&self, kinds: Kinds) -> Place {
        let n = Kinds::EACH.iter().position(|k| *k == kinds);
        self.kinds + n.unwrap_or(Kinds::EACH.len() - 1)
    }

    /// A value that is worked out from those in these places.
    fn work(&mut self, does: Does, of: Vec<Place>) -> Place {
        let gives = self.from(&[]);
        for from in &of {
            self.rests.entry(*from).or_default().push(self.worked.len());
        }
        self.worked.push(Worked { does, of, gives });
        gives
    }

    /// What comes out of a list, a text or a map that is in `from`, one at a time
    /// or by a key: of a map its values, or the keys where `keys` says so.
    fn out_of(&mut self, from: Place, keys: bool) -> Place {
        let gives = self.from(&[]);
        let of_a_map = match keys {
            true => self.of_kind(Kinds::TEXT),
            false => self.out_of_one,
        };
        let each = [
            (Kinds::LIST, self.items),
            (Kinds::TEXT, self.of_kind(Kinds::TEXT)),
            (Kinds::MAP, of_a_map),
            // Of something that the program has from elsewhere nobody knows it.
            (Kinds::ELSE, self.of_kind(Kinds::ANY)),
        ];
        let hangs = self.hangs.entry(from).or_default();
        hangs.extend(each.map(|(is, from)| Where {
            is,
            from,
            to: gives,
        }));
        gives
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
        // What each `for` takes from what it goes over, by its first register.
        let mut turns: BTreeMap<u32, Place> = BTreeMap::new();
        let anything = self.of_kind(Kinds::ANY);
        let konst: Vec<Place> = f
            .constants
            .iter()
            .map(|k| self.of_kind(kind_of(k)))
            .collect();
        let konst = |k: u32| konst.get(k as usize).copied().unwrap_or(anything);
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
                Operand::Const(k) => konst(u32::from(*k)),
            };
            let window = |from: u32, n: u32| (from..from.saturating_add(n)).map(read).collect();
            let text = |r: u32| texts.get(&r).copied();
            // Where the value is that the instruction leaves in its `A`.
            let mut gives = anything;
            match d.op {
                Op::MOV => gives = read(d.b_u),
                Op::LOADK => gives = konst(d.b_u),
                Op::LOADNULL => gives = self.of_kind(Kinds::NULL),
                Op::LOADINT => gives = self.of_kind(Kinds::INT),
                Op::LOADBOOL | Op::EQ | Op::LT | Op::LE | Op::NOT | Op::EQK | Op::LTK | Op::LEK => {
                    gives = self.of_kind(Kinds::BOOL)
                }
                Op::NEWLIST => gives = self.of_kind(Kinds::LIST),
                Op::NEWMAP => gives = self.of_kind(Kinds::MAP),
                Op::INTERP | Op::INTERP_L => gives = self.of_kind(Kinds::TEXT),
                Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD | Op::POW => {
                    let of = vec![read(d.b_u), read(d.c)];
                    gives = self.work(arithmetic(d.op), of);
                }
                Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK | Op::POWK => {
                    let of = vec![read(d.b_u), konst(d.c)];
                    gives = self.work(arithmetic(d.op), of);
                }
                Op::NEG => {
                    let of = vec![read(d.b_u)];
                    gives = self.work(Does::Same, of);
                }
                Op::ITERPREP => {
                    let from = read(d.a);
                    let item = self.out_of(from, true);
                    turns.insert(d.a, item);
                }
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
                    let of = read(d.b_u);
                    gives = match text(d.c) {
                        Some(name) => self.name(name),
                        None => self.out_of(of, false),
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
                    gives = self.of_kind(Kinds::LIST);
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
                    gives = self.of_kind(Kinds::MAP);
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
                    let mut of: Vec<Place> = match d.op {
                        Op::CALLM => window(d.a, d.c + 1),
                        Op::CALLB => window(d.a + 1, d.c),
                        _ => typed::operands(d, f).iter().map(operand).collect(),
                    };
                    let name = named(f, d);
                    let is_method = matches!(d.op, Op::CALLM | Op::CALLM_L);
                    gives = match numbers::call_of(f, d) {
                        Some((does, _)) => self.number(does, &of),
                        None => self.library(name, &of),
                    };
                    if is_method && !of.is_empty() {
                        of.remove(0);
                    }
                    let calls = body::calls_back(f, d);
                    for from in of {
                        match calls {
                            true => self.site(Site {
                                func,
                                pc: d.pc,
                                callee: from,
                                args: Vec::new(),
                                result: self.items,
                                by_the_runtime: true,
                            }),
                            false if KEEPS.contains(&name) => self.road(from, self.items),
                            // Any other may keep a function.
                            false => self.hangs.entry(from).or_default().push(Where {
                                is: Kinds::FUNCTION,
                                from,
                                to: self.items,
                            }),
                        }
                    }
                }
                _ => {}
            }
            // What it leaves goes to the register for whoever reads that after
            // the code came together.
            for (r, ty) in typed::writes(d).regs {
                let place = match (d.op, ty) {
                    (Op::ITERNEXT, _) if r == d.a + 3 => {
                        let item = turns.get(&d.a).copied().unwrap_or(anything);
                        self.leaves.insert((func, d.pc), item);
                        item
                    }
                    _ if r == d.a && d.op != Op::FORLOOP => {
                        self.leaves.insert((func, d.pc), gives);
                        gives
                    }
                    (_, Ty::Int) => self.of_kind(Kinds::INT),
                    (_, Ty::Null) => self.of_kind(Kinds::NULL),
                    _ => anything,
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
        let starts = ways.starts.iter();
        self.starts
            .extend(starts.map(|((block, r), place)| ((func, *block, *r), *place)));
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
                // Whoever starts the program may leave anything there. (A script
                // reads nothing that it hasn't written, and takes nothing.)
                if func == 0 {
                    self.road(self.of_kind(Kinds::ANY), to);
                }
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

    /// What one of the builtins on numbers gives of what is in these places.
    fn number(&mut self, does: Number, of: &[Place]) -> Place {
        match does {
            Number::Float | Number::Sqrt => self.of_kind(Kinds::FLOAT),
            Number::Int | Number::Floor | Number::Ceil | Number::Round => self.of_kind(Kinds::INT),
            Number::Abs => self.work(Does::Same, of.to_vec()),
            Number::Min | Number::Max => self.work(Does::Either, of.to_vec()),
            Number::Clamp => self.work(Does::All, of.to_vec()),
        }
    }

    /// What the runtime's function or method `name` gives, called with what is in
    /// these places: a method's receiver first.
    fn library(&mut self, name: &str, of: &[Place]) -> Place {
        let last = name.rsplit('.').next().unwrap_or(name);
        let kind = match name {
            "len" | "index_of" | "count" | "to_int" | "time.now_ms" | "time.mono_ns"
            | "fs.size" | "fs.modified_ms" => Kinds::INT,
            "to_float" => Kinds::FLOAT,
            "sum" | "inc" | "math.pow" | "math.round" => Kinds::NUMBER,
            "bool" | "contains" | "starts_with" | "ends_with" | "is_empty" | "any" | "all"
            | "has" | "fs.exists" | "fs.is_file" | "fs.is_dir" | "path.is_abs" | "text.matches"
            | "env.has" => Kinds::BOOL,
            "str" | "repr" | "type_of" | "upper" | "lower" | "trim" | "trim_start" | "trim_end"
            | "replace" | "pad_left" | "pad_right" | "join" | "json.stringify" | "fs.read_text"
            | "text.replace" | "text.template" | "path.join" | "path.base" | "path.dir"
            | "path.ext" | "path.stem" => Kinds::TEXT,
            // What these lists have in them.
            "range" | "split" | "lines" | "chars" | "keys" | "fs.read_lines" | "fs.list"
            | "fs.glob" | "text.split" | "path.parts" => {
                let item = match last {
                    "range" => Kinds::INT,
                    _ => Kinds::TEXT,
                };
                self.road(self.of_kind(item), self.items);
                Kinds::LIST
            }
            "enumerate" | "entries" | "zip" | "chunks" => {
                self.road(self.of_kind(Kinds::LIST), self.items);
                Kinds::LIST
            }
            "values" | "map" | "filter" | "sort" | "sort_by" | "unique" | "flatten" => {
                self.road(self.any_name, self.items);
                Kinds::LIST
            }
            // What it is called on, or a part of it.
            "slice" | "reverse" | "repeat" | "copy" | "merge" => {
                return of
                    .first()
                    .copied()
                    .unwrap_or_else(|| self.of_kind(Kinds::ANY));
            }
            // One of its items, or null.
            "pop" | "remove" | "first" | "last" | "min" | "max" | "get" | "reduce" => {
                let mut from = vec![self.out_of_one, self.of_kind(Kinds::NULL)];
                from.extend(of.get(2).filter(|_| name == "get"));
                return self.from(&from);
            }
            _ => return self.from(&[self.out_of_one, self.of_kind(Kinds::ANY)]),
        };
        self.of_kind(kind)
    }

    fn hand_over(&mut self, args: &[Place], func: u32) {
        for (n, from) in args.iter().enumerate() {
            self.road(*from, self.parameter(func, n));
        }
    }

    /// Let every function, and every kind, go where the roads lead.
    fn go(&mut self) {
        let mut on_their_way: Vec<(Place, Goes)> = Vec::new();
        for func in (0..self.parts.len() as u32).rev() {
            let made = self.made + func as usize;
            on_their_way.push((made, Goes::Kinds(Kinds::FUNCTION)));
            on_their_way.push((made, Goes::One(func)));
        }
        for (n, kinds) in Kinds::EACH.iter().enumerate() {
            on_their_way.push((self.kinds + n, Goes::Kinds(*kinds)));
        }
        // What the program reads and never puts there, it has from elsewhere.
        let put: BTreeSet<Place> = self.to.iter().flatten().copied().collect();
        let read = self.names.values().copied().chain([self.items]);
        let elsewhere = read.filter(|place| !put.contains(place));
        on_their_way.extend(elsewhere.map(|place| (place, Goes::Kinds(Kinds::ANY))));
        while let Some((place, goes)) = on_their_way.pop() {
            let Some(goes) = self.arrives(place, goes) else {
                continue;
            };
            let on = self.to.get(place).into_iter().flatten();
            on_their_way.extend(on.map(|to| (*to, goes)));
            match goes {
                // Whom a call reaches is known only now, and so is where its
                // arguments and its result go: with what is there already.
                Goes::One(callee) => {
                    for at in self.called.get(&place).cloned().unwrap_or_default() {
                        for (from, to) in self.roads_of(at, callee) {
                            self.road_now(from, to, &mut on_their_way);
                        }
                    }
                }
                Goes::Kinds(_) => {
                    for at in self.rests.get(&place).into_iter().flatten() {
                        let Some(worked) = self.worked.get(*at) else {
                            continue;
                        };
                        let kinds = worked.of.iter().map(|of| self.kinds_in(*of));
                        let kinds = worked.does.gives(&kinds.collect::<Vec<_>>());
                        on_their_way.push((worked.gives, Goes::Kinds(kinds)));
                    }
                    let now = self.kinds_in(place);
                    if let Some(hangs) = self.hangs.get_mut(&place) {
                        let laid = hangs.extract_if(.., |road| now.may_be(road.is));
                        for road in laid.collect::<Vec<_>>() {
                            self.road_now(road.from, road.to, &mut on_their_way);
                        }
                    }
                }
                Goes::Many => {}
            }
        }
    }

    fn kinds_in(&self, place: Place) -> Kinds {
        self.held
            .get(place)
            .map_or(Kinds::default(), |held| held.kinds)
    }

    /// A road that is laid while things are on their way: what is in `from`
    /// already goes on to `to` as well.
    fn road_now(&mut self, from: Place, to: Place, on_their_way: &mut Vec<(Place, Goes)>) {
        self.road(from, to);
        let Some(held) = self.held.get(from) else {
            return;
        };
        on_their_way.extend(held.few.iter().map(|func| (to, Goes::One(*func))));
        if held.many {
            on_their_way.push((to, Goes::Many));
        }
        if !held.kinds.is_none() {
            on_their_way.push((to, Goes::Kinds(held.kinds)));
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
        let held = self.held.get_mut(place).filter(|_| place != NOWHERE)?;
        match goes {
            Goes::Kinds(kinds) => {
                let all = held.kinds.or(kinds);
                let is_new = all != held.kinds;
                held.kinds = all;
                return is_new.then_some(goes);
            }
            _ if held.many => return None,
            Goes::One(func) => {
                let at = held.few.binary_search(&func).err()?;
                if held.few.len() < MOST {
                    held.few.insert(at, func);
                    return Some(goes);
                }
            }
            Goes::Many => {}
        }
        held.many = true;
        Some(Goes::Many)
    }
}

/// The methods and functions that put what they are given into a list or a map.
const KEEPS: [&str; 6] = ["push", "insert", "set", "extend", "merge", "get"];

/// The kind of a constant.
fn kind_of(k: &Constant) -> Kinds {
    match k {
        Constant::Int(_) => Kinds::INT,
        Constant::Float(_) => Kinds::FLOAT,
        Constant::Bool(_) => Kinds::BOOL,
        Constant::Str(_) => Kinds::TEXT,
        #[allow(unreachable_patterns)]
        _ => Kinds::ANY,
    }
}

/// What an instruction on numbers does.
fn arithmetic(op: Op) -> Does {
    match op {
        Op::ADD | Op::ADDK => Does::Add,
        Op::DIV | Op::DIVK | Op::POW | Op::POWK => Does::Divide,
        _ => Does::Reckon,
    }
}

/// The name of the runtime's function or method that `d` calls.
fn named<'f>(f: &'f BcFunction, d: &DecodedInstr) -> &'f str {
    match d.op {
        Op::CALLB | Op::CALLB_L => {
            let builtin = cigscript::stdlib::builtin_catalogue().get(d.b_u as usize);
            builtin.map_or("", |builtin| builtin.name)
        }
        _ => match f.constants.get(d.b_u as usize) {
            Some(Constant::Str(name)) => name.as_str(),
            _ => "",
        },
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

    /// The kinds of what the function `f` of `src` returns, a letter for each: null,
    /// bool, int, float, text, list, map, a function (`p`), or anything (`?`).
    fn gives(src: &str) -> String {
        let ast = cigscript::syntax::parse(src).expect("parses");
        let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let func = functions.iter().position(|f| f.name == "f").expect("an f");
        said(Often::guessed(&functions).reach.result(func as u32))
    }

    fn said(kinds: Kinds) -> String {
        if kinds == Kinds::ANY {
            return "?".to_string();
        }
        let each = [
            (Kinds::NULL, 'n'),
            (Kinds::BOOL, 'b'),
            (Kinds::INT, 'i'),
            (Kinds::FLOAT, 'f'),
            (Kinds::TEXT, 't'),
            (Kinds::LIST, 'l'),
            (Kinds::MAP, 'm'),
            (Kinds::FUNCTION, 'p'),
        ];
        let some = each.iter().filter(|(kind, _)| kinds.may_be(*kind));
        some.map(|(_, letter)| *letter).collect()
    }

    /// Each of these functions `f`, called like that, gives these kinds.
    fn each_gives(those: &[(&str, &str, &str)]) {
        for (f, calls, kinds) in those {
            let src = format!("pull f(x) {{\n  {f}\n}}\n{calls}\n");
            assert_eq!(gives(&src), *kinds, "{src}");
        }
    }

    #[test]
    fn a_sum_is_of_the_kinds_that_go_into_it() {
        each_gives(&[
            ("snuff x + 1", "f(2)", "i"),
            ("snuff x + 1", "f(2.5)", "f"),
            ("snuff x + 1", "f(2)\nf(2.5)", "if"),
            ("snuff x + x", "f(\"a\")", "t"),
            ("snuff x + x", "f([1])", "l"),
            // A text and a number make an error, and nothing else.
            ("snuff x + 1", "f(\"a\")", ""),
            ("snuff x * 2", "f(2)", "i"),
            ("snuff x / 2", "f(2)", "if"),
            ("snuff -x", "f(2.5)", "f"),
            ("snuff x < 2", "f(2)", "b"),
            ("snuff math.min(x, 2.5)", "f(1)", "if"),
            ("snuff math.floor(x)", "f(1.5)", "i"),
        ]);
    }

    #[test]
    fn a_field_has_what_anybody_put_under_its_name() {
        each_gives(&[
            ("snuff x.n", "f({n: 1})", "i"),
            // Of another map, which nobody hands to `f`.
            ("snuff x.n", "f({n: 1})\nstick other = {n: \"a\"}", "it"),
            ("snuff x.n", "stick m = {n: 1}\nm.n = null\nf(m)", "ni"),
            // Nobody puts one there, so what there is comes from elsewhere.
            ("snuff x.n", "f({m: 1})", "?"),
            ("snuff x.n", "f(json.parse(\"{}\"))", "?"),
        ]);
    }

    #[test]
    fn an_item_comes_out_of_a_list_and_a_letter_out_of_a_text() {
        each_gives(&[
            ("snuff x[0]", "f([1, 2])", "i"),
            ("snuff x[0]", "f(\"ab\")", "t"),
            // All lists are one list.
            ("snuff x[0]", "f([1])\nstick other = [\"a\"]", "it"),
            ("snuff x[0]", "stick l = [1]\nl.push(2.5)\nf(l)", "if"),
            ("snuff x[0]", "f(json.parse(\"[]\"))", "?"),
            (
                "roll last = null\n  for y in x {\n    last = y\n  }\n  snuff last",
                "f([true])",
                "nb",
            ),
            ("snuff len(x)", "f([1])", "i"),
            ("snuff \"${x}\"", "f(1)", "t"),
        ]);
    }

    #[test]
    fn a_variable_that_others_write_has_all_their_kinds() {
        // Null is what it holds until the script has come to its line.
        let src = |code: &str| format!("roll v = 1\npull f() {{\n  snuff v\n}}\n{code}\nf()\n");
        assert_eq!(gives(&src("")), "i");
        assert_eq!(gives(&src("v = \"a\"")), "it");
        assert_eq!(gives(&src("pull g() {\n  v = [1]\n}\ng()")), "nil");
    }

    #[test]
    fn what_a_call_gives_goes_to_who_called() {
        assert_eq!(
            gives("pull g(y) { snuff y }\npull f(x) { snuff g(x) }\nf(1)\n"),
            "i"
        );
        assert_eq!(
            gives("pull g(y) { snuff y }\npull f(x) { snuff g(x) }\nf(1)\ng(\"a\")\n"),
            "it"
        );
        assert_eq!(
            gives("pull f(h) { snuff h(1) }\nf(pack(x) => x + 0.5)\n"),
            "f"
        );
        // Nobody calls it.
        assert_eq!(gives("pull f(x) { snuff x }\n"), "");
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
