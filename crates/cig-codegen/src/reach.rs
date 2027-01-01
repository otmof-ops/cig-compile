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
//! a module that the program imports) and may name one that never comes.
//!
//! **A list and a map go by the place in the code that makes them.** All that one
//! literal makes are one to this, with items or fields of their own. Where maps of more
//! than [`RECORDS`] shapes come together, or lists from more than [`MOST`] places, or one is
//! from elsewhere, all lists are one list there, and all maps one map. So it often knows
//! the one literal that made what a field instruction looks into ([`Reach::record`]), or
//! several with the same keys. A map keeps the keys its literal gives it as long as nobody
//! adds one or takes one away, and then its fields lie at distances that the code can say.
//!
//! A place is what an instruction leaves in a register, what is stored under a
//! name, the items of the lists, a parameter, or what a function returns. What a
//! place holds goes on to the places that its value is copied to, until nothing
//! is new. Which parameters a call hands its arguments to hangs on whom it calls,
//! so those roads are laid as the functions arrive.
//!
//! **What kinds of value a place may hold** goes the same roads ([`Kinds`]): from
//! constants, literals, arithmetic and what the runtime's functions give. A sum
//! of two ints is an int, and what is read from a field is what somebody put there.
//!
//! A register holds one thing after another. So a read of one is of what was
//! written last on each way to it: where ways come together there is a place for
//! what the register holds there, with a road from each.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use cig_native::tagset::{Lists, TagSet};
use cig_native::value;
use cigscript::cig_bytecode::instr::DecodedInstr;
use cigscript::cig_bytecode::module::{
    Constant, Function as BcFunction, Operand, UpvalKind, RESERVED_U32,
};
use cigscript::cig_bytecode::opcode::Op;

use crate::body;
use crate::flow::{self, HandlerFlow};
use crate::guess;
use crate::marks::Left;
use crate::methods;
use crate::numbers::{self, Number};
use crate::types::{self as typed, Ty};

std::thread_local! {
    static MISLED: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// What `make` makes while the analysis is wrong about most of what it says: two of
/// three kinds are others, and most field instructions look into a map of a literal
/// that made something else. What comes of that is slower and has to do the same,
/// since nothing may rest on a guess. For the differential suite, which has profiles
/// that lie besides, and for a script's own runs (`tests/steps.rs`), which have to come
/// to rest all the same. Nothing that a user does calls it.
#[doc(hidden)]
pub fn misled<T>(seed: u64, make: impl FnOnce() -> T) -> T {
    let was = MISLED.replace(Some(seed));
    let made = make();
    MISLED.set(was);
    made
}

/// Numbers that look random, for [`misled`] (splitmix64).
struct Wrong(u64);

impl Wrong {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ z >> 31) % n as u64) as usize
    }

    fn kinds(&mut self, kinds: &mut Kinds) {
        if self.below(3) > 0 {
            let another = self.below(Kinds::EACH.len() + 1);
            *kinds = Kinds::EACH.get(another).copied().unwrap_or(Kinds::FUNCTION);
        }
    }
}

/// How many functions a place may hold before it says nothing of any, and lists from how many places.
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
    pub(crate) const NUMBER: Kinds = Kinds::INT.or(Kinds::FLOAT);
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

    /// The kinds of the values that a record has seen.
    fn of(met: TagSet) -> Kinds {
        let each = (0..value::TAG_COUNT).filter(|tag| met.has(*tag));
        each.fold(Kinds::default(), |all, tag| all.or(Kinds::with(tag)))
    }

    /// The kind of a value with this tag.
    fn with(tag: u8) -> Kinds {
        match tag {
            value::NULL => Kinds::NULL,
            value::BOOL => Kinds::BOOL,
            value::INT => Kinds::INT,
            value::FLOAT => Kinds::FLOAT,
            value::STR => Kinds::TEXT,
            value::LIST => Kinds::LIST,
            value::MAP => Kinds::MAP,
            _ => Kinds::ANY,
        }
    }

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

    pub(crate) fn is_none(self) -> bool {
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
    /// The literal that made the map which a field instruction looks into, by the
    /// function it is in and its pc: where only one can have, or several with the same
    /// keys, for all of which the first one stands.
    records: Records,
    /// For each literal that stands for others with the same keys: those.
    alike: Alike,
    /// The keys of each literal in their order, by the function it is in and its pc.
    keys: BTreeMap<(u32, u32), Vec<String>>,
    /// The instructions that put a value into a map, by the function each is in and its
    /// pc.
    puts: BTreeMap<(u32, u32), Puts>,
    /// The calls of a method by a name of the runtime's that may go to a function which a
    /// map has under it, by the function each is in and its pc: the kinds of what it's
    /// called on.
    own: BTreeMap<(u32, u32), Kinds>,
    /// The field instructions that a map may come to in which the field has no place that a body
    /// can find ([`Reach::may_have_no_place`]), by the function each is in and its pc.
    without_a_place: BTreeSet<(u32, u32)>,
    /// How the lists lie that an instruction looks into, by the function it's in and its pc.
    lies: Lies,
    /// Whether some instruction looks into lists that nobody can tell about: one that reads several
    /// kinds of them ([`Lie::Open`]), and one that no run has come to ([`Lie::Unknown`]).
    takes_any: [bool; 2],
    /// The same of the ones that it makes. (`map` does both.)
    makes: Lies,
    /// The divisions that are taken to leave something ([`Does::Part`]).
    parts: BTreeSet<(u32, u32)>,
    /// The instructions that leave a number of which nobody can say whether it's whole, and that a
    /// float of the program's own may come to.
    floats: BTreeSet<(u32, u32)>,
}

/// How lists lie, by the function and the pc of the instruction.
type Lies = BTreeMap<(u32, u32), Lie>;

/// How the items of the lists lie that an instruction looks into, or makes, as far as anybody can
/// say: as values, or as numbers or bools of one kind with nothing in front of each (cig-script's
/// decision 0056).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Lie {
    /// As values, in every list that comes there: no number and no bool is ever put into one, each had
    /// something else in it from the beginning, or a builtin gathered it ([`Roads::gathered`]).
    #[default]
    Values,
    /// All that is ever put into them is of this kind.
    One(Kinds),
    /// Mostly this kind: a quotient by a thousand or more is a float, and a whole number now and
    /// then ([`Does::Part`]). And whoever reads one reckons with it.
    Mostly(Kinds),
    /// Nobody can say, but the runs met items of this kind and no others.
    Met(Kinds),
    /// This one reads lists of several kinds, or some that come from elsewhere. So it takes all of
    /// them for lists of values and makes them that where they are none, once for each
    /// ([`cig_native::Helpers::made_plain`]). **And all that the program makes itself and that may
    /// come here are made so from the beginning,** and are read so by everybody else.
    Open,
    /// Nobody can say, and no run has come there.
    Unknown,
}

/// An instruction that looks into a list.
struct Looked {
    at: (u32, u32),
    /// Where the list is.
    list: Place,
    /// How the lists lay that the runs came with, if they say it.
    lay: Option<Lists>,
    /// It reads an item or puts one there. (Whoever asks for the length alone takes any list.)
    reads: bool,
    /// It reads an item and does something else with it than to reckon, and more than once in a run.
    /// Whoever puts a number elsewhere or holds it against another has to be ready for either kind of
    /// it, and gains nothing by a list of floats that is one of values now and then.
    moves: bool,
}

/// The kinds that lie in a list as such.
const AS_SUCH: [Kinds; 3] = [Kinds::INT, Kinds::FLOAT, Kinds::BOOL];

/// Which kinds of numbers a program makes that get to some place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Numbers {
    /// One that it writes, or what is worked out where nothing is a float for sure.
    whole: bool,
    /// One that it writes, a quotient, or what is worked out from a float.
    floats: bool,
}

impl Numbers {
    /// Floats alone, but for a quotient by a thousand or more that is whole.
    fn are_floats(self) -> bool {
        self.floats && !self.whole
    }
}

/// An instruction that puts a value into a map, which may get a key by that.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Puts {
    /// Under this name, or under one that the code doesn't say.
    name: Option<String>,
    /// The literals whose maps it may be, and whether it may be another one.
    of: Vec<(u32, u32)>,
    any: bool,
}

impl Reach {
    /// The literal that made the map which the field instruction at `pc` of `func`
    /// looks into, as far as anybody can say, and nobody gives it a key more. It may have
    /// been another one with the same keys ([`Reach::alike`]).
    pub(crate) fn record(&self, func: u32, pc: u32) -> Option<(u32, u32)> {
        self.records.get(&(func, pc)).copied()
    }

    /// Whether a map may come to the field instruction at `pc` of `func` that got a key by
    /// `m[k] = v`, as the node of a trie that counts, or a cache that knows its size. Such a one
    /// has no shape, and only the runtime can say where a field of it lies.
    pub(crate) fn may_have_no_place(&self, func: u32, pc: u32) -> bool {
        self.without_a_place.contains(&(func, pc))
    }

    /// The other literals that the one at `at` stands for. Their maps have the same shape,
    /// since that is made of the keys in their order.
    pub(crate) fn alike(&self, at: (u32, u32)) -> &[(u32, u32)] {
        self.alike.get(&at).map_or(&[], Vec::as_slice)
    }

    /// The literal that stands for the one at `at`: itself, mostly.
    pub(crate) fn stands_for(&self, at: (u32, u32)) -> (u32, u32) {
        let mut all = self.alike.iter();
        all.find(|(_, others)| others.contains(&at))
            .map_or(at, |(first, _)| *first)
    }

    /// Which of the values of the literal at `at` is under `name`.
    pub(crate) fn place(&self, at: (u32, u32), name: &str) -> Option<u32> {
        let place = self.keys.get(&at)?.iter().position(|key| key == name)?;
        u32::try_from(place).ok()
    }

    /// Whether the instruction at `by` may give a map of the literal at `at` a key that it
    /// hasn't got: both a function and a pc.
    pub(crate) fn may_grow(&self, by: (u32, u32), at: (u32, u32)) -> bool {
        let Some(puts) = self.puts.get(&by) else {
            return true;
        };
        let name = puts.name.as_deref();
        let has = name.is_some_and(|name| self.place(at, name).is_some());
        !has && (puts.any || puts.of.contains(&at))
    }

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

    /// Whether the program is seen to work out floats that get into the number that the instruction
    /// at `pc` of `func` leaves. Of one that comes from elsewhere nobody can say that.
    pub(crate) fn has_floats(&self, func: u32, pc: u32) -> bool {
        self.floats.contains(&(func, pc))
    }

    /// Whether the division at `pc` of `func` is taken to leave something.
    pub(crate) fn is_part(&self, func: u32, pc: u32) -> bool {
        self.parts.contains(&(func, pc))
    }

    /// How the lists lie that the instruction at `pc` of `func` looks into.
    pub(crate) fn lies(&self, func: u32, pc: u32) -> Lie {
        self.lies.get(&(func, pc)).copied().unwrap_or_default()
    }

    /// Whether somebody who only reads a list may make it one of values that comes to an instruction
    /// of which this is so. Those do it who can't tell how their lists lie, and a list that the text
    /// says all of comes to none of these but where no run has been.
    pub(crate) fn may_be_made_plain(&self, lie: Lie) -> bool {
        let [open, unknown] = self.takes_any;
        match lie {
            Lie::Values | Lie::Open | Lie::Unknown => false,
            Lie::One(_) => unknown,
            Lie::Mostly(_) | Lie::Met(_) => open || unknown,
        }
    }

    /// How the list lies that the instruction at `pc` of `func` makes, by what it has from the
    /// beginning and whatever is put into it later. `None` where that is nothing.
    pub(crate) fn makes(&self, func: u32, pc: u32) -> Option<Lie> {
        self.makes.get(&(func, pc)).copied()
    }

    /// The instructions of `func`, which has `len` words, that make a list of numbers or bools, or
    /// look into one.
    pub(crate) fn flat(&self, func: u32, len: u32) -> Vec<u32> {
        let is_flat = |lie: Lie| matches!(lie, Lie::One(_) | Lie::Mostly(_) | Lie::Met(_));
        let one =
            |pc: &u32| is_flat(self.lies(func, *pc)) || self.makes(func, *pc).is_some_and(is_flat);
        (0..len).filter(one).collect()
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

    /// All that [`Reach::at`] says.
    pub(crate) fn callees(&self) -> impl Iterator<Item = ((u32, u32), &[u32])> + '_ {
        self.calls.iter().map(|(place, to)| (*place, to.as_slice()))
    }

    /// The calls by a name that the runtime has a method under, and that go to a function which
    /// a map has under it, by the function each is in and its pc. The program puts one there,
    /// and what the call is on is always a map: as far as the program says, or in each run of
    /// which a record was `seen`.
    pub(crate) fn own(&self, seen: impl Fn(u32, u32) -> Option<Kinds>) -> BTreeSet<(u32, u32)> {
        let is_a_map = |kinds: Kinds| kinds.without(Kinds::NULL) == Kinds::MAP;
        let is_own = |((func, pc), on): &(&(u32, u32), &Kinds)| {
            is_a_map(**on) || seen(*func, *pc).is_some_and(is_a_map)
        };
        self.own.iter().filter(is_own).map(|(at, _)| *at).collect()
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
    /// What the code of `parts` says, and at the places in `left` what the runs met there as well:
    /// machine code has left there, since something wasn't as somebody had said. Where no record
    /// says what that was, what such an instruction reads may be of any kind, and what it gives
    /// may be anything. All that comes of either may be the same, wherever it goes.
    ///
    /// The records are asked since the text may have been right. A table of floats with an int
    /// among them has a record that said floats, and a text that says numbers.
    ///
    /// It's kinds that come in there. Which place in the code made a list that is read there stays
    /// as it was: with any list of the program for an answer its items would be of any kind, too.
    /// (Either of the two makes a product of two tables ask each number what it is, for 1.8 times
    /// the instructions.) A map whose field is asked is another thing. The body may have left since
    /// it came from somewhere else, and would leave at the next field again. So from there on it
    /// may be any map of the program, and its fields have what anybody puts under their names.
    ///
    /// A function that lost a way in is in doubt as a whole ([`Reach::doubts`]).
    pub(crate) fn of(parts: &[Part<'_>], left: &Left) -> Reach {
        let mut roads = Roads::between(parts, left);
        for func in 0..parts.len() as u32 {
            roads.read(func);
        }
        let own = roads.names_of_both();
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
        let is_there = |at: &(u32, u32), callee: Place| {
            let many = roads.held.get(callee).is_some_and(|held| held.many);
            many || reach.calls.contains_key(at)
        };
        let own = own.into_iter().filter(|(at, _, to)| is_there(at, *to));
        let own: BTreeMap<(u32, u32), Kinds> = own.map(|(at, on, _)| (at, kinds(on))).collect();
        reach.own = own;
        let leaves = roads.leaves.iter().map(|(at, place)| (*at, kinds(*place)));
        reach.leaves = leaves.filter(|(_, kinds)| !kinds.is_none()).collect();
        let is_a_number = |place: &Place| kinds(*place) == Kinds::NUMBER;
        let own = roads.lists.iter().map(|(items, _)| items);
        let own = own
            .chain(roads.leaves.values())
            .chain(roads.inside.values());
        let numbers = match own.into_iter().any(is_a_number) {
            true => roads.numbers(),
            false => Vec::new(),
        };
        (reach.lies, reach.makes) = roads.lies(&numbers);
        reach.takes_any =
            [Lie::Open, Lie::Unknown].map(|of| reach.lies.values().any(|lie| *lie == of));
        reach.parts.clone_from(&roads.divided);
        let has_floats = |place: Place| numbers.get(place).is_some_and(|made| made.floats);
        let floats = roads.leaves.iter().filter(|(_, place)| is_a_number(place));
        let floats = floats.filter(|(_, place)| has_floats(**place));
        reach.floats = floats.map(|(at, _)| *at).collect();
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
        let (grown, without_a_place) = roads.grown();
        (reach.records, reach.alike) = roads.records(&grown);
        reach.without_a_place = without_a_place;
        let into = |(by, place, name): &((u32, u32), Place, Option<&str>)| {
            let held = roads.held.get(*place);
            let literal = |n: &u32| Some(roads.literals.get(*n as usize)?.0);
            let puts = Puts {
                name: name.map(str::to_string),
                of: held.map_or(Vec::new(), |held| {
                    held.records.iter().filter_map(literal).collect()
                }),
                any: held.is_none_or(|held| held.any_map),
            };
            (*by, puts)
        };
        reach.puts = roads.puts.iter().map(into).collect();
        let all = roads.literals.iter();
        reach.keys = all.map(|(at, keys, _)| (*at, keys.clone())).collect();
        if let Some(seed) = MISLED.get() {
            let names = roads.objects.iter().map(|(at, _, name)| (*at, *name));
            reach.mislead(Wrong(seed), names);
        }
        for func in left.lost() {
            reach.doubts(func, &roads);
        }
        reach
    }

    /// Machine code of `func` has lost a way in, and nobody can say which of the things was wrong
    /// that somebody had taken for granted. So nothing that the text says of this function's code
    /// counts by itself any more. What a value is there may be what the text says and what the runs
    /// have met where it's read next, one as well as the other: either may have missed a kind. And
    /// it may be anything where no record says.
    fn doubts(&mut self, func: u32, roads: &Roads<'_>) {
        let Some(part) = roads.parts.get(func as usize) else {
            return;
        };
        let may_be = |text: Kinds, pc: u32, r: u32| match roads.met_next(func, pc, r) {
            Some(met) if !text.is_none() => text.or(Kinds::of(met)),
            _ => Kinds::ANY,
        };
        for d in part.code.iter().flatten() {
            let gives = if d.op == Op::ITERNEXT { d.a + 3 } else { d.a };
            if typed::writes(d).regs.iter().any(|(r, _)| *r == gives) {
                let kinds = may_be(self.leaves(func, d.pc), d.pc + d.width, gives);
                self.leaves.insert((func, d.pc), kinds);
            }
            if matches!(d.op, Op::GETFIELD | Op::SETFIELD) {
                self.without_a_place.insert((func, d.pc));
            }
        }
        for ((_, block, r), kinds) in self
            .starts
            .range_mut((func, 0, 0)..=(func, u32::MAX, u32::MAX))
        {
            *kinds = may_be(*kinds, *block, *r);
        }
        let parameters = self.parameters.get_mut(func as usize);
        for (n, kinds) in (0u32..).zip(parameters.into_iter().flatten()) {
            *kinds = may_be(*kinds, 0, n);
        }
        let own = (func, 0)..=(func, u32::MAX);
        // Nor is any list taken for one of numbers.
        for (_, lie) in self.lies.range_mut(own.clone()) {
            if *lie != Lie::Values {
                *lie = Lie::Open;
            }
        }
        let held = self.ups.range_mut(own.clone()).map(|(_, (kinds, _))| kinds);
        let on = self.own.range_mut(own.clone()).map(|(_, kinds)| kinds);
        held.chain(on)
            .chain(self.results.get_mut(func as usize))
            .for_each(|kinds| *kinds = Kinds::ANY);
        self.puts
            .range_mut(own.clone())
            .for_each(|(_, puts)| puts.any = true);
        self.records.retain(|at, _| !own.contains(at));
    }

    /// What was found out is made wrong ([`misled`]). `names` has what each field
    /// instruction looks for.
    fn mislead<'f>(
        &mut self,
        mut wrong: Wrong,
        names: impl Iterator<Item = ((u32, u32), &'f str)>,
    ) {
        let leaves = self.leaves.values_mut().chain(self.starts.values_mut());
        let leaves = leaves.chain(self.own.values_mut());
        let kept = self.names.values_mut().chain(&mut self.results);
        let given = self.parameters.iter_mut().flatten();
        let held = self.ups.values_mut().map(|(kinds, _)| kinds);
        for kinds in leaves.chain(kept).chain(given).chain(held) {
            wrong.kinds(kinds);
        }
        for at in self.leaves.keys() {
            if wrong.below(8) == 0 && !self.floats.remove(at) {
                self.floats.insert(*at);
            }
        }
        for at in self.leaves.keys() {
            if wrong.below(8) == 0 && !self.parts.remove(at) {
                self.parts.insert(*at);
            }
        }
        for lie in self.lies.values_mut().chain(self.makes.values_mut()) {
            if wrong.below(4) == 0 {
                let kind = [Kinds::INT, Kinds::FLOAT, Kinds::BOOL][wrong.below(3)];
                let all = [
                    Lie::Values,
                    Lie::One(kind),
                    Lie::Mostly(kind),
                    Lie::Met(kind),
                    Lie::Open,
                    Lie::Unknown,
                ];
                *lie = all[wrong.below(all.len())];
            }
        }
        for (at, name) in names {
            let have = self
                .keys
                .iter()
                .filter(|(_, keys)| keys.iter().any(|key| key == name));
            let have: Vec<(u32, u32)> = have.map(|(literal, _)| *literal).collect();
            if !have.is_empty() && wrong.below(4) > 0 {
                self.records.insert(at, have[wrong.below(have.len())]);
            }
            if wrong.below(2) > 0 && !self.without_a_place.remove(&at) {
                self.without_a_place.insert(at);
            }
        }
    }
}

/// A place that a function value may be in, by its number.
type Place = usize;

/// A register of a function that functions inside it have captured.
type Variable = (u32, u32);

/// A map literal: the function and the pc of it, its keys in their order, and the place
/// that its maps are in from the beginning.
type Literal = ((u32, u32), Vec<String>, Place);

/// The literal that each field instruction goes by ([`Reach::record`]).
type Records = BTreeMap<(u32, u32), (u32, u32)>;
/// The literals that one stands for ([`Reach::alike`]).
type Alike = BTreeMap<(u32, u32), Vec<(u32, u32)>>;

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
    /// The literals whose maps may be there, by their numbers, in order.
    records: Vec<u32>,
    /// Maps that no literal made may be there, or those of too many.
    any_map: bool,
    /// The same of lists, by the place in the code that makes them.
    lists: Vec<u32>,
    any_list: bool,
}

/// Things that are done somewhere, by their numbers, for each place whose lists and maps
/// they may be done to ([`Roads::comes_there`]): a bit for each, so many words a place.
struct Comes {
    words: usize,
    bits: Vec<u64>,
}

impl Comes {
    fn row(&mut self, place: Place) -> Option<&mut [u64]> {
        self.bits
            .get_mut(place * self.words..(place + 1) * self.words)
    }

    /// The numbers of what may be done to a list or a map in this place.
    fn of(&self, place: Place) -> impl Iterator<Item = usize> + '_ {
        let row = self.bits.get(place * self.words..(place + 1) * self.words);
        let words = row.unwrap_or_default().iter().enumerate();
        words.flat_map(|(n, word)| {
            let is = move |bit: &usize| word >> bit & 1 != 0;
            (0..64).filter(is).map(move |bit| n * 64 + bit)
        })
    }
}

/// What goes from a place to the next.
#[derive(Debug, Clone, Copy)]
enum Goes {
    One(u32),
    Many,
    Kinds(Kinds),
    /// A map of this literal.
    Record(u32),
    /// A map from anywhere.
    AnyMap,
    /// A list that is made in this place.
    List(u32),
    /// A list from anywhere.
    AnyList,
}

/// Of how many shapes the maps in a place may be before it says nothing of any. Literals with the
/// same keys make maps of one shape, and there may be [`MOST`].
const RECORDS: usize = 4;

/// What is done with the list or the map that is in a place: roads, once it's known
/// which one that is.
#[derive(Clone, Copy)]
enum Look<'f> {
    /// An item of the list goes there.
    Item(Place),
    /// What is there goes into the list.
    Into(Place),
    /// What the map has under the name goes there.
    Field(&'f str, Place),
    /// What is there goes into the map under the name.
    Put(&'f str, Place),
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
    /// So it is here. But where a whole number goes into a thousand parts or more, one quotient in a
    /// thousand is whole if none is likelier than another, and it's taken for a float.
    Part,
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
            // Whatever is added to a number has to be one, or there's an error.
            let is_a_number = |k: &Kinds| !k.is_none() && k.or(Kinds::NUMBER) == Kinds::NUMBER;
            return match self {
                Does::Reckon | Does::Divide | Does::Part | Does::Same | Does::All => Kinds::NUMBER,
                Does::Add if of.iter().any(is_a_number) => Kinds::NUMBER,
                // Nothing is known of the other one yet.
                Does::Add if of.iter().any(|k| k.is_none()) => Kinds::default(),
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
            Does::Divide | Does::Part => match numbers(of).is_none() {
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

/// A call of a method by a name that the runtime has one under.
struct Method<'f> {
    /// The function it is in, and its pc.
    at: (u32, u32),
    name: &'f str,
    on: Place,
    args: Vec<Place>,
    /// Where the result of a function goes that a map has under the name.
    result: Place,
    /// The road of what the runtime's own method gives. It's laid where that may be called.
    gives: (Place, Place),
}

struct Roads<'f> {
    parts: &'f [Part<'f>],
    /// Where machine code has left ([`Reach::of`]).
    left: &'f Left,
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
    /// The places of what runs met where machine code left: kinds, and nothing else.
    kinds_alone: Vec<(Place, Kinds)>,
    worked: Vec<Worked>,
    /// Those that rest on what is in a place.
    rests: BTreeMap<Place, Vec<usize>>,
    /// The roads that hang on the kind of what is in a place.
    hangs: BTreeMap<Place, Vec<Where>>,
    /// What each instruction leaves.
    leaves: BTreeMap<(u32, u32), Place>,
    /// All that is in the lists that an instruction looks into, where what it leaves doesn't say
    /// that.
    inside: BTreeMap<(u32, u32), Place>,
    /// What each register holds where a block begins.
    starts: BTreeMap<(u32, u32, u32), Place>,
    /// The variables that lie in a place of their own.
    shared: BTreeSet<Variable>,
    /// The map literals, by their numbers.
    literals: Vec<Literal>,
    /// For each of them the first one with the same keys: their maps have one shape.
    shapes: Vec<u32>,
    /// What each field instruction looks into, by its function and pc, with the name.
    objects: Vec<((u32, u32), Place, &'f str)>,
    /// Where maps are that lose a key, or get one that the code doesn't name, and where
    /// that key is if there is one: a number is a list's.
    other_keys: Vec<(Place, Option<Place>)>,
    /// The names that `m["key"] = v` puts something under. A map that gets a key by that has no
    /// shape behind it, unlike one that gets it by `m.key = v`.
    by_a_key: BTreeSet<&'f str>,
    /// What each of `lists` has in it from the beginning.
    begins: Vec<Vec<Place>>,
    /// The ones that a builtin gathers out of several places or a map, by their numbers. Their items
    /// lie as values, whatever they are.
    gathered: BTreeSet<u32>,
    looked: Vec<Looked>,
    /// The divisions that are taken to leave something.
    divided: BTreeSet<(u32, u32)>,
    /// Each instruction that makes a list, by its function and pc, with the number of that one
    /// among [`Roads::lists`].
    makes: Vec<((u32, u32), usize)>,
    /// Each instruction that puts something into a map, by its function and pc, with where
    /// the map is, and the name if the code says it.
    puts: Vec<((u32, u32), Place, Option<&'f str>)>,
    /// What each literal's maps have under a name.
    fields: BTreeMap<(u32, &'f str), Place>,
    /// The items of the lists that each place in the code makes, and the place that the
    /// lists are in from the beginning.
    lists: Vec<(Place, Place)>,
    /// What is done with the lists and maps in a place.
    looks: BTreeMap<Place, Vec<Look<'f>>>,
    /// The calls of the runtime's methods.
    methods: Vec<Method<'f>>,
    /// Those of them that may mean a function of a map's, or the method that maps have under the
    /// name: what each is called on, the name, and the road of what the method gives.
    or_the_method: Vec<(Place, &'f str, (Place, Place))>,
}

/// The text that a register holds wherever it is read: of each that gets one constant in one place,
/// and nothing else ever. A loop has its constants loaded in front of it.
fn texts_for_good<'f>(part: Part<'f>) -> BTreeMap<u32, &'f str> {
    let mut all: BTreeMap<u32, Option<&'f str>> = BTreeMap::new();
    let mut above = u32::MAX;
    for d in part.code.iter().flatten().take_while(|d| d.pc < part.end) {
        let text = match (d.op, part.f.constants.get(d.b_u as usize)) {
            (Op::LOADK, Some(Constant::Str(text))) => Some(text.as_str()),
            _ => None,
        };
        let writes = typed::writes(d);
        for (r, _) in writes.regs {
            match all.entry(r) {
                Entry::Vacant(free) => _ = free.insert(text),
                Entry::Occupied(mut its) => _ = its.insert(None),
            }
        }
        above = above.min(writes.above.unwrap_or(above));
    }
    let own = u32::from(part.f.arity)..above;
    let all = all.into_iter().filter(|(r, _)| own.contains(r));
    all.filter_map(|(r, text)| Some((r, text?))).collect()
}

/// What a builtin gives that is handed to a walk by its name, as in `xs.map(int)`: of those that scripts
/// hand over, and that always give the same.
fn kind_from(builtin: &str) -> Option<Kinds> {
    Some(match builtin {
        "int" | "len" => Kinds::INT,
        "float" => Kinds::FLOAT,
        "bool" => Kinds::BOOL,
        "str" | "repr" | "type_of" => Kinds::TEXT,
        _ => return None,
    })
}

impl<'f> Roads<'f> {
    /// The one literal that made what each field instruction looks into, or the first of
    /// several with the same keys, and for each such first one the others. A literal whose
    /// maps somebody gives a key that it hasn't got, or takes one from, is none: they have
    /// other shapes later.
    fn records(&self, grown: &BTreeSet<u32>) -> (Records, Alike) {
        let mut same: BTreeMap<&[String], Vec<u32>> = BTreeMap::new();
        for (n, (_, keys, _)) in (0u32..).zip(&self.literals) {
            if !grown.contains(&n) {
                same.entry(keys).or_default().push(n);
            }
        }
        // Of too many each stands for itself.
        let stands_for = |n: u32| {
            let (_, keys, _) = self.literals.get(n as usize)?;
            let all = same.get(keys.as_slice())?;
            Some(if all.len() > MOST { n } else { *all.first()? })
        };
        let one = |place: Place, name: &str| {
            let held = self.held.get(place).filter(|held| !held.any_map)?;
            let first = stands_for(*held.records.first()?)?;
            let is_same = |n: &u32| !grown.contains(n) && stands_for(*n) == Some(first);
            let (at, keys, _) = self.literals.get(first as usize)?;
            let has = keys.iter().any(|key| key == name);
            (has && held.records.iter().all(is_same)).then_some(*at)
        };
        let at = |n: &u32| self.literals.get(*n as usize).map(|(at, ..)| *at);
        let alike = same.values().filter(|all| (2..=MOST).contains(&all.len()));
        let alike = alike.filter_map(|all| {
            let (first, others) = all.split_first()?;
            Some((at(first)?, others.iter().filter_map(at).collect()))
        });
        let all = self.objects.iter();
        let all = all.filter_map(|(at, place, name)| Some((*at, one(*place, name)?)));
        (all.collect(), alike.collect())
    }

    /// The literals whose maps somebody gives a key that they haven't got, or takes one
    /// from. And the field instructions that a map without a shape may come to.
    ///
    /// Of what comes out of a list of anything, any map is possible to this. Where a
    /// program writes `x.level = 1` to that, it means those that have a level. So a name
    /// that some literal has is no new key there.
    fn grown(&self) -> (BTreeSet<u32>, BTreeSet<(u32, u32)>) {
        // Each name's number. 0 is a key that the code doesn't name, or one that goes. It
        // is a field's, or an item's under a text that the code says: `m.key`, `m["key"]`.
        let mut names: BTreeMap<&str, usize> = BTreeMap::new();
        let is_a_key = |key: &Option<Place>| {
            let kinds = key.map_or(Kinds::ANY, |key| self.kinds_in(key));
            kinds.is_none() || kinds.may_be(Kinds::TEXT)
        };
        let others = self.other_keys.iter().filter(|(_, key)| is_a_key(key));
        let mut done: Vec<(Place, usize)> = others.map(|(at, _)| (*at, 0)).collect();
        let keys = self.literals.iter().flat_map(|(_, keys, _)| keys);
        let known: BTreeSet<&str> = keys.map(String::as_str).collect();
        for (_, place, name) in &self.puts {
            let is_any = self.held.get(*place).is_some_and(|held| held.any_map);
            if let Some(name) = name.filter(|name| !(is_any && known.contains(name))) {
                let next = names.len() + 1;
                done.push((*place, *names.entry(name).or_insert(next)));
            }
        }
        let comes = self.comes_there(&done, names.len() + 1);
        let is_grown = |(n, (_, keys, place)): (u32, &Literal)| {
            let own: BTreeSet<usize> = keys
                .iter()
                .filter_map(|key| names.get(key.as_str()).copied())
                .collect();
            let mut new = comes.of(*place).filter(|n| !own.contains(n));
            new.next().map(|_| n)
        };
        let grown = (0u32..).zip(&self.literals).filter_map(is_grown);
        // The numbers of what takes a map its shape. An empty one has no place of its own: all
        // that begin as one count as one.
        let mut takes_it: BTreeSet<usize> = [0].into();
        takes_it.extend(self.by_a_key.iter().filter_map(|name| names.get(name)));
        let loses_it = |(keys, place): (&[String], Place)| {
            let has = |n: &usize| keys.iter().any(|key| names.get(key.as_str()) == Some(n));
            let mut new = comes.of(place).filter(|n| takes_it.contains(n) && !has(n));
            new.next().map(|_| place)
        };
        let made = self.literals.iter();
        let made = made.map(|(_, keys, place)| (keys.as_slice(), *place));
        let made = made.chain([(&[][..], self.of_kind(Kinds::MAP))]);
        let without = self.looks_into(made.filter_map(loses_it).collect());
        (grown.collect(), without)
    }

    /// The field instructions that a map may come to which is in one of `places` now: along the
    /// roads from there to all the others.
    fn looks_into(&self, places: Vec<Place>) -> BTreeSet<(u32, u32)> {
        let comes = self.behind(places);
        let is_there = |place: &Place| comes.get(*place).is_some_and(|is| *is);
        let looks = self.objects.iter().filter(|(_, map, _)| is_there(map));
        looks.map(|(at, ..)| *at).collect()
    }

    /// For each place, whether something comes there that is in one of `places` now.
    fn behind(&self, mut places: Vec<Place>) -> Vec<bool> {
        let mut comes = vec![false; self.to.len()];
        while let Some(place) = places.pop() {
            if let Some(is) = comes.get_mut(place).filter(|is| !**is) {
                *is = true;
                places.extend(self.to.get(place).into_iter().flatten());
            }
        }
        comes
    }

    /// For each place, which of the things that are `done` somewhere, under numbers less
    /// than `many`, may be done to a list or a map that is in this place now.
    ///
    /// A place notes only the first few literals whose maps come there, and none behind a
    /// map from elsewhere. So it can't say whose maps something is done to. The roads can:
    /// this goes along them against their direction, from where it is done to where the
    /// lists and maps are made, with all of it at once.
    fn comes_there(&self, done: &[(Place, usize)], many: usize) -> Comes {
        let words = many.div_ceil(64);
        let mut comes = Comes {
            words,
            bits: vec![0; words * self.to.len()],
        };
        // The roads to each place, one place's behind the other's: where they end, first.
        let mut ends = vec![0; self.to.len() + 1];
        for to in self.to.iter().flatten() {
            ends.get_mut(*to).into_iter().for_each(|n| *n += 1);
        }
        let mut all = 0;
        for end in &mut ends {
            all += *end;
            *end = all;
        }
        let mut back = vec![NOWHERE; all];
        for (from, roads) in self.to.iter().enumerate() {
            for to in roads {
                let Some(at) = ends.get_mut(*to) else {
                    continue;
                };
                *at -= 1;
                back.get_mut(*at)
                    .into_iter()
                    .for_each(|before| *before = from);
            }
        }
        let to_it = |place: Place| {
            let (first, behind) = (ends.get(place)?, ends.get(place + 1)?);
            back.get(*first..*behind)
        };
        let mut on = Vec::new();
        for (place, n) in done.iter().filter(|(place, _)| *place != NOWHERE) {
            if let Some(word) = comes.row(*place).and_then(|row| row.get_mut(n / 64)) {
                *word |= 1 << (n % 64);
                on.push(*place);
            }
        }
        while let Some(at) = on.pop() {
            let here: Vec<u64> = comes.row(at).map_or(Vec::new(), |row| row.to_vec());
            for from in to_it(at).unwrap_or_default() {
                let mut is_new = false;
                for (all, here) in comes.row(*from).into_iter().flatten().zip(&here) {
                    is_new |= *here & !*all != 0;
                    *all |= here;
                }
                if is_new {
                    on.push(*from);
                }
            }
        }
        comes
    }

    /// What is written to a map or a list that nobody can name is in every one of the
    /// program's own that may come there. The roads for that: from what is written to the
    /// field of each literal that has one of that name, or to the items of each list.
    fn unnamed_writes(&mut self) -> Vec<(Place, Place)> {
        // By number, what is written under each name. 0 is an item of a list.
        let mut names: BTreeMap<&str, usize> = BTreeMap::new();
        let mut written: Vec<Vec<Place>> = vec![Vec::new()];
        let mut done: Vec<(Place, usize)> = Vec::new();
        for (place, looks) in &self.looks {
            let Some(held) = self.held.get(*place) else {
                continue;
            };
            for look in looks {
                let (n, from) = match look {
                    Look::Put(name, from) if held.any_map => {
                        let n = *names.entry(*name).or_insert(written.len());
                        (n, *from)
                    }
                    Look::Into(from) if held.any_list => (0, *from),
                    _ => continue,
                };
                if n == written.len() {
                    written.push(Vec::new());
                }
                if let Some(all) = written.get_mut(n) {
                    all.push(from);
                }
                done.push((*place, n));
            }
        }
        let comes = self.comes_there(&done, written.len());
        let mut to: Vec<Vec<Place>> = vec![Vec::new(); written.len()];
        for ((literal, name), field) in &self.fields {
            let made = self
                .literals
                .get(*literal as usize)
                .map(|(.., place)| *place);
            let n = names.get(name).copied();
            if let (Some(made), Some(n)) = (made, n) {
                if comes.of(made).any(|is| is == n) {
                    to.get_mut(n).into_iter().for_each(|to| to.push(*field));
                }
            }
        }
        for (items, made) in &self.lists {
            if comes.of(*made).any(|is| is == 0) {
                to.first_mut().into_iter().for_each(|to| to.push(*items));
            }
        }
        // By way of one place for each name: many write there, and many have it.
        let mut roads = Vec::new();
        for (from, to) in written.iter().zip(&to).filter(|(_, to)| !to.is_empty()) {
            let hub = self.from(&[]);
            roads.extend(from.iter().map(|from| (*from, hub)));
            roads.extend(to.iter().map(|to| (hub, *to)));
        }
        roads
    }

    fn between(parts: &'f [Part<'f>], left: &'f Left) -> Roads<'f> {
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
            left,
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
            kinds_alone: Vec::new(),
            worked: Vec::new(),
            rests: BTreeMap::new(),
            hangs: BTreeMap::new(),
            leaves: BTreeMap::new(),
            inside: BTreeMap::new(),
            starts: BTreeMap::new(),
            shared: BTreeSet::new(),
            literals: Vec::new(),
            shapes: Vec::new(),
            objects: Vec::new(),
            other_keys: Vec::new(),
            by_a_key: BTreeSet::new(),
            begins: Vec::new(),
            gathered: BTreeSet::new(),
            looked: Vec::new(),
            divided: BTreeSet::new(),
            makes: Vec::new(),
            puts: Vec::new(),
            fields: BTreeMap::new(),
            lists: Vec::new(),
            looks: BTreeMap::new(),
            methods: Vec::new(),
            or_the_method: Vec::new(),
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

    /// What the maps of literal `n` have under `name`. It is in some map under that
    /// name as well.
    fn field(&mut self, n: u32, name: &'f str) -> Place {
        if let Some(place) = self.fields.get(&(n, name)) {
            return *place;
        }
        let place = self.from(&[]);
        self.fields.insert((n, name), place);
        let all = self.name(name);
        self.road(place, all);
        place
    }

    /// A list that is made here, with what is in these places for its items: the place
    /// it is in.
    fn list(&mut self, of: &[Place]) -> Place {
        let (items, made) = (self.from(of), self.from(&[]));
        self.road(items, self.items);
        self.lists.push((items, made));
        self.begins.push(of.to_vec());
        made
    }

    /// The same by a builtin that takes the items from where it finds them ([`Roads::gathered`]).
    fn gathers(&mut self, of: &[Place]) -> Place {
        self.gathered.insert(self.lists.len() as u32);
        self.list(of)
    }

    /// The same by the instruction at `at`, which makes it by itself.
    fn made_here(&mut self, at: (u32, u32), of: &[Place]) -> Place {
        self.makes.push((at, self.lists.len()));
        self.list(of)
    }

    /// The instruction at `at` reads an item of the `list` there, or puts one into it. What it
    /// reads goes to the register in `to`, for whoever comes from that pc on.
    fn is_looked_into(&mut self, at: (u32, u32), list: Place, to: Option<(u32, u32)>) {
        let moves = to.is_some_and(|(next, r)| self.is_moved(at, next, r));
        self.looked.push(Looked {
            at,
            list,
            lay: self.left.lay(at.0, at.1),
            reads: true,
            moves,
        });
    }

    /// Whether the runs had nothing but whole numbers of the division `d` of `func`, by whoever reads
    /// what it leaves next: an operation on it, or a list that it's put into and that has whole numbers.
    fn came_out_whole(&self, func: u32, d: &DecodedInstr) -> bool {
        let Some(part) = self.parts.get(func as usize) else {
            return false;
        };
        let (mut r, mut from) = (d.a, d.pc + d.width);
        loop {
            if let Some(met) = self.met_next(func, from, r) {
                return met.has(value::INT) && !met.has(value::FLOAT);
            }
            let mut behind = part.code.iter().skip(from as usize).flatten();
            let Some(next) = behind.find(|d| typed::reads(d, part.f).contains(&r)) else {
                return false;
            };
            let is_put = match next.op {
                Op::MOV => {
                    (r, from) = (next.a, next.pc + next.width);
                    continue;
                }
                Op::CALLM => body::is_push(part.f, next) && next.a + 1 == r,
                Op::SETINDEX => next.c == r,
                _ => false,
            };
            let lay = self.left.lay(func, next.pc).filter(|_| is_put);
            return lay.is_some_and(|lay| lay.has(Lists::INTS) && !lay.has(Lists::FLOATS));
        }
    }

    /// Whether the number that the instruction at `at` leaves in register `r` goes elsewhere from the
    /// pc `next` on, or is held against something, before anybody reckons with it. What the script
    /// itself does behind its loops and in front of them it does once, and that counts for nothing.
    fn is_moved(&self, (func, pc): (u32, u32), next: u32, r: u32) -> bool {
        let Some(part) = self.parts.get(func as usize) else {
            return true;
        };
        let turns = |d: &DecodedInstr| {
            let to = flow::target_of(d).filter(|to| *to <= pc && pc <= d.pc);
            to.is_some()
        };
        if func == 0 && !part.code.iter().flatten().any(turns) {
            return false;
        }
        let mut behind = part.code.iter().skip(next as usize).flatten();
        let reader = behind.find(|d| {
            let writes = || typed::writes(d).regs.iter().any(|(of, _)| *of == r);
            typed::reads(d, part.f).contains(&r) || writes()
        });
        !reader.is_some_and(|d| {
            let reckons = !matches!(arithmetic(part.f, d), None | Some(Does::Same));
            reckons && typed::reads(d, part.f).contains(&r)
        })
    }

    /// How the lists lie that each instruction looks into, and the ones that it makes, once it's
    /// known where everything goes.
    ///
    /// What is ever put into them says it, and where that's anything, what the runs met. If neither
    /// does, the instruction is an open one ([`Lie::Open`]). Every list of the program's that may
    /// come to such a one is made for it. So it's nothing else to anybody: whoever reads that list
    /// too, and could have told, is an open one himself, with all others that come to him.
    ///
    /// `numbers` is what [`Roads::numbers`] has found out, if there's anything to ask of it.
    fn lies(&self, numbers: &[Numbers]) -> (Lies, Lies) {
        let kinds = |place: Place| self.held.get(place).map_or(Kinds::default(), |h| h.kinds);
        let flat = |kinds: Kinds| AS_SUCH.contains(&kinds);
        let may_be = |kinds: Kinds| kinds.may_be(Kinds::NUMBER.or(Kinds::BOOL));
        let items = |looked: &Looked| {
            let place = self.inside.get(&looked.at).or(self.leaves.get(&looked.at));
            place.copied().unwrap_or(NOWHERE)
        };
        let by_its_items = |place: Place| match kinds(place) {
            kinds if !may_be(kinds) => Lie::Values,
            kinds if flat(kinds) => Lie::One(kinds),
            Kinds::NUMBER if numbers.get(place).is_some_and(|made| made.are_floats()) => {
                Lie::Mostly(Kinds::FLOAT)
            }
            _ => Lie::Open,
        };
        // Something that is no number, or numbers of two kinds.
        let has_another = |n: &u32| {
            let begins = self.begins.get(*n as usize).into_iter().flatten();
            let mut kinds = begins.map(|item| kinds(*item)).filter(|is| !is.is_none());
            let mut one = None;
            let is_another = |is: Kinds| !may_be(is) || flat(is) && *one.get_or_insert(is) != is;
            self.gathered.contains(n) || kinds.any(is_another)
        };
        let has_gathered = |list: Place| {
            let held = self.held.get(list);
            held.is_some_and(|held| match held.any_list {
                true => !self.gathered.is_empty(),
                false => held.lists.iter().any(|n| self.gathered.contains(n)),
            })
        };
        let is_of_values = |list: Place| {
            let held = self.held.get(list).filter(|held| !held.any_list);
            held.is_some_and(|held| !held.lists.is_empty() && held.lists.iter().all(has_another))
        };
        let mut looked: Vec<Lie> = Vec::with_capacity(self.looked.len());
        for of in &self.looked {
            let by_its_items = match by_its_items(items(of)) {
                Lie::Mostly(_) if of.moves => Lie::Open,
                // (Whatever is in them, some of these lie as values.)
                Lie::One(_) | Lie::Mostly(_) if has_gathered(of.list) => Lie::Open,
                lie => lie,
            };
            looked.push(match (by_its_items, of.lay) {
                (Lie::Open, _) if is_of_values(of.list) => Lie::Values,
                (Lie::Open, None) if self.left.is_of_runs() => Lie::Unknown,
                (lie, None) => lie,
                (lie, Some(lay)) => {
                    // (Whatever the program puts into its own.)
                    let is_others = self.held.get(of.list).is_none_or(|held| held.any_list);
                    behind_runs(lie, lay, !is_others)
                }
            });
        }
        let mut opened = vec![false; self.lists.len()];
        loop {
            let open = self.looked.iter().zip(&looked);
            let open = open.filter(|(of, lie)| of.reads && **lie == Lie::Open);
            let open: Vec<(Place, usize)> = open.map(|(of, _)| (of.list, 0)).collect();
            let is_told = |lie: &Lie| matches!(lie, Lie::One(_) | Lie::Mostly(_) | Lie::Met(_));
            if open.is_empty() || self.lists.is_empty() {
                break;
            }
            let comes = self.comes_there(&open, 1);
            for ((_, made), is) in self.lists.iter().zip(&mut opened) {
                *is = comes.of(*made).next().is_some();
            }
            if !looked.iter().any(is_told) {
                break;
            }
            let made = self.lists.iter().zip(&opened);
            let made = made.filter(|(_, is)| **is).map(|((_, made), _)| *made);
            let there = self.behind(made.collect());
            let mut is_new = false;
            for (of, lie) in self.looked.iter().zip(&mut looked) {
                if is_told(lie) && there.get(of.list).is_some_and(|is| *is) {
                    *lie = Lie::Open;
                    is_new = true;
                }
            }
            if !is_new {
                break;
            }
        }
        // By which kind of number those who read a list expect it to lie, if they do.
        let kind_of = |lie: &Lie| match lie {
            Lie::One(one) | Lie::Mostly(one) | Lie::Met(one) => {
                AS_SUCH.iter().position(|k| k == one)
            }
            _ => None,
        };
        let told = self.looked.iter().zip(&looked);
        let told: Vec<(Place, usize)> = told
            .filter_map(|(of, lie)| Some((of.list, kind_of(lie)?)))
            .collect();
        let is_of_runs = self.left.is_of_runs() && !told.is_empty();
        let comes = is_of_runs.then(|| self.comes_there(&told, AS_SUCH.len()));
        let made = self.makes.iter().filter_map(|(at, n)| {
            let (items, made) = self.lists.get(*n)?;
            let is_open = opened.get(*n).is_some_and(|is| *is);
            let lie = match is_open {
                true => Lie::Open,
                false => by_its_items(*items),
            };
            let lie = match lie {
                Lie::Open if has_another(&(*n as u32)) => Lie::Values,
                // Nobody can say what comes in. So it's for its readers to say how it's to lie, and they
                // go by what the runs met.
                Lie::Open if !is_open => {
                    let mut kinds = comes.iter().flat_map(|comes| comes.of(*made));
                    match (kinds.next(), kinds.next()) {
                        (None, _) => Lie::Open,
                        (Some(one), None) => AS_SUCH.get(one).copied().map_or(lie, Lie::Met),
                        _ => Lie::Unknown,
                    }
                }
                lie => lie,
            };
            (!kinds(*items).is_none()).then_some((*at, lie))
        });
        let looks = self.looked.iter().map(|of| of.at).zip(looked);
        (looks.collect(), made.collect())
    }

    /// `look` is done with whatever list or map is in `at`.
    fn look(&mut self, at: Place, look: Look<'f>) {
        if at != NOWHERE {
            self.looks.entry(at).or_default().push(look);
        }
    }

    /// What the map in `at` has under `name`.
    fn field_of(&mut self, at: Place, name: &'f str) -> Place {
        let gives = self.from(&[]);
        self.look(at, Look::Field(name, gives));
        self.nobody_knows(at, gives);
        gives
    }

    /// An item of the list in `at`.
    fn item_of(&mut self, at: Place) -> Place {
        let gives = self.from(&[]);
        self.look(at, Look::Item(gives));
        self.nobody_knows(at, gives);
        gives
    }

    /// What the program has from elsewhere may have anything in it, whatever its own
    /// lists and maps have. So `gives`, which comes out of what is in `at`, is anything
    /// where that may be such a one.
    fn nobody_knows(&mut self, at: Place, gives: Place) {
        let from = self.of_kind(Kinds::ANY);
        let hangs = self.hangs.entry(at).or_default();
        hangs.push(Where {
            is: Kinds::ELSE,
            from,
            to: gives,
        });
    }

    /// The road that `look` lays where this list or map comes to be looked at.
    fn laid(&mut self, look: Look<'f>, goes: Goes) -> Option<(Place, Place)> {
        let items = |w: &Self, n: u32| w.lists.get(n as usize).map(|(items, _)| *items);
        Some(match (look, goes) {
            (Look::Item(to), Goes::List(n)) => (items(self, n)?, to),
            (Look::Item(to), Goes::AnyList) => (self.items, to),
            (Look::Into(from), Goes::List(n)) => (from, items(self, n)?),
            (Look::Into(from), Goes::AnyList) => (from, self.items),
            (Look::Field(name, to), Goes::Record(n)) => (self.field(n, name), to),
            (Look::Field(name, to), Goes::AnyMap) => (self.name(name), to),
            (Look::Put(name, from), Goes::Record(n)) => (from, self.field(n, name)),
            (Look::Put(name, from), Goes::AnyMap) => (from, self.name(name)),
            _ => return None,
        })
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

    /// The place of what the runs met, by this record. Of anything where there is none.
    fn met(&mut self, by: Option<TagSet>) -> Place {
        match by {
            Some(met) => self.of_kinds_alone(Kinds::of(met)),
            None => self.of_kind(Kinds::ANY),
        }
    }

    /// A place with something of these kinds. If it's a list or a map, nobody says which.
    fn of_kinds_alone(&mut self, kinds: Kinds) -> Place {
        let place = self.from(&[]);
        self.kinds_alone.push((place, kinds));
        place
    }

    /// What the runs met in register `r` of `func` where it's read next, from `pc` on as the code
    /// lies there. `None` where no record says, or where another value is written first.
    fn met_next(&self, func: u32, pc: u32, r: u32) -> Option<TagSet> {
        let part = self.parts.get(func as usize)?;
        for d in part.code.iter().skip(pc as usize).flatten() {
            if let Some(met) = self.left.met(func, part.f, d, r) {
                return Some(met);
            }
            let writes = typed::writes(d);
            let is_gone = writes.above.is_some_and(|above| r >= above);
            if is_gone || writes.regs.iter().any(|(of, _)| *of == r) {
                break;
            }
        }
        None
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
        self.look(from, Look::Item(gives));
        let each = [
            (Kinds::TEXT, self.of_kind(Kinds::TEXT)),
            (Kinds::MAP, of_a_map),
        ];
        self.nobody_knows(from, gives);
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
            if self.left.is_at(func, 0) {
                let met = self.met_next(func, 0, n as u32);
                let place = self.met(met);
                self.road(place, self.parameter(func, n));
            }
        }
        let elsewhere = (func, 0)..=(func, u32::MAX);
        let elsewhere = self.written.range(elsewhere).map(|(_, r)| *r);
        // Nor does the code say where a `finally` goes on that is one block for all who come into
        // it. So a register has whatever anybody has put there, all through such a function.
        let elsewhere: BTreeSet<u32> = match flow::goes_on_unseen(f, part.code) {
            true => (0..f.reg_count).collect(),
            false => elsewhere.collect(),
        };
        let mut ways = Ways::of(part);
        // What each register holds that was written since the block began, and the
        // text it holds.
        let mut now: BTreeMap<u32, Place> = BTreeMap::new();
        let mut texts: BTreeMap<u32, &'f str> = BTreeMap::new();
        // And which builtin, if it was loaded by its name.
        let mut builtins: BTreeMap<u32, &'f str> = BTreeMap::new();
        let mut for_good = texts_for_good(part);
        for_good.retain(|r, _| !elsewhere.contains(r));
        // The `try`s that the code is in, and how many it has come to.
        let (mut open, mut begun): (Vec<usize>, usize) = (Vec::new(), 0);
        // The registers that a function made so far has captured. Before that
        // they held other things, which it never sees.
        let mut shared: BTreeSet<u32> = BTreeSet::new();
        // What each `for` takes from what it goes over, by its first register.
        let mut turns: BTreeMap<u32, Place> = BTreeMap::new();
        let mut walked: BTreeMap<u32, (Place, Option<Lists>)> = BTreeMap::new();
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
                builtins.clear();
                block = d.pc;
            }
            open.retain(|at| ways.tries.get(*at).is_some_and(|tried| tried.to > d.pc));
            while let Some(tried) = ways.tries.get_mut(begun).filter(|tried| tried.from <= d.pc) {
                tried.begins = (block, now.clone());
                open.push(begun);
                begun += 1;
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
            // Machine code left there: one of these wasn't what somebody had taken it for.
            if self.left.is_at(func, d.pc) {
                let object = guess::object_register(d, f);
                for r in typed::reads(d, f) {
                    let place = now.get(&r).copied().unwrap_or(NOWHERE);
                    let met = self.left.met(func, f, d, r).map(Kinds::of);
                    let other = match object == Some(r) {
                        // Any map of the program, and whatever else the runs met.
                        true => [
                            self.of_kind(Kinds::MAP),
                            self.of_kinds_alone(met.unwrap_or_default()),
                        ],
                        false => [self.of_kinds_alone(met.unwrap_or(Kinds::ANY)), NOWHERE],
                    };
                    now.insert(r, self.from(&[place, other[0], other[1]]));
                }
            }
            let read = |r: u32| now.get(&r).copied().unwrap_or(NOWHERE);
            let operand = |o: &Operand| match o {
                Operand::Reg(r) => read(u32::from(*r)),
                Operand::Const(k) => konst(u32::from(*k)),
            };
            let next = d.pc + d.width;
            let window = |from: u32, n: u32| (from..from.saturating_add(n)).map(read).collect();
            let text = |r: u32| texts.get(&r).or_else(|| for_good.get(&r)).copied();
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
                Op::NEWLIST => gives = self.made_here((func, d.pc), &[]),
                Op::NEWMAP => gives = self.of_kind(Kinds::MAP),
                Op::INTERP | Op::INTERP_L => gives = self.of_kind(Kinds::TEXT),
                Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD | Op::POW => {
                    let of = vec![read(d.b_u), read(d.c)];
                    let does = arithmetic(f, d).unwrap_or(Does::Reckon);
                    gives = self.work(does, of);
                }
                Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK | Op::POWK => {
                    let of = vec![read(d.b_u), konst(d.c)];
                    let does = match arithmetic(f, d).unwrap_or(Does::Reckon) {
                        Does::Part if self.came_out_whole(func, d) => Does::Divide,
                        does => does,
                    };
                    if does == Does::Part {
                        self.divided.insert((func, d.pc));
                    }
                    gives = self.work(does, of);
                }
                Op::NEG => {
                    let of = vec![read(d.b_u)];
                    gives = self.work(Does::Same, of);
                }
                Op::ITERPREP => {
                    let from = read(d.a);
                    let item = self.out_of(from, true);
                    turns.insert(d.a, item);
                    walked.insert(d.a, (from, self.left.lay(func, d.pc)));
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
                        self.objects
                            .push(((func, d.pc), read(d.b_u), name.as_str()));
                        gives = self.field_of(read(d.b_u), name);
                    }
                }
                Op::SETFIELD => {
                    let from = read(d.c);
                    if let Some(Constant::Str(name)) = f.constants.get(d.b_u as usize) {
                        self.objects.push(((func, d.pc), read(d.a), name.as_str()));
                        self.puts
                            .push(((func, d.pc), read(d.a), Some(name.as_str())));
                        self.look(read(d.a), Look::Put(name, from));
                    }
                }
                Op::GETINDEX => {
                    let of = read(d.b_u);
                    self.is_looked_into((func, d.pc), of, Some((next, d.a)));
                    gives = match text(d.c) {
                        Some(name) => self.field_of(of, name),
                        None => self.out_of(of, false),
                    }
                }
                Op::SETINDEX | Op::INSERTMAP => {
                    let from = read(d.c);
                    let items = self.item_of(read(d.a));
                    self.inside.insert((func, d.pc), items);
                    self.is_looked_into((func, d.pc), read(d.a), None);
                    self.puts.push(((func, d.pc), read(d.a), text(d.b_u)));
                    match text(d.b_u) {
                        Some(name) => {
                            self.by_a_key.insert(name);
                            self.look(read(d.a), Look::Put(name, from));
                        }
                        None => {
                            self.other_keys.push((read(d.a), Some(read(d.b_u))));
                            self.look(read(d.a), Look::Into(from));
                            self.hangs.entry(read(d.a)).or_default().push(Where {
                                is: Kinds::MAP,
                                from,
                                to: self.items,
                            });
                        }
                    }
                }
                Op::APPENDLIST => self.look(read(d.a), Look::Into(read(d.b_u))),
                Op::LISTOF => {
                    let each: Vec<Place> = typed::operands(d, f).iter().map(operand).collect();
                    gives = self.made_here((func, d.pc), &each);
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
                    let named: Vec<(&'f str, Place)> = pairs.iter().filter_map(of).collect();
                    let keys: Vec<String> = named.iter().map(|(k, _)| k.to_string()).collect();
                    let once: BTreeSet<&String> = keys.iter().collect();
                    let is_record = once.len() == pairs.len();
                    let n = self.literals.len() as u32;
                    for (name, from) in named {
                        let to = match is_record {
                            true => self.field(n, name),
                            false => self.name(name),
                        };
                        self.road(from, to);
                    }
                    gives = self.of_kind(Kinds::MAP);
                    if is_record {
                        gives = self.from(&[]);
                        let pc = d.pc;
                        self.literals.push(((func, pc), keys, gives));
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
                    let (map, args) = methods::call_of(f, d).unwrap_or_default();
                    let args = args.iter().map(operand).collect();
                    let result = self.from(&[]);
                    gives = result;
                    self.objects.push(((func, d.pc), read(map), name));
                    let callee = self.field_of(read(map), name);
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
                    let on = of.first().copied().unwrap_or(NOWHERE);
                    if ["push", "pop", "len", "filter", "map"].contains(&name) {
                        let items = self.item_of(on);
                        self.inside.insert((func, d.pc), items);
                        self.looked.push(Looked {
                            at: (func, d.pc),
                            list: on,
                            lay: self.left.lay(func, d.pc),
                            reads: name != "len",
                            moves: match name {
                                "push" | "len" => false,
                                "pop" => self.is_moved((func, d.pc), next, d.a),
                                _ => true,
                            },
                        });
                    }
                    // What the functions give that it calls.
                    let result = self.from(&[]);
                    self.road(result, self.items);
                    let handed = match d.op {
                        Op::CALLM => Some(d.a + 1),
                        _ => match typed::operands(d, f).get(1) {
                            Some(Operand::Reg(r)) => Some(u32::from(*r)),
                            _ => None,
                        },
                    };
                    let handed = handed.filter(|_| is_method && name == "map");
                    let handed = handed.and_then(|r| builtins.get(&r));
                    if let Some(kinds) = handed.and_then(|builtin| kind_from(builtin)) {
                        self.road(self.of_kind(kinds), result);
                    }
                    gives = match numbers::call_of(f, d) {
                        Some((does, _)) => self.number(does, &of),
                        None if name == "map" => self.made_here((func, d.pc), &[result]),
                        None => self.library(name, &of),
                    };
                    if is_method && !of.is_empty() {
                        of.remove(0);
                        // The method's, or a function's that a map has under the name.
                        let (of_the_method, result) = (gives, self.from(&[]));
                        gives = self.from(&[result]);
                        self.methods.push(Method {
                            at: (func, d.pc),
                            name,
                            on,
                            args: of.clone(),
                            result,
                            gives: (of_the_method, gives),
                        });
                        if ["remove", "clear", "set", "insert", "inc"].contains(&name) {
                            self.other_keys.push((on, None));
                        }
                    }
                    let calls = body::calls_back(f, d);
                    // And what they are given.
                    let given = match calls {
                        true => vec![self.out_of(on, false), self.out_of(on, true), result],
                        false => Vec::new(),
                    };
                    for from in of {
                        match calls {
                            true => self.site(Site {
                                func,
                                pc: d.pc,
                                callee: from,
                                args: given.clone(),
                                result,
                                by_the_runtime: true,
                            }),
                            false if is_method && name == "extend" => {
                                let each = self.item_of(from);
                                self.look(on, Look::Into(each));
                            }
                            false if is_method && ["push", "insert"].contains(&name) => {
                                self.look(on, Look::Into(from));
                                self.hangs.entry(on).or_default().push(Where {
                                    is: Kinds::MAP,
                                    from,
                                    to: self.items,
                                });
                            }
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
            // Machine code left there, or right behind it with what it gave. (What is worked out
            // of the operands is known by theirs.)
            let is_left = [d.pc, next].map(|pc| self.left.is_at(func, pc));
            let is_left = is_left.contains(&true);
            let is_worked_out = self.worked.last().is_some_and(|by| by.gives == gives);
            if is_left && !is_worked_out {
                let met = self.met(self.met_next(func, next, d.a));
                gives = self.from(&[gives, met]);
            }
            // What it leaves goes to the register for whoever reads that after
            // the code came together.
            for (r, ty) in typed::writes(d).regs {
                let place = match (d.op, ty) {
                    (Op::ITERNEXT, _) if r == d.a + 3 => {
                        let mut item = turns.get(&d.a).copied().unwrap_or(anything);
                        if is_left {
                            let met = self.met(self.met_next(func, next, r));
                            item = self.from(&[item, met]);
                        }
                        self.leaves.insert((func, d.pc), item);
                        if let Some((list, lay)) = walked.get(&d.a).copied() {
                            self.is_looked_into((func, d.pc), list, Some((next, r)));
                            // What the runs met is written where the loop begins, and in each turn.
                            // A recording is a short stretch of a run, and may lie in a long loop.
                            if let Some(looked) = self.looked.last_mut() {
                                let both = lay.zip(looked.lay).map(|(a, b)| a.join(b));
                                looked.lay = both.or(lay).or(looked.lay);
                            }
                        }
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
                builtins.remove(&r);
                for at in &open {
                    if let Some(tried) = ways.tries.get_mut(*at) {
                        tried.writes.entry(r).or_default().push(place);
                    }
                }
            }
            match (d.op, f.constants.get(d.b_u as usize)) {
                (Op::LOADK, Some(Constant::Str(name))) => _ = texts.insert(d.a, name),
                (Op::LOADG, Some(Constant::Str(name))) => _ = builtins.insert(d.a, name),
                _ => {}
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
                    // Whatever somebody has coughed, or a map of the interpreter's.
                    From::Try(_, caught) if caught == r => self.of_kind(Kinds::ANY),
                    // An error may come from anywhere in what it handles: it finds what was
                    // there where that begins, or was written since.
                    From::Try(at, _) => {
                        let Some(tried) = ways.tries.get_mut(at) else {
                            continue;
                        };
                        let (block, held) = (tried.begins.0, tried.begins.1.get(&r).copied());
                        for place in tried.writes.remove(&r).unwrap_or_default() {
                            self.road(place, to);
                        }
                        match held {
                            Some(place) => place,
                            None => self.at_the_start_of(block, r, ways),
                        }
                    }
                    From::Finally => self.register(func, r),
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
                return self.list(&[self.of_kind(item)]);
            }
            // Lists in a list, of what was in the ones it is given, a number or a key.
            "enumerate" | "entries" | "zip" | "chunks" => {
                let mut each = match name {
                    "enumerate" => vec![self.of_kind(Kinds::INT)],
                    "entries" => vec![self.of_kind(Kinds::TEXT)],
                    _ => Vec::new(),
                };
                each.extend(of.iter().map(|from| self.out_of(*from, false)));
                let inside = self.gathers(&each);
                return self.list(&[inside]);
            }
            "values" => return self.gathers(&[self.any_name]),
            "flatten" => {
                let each = self.item_of(of.first().copied().unwrap_or(NOWHERE));
                let inside = self.item_of(each);
                return self.gathers(&[each, inside]);
            }
            // A new map, with what either of the two has under a name.
            "merge" => return self.from(of),
            // What it is called on, a part of it, or the same in another order.
            "slice" | "reverse" | "repeat" | "copy" | "filter" | "sort" | "sort_by" | "unique" => {
                return of
                    .first()
                    .copied()
                    .unwrap_or_else(|| self.of_kind(Kinds::ANY));
            }
            // One of its items, or null.
            "pop" | "remove" | "first" | "last" | "min" | "max" | "get" | "reduce" => {
                let on = of.first().copied().unwrap_or(NOWHERE);
                let mut from = vec![self.out_of(on, false), self.of_kind(Kinds::NULL)];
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

    /// Where the program puts something into a map under a name that the runtime has a method
    /// of too, a call of that method may be one of what is there: a function's, as any call of
    /// what is in a place. Each such call, with where that is that it's on, and where what it
    /// calls is.
    ///
    /// What the runtime's method gives comes back from such a call only if it may be meant:
    /// where something else than a map comes to it, or a map that has no function there while maps
    /// have such a method ([`Roads::maps_without_a_function`]). Else `p.sum()` of an object would
    /// be a number of whatever kind, as a list's is, and a number is taken for a float. (Null has
    /// no methods. It's there for the result of any function that may end without giving one.)
    fn names_of_both(&mut self) -> Vec<((u32, u32), Place, Place)> {
        let methods = std::mem::take(&mut self.methods);
        let keys = self.literals.iter().flat_map(|(_, keys, _)| keys);
        let put = self.puts.iter().filter_map(|(.., name)| *name);
        let put: BTreeSet<String> = put.map(str::to_string).chain(keys.cloned()).collect();
        let mut all = Vec::new();
        for of in methods {
            if !put.contains(of.name) {
                self.road(of.gives.0, of.gives.1);
                continue;
            }
            if methods::a_map_has(of.name, of.args.len()) {
                self.or_the_method.push((of.on, of.name, of.gives));
            }
            let hangs = self.hangs.entry(of.on).or_default();
            hangs.push(Where {
                is: Kinds::ANY.without(Kinds::MAP.or(Kinds::NULL)),
                from: of.gives.0,
                to: of.gives.1,
            });
            let callee = self.field_of(of.on, of.name);
            self.objects.push((of.at, of.on, of.name));
            let (func, pc) = of.at;
            self.site(Site {
                func,
                pc,
                callee,
                args: of.args,
                result: of.result,
                by_the_runtime: false,
            });
            all.push((of.at, of.on, callee));
        }
        all
    }

    /// The roads of what the runtime's methods give, for the calls of [`Roads::names_of_both`]
    /// that a map comes to with no function under the name, or one that nobody knows the
    /// literal of.
    fn maps_without_a_function(&mut self) -> Vec<(Place, Place)> {
        let is_there = |place: &Place| {
            let held = self.held.get(*place);
            held.is_some_and(|held| held.many || !held.few.is_empty())
        };
        let has_none = |(on, name, _): &(Place, &'f str, _)| {
            let Some(on) = self.held.get(*on) else {
                return true;
            };
            let mut fields = on.records.iter().map(|n| self.fields.get(&(*n, *name)));
            on.any_map || !fields.all(|field| field.is_some_and(is_there))
        };
        let calls = self.or_the_method.iter().filter(|call| has_none(call));
        calls.map(|(.., gives)| *gives).collect()
    }

    /// Let every function, and every kind, go where the roads lead.
    fn go(&mut self) {
        let mut first: BTreeMap<&[String], u32> = BTreeMap::new();
        let all = (0u32..).zip(&self.literals);
        let shapes = all.map(|(n, (_, keys, _))| *first.entry(keys).or_insert(n));
        self.shapes = shapes.collect();
        let mut on_their_way: Vec<(Place, Goes)> = Vec::new();
        for func in (0..self.parts.len() as u32).rev() {
            let made = self.made + func as usize;
            on_their_way.push((made, Goes::Kinds(Kinds::FUNCTION)));
            on_their_way.push((made, Goes::One(func)));
        }
        for (n, kinds) in Kinds::EACH.iter().enumerate() {
            on_their_way.extend(any_of(*kinds).map(|goes| (self.kinds + n, goes)));
        }
        let alone = self.kinds_alone.iter();
        on_their_way.extend(alone.map(|(place, kinds)| (*place, Goes::Kinds(*kinds))));
        for (n, (_, made)) in (0u32..).zip(&self.lists) {
            on_their_way.push((*made, Goes::Kinds(Kinds::LIST)));
            on_their_way.push((*made, Goes::List(n)));
        }
        for (n, (.., place)) in (0u32..).zip(&self.literals) {
            on_their_way.push((*place, Goes::Kinds(Kinds::MAP)));
            on_their_way.push((*place, Goes::Record(n)));
        }
        // What the program reads and never puts there, it has from elsewhere.
        let looks: Vec<Look<'f>> = self.looks.values().flatten().copied().collect();
        let mut put: BTreeSet<Place> = self.to.iter().flatten().copied().collect();
        for look in looks {
            match look {
                Look::Field(name, _) => _ = self.name(name),
                Look::Put(name, _) => _ = put.insert(self.name(name)),
                Look::Into(_) => _ = put.insert(self.items),
                Look::Item(_) => {}
            }
        }
        let read = self.names.values().copied().chain([self.items]);
        let elsewhere = read.filter(|place| !put.contains(place));
        let elsewhere: Vec<Place> = elsewhere.collect();
        for place in elsewhere {
            on_their_way.extend(any_of(Kinds::ANY).map(|goes| (place, goes)));
        }
        self.follow(on_their_way);
        let mut on_their_way = Vec::new();
        for (from, to) in self.maps_without_a_function() {
            self.road_now(from, to, &mut on_their_way);
        }
        for (from, to) in self.unnamed_writes() {
            self.road_now(from, to, &mut on_their_way);
        }
        self.follow(on_their_way);
        // The same of what one literal's maps are asked for. And nothing comes out of a list that
        // nobody puts anything into. A variable often begins with one, and has another by the time
        // somebody reads it. But whoever gets nothing at all may get anything, for all that is known
        // here. That may be new places again.
        loop {
            let fields = self.fields.values().copied();
            let all = fields.chain(self.items_of_lists());
            let empty: Vec<Place> = all.filter(|at| self.kinds_in(*at).is_none()).collect();
            if empty.is_empty() {
                break;
            }
            let anything = |place| any_of(Kinds::ANY).map(move |goes| (place, goes));
            self.follow(empty.into_iter().flat_map(anything).collect());
        }
    }

    /// Where an item goes that is read from a list which the program makes.
    fn items_of_lists(&self) -> impl Iterator<Item = Place> + '_ {
        let lists = |at: &Place| self.held.get(*at).map_or(0, |held| held.lists.len());
        let looks = self.looks.iter().filter(move |(at, _)| lists(at) > 0);
        let looks = looks.flat_map(|(_, looks)| looks);
        looks.filter_map(|look| match look {
            Look::Item(to) => Some(*to),
            _ => None,
        })
    }

    /// What is on its way goes on until nothing is new.
    fn follow(&mut self, mut on_their_way: Vec<(Place, Goes)>) {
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
                        on_their_way.extend(any_of(kinds).map(|goes| (worked.gives, goes)));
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
                Goes::Record(_) | Goes::AnyMap | Goes::List(_) | Goes::AnyList => {
                    for look in self.looks.get(&place).cloned().unwrap_or_default() {
                        if let Some((from, to)) = self.laid(look, goes) {
                            self.road_now(from, to, &mut on_their_way);
                        }
                    }
                }
            }
        }
    }

    /// Which numbers get to each place that the program makes, once it's known where everything
    /// goes. What is worked out of numbers may be a whole one unless one of them is a float for sure,
    /// and what nobody knows may be anything.
    ///
    /// A sum with something that may as well be a text is a number all the same, since the rest are
    /// errors. But a float that gets to such a place, or to one that whatever there is gets to, says
    /// little of the sum: it's as rare there as the texts are, for all that anybody knows.
    fn numbers(&self) -> Vec<Numbers> {
        const WHOLE: Numbers = Numbers {
            whole: true,
            floats: false,
        };
        const FLOATS: Numbers = Numbers {
            whole: false,
            floats: true,
        };
        let mut open: Vec<(Place, Numbers)> = Vec::new();
        let mut begins = |place: Place, kinds: Kinds| {
            // What a run has met it may meet again.
            if kinds != Kinds::ANY && kinds.may_be(Kinds::INT) {
                open.push((place, WHOLE));
            }
            if kinds != Kinds::ANY && kinds.may_be(Kinds::FLOAT) {
                open.push((place, FLOATS));
            }
        };
        for kinds in [Kinds::INT, Kinds::FLOAT] {
            begins(self.of_kind(kinds), kinds);
        }
        self.kinds_alone
            .iter()
            .for_each(|(place, kinds)| begins(*place, *kinds));
        for of in &self.worked {
            match self.kinds_in(of.gives) {
                _ if matches!(of.does, Does::Divide | Does::Part) => begins(of.gives, Kinds::FLOAT),
                Kinds::NUMBER => {}
                kinds => begins(of.gives, kinds),
            }
        }
        let is_a_number = |place: &Place| {
            let kinds = self.kinds_in(*place);
            let or_null = Kinds::NUMBER.or(Kinds::NULL);
            kinds == Kinds::ANY || kinds.or(or_null) == or_null
        };
        let mut made = vec![Numbers::default(); self.held.len()];
        let mut is_whole = vec![false; self.worked.len()];
        loop {
            while let Some((place, of)) = open.pop() {
                let Some(here) = made.get_mut(place).filter(|_| place != NOWHERE) else {
                    continue;
                };
                let is_new = of.whole && !here.whole || of.floats && !here.floats;
                if !is_new {
                    continue;
                }
                here.whole |= of.whole;
                here.floats |= of.floats;
                let on = self.to.get(place).into_iter().flatten();
                open.extend(on.map(|to| (*to, of)));
                let rests = self.rests.get(&place).into_iter().flatten();
                for worked in rests.filter_map(|at| self.worked.get(*at)) {
                    let is_told = is_a_number(&place) && self.kinds_in(place) != Kinds::ANY;
                    let has_floats = of.floats && is_told && worked.of.iter().all(is_a_number);
                    if has_floats || matches!(worked.does, Does::Same | Does::Either) {
                        open.push((worked.gives, of));
                    }
                }
            }
            // The floats are wherever they get to by now, and what isn't one may be whole. That may
            // say it of others in turn.
            let is_a_float = |place: &Place| match self.kinds_in(*place) {
                Kinds::ANY => false,
                kinds if !kinds.may_be(Kinds::INT) => kinds.may_be(Kinds::FLOAT),
                _ => made.get(*place).is_some_and(|made| made.are_floats()),
            };
            for (of, is) in self.worked.iter().zip(&mut is_whole) {
                let is_reckoned = !matches!(of.does, Does::Part | Does::Same | Does::Either);
                let may_be = is_reckoned && self.kinds_in(of.gives) == Kinds::NUMBER;
                if may_be && !*is && !of.of.iter().any(is_a_float) {
                    *is = true;
                    open.push((of.gives, WHOLE));
                }
            }
            if open.is_empty() {
                return made;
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
        on_their_way.extend(held.records.iter().map(|n| (to, Goes::Record(*n))));
        if held.any_map {
            on_their_way.push((to, Goes::AnyMap));
        }
        on_their_way.extend(held.lists.iter().map(|n| (to, Goes::List(*n))));
        if held.any_list {
            on_their_way.push((to, Goes::AnyList));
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
            true => {
                let each = params.flat_map(|to| site.args.iter().map(move |from| (*from, to)));
                roads.extend(each);
            }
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
            Goes::Record(n) => {
                let at = held.records.binary_search(&n).err();
                let at = at.filter(|_| !held.any_map)?;
                if held.records.len() < MOST && has_room(&self.shapes, &held.records, n) {
                    held.records.insert(at, n);
                    return Some(goes);
                }
                held.any_map = true;
                return Some(Goes::AnyMap);
            }
            Goes::List(n) => {
                return one_more(
                    &mut held.lists,
                    &mut held.any_list,
                    n,
                    (goes, Goes::AnyList),
                )
            }
            Goes::AnyMap => return (!std::mem::replace(&mut held.any_map, true)).then_some(goes),
            Goes::AnyList => return (!std::mem::replace(&mut held.any_list, true)).then_some(goes),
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

/// Whether the literals `all`, and the one with the number `n` as well, make maps of no more than
/// [`RECORDS`] shapes.
fn has_room(shapes: &[u32], all: &[u32], n: u32) -> bool {
    let mut seen = [u32::MAX; RECORDS];
    let mut count = 0;
    for one in all.iter().chain([&n]) {
        let shape = shapes.get(*one as usize).copied().unwrap_or(*one);
        if seen[..count].contains(&shape) {
            continue;
        }
        let Some(next) = seen.get_mut(count) else {
            return false;
        };
        *next = shape;
        count += 1;
    }
    true
}

/// Number `n` joins those of a place, which says nothing of any once it has too many.
fn one_more(all: &mut Vec<u32>, any: &mut bool, n: u32, says: (Goes, Goes)) -> Option<Goes> {
    let at = all.binary_search(&n).err().filter(|_| !*any)?;
    if all.len() < MOST {
        all.insert(at, n);
        return Some(says.0);
    }
    *any = true;
    Some(says.1)
}

/// What a value of these kinds brings that comes from nobody knows where.
fn any_of(kinds: Kinds) -> impl Iterator<Item = Goes> {
    let map = kinds.may_be(Kinds::MAP).then_some(Goes::AnyMap);
    let list = kinds.may_be(Kinds::LIST).then_some(Goes::AnyList);
    [Some(Goes::Kinds(kinds)), map, list].into_iter().flatten()
}

/// The methods and functions that put what they are given into a list or a map.
const KEEPS: [&str; 5] = ["push", "insert", "set", "extend", "get"];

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

/// How the lists lie that an instruction looks into, by what the text says of them and by how the
/// runs saw them lie.
///
/// - One way alone says it where the text doesn't, if the lists are the program's `own`. Of one out of
///   data the runs say nothing: wherever there is machine code it has values (decision 0057, section 2).
/// - Where the text says one kind, and that's what they met, it's that. Quotients pass for floats if
///   some lay as such, whether others lay as values or not.
/// - Of anything else nobody can tell what comes next. So it's an open one, and has one form for all.
fn behind_runs(lie: Lie, lay: Lists, own: bool) -> Lie {
    let kinds = [
        (Lists::INTS, Kinds::INT),
        (Lists::FLOATS, Kinds::FLOAT),
        (Lists::BOOLS, Kinds::BOOL),
    ];
    let kind = kinds.into_iter().find(|(one, _)| *one == lay);
    let kind = kind.map(|(_, kind)| kind);
    match lie {
        Lie::Values => lie,
        Lie::One(one) if kind == Some(one) => lie,
        Lie::Mostly(_) if lay.has(Lists::FLOATS) && !lay.has(Lists::INTS.join(Lists::BOOLS)) => lie,
        Lie::Open if lay == Lists::VALUES => Lie::Values,
        Lie::Open => kind.filter(|_| own).map_or(lie, Lie::Met),
        _ => Lie::Open,
    }
}

/// What an instruction on numbers does, if it's one.
fn arithmetic(f: &BcFunction, d: &DecodedInstr) -> Option<Does> {
    let by = || match f.constants.get(d.c as usize) {
        Some(Constant::Int(n)) => Some(*n),
        _ => None,
    };
    Some(match d.op {
        Op::ADD | Op::ADDK => Does::Add,
        Op::DIVK if by().is_some_and(|n| n.unsigned_abs() >= PARTS) => Does::Part,
        // An int to the power of one that isn't below zero is an int.
        Op::POWK if by().is_some_and(|n| n >= 0) => Does::Reckon,
        Op::DIV | Op::DIVK | Op::POW | Op::POWK => Does::Divide,
        Op::SUB | Op::SUBK | Op::MUL | Op::MULK | Op::MOD | Op::MODK => Does::Reckon,
        Op::NEG => Does::Same,
        _ => return None,
    })
}

/// Into so many parts and more a whole number is taken to go with something left.
const PARTS: u64 = 1000;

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
    /// Somewhere inside the `try` that is so many in [`Ways::tries`]: an error, which the
    /// interpreter puts into this register.
    Try(usize, u32),
    /// Somewhere inside a `try` or its catch: whoever comes into its `finally`.
    Finally,
}

/// What an error finds in the registers that was raised in a `try`.
struct Tried {
    /// The pcs that the `try` is from and to.
    from: u32,
    to: u32,
    /// What was written since the block began that it begins in, and where that block is.
    begins: (u32, BTreeMap<u32, Place>),
    /// What it writes into each register.
    writes: BTreeMap<u32, Vec<Place>>,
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
    /// Each `try` that has a catch, in the order that they begin in.
    tries: Vec<Tried>,
}

impl Ways {
    fn of(part: Part<'_>) -> Ways {
        let handlers = part.f.handlers.iter().map(HandlerFlow::of);
        let mut handlers: Vec<HandlerFlow> = handlers.collect();
        handlers.sort_by_key(|h| (h.pc_start, std::cmp::Reverse(h.pc_end)));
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
        let mut tries = Vec::new();
        for h in &handlers {
            if h.finally_pc != RESERVED_U32 {
                come_from
                    .entry(h.finally_pc)
                    .or_default()
                    .push(From::Finally);
            }
            if h.handler_pc != h.finally_pc {
                let from = From::Try(tries.len(), h.catch_reg);
                come_from.entry(h.handler_pc).or_default().push(from);
                tries.push(Tried {
                    from: h.pc_start,
                    to: h.pc_end,
                    begins: (0, BTreeMap::new()),
                    writes: BTreeMap::new(),
                });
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
            tries,
            ..Ways::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::often::Often;
    use cig_native::profile::{self, Profile, Seen};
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
        for (func, f) in (0u32..).zip(functions.iter()) {
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            for d in code.iter().flatten() {
                if let Some(to) = of(&often, func, f, d) {
                    out.push((name(func), to.into_iter().map(name).collect()));
                }
            }
        }
        out
    }

    /// How the lists lie that `f` reads the first item of, as far as `src` says it.
    fn lies_there(src: &str) -> Lie {
        let ast = cigscript::syntax::parse(src).expect("parses");
        let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let func = functions.iter().position(|f| f.name == "f").expect("an f");
        let (_, code) = decode_table(&functions[func].instrs).expect("decodes");
        let mut all = code.iter().flatten();
        let reads = all
            .find(|d| d.op == Op::GETINDEX)
            .expect("it reads an item");
        let often = Often::guessed(&functions);
        often.reach.lies(func as u32, reads.pc)
    }

    /// Whether the last sum or product of `f` has floats in it, for all that `src` shows.
    fn has_floats_there(src: &str) -> bool {
        let ast = cigscript::syntax::parse(src).expect("parses");
        let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let func = functions.iter().position(|f| f.name == "f").expect("an f");
        let (_, code) = decode_table(&functions[func].instrs).expect("decodes");
        let reckons = |d: &&DecodedInstr| matches!(d.op, Op::ADD | Op::MULK);
        let last = code.iter().flatten().rfind(reckons);
        let last = last.expect("it reckons").pc;
        Often::guessed(&functions)
            .reach
            .has_floats(func as u32, last)
    }

    /// A number with a float among those that get to it is taken for one. But where texts get to as
    /// well, or whatever there is, one float that's seen somewhere is no reason for that.
    #[test]
    fn a_float_that_comes_with_texts_says_little_of_a_sum() {
        let sum = "roll s = 0\n  for v in x { s += v }\n  snuff s * 2";
        for (f, calls, has) in [
            ("snuff x * 2", "f(1)", false),
            ("snuff x * 2", "f(1)\nf(0.5)", true),
            ("snuff x * 2", "f(1)\nf(0.5)\nf(null)", true),
            ("snuff x * 2", "f(1)\nf(0.5)\nf(\"a\")", false),
            ("snuff x * 2", "f(json.parse(\"1\"))\nf(0.5)", false),
            (sum, "f([1, 0.5])", true),
            (sum, "f([1, 0.5, \"a\"])", false),
            (sum, "f([1])", false),
        ] {
            let src = format!("pull f(x) {{\n  {f}\n}}\n{calls}\n");
            assert_eq!(has_floats_there(&src), has, "{src}");
        }
    }

    /// An empty list that nobody puts anything into says nothing of those that come to the same
    /// place. Whoever gets only such a one may get anything, as far as anybody knows.
    #[test]
    fn an_empty_list_says_nothing_of_the_others() {
        let floats = Lie::One(Kinds::FLOAT);
        let first = "snuff x[0]";
        for (calls, lie, kinds) in [
            ("f([])\nf([0.5])", floats, "f"),
            (
                "roll v = []\nfor i in 0..3 { v = [0.5] }\nf(v)",
                floats,
                "f",
            ),
            ("roll v = []\nv.push(1)\nf(v)\nf([0.5])", Lie::Open, "if"),
            (
                "roll v = []\nf(v)\nv.push(\"a\")\nf([0.5])",
                Lie::Open,
                "ft",
            ),
            ("f([])", Lie::Open, "?"),
            ("f([])\nf(json.parse(\"[1]\"))", Lie::Open, "?"),
        ] {
            let src = format!("pull f(x) {{\n  {first}\n}}\n{calls}\n");
            assert_eq!(lies_there(&src), lie, "{src}");
            each_gives(&[(first, calls, kinds)]);
        }
    }

    /// Lists from as many places as functions. With one more all lists of the program are one.
    #[test]
    fn lists_from_many_places_are_told_apart() {
        for (n, lie, kinds) in [
            (MOST, Lie::One(Kinds::INT), "i"),
            (MOST + 1, Lie::Open, "it"),
        ] {
            let all: String = (0..n).map(|k| format!("f([{k}])\n")).collect();
            let calls = format!("stick other = [\"a\"]\n{all}");
            let src = format!("pull f(x) {{\n  snuff x[0]\n}}\n{calls}");
            assert_eq!(lies_there(&src), lie, "{n} of them");
            each_gives(&[("snuff x[0]", &calls, kinds)]);
        }
    }

    /// By what is ever put into them. What a builtin gathers out of several places, or out of a map,
    /// lies as values, and whoever gets such a list and one of numbers can't tell.
    #[test]
    fn a_list_lies_by_what_is_in_it_and_by_who_makes_it() {
        let ints = Lie::One(Kinds::INT);
        for (calls, lie) in [
            ("f([1, 2])", ints),
            ("f([0.5])", Lie::One(Kinds::FLOAT)),
            ("f([\"a\"])", Lie::Values),
            ("f([1, 2])\nf([\"a\"])", Lie::Open),
            ("f(json.parse(\"[1]\"))", Lie::Open),
            ("f([3, 1].sort())", ints),
            ("f([1, 2].enumerate()[0])", Lie::Values),
            ("f([1, 2].zip([3, 4])[0])", Lie::Values),
            ("f([1, 2].chunks(1)[0])", Lie::Values),
            ("f({a: 1}.values())", Lie::Values),
            ("f({a: 1}.entries()[0])", Lie::Values),
            ("f([[1], [2]].flatten())", Lie::Values),
            ("f([1, 2])\nf([1, 2].enumerate()[0])", Lie::Open),
            // What a builtin gives that is handed over by its name.
            ("f([\"1\"].map(int))", ints),
            ("f([\"a\"].map(len))", ints),
            ("f([1].map(float))", Lie::One(Kinds::FLOAT)),
            ("f([1].map(str))", Lie::Values),
            ("f([1].map(math.abs))", Lie::Open),
            // Numbers of two kinds from the beginning.
            ("f([1, 0.5])", Lie::Values),
            ("f([1, 0.5])\nf([1, 2])", Lie::Open),
        ] {
            let src = format!("pull f(x) {{\n  snuff x[0]\n}}\n{calls}\n");
            assert_eq!(lies_there(&src), lie, "{src}");
        }
    }

    /// Nobody can say what comes into a list that `g` makes. So it's made as its readers have met such
    /// ones, if they all met one kind, and with values if nobody has met any. If one met whole numbers
    /// and another one fractions, the runtime looks at each list.
    #[test]
    fn a_list_is_made_as_its_readers_have_met_it() {
        let (ints, floats, values) = (Lists::INTS, Lists::FLOATS, Lists::VALUES);
        let goes_over = "roll s = 0\n  for v in x { s += v }\n  snuff s";
        for (reads, met, too, lie) in [
            (goes_over, Some(ints), None, Lie::Met(Kinds::INT)),
            (goes_over, Some(floats), None, Lie::Met(Kinds::FLOAT)),
            (goes_over, Some(ints), Some(ints), Lie::Met(Kinds::INT)),
            (goes_over, Some(ints), Some(floats), Lie::Unknown),
            (goes_over, Some(values), None, Lie::Open),
            (goes_over, Some(ints.join(floats)), None, Lie::Open),
            (goes_over, None, None, Lie::Open),
            ("snuff x[0]", Some(ints), None, Lie::Met(Kinds::INT)),
        ] {
            let src = format!(
                "pull f(x) {{\n  {reads}\n}}\npull h(x) {{\n  {reads}\n}}\npull g(a, b) {{\n  snuff [a, b]\n}}\n\
                 stick data = json.parse(\"[1, 2]\")\nstick l = g(data[0], data[1])\nf(l)\nh(l)\n"
            );
            let ast = cigscript::syntax::parse(&src).expect("parses");
            let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
            let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
            let functions = crate::body::functions(&module);
            let at = |name: &str, ops: &[Op]| {
                let func = functions.iter().position(|f| f.name == name);
                let func = func.expect("it is there");
                let (_, code) = decode_table(&functions[func].instrs).expect("decodes");
                let mut all = code.iter().flatten();
                let at = all.find(|d| ops.contains(&d.op)).expect("there is one").pc;
                (func as u32, at)
            };
            let (maker, made) = at("g", &[Op::LISTOF, Op::NEWLIST]);
            let of = |name: &str, met: Option<Lists>| {
                let (reader, pc) = at(name, &[Op::ITERNEXT, Op::GETINDEX]);
                let mut of = profile::Function::new(reader, profile::Bucket::Reached);
                of.sites.extend(met.map(|lists| profile::Site {
                    pc,
                    seen: Seen::Operands {
                        left: TagSet::LIST,
                        right: TagSet::NONE,
                        lists,
                    },
                }));
                of
            };
            let profile = Profile {
                functions: vec![of("f", met), of("h", too)],
                ..Profile::new([0; 32], 0, 0, 0)
            };
            let functions = crate::body::functions(&module).after(Some(&profile));
            let is = functions.reach().makes(maker, made);
            assert_eq!(is, Some(lie), "{met:?} and {too:?}: {src}");
        }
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

    /// What `f` looks into at each field it names: the name, and the keys of the one
    /// literal that made the map, where one is known.
    fn looks_into(src: &str) -> Vec<String> {
        let ast = cigscript::syntax::parse(src).expect("parses");
        let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let func = functions.iter().position(|f| f.name == "f").expect("an f");
        let of = &functions[func];
        let (_, code) = decode_table(&of.instrs).expect("decodes");
        let all = Often::guessed(&functions);
        let fields = code.iter().flatten().filter_map(|d| {
            let name = match d.op {
                Op::GETFIELD => d.c,
                Op::SETFIELD => d.b_u,
                Op::CALLM | Op::CALLM_L if methods::call_of(of, d).is_some() => d.b_u,
                _ => return None,
            };
            let Some(Constant::Str(name)) = of.constants.get(name as usize) else {
                return None;
            };
            let keys = all.reach.record(func as u32, d.pc);
            let keys = keys.map(|at| all.reach.keys[&at].join(" "));
            Some(format!("{name}: {}", keys.as_deref().unwrap_or("?")))
        });
        fields.collect()
    }

    /// The literals, by their keys, whose maps `f` may give a key that they haven't got, at
    /// each place that puts a value into a map.
    fn may_give_a_key(src: &str) -> Vec<Vec<String>> {
        let ast = cigscript::syntax::parse(src).expect("parses");
        let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let func = functions.iter().position(|f| f.name == "f").expect("an f");
        let (_, code) = decode_table(&functions[func].instrs).expect("decodes");
        let reach = Often::guessed(&functions).reach;
        let puts = |d: &&DecodedInstr| matches!(d.op, Op::SETFIELD | Op::SETINDEX);
        let grown = |d: &DecodedInstr| {
            let by = (func as u32, d.pc);
            let of = reach.keys.iter().filter(|(at, _)| reach.may_grow(by, **at));
            of.map(|(_, keys)| keys.join(" ")).collect()
        };
        code.iter().flatten().filter(puts).map(grown).collect()
    }

    /// The calls of a method by a name of the runtime's in `src`, in the order of the code:
    /// the name, and whom each goes to where that's a function of a map's. `seen` is what each
    /// was called on in some runs.
    fn own(src: &str, seen: Option<Kinds>) -> Vec<String> {
        let ast = cigscript::syntax::parse(src).expect("parses");
        let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let reach = Often::guessed(&functions).reach;
        let own = reach.own(|_, _| seen);
        let mut out = Vec::new();
        for (func, f) in (0u32..).zip(functions.iter()) {
            let (_, code) = decode_table(&f.instrs).expect("decodes");
            for d in code.iter().flatten() {
                if !matches!(d.op, Op::CALLM | Op::CALLM_L) || methods::call_of(f, d).is_some() {
                    continue;
                }
                let to = reach.at(func, d.pc).iter();
                let to: Vec<&str> = to.map(|to| functions[*to as usize].name.as_str()).collect();
                let is_own = own.contains(&(func, d.pc));
                let goes = if is_own {
                    to.join(" ")
                } else {
                    "-".to_string()
                };
                out.push(format!("{}: {goes}", named(f, d)));
            }
        }
        out
    }

    /// A `break` leads through the `finally` around it, and what that has written comes back.
    #[test]
    fn a_function_gives_what_a_finally_has_written() {
        let source = |more: &str| {
            format!("pull f(n) {{\n  roll x = 0\n  while true {{\n    x = 1\n    try {{\n      if n >= 0 {{ break }}\n    }} finally {{\n      x = \"boom\"\n{more}    }}\n    cough \"never\"\n  }}\n  snuff x\n}}\nexhale f(1)\n")
        };
        // Written out for each way, and one block for all, since a function is made in it.
        for more in ["", "      [1].map(pack(y) => y)\n"] {
            assert_eq!(gives(&source(more)), "it", "{more}");
        }
    }

    /// A map may have a function under the name of a method that texts, lists and maps have.
    /// Where the program puts one there, and nothing but a map comes to a call of the name,
    /// that is whom it goes to.
    #[test]
    fn a_method_that_a_map_has_a_function_for_is_that_ones() {
        let made = "pull is(x) {\n  snuff x == 1\n}\nstick o = {contains: is, n: 1}\n";
        let each = |f: &str, calls: &str, seen: Option<Kinds>, goes: &[&str]| {
            let src = format!("{made}pull f(x) {{\n  {f}\n}}\n{calls}\n");
            assert_eq!(own(&src, seen), goes, "{src}");
        };
        let asks = "snuff x.contains(1)";
        each(asks, "f(o)", None, &["contains: is"]);
        // Out of another map, and of one that was made from it.
        each(
            "snuff x.c.contains(1)",
            "f({c: o})",
            None,
            &["contains: is"],
        );
        let merged = "f(o.merge({m: 1}))";
        each(asks, merged, None, &["merge: -", "contains: is"]);
        // A text comes too, or a list. Where it never did in a run, it's the map's.
        for other in ["f(\"a\")", "f([1])", "f(json.parse(\"1\"))"] {
            let calls = format!("f(o)\n{other}");
            each(asks, &calls, None, &["contains: -"]);
            each(asks, &calls, Some(Kinds::MAP), &["contains: is"]);
            each(asks, &calls, Some(Kinds::LIST), &["contains: -"]);
        }
        // Nobody puts a function there: another name, or no map.
        each("snuff x.has(\"n\")", "f(o)", Some(Kinds::MAP), &["has: -"]);
        each(asks, "f([o])", None, &["contains: -"]);
        // With two arguments it's no method of the runtime's, whatever comes.
        each("snuff x.contains(1, 2)", "f(json.parse(\"1\"))", None, &[]);
    }

    /// What comes back from such a call is what the function gives. The runtime's method has a
    /// say only where it may be the one that is called: something else than a map comes, or a map
    /// that may have no function there while maps have such a method.
    #[test]
    fn a_function_of_a_maps_says_alone_what_a_call_of_it_gives() {
        let of = |asks: &str, calls: &str| {
            let two = "pull two(x) {\n  snuff 2\n}\nstick o = {has: two, contains: two}\n";
            gives(&format!("{two}pull f(x) {{\n  snuff {asks}\n}}\n{calls}\n"))
        };
        // Both give a bool where the runtime has them. Texts and lists have the first one, and
        // maps the second.
        let (contains, has) = ("x.contains(1)", "x.has(1)");
        assert_eq!(of(contains, "f(o)"), "i");
        assert_eq!(of(contains, "f(\"a\")"), "b");
        assert_eq!(of(contains, "f([1])"), "b");
        assert_eq!(of(contains, "f(o)\nf(\"a\")"), "bi");
        assert_eq!(of(contains, "f(o)\nf({a: 1})"), "i");
        assert_eq!(of(has, "f(o)"), "i");
        assert_eq!(of(has, "f({a: 1})"), "b");
        assert_eq!(of(has, "f(o)\nf({a: 1})"), "bi");
        // Null has no methods, so nobody means the runtime's.
        assert_eq!(of(has, "f(o)\nf(null)"), "i");
        // Nobody knows what this is.
        for asks in [contains, has] {
            let any = of(asks, "f(json.parse(\"1\"))");
            assert!(any.contains(['?', 'b']), "{asks}: {any}");
        }
        // What is made from `{}` is a map from anywhere here: it may have none under the name.
        let made = |name: &str| {
            let new = format!("roll o = {{}}\n  o.{name} = pack() => 0.5\n  snuff o");
            let asks = format!("pull f(x) {{\n  snuff x.{name}()\n}}");
            gives(&format!("pull new() {{\n  {new}\n}}\n{asks}\nf(new())\n"))
        };
        assert_eq!(made("len"), "if");
        assert_eq!(made("sum"), "f");
        assert_eq!(made("max"), "f");
        // An object's sum is what its function makes of its fields, and a list's a number.
        let object = |x: &str| {
            let sum = "self.sum = pack() => self.x + self.y";
            let new = format!("roll self = {{}}\n  self.x = {x}\n  self.y = 2\n  {sum}");
            let new = format!("pull new() {{\n  {new}\n  snuff self\n}}\n");
            gives(&format!("{new}pull f() {{\n  snuff new().sum()\n}}\nf()\n"))
        };
        assert_eq!(object("1"), "i");
        assert_eq!(object("0.5"), "f");
        assert_eq!(of("x.sum()", "f([1])"), "if");
    }

    #[test]
    fn what_is_caught_may_be_anything() {
        let caught = |then: &str| {
            format!("roll y = null\n  try {{ y = 1 / x }} ashtray e {{ y = {then} }}\n  snuff y")
        };
        for then in ["e", "e.message", "[e][0]"] {
            each_gives(&[(&caught(then), "f(0)", "?")]);
        }
        // What the `try` wrote and the catch didn't is known still.
        each_gives(&[(&caught("7"), "f(0)", "if")]);
    }

    #[test]
    fn an_error_finds_what_was_there_where_its_try_began_and_what_that_wrote() {
        // The place of `y` had a text and a list before.
        let of = |inside: &str, behind: &str| {
            format!(
                "for i in 0..2 {{ stick a = \"a\"\n stick b = [a]\n x = b.len() }}\n  \
                 roll y = 7\n  try {{ {inside} }} ashtray e {{ {behind} }}\n  snuff y"
            )
        };
        for (inside, behind, kinds) in [
            ("cough y", "x = 1", "i"),
            ("y = null\n cough y", "x = 1", "ni"),
            // In a `try` around it, and in one of its own.
            (
                "try { y = 1.5\n cough y } ashtray e { y = true\n cough y }",
                "x = 1",
                "bif",
            ),
            (
                "try { y = 1.5\n cough y } ashtray e { x = 2 }\n cough y",
                "x = 1",
                "if",
            ),
            // In a loop, whose head it comes to again.
            (
                "for i in 0..3 { y = x < i\n if y { cough y } }",
                "y = 1.5",
                "bif",
            ),
        ] {
            each_gives(&[(&of(inside, behind), "f(0)", kinds)]);
        }
    }

    #[test]
    fn a_map_may_get_a_key_where_a_name_is_put_that_its_literal_has_not() {
        let own = "f({a: 1, b: 2})";
        let two = "f({a: 1})\nstick o = {b: 2}";
        for (f, calls, of) in [
            ("x.c = 1", own, vec!["a b"]),
            ("x.b = 1", own, vec![]),
            // A name that the code doesn't say.
            ("x[\"c${1}\"] = 1", own, vec!["a b"]),
            // It gives nothing to the maps of another literal,
            ("x.c = 1", two, vec!["a"]),
            // but it may to any where nobody can say whose maps come there.
            (
                "x.c = 1",
                "f(json.parse(\"{}\"))\nstick o = {b: 2}",
                vec!["b"],
            ),
            // A list has no names.
            ("x[0] = 1", "f([1])\nstick o = {b: 2}", vec![]),
        ] {
            let src = format!("pull f(x) {{\n  {f}\n}}\n{calls}\n");
            assert_eq!(may_give_a_key(&src), [of], "{src}");
        }
    }

    fn each_looks_into(those: &[(&str, &str, &[&str])]) {
        for (f, calls, fields) in those {
            let src = format!("pull f(x) {{\n  {f}\n}}\n{calls}\n");
            assert_eq!(looks_into(&src), *fields, "{src}");
        }
    }

    #[test]
    fn a_field_is_of_the_one_literal_that_made_the_map() {
        each_looks_into(&[
            ("snuff x.b", "f({a: 1, b: 2})", &["b: a b"]),
            ("x.b = 2", "f({a: 1, b: 2})", &["b: a b"]),
            ("snuff x.up(1)", "f({up: pack(n) => n + 1})", &["up: up"]),
            // Of two literals with the same keys the first one stands for both.
            (
                "snuff x.b",
                "f({a: 1, b: 2})\nf({a: 3, b: \"c\"})",
                &["b: a b"],
            ),
            // Out of a list, through another map, a variable and a result.
            ("snuff x[0].b", "f([{a: 1, b: 2}])", &["b: a b"]),
            ("snuff x.o.b", "f({o: {b: 2}})", &["o: o", "b: b"]),
            ("snuff x.b", "roll o = {b: 1}\nf(o)", &["b: b"]),
            (
                "snuff x.b",
                "pull made() {\n  snuff {b: 1}\n}\nf(made())",
                &["b: b"],
            ),
            (
                "for o in x {\n    o.n += 1\n  }",
                "roll all = []\nall.push({n: 1})\nf(all)",
                &["n: n", "n: n"],
            ),
        ]);
    }

    /// Five bodies that are written one below the other have one shape. A place may hold the maps
    /// of as many such literals as there are functions that it may hold.
    #[test]
    fn literals_with_the_same_keys_count_as_one() {
        for (n, field) in [(5, "b: a b"), (MOST, "b: a b"), (MOST + 1, "b: ?")] {
            let all: String = (0..n).map(|k| format!("f({{a: {k}, b: 2}})\n")).collect();
            let src = format!("pull f(x) {{\n  snuff x.b\n}}\n{all}");
            assert_eq!(looks_into(&src), [field], "{n} of them");
        }
        // Each shape twice, and a map beside them that nobody hands to `f`.
        for (n, kinds) in [(RECORDS, "i"), (RECORDS + 1, "it")] {
            let two = |k: usize| format!("f({{b: 1, c{k}: 1}})\nf({{b: 2, c{k}: 1}})\n");
            let all: String = (0..n).map(two).collect();
            let calls = format!("stick other = {{b: \"a\"}}\n{all}");
            each_gives(&[("snuff x.b", &calls, kinds)]);
        }
    }

    #[test]
    fn nothing_is_said_of_a_map_that_may_have_other_keys() {
        let none: &[&str] = &["b: ?"];
        each_looks_into(&[
            ("snuff x.b", "f({a: 1, b: 2})\nf({b: 2})", none),
            // The same keys in another order, and one of two that gets a key more.
            ("snuff x.b", "f({a: 1, b: 2})\nf({b: 2, a: 1})", none),
            (
                "snuff x.b",
                "f({b: 1})\nroll o = {b: 2}\no.c = 3\nf(o)",
                none,
            ),
            ("snuff x.b", "f(json.parse(\"{}\"))", none),
            ("snuff x.b", "f({a: 1})", none),
            // Somebody gives it a key more, or takes one away.
            ("snuff x.b", "roll o = {b: 1}\no.c = 2\nf(o)", none),
            ("snuff x.b", "roll o = {b: 1}\no[\"c${1}\"] = 2\nf(o)", none),
            (
                "snuff x.b",
                "roll o = {a: 1, b: 1}\no.remove(\"a\")\nf(o)",
                none,
            ),
            // The same key twice.
            ("snuff x.b", "f({b: 1, b: 2})", none),
            // A map of two others.
            ("snuff x.b", "f({b: 1}.merge({a: 2}))", none),
        ]);
    }

    #[test]
    fn a_list_has_its_own_items_and_a_map_its_own_fields() {
        let two = "roll texts = [\"a\"]\nroll ints = [1]\nints.push(2)\ntexts.push(\"b\")\n";
        each_gives(&[
            ("snuff x[0]", &format!("{two}f(ints)"), "i"),
            ("snuff x[0]", &format!("{two}f(texts)"), "t"),
            ("snuff x[0]", &format!("{two}f(ints)\nf(texts)"), "it"),
            ("snuff x[0]", &format!("{two}f(ints.slice(0, 1))"), "i"),
            ("snuff x.n", "roll other = {n: \"a\"}\nf({n: 1})", "i"),
            ("snuff x[\"n\"]", "roll other = {n: \"a\"}\nf({n: 1})", "i"),
            ("snuff x[0]", "f([1, 2].map(pack(n) => n * 0.5))", "f"),
        ]);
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

    /// A loop's constants are loaded in front of it. So the key of a write in the loop is in a
    /// register that the loop never writes, and the field has what was put there all the same.
    #[test]
    fn a_key_that_a_register_holds_all_through_is_a_name() {
        let turns = |line: &str, gives: &str| {
            format!(
                "pull f(x) {{\n  roll m = {{n: 0, t: 0}}\n  roll k = \"n\"\n  for i in 0..x {{\n    {line}\n  }}\n  \
                 snuff {gives}\n}}\nf(3)\n"
            )
        };
        for (line, field, kinds) in [
            ("m[\"n\"] = \"x\"", "m.n", "it"),
            ("m[\"n\"] = \"x\"", "m.t", "i"),
            ("m[\"n\"] = null", "m.n", "ni"),
            ("m[k] = 0.5", "m.n", "if"),
            // Two texts, or one that anybody else puts there, are no name.
            ("m[k] = \"x\"\n    k = \"t\"", "m.n", "i"),
            ("m[str(i)] = \"x\"", "m.n", "i"),
        ] {
            let src = turns(line, field);
            assert_eq!(gives(&src), kinds, "{src}");
        }
    }

    /// A map that got a key by `m[k] = v` has no shape, and a field of it no place that a body could
    /// find. Whoever reads one is told so, wherever the map went in between, and nobody else is: a
    /// second version of all that follows is made for each such read of a field that is written.
    #[test]
    fn a_field_of_a_map_that_got_a_key_by_an_index_may_have_no_place() {
        let told = |src: &str| -> String {
            let ast = cigscript::syntax::parse(src).expect("parses");
            let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
            let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
            let functions = crate::body::functions(&module);
            let mut all: Vec<&str> = Vec::new();
            for (func, f) in (0u32..).zip(functions.iter()) {
                let (_, code) = decode_table(&f.instrs).expect("decodes");
                let reads = code.iter().flatten().filter(|d| d.op == Op::GETFIELD);
                let told = reads.filter(|d| functions.reach().may_have_no_place(func, d.pc));
                all.extend(told.filter_map(|d| match f.constants.get(d.c as usize) {
                    Some(Constant::Str(name)) => Some(name.as_str()),
                    _ => None,
                }));
            }
            all.sort_unstable();
            all.dedup();
            all.join(" ")
        };
        for (src, fields) in [
            // The node of a trie that counts, in a function that is given the first one.
            (
                "pull learn(root, word) {\n  roll at = root\n  for x in word {\n    \
                 if not at.has(x) { at[x] = {count: 0} }\n    at = at[x]\n    at.count += 1\n  }\n}\n\
                 stick root = {count: 0, all: 0}\nlearn(root, [\"a\"])\nstick o = {n: 1}\n\
                 exhale root.all, o.n\n",
                "all count",
            ),
            // The code may name the key. It's the way it is put there that takes the shape.
            ("stick m = {n: 1}\nm[\"a\"] = 2\nexhale m.n\n", "n"),
            ("stick m = {n: 1}\nm[\"n\"] = 2\nexhale m.n\n", ""),
            ("stick m = {n: 1}\nm.a = 2\nexhale m.n, m.a\n", ""),
            ("stick m = {n: 1}\nm.set(str(2), 2)\nexhale m.n\n", "n"),
            ("stick m = {}\nm[str(2)] = 2\nm.t = 1\nexhale m.t\n", "t"),
            // What such a map has in it, or a list, is as it was.
            (
                "stick all = {n: 1}\nfor w in [\"a\"] {\n  all[w] = {t: 1}\n  stick one = all[w]\n  \
                 one.t += 1\n}\nexhale all.n\n",
                "n",
            ),
            ("stick l = [1]\nl[0] = {n: 1}\nstick o = l[0]\nexhale o.n\n", ""),
        ] {
            assert_eq!(told(src), fields, "{src}");
        }
    }

    /// Machine code left at an instruction: what the program's text says of it gets what the runs
    /// met there, and so does all that comes of it. Where no record says what that was it may be
    /// anything. The rest is as it was, and so is all where the runs met what the text says.
    #[test]
    fn a_place_that_machine_code_left_may_have_what_the_runs_met_there() {
        let src = "pull g(y) {\n  snuff y\n}\npull f(x) {\n  roll m = {n: 0, t: 0}\n  roll all = []\n  for i in 0..x {\n    \
                   m.t = g(m.n)\n    all.push(m.t + 1)\n  }\n  snuff all[0]\n}\nf(3)\n";
        let ast = cigscript::syntax::parse(src).expect("parses");
        let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let named = |name: &str| functions.iter().position(|f| f.name == name);
        let (f, g) = (named("f").expect("an f"), named("g").expect("a g"));
        let (_, code) = decode_table(&functions[f].instrs).expect("decodes");
        let all = |op: Op| -> Vec<DecodedInstr> {
            let of = code.iter().flatten().filter(|d| d.op == op);
            of.copied().collect()
        };
        let (reads, calls, adds) = (all(Op::GETFIELD), all(Op::CALLF), all(Op::ADDK));
        let ([n, t], [calls], [adds]) = (&reads[..], &calls[..], &adds[..]) else {
            panic!("two fields, a call and a sum: {reads:?} {calls:?} {adds:?}");
        };
        // What the text says of the first field, of what `g` is given and gives, of the second
        // field and what is under its name, of the sum, and of what `f` gives.
        let says = |left: &[(usize, u32)], met: Option<TagSet>| {
            let mut all: BTreeMap<u32, profile::Function> = BTreeMap::new();
            for (func, pc) in left {
                let of = all.entry(*func as u32).or_insert_with(|| {
                    profile::Function::new(*func as u32, profile::Bucket::Reached)
                });
                of.left.push(profile::Left { pc: *pc, count: 1 });
            }
            if let Some(met) = met {
                let of = all.get_mut(&(f as u32)).expect("a mark in f");
                of.sites.push(profile::Site {
                    pc: adds.pc,
                    seen: Seen::Operands {
                        left: met,
                        right: TagSet::NONE,
                        lists: Lists::NONE,
                    },
                });
            }
            let profile = Profile {
                functions: all.into_values().collect(),
                ..Profile::new([0; 32], 0, 0, 0)
            };
            let functions = crate::body::functions(&module).after(Some(&profile));
            let reach = functions.reach();
            let of = |d: &DecodedInstr| said(reach.leaves(f as u32, d.pc));
            let given = said(reach.parameter(g as u32, 0));
            let (under_t, under_n) = (said(reach.name("t")), said(reach.name("n")));
            let result = said(reach.result(f as u32));
            assert_eq!(under_n, "i", "nobody has put anything else there");
            [of(n), given, of(calls), of(t), under_t, of(adds), result].join(" ")
        };
        assert_eq!(says(&[], None), "i i i i i i i");
        for left in [n.pc, n.pc + n.width] {
            let now = says(&[(f, left)], None);
            // (Whatever a number is added to is one, or there's an error.)
            assert_eq!(now, "? ? ? ? ? if if", "left at {left}");
        }
        // The sum behind it says what the runs met in the second field.
        let ints = TagSet::INT;
        for left in [t.pc, t.pc + t.width] {
            assert_eq!(says(&[(f, left)], Some(ints)), "i i i i i i i", "{left}");
            let now = says(&[(f, left)], Some(ints.join(TagSet::FLOAT)));
            assert_eq!(now, "i i i if i if if", "left at {left}");
            // (There's no sum of a text and an int.)
            let now = says(&[(f, left)], Some(ints.join(TagSet::STR)));
            assert_eq!(now, "i i i it i i i", "left at {left}");
        }
        // At the sum itself it's one of its operands, and what it gives.
        let now = says(&[(f, adds.pc)], Some(ints.join(TagSet::FLOAT)));
        assert_eq!(now, "i i i if i if if");
        // A mark at a pc that the function hasn't got says nothing, and one where a function
        // begins says that anything may come in.
        assert_eq!(says(&[(g, 60_000)], None), "i i i i i i i");
        assert_eq!(says(&[(g, 0)], None), "i ? ? ? ? if if");
    }

    /// Of a list that the text says nothing of the turns of a `for` say how it lay, or the place where the
    /// loop begins, whichever a recording came to. Of one out of data no record says anything, unless it
    /// had values.
    #[test]
    fn a_loop_goes_by_what_its_turns_have_met() {
        let (ints, floats, values) = (Lists::INTS, Lists::FLOATS, Lists::VALUES);
        let met = Lie::Met(Kinds::FLOAT);
        let own = "stick own = []\nown.push(json.parse(\"1\"))\nf(own)";
        let data = "f(json.parse(\"[1]\"))";
        for (calls, begins, turns, lie) in [
            (own, None, Some(floats), met),
            (own, Some(floats), None, met),
            (own, Some(floats), Some(floats), met),
            (own, Some(ints), Some(floats), Lie::Open),
            (own, None, Some(values), Lie::Values),
            (own, None, None, Lie::Unknown),
            (data, Some(floats), Some(floats), Lie::Open),
            (data, None, Some(values), Lie::Values),
        ] {
            let src = format!(
                "pull f(x) {{\n  roll s = 0\n  for v in x {{ s += v }}\n  snuff s\n}}\n{calls}\n"
            );
            let ast = cigscript::syntax::parse(&src).expect("parses");
            let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
            let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
            let functions = crate::body::functions(&module);
            let func = functions.iter().position(|f| f.name == "f").expect("an f");
            let (_, code) = decode_table(&functions[func].instrs).expect("decodes");
            let at = |op: Op| {
                let mut all = code.iter().flatten();
                all.find(|d| d.op == op).expect("there is one").pc
            };
            let site = |op: Op, left: TagSet, lists: Lists| {
                let (pc, right) = (at(op), TagSet::NONE);
                profile::Site {
                    pc,
                    seen: Seen::Operands { left, right, lists },
                }
            };
            let mut of = profile::Function::new(func as u32, profile::Bucket::Reached);
            of.sites
                .extend(begins.map(|lists| site(Op::ITERPREP, TagSet::LIST, lists)));
            of.sites
                .extend(turns.map(|lists| site(Op::ITERNEXT, TagSet::LIST, lists)));
            of.sites.push(site(Op::ADD, TagSet::FLOAT, Lists::NONE));
            let profile = Profile {
                functions: vec![of],
                ..Profile::new([0; 32], 0, 0, 0)
            };
            let functions = crate::body::functions(&module).after(Some(&profile));
            let is = functions.reach().lies(func as u32, at(Op::ITERNEXT));
            assert_eq!(is, lie, "{begins:?} and {turns:?}: {src}");
        }
    }

    /// A function that lost a way into its machine code is in doubt as a whole, wherever in it machine
    /// code left: a loop asks for the kinds of all its registers at once, and a sum that is only given
    /// back at the end has no record that would say which one it was. A record adds to what the text
    /// says. What the text says of another function stays, and so it is where nothing was lost.
    #[test]
    fn a_function_that_lost_a_way_in_is_in_doubt_as_a_whole() {
        let src = "pull f(x) {\n  roll m = {n: 0}\n  roll s = 0\n  for i in 0..x {\n    s += m.n\n  }\n  \
                   snuff s\n}\npull g(x) {\n  roll m = {n: 0}\n  snuff m.n + x\n}\nf(3)\ng(4)\n";
        let ast = cigscript::syntax::parse(src).expect("parses");
        let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
        let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
        let functions = crate::body::functions(&module);
        let named = |name: &str| functions.iter().position(|f| f.name == name);
        let (f, g) = (named("f").expect("an f"), named("g").expect("a g"));
        let one = |func: usize, op: Op| {
            let (_, code) = decode_table(&functions[func].instrs).expect("decodes");
            let mut all = code.into_iter().flatten().filter(|d| d.op == op);
            all.next().expect("there is one")
        };
        let (reads, adds, reads_too) =
            (one(f, Op::GETFIELD), one(f, Op::ADD), one(g, Op::GETFIELD));
        // What each function is given and gives, what its field has, whether anybody says which
        // literal made the map, and of `f` what the sum is where its loop begins a turn.
        let says = |lost: u8, closed: Vec<u32>, met: Option<TagSet>| {
            let mut of = profile::Function::new(f as u32, profile::Bucket::Reached);
            (of.lost, of.closed) = (lost, closed);
            of.sites.extend(met.map(|left| profile::Site {
                pc: adds.pc,
                seen: Seen::Operands {
                    left,
                    right: TagSet::INT,
                    lists: Lists::NONE,
                },
            }));
            let profile = Profile {
                functions: vec![of],
                ..Profile::new([0; 32], 0, 0, 0)
            };
            let functions = crate::body::functions(&module).after(Some(&profile));
            let reach = functions.reach();
            let of = |func: usize, d: &DecodedInstr| {
                let func = func as u32;
                let known = reach.record(func, d.pc).is_some();
                [
                    said(reach.parameter(func, 0)),
                    said(reach.result(func)),
                    said(reach.leaves(func, d.pc)),
                    known.to_string(),
                ]
                .join(" ")
            };
            // (The block that the read is in, which is the loop's.)
            let before = reach.starts.range(..=(f as u32, reads.pc, u32::MAX));
            let mut before = before.rev().filter(|((_, _, r), _)| *r == adds.a);
            let turn = before
                .next()
                .map_or(String::new(), |(_, kinds)| said(*kinds));
            let is_there = !reach.may_have_no_place(f as u32, reads.pc);
            [of(f, &reads), turn, is_there.to_string(), of(g, &reads_too)].join(" | ")
        };
        let other = "i i i true";
        assert_eq!(
            says(0, vec![], None),
            format!("i i i true | i | true | {other}")
        );
        for (lost, closed) in [(1, vec![]), (0, vec![reads.pc]), (2, vec![reads.pc])] {
            let now = says(lost, closed.clone(), None);
            assert_eq!(now, format!("? ? ? false | ? | false | {other}"));
            // The sum has a record, and the field is what goes into it.
            let now = says(lost, closed, Some(TagSet::INT.join(TagSet::FLOAT)));
            assert_eq!(now, format!("? ? i false | if | false | {other}"));
        }
    }

    /// Runs have met a list where machine code left. Then it is the one that the text says: what
    /// is read of it next is what is in there, and not in any list of the program. A map may have
    /// been another one there, which has its fields elsewhere. But what is under a name is what the
    /// text says.
    #[test]
    fn a_list_that_is_read_where_machine_code_left_is_the_same_one() {
        let after = |src: &str, op: Op, n: usize, met: Option<TagSet>| {
            let ast = cigscript::syntax::parse(src).expect("parses");
            let bytes = cigscript::lower::module_bytes(&ast, "").expect("lowers");
            let module = cigscript::cig_bytecode::parse_module(&bytes).expect("reads");
            let functions = crate::body::functions(&module);
            let f = functions.iter().position(|f| f.name == "f").expect("an f");
            let (_, code) = decode_table(&functions[f].instrs).expect("decodes");
            let mut of = profile::Function::new(f as u32, profile::Bucket::Reached);
            if let Some(d) = code.iter().flatten().filter(|d| d.op == op).nth(n) {
                of.left.push(profile::Left { pc: d.pc, count: 1 });
                of.sites.extend(met.map(|left| profile::Site {
                    pc: d.pc,
                    seen: Seen::Operands {
                        left,
                        right: TagSet::INT,
                        lists: Lists::NONE,
                    },
                }));
            }
            let profile = Profile {
                functions: vec![of],
                ..Profile::new([0; 32], 0, 0, 0)
            };
            let functions = crate::body::functions(&module).after(Some(&profile));
            let reach = functions.reach();
            let known = reach.records.keys().filter(|(func, _)| *func == f as u32);
            (said(reach.result(f as u32)), known.count())
        };
        let lists = "pull f(x) {\n  roll a = x[0]\n  roll b = x[1]\n  snuff b\n}\nf([0.5, 1.5])\n\
                     roll other = [\"t\", 1]\nexhale other[0]\n";
        let (index, list) = (Op::GETINDEX, TagSet::LIST);
        assert_eq!(after(lists, index, 9, None).0, "f", "no mark at all");
        assert_eq!(after(lists, index, 0, Some(list)).0, "f");
        assert_eq!(
            after(lists, index, 0, None).0,
            "?",
            "it may have been a map"
        );
        assert_eq!(
            after(lists, index, 1, Some(list)).0,
            "?",
            "nobody says what it gave"
        );
        let maps = "pull f(x) {\n  roll a = x.n\n  roll b = x.t\n  snuff b\n}\nf({n: 1, t: 0.5})\n";
        let known = |n: usize| after(maps, Op::GETFIELD, n, None);
        assert_eq!(known(9), ("f".to_string(), 2), "both of the one literal");
        assert_eq!(known(0), ("f".to_string(), 0), "neither is any more");
        assert_eq!(known(1).1, 1, "the first was asked before");
    }

    #[test]
    fn a_field_has_what_anybody_put_under_its_name() {
        each_gives(&[
            ("snuff x.n", "f({n: 1})", "i"),
            // Another map is another, as long as nobody hands it to `f`.
            ("snuff x.n", "f({n: 1})\nstick other = {n: \"a\"}", "i"),
            (
                "snuff x.n",
                "f({n: 1})\nstick other = {n: \"a\"}\nf(other)",
                "it",
            ),
            ("snuff x.n", "stick m = {n: 1}\nm.n = null\nf(m)", "ni"),
            // Nobody puts one there, so what there is comes from elsewhere.
            ("snuff x.n", "f({m: 1})", "?"),
            ("snuff x.n", "f(json.parse(\"{}\"))", "?"),
            // Of a map from elsewhere the program's own maps say nothing, nor its
            // lists of what is in there.
            (
                "snuff x.n",
                "stick own = {n: 1}\nf(json.parse(\"{}\"))",
                "?",
            ),
            ("snuff x.n", "f({n: 1})\nf(json.parse(\"{}\"))", "?"),
            (
                "snuff x.l[0]",
                "stick own = {l: [1]}\nf(json.parse(\"{}\"))",
                "?",
            ),
            ("snuff x[0]", "stick own = [1]\nf(json.parse(\"[]\"))", "?"),
        ]);
    }

    #[test]
    fn an_item_comes_out_of_a_list_and_a_letter_out_of_a_text() {
        each_gives(&[
            ("snuff x[0]", "f([1, 2])", "i"),
            ("snuff x[0]", "f(\"ab\")", "t"),
            ("snuff x[0]", "f([1])\nstick other = [\"a\"]", "i"),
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
        // Each map that the code makes in another place is one, and each of its names.
        let maps = "stick o = { go: one, run: both }\nroll p = { a: 1 }\np.go = other\np[\"stay\"] = third\no.go(1)\no.run(1, 2)\no.stay(1)\no.gone(1)\n";
        assert_eq!(of_four(maps), [vec!["one"], vec!["both"], vec![], vec![]]);
        let same = "roll o = { go: one }\nroll p = o\np.go = other\np[\"stay\"] = third\no.go(1)\no.stay(1)\n";
        assert_eq!(of_four(same), [vec!["one", "other"], vec!["third"]]);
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
        assert_eq!(of_four(items), [["other"], ["one"]]);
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
