// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Lists, maps and texts: items, fields and lengths.

use super::*;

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
    /// wrote it.
    fn now_holds(&mut self, now: Field, is_written: bool) {
        for field in &mut self.picture.fields {
            if is_written && field.name == now.name && field.block != now.block {
                field.holds = Holds::Nobody;
            }
        }
        let mut all = self.picture.fields.iter_mut();
        match all.find(|field| (field.block, field.name) == (now.block, now.name)) {
            Some(known) => *known = now,
            None => self.picture.fields.push(now),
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

    /// The map at `block`, asked where nobody has: the body leaves at `pc` where it
    /// can't be looked into.
    pub(super) fn ask_map(&mut self, b: &mut Builder, pc: u32, block: Value) -> Map {
        let known = self.picture.maps.iter().find(|map| map.block == block);
        if let Some(known) = known.copied() {
            if self.g.audits {
                let items = b.ins().load(ADDRESS, block, ITEMS);
                let first = b.ins().iadd_imm_s(items, block::ENTRY_VALUE as i64);
                let shape = self.shape(b, block);
                let moved = b.ins().icmp(IntCC::NotEqual, first, known.first);
                let other = b.ins().icmp(IntCC::NotEqual, shape, known.shape);
                // One without a shape may have got its own from whoever read it.
                let nobodys = i64::from(u32::MAX);
                let had = b.ins().icmp_imm_s(IntCC::NotEqual, known.shape, nobodys);
                let other = b.ins().band(other, had);
                let wrong = b.ins().bor(moved, other);
                self.is_so(b, wrong);
            }
            return known;
        }
        let busy = b.ins().load(types::I64, block, BUSY);
        let busy = b.ins().icmp_imm_s(IntCC::NotEqual, busy, 0);
        self.leave_if(b, busy, pc, true);
        let items = b.ins().load(ADDRESS, block, ITEMS);
        let shape = self.shape(b, block);
        let first = b.ins().iadd_imm_s(items, block::ENTRY_VALUE as i64);
        let map = Map {
            block,
            first,
            shape,
        };
        self.picture.maps.push(map);
        map
    }

    /// The shape of the map at `block`, to be held to what the sites know: one that no
    /// site has where the map has none.
    pub(super) fn shape(&mut self, b: &mut Builder, block: Value) -> Value {
        let shape = b.declare_var(types::I64);
        let has = b.ins().uload32(block, SHAPE);
        b.def_var(shape, has);
        let (none, on) = (b.create_block(), b.create_block());
        b.set_cold_block(none);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        let is_none = b.ins().icmp_imm_s(IntCC::Equal, has, 0);
        b.ins().brif(is_none, none, on);
        b.switch_to_block(none);
        let nobodys = b.ins().iconst(types::I64, i64::from(u32::MAX));
        b.def_var(shape, nobodys);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        b.use_var(shape)
    }

    pub(super) fn ask_list(&mut self, b: &mut Builder, pc: u32, block: Value) -> List {
        let known = self.picture.lists.iter().find(|list| list.block == block);
        if let Some(known) = known.copied() {
            if self.g.audits {
                let items = b.ins().load(ADDRESS, block, ITEMS);
                let len = b.ins().load(types::I64, block, LEN);
                let moved = b.ins().icmp(IntCC::NotEqual, items, known.items);
                let other = b.ins().icmp(IntCC::NotEqual, len, known.len);
                let wrong = b.ins().bor(moved, other);
                self.is_so(b, wrong);
            }
            return known;
        }
        let busy = b.ins().load(types::I64, block, BUSY);
        let busy = b.ins().icmp_imm_s(IntCC::NotEqual, busy, 0);
        self.leave_if(b, busy, pc, true);
        let items = b.ins().load(ADDRESS, block, ITEMS);
        let len = b.ins().load(types::I64, block, LEN);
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
    /// it goes to a block of its own.
    pub(super) fn find(&mut self, b: &mut Builder, pc: u32, map: Map) -> Made<(Value, Block)> {
        let (cells, cell) = self.cell(b, pc)?;
        let of = b.ins().uload32(cells, cell + SITE_SHAPE);
        let other = b.ins().icmp(IntCC::NotEqual, of, map.shape);
        let (miss, on) = (b.create_block(), b.create_block());
        b.set_cold_block(miss);
        b.ins().brif(other, miss, on);
        b.switch_to_block(on);
        let distance = b.ins().uload16(cells, cell + SITE_OFFSET);
        Ok((b.ins().iadd(map.first, distance), miss))
    }

    /// Where the field `name` lies in the map at `block`, by the site of some
    /// instruction that names it: the body leaves at `pc` where that one does not
    /// know the map's shape.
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
        let site = self.g.code.iter().flatten().find(names);
        let site = site.ok_or("a field that nobody names")?.pc;
        let map = self.ask_map(b, pc, block);
        let (cells, cell) = self.cell(b, site)?;
        let of = b.ins().uload32(cells, cell + SITE_SHAPE);
        let other = b.ins().icmp(IntCC::NotEqual, of, map.shape);
        self.leave_if(b, other, pc, true);
        let distance = b.ins().uload16(cells, cell + SITE_OFFSET);
        Ok(b.ins().iadd(map.first, distance))
    }

    /// The way aside `miss` of the field instruction at `pc` begins by looking for
    /// the shape of `map` among the ones it met before the last, in the table that
    /// the runtime keeps them in ([`cig_native::Context::ways`]): `then` goes on
    /// from there with where the field lies. The block that is given back is where
    /// it met none like it.
    fn met_before(
        &mut self,
        b: &mut Builder,
        pc: u32,
        miss: Block,
        map: Map,
        then: impl FnOnce(&mut Self, &mut Builder, Value) -> Made<()>,
    ) -> Made<Block> {
        // The second version asks the runtime at once.
        if self.is_aside {
            return Ok(miss);
        }
        b.switch_to_block(miss);
        let (cells, cell) = self.cell(b, pc)?;
        let ctx = b.use_var(self.ctx);
        let site = b.ins().iadd_imm_s(cells, i64::from(cell));
        let spread = b.ins().imul_imm_s(map.shape, i64::from(WAY_SPREAD));
        let sum = b.ins().iadd(site, spread);
        let bits = b.ins().iconst(ADDRESS, WAY_BITS as i64);
        let eights = b.ins().band(sum, bits);
        let far = b.ins().imul_imm_s(eights, WAY_SIZE as i64 / 8);
        let ways = b.ins().load(ADDRESS, ctx, CTX_WAYS);
        let row = b.ins().iadd(ways, far);
        let whose = b.ins().load(ADDRESS, row, WAY_SITE);
        let of = b.ins().uload32(row, WAY_CELL + SITE_SHAPE);
        let ours = b.ins().icmp(IntCC::Equal, whose, site);
        let same = b.ins().icmp(IntCC::Equal, of, map.shape);
        let is_it = b.ins().band(ours, same);
        let (found, none) = (b.create_block(), b.create_block());
        b.set_cold_block(found);
        b.set_cold_block(none);
        b.ins().brif(is_it, found, none);
        b.switch_to_block(found);
        let distance = b.ins().uload16(row, WAY_CELL + SITE_OFFSET);
        let place = b.ins().iadd(map.first, distance);
        let was = self.picture.clone();
        then(self, b, place)?;
        self.picture = was;
        Ok(none)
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
            self.picture = was;
            self.read_anew(b);
            What::Any(b.use_var(gives.0), b.use_var(gives.1))
        } else {
            self.field_value(b, d)?
        };
        self.set(b, next, d.a, what, likely);
        self.is_lent(d.a, By::Field(name));
        Ok(())
    }

    /// Whether the field instruction `d` is `o?.name`.
    fn is_safe(&self, d: &DecodedInstr) -> bool {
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
        let map = self.ask_map(b, pc, block);
        let (there, miss) = self.find(b, pc, map)?;
        let before = self.picture.clone();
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
        let miss = self.met_before(b, pc, miss, map, |w, b, place| {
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
            self.audit_field(b, field);
            let had = field.holds.tag();
            if had.is_none_or(|had| had >= value::OWNS) && may_own {
                self.hold_what_is_lent(b, (pc, next), by);
            }
            self.replaces(b, d, (field.at, had), what, None)?;
            let holds = Holds::This(what);
            self.now_holds(Field { holds, ..field }, true);
            return Ok(());
        }
        if may_own {
            self.hold_what_is_lent(b, (pc, next), by);
        }
        let map = self.ask_map(b, pc, block);
        let (there, miss) = self.find(b, pc, map)?;
        // The runtime does it in one place, whoever can't.
        let runtimes = b.create_block();
        b.set_cold_block(runtimes);
        let before = self.picture.clone();
        self.replaces(b, d, (there, None), what, Some(runtimes))?;
        let (at, on) = (b.declare_var(ADDRESS), b.create_block());
        b.def_var(at, there);
        b.ins().jump(on, &[]);
        let after = std::mem::replace(&mut self.picture, before);
        let miss = self.met_before(b, pc, miss, map, |w, b, place| {
            w.replaces(b, d, (place, None), what, Some(runtimes))?;
            b.def_var(at, place);
            b.ins().jump(on, &[]);
            Ok(())
        })?;
        b.switch_to_block(miss);
        b.ins().jump(runtimes, &[]);
        self.missed(b, d, (runtimes, on), map, at, None)?;
        self.picture = after;
        b.switch_to_block(on);
        if self.is_aside {
            self.picture.forget(|_| false);
            return Ok(());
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

    /// The value `what` is stored at `at` by the instruction `d`, where a value of
    /// the tag `had` lies, if anybody knows. That is let go of; where nobody else
    /// holds it the runtime does the instruction, in `runtimes` if there is such a
    /// block already.
    pub(super) fn replaces(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (at, had): (Value, Option<u8>),
        what: What,
        runtimes: Option<Block>,
    ) -> Made<()> {
        let cold = b.is_cold();
        let done = b.create_block();
        if cold {
            b.set_cold_block(done);
        }
        if had.is_none_or(|had| had >= value::OWNS) {
            let tag = b.ins().load(types::I8, at, TAG);
            let owns = Self::owns(b, tag);
            let [aside, others, last, on] = [(); 4].map(|()| b.create_block());
            for aside in [aside, others, last] {
                b.set_cold_block(aside);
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
                // What is known of lists and maps stands: a value was written where one
                // was ([`cig_native::Helpers::quick`]). One that was held by nobody
                // else is gone, and with it what only it held; whoever still reads
                // one of those has a count of it until it's lent again.
                let was = self.picture.clone();
                self.done_aside(b, d);
                self.lend_again(b, d.pc + d.width, &was);
                b.ins().jump(done, &[]);
                self.picture = was;
            }
            b.switch_to_block(others);
            let less = b.ins().iadd_imm_s(holders, -1);
            b.ins().store(less, old, COUNT);
            b.ins().jump(on, &[]);
            b.switch_to_block(on);
        }
        self.count(b, what);
        let (tag, bits) = self.parts(b, what);
        if had.is_none() || had != what.tag() {
            b.ins().store(tag, at, TAG);
        }
        match what {
            What::Null => {}
            What::Float(v) => b.ins().store(v, at, PAYLOAD),
            _ => b.ins().store(bits, at, PAYLOAD),
        }
        b.ins().jump(done, &[]);
        b.switch_to_block(done);
        Ok(())
    }

    /// Where the item lies that `d` names by the list in `list` and the index in
    /// `index`: the body leaves at its pc where there is none.
    fn item(&mut self, b: &mut Builder, pc: u32, list: u32, index: u32) -> Made<Value> {
        let block = self.as_one(b, pc, list, value::LIST)?;
        let index = self.as_one(b, pc, index, value::INT)?;
        let list = self.ask_list(b, pc, block);
        let index = self.index_in(b, pc, index, list.len);
        let far = b.ins().imul_imm_s(index, value::SIZE as i64);
        Ok(b.ins().iadd(list.items, far))
    }

    /// Which of `len` items an index names: one below zero counts from the end, which
    /// is the second version's to do where nobody knows it. The body leaves at `pc`
    /// where there is no such item.
    fn index_in(&mut self, b: &mut Builder, pc: u32, index: Value, len: Value) -> Value {
        let known = self.constants.get(&index.index()).copied();
        if let Some(known) = known {
            let at = match known < 0 {
                true => b.ins().iadd_imm_s(len, known),
                false => index,
            };
            let outside = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, at, len);
            self.leave_if(b, outside, pc, false);
            return at;
        }
        if !self.is_aside {
            let inside = b.ins().icmp(IntCC::UnsignedLessThan, index, len);
            self.or_aside(b, inside, pc);
            return index;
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
        self.leave_if(b, outside, pc, false);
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

    pub(super) fn getindex(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let likely = self.g.leaves(d.pc);
        let of = [(Of::Reg(d.b_u), value::LIST), (Of::Reg(d.c), value::INT)];
        if self.is_item(d.b_u, d.c)? || self.goes_on_with(b, d.pc, &of)? {
            let at = self.item(b, d.pc, d.b_u, d.c)?;
            let what = self.read(b, d.pc, at, likely, Holds::Nobody);
            self.set(b, d.pc + d.width, d.a, what, likely);
            self.is_lent(d.a, By::Item);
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
        let busy = b.ins().load(types::I64, list, BUSY);
        let busy = b.ins().icmp_imm_s(IntCC::NotEqual, busy, 0);
        self.leave_if(b, busy, d.pc, true);
        let len = b.ins().load(types::I64, list, LEN);
        let index = self.index_in(b, d.pc, index, len);
        let items = b.ins().load(ADDRESS, list, ITEMS);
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
        self.set(b, d.pc + d.width, d.a, what, likely);
        self.is_lent(d.a, By::Item);
        Ok(())
    }

    pub(super) fn setindex(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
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
            let at = self.item(b, d.pc, d.a, d.b_u)?;
            self.hold_what_is_lent(b, (d.pc, d.pc + d.width), By::Item);
            return self.replaces(b, d, (at, None), what, None);
        }
        self.hold_what_is_lent(b, (d.pc, d.pc + d.width), By::Item);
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
        let list = self.ask_list(b, d.pc, list);
        let index = self.index_in(b, d.pc, index, list.len);
        let far = b.ins().imul_imm_s(index, value::SIZE as i64);
        let at = b.ins().iadd(list.items, far);
        self.replaces(b, d, (at, None), what, None)?;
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

    /// `callm A, "push", 1`: one item more at the end of the list in `R(A)`, which
    /// is what the call gives. The runtime does it where there is no room.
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
        let list = self.ask_list(b, pc, block);
        let room = b.ins().load(types::I64, block, ROOM);
        let full = b
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, list.len, room);
        let (miss, has_room, on) = (b.create_block(), b.create_block(), b.create_block());
        b.set_cold_block(miss);
        b.ins().brif(full, miss, has_room);
        b.switch_to_block(has_room);
        self.count(b, what);
        let far = b.ins().imul_imm_s(list.len, value::SIZE as i64);
        let at = b.ins().iadd(list.items, far);
        let (tag, bits) = self.parts(b, what);
        b.ins().store(tag, at, TAG);
        if what != What::Null {
            b.ins().store(bits, at, PAYLOAD);
        }
        let more = b.ins().iadd_imm_s(list.len, 1);
        b.ins().store(more, block, LEN);
        b.ins().jump(on, &[]);
        let was = self.picture.clone();
        b.switch_to_block(miss);
        self.done_aside(b, d);
        self.picture.regs[d.a as usize] = Reg {
            what: What::Block(value::LIST, block),
            ..Reg::found(Kinds::LIST)
        };
        self.lend_again(b, next, &was);
        b.ins().jump(on, &[]);
        // It has one item more, and they may lie elsewhere. Any other list that
        // somebody asked may be this one, under another name.
        self.picture = was;
        self.picture.lists.clear();
        b.switch_to_block(on);
        Ok(())
    }

    /// `len(x)` and `x.len()` of a list or a text.
    pub(super) fn length(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let of = length_of(self.g.f, d).ok_or("a length of nothing")?;
        let likely = tag_but_null(self.picture.regs[of as usize].likely);
        match self.what(of)?.tag().or(likely) {
            Some(value::LIST) => {
                let block = self.as_one(b, d.pc, of, value::LIST)?;
                let list = self.ask_list(b, d.pc, block);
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
                // A list, a text, or whatever else has a length: an int.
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
                let busy = b.ins().load(types::I64, at, BUSY);
                let busy = b.ins().icmp_imm_s(IntCC::NotEqual, busy, 0);
                self.leave_if(b, busy, d.pc, true);
                let len = b.ins().load(types::I64, at, LEN);
                b.def_var(n, len);
                b.ins().jump(on, &[]);
                b.switch_to_block(rest);
                let is_text = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::STR));
                b.ins().brif(is_text, text, miss);
                b.switch_to_block(text);
                self.letters(b, at, n, (miss, on));
                self.counted_aside(b, d, n, (miss, on))?;
                let n = b.use_var(n);
                self.gives(b, d, What::Int(n));
            }
            _ => self.by_the_runtime(b, d)?,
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
