// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Lists, maps and texts: items, fields and lengths.

use super::holders::DEEP;
use super::making::Room;
use super::*;

// Nothing whose tag comes before a map's has a function of its own under a name.
const _: () = assert!(value::NULL < value::MAP && value::BOOL < value::MAP);
const _: () = assert!(value::INT < value::MAP && value::FLOAT < value::MAP);
const _: () = assert!(value::STR < value::MAP && value::LIST < value::MAP);

/// So many fields are remembered at the most.
const REMEMBERED: usize = 256;

/// Whether the list has as many items as there is room for where they lie. Its length is never more
/// than four bytes say, which is what the room has.
pub(super) fn is_full(b: &mut Builder, list: List) -> Value {
    let room = b.ins().load(types::I32, list.block, LIST_ROOM);
    let len = b.ins().ireduce(types::I32, list.len);
    b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, len, room)
}

/// A store of something that can hold others, as it is in front of it ([`Walk::will_put`]).
pub(super) struct Put {
    /// The receiver's register, and what that has.
    to: (u32, Reg),
    /// What goes in, if the receiver hasn't got it yet, and the runtime may have to hear of it.
    given: Option<What>,
    /// Nothing that comes here leads back to where it's put ([`crate::reach::Reach::closes_nothing`]).
    closes_nothing: bool,
    /// What was made here a moment ago.
    fresh: Vec<Fresh>,
}

/// The four bytes of a block that say how many functions captured it, and above that its state.
fn head_of(b: &mut Builder, block: Value) -> Value {
    const _: () = assert!(block::STATE == block::FUNCTIONS + 2);
    b.ins().load(types::I32, block, block::FUNCTIONS as i32)
}

/// What these bits of a state are in [`head_of`].
fn of_state(bits: u16) -> i64 {
    i64::from((u32::from(bits) << 16) as i32)
}

/// The one at `at` of these, if it's among them.
fn one_of(fresh: &[Fresh], at: Option<Value>) -> Option<Fresh> {
    let mut all = fresh.iter();
    all.find(|fresh| Some(fresh.block) == at).copied()
}

impl Walk<'_> {
    /// The site cell of the field instruction at `pc`: the cells of its function, and
    /// how far it lies from the first.
    pub(super) fn cell(&mut self, b: &mut Builder, pc: u32) -> Made<(Value, i32)> {
        let at = self.g.at(pc);
        let cells = match at.within {
            0 => b.use_var(self.cells),
            _ => {
                let sites = cig_native::layout::FUNCTION_SITES as i32;
                let row = called::row(self.g.function_at(pc), sites).ok_or(called::TOO_HIGH)?;
                let rows = b.use_var(self.rows);
                b.ins().load(ADDRESS, rows, row)
            }
        };
        let cell = at.pc.checked_mul(8).and_then(|at| i32::try_from(at).ok());
        let cell = cell.ok_or("a function too long for its field sites")?;
        Ok((cells, cell))
    }

    /// The number a name goes by: of the first constant that says it.
    pub(super) fn name(&self, k: u32) -> u32 {
        let of = self.g.f.constants.get(k as usize);
        let same = self.g.f.constants.iter().position(|x| Some(x) == of);
        same.map_or(k, |n| n as u32)
    }

    pub(super) fn named(&self, k: u32) -> &str {
        match self.g.f.constants.get(k as usize) {
            Some(Constant::Str(name)) => name,
            _ => "",
        }
    }

    /// Whether the function writes a field of this name.
    pub(super) fn is_written(&self, name: u32) -> bool {
        self.written.contains(&name)
    }

    pub(super) fn field_of(&self, block: Value, name: u32) -> Option<Field> {
        let mut all = self.picture.fields.iter();
        all.find(|field| (field.block, field.name) == (block, name))
            .copied()
    }

    /// This is known of a field now. Any other map may be the same one, if somebody
    /// wrote it. One whose field holds the same value holds it either way.
    pub(super) fn now_holds(&mut self, now: Field, is_written: bool) {
        if is_written {
            self.nobody_knows_what_is_under_a_key();
        }
        for field in &mut self.picture.fields {
            let is_same = matches!(now.holds, Holds::This(_)) && field.holds == now.holds;
            if is_written && field.name == now.name && field.block != now.block && !is_same {
                field.holds = Holds::Nobody;
            }
        }
        let mut all = self.picture.fields.iter_mut();
        match all.find(|field| (field.block, field.name) == (now.block, now.name)) {
            Some(known) => *known = now,
            None => {
                // In a long function the oldest one is asked again, if it ever is.
                if self.picture.fields.len() >= REMEMBERED {
                    self.picture.fields.remove(0);
                }
                self.picture.fields.push(now);
            }
        }
    }

    /// A field that is known, with a place in its map: the body leaves at `pc` where it
    /// has none.
    pub(super) fn with_a_place(&mut self, b: &mut Builder, pc: u32, field: Field) -> Field {
        if field.or_nowhere {
            let nowhere = b.ins().icmp_imm_s(IntCC::Equal, field.at, 0);
            self.leave_if(b, nowhere, pc, true);
        }
        Field {
            or_nowhere: false,
            or_none: false,
            ..field
        }
    }

    /// A field that is known, of a map that has its key: the body leaves at `pc` where
    /// only `?.` has read it, and null is all that it found.
    pub(super) fn with_its_key(&mut self, b: &mut Builder, pc: u32, field: Field) -> Field {
        let null = match field.holds {
            _ if !field.or_none => return field,
            Holds::This(What::Null) => None,
            Holds::This(What::Any(tag, _)) => {
                let null = i64::from(value::NULL);
                Some(b.ins().icmp_imm_s(IntCC::Equal, tag, null))
            }
            Holds::This(_) => {
                return Field {
                    or_none: false,
                    ..field
                }
            }
            Holds::One(_) | Holds::Nobody => return self.with_a_place(b, pc, field),
        };
        let nowhere = b.ins().icmp_imm_s(IntCC::Equal, field.at, 0);
        let none = match null {
            Some(null) => b.ins().band(null, nowhere),
            None => nowhere,
        };
        self.leave_if(b, none, pc, true);
        Field {
            or_none: false,
            ..field
        }
    }

    /// The map at `block`, looked into where nobody has: where its values lie, and its
    /// shape.
    pub(super) fn ask_map(&mut self, b: &mut Builder, block: Value) -> Map {
        let known = self.picture.maps.iter().find(|map| map.block == block);
        if let Some(known) = known.copied() {
            self.told_where(b, block);
            if self.g.audits {
                let word = self.word_of(b, block);
                let other = b.ins().icmp(IntCC::NotEqual, word, known.word);
                // One without a shape may have got its own from whoever read it.
                let had = self.bare_shape(b, known.word);
                let had = b.ins().icmp_imm_s(IntCC::NotEqual, had, 0);
                let wrong = b.ins().band(other, had);
                self.is_so(b, wrong);
            }
            return known;
        }
        self.nobody_borrows(b, block);
        self.told_where(b, block);
        let map = Map {
            block,
            first: Self::behind(b, block),
            word: self.word_of(b, block),
            like: None,
            keys: None,
        };
        self.picture.maps.push(map);
        map
    }

    /// The word of the map at `block` that says its shape, and by a bit whether that is all
    /// there is to know ([`block::SHAPE`]).
    ///
    /// Whoever knows which shape to expect holds the whole word to it, and is done if they
    /// are the same. So who goes from one object to the next by a field reads one word of
    /// each to be sure of it, and waits for one load, that of the field. A map that got more
    /// fields than it was made for has its values elsewhere, and its word is no shape: on a
    /// way aside the shape is taken out of it and compared again, and the values are found
    /// by their address.
    ///
    /// It's four bytes here too, and what it's held to as well, so that x86-64 compares the
    /// two where the map's lies.
    pub(super) fn word_of(&self, b: &mut Builder, block: Value) -> Value {
        b.ins().load(types::I32, block, SHAPE)
    }

    /// The shape in a map's `word`, zero for none.
    pub(super) fn bare_shape(&self, b: &mut Builder, word: Value) -> Value {
        let word = b.ins().uextend(types::I64, word);
        let bits = b.ins().iconst(types::I64, SHAPE_BITS);
        b.ins().band(word, bits)
    }

    /// A map's `word`, to be held to the shape that a site knows, wherever the map has its
    /// values. A map without a shape has a word that no site knows: it isn't zero, as that
    /// of a site is that has met no map. (So the one bit is taken off and not the other.)
    pub(super) fn shape_in(&self, b: &mut Builder, word: Value) -> Value {
        let word = b.ins().uextend(types::I64, word);
        let rest = b.ins().iconst(types::I64, !ELSEWHERE);
        b.ins().band(word, rest)
    }

    /// Where the first value lies that is behind the head of the block at `block`.
    fn behind(b: &mut Builder, block: Value) -> Value {
        b.ins().iadd_imm_s(block, i64::from(VALUES))
    }

    /// Goes aside where `other` is so. What comes next is made there, and the block that is
    /// given back is where the code goes on.
    pub(super) fn on_aside(&self, b: &mut Builder, other: Value) -> Block {
        let (aside, on) = (b.create_block(), b.create_block());
        b.set_cold_block(aside);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(other, aside, on);
        b.switch_to_block(aside);
        on
    }

    /// The shape that each literal gives its maps whose fields the function names, read
    /// from the literal's own place in the code, which has it from the first one on.
    /// Before that it's zero there, and no map's word is that. Then the body leaves at the
    /// first such map, and finds the shape when it is entered again.
    ///
    /// Where the literal stands for others ([`crate::reach::Reach::alike`]) one of those may
    /// have made maps when it hasn't. Then its place gets the shape from there, as if it had.
    pub(super) fn read_shapes(&mut self, b: &mut Builder) -> Made<()> {
        let looks = |d: &&DecodedInstr| {
            let is_a_field = matches!(d.op, Op::GETFIELD | Op::SETFIELD);
            is_a_field || self.g.flow.method(self.g.f, d).is_some()
        };
        let fields = self.g.code.iter().flatten().filter(looks);
        let of = |d: &DecodedInstr| {
            let (func, pc) = (self.g.function_at(d.pc), self.g.at(d.pc).pc);
            self.g.reach.record(func, pc)
        };
        let all: BTreeSet<(u32, u32)> = fields.filter_map(of).collect();
        for at in all {
            let shape = self.finds_shape(b, at)?;
            self.shapes.insert(at, shape);
        }
        Ok(())
    }

    /// The shape that the maps of the literal at `at` have, or none that a map has, in a
    /// variable.
    fn finds_shape(&mut self, b: &mut Builder, at: (u32, u32)) -> Made<Variable> {
        let shape = b.declare_var(types::I32);
        let others = self.g.reach.alike(at).to_vec();
        // The cells of a function that isn't loaded are zeros, as that of a literal is
        // before its first map.
        let (cells, cell) = self.literals_place(b, at)?;
        let of = b.ins().load(types::I32, cells, cell);
        b.def_var(shape, of);
        if others.is_empty() {
            return Ok(shape);
        }
        let (on, mut next) = (self.like_this_one(b), b.create_block());
        b.set_cold_block(next);
        b.ins().brif(of, on, next);
        for other in others {
            b.switch_to_block(next);
            let [found, keeps] = [(); 2].map(|()| b.create_block());
            next = b.create_block();
            for block in [found, keeps, next] {
                b.set_cold_block(block);
            }
            let place = self.literals_place(b, other)?;
            let of = b.ins().load(types::I32, place.0, place.1);
            b.ins().brif(of, found, next);
            b.switch_to_block(found);
            b.def_var(shape, of);
            // Those zeros are everybody's.
            let is_loaded = self.is_loaded(b, at.0)?;
            b.ins().brif(is_loaded, keeps, on);
            b.switch_to_block(keeps);
            b.ins().store(of, cells, cell);
            b.ins().jump(on, &[]);
        }
        b.switch_to_block(next);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        Ok(shape)
    }

    /// Whether function `func` is loaded: null where not.
    fn is_loaded(&self, b: &mut Builder, func: u32) -> Made<Value> {
        let row = called::row(func, ROW_CONSTS).ok_or(called::TOO_HIGH)?;
        let rows = b.use_var(self.rows);
        Ok(b.ins().load(ADDRESS, rows, row))
    }

    /// A block that runs as seldom or as often as the one that is being filled.
    fn like_this_one(&self, b: &mut Builder) -> Block {
        let block = b.create_block();
        if b.is_cold() {
            b.set_cold_block(block);
        }
        block
    }

    /// Where the literal at `at` keeps the shape of its maps: in a cell of its function, or,
    /// as long as that isn't loaded, in one of nobody's ([`cig_native::layout::CELLS_AT_LEAST`]).
    fn literals_place(&self, b: &mut Builder, (func, pc): (u32, u32)) -> Made<(Value, i32)> {
        if func != self.g.func && pc >= cig_native::layout::CELLS_AT_LEAST {
            return Err(format!("the literal at pc {pc} lies too far on"));
        }
        let cells = match func == self.g.func {
            true => b.use_var(self.cells),
            false => {
                let sites = cig_native::layout::FUNCTION_SITES as i32;
                let row = called::row(func, sites).ok_or(called::TOO_HIGH)?;
                let rows = b.use_var(self.rows);
                b.ins().load(ADDRESS, rows, row)
            }
        };
        let cell = pc.checked_mul(8).and_then(|at| i32::try_from(at).ok());
        Ok((
            cells,
            cell.ok_or("a function too long for its field sites")?,
        ))
    }

    /// The shape that the literal at `at` gives its maps, or none that a map has: as it
    /// was where the body was entered, if some field asked for it there. The others are
    /// literals of this body's own, whose maps it made itself.
    fn shape_of(&mut self, b: &mut Builder, at: (u32, u32)) -> Made<Value> {
        let shape = match self.shapes.get(&at) {
            Some(shape) => *shape,
            None => self.finds_shape(b, at)?,
        };
        Ok(b.use_var(shape))
    }

    /// The map at `block`, which is one of the literal at `at`: the body leaves at `pc`
    /// where its word is another one. Then it has another shape, or its values lie elsewhere,
    /// which those of a literal's maps don't. So it's none of them, and the bytecode takes
    /// it, which goes by the address.
    pub(super) fn ask_record(
        &mut self,
        b: &mut Builder,
        pc: u32,
        block: Value,
        at: (u32, u32),
    ) -> Made<Map> {
        let like = Some(at);
        let known = self.picture.maps.iter().position(|map| map.block == block);
        if let Some(n) = known {
            let map = self.ask_map(b, block);
            if map.like != like {
                let shape = self.shape_of(b, at)?;
                self.is_shaped(b, pc, map.word, shape);
                self.has_a_shape(b, block);
                self.picture.maps[n].like = like;
            }
            return Ok(Map { like, ..map });
        }
        let shape = self.shape_of(b, at)?;
        self.nobody_borrows(b, block);
        self.told_where(b, block);
        let word = self.word_of(b, block);
        self.is_shaped(b, pc, word, shape);
        self.has_a_shape(b, block);
        let map = Map {
            block,
            first: Self::behind(b, block),
            word: shape,
            like,
            keys: None,
        };
        self.picture.maps.push(map);
        Ok(map)
    }

    /// The code goes on where these two shapes are one, and leaves at `pc` if not.
    fn is_shaped(&mut self, b: &mut Builder, pc: u32, is: Value, shape: Value) {
        let other = b.ins().icmp(IntCC::NotEqual, is, shape);
        self.leave_if(b, other, pc, true);
    }

    /// Where the field `name` lies in the map at `block`, which the instruction at `pc`
    /// looks into, if one literal makes all that come here as far as anybody can say.
    /// The map is asked for its shape once, and then all its fields lie at distances
    /// that are known.
    pub(super) fn in_a_record(
        &mut self,
        b: &mut Builder,
        pc: u32,
        block: Value,
        name: u32,
    ) -> Made<Option<Value>> {
        let known = self.picture.maps.iter().find(|map| map.block == block);
        let at = known.and_then(|map| map.like).or_else(|| {
            let (func, own) = (self.g.function_at(pc), self.g.at(pc).pc);
            self.g.reach.record(func, own).filter(|_| !self.is_aside)
        });
        let Some(at) = at else { return Ok(None) };
        let place = self.g.reach.place(at, self.named(name));
        let Some(place) = place else { return Ok(None) };
        let map = self.ask_record(b, pc, block, at)?;
        let far = i64::from(place) * block::ENTRY as i64;
        let at = b.ins().iadd_imm_s(map.first, far);
        self.lies_in(b, block, at);
        Ok(Some(at))
    }

    pub(super) fn ask_list(&mut self, b: &mut Builder, block: Value) -> List {
        let known = self.picture.lists.iter().find(|list| list.block == block);
        if let Some(known) = known.copied() {
            if self.g.audits {
                let items = b.ins().load(ADDRESS, block, LIST_ITEMS);
                let len = b.ins().load(types::I64, block, LIST_LEN);
                let moved = b.ins().icmp(IntCC::NotEqual, items, known.items);
                let other = b.ins().icmp(IntCC::NotEqual, len, known.len);
                let wrong = b.ins().bor(moved, other);
                self.is_so(b, wrong);
            }
            return known;
        }
        self.nobody_borrows(b, block);
        let items = b.ins().load(ADDRESS, block, LIST_ITEMS);
        let len = b.ins().load(types::I64, block, LIST_LEN);
        let list = List { block, items, len };
        self.picture.lists.push(list);
        list
    }

    /// The value at `at`, of the kinds that are likely: lent. The body leaves at
    /// `pc` where it is another one.
    pub(super) fn read(
        &mut self,
        b: &mut Builder,
        pc: u32,
        at: Value,
        likely: Kinds,
        holds: Holds,
    ) -> What {
        let tag = match holds {
            Holds::One(tag) => Some(tag),
            _ => tag_of(likely).filter(|tag| *tag != value::NULL),
        };
        let Some(tag) = tag else {
            let tag = b.ins().load(types::I8, at, TAG);
            let bits = b.ins().load(types::I64, at, PAYLOAD);
            return What::Any(tag, bits);
        };
        if !matches!(holds, Holds::One(_)) {
            let is = b.ins().load(types::I8, at, TAG);
            self.has_to_be(b, pc, is, tag);
        }
        match tag {
            value::NULL => What::Null,
            tag => {
                let v = b.ins().load(type_of(tag), at, PAYLOAD);
                What::of(tag, v)
            }
        }
    }

    /// Where the field of the instruction `d` lies in `map`: its site says it, or
    /// it goes to a block of its own. (A site that has met no map has a zero for the shape,
    /// and that is no map's word.)
    pub(super) fn find(&mut self, b: &mut Builder, pc: u32, map: Map) -> Made<(Value, Block)> {
        let (cells, cell) = self.cell(b, pc)?;
        let of = b.ins().load(types::I32, cells, cell + SITE_SHAPE);
        let other = b.ins().icmp(IntCC::NotEqual, of, map.word);
        let (miss, on) = (b.create_block(), b.create_block());
        b.set_cold_block(miss);
        b.ins().brif(other, miss, on);
        b.switch_to_block(on);
        let distance = b.ins().uload16(cells, cell + SITE_OFFSET);
        let at = b.ins().iadd(map.first, distance);
        self.lies_in(b, map.block, at);
        Ok((at, miss))
    }

    /// Where the field `name` lies in the map at `block`: by the literal that made the
    /// map, or by the site of some instruction that names the field. The body leaves at
    /// `pc` where the map has another shape than that one says.
    pub(super) fn find_or_leave(
        &mut self,
        b: &mut Builder,
        pc: u32,
        block: Value,
        name: u32,
    ) -> Made<Value> {
        let names = |d: &&DecodedInstr| match d.op {
            Op::GETFIELD => self.name(d.c) == name,
            Op::SETFIELD => self.name(d.b_u) == name,
            _ => false,
        };
        let literal = |d: &DecodedInstr| {
            let (func, own) = (self.g.function_at(d.pc), self.g.at(d.pc).pc);
            self.g.reach.record(func, own)
        };
        let all = || self.g.code.iter().flatten().filter(names);
        // An instruction that goes by the literal of its map keeps nothing at its
        // site: a loop that asks there for a shape would be left at every turn.
        let site = all().find(|d| literal(d).is_none());
        let known = self.picture.maps.iter().find(|map| map.block == block);
        let at = match (known.and_then(|map| map.like), site) {
            (None, None) => all().find_map(literal),
            (like, _) => like,
        };
        let place = at.and_then(|at| Some((at, self.g.reach.place(at, self.named(name))?)));
        if let Some((at, place)) = place {
            let map = self.ask_record(b, pc, block, at)?;
            let far = i64::from(place) * block::ENTRY as i64;
            let at = b.ins().iadd_imm_s(map.first, far);
            self.lies_in(b, block, at);
            return Ok(at);
        }
        let site = site.or_else(|| all().next());
        let site = site.ok_or("a field that nobody names")?.pc;
        let map = self.ask_map(b, block);
        let cell = self.cell(b, site)?;
        Ok(self.at_a_site(b, cell, map, |w, b, other| w.leave_if(b, other, pc, true)))
    }

    /// Where the field lies in `map` that the site with this cell found in maps of its shape.
    /// Where the values lie elsewhere it goes by their address, on a way aside. On that way
    /// `leaves` is told whether the map has another shape, and doesn't go on if so.
    pub(super) fn at_a_site(
        &mut self,
        b: &mut Builder,
        (cells, cell): (Value, i32),
        map: Map,
        leaves: impl FnOnce(&mut Self, &mut Builder, Value),
    ) -> Value {
        let at = b.declare_var(ADDRESS);
        let of = b.ins().load(types::I32, cells, cell + SITE_SHAPE);
        let distance = b.ins().uload16(cells, cell + SITE_OFFSET);
        let place = b.ins().iadd(map.first, distance);
        b.def_var(at, place);
        let other = b.ins().icmp(IntCC::NotEqual, of, map.word);
        let on = self.on_aside(b, other);
        let shape = self.shape_in(b, map.word);
        let of = b.ins().uextend(types::I64, of);
        let other = b.ins().icmp(IntCC::NotEqual, of, shape);
        leaves(self, b, other);
        let first = b.ins().load(ADDRESS, map.block, MAP_ITEMS);
        let place = b.ins().iadd(first, distance);
        b.def_var(at, place);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let at = b.use_var(at);
        self.lies_in(b, map.block, at);
        at
    }

    /// The way aside `miss` of the field instruction at `pc` begins by taking the shape out of
    /// the word of `map`: it may be the site's, and the values lie elsewhere. Then it looks
    /// for the shape among the ones the site met before the last, in the table that
    /// the runtime keeps them in ([`cig_native::Context::ways`]). `then` goes on
    /// from there with where the field lies: from here on by the address of the first value.
    /// The block that is given back is where it met none like it, and with it the row of the
    /// table that maps of this shape share with the site, and whether it is the site's.
    fn met_before(
        &mut self,
        b: &mut Builder,
        pc: u32,
        miss: Block,
        map: Map,
        then: impl FnOnce(&mut Self, &mut Builder, Value) -> Made<()>,
    ) -> Made<(Block, Option<(Value, Value)>)> {
        b.switch_to_block(miss);
        let (cells, cell) = self.cell(b, pc)?;
        let shape = self.shape_in(b, map.word);
        let first = b.ins().load(ADDRESS, map.block, MAP_ITEMS);
        let place = b.declare_var(ADDRESS);
        let [again, before, found, none] = [(); 4].map(|()| b.create_block());
        for block in [again, before, found, none] {
            b.set_cold_block(block);
        }
        let of = b.ins().uload32(cells, cell + SITE_SHAPE);
        let same = b.ins().icmp(IntCC::Equal, of, shape);
        b.ins().brif(same, again, before);
        b.switch_to_block(again);
        let distance = b.ins().uload16(cells, cell + SITE_OFFSET);
        let at = b.ins().iadd(first, distance);
        b.def_var(place, at);
        b.ins().jump(found, &[]);
        b.switch_to_block(found);
        let was = self.picture.clone();
        let at = b.use_var(place);
        self.lies_in(b, map.block, at);
        then(self, b, at)?;
        self.picture = was;
        b.switch_to_block(before);
        // The second version asks the runtime at once.
        if self.is_aside {
            b.ins().jump(none, &[]);
            return Ok((none, None));
        }
        let (row, ours) = self.row_of(b, (cells, cell), shape);
        let of = b.ins().uload32(row, WAY_CELL + SITE_SHAPE);
        let same = b.ins().icmp(IntCC::Equal, of, shape);
        let is_it = b.ins().band(ours, same);
        let met = b.create_block();
        b.set_cold_block(met);
        b.ins().brif(is_it, met, none);
        b.switch_to_block(met);
        let distance = b.ins().uload16(row, WAY_CELL + SITE_OFFSET);
        let at = b.ins().iadd(first, distance);
        b.def_var(place, at);
        b.ins().jump(found, &[]);
        Ok((none, Some((row, ours))))
    }

    /// The row of the table that the site with this cell shares with maps of `shape`
    /// ([`cig_native::Context::ways`]), and whether it's the site's.
    fn row_of(
        &mut self,
        b: &mut Builder,
        (cells, cell): (Value, i32),
        shape: Value,
    ) -> (Value, Value) {
        let ctx = b.use_var(self.ctx);
        let site = b.ins().iadd_imm_s(cells, i64::from(cell));
        let spread = b.ins().imul_imm_s(shape, i64::from(WAY_SPREAD));
        let sum = b.ins().iadd(site, spread);
        let bits = b.ins().iconst(ADDRESS, WAY_BITS as i64);
        let eights = b.ins().band(sum, bits);
        let far = b.ins().imul_imm_s(eights, WAY_SIZE as i64 / 8);
        let ways = b.ins().load(ADDRESS, ctx, CTX_WAYS);
        let row = b.ins().iadd(ways, far);
        let whose = b.ins().load(ADDRESS, row, WAY_SITE);
        (row, b.ins().icmp(IntCC::Equal, whose, site))
    }

    pub(super) fn getfield(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (next, name) = (d.pc + d.width, self.name(d.c));
        let likely = self.g.leaves(d.pc);
        // `o?.name` of null is null.
        let is_safe = self.is_safe(d);
        let may_be_null = self.kinds_of(Of::Reg(d.b_u))?.may_be(Kinds::NULL);
        let what = if is_safe && may_be_null {
            let (tag, _) = self.look(b, d.b_u)?;
            let gives = (b.declare_var(types::I8), b.declare_var(types::I64));
            let [none, some, on] = [(); 3].map(|()| b.create_block());
            let null = b
                .ins()
                .icmp_imm_s(IntCC::Equal, tag, i64::from(value::NULL));
            b.ins().brif(null, none, some);
            let was = self.picture.clone();
            b.switch_to_block(some);
            let what = self.field_value(b, d)?;
            let (tag, bits) = self.parts(b, what);
            b.def_var(gives.0, tag);
            b.def_var(gives.1, bits);
            b.ins().jump(on, &[]);
            b.switch_to_block(none);
            let (tag, bits) = self.parts(b, What::Null);
            b.def_var(gives.0, tag);
            b.def_var(gives.1, bits);
            b.ins().jump(on, &[]);
            b.switch_to_block(on);
            // A register that has got something for its own on the way through the field has
            // it here too.
            let after = std::mem::replace(&mut self.picture, was);
            for (reg, after) in self.picture.regs.iter_mut().zip(&after.regs) {
                reg.owns |= after.owns;
            }
            self.read_anew(b);
            What::Any(b.use_var(gives.0), b.use_var(gives.1))
        } else {
            self.field_value(b, d)?
        };
        let (from, of) = (
            self.picture.regs[d.b_u as usize].root(),
            self.block_in(d.b_u),
        );
        self.set(b, next, d.a, what, likely);
        self.is_lent(d.a, By::Field(name), from);
        self.came_out_of(d.a, of, By::Field(name));
        Ok(())
    }

    /// Whether the field instruction `d` is `o?.name`.
    pub(super) fn is_safe(&self, d: &DecodedInstr) -> bool {
        let after = self.g.code.get((d.pc + d.width) as usize);
        let after = after.copied().flatten();
        after.is_some_and(|after| after.op == Op::NOP && after.a == 1)
    }

    /// What the field holds that `d` names, in a map.
    fn field_value(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<What> {
        let (pc, name) = (d.pc, self.name(d.c));
        let likely = match self.is_aside {
            true => Kinds::ANY,
            false => self.g.leaves(pc),
        };
        let block = self.as_one(b, pc, d.b_u, value::MAP)?;
        let is_safe = self.is_safe(d);
        if let Some(mut field) = self.field_of(block, name) {
            self.audit_field(b, field);
            if !is_safe {
                field = self.with_its_key(b, pc, field);
            }
            let what = match field.holds {
                Holds::This(what) => what,
                holds => {
                    field = self.with_a_place(b, pc, field);
                    self.read(b, pc, field.at, likely, holds)
                }
            };
            field.holds = Holds::This(what);
            self.now_holds(field, false);
            return Ok(what);
        }
        if let Some(at) = self.in_a_record(b, pc, block, name)? {
            let what = self.read(b, pc, at, likely, Holds::Nobody);
            let field = Field {
                block,
                name,
                at,
                or_nowhere: false,
                or_none: false,
                holds: Holds::This(what),
            };
            self.now_holds(field, false);
            return Ok(what);
        }
        let map = self.ask_map(b, block);
        let (there, miss) = self.find(b, pc, map)?;
        // Before the ways part: the one that knows the shape has to say it too.
        let mut before = self.picture.clone();
        self.keep_what_it_lent(&mut before, d);
        self.picture = before.clone();
        let what = self.read(b, pc, there, likely, Holds::Nobody);
        // The two ways bring the same: where it lies, and the value.
        let (at, on) = (b.declare_var(ADDRESS), b.create_block());
        b.def_var(at, there);
        let kept = match what {
            What::Any(tag, bits) => {
                let two = (b.declare_var(types::I8), b.declare_var(types::I64));
                b.def_var(two.0, tag);
                b.def_var(two.1, bits);
                Kept::Two(two.0, two.1)
            }
            what => {
                let v = payload(what).ok_or("a field with no payload")?;
                let var = b.declare_var(type_of(what.tag().unwrap_or(value::INT)));
                b.def_var(var, v);
                Kept::One(var)
            }
        };
        b.ins().jump(on, &[]);
        let after = std::mem::replace(&mut self.picture, before);
        let (miss, _) = self.met_before(b, pc, miss, map, |w, b, place| {
            let is = w.read(b, pc, place, likely, Holds::Nobody);
            match (kept, is) {
                (Kept::Two(tag, bits), What::Any(t, v)) => {
                    b.def_var(tag, t);
                    b.def_var(bits, v);
                }
                (Kept::One(var), is) => {
                    let v = payload(is).ok_or("a field with no payload")?;
                    b.def_var(var, v);
                }
                _ => return Err("a field of two kinds".to_string()),
            }
            b.def_var(at, place);
            b.ins().jump(on, &[]);
            Ok(())
        })?;
        self.missed(b, d, (miss, on), map, at, Some((what, kept)))?;
        self.picture = after;
        b.switch_to_block(on);
        let what = match (kept, what.tag()) {
            (Kept::One(var), Some(tag)) => What::of(tag, b.use_var(var)),
            (Kept::Two(tag, bits), _) => What::Any(b.use_var(tag), b.use_var(bits)),
            _ => what,
        };
        let field = Field {
            block,
            name,
            at: b.use_var(at),
            or_nowhere: !self.is_written(name),
            or_none: is_safe,
            holds: Holds::This(what),
        };
        if !self.is_aside {
            self.now_holds(field, false);
        }
        Ok(what)
    }

    pub(super) fn setfield(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, name) = (d.pc, self.name(d.b_u));
        let what = match self.what(d.c)? {
            What::Unseen => {
                let (tag, bits) = self.look(b, d.c)?;
                What::Any(tag, bits)
            }
            what => what,
        };
        if self.what(d.a)?.tag().is_some_and(|tag| tag != value::MAP) {
            return self.by_the_runtime(b, d);
        }
        let block = self.as_one(b, pc, d.a, value::MAP)?;
        let (next, by) = (pc + d.width, By::Field(name));
        let may_own = may_own(self.g.reach.name(self.named(d.b_u)));
        if let Some(field) = self.field_of(block, name) {
            if field.or_nowhere {
                return Err("a field that is written, and lies nowhere".to_string());
            }
            if !self.has_the_sum(d) {
                self.audit_field(b, field);
                if field.holds == Holds::This(what) {
                    return Ok(());
                }
            }
            let had = self.older(field.holds);
            // Where a text has got longer the field may have that one already.
            let taker = match had.may_own() && !self.has_the_sum(d) {
                true => self.who_takes(next, field.holds),
                false => None,
            };
            if had.may_own() && taker.is_none() {
                if may_own {
                    self.hold_what_is_lent(b, (pc, next), by, Some(block));
                }
                self.replaces(b, d, (field.at, had), what, (Some(d.c), None));
            } else {
                self.moves_in(b, d, (field.at, had), (d.c, what), taker);
            }
            let holds = Holds::This(what);
            self.now_holds(Field { holds, ..field }, true);
            return Ok(());
        }
        if let Some((map, keys)) = self.lacks(block, name) {
            return self.adds(b, d, (map, keys), what);
        }
        if let Some(at) = self.in_a_record(b, pc, block, name)? {
            if may_own {
                self.hold_what_is_lent(b, (pc, next), by, Some(block));
            }
            self.replaces(b, d, (at, Older::Unknown), what, (Some(d.c), None));
            let field = Field {
                block,
                name,
                at,
                or_nowhere: false,
                or_none: false,
                holds: Holds::This(what),
            };
            self.now_holds(field, true);
            return Ok(());
        }
        if may_own {
            self.hold_what_is_lent(b, (pc, next), by, Some(block));
        }
        let map = self.ask_map(b, block);
        // A map that gets the field here has another shape behind it.
        let word = b.declare_var(types::I32);
        b.def_var(word, map.word);
        let (there, miss) = self.find(b, pc, map)?;
        // The runtime does it in one place, whoever can't.
        let runtimes = b.create_block();
        b.set_cold_block(runtimes);
        let before = self.picture.clone();
        self.replaces(b, d, (there, Older::Unknown), what, (None, Some(runtimes)));
        let (at, on) = (b.declare_var(ADDRESS), b.create_block());
        b.def_var(at, there);
        b.ins().jump(on, &[]);
        let after = std::mem::replace(&mut self.picture, before);
        // A map without the field gets it on a way aside, as the cell of the place says or, at
        // last, the table. The code aside has the runtime do it, but for the general version of a
        // loop: whoever is in there stays until the loop ends.
        let gets_it = !self.is_aside || self.turning.is_some();
        let (lacks, whose) = (b.create_block(), b.declare_var(ADDRESS));
        b.set_cold_block(lacks);
        let miss = match gets_it {
            false => miss,
            true => {
                b.switch_to_block(miss);
                let (cells, cell) = self.cell(b, pc)?;
                let cell = b.ins().iadd_imm_s(cells, i64::from(cell));
                self.or_lacks_it(b, map, (cell, None), (lacks, whose))
            }
        };
        let (miss, row) = self.met_before(b, pc, miss, map, |w, b, place| {
            w.replaces(b, d, (place, Older::Unknown), what, (None, Some(runtimes)));
            b.def_var(at, place);
            b.ins().jump(on, &[]);
            Ok(())
        })?;
        let miss = match row {
            None => miss,
            Some((row, ours)) => {
                b.switch_to_block(miss);
                let cell = b.ins().iadd_imm_s(row, i64::from(WAY_CELL));
                self.or_lacks_it(b, map, (cell, Some(ours)), (lacks, whose))
            }
        };
        if gets_it {
            b.switch_to_block(lacks);
            self.gets_a_key(b, whose, (map, what), (runtimes, on), (at, word));
        }
        b.switch_to_block(miss);
        b.ins().jump(runtimes, &[]);
        self.missed(b, d, (runtimes, on), map, at, None)?;
        self.picture = after;
        b.switch_to_block(on);
        if self.is_aside {
            self.picture.forget(|_| false);
            return Ok(());
        }
        // It may have been a map without this key.
        self.picture.keys.retain(|known| known.is_there);
        if self.has_grown(d, block, name) {
            return Ok(());
        }
        let mut maps = self.picture.maps.iter_mut();
        if let Some(known) = maps.find(|known| known.block == block) {
            known.word = b.use_var(word);
            known.keys = None;
        }
        let field = Field {
            block,
            name,
            at: b.use_var(at),
            or_nowhere: false,
            or_none: false,
            holds: Holds::This(what),
        };
        self.now_holds(field, true);
        Ok(())
    }

    /// Whether this may be a list, a map or a function, or something else that holds others.
    pub(super) fn may_lead_on(what: What) -> bool {
        match what {
            What::Block(tag, _) => tag > value::STR,
            what => what.may_own(),
        }
    }

    /// What this body made a moment ago, and nobody else can have a name for.
    pub(super) fn is_fresh(&self, at: Option<Value>) -> Option<Fresh> {
        one_of(&self.picture.fresh, at)
    }

    /// The state of a block says this of where it leads from here on: one of [`block::LEADS`] or none,
    /// and whether something leads to it. (How many functions captured it lies in front of that.)
    pub(super) fn has_word(&mut self, b: &mut Builder, block: Value, word: u16) {
        const AT: i32 = block::FUNCTIONS as i32;
        const _: () = assert!(block::STATE == block::FUNCTIONS + 2);
        let of = |word: u16| i64::from(u32::from(word) << 16);
        let said = b.ins().uload32(block, AT);
        let others = of(!(block::LEADS | block::INSIDE)) | 0xffff;
        let others = b.ins().iconst(types::I64, others);
        let said = b.ins().band(said, others);
        let word = b.ins().iconst(types::I64, of(word));
        let says = b.ins().bor(said, word);
        let says = b.ins().ireduce(types::I32, says);
        b.ins().store(says, block, AT);
    }

    /// The list or the map that was made just now of these `parts` says that it leads nowhere, if that
    /// comes out here: one of them is what a variable from outside of the function has, which says so
    /// of itself, and something counts on that already. What all objects of a class have in common is
    /// such a part. Any other has to be a number, a text or the like. (Asking a list or a map that
    /// came from elsewhere is mostly in vain, and somebody pays for it who may never put the new one
    /// anywhere.)
    pub(super) fn is_born_closed(
        &mut self,
        b: &mut Builder,
        block: Value,
        made: (u8, Room),
        parts: &[What],
    ) {
        let (mut classes, mut plain) = (Vec::new(), Vec::new());
        for what in parts.iter().filter(|what| Self::may_lead_on(**what)) {
            // (Its kind may have been asked for since it was read.)
            let has = |up: What| up.at().is_some() && up.at() == what.at();
            let mut ups = self.picture.ups.iter();
            let is_from_outside = ups.any(|up| up.holds.what().is_some_and(has));
            match *what {
                What::Block(value::LIST | value::MAP, at) if is_from_outside => {
                    classes.push((None, at));
                }
                What::Any(tag, at) if is_from_outside => classes.push((Some(tag), at)),
                What::Any(tag, _) => plain.push(tag),
                _ => return,
            }
        }
        if classes.is_empty() {
            return;
        }
        let on = b.create_block();
        let is_cold = b.is_cold();
        if is_cold {
            b.set_cold_block(on);
        }
        // It goes on where this is so, and nothing is said where it isn't.
        let only_if = |b: &mut Builder, is_so: Value| {
            let next = b.create_block();
            if is_cold {
                b.set_cold_block(next);
            }
            b.ins().brif(is_so, next, on);
            b.switch_to_block(next);
        };
        let how = IntCC::UnsignedLessThanOrEqual;
        for tag in plain {
            let is_plain = b.ins().icmp_imm_s(how, tag, i64::from(value::STR));
            only_if(b, is_plain);
        }
        for (tag, at) in classes {
            if let Some(tag) = tag {
                let past = b.ins().iadd_imm_s(tag, -i64::from(value::LIST));
                let is_one = b.ins().icmp_imm_s(how, past, 1);
                only_if(b, is_one);
            }
            let head = head_of(b, at);
            if self.g.audits {
                // Whoever says that something counts on it says that it leads nowhere.
                let bits = of_state(block::LEADS | block::INSIDE);
                let bits = b.ins().iconst(types::I32, bits);
                let said = b.ins().band(head, bits);
                let inside = of_state(block::INSIDE);
                let alone = b.ins().icmp_imm_s(IntCC::Equal, said, inside);
                self.is_so(b, alone);
                let both = of_state(block::WRITTEN | block::INSIDE);
                let written = b.ins().icmp_imm_s(IntCC::Equal, said, both);
                self.is_so(b, written);
            }
            let bit = b.ins().iconst(types::I32, of_state(block::INSIDE));
            let is_counted_on = b.ins().band(head, bit);
            only_if(b, is_counted_on);
        }
        self.is_born(b, block, made, block::CLOSED);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
    }

    /// The list or the map (by its `tag`) that was made just now with so much room says that nothing in
    /// it leads anywhere.
    pub(super) fn is_born_a_leaf(&mut self, b: &mut Builder, block: Value, of: (u8, Room)) {
        self.is_born(b, block, of, block::LEAF);
    }

    /// It says this of where it leads. All that its state says so far is how much room the block has.
    fn is_born(&mut self, b: &mut Builder, block: Value, of: (u8, Room), word: u16) {
        const AT: i32 = block::FUNCTIONS as i32;
        let own = match of {
            // (How much is known when it's made, and the runtime says it there.)
            (value::LIST, Room::Says(_)) => return self.has_word(b, block, word),
            (value::LIST, Room::Of(room @ ..=block::OWN)) => (room as u32) << block::OWN_SHIFT,
            _ => 0,
        };
        if self.g.audits {
            let said = b.ins().uload32(block, AT);
            let wrong = b
                .ins()
                .icmp_imm_s(IntCC::NotEqual, said, i64::from(own << 16));
            self.is_so(b, wrong);
        }
        let says = (own | u32::from(word)) << 16;
        let says = b.ins().iconst(types::I32, i64::from(says));
        b.ins().store(says, block, AT);
    }

    /// What the literal at `block`, which was made here a moment ago, can say of where it leads: that
    /// it's a leaf, or closed, or nothing. An empty one says nothing, and nothing says who has such
    /// a part: that will get more.
    fn can_say(&self, block: Value) -> u16 {
        match self.parts_of.get(&block) {
            None => 0,
            Some(parts) if parts.is_empty() => block::LEAF,
            Some(parts) if parts.iter().all(|part| self.can_say(*part) != 0) => block::CLOSED,
            Some(_) => 0,
        }
    }

    /// Whether `block` lies in the literal at `of`, or in a part of it.
    fn lies_in_it(&self, block: Value, of: Value) -> bool {
        let parts = self.parts_of.get(&of).into_iter().flatten();
        let mut parts = parts.copied();
        parts.any(|part| part == block || self.lies_in_it(block, part))
    }

    /// The runtime puts what register `r` has somewhere. If that was made here a moment ago it says
    /// where it leads now, and all in it that something leads there. So nobody has to look into it.
    pub(super) fn says_where_it_leads(&mut self, b: &mut Builder, r: u32) {
        let fresh = one_of(&self.was_fresh, self.block_in(r)).filter(|it| it.has_parts);
        let Some(it) = fresh.filter(|it| self.can_say(it.block) != 0) else {
            return;
        };
        let mut all = vec![(it.block, 0)];
        while let Some((block, inside)) = all.pop() {
            self.has_word(b, block, self.can_say(block) | inside);
            let parts = self.parts_of.get(&block).into_iter().flatten();
            all.extend(parts.map(|part| (*part, block::INSIDE)));
        }
    }

    /// Whether `d` gives nobody another name for what was made a moment ago: it reads nothing out
    /// of that, puts it into no variable that is shared, and calls nobody. (What is put into a list
    /// or a map [`Walk::tells`] of, and what somebody does who was called is forgotten behind the
    /// call.) After any other instruction nothing is fresh.
    pub(super) fn keeps_what_is_fresh(&mut self, d: &DecodedInstr) {
        self.was_fresh.clear();
        if self.picture.fresh.is_empty() {
            return;
        }
        let keeps = match d.op {
            Op::NOP | Op::STEPS | Op::LOADK | Op::LOADNULL | Op::LOADBOOL | Op::LOADINT => true,
            Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD | Op::POW | Op::NEG | Op::NOT => true,
            Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK | Op::POWK => true,
            Op::EQ | Op::LT | Op::LE | Op::EQK | Op::LTK | Op::LEK => true,
            Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ | Op::TEST | Op::TESTN | Op::JMP => true,
            Op::MOV | Op::NEWLIST | Op::NEWMAP | Op::LISTOF | Op::MAPOF => !self.is_shared(d.a),
            Op::INTERP | Op::INTERP_L | Op::SETFIELD | Op::SETINDEX => true,
            Op::CALLF | Op::RET => !self.is_shared(d.a),
            Op::CALLM => is_push(self.g.f, d),
            Op::GETFIELD | Op::GETINDEX => {
                let from = self.picture.regs[d.b_u as usize].what.at();
                self.is_fresh(from).is_none_or(|from| !from.has_parts) && !self.is_shared(d.a)
            }
            _ => false,
        };
        if !keeps {
            self.was_fresh = std::mem::take(&mut self.picture.fresh);
        }
    }

    /// What register `from` has goes into the list or the map in register `to`, by the instruction
    /// `d`. Behind the store [`Walk::tells`] of it.
    ///
    /// What was read out of the receiver, and is only lent, lies there still. Another place there
    /// makes no ring that there wasn't before.
    ///
    /// Of something that goes into itself the runtime hears right here: the register may be its only
    /// holder, and that one goes along.
    pub(super) fn will_put(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (to, from): (u32, u32),
    ) -> Made<Put> {
        self.look_if_unseen(b, from)?;
        let what = self.what(from)?;
        let (given, reg) = (
            self.picture.regs[from as usize],
            self.picture.regs[to as usize],
        );
        let out = what.at().filter(|_| given.is_lent());
        let out = out.and_then(|at| self.picture.came_from(at));
        let is_there = out.is_some_and(|out| out.by == given.by && Some(out.of) == reg.what.at());
        // (Something may go from there by the store. A list only gets longer by a `push`.)
        match d.op {
            Op::SETFIELD => self.picture.goes_from(Some(By::Field(self.name(d.b_u)))),
            Op::SETINDEX => self.picture.goes_from(None),
            _ => {}
        }
        let own = (self.g.function_at(d.pc), self.g.at(d.pc).pc);
        let mut put = Put {
            to: (to, reg),
            given: (!is_there && Self::may_lead_on(what)).then_some(what),
            closes_nothing: !self.g.each_asks && self.g.reach.closes_nothing(own.0, own.1),
            fresh: std::mem::take(&mut self.picture.fresh),
        };
        if put.given.is_some() && what.at() == reg.what.at() && !put.closes_nothing {
            self.tells_of_itself(b, d.pc, reg.what);
            (put.given, put.fresh) = (None, Vec::new());
        }
        Ok(put)
    }

    /// The list or the map that is `what` will lie in itself in a moment, by the instruction at `pc`.
    /// (Of a value that's neither the store says so.)
    fn tells_of_itself(&mut self, b: &mut Builder, pc: u32, what: What) {
        let is_cold = b.is_cold();
        let block = |b: &mut Builder| {
            let block = b.create_block();
            if is_cold {
                b.set_cold_block(block);
            }
            block
        };
        let on = block(b);
        for kind in [value::LIST, value::MAP] {
            let other = block(b);
            match what {
                What::Block(tag, _) if tag != kind => continue,
                What::Any(tag, _) => {
                    let puts = block(b);
                    let is = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(kind));
                    b.ins().brif(is, puts, other);
                    b.switch_to_block(puts);
                }
                _ => {}
            }
            if let Some(at) = what.at() {
                let is_a_map = b.ins().iconst(types::I32, i64::from(kind == value::MAP));
                let tag = b.ins().iconst(types::I32, i64::from(kind));
                self.the_runtime_hears(b, pc, (is_a_map, at), (tag, at), false);
            }
            b.ins().jump(on, &[]);
            b.switch_to_block(other);
        }
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
    }

    /// The runtime hears that the value of this tag lies in the list or the map at `to` now
    /// ([`cig_native::Helpers::stored`]), and whether the receiver's register is one of its holders.
    /// The bytecode goes on at `next` if the body has to leave.
    ///
    /// It may look for rings then, and goes by how many hold something. So what a register is only lent
    /// is held where that may be all that holds it ([`Walk::while_it_looks`]). But no look comes while
    /// some value lies in two places with one holder for both ([`Picture::unheld`]). One of the places
    /// may be in something that holds itself and that nobody reads again. It would go, and take the
    /// holder along that the other place has.
    fn the_runtime_hears(
        &mut self,
        b: &mut Builder,
        next: u32,
        (is_a_map, to): (Value, Value),
        (tag, bits): (Value, Value),
        is_its_own: bool,
    ) {
        const _: () = assert!(STORED_IN_A_MAP == 1);
        let tag = b.ins().uextend(types::I64, tag);
        let tag = b.ins().imul_imm_s(tag, 1 << STORED_KIND);
        let is_a_map = b.ins().uextend(types::I64, is_a_map);
        let what = b.ins().bor(tag, is_a_map);
        let on_the_way = !self.picture.unheld.is_empty();
        let says = (u32::from(is_its_own) * STORED_BY_ITS_HOLDER)
            | (u32::from(on_the_way) * STORED_ON_THE_WAY);
        let what = match says {
            0 => what,
            says => b.ins().bor_imm_s(what, i64::from(says)),
        };
        let what = b.ins().ireduce(types::I32, what);
        let tells = |w: &mut Self, b: &mut Builder| {
            w.helper_of_none(b, HLP_STORED, w.stored_sig, &[what, to, bits]);
        };
        if on_the_way {
            return tells(self, b);
        }
        let ((), lost) = self.while_it_looks(b, (next, None), tells);
        if let Some(lost) = lost {
            self.leave_if(b, lost, next, true);
        }
    }

    /// The store was made. If it may have closed a ring the runtime is told.
    ///
    /// Of two that were made here a moment ago nothing comes: nobody else has either, and the given
    /// leads nowhere. Otherwise the two blocks mostly say at once that the runtime needn't hear of
    /// it: the receiver is written down already, or the given leads nowhere or is written down
    /// itself, and nobody says of the receiver that it leads nowhere ([`block::INSIDE`]).
    pub(super) fn tells(&mut self, b: &mut Builder, d: &DecodedInstr, put: Put) -> Made<()> {
        let Put {
            to: (r, before),
            given,
            closes_nothing,
            mut fresh,
        } = put;
        let Some(given) = given else {
            self.picture.fresh = fresh;
            return Ok(());
        };
        let its = one_of(&fresh, given.at());
        let now = self.picture.regs[r as usize];
        let reg = match now.what {
            What::Block(..) => now,
            _ => before,
        };
        let Some(to) = reg.what.at() else {
            return Ok(());
        };
        let own = fresh.iter_mut().find(|fresh| fresh.block == to);
        let is_other = |its: &Fresh| its.block != to && !self.lies_in_it(to, its.block);
        let its = its.filter(is_other);
        if let (Some(own), Some(its)) = (own, its) {
            if own.says {
                self.has_word(b, to, 0);
            }
            (own.has_parts, own.says) = (true, false);
            self.parts_of.entry(to).or_default().push(its.block);
            self.picture.fresh = fresh;
            return Ok(());
        }
        if closes_nothing {
            return Ok(());
        }
        // Where the first question is whether anybody else has the receiver, that's mostly the last one,
        // too. The others lie out of the way then.
        let is_own = its.is_none() && reg.is_ones_own();
        let is_cold = b.is_cold();
        let block = |b: &mut Builder, is_seldom: bool| {
            let block = b.create_block();
            if is_cold || is_seldom {
                b.set_cold_block(block);
            }
            block
        };
        let (asks, on) = (block(b, true), block(b, false));
        // How many functions captured a block, and above that its state. Of these the two highest
        // bits say where it leads ([`block::LEADS`]): this, or one that is more.
        const _: () = assert!(block::LEADS == 0b11 << 14);
        let says = |b: &mut Builder, head: Value, word: u16| {
            let how = IntCC::UnsignedGreaterThanOrEqual;
            b.ins().icmp_imm_s(how, head, of_state(word))
        };
        // Nobody knew which of the two it is. It has to be one, or there was no store.
        let is_a_map = match reg.what {
            What::Any(tag, _) => {
                let past = b.ins().iadd_imm_s(tag, -i64::from(value::LIST));
                let how = IntCC::UnsignedLessThanOrEqual;
                let is_one = b.ins().icmp_imm_s(how, past, 1);
                let asks_it = block(b, false);
                b.ins().brif(is_one, asks_it, on);
                b.switch_to_block(asks_it);
                b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::MAP))
            }
            what => {
                let is_a_map = what.tag() == Some(value::MAP);
                b.ins().iconst(types::I32, i64::from(is_a_map))
            }
        };
        let (tag_of_it, bits) = self.parts(b, given);
        if self.g.audits && (is_own || its.is_some()) {
            // Whatever goes into itself was told of ([`Walk::will_put`]). One that is held by its own
            // register, or came from elsewhere, is no other name of what was made here.
            // (Of a null nobody says what its other eight bytes are.)
            let is_it = b.ins().icmp(IntCC::Equal, bits, to);
            let owns = Self::owns(b, tag_of_it);
            let is_itself = b.ins().band(is_it, owns);
            let counts = b.ins().load(types::I64, to, block::COUNT as i32);
            let is_one = b.ins().icmp_imm_s(IntCC::Equal, counts, 1);
            let wrong = match its {
                Some(_) => is_itself,
                None => b.ins().band(is_itself, is_one),
            };
            self.is_so(b, wrong);
        }
        if is_own {
            // Nothing leads to one that nobody else has, no function either.
            let (others, alone) = (block(b, true), block(b, false));
            let count = b.ins().load(types::I64, to, block::COUNT as i32);
            let is_one = b.ins().icmp_imm_s(IntCC::Equal, count, 1);
            b.ins().brif(is_one, alone, others);
            b.switch_to_block(alone);
            let (says_so, says_it, drops) = (block(b, true), block(b, true), block(b, true));
            let head = head_of(b, to);
            let any = b.ins().iconst(types::I32, of_state(block::LEADS) | 0xffff);
            let any = b.ins().band(head, any);
            let any = b.ins().icmp_imm_s(IntCC::NotEqual, any, 0);
            b.ins().brif(any, says_so, on);
            // If it says that it leads nowhere, that's so no more.
            b.switch_to_block(says_so);
            let functions = b.ins().uload16(to, block::FUNCTIONS as i32);
            b.ins().brif(functions, others, says_it);
            b.switch_to_block(says_it);
            let head = head_of(b, to);
            let is_written = says(b, head, block::WRITTEN);
            b.ins().brif(is_written, on, drops);
            b.switch_to_block(drops);
            self.has_word(b, to, 0);
            b.ins().jump(on, &[]);
            b.switch_to_block(others);
        }
        // One that is asked for often is written down, so this comes first.
        let its_head = head_of(b, to);
        let unwritten = block(b, is_own);
        let is_written = says(b, its_head, block::WRITTEN);
        b.ins().brif(is_written, on, unwritten);
        b.switch_to_block(unwritten);
        let is_unknown = its.is_none() && given.tag().is_none();
        if is_unknown {
            let leads = block(b, is_own);
            let how = IntCC::UnsignedGreaterThan;
            let may = b.ins().icmp_imm_s(how, tag_of_it, i64::from(value::STR));
            b.ins().brif(may, leads, on);
            b.switch_to_block(leads);
        }
        // If it says that it leads nowhere that's so no more, unless something counts on it. The
        // runtime finds out then what's to be said.
        let (says_so, drops, unsaid) = (block(b, true), block(b, true), block(b, is_own));
        let any = says(b, its_head, block::LEAF);
        b.ins().brif(any, says_so, unsaid);
        b.switch_to_block(says_so);
        let bit = b.ins().iconst(types::I32, of_state(block::INSIDE));
        let counts = b.ins().band(its_head, bit);
        b.ins().brif(counts, asks, drops);
        b.switch_to_block(drops);
        self.has_word(b, to, 0);
        b.ins().jump(unsaid, &[]);
        b.switch_to_block(unsaid);
        // (A ring that goes through a function is known from the function.)
        let is_no_block = given.tag().is_some_and(|tag| tag > value::MAP);
        if its.is_some() || is_no_block {
            b.ins().jump(on, &[]);
        } else {
            if is_unknown {
                let looks = block(b, is_own);
                let how = IntCC::UnsignedLessThanOrEqual;
                let is_one = b.ins().icmp_imm_s(how, tag_of_it, i64::from(value::MAP));
                b.ins().brif(is_one, looks, on);
                b.switch_to_block(looks);
            }
            let head = head_of(b, bits);
            let any = says(b, head, block::LEAF);
            let holders = self.who_has(to);
            let alone = if holders.is_empty() {
                asks
            } else {
                block(b, true)
            };
            b.ins().brif(any, on, alone);
            if !holders.is_empty() {
                b.switch_to_block(alone);
                self.only_they_have(b, &holders, asks)?;
                b.ins().jump(on, &[]);
            }
        }
        b.switch_to_block(asks);
        let tag_of_it = match given.tag() {
            Some(tag) => b.ins().iconst(types::I32, i64::from(tag)),
            None => tag_of_it,
        };
        let (next, is_its_own) = (d.pc + d.width, reg.is_ones_own());
        self.the_runtime_hears(b, next, (is_a_map, to), (tag_of_it, bits), is_its_own);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        Ok(())
    }

    /// The way to the list or the map `to` from one that a register's place holds: that one, what was
    /// read out of it, and so on, each with the field instruction that read the next one. So it is with
    /// whatever is being put together in a variable: `node.kids.push(made(n))`.
    ///
    /// Nothing if nobody can say that way.
    ///
    /// The register that the first one was read from may have been read again since, as it is where a
    /// call came in between on one way. What it has now goes for that one then: whether the next one
    /// lies in there is asked anyway.
    fn who_has(&self, to: Value) -> Vec<(Value, Option<u32>)> {
        let mut way = vec![(to, None)];
        while way.len() <= DEEP {
            let (at, _) = way[way.len() - 1];
            // (Whoever was read on another way than this one has no name here.)
            let Some(out) = self.picture.came_from(at) else {
                break;
            };
            if !matches!(out.by, By::Field(_)) {
                break;
            }
            let now = out.held.map(|r| self.picture.regs[r as usize]);
            let now = match now.filter(|reg| reg.stored).map(|reg| reg.what) {
                _ if self.owned_by(out.of) > 0 => Some(out.of),
                Some(What::Block(value::MAP, at)) => Some(at),
                _ => None,
            };
            way.push((now.unwrap_or(out.of), Some(out.pc)));
            if now.is_some() {
                way.reverse();
                return way;
            }
        }
        Vec::new()
    }

    /// How many registers' places hold the list or the map at `block`.
    fn owned_by(&self, block: Value) -> i64 {
        let has = |reg: &&Reg| reg.stored && reg.what.at() == Some(block);
        self.picture.regs.iter().filter(has).count() as i64
    }

    /// The code goes on where nobody has any of these but those that are on the `way`, one after the
    /// other, and the registers whose places hold them ([`Walk::who_has`]). Whatever led to the last of
    /// them would have to come by there. Otherwise it goes to `asks`.
    ///
    /// Each was read out of the one before it. That may be long ago, with a call since. So it's asked
    /// whether it still lies there, from the first one on: whoever lies in one that is there is there.
    ///
    /// Of a value that is on its way, and lies in two places with one holder for both
    /// ([`Picture::unheld`]), the count says one less than there are. So none of these may be that:
    /// `node.kids.push(node)`, where `node` is read nevermore.
    fn only_they_have(
        &mut self,
        b: &mut Builder,
        way: &[(Value, Option<u32>)],
        asks: Block,
    ) -> Made<()> {
        let only_if = |b: &mut Builder, isnt: Value| {
            let next = b.create_block();
            b.set_cold_block(next);
            b.ins().brif(isnt, asks, next);
            b.switch_to_block(next);
        };
        for (n, (block, pc)) in way.iter().enumerate() {
            let holders = self.owned_by(*block) + i64::from(n > 0);
            let count = b.ins().load(types::I64, *block, block::COUNT as i32);
            let functions = b.ins().uload16(*block, block::FUNCTIONS as i32);
            let more = b.ins().iadd_imm_s(count, -holders);
            let more = b.ins().bor(more, functions);
            only_if(b, more);
            for at in self.picture.unheld.iter().filter_map(|what| what.at()) {
                let is_it = b.ins().icmp(IntCC::Equal, at, *block);
                only_if(b, is_it);
            }
            let (Some(pc), Some((next, _))) = (pc, way.get(n + 1)) else {
                break;
            };
            // Where the field lies, and in maps of which shape, is what that instruction went by: the
            // literal that made the map, or its own site.
            let name = self.g.code.get(*pc as usize).copied().flatten();
            let name = name
                .map(|d| self.name(d.c))
                .ok_or("a field without a name")?;
            let literal = self
                .g
                .reach
                .record(self.g.function_at(*pc), self.g.at(*pc).pc);
            let place = literal.and_then(|at| {
                let place = self.g.reach.place(at, self.named(name))?;
                Some((*self.shapes.get(&at)?, place))
            });
            let (shape, far) = match place {
                Some((shape, place)) => {
                    let far = i64::from(place) * block::ENTRY as i64;
                    (b.use_var(shape), b.ins().iconst(types::I64, far))
                }
                None => {
                    let (cells, cell) = self.cell(b, *pc)?;
                    let shape = b.ins().load(types::I32, cells, cell + SITE_SHAPE);
                    (shape, b.ins().uload16(cells, cell + SITE_OFFSET))
                }
            };
            // A map whose word is a shape and nothing else has its values behind its head.
            let word = self.word_of(b, *block);
            let other = b.ins().icmp(IntCC::NotEqual, word, shape);
            only_if(b, other);
            let there = b.ins().iadd(*block, far);
            let has = b.ins().load(types::I64, there, VALUES + PAYLOAD);
            let other = b.ins().icmp(IntCC::NotEqual, has, *next);
            only_if(b, other);
            let tag = b.ins().load(types::I8, there, VALUES + TAG);
            let other = b
                .ins()
                .icmp_imm_s(IntCC::UnsignedLessThan, tag, i64::from(value::LIST));
            only_if(b, other);
        }
        Ok(())
    }

    /// The map at `block` and its keys, if this body made it and `name` is none of them.
    fn lacks(&self, block: Value, name: u32) -> Option<(Map, Keys)> {
        let map = self.picture.maps.iter().find(|map| map.block == block)?;
        let keys = map.keys.filter(|_| !self.is_aside)?;
        let mut list = keys.list;
        while let Some(&(before, last)) = list.and_then(|list| self.keys_of.get(list)) {
            if last == name {
                return None;
            }
            list = before;
        }
        (keys.many < cigscript::shape::RECORD).then_some((*map, keys))
    }

    /// All keys of a map, which has room for so many and was made in this call in place: these
    /// names, one after the other.
    pub(super) fn all_keys(&mut self, names: &[u32], room: usize, within: u32) -> Keys {
        let none = Keys {
            list: None,
            many: 0,
            room,
            within,
        };
        names.iter().fold(none, |keys, name| self.and(keys, *name))
    }

    /// These keys, and `name` behind them.
    fn and(&mut self, keys: Keys, name: u32) -> Keys {
        let next = self.keys_of.len();
        let list = *(self.known_keys.entry((keys.list, name))).or_insert(next);
        if list == next {
            self.keys_of.push((keys.list, name));
        }
        Keys {
            list: Some(list),
            many: keys.many + 1,
            ..keys
        }
    }

    /// The write `d` puts a key into a map that this body made and that doesn't have it. So the
    /// value goes behind the last one, whose place is known here. What the site says is only
    /// which shape the map has then. That holds for a map of the shape that this one has now,
    /// and mostly it's the shape that the write before this one gave it.
    ///
    /// Where the site doesn't know it yet, or the map has no room, the runtime does the
    /// instruction, and the code goes on aside. The site of a function that is given its maps
    /// by several others may know it by the table.
    fn adds(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (map, keys): (Map, Keys),
        what: What,
    ) -> Made<()> {
        let (pc, next, name) = (d.pc, d.pc + d.width, self.name(d.b_u));
        if self.g.audits {
            let len = b.ins().uload32(map.block, MAP_LEN);
            let wrong = b.ins().icmp_imm_s(IntCC::NotEqual, len, keys.many as i64);
            self.is_so(b, wrong);
        }
        let (runtimes, on) = (b.create_block(), b.create_block());
        b.set_cold_block(runtimes);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        if keys.many >= keys.room {
            let room = b.ins().uload16(map.block, MAP_ROOM);
            let how = IntCC::UnsignedLessThanOrEqual;
            let full = b.ins().icmp_imm_s(how, room, keys.many as i64);
            let roomy = b.create_block();
            b.ins().brif(full, runtimes, roomy);
            b.switch_to_block(roomy);
        }
        let site = self.cell(b, pc)?;
        let to = b.declare_var(types::I32);
        let from = b.ins().uload16(site.0, site.1 + SITE_FROM);
        let shape = b.ins().uextend(types::I64, map.word);
        let known = b.ins().icmp(IntCC::Equal, from, shape);
        let own = b.create_block();
        let is_given = self.g.at(pc).within != keys.within;
        let others = if is_given { b.create_block() } else { runtimes };
        b.ins().brif(known, own, others);
        if is_given {
            let met = b.create_block();
            b.set_cold_block(others);
            b.set_cold_block(met);
            b.switch_to_block(others);
            let (row, ours) = self.row_of(b, site, shape);
            let from = b.ins().uload16(row, WAY_CELL + SITE_FROM);
            let known = b.ins().icmp(IntCC::Equal, from, shape);
            let known = b.ins().band(known, ours);
            b.ins().brif(known, met, runtimes);
            b.switch_to_block(met);
            let shape = b.ins().load(types::I32, row, WAY_CELL + SITE_SHAPE);
            b.def_var(to, shape);
            b.ins().jump(on, &[]);
        }
        let before = self.picture.clone();
        b.switch_to_block(runtimes);
        self.done_aside(b, d);
        self.picture.forget(|_| false);
        self.goes_aside(b, next);
        self.picture = before;
        b.switch_to_block(own);
        let shape = b.ins().load(types::I32, site.0, site.1 + SITE_SHAPE);
        b.def_var(to, shape);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.holds_too(b, next, Some(d.c), what);
        let far = keys.many as i64 * block::ENTRY as i64;
        let at = b.ins().iadd_imm_s(map.first, far);
        self.put(b, what, at, 0);
        let len = b.ins().iconst(types::I32, keys.many as i64 + 1);
        b.ins().store(len, map.block, MAP_LEN);
        let to = b.use_var(to);
        b.ins().store(to, map.block, SHAPE);
        // A map that came from elsewhere may be this one by another name.
        let made = &self.made;
        self.picture
            .maps
            .retain(|known| made.contains(&known.block));
        self.picture.keys.retain(|known| known.is_there);
        let keys = self.and(keys, name);
        for known in &mut self.picture.maps {
            if known.block == map.block {
                (known.word, known.like, known.keys) = (to, None, Some(keys));
            }
        }
        let field = Field {
            block: map.block,
            name,
            at,
            or_nowhere: false,
            or_none: false,
            holds: Holds::This(what),
        };
        self.now_holds(field, true);
        Ok(())
    }

    /// `map` may be one that gets the field of a write by it. That is so where it has the shape
    /// that the maps of `cell` had before they got theirs ([`cig_native::layout::FIELD_FROM`]).
    /// Then the code goes on in `lacks`, with the cell in `whose`. The cell is the place's own,
    /// or one in a row of the table, if the row is `ours`. The block that is given back is where
    /// it's another map.
    fn or_lacks_it(
        &mut self,
        b: &mut Builder,
        map: Map,
        (cell, ours): (Value, Option<Value>),
        (lacks, whose): (Block, Variable),
    ) -> Block {
        let other = b.create_block();
        b.set_cold_block(other);
        let from = b.ins().uload16(cell, SITE_FROM);
        let shape = self.shape_in(b, map.word);
        let mut is_one = b.ins().icmp(IntCC::Equal, from, shape);
        if let Some(ours) = ours {
            is_one = b.ins().band(is_one, ours);
        }
        b.def_var(whose, cell);
        b.ins().brif(is_one, lacks, other);
        other
    }

    /// `map` gets a field here, and the cell in `whose` says where and which shape it has then.
    /// If there is room, `what` goes behind its last value. No value has moved, so the code goes
    /// on in `on` as if the field had been there: it lies `at`, and the map's word is `word`.
    ///
    /// A map without room is the runtime's, and so is one that the code knows by another name,
    /// whose word would be an old one there.
    fn gets_a_key(
        &mut self,
        b: &mut Builder,
        whose: Variable,
        (map, what): (Map, What),
        (runtimes, on): (Block, Block),
        (at, word): (Variable, Variable),
    ) {
        let puts = b.create_block();
        b.set_cold_block(puts);
        let len = b.ins().uload32(map.block, MAP_LEN);
        let room = b.ins().uload16(map.block, MAP_ROOM);
        let mut cant = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, len, room);
        for known in &self.picture.maps {
            if known.block != map.block {
                let same = b.ins().icmp(IntCC::Equal, known.block, map.block);
                cant = b.ins().bor(cant, same);
            }
        }
        b.ins().brif(cant, runtimes, puts);
        b.switch_to_block(puts);
        let cell = b.use_var(whose);
        let first = b.ins().load(ADDRESS, map.block, MAP_ITEMS);
        let distance = b.ins().uload16(cell, SITE_OFFSET);
        let place = b.ins().iadd(first, distance);
        self.count(b, what);
        self.put(b, what, place, 0);
        let len = b.ins().iadd_imm_s(len, 1);
        let len = b.ins().ireduce(types::I32, len);
        b.ins().store(len, map.block, MAP_LEN);
        let to = b.ins().load(types::I32, cell, SITE_SHAPE);
        let elsewhere = b.ins().iconst(types::I32, ELSEWHERE);
        let elsewhere = b.ins().band(map.word, elsewhere);
        let now = b.ins().bor(to, elsewhere);
        b.ins().store(now, map.block, SHAPE);
        b.def_var(at, place);
        b.def_var(word, now);
        b.ins().jump(on, &[]);
    }

    /// The instruction `d` wrote the field `name` of the map at `block`, which nobody knew to
    /// have one. What was known of the maps of a literal ends where they may have got a key by
    /// that: they have another shape from here on. If `block` is of a literal without such a
    /// name, it got the key for sure, and that is the answer.
    ///
    /// The runtime adds a key, so the code that runs goes on aside, where nothing is known of
    /// any map. This is the way beside it, on which every map was as expected. No run takes
    /// it, and still a loop begins with what it knows ([`Walk::keep_known`]).
    fn has_grown(&mut self, d: &DecodedInstr, block: Value, name: u32) -> bool {
        let by = (self.g.function_at(d.pc), self.g.at(d.pc).pc);
        let has = |at| self.g.reach.place(at, self.named(name)).is_some();
        let grown = |map: &Map| {
            let own = map.block == block;
            map.like
                .is_some_and(|at| own && !has(at) || self.g.reach.may_grow(by, at))
        };
        let all = self.picture.maps.iter().filter(|map| grown(map));
        let all: Vec<Value> = all.map(|map| map.block).collect();
        self.picture.maps.retain(|map| !all.contains(&map.block));
        self.picture
            .fields
            .retain(|field| !all.contains(&field.block));
        all.contains(&block)
    }

    /// `what` lies at `at` from here on, so many bytes behind it.
    pub(super) fn put(&mut self, b: &mut Builder, what: What, at: Value, far: i32) {
        let (tag, bits) = self.parts(b, what);
        b.ins().store(tag, at, far + TAG);
        match what {
            What::Null => {}
            What::Float(v) => b.ins().store(v, at, far + PAYLOAD),
            _ => b.ins().store(bits, at, far + PAYLOAD),
        }
    }

    /// What is known of the value that lies where this one does.
    pub(super) fn older(&self, holds: Holds) -> Older {
        match holds {
            Holds::This(what) if self.picture.is_a_number(what) => Older::Number,
            holds => holds.tag().map_or(Older::Unknown, Older::Is),
        }
    }

    /// The value `what` is stored at `at` by the instruction `d`, where another lies: `had`
    /// says what is known of it. That one is let go of. Where nobody else holds it the
    /// runtime does the instruction, in `runtimes` if there is such a block already.
    ///
    /// If there is none, `what` gets its holder first: from register `of`, if it is that
    /// one's and nobody reads it again. It may wait for the holder of the place where it lies now
    /// ([`Walk::can_wait`]).
    pub(super) fn replaces(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (at, had): (Value, Older),
        what: What,
        (of, runtimes): (Option<u32>, Option<Block>),
    ) {
        let (next, cold) = (d.pc + d.width, b.is_cold());
        self.all_are_held();
        let waits = |of: u32| !cold && runtimes.is_none() && self.can_wait(next, of, what);
        let waits = of.is_some_and(waits);
        if runtimes.is_none() && !waits {
            self.holds_too(b, next, of, what);
        }
        let done = b.create_block();
        if cold {
            b.set_cold_block(done);
        }
        if had.may_own() {
            let tag = b.ins().load(types::I8, at, TAG);
            let owns = Self::owns(b, tag);
            let [aside, others, last, on] = [(); 4].map(|()| b.create_block());
            // Where the old value owns memory in most cases, mostly somebody else has it too,
            // and one holder less is all there is to it: straight on. Elsewhere it's aside.
            let is_usual = had != Older::Unknown || self.mostly_owns(d);
            b.set_cold_block(last);
            if cold || !is_usual {
                b.set_cold_block(aside);
                b.set_cold_block(others);
            }
            if cold {
                b.set_cold_block(on);
            }
            b.ins().brif(owns, aside, on);
            b.switch_to_block(aside);
            let old = b.ins().load(types::I64, at, PAYLOAD);
            let holders = b.ins().load(types::I64, old, COUNT);
            let alone = b.ins().icmp_imm_s(IntCC::Equal, holders, 1);
            b.ins().brif(alone, last, others);
            b.switch_to_block(last);
            if let Some(runtimes) = runtimes {
                b.ins().jump(runtimes, &[]);
            } else {
                // The new value lies there before the old one goes. That one may be the
                // last holder of the very map, or of what was lent. If the new one was
                // made here, so was the old one most likely, and nobody else has it.
                let often = matches!(what, What::Block(_, at) if self.made.contains(&at));
                if waits {
                    self.count(b, what);
                }
                self.put_over(b, what, at, had);
                self.meanwhile_held(b, next, &[], |w, b| {
                    let ctx = b.use_var(w.ctx);
                    b.ins().store(tag, ctx, SLOTS + TAG);
                    b.ins().store(old, ctx, SLOTS + PAYLOAD);
                    let slots = b.ins().iadd_imm_s(ctx, i64::from(SLOTS));
                    w.lets_go_at(b, slots, 1, often);
                });
                if waits {
                    // It lies where nobody has counted it again. If that was its last holder, it
                    // hung on what went, or was that itself: the two places are one, and nobody
                    // would let go of it when that gets something else. The body leaves.
                    let mut gone = None;
                    self.one_less(b, what, &mut gone);
                    self.picture.unheld.push(what);
                    if let Some(gone) = gone {
                        self.hand_over_if(b, gone, next);
                    }
                    self.picture.unheld.clear();
                }
                b.ins().jump(done, &[]);
            }
            b.switch_to_block(others);
            let less = b.ins().iadd_imm_s(holders, -1);
            b.ins().store(less, old, COUNT);
            b.ins().jump(on, &[]);
            b.switch_to_block(on);
        }
        if runtimes.is_some() {
            self.count(b, what);
        }
        self.put_over(b, what, at, had);
        b.ins().jump(done, &[]);
        b.switch_to_block(done);
        if waits {
            self.picture.unheld.push(what);
        }
    }

    /// Whether the value that `d` writes over owns memory in most cases: by all that is ever
    /// put in a field of that name, and for an item by what comes there now. A null beside
    /// such values is usual, and a number isn't.
    fn mostly_owns(&self, d: &DecodedInstr) -> bool {
        let kinds = match d.op {
            Op::SETFIELD => self.g.reach.name(self.named(d.b_u)),
            Op::SETINDEX => self.picture.regs[d.c as usize].likely,
            _ => return false,
        };
        let kinds = kinds.without(Kinds::NULL);
        let plain = [Kinds::INT, Kinds::FLOAT, Kinds::BOOL];
        kinds != Kinds::default() && !plain.iter().any(|kind| kinds.may_be(*kind))
    }

    /// [`Walk::put`], where another value lies: one of the same kind has its tag there.
    pub(super) fn put_over(&mut self, b: &mut Builder, what: What, at: Value, had: Older) {
        if what.tag().map(Older::Is) != Some(had) {
            return self.put(b, what, at, 0);
        }
        match what {
            What::Null => {}
            What::Float(v) => b.ins().store(v, at, PAYLOAD),
            what => {
                let (_, bits) = self.parts(b, what);
                b.ins().store(bits, at, PAYLOAD);
            }
        }
    }

    /// Where the item lies that `d` names by the list in `list` and the index in
    /// `index`: the body leaves at its pc where there is none.
    ///
    /// One that was looked at before, and nobody may have changed the list since, is there.
    fn item(&mut self, b: &mut Builder, pc: u32, list: u32, index: u32) -> Made<Item> {
        let block = self.as_one(b, pc, list, value::LIST)?;
        let index = self.as_one(b, pc, index, value::INT)?;
        let known = self
            .picture
            .items
            .iter()
            .find(|item| item.block == block && self.is_same(item.index, index));
        if let Some(known) = known.copied() {
            self.audit_item(b, &known);
            return Ok(known);
        }
        let list = self.ask_list(b, block);
        let within = self.index_in(b, pc, index, list.len);
        let far = b.ins().imul_imm_s(within, value::SIZE as i64);
        let item = Item {
            block,
            index,
            at: b.ins().iadd(list.items, far),
            holds: Holds::Nobody,
        };
        if self.picture.items.len() >= REMEMBERED {
            self.picture.items.remove(0);
        }
        self.picture.items.push(item);
        Ok(item)
    }

    /// [`Walk::item`] in front of the block at `pc`. With an index that isn't within the list the
    /// body leaves there, and the bytecode finds out whether anybody wants the item. Where it's
    /// certain that somebody does, the second version of the block may go on ([`Ahead::or_second`]).
    /// That knows of an index that counts from the end.
    ///
    /// A loop's head has no second version to go on in, so there the item of an index below zero is
    /// found here, once for all turns.
    pub(super) fn item_in_front(&mut self, b: &mut Builder, pc: u32, ahead: &Ahead) -> Made<Item> {
        let (What::Block(value::LIST, block), What::Int(index)) = (
            self.picture.regs[ahead.list as usize].what,
            self.picture.regs[ahead.index as usize].what,
        ) else {
            return Err("a list or an index that a loop lost".to_string());
        };
        let is = |item: &&Item| item.block == block && self.is_same(item.index, index);
        if let Some(known) = self.picture.items.iter().find(is).copied() {
            return Ok(known);
        }
        let list = self.ask_list(b, block);
        let within = if ahead.or_second {
            let inside = b.ins().icmp(IntCC::UnsignedLessThan, index, list.len);
            self.or_second(b, inside, pc);
            index
        } else {
            self.at_either_end(b, pc, (index, list.len), ahead.counts)
        };
        let far = b.ins().imul_imm_s(within, value::SIZE as i64);
        let item = Item {
            block,
            index,
            at: b.ins().iadd(list.items, far),
            holds: Holds::Nobody,
        };
        self.picture.items.push(item);
        Ok(item)
    }

    /// Whether two ints are the same one: one value, or one constant.
    pub(super) fn is_same(&self, x: Value, y: Value) -> bool {
        let known = |v: Value| self.constants.get(&v.index());
        x == y || known(x).is_some() && known(x) == known(y)
    }

    /// In a build that audits: the item lies there, within its list, and holds that.
    fn audit_item(&mut self, b: &mut Builder, item: &Item) {
        if !self.g.audits {
            return;
        }
        let list = self.ask_list(b, item.block);
        let far = b.ins().isub(item.at, list.items);
        let all = b.ins().imul_imm_s(list.len, value::SIZE as i64);
        let outside = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, far, all);
        self.is_so(b, outside);
        self.audit_holds(b, item.at, item.holds);
    }

    /// The item was read, or `is_written`, and holds `what`. Any other one that is known may be
    /// that one too, by another index or under another name of the list: what is known of it
    /// then is its kind, if that is the same. If it holds the same value it does so either way.
    pub(super) fn item_holds(&mut self, of: &Item, what: What, is_written: bool) {
        let same: Vec<bool> = (self.picture.items.iter())
            .map(|item| item.block == of.block && self.is_same(item.index, of.index))
            .collect();
        let known = |v: Value| self.constants.get(&v.index());
        let others: Vec<bool> = (self.picture.items.iter())
            .map(|item| {
                item.block == of.block
                    && known(item.index).is_some()
                    && known(of.index).is_some()
                    && known(item.index) != known(of.index)
                    && known(item.index).is_some_and(|n| *n >= 0)
                    && known(of.index).is_some_and(|n| *n >= 0)
            })
            .collect();
        for ((item, same), is_another) in self.picture.items.iter_mut().zip(same).zip(others) {
            if same {
                item.holds = Holds::This(what);
            } else if is_written && !is_another && item.holds != Holds::This(what) {
                let tag = item.holds.tag().filter(|tag| what.tag() == Some(*tag));
                item.holds = tag.map_or(Holds::Nobody, Holds::One);
            }
        }
    }

    /// Which of `len` items an index names: one below zero counts from the end, which
    /// is the second version's to do where nobody knows it. The body leaves at `pc`
    /// where there is no such item.
    fn index_in(&mut self, b: &mut Builder, pc: u32, index: Value, len: Value) -> Value {
        if self.picture.inside.contains(&(index, len)) {
            if self.g.audits {
                let outside = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, index, len);
                self.is_so(b, outside);
            }
            return index;
        }
        if self.constants.contains_key(&index.index()) {
            return self.at_either_end(b, pc, (index, len), false);
        }
        if self.is_sure(pc) {
            let outside = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, index, len);
            self.leave_if(b, outside, pc, true);
            return index;
        }
        if !self.is_aside {
            let inside = b.ins().icmp(IntCC::UnsignedLessThan, index, len);
            self.or_aside(b, inside, pc);
            return index;
        }
        self.at_either_end(b, pc, (index, len), false)
    }

    /// Which of `len` items an index names that may count from the end. The body leaves at `pc`
    /// where there is no such item, and the runtime counts that if it `counts`.
    fn at_either_end(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (index, len): (Value, Value),
        counts: bool,
    ) -> Value {
        if let Some(known) = self.constants.get(&index.index()).copied() {
            let at = match known < 0 {
                true => b.ins().iadd_imm_s(len, known),
                false => index,
            };
            let outside = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, at, len);
            self.leave_if(b, outside, pc, counts);
            return at;
        }
        let at = b.declare_var(types::I64);
        b.def_var(at, index);
        let (other, on) = (b.create_block(), b.create_block());
        b.set_cold_block(other);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        let inside = b.ins().icmp(IntCC::UnsignedLessThan, index, len);
        b.ins().brif(inside, on, other);
        b.switch_to_block(other);
        let from_the_end = b.ins().iadd(index, len);
        let outside = b
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, from_the_end, len);
        self.leave_if(b, outside, pc, counts);
        b.def_var(at, from_the_end);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        b.use_var(at)
    }

    /// Whether the registers are a list and an index of one, as far as anybody can
    /// say.
    fn is_item(&self, list: u32, index: u32) -> Made<bool> {
        let is = |r: u32, tag: u8| -> Made<bool> {
            let likely = tag_but_null(self.picture.regs[r as usize].likely);
            Ok(self.what(r)?.tag().or(likely) == Some(tag))
        };
        Ok(is(list, value::LIST)? && is(index, value::INT)?)
    }

    /// Whether `d` reads a character of a text, by what is known or expected. What
    /// `s[i] += v` reads is none: that is an error, and the runtime says so. Two `nop`s
    /// are behind it.
    fn is_letter(&self, d: &DecodedInstr) -> Made<bool> {
        let is = |r: u32, tag: u8| -> Made<bool> {
            let likely = tag_but_null(self.picture.regs[r as usize].likely);
            Ok(self.what(r)?.tag().or(likely) == Some(tag))
        };
        let is_nop = |n: u32| {
            let after = self.g.code.get((d.pc + d.width + n) as usize);
            after.copied().flatten().is_some_and(|d| d.op == Op::NOP)
        };
        Ok(is(d.b_u, value::STR)? && is(d.c, value::INT)? && !(is_nop(0) && is_nop(1)))
    }

    /// `s[i]` of a text. The runtime keeps one text for each character of one byte, and where
    /// every character of `s` is known to be one, it's one of those: the byte says which
    /// ([`cig_native::Context::letters`]). Nothing is made, and nobody has to hold it.
    ///
    /// The runtime does it where that isn't known yet, or no such text was asked for so far,
    /// and for a character from the end and one that isn't there. It reads a short text whole
    /// then, and knows it from there on.
    fn letter(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let text = self.as_one(b, pc, d.b_u, value::STR)?;
        let index = self.as_one(b, pc, d.c, value::INT)?;
        let ctx = b.use_var(self.ctx);
        let row = b.ins().load(ADDRESS, ctx, CTX_LETTERS);
        let said = b.ins().load(types::I64, text, texts::SAID);
        let len = b.ins().ushr_imm_u(said, 1);
        let is_there = b.ins().icmp(IntCC::UnsignedLessThan, index, len);
        let one_byte = b.ins().iconst(types::I64, texts::ONE_BYTE);
        let bit = b.ins().band(said, one_byte);
        let is_one_byte = b.ins().icmp_imm_s(IntCC::NotEqual, bit, 0);
        let has_row = b.ins().icmp_imm_s(IntCC::NotEqual, row, 0);
        let is = b.ins().band(is_there, is_one_byte);
        let is = b.ins().band(is, has_row);
        let gives = (b.declare_var(types::I8), b.declare_var(types::I64));
        let one = b.declare_var(types::I64);
        let [has, miss, on] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(miss);
        if b.is_cold() {
            b.set_cold_block(has);
            b.set_cold_block(on);
        }
        b.ins().brif(is, has, miss);
        b.switch_to_block(has);
        let at = b.ins().iadd(text, index);
        let byte = b.ins().load(types::I8, at, texts::BYTES);
        let byte = b.ins().uextend(types::I64, byte);
        b.def_var(one, byte);
        let far = b.ins().imul_imm_s(byte, 8);
        let at = b.ins().iadd(row, far);
        let letter = b.ins().load(types::I64, at, 0);
        b.def_var(gives.1, letter);
        b.ins().jump(on, &[]);
        b.switch_to_block(miss);
        if self.is_aside {
            self.aside_gives(b, d, gives, Some(value::STR))?;
            let text = b.use_var(gives.1);
            let byte = Self::only_byte(b, text);
            b.def_var(one, byte);
        } else {
            self.kept_letter(b, d, gives.1, one)?;
        }
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let (text, byte) = (b.use_var(gives.1), b.use_var(one));
        self.letters.insert(text.index(), (byte, !self.is_aside));
        let what = What::Block(value::STR, text);
        // In the second version it may be a new text, which its register's place holds.
        let by = match self.is_aside {
            true => By::Place(d.a),
            false => By::Always,
        };
        self.set(b, next, d.a, what, Kinds::TEXT);
        self.is_lent(d.a, by, None);
        Ok(())
    }

    /// The runtime does `s[i]` in a block that seldom runs. A character of one byte is the
    /// text that it keeps for that one, as the one that machine code finds is: `gives` is lent
    /// that, and `one` is its byte. Any other is a new text, which only its register's place
    /// holds. The code goes on with that one aside.
    fn kept_letter(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        gives: Variable,
        one: Variable,
    ) -> Made<()> {
        let (r, next) = (d.a, d.pc + d.width);
        let mut was = self.picture.clone();
        self.keep_what_it_lent(&mut was, d);
        self.done_aside(b, d);
        let text = self.as_one(b, next, r, value::STR)?;
        let byte = Self::only_byte(b, text);
        self.letters.insert(text.index(), (byte, false));
        let is_kept = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, byte, NO_BYTE);
        let sure = self.is_sure(d.pc);
        self.or_away(b, is_kept, next, sure);
        self.is_the_kept_one(b, text, byte);
        // What its place holds of it is given back with whatever else was counted for this.
        let mut before = was.clone();
        before.regs[r as usize] = Reg {
            what: What::Block(value::STR, text),
            stored: false,
            owns: false,
            by: By::Always,
            ..was.regs[r as usize]
        };
        self.lend_again(b, next, &before);
        b.def_var(gives, text);
        b.def_var(one, byte);
        self.picture = was;
        Ok(())
    }

    /// The byte of a text that has just one, and [`NO_BYTE`] of any other.
    pub(super) fn only_byte(b: &mut Builder, text: Value) -> Value {
        let said = b.ins().load(types::I64, text, texts::SAID);
        let len = b.ins().ushr_imm_u(said, 1);
        let is = b.ins().icmp_imm_s(IntCC::Equal, len, 1);
        let byte = b.ins().load(types::I8, text, texts::BYTES);
        let byte = b.ins().uextend(types::I64, byte);
        let none = b.ins().iconst(types::I64, NO_BYTE);
        b.ins().select(is, byte, none)
    }

    pub(super) fn getindex(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        if self.is_letter(d)? {
            return self.letter(b, d);
        }
        if self.is_by_key(Of::Reg(d.b_u), Of::Reg(d.c))? {
            return self.item_by_key(b, d);
        }
        let likely = self.g.leaves(d.pc);
        let of = [(Of::Reg(d.b_u), value::LIST), (Of::Reg(d.c), value::INT)];
        if self.is_item(d.b_u, d.c)? || self.goes_on_with(b, d.pc, &of)? {
            let item = self.item(b, d.pc, d.b_u, d.c)?;
            let is_asked = tag_of(likely).is_none_or(|tag| tag == value::NULL);
            let what = match item.holds {
                Holds::This(what) if is_asked || what.tag().is_some() => what,
                holds => self.read(b, d.pc, item.at, likely, holds),
            };
            self.item_holds(&item, what, false);
            let (from, of) = (
                self.picture.regs[d.b_u as usize].root(),
                self.block_in(d.b_u),
            );
            self.set(b, d.pc + d.width, d.a, what, likely);
            self.is_lent(d.a, By::Item, from);
            self.came_out_of(d.a, of, By::Item);
            return Ok(());
        }
        let may_be = |r: u32, tag: u8| -> Made<bool> {
            let kinds = self.kinds_of(Of::Reg(r))?;
            Ok(kinds.may_be(kinds_with(tag)))
        };
        if !(may_be(d.b_u, value::LIST)? && may_be(d.c, value::INT)?) {
            return self.by_the_runtime(b, d);
        }
        // A list and an int, or whatever else: the runtime has the item then.
        let (list, index) = (
            self.whole_of(b, Of::Reg(d.b_u))?,
            self.whole_of(b, Of::Reg(d.c))?,
        );
        let ((tl, list), (ti, index)) = (self.parts(b, list), self.parts(b, index));
        let gives = (b.declare_var(types::I8), b.declare_var(types::I64));
        let (miss, on) = (b.create_block(), b.create_block());
        b.set_cold_block(miss);
        let other = b.ins().bxor_imm_s(tl, i64::from(value::LIST));
        let not_int = b.ins().bxor_imm_s(ti, i64::from(value::INT));
        let either = b.ins().bor(other, not_int);
        let is = b.ins().icmp_imm_s(IntCC::Equal, either, 0);
        let has = b.create_block();
        b.ins().brif(is, has, miss);
        b.switch_to_block(has);
        self.nobody_borrows(b, list);
        let len = b.ins().load(types::I64, list, LIST_LEN);
        let index = self.index_in(b, d.pc, index, len);
        let items = b.ins().load(ADDRESS, list, LIST_ITEMS);
        let far = b.ins().imul_imm_s(index, value::SIZE as i64);
        let at = b.ins().iadd(items, far);
        let tag = b.ins().load(types::I8, at, TAG);
        let bits = b.ins().load(types::I64, at, PAYLOAD);
        b.def_var(gives.0, tag);
        b.def_var(gives.1, bits);
        b.ins().jump(on, &[]);
        b.switch_to_block(miss);
        self.aside_gives(b, d, gives, None)?;
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let what = What::Any(b.use_var(gives.0), b.use_var(gives.1));
        let (from, of) = (
            self.picture.regs[d.b_u as usize].root(),
            self.block_in(d.b_u),
        );
        self.set(b, d.pc + d.width, d.a, what, likely);
        self.is_lent(d.a, By::Item, from);
        self.came_out_of(d.a, of, By::Item);
        Ok(())
    }

    pub(super) fn setindex(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        if self.is_by_key(Of::Reg(d.a), Of::Reg(d.b_u))? {
            return self.set_by_key(b, d);
        }
        let of = [(Of::Reg(d.a), value::LIST), (Of::Reg(d.b_u), value::INT)];
        let is_one = self.is_item(d.a, d.b_u)? || self.goes_on_with(b, d.pc, &of)?;
        if !is_one {
            // Where it may be a list and an int, it is taken for them if it is.
            let (kl, ki) = (self.kinds_of(Of::Reg(d.a))?, self.kinds_of(Of::Reg(d.b_u))?);
            if !(kl.may_be(Kinds::LIST) && ki.may_be(Kinds::INT)) {
                return self.by_the_runtime(b, d);
            }
        }
        self.look_if_unseen(b, d.c)?;
        let what = self.what(d.c)?;
        if is_one {
            let item = self.item(b, d.pc, d.a, d.b_u)?;
            if item.holds == Holds::This(what) {
                return Ok(());
            }
            let (of, had) = (self.block_in(d.a), self.older(item.holds));
            let taker = match had.may_own() {
                true => self.who_takes(d.pc + d.width, item.holds),
                false => None,
            };
            if had.may_own() && taker.is_none() {
                self.hold_what_is_lent(b, (d.pc, d.pc + d.width), By::Item, of);
                self.replaces(b, d, (item.at, had), what, (Some(d.c), None));
            } else {
                self.moves_in(b, d, (item.at, had), (d.c, what), taker);
            }
            self.item_holds(&item, what, true);
            return Ok(());
        }
        let of = self.block_in(d.a);
        self.hold_what_is_lent(b, (d.pc, d.pc + d.width), By::Item, of);
        let (list, index) = (
            self.whole_of(b, Of::Reg(d.a))?,
            self.whole_of(b, Of::Reg(d.b_u))?,
        );
        let ((tl, list), (ti, index)) = (self.parts(b, list), self.parts(b, index));
        let (miss, has, on) = (b.create_block(), b.create_block(), b.create_block());
        b.set_cold_block(miss);
        let other = b.ins().bxor_imm_s(tl, i64::from(value::LIST));
        let not_int = b.ins().bxor_imm_s(ti, i64::from(value::INT));
        let either = b.ins().bor(other, not_int);
        let is = b.ins().icmp_imm_s(IntCC::Equal, either, 0);
        b.ins().brif(is, has, miss);
        b.switch_to_block(has);
        let was = self.picture.clone();
        let list = self.ask_list(b, list);
        let index = self.index_in(b, d.pc, index, list.len);
        let far = b.ins().imul_imm_s(index, value::SIZE as i64);
        let at = b.ins().iadd(list.items, far);
        self.replaces(b, d, (at, Older::Unknown), what, (None, None));
        b.ins().jump(on, &[]);
        // A map under a key, or an error: a map may be another one behind it.
        b.switch_to_block(miss);
        self.picture = was.clone();
        self.done_aside(b, d);
        self.lend_again(b, d.pc + d.width, &was);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.picture = was;
        self.picture.forget(|_| false);
        Ok(())
    }

    /// `iterprep A` of a loop in which nothing writes to the list ([`crate::walked`]). The loop's
    /// register has the list itself, lent as behind a `mov`, and the next one a zero.
    ///
    /// Where nobody knows what is walked it may be a text or a map, and of those the runtime
    /// makes a list. So it does of a list that the loop writes to by some other name, which is
    /// asked here. So the loop has either in its place there, with a holder.
    pub(super) fn begins_a_walk(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, next, of) = (d.pc, d.pc + d.width, Of::Reg(d.a));
        let (list, index) = (d.a + 1, d.a + 2);
        let kinds = self.kinds_of(of)?;
        if !kinds.may_be(Kinds::LIST) {
            return self.by_the_runtime(b, d);
        }
        let is_one = tag_but_null(kinds) == Some(value::LIST);
        // What the loop writes to. Of what nobody reads any more a turn puts something else into the
        // register first. In a call in place that was said of the function, and all are read.
        let mut through = self.g.flow.begins.get(&pc).cloned().unwrap_or_default();
        if self.g.at(pc).within == 0 {
            through.retain(|to| self.is_live(pc, to.register));
        }
        if through.iter().any(|to| !self.is_live(pc, to.register)) {
            return self.by_the_runtime(b, d);
        }
        let none = self.int(b, 0);
        if through.is_empty() && is_one && self.goes_on_with(b, pc, &[(of, value::LIST)])? {
            let of = self.picture.regs[d.a as usize];
            self.set(b, next, list, of.what, Kinds::LIST);
            let by = match of.stored {
                true => By::Place(d.a),
                false => of.by,
            };
            self.is_lent(list, by, of.root());
            self.set(b, next, index, What::Int(none), Kinds::INT);
            return Ok(());
        }
        // What lies where the index comes goes first. It may have been all that held what another
        // register is lent, and then the body leaves: in front of this, since behind it the loop's
        // register has a list that nobody has read yet.
        self.lie_empty(b, pc, vec![index]);
        let (tag, bits) = self.look(b, d.a)?;
        self.set(b, next, index, What::Int(none), Kinds::INT);
        let gives = b.declare_var(types::I64);
        let [own, other, on] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(other);
        if b.is_cold() {
            b.set_cold_block(own);
            b.set_cold_block(on);
        }
        let mut is = b
            .ins()
            .icmp_imm_s(IntCC::Equal, tag, i64::from(value::LIST));
        for to in through {
            let (tag, its) = self.look(b, to.register)?;
            if to.writes {
                // The same bits under another tag are no list. That has a copy for nothing.
                let another = b.ins().icmp(IntCC::NotEqual, its, bits);
                is = b.ins().band(is, another);
            }
            if to.calls {
                let map = i64::from(value::MAP);
                let has_no_own = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, tag, map);
                is = b.ins().band(is, has_no_own);
            }
        }
        b.ins().brif(is, own, other);
        let mut was = self.picture.clone();
        self.keep_what_it_lent(&mut was, d);
        let has = |what: What| Reg {
            what,
            ..Reg::found(Kinds::LIST)
        };
        b.switch_to_block(own);
        self.set(b, next, list, What::Block(value::LIST, bits), Kinds::LIST);
        self.store(b, next, list);
        b.def_var(gives, bits);
        b.ins().jump(on, &[]);
        b.switch_to_block(other);
        self.picture = was.clone();
        self.by_the_runtime(b, d)?;
        b.set_cold_block(b.current_block().ok_or("no block is filled")?);
        let made = self.as_one(b, next, list, value::LIST)?;
        b.def_var(gives, made);
        let mut before = was.clone();
        before.regs[list as usize] = has(What::Block(value::LIST, made));
        self.lend_again(b, next, &before);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.picture = was;
        self.picture.regs[list as usize] = has(What::Block(value::LIST, b.use_var(gives)));
        Ok(())
    }

    /// `callm A, "push", 1`: one item more at the end of the list in `R(A)`, which
    /// is what the call gives. Where there is no room the runtime makes some, and says where
    /// the items lie from then on ([`cig_native::Helpers::make_room`]). The item goes there
    /// all the same.
    pub(super) fn push(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let kinds = self.kinds_of(Of::Reg(d.a))?;
        if !kinds.may_be(Kinds::LIST) {
            return self.by_the_runtime(b, d);
        }
        // Nothing else has a `push` but a map with a function under that name.
        let block = self.as_one(b, pc, d.a, value::LIST)?;
        self.look_if_unseen(b, d.a + 1)?;
        let what = self.what(d.a + 1)?;
        let list = self.ask_list(b, block);
        let full = is_full(b, list);
        let items = b.declare_var(ADDRESS);
        b.def_var(items, list.items);
        let (asks, on) = (b.create_block(), b.create_block());
        b.set_cold_block(asks);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(full, asks, on);
        b.switch_to_block(asks);
        let lie = self.helper(b, HLP_MAKE_ROOM, self.room_sig, &[block]);
        b.def_var(items, lie);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.holds_too(b, next, Some(d.a + 1), what);
        let items = b.use_var(items);
        let far = b.ins().imul_imm_s(list.len, value::SIZE as i64);
        let at = b.ins().iadd(items, far);
        self.put(b, what, at, 0);
        let len = b.ins().iadd_imm_s(list.len, 1);
        b.ins().store(len, block, LIST_LEN);
        // Any other list that somebody asked may be this one, under another name.
        self.picture.forget_lists();
        self.picture.lists.push(List { block, items, len });
        Ok(())
    }

    /// `xs.pop()`: the last item goes from the list into the register, with the holder that it
    /// had there. A list of nothing gives null.
    pub(super) fn pop(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let of = popped_from(self.g.f, d).ok_or("an item of nothing")?;
        if !self.kinds_of(Of::Reg(of))?.may_be(Kinds::LIST) {
            return self.by_the_runtime(b, d);
        }
        // Nothing else has a `pop` but a map with a function under that name.
        let block = self.as_one(b, pc, of, value::LIST)?;
        // Whoever was lent the item holds it from here on, for the register's place may let
        // go of it first.
        self.hold_what_is_lent(b, (pc, next), By::Item, Some(block));
        self.picture.goes_from(Some(By::Item));
        let list = self.ask_list(b, block);
        let (tag, bits) = (b.declare_var(types::I8), b.declare_var(types::I64));
        let [none, has, on] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(none);
        if b.is_cold() {
            b.set_cold_block(has);
            b.set_cold_block(on);
        }
        let is_empty = b.ins().icmp_imm_s(IntCC::Equal, list.len, 0);
        b.ins().brif(is_empty, none, has);
        b.switch_to_block(none);
        let null = b.ins().iconst(types::I8, i64::from(value::NULL));
        let zero = b.ins().iconst(types::I64, 0);
        b.def_var(tag, null);
        b.def_var(bits, zero);
        b.ins().jump(on, &[]);
        b.switch_to_block(has);
        let last = b.ins().iadd_imm_s(list.len, -1);
        let far = b.ins().imul_imm_s(last, value::SIZE as i64);
        let at = b.ins().iadd(list.items, far);
        let (its, v) = (
            b.ins().load(types::I8, at, TAG),
            b.ins().load(types::I64, at, PAYLOAD),
        );
        b.ins().store(last, block, LIST_LEN);
        b.def_var(tag, its);
        b.def_var(bits, v);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        // It has one item less, and any other list that somebody asked may be this one.
        self.picture.forget_lists();
        let what = What::Any(b.use_var(tag), b.use_var(bits));
        self.gets(b, next, d.a, what, self.g.leaves(pc));
        Ok(())
    }

    /// `len(x)` and `x.len()` of a list or a text, and `len(x)` of a map.
    ///
    /// `x.len()` of a map may be a function of its own, which can change whatever this body
    /// knows. Of one that's known to be a map the runtime does it, and all that's known is
    /// forgotten. So where nobody knows what `x` is, the body leaves with a map. Where a mark says
    /// that one has come before, the code goes on aside with it, and the runtime does it there.
    pub(super) fn length(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let of = length_of(self.g.f, d).ok_or("a length of nothing")?;
        let likely = tag_but_null(self.picture.regs[of as usize].likely);
        let of_maps = matches!(d.op, Op::CALLB | Op::CALLB_L);
        match self.what(of)?.tag().or(likely) {
            Some(value::MAP) if of_maps => {
                let block = self.as_one(b, d.pc, of, value::MAP)?;
                let [miss, on] = [(); 2].map(|()| b.create_block());
                if b.is_cold() {
                    b.set_cold_block(on);
                }
                let n = b.declare_var(types::I64);
                self.keys(b, block, n, (miss, on));
                self.counted_aside(b, d, n, (miss, on))?;
                let n = b.use_var(n);
                self.gives(b, d, What::Int(n));
            }
            Some(value::LIST) => {
                let block = self.as_one(b, d.pc, of, value::LIST)?;
                let list = self.ask_list(b, block);
                self.gives(b, d, What::Int(list.len));
            }
            Some(value::STR) => {
                let block = self.as_one(b, d.pc, of, value::STR)?;
                let [miss, on] = [(); 2].map(|()| b.create_block());
                if b.is_cold() {
                    b.set_cold_block(on);
                }
                let n = b.declare_var(types::I64);
                self.letters(b, block, n, (miss, on));
                self.counted_aside(b, d, n, (miss, on))?;
                let n = b.use_var(n);
                self.gives(b, d, What::Int(n));
            }
            None => {
                // A list, a text, a map, or whatever else has a length: an int.
                let (tag, at) = self.look(b, of)?;
                let n = b.declare_var(types::I64);
                let [list, rest, text, miss, on] = [(); 5].map(|()| b.create_block());
                for aside in [rest, text] {
                    b.set_cold_block(aside);
                }
                if b.is_cold() {
                    b.set_cold_block(list);
                    b.set_cold_block(on);
                }
                let is_list = b
                    .ins()
                    .icmp_imm_s(IntCC::Equal, tag, i64::from(value::LIST));
                b.ins().brif(is_list, list, rest);
                b.switch_to_block(list);
                self.nobody_borrows(b, at);
                let len = b.ins().load(types::I64, at, LIST_LEN);
                b.def_var(n, len);
                b.ins().jump(on, &[]);
                b.switch_to_block(rest);
                if of_maps {
                    let is_text = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::STR));
                    let [other, map] = [(); 2].map(|()| b.create_block());
                    b.set_cold_block(other);
                    b.set_cold_block(map);
                    b.ins().brif(is_text, text, other);
                    b.switch_to_block(other);
                    let is_map = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::MAP));
                    b.ins().brif(is_map, map, miss);
                    b.switch_to_block(map);
                    self.keys(b, at, n, (miss, on));
                } else {
                    let is_text = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::STR));
                    if !self.g.sites.is_left(d.pc) {
                        let other = b.ins().bxor_imm_s(is_text, 1);
                        self.leave_if(b, other, d.pc, self.g.sites.has_a_next());
                        b.ins().jump(text, &[]);
                    } else if self.is_aside {
                        let other = b.create_block();
                        b.set_cold_block(other);
                        b.ins().brif(is_text, text, other);
                        b.switch_to_block(other);
                        let was = self.picture.clone();
                        self.by_the_runtime(b, d)?;
                        self.goes_aside(b, d.pc + d.width);
                        self.picture = was;
                    } else {
                        self.or_aside(b, is_text, d.pc);
                        b.ins().jump(text, &[]);
                    }
                }
                b.switch_to_block(text);
                self.letters(b, at, n, (miss, on));
                self.counted_aside(b, d, n, (miss, on))?;
                let n = b.use_var(n);
                self.gives(b, d, What::Int(n));
            }
            _ => self.asks(b, d)?,
        }
        Ok(())
    }

    /// How many letters the text at `text` has goes to `n`, and the code on to `on`:
    /// where the text knows that each is one byte. Where not it goes to `miss`.
    fn letters(&mut self, b: &mut Builder, text: Value, n: Variable, (miss, on): (Block, Block)) {
        let said = b.ins().load(types::I64, text, texts::SAID);
        let one_byte = b.ins().iconst(types::I64, texts::ONE_BYTE);
        let is_known = b.ins().band(said, one_byte);
        let known = b.create_block();
        if b.is_cold() {
            b.set_cold_block(known);
        }
        b.ins().brif(is_known, known, miss);
        b.switch_to_block(known);
        let len = b.ins().ushr_imm_u(said, 1);
        b.def_var(n, len);
        b.ins().jump(on, &[]);
    }

    /// How many keys the map at `map` has goes to `n`, and the code on to `on`: where its
    /// block says so. One that has no shape may keep its entries elsewhere, and then its
    /// block has no length ([`block::SHAPE`]). The code goes to `miss` for that, and for one
    /// that is empty and has no shape either.
    pub(super) fn keys(
        &mut self,
        b: &mut Builder,
        map: Value,
        n: Variable,
        (miss, on): (Block, Block),
    ) {
        self.nobody_borrows(b, map);
        self.told_where(b, map);
        let len = b.ins().uload32(map, MAP_LEN);
        let word = self.word_of(b, map);
        let shape = self.bare_shape(b, word);
        let either = b.ins().bor(len, shape);
        let known = b.create_block();
        if b.is_cold() {
            b.set_cold_block(known);
        }
        b.ins().brif(either, known, miss);
        b.switch_to_block(known);
        b.def_var(n, len);
        b.ins().jump(on, &[]);
    }

    /// In `miss`, which seldom runs, the runtime says the length that `d` asks for,
    /// and the code goes on in `on`.
    fn counted_aside(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        n: Variable,
        (miss, on): (Block, Block),
    ) -> Made<()> {
        b.set_cold_block(miss);
        b.switch_to_block(miss);
        let gives = (b.declare_var(types::I8), b.declare_var(types::I64));
        self.aside_gives(b, d, gives, Some(value::INT))?;
        let bits = b.use_var(gives.1);
        b.def_var(n, bits);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        Ok(())
    }
}
