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

/// A literal with more values than this is the runtime's to make: a map with a shape has
/// no more keys.
const MOST: usize = 32;

/// A map that is made with room for more keys than that is a table, whose block has no
/// items to be filled.
const _: () = assert!(MOST <= cigscript::shape::RECORD);

impl Walk<'_> {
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
        if pairs.is_empty() || pairs.len() > MOST || names.len() != pairs.len() {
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
        let laid = (block::ENTRY_VALUE as i32, block::ENTRY as i32);
        let block = self.filled(b, next, HLP_NEW_MAP, laid, (&of, &parts));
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
        // Where there are too many shapes for this map to have any, nobody says where its
        // values lie. It is so with each one that the literal makes, so the body is left
        // behind it, as where a guess failed.
        let has = b.ins().uload32(block, SHAPE);
        let none = b.ins().icmp_imm_s(IntCC::Equal, has, 0);
        self.leave_if(b, none, next, true);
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
        let items = b.ins().load(ADDRESS, block, ITEMS);
        let first = b.ins().iadd_imm_s(items, block::ENTRY_VALUE as i64);
        let shape = b.ins().uload32(block, SHAPE);
        let map = Map {
            block,
            first,
            shape,
            like: Some((self.g.function_at(pc), self.g.at(pc).pc)),
        };
        self.picture.maps.push(map);
        self.made.insert(block);
        self.audit_filled(b, block, parts.len());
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
        let parts = self.all_of(b, values)?;
        let (next, laid) = (d.pc + d.width, (0, value::SIZE as i32));
        let block = self.filled(b, next, HLP_NEW_LIST, laid, (values, &parts));
        self.gets(b, next, d.a, What::Block(value::LIST, block), Kinds::LIST);
        self.knows_the_list(b, block, &parts);
        Ok(())
    }

    /// The list at `block` was made a moment ago, and these are its items.
    fn knows_the_list(&mut self, b: &mut Builder, block: Value, parts: &[What]) {
        let items = b.ins().load(ADDRESS, block, ITEMS);
        let len = self.int(b, parts.len() as i64);
        self.picture.lists.push(List { block, items, len });
        self.made.insert(block);
        self.audit_filled(b, block, parts.len());
        for (at, what) in (0..).step_by(value::SIZE).zip(parts) {
            let at = b.ins().iadd_imm_s(items, at);
            self.audit_holds(b, at, Holds::This(*what));
        }
    }

    /// `newlist A, n` and `newmap A, n`: one with nothing in it, and room for the `n`
    /// that come next.
    pub(super) fn new_one(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        // A map that is to have more than a record has is made another way.
        if d.b_u as usize > MOST {
            return self.by_the_runtime(b, d);
        }
        let (by, tag, kind) = match d.op {
            Op::NEWMAP => (HLP_NEW_MAP, value::MAP, Kinds::MAP),
            _ => (HLP_NEW_LIST, value::LIST, Kinds::LIST),
        };
        let room = b.ins().iconst(types::I32, i64::from(d.b_u));
        let block = self.helper(b, by, self.made_sig, &[room]);
        self.gets(b, d.pc + d.width, d.a, What::Block(tag, block), kind);
        if tag == value::LIST {
            self.knows_the_list(b, block, &[]);
        } else {
            let items = b.ins().load(ADDRESS, block, ITEMS);
            let first = b.ins().iadd_imm_s(items, block::ENTRY_VALUE as i64);
            let shape = b.ins().uload32(block, SHAPE);
            self.picture.maps.push(Map {
                block,
                first,
                shape,
                like: None,
            });
            self.made.insert(block);
            self.audit_filled(b, block, 0);
        }
        Ok(())
    }

    /// What each of these operands is, looked at where nobody has.
    fn all_of(&mut self, b: &mut Builder, of: &[Operand]) -> Made<Vec<What>> {
        let of = of.iter().map(|of| match of {
            Operand::Reg(r) => Of::Reg(u32::from(*r)),
            Operand::Const(k) => Of::Const(u32::from(*k)),
        });
        of.map(|of| self.whole_of(b, of)).collect()
    }

    /// The address of a new block, which the function of the runtime's at `by` makes, with
    /// what these operands are in it: the first so many bytes behind where its items begin,
    /// and each so many behind the one before. It is held once, and lies nowhere yet. The
    /// instruction goes on at `next`.
    fn filled(
        &mut self,
        b: &mut Builder,
        next: u32,
        by: i32,
        (first, step): (i32, i32),
        (of, parts): (&[Operand], &[What]),
    ) -> Value {
        for (of, what) in of.iter().zip(parts) {
            let r = match of {
                Operand::Reg(r) => Some(u32::from(*r)),
                Operand::Const(_) => None,
            };
            self.holds_too(b, next, r, *what);
        }
        let room = b.ins().iconst(types::I32, parts.len() as i64);
        let block = self.helper(b, by, self.made_sig, &[room]);
        let items = b.ins().load(ADDRESS, block, ITEMS);
        for (n, what) in (0..).zip(parts) {
            self.put(b, *what, items, first + n * step);
        }
        let len = self.int(b, parts.len() as i64);
        b.ins().store(len, block, LEN);
        block
    }

    /// In a build that audits: the block that was made a moment ago has so many items and
    /// room for them, one holder, and nobody reads or changes it.
    fn audit_filled(&mut self, b: &mut Builder, block: Value, n: usize) {
        if !self.g.audits {
            return;
        }
        let word = |b: &mut Builder, at: i32| b.ins().load(types::I64, block, at);
        let n = n as i64;
        let (len, room) = (word(b, LEN), word(b, ROOM));
        let (holders, busy) = (word(b, COUNT), word(b, BUSY));
        let wrong = [
            b.ins().icmp_imm_s(IntCC::NotEqual, len, n),
            b.ins().icmp_imm_s(IntCC::UnsignedLessThan, room, n),
            b.ins().icmp_imm_s(IntCC::NotEqual, holders, 1),
            b.ins().icmp_imm_s(IntCC::NotEqual, busy, 0),
        ];
        for wrong in wrong {
            self.is_so(b, wrong);
        }
    }
}
