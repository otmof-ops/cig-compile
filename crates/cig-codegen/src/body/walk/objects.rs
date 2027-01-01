// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Lists, maps and texts: items, fields and lengths.

use super::*;
use cig_native::layout::NO_ITEM;

// Nothing whose tag comes before a map's has a function of its own under a name.
const _: () = assert!(value::NULL < value::MAP && value::BOOL < value::MAP);
const _: () = assert!(value::INT < value::MAP && value::FLOAT < value::MAP);
const _: () = assert!(value::STR < value::MAP && value::LIST < value::MAP);

/// So many fields are remembered at the most.
const REMEMBERED: usize = 256;

/// What becomes of an index that names no item of a list ([`Walk::item_of_any`]).
#[derive(Clone, Copy)]
enum Missing {
    /// The body leaves: the bytecode has an error there.
    Leaves,
    /// It counts up from the first item, and the code goes on here behind the last.
    GoesTo(Block),
}

/// Whether the list has as many items as there is room for where they lie. Its length is never more
/// than four bytes say, which is what the room has.
pub(super) fn is_full(b: &mut Builder, list: List) -> Value {
    let room = b.ins().load(types::I32, list.block, LIST_ROOM);
    let len = b.ins().ireduce(types::I32, list.len);
    b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, len, room)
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

    /// How the lists lie that the instruction at `pc` looks into, as far as anybody can say
    /// ([`crate::reach::Reach::lies`]). It's a guess in each case: every access asks how many items a
    /// list has in the form that it expects, and one in another form has none.
    pub(super) fn lies_at(&self, pc: u32) -> Lie {
        let (func, at) = self.whose_lists(pc);
        self.g.reach.lies(func, at)
    }

    /// The function that the instruction at `pc` is of, and where it stands there. What does a part of
    /// a builtin's walk stands where that is called.
    pub(super) fn whose_lists(&self, pc: u32) -> (u32, u32) {
        let walks_for = self.g.one.and_then(|one| one.walks_for(pc));
        let at = walks_for.unwrap_or_else(|| self.g.at(pc).pc);
        (self.g.function_at(pc), at)
    }

    /// The form that the instruction at `pc` expects. Who comes to a second version with a list that
    /// mostly has floats has met one that hasn't, more often than not.
    pub(super) fn form_at(&self, pc: u32) -> Form {
        match self.lies_at(pc) {
            Lie::Mostly(_) if self.is_aside || self.is_general => Form::Values,
            lie => Self::named_by(lie),
        }
    }

    /// The same of the list at `block`. One that is known to have values has them, whatever the runs saw
    /// of those that came: nobody makes a list one of values in a run that is recorded, and machine code
    /// may have done so with this one a moment ago.
    pub(super) fn form_of(&self, pc: u32, block: Value) -> Form {
        match self.has_only_values(block) {
            true => Form::Values,
            false => self.form_at(pc),
        }
    }

    /// The same of the list in register `list`.
    fn form_in(&self, pc: u32, list: u32) -> Form {
        match self.has_a_plain_list(list) {
            true => Form::Values,
            false => self.form_at(pc),
        }
    }

    /// Whether register `list` has a list that is known to be one of values.
    fn has_a_plain_list(&self, list: u32) -> bool {
        let what = self.picture.regs[list as usize].what;
        matches!(what, What::Block(value::LIST, block) if self.has_only_values(block))
    }

    /// The form that goes by this.
    pub(super) fn named_by(lie: Lie) -> Form {
        match lie {
            Lie::One(kinds) | Lie::Mostly(kinds) | Lie::Met(kinds) => Form::of(kinds),
            Lie::Values | Lie::Open | Lie::Unknown => Form::Values,
        }
    }

    /// The forms in which the instruction at `pc` looks for an item of the list at `block` by itself where
    /// it takes whatever list comes, and the likelier one first. A list that has its items in none of
    /// these is made one of values there, for good.
    fn forms_of(&self, pc: u32, block: Value) -> Vec<Form> {
        if self.has_only_values(block) {
            return vec![Form::Values];
        }
        let first = self.form_at(pc);
        let second = match first {
            Form::Values => Self::named_by(self.lies_at(pc)),
            _ => Form::Values,
        };
        let mut all = vec![first, second];
        all.dedup();
        all
    }

    /// Whether nobody can say how a list lies that comes to the instruction at `pc`, and it's made one
    /// of values there ([`Walk::as_values`]).
    pub(super) fn is_open(&self, pc: u32) -> bool {
        self.lies_at(pc) == Lie::Open
    }

    /// Whether every list that comes there lies in the form that's expected, for all that the program
    /// shows, or is made to. Of any other a loop can't know in front whether it has items at all.
    pub(super) fn is_said(&self, pc: u32) -> bool {
        matches!(self.lies_at(pc), Lie::One(_) | Lie::Values | Lie::Open)
    }

    /// The form of the list that the instruction at `pc` makes, by all that it gets later. `None`
    /// where it gets nothing, and where the runs say of it what nobody can.
    pub(super) fn form_to_come(&self, pc: u32) -> Option<Form> {
        let (func, at) = self.whose_lists(pc);
        match self.g.reach.makes(func, at)? {
            Lie::One(kinds) | Lie::Mostly(kinds) | Lie::Met(kinds) => Some(Form::of(kinds)),
            Lie::Values | Lie::Open => Some(Form::Values),
            Lie::Unknown => None,
        }
    }

    /// How the list lies that `d` leaves in its register, by the next instruction that looks into that,
    /// for a loop's head. And whether that one makes it one of values.
    pub(super) fn form_behind(&self, d: &DecodedInstr) -> (Form, bool) {
        let mut at = d.pc + d.width;
        while let Some(next) = self.g.code.get(at as usize).copied().flatten() {
            let list = match next.op {
                Op::GETINDEX => next.b_u,
                Op::SETINDEX => next.a,
                _ => u32::MAX,
            };
            if list == d.a {
                return (self.form_at(next.pc), self.is_open(next.pc));
            }
            if typed::writes(&next).regs.iter().any(|(r, _)| *r == d.a) {
                break;
            }
            let goes = self.g.flow.succs.get(&next.pc);
            if goes.is_none_or(|to| to[..] != [next.pc + next.width]) {
                break;
            }
            at = next.pc + next.width;
        }
        (Form::Values, false)
    }

    /// How many items the list at `block` has, if they lie in this form, and zero if not.
    pub(super) fn length_as(b: &mut Builder, block: Value, form: Form) -> Value {
        match form {
            Form::Values => b.ins().load(types::I64, block, form.length()),
            _ => b.ins().uload32(block, form.length()),
        }
    }

    /// It has so many from here on.
    pub(super) fn says_length(b: &mut Builder, block: Value, form: Form, len: Value) {
        let len = match form {
            Form::Values => len,
            _ => b.ins().ireduce(types::I32, len),
        };
        b.ins().store(len, block, form.length());
    }

    /// The list at `block`, as one whose items are values.
    pub(super) fn ask_list(&mut self, b: &mut Builder, block: Value) -> List {
        self.ask_list_as(b, block, Form::Values)
    }

    /// The same as one of that form: it has no items where it has another.
    pub(super) fn ask_list_as(&mut self, b: &mut Builder, block: Value, form: Form) -> List {
        let is = |list: &&List| (list.block, list.form) == (block, form);
        let known = self.picture.lists.iter().find(is);
        if let Some(known) = known.copied() {
            if self.g.audits {
                let items = b.ins().load(ADDRESS, block, LIST_ITEMS);
                let len = Self::length_as(b, block, form);
                let moved = b.ins().icmp(IntCC::NotEqual, items, known.items);
                let other = b.ins().icmp(IntCC::NotEqual, len, known.len);
                let wrong = b.ins().bor(moved, other);
                self.is_so(b, wrong);
                if self.has_only_values(block) {
                    let wrong = Self::has_numbers(b, block);
                    self.is_so(b, wrong);
                }
            }
            return known;
        }
        self.nobody_borrows(b, block);
        let list = List {
            block,
            form,
            items: b.ins().load(ADDRESS, block, LIST_ITEMS),
            len: Self::length_as(b, block, form),
        };
        self.picture.lists.push(list);
        list
    }

    /// Whether the list at `block` has its memory for numbers or bools as such, and so none for
    /// values.
    fn has_numbers(b: &mut Builder, block: Value) -> Value {
        let busy = b.ins().load(types::I32, block, BUSY);
        b.ins()
            .icmp_imm_s(IntCC::Equal, busy, i64::from(block::FLAT))
    }

    /// The list at `block` is one of values from here on. If it isn't yet the runtime makes it one, for
    /// good ([`cig_native::Helpers::made_plain`]).
    ///
    /// This is what an instruction does that nobody can tell how its lists lie ([`Lie::Open`]):
    /// once for each list, in front of a loop or in a block's second version. So the code that
    /// runs is what it is for a list of values.
    pub(super) fn as_values(&mut self, b: &mut Builder, block: Value) {
        if self.has_only_values(block) {
            return;
        }
        let has_numbers = Self::has_numbers(b, block);
        let [makes, on] = [(); 2].map(|()| b.create_block());
        b.set_cold_block(makes);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(has_numbers, makes, on);
        b.switch_to_block(makes);
        let none = b.ins().iconst(types::I32, 0);
        self.helper(b, HLP_MADE_PLAIN, self.plain_sig, &[block, none]);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.some_list_was_made_plain();
        // (It may have nothing in it, and no memory for that.)
        self.picture.has_only_values(block, false);
    }

    /// Any list that is known may be the one that was made a list of values, under another name, but
    /// for those that were some before.
    fn some_list_was_made_plain(&mut self) {
        let known = |block: Value| self.picture.plain.iter().any(|known| known.block == block);
        let lists = std::mem::take(&mut self.picture.lists);
        self.picture.lists = lists.into_iter().filter(|list| known(list.block)).collect();
        self.picture.items.retain(|item| item.form == Form::Values);
        self.picture.walks.retain(|over| !over.may_be_made_plain);
    }

    /// Some list was made one of values on this way, which seldom runs, and it may be any of those
    /// that are known, under another name. Where variables say how a list lies they say it anew
    /// here, so all ways that come together behind this know it still. What else is known of one is
    /// forgotten on all of them, and that a loop's list lies as the loop expects.
    fn says_lists_anew(&mut self, b: &mut Builder) {
        let mut lists = std::mem::take(&mut self.picture.lists);
        lists.retain(|list| {
            if self.has_only_values(list.block) {
                return true;
            }
            let var = |v: Value| self.vars.get(&v.index()).copied();
            let (Some(items), Some(len)) = (var(list.items), var(list.len)) else {
                return false;
            };
            let now = b.ins().load(ADDRESS, list.block, LIST_ITEMS);
            b.def_var(items, now);
            let now = Self::length_as(b, list.block, list.form);
            b.def_var(len, now);
            true
        });
        self.picture.lists = lists;
        self.picture.items.retain(|item| item.form == Form::Values);
        self.picture.walks.retain(|over| !over.may_be_made_plain);
        // (These go by how many there were.)
        self.picture.inside.clear();
        self.picture.most = None;
    }

    /// Whether the list at `block` is known to be one of values, whether it has any or not.
    pub(super) fn has_only_values(&self, block: Value) -> bool {
        self.picture.is_plain(block).is_some()
    }

    /// The list at `block` has values, or memory for some. So it's one of these for good.
    pub(super) fn is_one_of_values(&mut self, block: Value) {
        self.picture.has_only_values(block, true);
    }

    /// Where the items lie of the list at `block`, and which of them `index` names, in the second
    /// version of a block where nobody can tell how the list lies. One that has numbers has no
    /// such value, and is made a list of values then. The body leaves at `pc` where there is no
    /// such item ([`Walk::at_either_end`]).
    fn finds_a_value(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (block, index): (Value, Value),
    ) -> (Value, Value) {
        let list = self.ask_list(b, block);
        if self.has_only_values(block) {
            let within = self.at_either_end(b, pc, (index, list.len), false);
            self.is_one_of_values(block);
            return (list.items, within);
        }
        let (items, at) = (b.declare_var(ADDRESS), b.declare_var(types::I64));
        b.def_var(items, list.items);
        b.def_var(at, index);
        let [other, on] = [(); 2].map(|()| b.create_block());
        b.set_cold_block(other);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        let inside = b.ins().icmp(IntCC::UnsignedLessThan, index, list.len);
        b.ins().brif(inside, on, other);
        b.switch_to_block(other);
        let was = self.picture.clone();
        self.as_values(b, block);
        let now = self.ask_list(b, block);
        let within = self.at_either_end(b, pc, (index, now.len), false);
        b.def_var(items, now.items);
        b.def_var(at, within);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.picture = was;
        self.some_list_was_made_plain();
        self.is_one_of_values(block);
        // (How many there are would have to be in hand here, only for whoever asks again.)
        self.picture.lists.retain(|list| list.block != block);
        (b.use_var(items), b.use_var(at))
    }

    /// The item of a list, as [`Walk::read`] has it. One that isn't a value is of the kind that
    /// the list's form says.
    pub(super) fn read_item(
        &mut self,
        b: &mut Builder,
        pc: u32,
        item: &Item,
        likely: Kinds,
        holds: Holds,
    ) -> What {
        match item.form.tag() {
            None => self.read(b, pc, item.at, likely, holds),
            Some(tag) => {
                let v = b.ins().load(type_of(tag), item.at, 0);
                What::of(tag, v)
            }
        }
    }

    /// How many items the list at `block` has, however they lie. At most one of its lengths isn't
    /// zero ([`cig_native::block`]).
    pub(super) fn whole_length(&mut self, b: &mut Builder, block: Value) -> Value {
        self.nobody_borrows(b, block);
        let values = Self::length_as(b, block, Form::Values);
        let others = Self::other_length(b, block, Form::Values);
        b.ins().iadd(values, others)
    }

    /// The same, where it's likely to have this form. One with nothing in it as this looks at it may
    /// have its items another way.
    fn length_of_list(&mut self, b: &mut Builder, block: Value, form: Form) -> Value {
        let list = self.ask_list_as(b, block, form);
        if form == Form::Values && self.has_only_values(block) {
            return list.len;
        }
        let len = b.declare_var(types::I64);
        b.def_var(len, list.len);
        let [other, on] = [(); 2].map(|()| b.create_block());
        b.set_cold_block(other);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(list.len, on, other);
        b.switch_to_block(other);
        let others = Self::other_length(b, block, form);
        b.def_var(len, others);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.read_anew(b);
        let len = b.use_var(len);
        self.lengths.insert(len.index(), list.len);
        len
    }

    /// The same of a list that has no items of this form.
    pub(super) fn other_length(b: &mut Builder, block: Value, form: Form) -> Value {
        Self::length_but_as(b, block, &[form])
    }

    /// The same of one that has none in any of these forms.
    fn length_but_as(b: &mut Builder, block: Value, forms: &[Form]) -> Value {
        let mut all: Option<Value> = None;
        for other in Form::ALL.into_iter().filter(|other| !forms.contains(other)) {
            let len = Self::length_as(b, block, other);
            all = Some(match all {
                None => len,
                Some(so_far) => b.ins().iadd(so_far, len),
            });
        }
        all.unwrap_or_else(|| b.ins().iconst(types::I64, 0))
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

    /// Where the item lies that the instruction at `pc` names by the list in the register `list`
    /// and the index in `index`: the body leaves there where there is none. The list is taken for
    /// one of this form.
    ///
    /// One that was looked at before, and nobody may have changed the list since, is there. If it
    /// `is_read`, and what it is hangs on how the list lies, the item says what it holds.
    fn item(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (list, at_index): (u32, u32),
        (form, is_read): (Form, bool),
    ) -> Made<Item> {
        let block = self.as_one(b, pc, list, value::LIST)?;
        let index = self.as_one(b, pc, at_index, value::INT)?;
        let known = self
            .picture
            .items
            .iter()
            .find(|item| item.block == block && self.is_same(item.index, index));
        if let Some(known) = known.copied() {
            self.audit_item(b, &known);
            return Ok(known);
        }
        let from_the_end = self.constants.get(&index.index()).is_some_and(|n| *n < 0);
        let lie = self.lies_at(pc);
        self.may_be_whole(pc);
        let is_sure = matches!(lie, Lie::One(_)) || matches!(lie, Lie::Met(_)) && self.is_sure(pc);
        let is_mixed = !self.is_aside && !from_the_end && !is_sure;
        let item = match form.tag().filter(|_| is_mixed) {
            Some(tag) => {
                let (at, v) = self.word_in_either(b, pc, (block, index), (form, tag), is_read);
                // (The two ways have come together, and both have other names there.)
                let block = self.as_one(b, pc, list, value::LIST)?;
                let index = self.as_one(b, pc, at_index, value::INT)?;
                Item {
                    block,
                    form,
                    or_a_value: true,
                    index,
                    at,
                    holds: v.map_or(Holds::Nobody, |v| Holds::This(What::of(tag, v))),
                }
            }
            None => {
                let is_said = self.constants.contains_key(&index.index());
                let nobody_knows = matches!(lie, Lie::Open | Lie::Unknown);
                let (items, within) = match self.is_aside && nobody_knows {
                    true => self.finds_a_value(b, pc, (block, index)),
                    false => {
                        let list = self.ask_list_as(b, block, form);
                        let of = (block, index, list.len);
                        let within = match is_said && nobody_knows && !self.is_in_a_loop(pc) {
                            true => self.index_that_is_said(b, pc, of),
                            false => self.index_in(b, pc, index, list.len),
                        };
                        (list.items, within)
                    }
                };
                if form == Form::Values {
                    // It has one.
                    self.is_one_of_values(block);
                }
                let far = b.ins().imul_imm_s(within, form.size());
                Item {
                    block,
                    form,
                    or_a_value: false,
                    index,
                    at: b.ins().iadd(items, far),
                    holds: Holds::Nobody,
                }
            }
        };
        if self.picture.items.len() >= REMEMBERED {
            self.picture.items.remove(0);
        }
        self.picture.items.push(item);
        Ok(item)
    }

    /// The instruction at `pc` looks into a list that mostly has floats. Whoever meets a whole number
    /// there goes on aside, and there will be more of them: so the loop has a general version, as one
    /// has that takes a number for a float ([`Walk::takes_floats`]).
    ///
    /// The first one is forgiven where nothing writes to such a list ([`Walk::forgives`]). The general
    /// version of a loop that does is what the loop was before there were lists of floats.
    fn may_be_whole(&mut self, pc: u32) {
        if self.is_aside || !matches!(self.lies_at(pc), Lie::Mostly(_)) {
            return;
        }
        let writes = self.instr(pc).is_ok_and(|d| d.op == Op::SETINDEX);
        let its = self.innermost(pc);
        match writes {
            true => self.seen.bets.extend(its),
            false => self.seen.wholes.extend(its),
        }
    }

    /// No whole number is forgiven any more in the loop that the instruction at `pc` is in
    /// ([`Walk::forgives`]).
    fn forgives_none(&mut self, b: &mut Builder, pc: u32) {
        let its = self.innermost(pc);
        if let Some(met) = its.and_then(|pc| self.met_wholes.get(&pc).copied()) {
            let one = self.int(b, 1);
            b.def_var(met, one);
        }
    }

    /// The item at `lies`, under this index of so many, isn't of that kind. If the one beside it isn't
    /// either there will be more of them, and this one isn't forgiven: a list whose quotients all
    /// come out whole looks like that.
    fn is_beside_another(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (index, len): (Value, Value),
        (lies, tag): (Value, u8),
    ) {
        if !self
            .innermost(pc)
            .is_some_and(|pc| self.met_wholes.contains_key(&pc))
        {
            return;
        }
        let [looks, another, on] = [(); 3].map(|()| b.create_block());
        for block in [looks, another, on] {
            b.set_cold_block(block);
        }
        // The one before it, or the second one of the list, if there is any.
        let several = b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, len, 1);
        b.ins().brif(several, looks, on);
        b.switch_to_block(looks);
        let size = Form::Values.size();
        let (before, behind) = (b.ins().iconst(types::I64, -size), self.int(b, size));
        let far = b.ins().select(index, before, behind);
        let beside = b.ins().iadd(lies, far);
        let its = b.ins().load(types::I8, beside, TAG);
        let is = b.ins().icmp_imm_s(IntCC::Equal, its, i64::from(tag));
        b.ins().brif(is, on, another);
        b.switch_to_block(another);
        self.forgives_none(b, pc);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
    }

    /// Where the word of an item lies in a list that mostly has this form, and is one of values now
    /// and then: of numbers one may be a quotient that is an int. An item that is no such number, or
    /// that isn't there, is the second version's.
    ///
    /// If it `is_read` the word is read before the two ways come together. Then each reads it by the
    /// index, and nobody works out where it lies.
    fn word_in_either(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (block, index): (Value, Value),
        (form, tag): (Form, u8),
        is_read: bool,
    ) -> (Value, Option<Value>) {
        let list = self.ask_list_as(b, block, form);
        let at = b.declare_var(ADDRESS);
        let word = is_read.then(|| b.declare_var(type_of(tag)));
        let [has, other, of_values, same, odd, aside, on] = [(); 7].map(|()| b.create_block());
        for block in [other, of_values, same, odd, aside] {
            b.set_cold_block(block);
        }
        if b.is_cold() {
            b.set_cold_block(has);
            b.set_cold_block(on);
        }
        let inside = b.ins().icmp(IntCC::UnsignedLessThan, index, list.len);
        b.ins().brif(inside, has, other);
        b.switch_to_block(has);
        let far = b.ins().imul_imm_s(index, form.size());
        let lies = b.ins().iadd(list.items, far);
        if let Some(word) = word {
            let v = b.ins().load(type_of(tag), lies, 0);
            b.def_var(word, v);
        }
        b.def_var(at, lies);
        b.ins().jump(on, &[]);
        b.switch_to_block(other);
        let values = Self::length_as(b, block, Form::Values);
        let inside = b.ins().icmp(IntCC::UnsignedLessThan, index, values);
        b.ins().brif(inside, of_values, aside);
        b.switch_to_block(of_values);
        let far = b.ins().imul_imm_s(index, Form::Values.size());
        let lies = b.ins().iadd(list.items, far);
        let its = b.ins().load(types::I8, lies, TAG);
        let is_one = b.ins().icmp_imm_s(IntCC::Equal, its, i64::from(tag));
        b.ins().brif(is_one, same, odd);
        b.switch_to_block(odd);
        self.is_beside_another(b, pc, (index, values), (lies, tag));
        b.ins().jump(aside, &[]);
        b.switch_to_block(aside);
        self.goes_aside(b, pc);
        b.switch_to_block(same);
        if let Some(word) = word {
            let v = b.ins().load(type_of(tag), lies, PAYLOAD);
            b.def_var(word, v);
        }
        let lies = b.ins().iadd_imm_s(lies, i64::from(PAYLOAD));
        b.def_var(at, lies);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.read_anew(b);
        (b.use_var(at), word.map(|word| b.use_var(word)))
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
        let is = |item: &&Item| {
            let is_there = item.block == block && self.is_same(item.index, index);
            is_there && item.form == ahead.form
        };
        if let Some(known) = self.picture.items.iter().find(is).copied() {
            return Ok(known);
        }
        let list = self.ask_list_as(b, block, ahead.form);
        let within = if ahead.or_second {
            let inside = b.ins().icmp(IntCC::UnsignedLessThan, index, list.len);
            self.or_second(b, inside, pc);
            index
        } else {
            self.at_either_end(b, pc, (index, list.len), ahead.counts)
        };
        let far = b.ins().imul_imm_s(within, list.form.size());
        let item = Item {
            block,
            form: list.form,
            or_a_value: false,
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
        if !item.or_a_value {
            let list = self.ask_list_as(b, item.block, item.form);
            let far = b.ins().isub(item.at, list.items);
            let all = b.ins().imul_imm_s(list.len, item.form.size());
            let outside = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, far, all);
            self.is_so(b, outside);
        }
        let (Some(tag), Holds::This(what)) = (item.form.tag(), item.holds) else {
            if item.form == Form::Values {
                self.audit_holds(b, item.at, item.holds);
            }
            return;
        };
        let (its, bits) = self.parts(b, what);
        let there = b.ins().load(type_of(tag), item.at, 0);
        let (_, there) = self.parts(b, What::of(tag, there));
        let wrong = b.ins().icmp(IntCC::NotEqual, there, bits);
        self.is_so(b, wrong);
        let another = b.ins().icmp_imm_s(IntCC::NotEqual, its, i64::from(tag));
        self.is_so(b, another);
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
        let items = self.picture.items.iter_mut().zip(same);
        for ((item, same), is_another) in items.zip(&others) {
            if same {
                item.holds = Holds::This(what);
            } else if is_written && !is_another && item.holds != Holds::This(what) {
                let tag = item.holds.tag().filter(|tag| what.tag() == Some(*tag));
                item.holds = tag.map_or(Holds::Nobody, Holds::One);
            }
        }
        // Where a value lies under an item of numbers it may be no such number any more.
        let mut others = others.into_iter();
        self.picture.items.retain(|item| {
            let is_another = others.next().unwrap_or(false);
            let is_one = !item.or_a_value || is_another || what.tag() == item.form.tag();
            is_one || !is_written
        });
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
        let known = self.constants.contains_key(&index.index());
        if known && self.is_aside {
            return self.at_either_end(b, pc, (index, len), false);
        }
        // (A list that lies another way than the runs met has no such item either, and they are to
        // learn of it.)
        let lie = self.lies_at(pc);
        let is_told = matches!(lie, Lie::One(_) | Lie::Values | Lie::Met(_));
        if known {
            let at = self.at_a_constant(b, index, len);
            // Where nobody can say how the list lies the second version looks for the item. What the
            // runs met is no more than that, but outside of a loop it's enough to leave.
            let is_met = matches!(lie, Lie::Met(_)) && !self.is_sure(pc);
            if !is_told || is_met && self.is_in_a_loop(pc) {
                let inside = b.ins().icmp(IntCC::UnsignedLessThan, at, len);
                self.or_aside(b, inside, pc);
                return at;
            }
            let outside = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, at, len);
            self.leave_if(b, outside, pc, self.is_sure(pc));
            return at;
        }
        if self.is_sure(pc) && is_told {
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

    /// [`Walk::index_in`] for an index that the program says, of a list that is known to have values,
    /// where no loop is around. The body leaves where the list has no such item: the bytecode has the
    /// error there. That's little code. A second version would go on up to the next loop.
    fn index_that_is_said(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (block, index, len): (Value, Value, Value),
    ) -> Value {
        let at = self.at_a_constant(b, index, len);
        debug_assert!(self.has_only_values(block), "nobody can tell what it has");
        let outside = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, at, len);
        self.leave_if(b, outside, pc, false);
        at
    }

    /// Whether a loop is around the instruction at `pc`.
    fn is_in_a_loop(&self, pc: u32) -> bool {
        self.loops.iter().any(|(a, z)| (*a..*z).contains(&pc))
    }

    /// The place that an index names which the program says: below zero it counts from the end.
    fn at_a_constant(&self, b: &mut Builder, index: Value, len: Value) -> Value {
        match self.constants.get(&index.index()).copied() {
            Some(known) if known < 0 => b.ins().iadd_imm_s(len, known),
            _ => index,
        }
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
        if self.constants.contains_key(&index.index()) {
            let at = self.at_a_constant(b, index, len);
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
            let is_known = self.item_in(&self.picture, d.b_u, d.c).is_some();
            let is_told = is_known || self.is_said(d.pc) || self.has_a_plain_list(d.b_u);
            if self.is_aside && !is_told {
                return self.found_item(b, d);
            }
            if !is_known && self.is_any_ones(d.pc, (d.b_u, d.c))? {
                return self.item_of_any_ones(b, d, likely);
            }
            let form = self.form_in(d.pc, d.b_u);
            let item = self.item(b, d.pc, (d.b_u, d.c), (form, true))?;
            let is_asked = tag_of(likely).is_none_or(|tag| tag == value::NULL);
            let what = match item.holds {
                Holds::This(what) if is_asked || what.tag().is_some() => what,
                holds => self.read_item(b, d.pc, &item, likely, holds),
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
        let was = self.picture.clone();
        let (tag, bits) = self.item_of_any(b, d.pc, (list, index), Missing::Leaves);
        b.def_var(gives.0, tag);
        b.def_var(gives.1, bits);
        b.ins().jump(on, &[]);
        self.picture = was;
        b.switch_to_block(miss);
        self.aside_gives(b, d, gives, None)?;
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        // Whoever comes from the item may have had its list made one of values.
        self.some_list_was_made_plain();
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

    /// Whether the instruction at `pc` looks for an item whose index the program says, in the list
    /// that register `list` has, where nobody can tell how that lies and no loop is around.
    fn is_any_ones(&self, pc: u32, (list, index): (u32, u32)) -> Made<bool> {
        let nobody_knows = matches!(self.lies_at(pc), Lie::Open | Lie::Unknown);
        let is_said = match self.what(index)? {
            What::Int(n) => self.constants.contains_key(&n.index()),
            _ => false,
        };
        let is_open = nobody_knows && !self.has_a_plain_list(list);
        Ok(is_open && is_said && !self.is_in_a_loop(pc))
    }

    /// `xs[n]` for such an item ([`Walk::is_any_ones`]), `p[0]` of a pair above all. In a list of values
    /// it lies where values lie. A list that has its numbers as such says that it has no value. Then
    /// the runtime gives the one item ([`cig_native::Helpers::item_of`]), and the code goes on.
    ///
    /// The list stays as it is. Each call may bring another one: whatever the program makes for this
    /// place in machine code has values, but the bytecode and the builtins go by the items alone. To
    /// make each of them one of values here costs more than to ask for the item, and to leave for
    /// each costs the rest of the function.
    fn item_of_any_ones(&mut self, b: &mut Builder, d: &DecodedInstr, likely: Kinds) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let block = self.as_one(b, pc, d.b_u, value::LIST)?;
        let index = self.as_one(b, pc, d.c, value::INT)?;
        let list = self.ask_list_as(b, block, Form::Values);
        let at = self.at_a_constant(b, index, list.len);
        let [has, other, on] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(other);
        if b.is_cold() {
            b.set_cold_block(has);
            b.set_cold_block(on);
        }
        let inside = b.ins().icmp(IntCC::UnsignedLessThan, at, list.len);
        b.ins().brif(inside, has, other);
        b.switch_to_block(has);
        let far = b.ins().imul_imm_s(at, Form::Values.size());
        let lies = b.ins().iadd(list.items, far);
        let what = self.read(b, pc, lies, likely, Holds::Nobody);
        // Both ways bring the same: the item's word, and its tag where that isn't known.
        let tag = b.declare_var(types::I8);
        let word = b.declare_var(what.tag().map_or(types::I64, type_of));
        match what {
            What::Any(t, bits) => {
                b.def_var(tag, t);
                b.def_var(word, bits);
            }
            what => {
                let v = payload(what).ok_or("an item with no payload")?;
                b.def_var(word, v);
            }
        }
        b.ins().jump(on, &[]);
        b.switch_to_block(other);
        let (its, bits) = self.helper_of_two(b, HLP_ITEM_OF, self.item_sig, &[block, index]);
        let none = b.ins().icmp_imm_s(IntCC::Equal, its, NO_ITEM as i64);
        self.leave_if(b, none, pc, false);
        match what.tag() {
            Some(tag) => {
                let another = b.ins().icmp_imm_s(IntCC::NotEqual, its, i64::from(tag));
                self.leave_if(b, another, pc, true);
                let v = narrowed(b, tag, bits);
                b.def_var(word, v);
            }
            None => {
                let its = b.ins().ireduce(types::I8, its);
                b.def_var(tag, its);
                b.def_var(word, bits);
            }
        }
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.read_anew(b);
        let what = match what.tag() {
            Some(tag) => What::of(tag, b.use_var(word)),
            None => What::Any(b.use_var(tag), b.use_var(word)),
        };
        let (from, of) = (
            self.picture.regs[d.b_u as usize].root(),
            self.block_in(d.b_u),
        );
        self.set(b, next, d.a, what, likely);
        self.is_lent(d.a, By::Item, from);
        self.came_out_of(d.a, of, By::Item);
        Ok(())
    }

    /// Whether the instruction at `pc` takes whatever list comes for one of values, or makes it one.
    pub(super) fn is_of_values(&self, pc: u32) -> bool {
        matches!(self.lies_at(pc), Lie::Values | Lie::Open)
    }

    /// In the second version of a block a list that is expected to have numbers is looked at as it
    /// comes. The item is lent, and nobody knows where it lies.
    fn found_item(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let block = self.as_one(b, d.pc, d.b_u, value::LIST)?;
        let index = self.as_one(b, d.pc, d.c, value::INT)?;
        let (tag, bits) = self.item_of_any(b, d.pc, (block, index), Missing::Leaves);
        let (from, of) = (
            self.picture.regs[d.b_u as usize].root(),
            self.block_in(d.b_u),
        );
        let what = What::Any(tag, bits);
        self.set(b, d.pc + d.width, d.a, what, self.g.leaves(d.pc));
        self.is_lent(d.a, By::Item, from);
        self.came_out_of(d.a, of, By::Item);
        Ok(())
    }

    /// The tag and the word of an item of the list at `block`, in the second version of a block.
    ///
    /// Machine code looks for it in the forms of [`Walk::forms_of`]. A list that has another one is made
    /// one of values, and nobody has to do that twice. The runtime knows about an index that counts
    /// from the end ([`cig_native::Helpers::item_of`]).
    ///
    /// `none` is what becomes of an index that names no item.
    fn item_of_any(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (block, index): (Value, Value),
        none: Missing,
    ) -> (Value, Value) {
        let is_one_of_values = self.is_of_values(pc) || self.has_only_values(block);
        if let (true, Missing::Leaves) = (is_one_of_values, none) {
            let (items, within) = self.finds_a_value(b, pc, (block, index));
            let far = b.ins().imul_imm_s(within, Form::Values.size());
            let at = b.ins().iadd(items, far);
            return (
                b.ins().load(types::I8, at, TAG),
                b.ins().load(types::I64, at, PAYLOAD),
            );
        }
        let (on, gives) = self.looks_for_an_item(b, pc, (block, index), none);
        b.switch_to_block(on);
        self.read_anew(b);
        (b.use_var(gives.0), b.use_var(gives.1))
    }

    /// The same, up to the block where the code goes on with the tag and the word in these
    /// variables.
    fn looks_for_an_item(
        &mut self,
        b: &mut Builder,
        pc: u32,
        (block, index): (Value, Value),
        none: Missing,
    ) -> (Block, (Variable, Variable)) {
        let forms = self.forms_of(pc, block);
        let list = self.ask_list_as(b, block, forms[0]);
        let known = self.constants.get(&index.index()).copied();
        // (Who counts from the end once more finds another item.)
        let as_it_is = index;
        let index = match known.filter(|known| *known < 0) {
            Some(known) => {
                let others = Self::other_length(b, block, forms[0]);
                let len = b.ins().iadd(list.len, others);
                b.ins().iadd_imm_s(len, known)
            }
            None => index,
        };
        let gives = (b.declare_var(types::I8), b.declare_var(types::I64));
        let on = b.create_block();
        let is_cold = b.is_cold();
        if is_cold {
            b.set_cold_block(on);
        }
        for form in &forms {
            let is_first = *form == forms[0];
            let len = match is_first {
                true => list.len,
                false => Self::length_as(b, block, *form),
            };
            let [there, not] = [(); 2].map(|()| b.create_block());
            if is_cold || !is_first {
                b.set_cold_block(there);
            }
            b.set_cold_block(not);
            let is = b.ins().icmp(IntCC::UnsignedLessThan, index, len);
            b.ins().brif(is, there, not);
            b.switch_to_block(there);
            let far = b.ins().imul_imm_s(index, form.size());
            let at = b.ins().iadd(list.items, far);
            let (tag, bits) = Self::item_as_it_lies(b, at, *form);
            b.def_var(gives.0, tag);
            b.def_var(gives.1, bits);
            b.ins().jump(on, &[]);
            b.switch_to_block(not);
        }
        let [plain, asks] = [(); 2].map(|()| b.create_block());
        b.set_cold_block(plain);
        b.set_cold_block(asks);
        let others = Self::length_but_as(b, block, &forms);
        match none {
            Missing::GoesTo(none) => {
                let is = b.ins().icmp(IntCC::UnsignedLessThan, index, others);
                b.ins().brif(is, plain, none)
            }
            Missing::Leaves => b.ins().brif(others, plain, asks),
        };
        b.switch_to_block(plain);
        let more = b.ins().iconst(types::I32, 0);
        self.helper(b, HLP_MADE_PLAIN, self.plain_sig, &[block, more]);
        self.says_lists_anew(b);
        b.ins().jump(asks, &[]);
        b.switch_to_block(asks);
        let with = [block, as_it_is];
        let (tag, word) = self.helper_of_two(b, HLP_ITEM_OF, self.item_sig, &with);
        if let Missing::Leaves = none {
            let not = b.ins().icmp_imm_s(IntCC::Equal, tag, NO_ITEM as i64);
            self.leave_if(b, not, pc, false);
        }
        let tag = b.ins().ireduce(types::I8, tag);
        b.def_var(gives.0, tag);
        b.def_var(gives.1, word);
        b.ins().jump(on, &[]);
        (on, gives)
    }

    /// The tag and the word of the item at `at`, in a list of that form.
    fn item_as_it_lies(b: &mut Builder, at: Value, form: Form) -> (Value, Value) {
        let Some(its) = form.tag() else {
            return (
                b.ins().load(types::I8, at, TAG),
                b.ins().load(types::I64, at, PAYLOAD),
            );
        };
        let word = match its {
            value::BOOL => {
                let is = b.ins().load(types::I8, at, 0);
                b.ins().uextend(types::I64, is)
            }
            _ => b.ins().load(types::I64, at, 0),
        };
        (b.ins().iconst(types::I8, i64::from(its)), word)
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
        let known = self.item_in(&self.picture, d.a, d.b_u);
        let form = known.map_or_else(|| self.form_in(d.pc, d.a), |item| item.form);
        if is_one {
            // In the second version nobody knows how the items lie, but of one that was looked at. And
            // an item of another kind than the others makes it a list of values.
            let is_said = self.is_said(d.pc) || self.has_a_plain_list(d.a);
            let is_as_expected = !self.is_aside || known.is_some() || is_said;
            let is_one_of_them = match form.tag() {
                Some(tag) if is_as_expected => {
                    self.goes_on_with(b, d.pc, &[(Of::Reg(d.c), tag)])?
                }
                _ => is_as_expected,
            };
            let is_any_ones = known.is_none() && self.is_any_ones(d.pc, (d.a, d.b_u))?;
            if !is_one_of_them || is_any_ones {
                let block = self.as_one(b, d.pc, d.a, value::LIST)?;
                let index = self.as_one(b, d.pc, d.b_u, value::INT)?;
                return self.written_anywhere(b, d, (block, index), what);
            }
        }
        if let (true, Some(tag)) = (is_one, form.tag()) {
            let item = self.item(b, d.pc, (d.a, d.b_u), (form, false))?;
            let v = self.as_one(b, d.pc, d.c, tag)?;
            b.ins().store(v, item.at, 0);
            self.item_holds(&item, What::of(tag, v), true);
            return Ok(());
        }
        if is_one {
            let item = self.item(b, d.pc, (d.a, d.b_u), (form, false))?;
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
        self.written_anywhere(b, d, (list, index), what)?;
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

    /// `xs[i] = v` in the second version of a block, or where `v` isn't what the list is expected to
    /// have: over a value, or over a number of the same kind in the form that's expected
    /// ([`Walk::forms_of`]). A list that has neither is made one of values. And where a number goes
    /// among others of another kind the runtime puts it ([`cig_native::Helpers::put_over`]), and the
    /// list is one of values from then on.
    fn written_anywhere(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (block, index): (Value, Value),
        what: What,
    ) -> Made<()> {
        let next = d.pc + d.width;
        self.hold_what_is_lent(b, (d.pc, next), By::Item, Some(block));
        if self.is_of_values(d.pc) || self.has_only_values(block) {
            let (items, within) = self.finds_a_value(b, d.pc, (block, index));
            let far = b.ins().imul_imm_s(within, Form::Values.size());
            let at = b.ins().iadd(items, far);
            self.replaces(b, d, (at, Older::Unknown), what, (None, None));
            self.picture.items.retain(|item| item.block != block);
            return Ok(());
        }
        let forms = self.forms_of(d.pc, block);
        let list = self.ask_list_as(b, block, forms[0]);
        // Where its items lie, and how many there are as this looks at it: that's the same behind
        // this but where the runtime was asked.
        let (items, len) = (b.declare_var(ADDRESS), b.declare_var(types::I64));
        b.def_var(items, list.items);
        b.def_var(len, list.len);
        // (As in [`Walk::looks_for_an_item`].)
        let as_it_is = index;
        let index = match self.constants.get(&index.index()).copied() {
            Some(known) if known < 0 => {
                let all = self.whole_length(b, block);
                b.ins().iadd_imm_s(all, known)
            }
            _ => index,
        };
        let [rest, on] = [(); 2].map(|()| b.create_block());
        let is_cold = b.is_cold();
        if is_cold {
            b.set_cold_block(on);
        }
        b.set_cold_block(rest);
        let was = self.picture.clone();
        let (tag, word) = self.parts(b, what);
        for form in &forms {
            let is_first = *form == forms[0];
            let len = match is_first {
                true => list.len,
                false => Self::length_as(b, block, *form),
            };
            let [there, not] = [(); 2].map(|()| b.create_block());
            if is_cold || !is_first {
                b.set_cold_block(there);
            }
            b.set_cold_block(not);
            let is = b.ins().icmp(IntCC::UnsignedLessThan, index, len);
            b.ins().brif(is, there, not);
            b.switch_to_block(there);
            let far = b.ins().imul_imm_s(index, form.size());
            let at = b.ins().iadd(list.items, far);
            match form.tag() {
                None => self.replaces(b, d, (at, Older::Unknown), what, (None, None)),
                Some(its) => {
                    if what.tag() != Some(its) {
                        let same = b.create_block();
                        if is_cold || !is_first {
                            b.set_cold_block(same);
                        }
                        let is = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(its));
                        b.ins().brif(is, same, rest);
                        b.switch_to_block(same);
                    }
                    let v = match what.tag() == Some(its) {
                        true => payload(what).unwrap_or(word),
                        false => narrowed(b, its, word),
                    };
                    b.ins().store(v, at, 0);
                }
            }
            b.ins().jump(on, &[]);
            b.switch_to_block(not);
            self.picture = was.clone();
        }
        let plain = b.create_block();
        b.set_cold_block(plain);
        let others = Self::length_but_as(b, block, &forms);
        b.ins().brif(others, plain, rest);
        b.switch_to_block(plain);
        let more = b.ins().iconst(types::I32, 0);
        self.helper(b, HLP_MADE_PLAIN, self.plain_sig, &[block, more]);
        b.ins().jump(rest, &[]);
        b.switch_to_block(rest);
        let all = self.whole_length(b, block);
        let within = self.at_either_end(b, d.pc, (as_it_is, all), false);
        self.holds_too(b, next, None, what);
        let tag = b.ins().uextend(types::I32, tag);
        self.meanwhile_held(b, next, &[], |w, b| {
            let with = [block, within, tag, word];
            w.helper(b, HLP_PUT_OVER, w.put_over_sig, &with);
        });
        // (This one has variables of its own.)
        self.picture = was;
        let this = |known: &List| (known.block, known.form) == (block, forms[0]);
        self.picture.lists.retain(|known| !this(known));
        self.says_lists_anew(b);
        let lie = b.ins().load(ADDRESS, block, LIST_ITEMS);
        b.def_var(items, lie);
        let now = Self::length_as(b, block, forms[0]);
        b.def_var(len, now);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        // What is known of any item may have been of this one.
        self.picture.items.clear();
        self.read_anew(b);
        if let What::Block(value::LIST, block) = self.picture.regs[d.a as usize].what {
            self.picture.lists.push(List {
                block,
                form: forms[0],
                items: b.use_var(items),
                len: b.use_var(len),
            });
        }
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
    ///
    /// Where the list lies another way than that, or has no memory yet, the runtime puts the item
    /// there ([`cig_native::Helpers::append`]).
    pub(super) fn push(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let kinds = self.kinds_of(Of::Reg(d.a))?;
        if !kinds.may_be(Kinds::LIST) {
            return self.by_the_runtime(b, d);
        }
        // Nothing else has a `push` but a map with a function under that name.
        let block = self.as_one(b, pc, d.a, value::LIST)?;
        self.look_if_unseen(b, d.a + 1)?;
        let mut what = self.what(d.a + 1)?;
        if self.is_of_values(pc) || self.has_only_values(block) {
            return self.pushed_to_values(b, d, (block, what));
        }
        if self.is_aside {
            return self.pushed_anywhere(b, d, (block, what));
        }
        // Where nothing says how the list lies, the item does.
        let its = |form: &Form| form.tag().is_some() && form.tag() == what.tag();
        let form = match self.lies_at(pc) {
            Lie::Unknown => Form::ALL.into_iter().find(its).unwrap_or(Form::Values),
            _ => self.form_at(pc),
        };
        if let Some(tag) = form.tag() {
            if !self.goes_on_with(b, pc, &[(Of::Reg(d.a + 1), tag)])? {
                return self.pushed_anywhere(b, d, (block, what));
            }
            what = What::of(tag, self.as_one(b, pc, d.a + 1, tag)?);
        }
        let (items, len) = (b.declare_var(ADDRESS), b.declare_var(types::I64));
        let [some, empty, full, runtimes, has_room, on] = [(); 6].map(|()| b.create_block());
        for block in [empty, full, runtimes] {
            b.set_cold_block(block);
        }
        if b.is_cold() {
            for block in [some, has_room, on] {
                b.set_cold_block(block);
            }
        }
        let list = self.ask_list_as(b, block, form);
        b.def_var(items, list.items);
        b.ins().brif(list.len, some, empty);
        b.switch_to_block(some);
        let room = b.ins().uload32(block, LIST_ROOM);
        let is_ready = b.ins().icmp(IntCC::UnsignedLessThan, list.len, room);
        b.ins().brif(is_ready, has_room, full);
        b.switch_to_block(full);
        let lie = self.helper(b, HLP_MAKE_ROOM, self.room_sig, &[block]);
        b.def_var(items, lie);
        b.ins().jump(has_room, &[]);
        // One that has run empty, or was made for such items, has its memory.
        b.switch_to_block(empty);
        let room = b.ins().uload32(block, LIST_ROOM);
        let is_for_these = match form.kind() {
            None => {
                let busy = b.ins().load(types::I32, block, BUSY);
                b.ins().icmp_imm_s(IntCC::Equal, busy, 0)
            }
            Some(kind) => {
                let state = b.ins().uload16(block, block::STATE as i32);
                let bits = b.ins().iconst(types::I64, i64::from(block::KIND_BITS));
                let its = b.ins().band(state, bits);
                b.ins().icmp_imm_s(IntCC::Equal, its, i64::from(kind))
            }
        };
        let has = b.ins().icmp_imm_s(IntCC::NotEqual, room, 0);
        let is = b.ins().band(is_for_these, has);
        b.ins().brif(is, has_room, runtimes);
        let before = self.picture.clone();
        b.switch_to_block(has_room);
        self.holds_too(b, next, Some(d.a + 1), what);
        let lie = b.use_var(items);
        let far = b.ins().imul_imm_s(list.len, form.size());
        let at = b.ins().iadd(lie, far);
        match (form.tag(), payload(what)) {
            (Some(_), Some(v)) => b.ins().store(v, at, 0),
            _ => self.put(b, what, at, 0),
        }
        let more = b.ins().iadd_imm_s(list.len, 1);
        Self::says_length(b, block, form, more);
        b.def_var(len, more);
        b.ins().jump(on, &[]);
        let was = std::mem::replace(&mut self.picture, before);
        b.switch_to_block(runtimes);
        if form != Form::Values && !matches!(self.lies_at(pc), Lie::One(_)) {
            self.pushed_as_a_value(b, (block, room), what, on, (list, len));
        }
        self.appended(b, next, block, (d.a + 1, what));
        let lie = b.ins().load(ADDRESS, block, LIST_ITEMS);
        b.def_var(items, lie);
        let more = Self::length_as(b, block, form);
        b.def_var(len, more);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.picture = was;
        // Any other list that somebody asked may be this one, under another name.
        self.picture.forget_lists();
        let (items, len) = (b.use_var(items), b.use_var(len));
        self.picture.lists.push(List {
            block,
            form,
            items,
            len,
        });
        Ok(())
    }

    /// [`Walk::push`] to a list of values, or to one that is made one here. That one may have memory for
    /// numbers. Then it has no values, even if there is room, and `busy` isn't zero.
    fn pushed_to_values(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (block, what): (Value, What),
    ) -> Made<()> {
        let list = self.ask_list(b, block);
        let (items, len) = (b.declare_var(ADDRESS), b.declare_var(types::I64));
        b.def_var(items, list.items);
        b.def_var(len, list.len);
        let [empty, some, grows, has_room] = [(); 4].map(|()| b.create_block());
        b.set_cold_block(grows);
        if b.is_cold() {
            b.set_cold_block(empty);
            b.set_cold_block(some);
            b.set_cold_block(has_room);
        }
        match self.has_only_values(block) {
            true => b.ins().jump(some, &[]),
            false => b.ins().brif(list.len, some, empty),
        };
        // A stack runs empty, and is the one it was: what its memory is for stands in its head.
        b.switch_to_block(empty);
        let is_for_numbers = b.ins().uload32(block, BUSY);
        b.ins().brif(is_for_numbers, grows, some);
        b.switch_to_block(some);
        let room = b.ins().uload32(block, LIST_ROOM);
        let is_ready = b.ins().icmp(IntCC::UnsignedLessThan, list.len, room);
        b.ins().brif(is_ready, has_room, grows);
        b.switch_to_block(grows);
        let more = b.ins().iconst(types::I32, 1);
        let lie = self.helper(b, HLP_MADE_PLAIN, self.plain_sig, &[block, more]);
        b.def_var(items, lie);
        let now = Self::length_as(b, block, Form::Values);
        b.def_var(len, now);
        b.ins().jump(has_room, &[]);
        b.switch_to_block(has_room);
        self.holds_too(b, d.pc + d.width, Some(d.a + 1), what);
        let (items, len) = (b.use_var(items), b.use_var(len));
        let far = b.ins().imul_imm_s(len, Form::Values.size());
        let at = b.ins().iadd(items, far);
        self.put(b, what, at, 0);
        let more = b.ins().iadd_imm_s(len, 1);
        Self::says_length(b, block, Form::Values, more);
        // Any other list that somebody asked may be this one, under another name.
        self.picture.forget_lists();
        self.is_one_of_values(block);
        self.picture.lists.push(List {
            block,
            form: Form::Values,
            items,
            len: more,
        });
        Ok(())
    }

    /// [`Walk::push`] in the second version of a block, or of an item that is no such one as the list is
    /// expected to have: behind the last one in either form of [`Walk::forms_of`], where there are
    /// some and there's room. An item of another kind than the others makes it a list of values,
    /// and so it does with a list that has none yet. Whatever else there is the runtime does.
    fn pushed_anywhere(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (block, what): (Value, What),
    ) -> Made<()> {
        let next = d.pc + d.width;
        let expected = Self::named_by(self.lies_at(d.pc)).tag();
        let is_another = |tag: u8| expected.is_some_and(|its| its != tag);
        if what.tag().is_some_and(is_another) {
            return self.pushed_to_values(b, d, (block, what));
        }
        self.nobody_borrows(b, block);
        self.holds_too(b, next, Some(d.a + 1), what);
        let (tag, word) = self.parts(b, what);
        let on = b.create_block();
        let is_cold = b.is_cold();
        if is_cold {
            b.set_cold_block(on);
        }
        let forms = self.forms_of(d.pc, block);
        for form in &forms {
            let [there, not] = [(); 2].map(|()| b.create_block());
            if is_cold || *form != forms[0] {
                b.set_cold_block(there);
            }
            b.set_cold_block(not);
            // (Without any it may have its memory for something else.)
            let len = Self::length_as(b, block, *form);
            let room = b.ins().uload32(block, LIST_ROOM);
            let (last, most) = (b.ins().iadd_imm_s(len, -1), b.ins().iadd_imm_s(room, -1));
            let mut is = b.ins().icmp(IntCC::UnsignedLessThan, last, most);
            if let Some(its) = form.tag().filter(|its| what.tag() != Some(*its)) {
                let same = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(its));
                is = b.ins().band(is, same);
            }
            b.ins().brif(is, there, not);
            b.switch_to_block(there);
            let items = b.ins().load(ADDRESS, block, LIST_ITEMS);
            let far = b.ins().imul_imm_s(len, form.size());
            let at = b.ins().iadd(items, far);
            match form.tag() {
                None => self.put(b, what, at, 0),
                Some(its) => {
                    let v = match what.tag() == Some(its) {
                        true => payload(what).unwrap_or(word),
                        false => narrowed(b, its, word),
                    };
                    b.ins().store(v, at, 0);
                }
            }
            let more = b.ins().iadd_imm_s(len, 1);
            Self::says_length(b, block, *form, more);
            b.ins().jump(on, &[]);
            b.switch_to_block(not);
        }
        if let Some(its) = expected.filter(|its| what.tag() != Some(*its)) {
            let [plain, appends] = [(); 2].map(|()| b.create_block());
            b.set_cold_block(plain);
            b.set_cold_block(appends);
            let same = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(its));
            b.ins().brif(same, appends, plain);
            b.switch_to_block(plain);
            let more = b.ins().iconst(types::I32, 1);
            let items = self.helper(b, HLP_MADE_PLAIN, self.plain_sig, &[block, more]);
            let len = Self::length_as(b, block, Form::Values);
            let far = b.ins().imul_imm_s(len, Form::Values.size());
            let at = b.ins().iadd(items, far);
            self.put(b, what, at, 0);
            let more = b.ins().iadd_imm_s(len, 1);
            Self::says_length(b, block, Form::Values, more);
            b.ins().jump(on, &[]);
            b.switch_to_block(appends);
        }
        self.append(b, block, (tag, word));
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        // Any list that is known may be this one, under another name.
        self.picture.forget_lists();
        Ok(())
    }

    /// A number goes behind the others in a list of values that has room, and the code goes on to
    /// `on`, where `len` is how many numbers `list` has: none. If it's no such list the block that
    /// is filled from here on is where that is known.
    fn pushed_as_a_value(
        &mut self,
        b: &mut Builder,
        (block, room): (Value, Value),
        what: What,
        on: Block,
        (list, len): (List, Variable),
    ) {
        let [has, not] = [(); 2].map(|()| b.create_block());
        b.set_cold_block(has);
        b.set_cold_block(not);
        let busy = b.ins().load(types::I32, block, BUSY);
        let is_of_values = b.ins().icmp_imm_s(IntCC::Equal, busy, 0);
        let values = Self::length_as(b, block, Form::Values);
        let has_room = b.ins().icmp(IntCC::UnsignedLessThan, values, room);
        let is = b.ins().band(is_of_values, has_room);
        b.ins().brif(is, has, not);
        b.switch_to_block(has);
        let far = b.ins().imul_imm_s(values, Form::Values.size());
        let at = b.ins().iadd(list.items, far);
        self.put(b, what, at, 0);
        let more = b.ins().iadd_imm_s(values, 1);
        Self::says_length(b, block, Form::Values, more);
        b.def_var(len, list.len);
        b.ins().jump(on, &[]);
        b.switch_to_block(not);
    }

    /// The runtime puts `what`, which lies in this register, behind the last item of the list at
    /// `block`, however that lies.
    fn appended(&mut self, b: &mut Builder, next: u32, block: Value, (r, what): (u32, What)) {
        self.holds_too(b, next, Some(r), what);
        let parts = self.parts(b, what);
        self.append(b, block, parts);
    }

    /// The same of an item with this tag and this word, which the list has a holder for.
    fn append(&mut self, b: &mut Builder, block: Value, (tag, word): (Value, Value)) {
        let tag = b.ins().uextend(types::I32, tag);
        let ctx = b.use_var(self.ctx);
        let helpers = b.ins().load(ADDRESS, ctx, CTX_HELPERS);
        let f = b.ins().load(ADDRESS, helpers, HLP_APPEND);
        let with = [ctx, block, tag, word];
        b.ins().call_indirect(self.append_sig, f, &with);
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
        self.may_be_whole(pc);
        let form = self.form_of(pc, block);
        let list = self.ask_list_as(b, block, form);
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
        self.takes_another(b, (list, self.forms_of(pc, block)), (tag, bits), on);
        b.switch_to_block(has);
        self.takes_the_last(b, list, (tag, bits));
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        // It has one item less, and any other list that somebody asked may be this one.
        self.picture.forget_lists();
        let what = What::Any(b.use_var(tag), b.use_var(bits));
        self.gets(b, next, d.a, what, self.g.leaves(pc));
        Ok(())
    }

    /// The last item of the list, which has one in this form, goes to these variables, and isn't the
    /// list's any more.
    fn takes_the_last(&mut self, b: &mut Builder, list: List, (tag, bits): (Variable, Variable)) {
        let last = b.ins().iadd_imm_s(list.len, -1);
        let far = b.ins().imul_imm_s(last, list.form.size());
        let at = b.ins().iadd(list.items, far);
        let (its, word) = Self::item_as_it_lies(b, at, list.form);
        Self::says_length(b, list.block, list.form, last);
        b.def_var(tag, its);
        b.def_var(bits, word);
    }

    /// The same of a list that has none in the first of these forms, which the instruction looks for,
    /// and the code goes on to `on`. If it has items in neither it's made a list of values, and if
    /// it has none that gives null.
    fn takes_another(
        &mut self,
        b: &mut Builder,
        (list, forms): (List, Vec<Form>),
        (tag, bits): (Variable, Variable),
        on: Block,
    ) {
        if list.form != Form::Values || !self.has_only_values(list.block) {
            for form in forms.iter().filter(|form| **form != list.form).copied() {
                let [has, not] = [(); 2].map(|()| b.create_block());
                b.set_cold_block(has);
                b.set_cold_block(not);
                let len = Self::length_as(b, list.block, form);
                b.ins().brif(len, has, not);
                b.switch_to_block(has);
                self.takes_the_last(b, List { form, len, ..list }, (tag, bits));
                b.ins().jump(on, &[]);
                b.switch_to_block(not);
            }
            let [has, not] = [(); 2].map(|()| b.create_block());
            b.set_cold_block(has);
            b.set_cold_block(not);
            let others = Self::length_but_as(b, list.block, &forms);
            b.ins().brif(others, has, not);
            b.switch_to_block(has);
            let none = b.ins().iconst(types::I32, 0);
            let with = [list.block, none];
            let items = self.helper(b, HLP_MADE_PLAIN, self.plain_sig, &with);
            let form = Form::Values;
            let len = Self::length_as(b, list.block, form);
            let all = List {
                form,
                items,
                len,
                ..list
            };
            self.takes_the_last(b, all, (tag, bits));
            b.ins().jump(on, &[]);
            b.switch_to_block(not);
        }
        let null = b.ins().iconst(types::I8, i64::from(value::NULL));
        let zero = b.ins().iconst(types::I64, 0);
        b.def_var(tag, null);
        b.def_var(bits, zero);
        b.ins().jump(on, &[]);
    }

    /// `iternext A, sBx`: the next item of the list that a loop walks goes to the loop's variable, or
    /// the loop ends. Where there is none more in the form that is expected, the list may lie another
    /// way and have one: then the code goes on aside, and nothing comes back into the turn, so that
    /// the loop can ask at its end whether there's another one.
    pub(super) fn next_item(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let pc = d.pc;
        let target = flow::target_of(d).ok_or("a jump to nowhere")?;
        let held = self.as_one(b, pc, d.a + 1, value::LIST)?;
        let n = self.as_one(b, pc, d.a + 2, value::INT)?;
        let form = self.form_of(pc, held);
        self.may_be_whole(pc);
        let was_asked = self.picture.walks.iter().any(|over| over.pc == pc);
        if self.is_aside && !was_asked {
            if !self.is_of_values(pc) && !self.has_only_values(held) {
                return self.next_item_of_any(b, d, (held, n, target));
            }
            // (Nobody goes aside from here a second time.)
            self.as_values(b, held);
        }
        let list = self.ask_list_as(b, held, form);
        let more = b.ins().icmp(IntCC::UnsignedLessThan, n, list.len);
        let [has, mut out] = [(); 2].map(|()| b.create_block());
        if b.is_cold() {
            b.set_cold_block(has);
            b.set_cold_block(out);
        }
        if form == Form::Values && self.has_only_values(held) || was_asked {
            b.ins().brif(more, has, out);
            if self.g.audits {
                b.switch_to_block(out);
                let others = Self::other_length(b, held, form);
                let has_others = b.ins().icmp_imm_s(IntCC::NotEqual, others, 0);
                self.is_so(b, has_others);
                out = b.create_block();
                if b.is_cold() {
                    b.set_cold_block(out);
                }
                b.ins().jump(out, &[]);
            }
        } else {
            let [over, others, another] = [(); 3].map(|()| b.create_block());
            if b.is_cold() {
                b.set_cold_block(over);
            }
            b.set_cold_block(others);
            b.set_cold_block(another);
            b.ins().brif(more, has, over);
            b.switch_to_block(over);
            match form {
                Form::Values => {
                    let has_numbers = Self::has_numbers(b, held);
                    b.ins().brif(has_numbers, others, out);
                }
                // One that has numbers has no others.
                _ => b.ins().brif(list.len, out, others),
            }
            b.switch_to_block(others);
            let others = Self::other_length(b, held, form);
            let is_another = b.ins().icmp(IntCC::UnsignedLessThan, n, others);
            b.ins().brif(is_another, another, out);
            b.switch_to_block(another);
            // (The next turn would find it no other way.)
            self.forgives_none(b, pc);
            self.goes_aside(b, pc);
        }
        self.comes_to(b, target, out)?;
        b.switch_to_block(has);
        if form == Form::Values {
            self.is_one_of_values(held);
        }
        let likely = self.g.leaves(pc);
        let far = b.ins().imul_imm_s(n, form.size());
        let item = Item {
            block: held,
            form,
            or_a_value: false,
            index: n,
            at: b.ins().iadd(list.items, far),
            holds: Holds::Nobody,
        };
        // What a builtin hands its function is whatever it is: only in the function can
        // the body leave where that isn't as expected.
        let what = match self.g.is_sealed(pc) {
            true => {
                let what = self.read_item(b, pc, &item, Kinds::ANY, Holds::Nobody);
                let (tag, bits) = self.parts(b, what);
                What::Any(tag, bits)
            }
            false => self.read_item(b, pc, &item, likely, Holds::Nobody),
        };
        self.is_next(b, d, (n, what), likely);
        Ok(())
    }

    /// The loop's variable gets the item that lay under the index `n`, and the next one is behind it.
    fn is_next(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (n, what): (Value, What),
        likely: Kinds,
    ) {
        let next = d.pc + d.width;
        let n = b.ins().iadd_imm_s(n, 1);
        let from = self.picture.regs[d.a as usize + 1].root();
        let of = self.block_in(d.a + 1);
        self.set(b, next, d.a + 2, What::Int(n), Kinds::INT);
        self.set(b, next, d.a + 3, what, likely);
        self.is_lent(d.a + 3, By::Item, from);
        self.came_out_of(d.a + 3, of, By::Item);
    }

    /// [`Walk::next_item`] where nobody knows how the list lies.
    fn next_item_of_any(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (held, n, target): (Value, Value, u32),
    ) -> Made<()> {
        let over = b.create_block();
        if b.is_cold() {
            b.set_cold_block(over);
        }
        let (on, gives) = self.looks_for_an_item(b, d.pc, (held, n), Missing::GoesTo(over));
        self.comes_to(b, target, over)?;
        b.switch_to_block(on);
        self.read_anew(b);
        let what = What::Any(b.use_var(gives.0), b.use_var(gives.1));
        self.is_next(b, d, (n, what), self.g.leaves(d.pc));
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
                let len = self.length_of_list(b, block, self.form_of(d.pc, block));
                self.gives(b, d, What::Int(len));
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
                let len = Self::length_as(b, at, Form::Values);
                b.def_var(n, len);
                let others = b.create_block();
                b.set_cold_block(others);
                b.ins().brif(len, on, others);
                b.switch_to_block(others);
                let len = Self::other_length(b, at, Form::Values);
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
