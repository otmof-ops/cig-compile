// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Lists and maps that are made. The runtime gives a new block with nothing in it and
//! room for so many values ([`cig_native::Helpers::new_map`]), and the code puts them
//! there: it has them at hand, and knows what each is.
//!
//! **Nothing comes between.** The values are counted before the block is asked for, and
//! until the last word of it is written nothing else is asked of the runtime. Then the
//! block goes to its register's place, which is its one holder.
//!
//! **What was put there is known.** The picture has the new map with the shape of its
//! literal and what each field holds, so nothing of that is asked or read again until
//! somebody may have changed it.

use super::*;
use crate::alone;
use cig_native::layout::BUILTIN_TAKES;
use cigscript::stdlib::Alone;

/// A literal with more values than this is the runtime's to make: a map with a shape has
/// no more keys.
const MOST: usize = 32;

/// In so many instructions behind the one that makes a map its fields are looked for. A script can
/// have thousands of literals with no jump between them, and each of them looks.
const SOON: usize = 256;

/// How many values lie in the list or the map that `d` makes, where a body makes it by
/// itself: what the plan weighs it by.
pub(in crate::body) fn made_here(f: &BcFunction, d: &DecodedInstr) -> Option<u8> {
    let of = typed::operands(d, f);
    let n = match d.op {
        Op::NEWLIST | Op::NEWMAP if d.b_u as usize <= MOST => 0,
        Op::LISTOF if !of.is_empty() => of.len(),
        Op::MAPOF if !of.is_empty() => {
            let (pairs, _) = of.as_chunks::<2>();
            let named = |pair: &[Operand; 2]| matches!(pair[0], Operand::Const(_));
            pairs.iter().all(named).then_some(pairs.len())?
        }
        _ => return None,
    };
    u8::try_from(n).ok().filter(|n| usize::from(*n) <= MOST)
}

/// A map that is made with room for more keys than that is a table, whose block has no
/// items to be filled. And what is made with room for as many as that has its items in
/// its own block.
const _: () = assert!(MOST <= cigscript::shape::RECORD && MOST <= block::OWN);

/// A list that is repeated right behind its literal gets the room for that at once, up to so
/// many items.
const AT_ONCE: usize = 1024;

/// How much room a new list or map gets.
#[derive(Clone, Copy)]
enum Room {
    /// For so many.
    Of(usize),
    /// For as many as this int says, where that's from one to [`AT_ONCE`], and for one elsewhere.
    Says(Value),
}

/// The blocks of texts are so many bytes long, or a multiple of that
/// ([`cig_native::text`]).
const APART: i64 = 16;

impl Walk<'_> {
    /// `s = s + more` of two texts, where the register's place is all that holds `s`: nobody
    /// can tell then that the longer one isn't a new text, and it's made longer where it lies.
    /// Its block goes on to the next multiple of [`APART`] at the least. So a text that ends
    /// within that is put behind it.
    ///
    /// Where somebody else holds `s` too, and where there's no room, it's the runtime's, which
    /// knows better how long a block is ([`Walk::longer`]).
    pub(super) fn grows(&mut self, b: &mut Builder, d: &DecodedInstr, more: Of) -> Made<()> {
        let (pc, next, r) = (d.pc, d.pc + d.width, d.a);
        let text = self.a_text_or_an_error(b, pc, Of::Reg(r))?;
        let more = self.a_text_or_an_error(b, pc, more)?;
        let (What::Block(_, text), What::Block(_, more)) = (text, more) else {
            return Err("a text that is none".to_string());
        };
        let reg = self.picture.regs[r as usize];
        let is_at_home = reg.stored && reg.owns;
        if !is_at_home || b.is_cold() || !self.is_live(next, r) {
            return self.by_the_runtime(b, d);
        }
        // Whoever was lent this one keeps what it was.
        self.hold_what_is_lent(b, (pc, next), By::Place(r), None);
        let gives = b.declare_var(types::I64);
        let [alone, fits, miss, on] = [(); 4].map(|()| b.create_block());
        let holders = b.ins().load(types::I64, text, COUNT);
        let is_alone = b.ins().icmp_imm_s(IntCC::Equal, holders, 1);
        b.ins().brif(is_alone, alone, miss);
        b.switch_to_block(alone);
        let said = b.ins().load(types::I64, text, texts::SAID);
        let had = b.ins().ushr_imm_u(said, 1);
        // (The bytes of a text begin at a multiple of [`APART`].)
        let less = b.ins().ineg(had);
        let within = b.ins().iconst(types::I64, APART - 1);
        let room = b.ins().band(less, within);
        let one = self.byte_of(b, more).filter(|(_, is_one)| *is_one);
        let k = self.texts.get(&more.index()).copied();
        let known = texts::known_text(self.g.f, k).filter(|text| text.is_ascii());
        let known = known.filter(|text| (1..APART).contains(&(text.len() as i64)));
        let longer = match (one, known) {
            (Some((byte, _)), _) => {
                let is = b.ins().icmp_imm_s(IntCC::NotEqual, room, 0);
                b.ins().brif(is, fits, miss);
                b.switch_to_block(fits);
                let at = b.ins().iadd(text, had);
                let byte = b.ins().ireduce(types::I8, byte);
                b.ins().store(byte, at, texts::BYTES);
                b.ins().iadd_imm_s(said, 1 << 1)
            }
            (_, Some(known)) => {
                let len = known.len() as i64;
                let is = b
                    .ins()
                    .icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, room, len);
                b.ins().brif(is, fits, miss);
                b.switch_to_block(fits);
                let at = b.ins().iadd(text, had);
                texts::puts(b, at, known.as_bytes());
                b.ins().iadd_imm_s(said, len << 1)
            }
            _ => {
                let theirs = b.ins().load(types::I64, more, texts::SAID);
                let len = b.ins().ushr_imm_u(theirs, 1);
                // One of nothing is the runtime's too.
                let before = b.ins().iadd_imm_s(len, -1);
                let is = b.ins().icmp(IntCC::UnsignedLessThan, before, room);
                b.ins().brif(is, fits, miss);
                b.switch_to_block(fits);
                let at = b.ins().iadd(text, had);
                texts::copies(b, more, at, len);
                // Of one byte a character where both are.
                let both = b.ins().band(said, theirs);
                let bit = b.ins().iconst(types::I64, texts::ONE_BYTE);
                let both = b.ins().band(both, bit);
                let all = b.ins().iadd(had, len);
                let all = b.ins().iadd(all, all);
                b.ins().bor(all, both)
            }
        };
        b.ins().store(longer, text, texts::SAID);
        b.def_var(gives, text);
        b.ins().jump(on, &[]);
        b.switch_to_block(miss);
        let by = Alone::TEXT_OF_ALL.behind_another().ok_or("no text")?;
        let made = self.longer(
            b,
            pc,
            r,
            by.number(),
            &[text, more].map(|of| What::Block(value::STR, of)),
        );
        b.def_var(gives, made);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        self.read_anew(b);
        self.has_a_text(b.use_var(gives), r);
        Ok(())
    }

    /// `s += "${a}: ${b}"`: the text that `d` puts together goes behind `s` at once, and no text
    /// is made of it between. That's two instructions of the bytecode, and the second one has
    /// nothing left to do ([`Walk::passed`]). False with nothing made where that isn't so: where
    /// somebody reads that text again, `s` is none for certain or doesn't lie in its place, or
    /// there are more parts than fit into the machine's registers beside it.
    pub(super) fn goes_behind(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<bool> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let sum = self.g.code.get(next as usize).and_then(Option::as_ref);
        let Some(sum) = sum.filter(|sum| {
            let is_one = (sum.op, sum.b_u, sum.c) == (Op::ADD, sum.a, d.a);
            is_one && sum.a != d.a && self.is_right_behind(pc, next)
        }) else {
            return Ok(false);
        };
        let (r, behind) = (sum.a, sum.pc + sum.width);
        let reg = self.picture.regs[r as usize];
        let What::Block(value::STR, text) = reg.what else {
            return Ok(false);
        };
        let is_at_home = reg.stored && reg.owns && self.is_live(behind, r);
        let is_kept = self.is_live(behind, d.a) || self.is_shared(r) || self.is_shared(d.a);
        let asks = alone::call_of(self.g.f, d);
        let asks = asks.filter(|asks| asks.args.len() < BUILTIN_TAKES);
        let Some(asks) = asks.filter(|_| is_at_home && !is_kept && !b.is_cold()) else {
            return Ok(false);
        };
        let Some(number) = asks.number_behind(|list| self.list_of(pc, list)) else {
            return Ok(false);
        };
        self.audit(b, pc);
        // Whoever was lent this one keeps what it was.
        self.hold_what_is_lent(b, (pc, behind), By::Place(r), None);
        let mut given = vec![What::Block(value::STR, text)];
        for arg in &asks.args {
            given.push(match arg {
                Operand::Reg(r) => self.whole_of(b, Of::Reg(u32::from(*r)))?,
                Operand::Const(k) => self.konst(b, u32::from(*k))?,
            });
        }
        let made = self.longer(b, pc, r, number, &given);
        self.has_a_text(made, r);
        self.passed = Some(next);
        Ok(true)
    }

    /// Whether every way to the instruction at `next` comes from the one at `pc`, and nothing of
    /// a call in place begins, ends or is given back between them.
    fn is_right_behind(&self, pc: u32, next: u32) -> bool {
        let in_one = self.g.one.is_none_or(|one| {
            let is_same = self.g.at(pc).within == self.g.at(next).within;
            is_same && one.read(next).is_empty() && one.framed(next).is_empty()
        });
        in_one && !self.g.plan.leaders.contains(&next)
    }

    /// The runtime makes the first of these values longer by what `number` says of the others.
    /// That one is a text, and the place of register `r` is what holds it: it's handed over,
    /// and what comes back takes its place there.
    fn longer(&mut self, b: &mut Builder, pc: u32, r: u32, number: u32, given: &[What]) -> Value {
        let (_, made) = self.called_alone(b, pc, number, given);
        let frame = b.use_var(self.frame);
        b.ins().store(made, frame, Self::slot(r) + PAYLOAD);
        made
    }

    /// The place of register `r` has the text at `at`.
    fn has_a_text(&mut self, at: Value, r: u32) {
        self.picture.regs[r as usize] = Reg {
            what: What::Block(value::STR, at),
            ..Reg::found(Kinds::TEXT)
        };
    }

    /// `mapof A, L`: a map of a literal's keys. Its place in the code keeps the shape that
    /// its maps have, from the first one on. That one is the runtime's to make, and so
    /// is each one where there are too many shapes for this to have any.
    pub(super) fn mapof(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let (pairs, _) = typed::operands(d, self.g.f).as_chunks::<2>();
        let name = |pair: &[Operand; 2]| match pair[0] {
            Operand::Const(k) => Some(self.name(u32::from(k))),
            Operand::Reg(_) => None,
        };
        let names: Vec<u32> = pairs.iter().filter_map(name).collect();
        // (Its first map had no shape once, for which the body left behind it. Then none has.)
        let has_none = self.g.sites.is_left(next);
        if pairs.is_empty() || pairs.len() > MOST || names.len() != pairs.len() || has_none {
            return self.by_the_runtime(b, d);
        }
        let of: Vec<Operand> = pairs.iter().map(|[_, value]| *value).collect();
        let parts = self.all_of(b, &of)?;
        let (cells, cell) = self.cell(b, pc)?;
        let shape = b.ins().uload32(cells, cell);
        let [first_one, makes, on] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(first_one);
        if b.is_cold() {
            b.set_cold_block(makes);
            b.set_cold_block(on);
        }
        let nobodys = b.ins().icmp_imm_s(IntCC::Equal, shape, 0);
        b.ins().brif(nobodys, first_one, makes);
        let before = self.picture.clone();
        let made = b.declare_var(ADDRESS);

        b.switch_to_block(makes);
        let room = parts.len() + self.fields_to_come(d, &names);
        let room = Room::Of(room.min(MOST));
        let block = self.filled(b, next, (value::MAP, room), (&of, &parts));
        let shape = b.ins().ireduce(types::I32, shape);
        b.ins().store(shape, block, SHAPE);
        b.def_var(made, block);
        self.gets(b, next, d.a, What::Block(value::MAP, block), Kinds::MAP);
        b.ins().jump(on, &[]);
        let after = std::mem::replace(&mut self.picture, before);

        b.switch_to_block(first_one);
        self.done_aside(b, d);
        let frame = b.use_var(self.frame);
        let block = b.ins().load(types::I64, frame, Self::slot(d.a) + PAYLOAD);
        // The runtime made it with room for these, so its word is its shape and its values lie
        // behind its head, as those of the maps that are made here. But where there are too
        // many shapes for this map to have any, its word says so, and nobody knows where its
        // fields are. It is so with each one that the literal makes, so the body is left
        // behind it, as where a guess failed.
        let word = self.word_of(b, block);
        let bare = self.bare_shape(b, word);
        let bare = b.ins().ireduce(types::I32, bare);
        let other = b.ins().icmp(IntCC::NotEqual, word, bare);
        self.leave_if(b, other, next, true);
        // What the fields go by was read where the body began, and there was none then.
        let own = (self.g.function_at(pc), self.g.at(pc).pc);
        if let Some(shape) = self.shapes.get(&self.g.reach.stands_for(own)) {
            b.def_var(*shape, word);
        }
        b.def_var(made, block);
        self.lend_again(b, next, &after);
        b.ins().jump(on, &[]);

        b.switch_to_block(on);
        self.picture = after;
        let block = b.use_var(made);
        self.picture.regs[d.a as usize].what = What::Block(value::MAP, block);
        self.knows_the_map(b, pc, block, &names, &parts);
        Ok(())
    }

    /// The map at `block` was made a moment ago by the literal at `pc`, and these are its
    /// values under these names. It has the literal's shape.
    fn knows_the_map(
        &mut self,
        b: &mut Builder,
        pc: u32,
        block: Value,
        names: &[u32],
        parts: &[What],
    ) {
        // Its values lie behind its head, so its word is its shape.
        let first = b.ins().iadd_imm_s(block, i64::from(VALUES));
        // (It may have room for more. The first one that a literal makes has none.)
        let keys = self.all_keys(names, names.len(), self.g.at(pc).within);
        let map = Map {
            block,
            first,
            word: self.word_of(b, block),
            like: Some(
                self.g
                    .reach
                    .stands_for((self.g.function_at(pc), self.g.at(pc).pc)),
            ),
            keys: Some(keys),
        };
        self.picture.maps.push(map);
        self.made.insert(block);
        self.audit_filled(b, (value::MAP, block), parts.len(), first);
        self.has_a_shape(b, block);
        for (n, (name, what)) in (0..).zip(names.iter().zip(parts)) {
            let at = b.ins().iadd_imm_s(first, n * block::ENTRY as i64);
            let field = Field {
                block,
                name: *name,
                at,
                or_nowhere: false,
                or_none: false,
                holds: Holds::This(*what),
            };
            self.audit_field(b, field);
            self.now_holds(field, false);
        }
    }

    /// `listof A, L`: a list of these values.
    pub(super) fn listof(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let values = typed::operands(d, self.g.f);
        if values.is_empty() || values.len() > MOST {
            return self.by_the_runtime(b, d);
        }
        let lie = (self.g.reach).makes(self.g.function_at(d.pc), self.g.at(d.pc).pc);
        let form = self.form_to_come(d.pc);
        if let Some(form) = form.filter(|form| *form != Form::Values) {
            let is_said = !matches!(lie, Some(Lie::Met(_)));
            return self.list_of_numbers(b, d, (form, is_said));
        }
        let parts = self.all_of(b, values)?;
        let (next, room) = (d.pc + d.width, self.room_for(d, parts.len()));
        let block = self.filled(b, next, (value::LIST, room), (values, &parts));
        // Where its readers have met lists of several kinds, and these may be of one, the runtime looks
        // at them.
        let tags: BTreeSet<u8> = parts.iter().filter_map(|what| what.tag()).collect();
        let may_be = tags.len() < 2 && tags.iter().all(|tag| *tag < value::OWNS);
        if lie == Some(Lie::Unknown) && may_be {
            self.settles(b, block, None);
            self.gets(b, next, d.a, What::Block(value::LIST, block), Kinds::LIST);
            self.made.insert(block);
            return Ok(());
        }
        self.gets(b, next, d.a, What::Block(value::LIST, block), Kinds::LIST);
        self.knows_the_list(b, block, &parts, room);
        Ok(())
    }

    /// The same of a list that never has anything but numbers or bools of one kind, as far as
    /// anybody can say, or mostly: they lie in it as such ([`cig_native::Helpers::new_flat`]). If
    /// it's known that these aren't of one kind they are values. If that isn't known, and they
    /// aren't what is expected, the runtime looks once more what they are.
    ///
    /// The program may not say it (`is_said`), but only what the readers of such lists have met in the
    /// runs. Then no second version is made of the block for the case that these are something else.
    fn list_of_numbers(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (form, is_said): (Form, bool),
    ) -> Made<()> {
        let values = typed::operands(d, self.g.f);
        let next = d.pc + d.width;
        let of = values.iter().map(|of| match of {
            Operand::Reg(r) => Of::Reg(u32::from(*r)),
            Operand::Const(k) => Of::Const(u32::from(*k)),
        });
        let of: Vec<Of> = of.collect();
        for of in &of {
            if let Of::Reg(r) = of {
                self.look_if_unseen(b, *r)?;
            }
        }
        let tags = of.iter().map(|of| self.tag_of_operand(*of));
        let tags = tags.collect::<Made<Vec<Option<u8>>>>()?;
        // What is known of them goes before what is expected.
        let known = tags.iter().flatten().next().copied();
        let its = |form: &Form| form.tag().is_some() && form.tag() == known;
        let form = Form::ALL.into_iter().find(its).unwrap_or(form);
        let (Some(tag), Some(kind)) = (form.tag(), form.kind()) else {
            return Err("numbers that lie as values".to_string());
        };
        let may_be = tags.iter().all(|is| is.is_none_or(|is| is == tag));
        let are_known = tags.iter().all(|is| *is == Some(tag));
        let each: Vec<(Of, u8)> = of.iter().map(|of| (*of, tag)).collect();
        if !may_be || !are_known && !(is_said && self.goes_on_with(b, d.pc, &each)?) {
            let parts = self.all_of(b, values)?;
            let room = self.room_for(d, parts.len());
            let block = self.filled(b, next, (value::LIST, room), (values, &parts));
            if may_be {
                self.settles(b, block, Some(tag));
            }
            self.gets(b, next, d.a, What::Block(value::LIST, block), Kinds::LIST);
            self.made.insert(block);
            return Ok(());
        }
        let mut parts: Vec<What> = Vec::new();
        for (of, tag) in each {
            parts.push(self.get(b, d.pc, of, tag)?);
        }
        let room = self.room_for(d, parts.len());
        let (block, items) = self.empty_for(b, (form, kind), room);
        for (n, what) in (0..).zip(&parts) {
            let v = payload(*what).ok_or("a number of no kind")?;
            b.ins().store(v, items, n * form.size() as i32);
        }
        let len = self.int(b, parts.len() as i64);
        Self::says_length(b, block, form, len);
        self.gets(b, next, d.a, What::Block(value::LIST, block), Kinds::LIST);
        self.picture.lists.push(List {
            block,
            form,
            items,
            len,
        });
        self.made.insert(block);
        Ok(())
    }

    /// The list at `block`, which was made here and is held once, has its items as such from here on
    /// if they are of one kind that can ([`cig_native::Helpers::settles`]). It may move them.
    ///
    /// Where whoever reads the list expects items of one kind, `only` those settle. One that begins
    /// with something else is a list of values to such a reader either way.
    pub(super) fn settles(&mut self, b: &mut Builder, block: Value, only: Option<u8>) {
        let on = only.map(|tag| {
            let [has, may, on] = [(); 3].map(|()| b.create_block());
            if b.is_cold() {
                for block in [has, may, on] {
                    b.set_cold_block(block);
                }
            }
            let len = Self::length_as(b, block, Form::Values);
            b.ins().brif(len, has, on);
            b.switch_to_block(has);
            let items = b.ins().load(ADDRESS, block, LIST_ITEMS);
            let its = b.ins().load(types::I8, items, TAG);
            let is = b.ins().icmp_imm_s(IntCC::Equal, its, i64::from(tag));
            b.ins().brif(is, may, on);
            b.switch_to_block(may);
            on
        });
        let ctx = b.use_var(self.ctx);
        let helpers = b.ins().load(ADDRESS, ctx, CTX_HELPERS);
        let f = b.ins().load(ADDRESS, helpers, HLP_SETTLES);
        b.ins().call_indirect(self.settles_sig, f, &[ctx, block]);
        if let Some(on) = on {
            b.ins().jump(on, &[]);
            b.switch_to_block(on);
        }
        self.picture.lists.retain(|known| known.block != block);
        self.picture.items.retain(|known| known.block != block);
        self.picture.plain.retain(|known| known.block != block);
    }

    /// How much that is, for the runtime.
    fn room_says(&mut self, b: &mut Builder, room: Room) -> Value {
        match room {
            Room::Of(room) => b.ins().iconst(types::I32, room as i64),
            Room::Says(times) => {
                let less = b.ins().iadd_imm_s(times, -1);
                let is = b
                    .ins()
                    .icmp_imm_s(IntCC::UnsignedLessThan, less, AT_ONCE as i64);
                let one = self.int(b, 1);
                let room = b.ins().select(is, times, one);
                b.ins().ireduce(types::I32, room)
            }
        }
    }

    /// The room for the list that `d` makes: for the `n` items it has, or for as many as it has
    /// behind a `repeat` right after it, where it's known by now how often. That lies in its
    /// register already, or the one instruction in between puts it there.
    fn room_for(&self, d: &DecodedInstr, n: usize) -> Room {
        let at = |pc: u32| self.g.code.get(pc as usize).copied().flatten();
        let is_it = |it: DecodedInstr| it.a == d.a && is_repeat(self.g.f, &it);
        let Some(first) = at(d.pc + d.width) else {
            return Room::Of(n);
        };
        let puts = || first.a == d.a + 1 && at(first.pc + first.width).is_some_and(is_it);
        let known = |times: i64| {
            let all = usize::try_from(times).ok().and_then(|t| t.checked_mul(n));
            Room::Of(all.filter(|all| (n..=AT_ONCE).contains(all)).unwrap_or(n))
        };
        let times = match first.op {
            _ if is_it(first) => self.picture.regs[d.a as usize + 1].what,
            Op::LOADINT if puts() => return known(i64::from(first.b_s)),
            Op::MOV if puts() => self.picture.regs[first.b_u as usize].what,
            _ => return Room::Of(n),
        };
        match times {
            What::Int(times) => match self.constants.get(&times.index()) {
                Some(times) => known(*times),
                None if n == 1 => Room::Says(times),
                None => Room::Of(n),
            },
            _ => Room::Of(n),
        }
    }

    /// `callm A, "repeat", 1` of a list that only `R(A)` holds, as the one is that
    /// `[null].repeat(n)` makes for it: the runtime makes that very list longer
    /// ([`cig_native::Helpers::repeated`]), and there is no second one. Whether anybody else
    /// holds it the runtime sees. Where that is so it runs the instruction, as it does for
    /// whatever else there is a `repeat` of, and where there is an error.
    pub(super) fn repeats(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let (pc, next, r) = (d.pc, d.pc + d.width, d.a);
        let was = self.picture.regs[r as usize];
        let (true, What::Block(value::LIST, before)) = (was.stored, was.what) else {
            return self.asks(b, d);
        };
        if !self.kinds_of(Of::Reg(r + 1))?.may_be(Kinds::INT) {
            return self.asks(b, d);
        }
        let times = self.as_one(b, pc, r + 1, value::INT)?;
        // Who is lent the list, or an item of it, has that for itself from here on.
        self.hold_what_is_lent(b, (pc, next), By::Place(r), None);
        let frame = b.use_var(self.frame);
        let at = b.ins().iadd_imm_s(frame, i64::from(Self::slot(r)));
        let block = self.helper(b, HLP_REPEATED, self.repeated_sig, &[times, at]);
        let gives = (b.declare_var(types::I8), b.declare_var(types::I64));
        b.def_var(gives.1, block);
        let (not, on) = (b.create_block(), b.create_block());
        b.set_cold_block(not);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        let done = b.ins().icmp_imm_s(IntCC::NotEqual, block, 0);
        b.ins().brif(done, on, not);
        b.switch_to_block(not);
        self.aside_gives(b, d, gives, Some(value::LIST))?;
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        // The list it was is gone, or somebody has it who asks anew.
        self.picture.lists.retain(|list| list.block != before);
        self.picture.items.retain(|item| item.block != before);
        let block = b.use_var(gives.1);
        // It lies as that one did, and may have nothing in it.
        if self.has_only_values(before) {
            self.picture.has_only_values(block, false);
        }
        self.has_another(r);
        self.picture.regs[r as usize] = Reg {
            what: What::Block(value::LIST, block),
            stored: true,
            owns: true,
            ..Reg::found(Kinds::LIST)
        };
        self.made.insert(block);
        self.nobody_borrows(b, block);
        Ok(())
    }

    /// The list at `block` was made a moment ago with so much room, and these are its items.
    fn knows_the_list(&mut self, b: &mut Builder, block: Value, parts: &[What], room: Room) {
        let items = match room {
            Room::Of(..=block::OWN) => b.ins().iadd_imm_s(block, i64::from(VALUES)),
            _ => b.ins().load(ADDRESS, block, LIST_ITEMS),
        };
        let len = self.int(b, parts.len() as i64);
        // (One with no memory chooses when it gets its first item.)
        if !matches!(room, Room::Of(0)) {
            self.is_one_of_values(block);
        }
        self.picture.lists.push(List {
            block,
            form: Form::Values,
            items,
            len,
        });
        self.made.insert(block);
        self.audit_filled(b, (value::LIST, block), parts.len(), items);
        for (at, what) in (0..).step_by(value::SIZE).zip(parts) {
            let at = b.ins().iadd_imm_s(items, at);
            self.audit_holds(b, at, Holds::This(*what));
        }
    }

    /// A list with nothing in it, whose memory is for so many items of this form and kind, and where
    /// the first one goes.
    ///
    /// It's made as any other list, and gets in its head what says that its memory isn't for values
    /// ([`cig_native::block`]). That's two stores. Only where its items don't go into its own block, or
    /// nobody knows yet how many there will be, the runtime does both.
    fn empty_for(
        &mut self,
        b: &mut Builder,
        (form, kind): (Form, u16),
        room: Room,
    ) -> (Value, Value) {
        let in_one = value::SIZE / form.size() as usize;
        let own = match room {
            Room::Of(many @ 1..=block::FEW) => Some(many),
            Room::Of(many) => Some(many.div_ceil(in_one)),
            _ => None,
        };
        let Some(own) = own.filter(|own| (1..=block::OWN).contains(own)) else {
            let kind = b.ins().iconst(types::I32, i64::from(kind));
            let room = self.room_says(b, room);
            let block = self.helper(b, HLP_NEW_FLAT, self.flat_sig, &[kind, room]);
            return (block, b.ins().load(ADDRESS, block, LIST_ITEMS));
        };
        let given = b.ins().iconst(types::I32, own as i64);
        let block = self.helper(b, HLP_NEW_LIST, self.made_sig, &[given]);
        // `busy`, how many functions have captured it, and its state are one word.
        const _: () =
            assert!(block::FUNCTIONS == block::BUSY + 4 && block::STATE == block::BUSY + 6);
        let state = (own as u64) << block::OWN_SHIFT | u64::from(kind);
        let word = u64::from(block::FLAT as u32) | state << 48;
        let word = b.ins().iconst(types::I64, word as i64);
        b.ins().store(word, block, BUSY);
        let room = b.ins().iconst(types::I32, (own * in_one) as i64);
        b.ins().store(room, block, LIST_ROOM);
        (block, b.ins().iadd_imm_s(block, i64::from(VALUES)))
    }

    /// Whether the list that `d` makes will have something in it, as a rule: there's a loop behind that
    /// puts something in, or the list goes under a key at once, as in `m[k] = []`. Whoever groups
    /// things begins with that, and puts the first one in a moment later. Where an error is caught
    /// doesn't count: most runs never come there.
    fn is_to_be_filled(&self, d: &DecodedInstr) -> bool {
        let next = d.pc + d.width;
        let then = self.g.code.get(next as usize).copied().flatten();
        if then.is_some_and(|then| then.op == Op::SETINDEX && then.c == d.a) {
            return true;
        }
        // The code of a handler goes from its beginning to where the jump over it leads.
        let is_caught = |pc: u32| {
            self.g.flow.handler_entries.iter().any(|handler| {
                let begins = handler.handler_pc;
                let code = self.g.code.get(..begins as usize).unwrap_or_default();
                let over = code.iter().rev().flatten().next();
                let ends = over
                    .filter(|over| over.op == Op::JMP)
                    .and_then(flow::target_of);
                pc >= begins && ends.is_none_or(|ends| pc < ends)
            })
        };
        let puts = |x: &DecodedInstr| {
            if !is_push(self.g.f, x) || is_caught(x.pc) {
                return false;
            }
            // A call has its list in a register of its own, where it was put a moment ago.
            let before = self.g.code.get(next as usize..x.pc as usize);
            let mut before = before.unwrap_or_default().iter().rev().flatten();
            let last = before.find(|y| typed::writes(y).regs.iter().any(|(r, _)| *r == x.a));
            let of = match last {
                Some(last) if last.op == Op::MOV => last.b_u,
                _ => x.a,
            };
            of == d.a
        };
        // (What a method was called on has a record of its own.)
        let sites = &self.g.sites;
        let has_met = |x: &DecodedInstr| sites.has_met(x.pc) || sites.receiver(x.pc).is_some();
        let mut behind = self.loops.iter().filter(|(begins, _)| *begins >= next);
        behind.any(|(begins, _)| {
            // Where runs went round that loop and none came to the push, the next one won't either.
            let was_run = self.turn(*begins).any(has_met);
            let mut all = self.turn(*begins);
            all.any(|x| (!was_run || has_met(x)) && puts(x))
        })
    }

    /// `newlist A, n` and `newmap A, n`: one with nothing in it, and room for the `n`
    /// that come next.
    pub(super) fn new_one(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        // A map that is to have more than a record has is made another way.
        if d.b_u as usize > MOST {
            return self.by_the_runtime(b, d);
        }
        // A list that is written with nothing in it, and gets something that lies in one form for
        // all that anybody can tell, is made with the memory that it would get with the first one if
        // it's likely to get one. Many a list never does.
        let is_empty = (d.op, d.b_u) == (Op::NEWLIST, 0);
        let form = self
            .form_to_come(d.pc)
            .filter(|_| is_empty && self.is_to_be_filled(d));
        if let Some(form) = form {
            let room = Room::Of(form.first_ones());
            let (block, items) = match form.kind() {
                Some(kind) => self.empty_for(b, (form, kind), room),
                None => {
                    let room = self.room_says(b, room);
                    let block = self.helper(b, HLP_NEW_LIST, self.made_sig, &[room]);
                    (block, b.ins().load(ADDRESS, block, LIST_ITEMS))
                }
            };
            self.gets(
                b,
                d.pc + d.width,
                d.a,
                What::Block(value::LIST, block),
                Kinds::LIST,
            );
            let len = self.int(b, 0);
            if form == Form::Values {
                self.is_one_of_values(block);
            }
            self.picture.lists.push(List {
                block,
                form,
                items,
                len,
            });
            self.made.insert(block);
            return Ok(());
        }
        // A map that is written with no field mostly gets some, and has room for a few of
        // them, as the runtime's own has.
        let (by, tag, kind, room) = match (d.op, d.b_u as usize) {
            (Op::NEWMAP, 0) => {
                let room = self.fields_to_come(d, &[]).max(cigscript::shape::FIRST);
                (HLP_NEW_MAP, value::MAP, Kinds::MAP, room)
            }
            (Op::NEWMAP, room) => (HLP_NEW_MAP, value::MAP, Kinds::MAP, room),
            (_, room) => (HLP_NEW_LIST, value::LIST, Kinds::LIST, room),
        };
        let given = b.ins().iconst(types::I32, room as i64);
        let block = self.helper(b, by, self.made_sig, &[given]);
        self.gets(b, d.pc + d.width, d.a, What::Block(tag, block), kind);
        if tag == value::LIST {
            self.knows_the_list(b, block, &[], Room::Of(room));
        } else {
            let first = b.ins().iadd_imm_s(block, i64::from(VALUES));
            let word = self.word_of(b, block);
            let keys = self.all_keys(&[], room, self.g.at(d.pc).within);
            self.picture.maps.push(Map {
                block,
                first,
                word,
                like: None,
                keys: Some(keys),
            });
            self.made.insert(block);
            self.audit_filled(b, (tag, block), 0, first);
        }
        Ok(())
    }

    /// How many fields the map that `d` makes with these names gets before the next jump, as
    /// far as they are written through a register that has it, and soon ([`SOON`]).
    fn fields_to_come(&self, d: &DecodedInstr, has: &[u32]) -> usize {
        let (mut has_it, mut names) = (BTreeSet::from([d.a]), BTreeSet::new());
        let mut at = d.pc + d.width;
        for _ in 0..SOON {
            let Some(d) = self.g.code.get(at as usize).copied().flatten() else {
                break;
            };
            let is_over = has_it.is_empty() || names.len() == MOST;
            let is_head = self.loops.iter().any(|(head, _)| *head == at);
            let next = d.pc + d.width;
            if is_over || is_head || flow::successors(&d, &[]) != [next] {
                break;
            }
            if d.op == Op::SETFIELD && has_it.contains(&d.a) && !has.contains(&self.name(d.b_u)) {
                names.insert(self.name(d.b_u));
            }
            let is_another = d.op == Op::MOV && has_it.contains(&d.b_u);
            for (r, _) in typed::writes(&d).regs {
                has_it.remove(&r);
            }
            if is_another {
                has_it.insert(d.a);
            }
            at = next;
        }
        names.len()
    }

    /// What each of these operands is, looked at where nobody has.
    fn all_of(&mut self, b: &mut Builder, of: &[Operand]) -> Made<Vec<What>> {
        let of = of.iter().map(|of| match of {
            Operand::Reg(r) => Of::Reg(u32::from(*r)),
            Operand::Const(k) => Of::Const(u32::from(*k)),
        });
        of.map(|of| self.whole_of(b, of)).collect()
    }

    /// The address of a new block, a list's or a map's by `tag`, which the runtime makes with
    /// room for so many, with what these operands are in it, one behind the other. It is held
    /// once, and lies nowhere yet. The instruction goes on at `next`.
    fn filled(
        &mut self,
        b: &mut Builder,
        next: u32,
        (tag, room): (u8, Room),
        (of, parts): (&[Operand], &[What]),
    ) -> Value {
        // An entry of a map is a value, as an item of a list is.
        const _: () = assert!(block::ENTRY == value::SIZE && block::ENTRY_VALUE == 0);
        for (of, what) in of.iter().zip(parts) {
            let r = match of {
                Operand::Reg(r) => Some(u32::from(*r)),
                Operand::Const(_) => None,
            };
            self.holds_too(b, next, r, *what);
        }
        let given = self.room_says(b, room);
        let by = match tag {
            value::MAP => HLP_NEW_MAP,
            _ => HLP_NEW_LIST,
        };
        let block = self.helper(b, by, self.made_sig, &[given]);
        let (items, first) = match room {
            Room::Of(..=block::OWN) => (block, VALUES),
            _ => (b.ins().load(ADDRESS, block, LIST_ITEMS), 0),
        };
        for (n, what) in (0..).zip(parts) {
            self.put(b, *what, items, first + n * value::SIZE as i32);
        }
        // A map says it in four bytes, and what lies behind them is the runtime's.
        if tag == value::MAP {
            let len = b.ins().iconst(types::I32, parts.len() as i64);
            b.ins().store(len, block, MAP_LEN);
        } else {
            let len = self.int(b, parts.len() as i64);
            b.ins().store(len, block, LIST_LEN);
        }
        block
    }

    /// In a build that audits: the block that was made a moment ago, a list's or a map's by
    /// `tag`, has so many items, which lie at `first`, and room for them, one holder, and
    /// nobody reads or changes it.
    fn audit_filled(&mut self, b: &mut Builder, (tag, block): (u8, Value), n: usize, first: Value) {
        if !self.g.audits {
            return;
        }
        let word = |b: &mut Builder, at: i32| b.ins().load(types::I64, block, at);
        let is_map = tag == value::MAP;
        let (len, items) = match is_map {
            true => (b.ins().uload32(block, MAP_LEN), word(b, MAP_ITEMS)),
            false => (word(b, LIST_LEN), word(b, LIST_ITEMS)),
        };
        let (holders, busy) = (word(b, COUNT), b.ins().load(types::I32, block, BUSY));
        let mut wrong = vec![
            b.ins().icmp_imm_s(IntCC::NotEqual, len, n as i64),
            b.ins().icmp(IntCC::NotEqual, items, first),
            b.ins().icmp_imm_s(IntCC::NotEqual, holders, 1),
            b.ins().icmp_imm_s(IntCC::NotEqual, busy, 0),
        ];
        // How much room a map has is the runtime's own. It has a shape and its values behind
        // its head, and says so.
        if is_map {
            let said = self.word_of(b, block);
            let shape = self.bare_shape(b, said);
            let shape = b.ins().ireduce(types::I32, shape);
            wrong.push(b.ins().icmp(IntCC::NotEqual, said, shape));
        } else {
            let room = b.ins().uload32(block, LIST_ROOM);
            wrong.push(b.ins().icmp_imm_s(IntCC::UnsignedLessThan, room, n as i64));
        }
        for wrong in wrong {
            self.is_so(b, wrong);
        }
    }
}
