// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Which stores can't close a ring: what is put somewhere never leads back there.
//!
//! The runtime lets go of lists and maps that hold one another and that nobody else has (cig's
//! decision 0050). So whoever puts one into another asks whether that may have closed such a
//! ring, and machine code asks it at each store. Most programs put rows into tables and never a
//! table into a row. This finds the stores that are like that, and nothing is asked there.
//!
//! It goes by the place in the code that makes a list or a map, as the rest of this analysis
//! does: all that one literal makes are one to it. What each has in it is followed from there.
//! If a list of this place has maps of that one, and no map of that one leads to a list of this
//! place, no ring has both of them.
//!
//! **Of what it doesn't know it says nothing.** The other analysis takes all lists for one where
//! many come together, which is good enough for a price. Here each keeps its own, and what comes from
//! elsewhere is a maker by itself: who has been given to somebody unknown may be in it, and may
//! come back out of it.
//!
//! **If it's wrong, a ring stays until the run is over,** and nothing else comes of it. No look
//! goes by what isn't there, and a list that says that it leads nowhere, though something was put
//! into it here, is on no ring by that.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cigscript::cig_bytecode::opcode::Op;

use super::{Does, Kinds, Look, Place, Roads, NOWHERE};

/// What can't be part of a ring.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Apart {
    /// The stores that close none, by the function each is in and its pc.
    pub(super) stores: BTreeSet<(u32, u32)>,
}

/// A function that the program reads for what goes where, and what it has to say to this alone.
#[derive(Default)]
pub(super) struct Noted<'f> {
    /// Each store into a list or a map that is there: where that one is, and what it gets.
    pub(super) stores: Vec<((u32, u32), Place, Place)>,
    /// What somebody gets who may keep it, and give it to anybody.
    pub(super) kept: Vec<Place>,
    /// The maps that begin with nothing in them, or with what may be under one name twice.
    empties: Vec<Place>,
    looks: Vec<(Place, Look<'f>)>,
    calls: Vec<Library<'f>>,
}

/// A call of one of the runtime's functions, or of a method by a name that it has one under.
pub(super) struct Library<'f> {
    pub(super) name: &'f str,
    pub(super) calls_back: bool,
    /// What it's called with, the receiver first.
    pub(super) of: Vec<Place>,
    /// What the functions give that it calls.
    pub(super) result: Place,
    /// What the runtime's own gives, as far as the other analysis says, and whatever comes of the
    /// call.
    pub(super) by_the_library: Place,
    pub(super) gives: Place,
}

/// Whether what the instruction reads is somebody's after it that this doesn't follow.
pub(super) fn gives_away(op: Op) -> bool {
    matches!(
        op,
        Op::THROW | Op::PACK | Op::CHAIN_MAKE | Op::BURN_ENTER | Op::BURN_OP | Op::COMP_ENTER
    )
}

impl<'f> Roads<'f> {
    /// A map that begins with nothing in it, or with these `values`.
    pub(super) fn empty_map(&mut self, values: &[Place]) -> Place {
        let made = self.from(&[self.of_kind(Kinds::MAP)]);
        self.noted.empties.push(made);
        let into = values.iter().map(|from| (made, Look::Into(*from)));
        self.noted.looks.extend(into);
        made
    }

    pub(super) fn notes_a_call(&mut self, call: Library<'f>) {
        if call.name == "values" {
            // (The other analysis has them from all that is under any name.)
            if let (Some(on), Some((items, _))) = (call.of.first(), self.lists.last()) {
                self.noted.looks.push((*on, Look::Item(*items)));
            }
        }
        self.noted.calls.push(call);
    }

    /// How many roads lead away from each place so far. The others are laid by what was found out,
    /// and that is less than what this finds.
    pub(super) fn laid_so_far(&self) -> Vec<usize> {
        self.to.iter().map(Vec::len).collect()
    }

    /// What can't be part of a ring. `laid` is what [`Roads::laid_so_far`] said when the code was read.
    pub(super) fn apart(&self, laid: &[usize]) -> Apart {
        let mut hanging = Hanging::of(self, laid);
        match hanging.goes_on() {
            true => hanging.apart(),
            false => Apart::default(),
        }
    }
}

/// The makers of what comes from nobody knows where, and of data that a file or the like has.
const ELSEWHERE: usize = 0;
const DATA: usize = 1;

/// So many times somebody may come to a place. In a program where that's more nothing is said.
/// (A script of 20,000 lines has 380,000.)
const MOST: usize = 1 << 22;

struct Hanging<'r, 'f> {
    roads: &'r Roads<'f>,
    laid: &'r [usize],
    /// Which places are everybody's to the other analysis: what is under some name, or in some list.
    common: Vec<bool>,
    /// Where anything may be, as far as the other analysis says, and where this one knows better.
    unknown: BTreeSet<Place>,
    known: BTreeSet<Place>,
    /// For each place the makers whose lists, maps or functions may be there, in order, and how many
    /// that are in all. (Mostly it's one or two.)
    there: Vec<Vec<u32>>,
    many: usize,
    /// The roads that are laid here.
    to: Vec<Vec<Place>>,
    looks: BTreeMap<Place, Vec<Look<'f>>>,
    /// What the maps of each maker have under a name, and what its lists and maps have without one.
    inside: BTreeMap<(usize, Option<&'f str>), Place>,
    /// All of that, for each maker.
    all: Vec<Place>,
    /// Where the makers begin that are lists, map literals, and maps that begin empty. The functions
    /// come before them.
    lists: usize,
    literals: usize,
    empties: usize,
    makers: usize,
    /// The makers whose lists or maps somebody unknown has. Anybody unknown may have one then, and may
    /// have put anything into it: it's one of theirs, wherever it is.
    theirs: Vec<bool>,
    /// Where the lists, the maps or the functions of each maker are.
    places: Vec<Vec<Place>>,
    /// Who is on the way to a place. Whoever goes to somebody unknown is the first.
    on: VecDeque<(Place, u32)>,
}

impl<'r, 'f> Hanging<'r, 'f> {
    fn of(roads: &'r Roads<'f>, laid: &'r [usize]) -> Hanging<'r, 'f> {
        let lists = DATA + 1 + roads.parts.len();
        let literals = lists + roads.lists.len();
        let empties = literals + roads.literals.len();
        let makers = empties + roads.noted.empties.len();
        let mut common = vec![false; roads.to.len()];
        let names = roads.names.values().copied();
        for place in names.chain([roads.items, roads.any_name, roads.out_of_one]) {
            common[place] = true;
        }
        let anything = roads.of_kind(Kinds::ANY);
        let from_there = roads.to.get(anything).into_iter().flatten();
        let mut all = Hanging {
            roads,
            laid,
            common,
            unknown: from_there.take(laid[anything]).copied().collect(),
            known: BTreeSet::new(),
            there: vec![Vec::new(); roads.to.len()],
            many: 0,
            to: vec![Vec::new(); roads.to.len()],
            looks: BTreeMap::new(),
            inside: BTreeMap::new(),
            all: Vec::with_capacity(makers),
            lists,
            literals,
            empties,
            makers,
            theirs: vec![false; makers],
            places: vec![Vec::new(); makers],
            on: VecDeque::new(),
        };
        all.begins();
        all
    }

    /// What is there from the beginning.
    fn begins(&mut self) {
        let roads = self.roads;
        let anything = roads.of_kind(Kinds::ANY);
        for (place, look) in &roads.noted.looks {
            self.looks.entry(*place).or_default().push(*look);
        }
        for _ in 0..self.makers {
            let all = self.place();
            self.all.push(all);
        }
        let (kept, data) = (self.all[ELSEWHERE], self.all[DATA]);
        self.is_made(anything, ELSEWHERE);
        self.is_made(kept, ELSEWHERE);
        self.is_made(data, DATA);
        self.road(kept, anything);
        for from in &roads.noted.kept {
            self.road(*from, kept);
        }
        for func in 0..roads.parts.len() {
            self.is_made(roads.made + func, DATA + 1 + func);
        }
        for (n, (items, made)) in roads.lists.iter().enumerate() {
            let maker = self.lists + n;
            self.inside.insert((maker, None), *items);
            self.road(*items, self.all[maker]);
            self.is_made(*made, maker);
        }
        for ((n, name), place) in &roads.fields {
            let maker = self.literals + *n as usize;
            self.inside.insert((maker, Some(name)), *place);
            self.road(*place, self.all[maker]);
        }
        for (n, (.., made)) in roads.literals.iter().enumerate() {
            self.is_made(*made, self.literals + n);
        }
        for (n, made) in roads.noted.empties.iter().enumerate() {
            self.is_made(*made, self.empties + n);
        }
        // What two lists are joined to is taken for either.
        for worked in roads.worked.iter().filter(|w| w.does == Does::Add) {
            for from in &worked.of {
                self.road(*from, worked.gives);
            }
        }
        for call in &roads.noted.calls {
            self.calls(call, data);
        }
    }

    /// What the runtime's functions keep and give, as far as the other analysis doesn't say it.
    fn calls(&mut self, call: &Library<'f>, data: Place) {
        let on = call.of.first().copied().unwrap_or(NOWHERE);
        let args = call.of.get(1..).unwrap_or_default();
        let (by, gives) = (call.by_the_library, call.gives);
        // (Where some map has a function under the name, the other analysis finds out first who is
        // meant.)
        self.road(by, gives);
        match call.name {
            // The receiver.
            "push" | "insert" | "set" => {
                self.known.insert(by);
                self.road(on, gives);
                if let ("set", Some(from)) = (call.name, args.get(1)) {
                    self.look(on, Look::Into(*from));
                }
            }
            "extend" => {
                self.known.insert(by);
                self.road(on, gives);
            }
            "find" if call.calls_back => {
                self.known.insert(by);
                self.look(on, Look::Item(gives));
            }
            "reduce" => {
                self.road(call.result, gives);
                for from in args {
                    self.road(*from, call.result);
                }
            }
            // Nothing that can have anything in it, or numbers.
            "each" | "any" | "all" | "assert" | "exit" | "counts" => _ = self.known.insert(by),
            // What a module's function gives is new, or something that it was given.
            name if name.contains('.') && !call.calls_back && self.unknown.contains(&by) => {
                self.known.insert(by);
                self.road(data, gives);
                for from in &call.of {
                    self.road(*from, gives);
                }
            }
            _ if self.unknown.contains(&by) => {
                let kept = self.all[ELSEWHERE];
                for from in call.of.iter().chain([&call.result]) {
                    self.road(*from, kept);
                }
            }
            _ => {}
        }
    }

    fn place(&mut self) -> Place {
        self.to.push(Vec::new());
        self.common.push(false);
        self.there.push(Vec::new());
        self.to.len() - 1
    }

    fn is_made(&mut self, place: Place, maker: usize) {
        if place != NOWHERE {
            self.goes(maker as u32, place);
        }
    }

    /// Whether `maker` goes on from this place. (A function that came to somebody unknown is known
    /// there and no further. Whatever comes from them is called with anything, and gives anything.)
    fn passes(&self, place: Place, maker: u32) -> bool {
        place != self.all[ELSEWHERE] || maker as usize == ELSEWHERE
    }

    fn goes(&mut self, maker: u32, place: Place) {
        let maker = match self.theirs[maker as usize] {
            true => ELSEWHERE as u32,
            false => maker,
        };
        if self.there[place].binary_search(&maker).is_ok() {
            return;
        }
        match place == self.all[ELSEWHERE] {
            true => self.on.push_front((place, maker)),
            false => self.on.push_back((place, maker)),
        }
    }

    /// A road that begins here. What is in `from` already goes along.
    fn road(&mut self, from: Place, to: Place) {
        if from == NOWHERE || to == NOWHERE || from == to {
            return;
        }
        self.to[from].push(to);
        for n in 0..self.there[from].len() {
            let maker = self.there[from][n];
            if self.passes(from, maker) {
                self.goes(maker, to);
            }
        }
    }

    fn look(&mut self, at: Place, look: Look<'f>) {
        if at != NOWHERE {
            self.looks.entry(at).or_default().push(look);
        }
    }

    /// What the lists or maps of `maker` have under this name, or without one.
    fn inside(&mut self, maker: usize, name: Option<&'f str>) -> Place {
        let all = self.all[maker];
        if maker <= DATA {
            return all;
        }
        if let Some(place) = self.inside.get(&(maker, name)) {
            return *place;
        }
        let place = self.place();
        self.inside.insert((maker, name), place);
        self.road(place, all);
        place
    }

    /// Everybody goes where the roads lead. Whether all of them got there.
    fn goes_on(&mut self) -> bool {
        let roads = self.roads;
        let anything = roads.of_kind(Kinds::ANY);
        while let Some((place, maker)) = self.on.pop_front() {
            if self.theirs[maker as usize] {
                // It wasn't when it was sent.
                self.goes(maker, place);
                continue;
            }
            let Err(at) = self.there[place].binary_search(&maker) else {
                continue;
            };
            self.there[place].insert(at, maker);
            self.places[maker as usize].push(place);
            self.many += 1;
            if self.many > MOST {
                return false;
            }
            let is_common = self.common[place];
            let laid = self.laid.get(place).copied().unwrap_or(0);
            let from_there = roads.to.get(place).into_iter().flatten().take(laid);
            for to in from_there.filter(|_| !is_common) {
                let is_known = place == anything && self.known.contains(to);
                if !is_known && !self.common[*to] {
                    self.goes(maker, *to);
                }
            }
            if self.passes(place, maker) {
                for n in 0..self.to[place].len() {
                    self.goes(maker, self.to[place][n]);
                }
            }
            self.comes(maker as usize, place);
        }
        true
    }

    /// Something that `maker` made has come to `place`.
    fn comes(&mut self, maker: usize, place: Place) {
        let roads = self.roads;
        let (kept, anything) = (self.all[ELSEWHERE], roads.of_kind(Kinds::ANY));
        if (DATA + 1..self.lists).contains(&maker) {
            let func = (maker - DATA - 1) as u32;
            for at in roads.called.get(&place).into_iter().flatten() {
                for (from, to) in roads.roads_of(*at, func) {
                    self.road(from, to);
                }
            }
            if place == kept {
                // Whoever has it may call it, with anything.
                for n in 0..roads.arity(func) {
                    self.road(anything, roads.parameter(func, n));
                }
                self.road(roads.results + func as usize, kept);
            }
            return;
        }
        if place == kept && maker != ELSEWHERE {
            // Whoever has it can take out what is in it, and put something else there. From here on
            // it's one of theirs, also where it has been all along.
            self.road(self.all[maker], kept);
            self.theirs[maker] = true;
            for place in std::mem::take(&mut self.places[maker]) {
                self.goes(ELSEWHERE as u32, place);
            }
            return;
        }
        if maker == ELSEWHERE {
            // It may be a function that nobody knows.
            for at in roads.called.get(&place).into_iter().flatten() {
                let Some(site) = roads.sites.get(*at) else {
                    continue;
                };
                for from in &site.args {
                    self.road(*from, kept);
                }
                self.road(anything, site.result);
            }
        }
        let own = self.looks.get(&place).cloned().unwrap_or_default();
        let looks = roads.looks.get(&place).into_iter().flatten().copied();
        for look in looks.chain(own) {
            self.looked(maker, look);
        }
    }

    /// `look` is done with a list or a map that `maker` made.
    fn looked(&mut self, maker: usize, look: Look<'f>) {
        let is_list = (self.lists..self.literals).contains(&maker);
        match look {
            Look::Item(to) => self.road(self.all[maker], to),
            Look::Into(from) => {
                let place = self.inside(maker, None);
                self.road(from, place);
            }
            Look::Field(..) | Look::Put(..) if is_list => {}
            Look::Field(name, to) => {
                let (named, unnamed) = (self.inside(maker, Some(name)), self.inside(maker, None));
                self.road(named, to);
                self.road(unnamed, to);
            }
            Look::Put(name, from) => {
                let place = self.inside(maker, Some(name));
                self.road(from, place);
            }
        }
    }

    /// The makers of what is in `place`.
    fn makers_in(&self, place: Place) -> impl Iterator<Item = usize> + '_ {
        self.there[place].iter().map(|maker| *maker as usize)
    }

    /// Whom the things of each maker lead to right away.
    fn leads_to(&self) -> Vec<Vec<usize>> {
        let roads = self.roads;
        let of = |maker: usize| {
            if !(DATA + 1..self.lists).contains(&maker) {
                return self.makers_in(self.all[maker]).collect();
            }
            let func = (maker - DATA - 1) as u32;
            let many = roads
                .parts
                .get(func as usize)
                .map_or(0, |part| part.f.upvalues.len());
            let captured = (0..many as u32).filter_map(|up| roads.captured(func, up));
            let places = captured.filter_map(|of| roads.variables.get(&of));
            places.flat_map(|place| self.makers_in(*place)).collect()
        };
        (0..self.makers).map(of).collect()
    }

    fn apart(&self) -> Apart {
        let rings = together(&self.leads_to());
        let roads = self.roads;
        let can_have_others = Kinds::LIST
            .or(Kinds::MAP)
            .or(Kinds::FUNCTION)
            .or(Kinds::ELSE);
        let closes_none = |(_, to, given): &&((u32, u32), Place, Place)| -> bool {
            if self.there[*given].is_empty() {
                // Nobody knows who made it, if it's a list or a map at all.
                return !roads.kinds_in(*given).may_be(can_have_others);
            }
            let is_one = |maker: &usize| !(DATA + 1..self.lists).contains(maker);
            let to = self.makers_in(*to).filter(is_one);
            let to: BTreeSet<usize> = to.map(|maker| rings[maker]).collect();
            let leads_back = |maker: usize| to.contains(&rings[maker]);
            !to.is_empty() && !self.makers_in(*given).any(leads_back)
        };
        // (A `push` of two things is one instruction, and so is an `insert` with its place.)
        let all = roads.noted.stores.iter();
        let some = all.clone().filter(|store| !closes_none(store));
        let some: BTreeSet<(u32, u32)> = some.map(|(at, ..)| *at).collect();
        let all = all.map(|(at, ..)| *at);
        Apart {
            stores: all.filter(|at| !some.contains(at)).collect(),
        }
    }
}

/// For each of these, which lead to one another as `to` says, a number that it shares with all that
/// it's on a ring with.
fn together(to: &[Vec<usize>]) -> Vec<usize> {
    const NONE: usize = usize::MAX;
    let many = to.len();
    let (mut number, mut low, mut ring) = (vec![NONE; many], vec![0; many], vec![NONE; many]);
    let (mut open, mut next, mut rings) = (Vec::new(), 0, 0);
    for first in 0..many {
        if number[first] != NONE {
            continue;
        }
        let mut way = vec![(first, 0)];
        while let Some((at, n)) = way.pop() {
            if n == 0 {
                (number[at], low[at]) = (next, next);
                next += 1;
                open.push(at);
            }
            let others = to[at].iter().enumerate().skip(n);
            let mut goes_on = false;
            for (n, other) in others {
                if number[*other] == NONE {
                    way.push((at, n + 1));
                    way.push((*other, 0));
                    goes_on = true;
                    break;
                }
                if ring[*other] == NONE {
                    low[at] = low[at].min(low[*other]);
                }
            }
            if goes_on {
                continue;
            }
            if low[at] == number[at] {
                while let Some(one) = open.pop() {
                    ring[one] = rings;
                    if one == at {
                        break;
                    }
                }
                rings += 1;
            }
            if let Some((before, _)) = way.last() {
                low[*before] = low[*before].min(low[at]);
            }
        }
    }
    ring
}

#[cfg(test)]
mod tests;
