// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What machine code does with the block a value points to
//! ([`cig_native::block`], decision 0025): it finds a list's items and a
//! map's values, counts the holders of any block, and lets go of one that
//! somebody else still holds.
//!
//! **The last holder is the runtime's.** Taking it away frees the block and
//! what is in it, which may run deep. So wherever a count is taken down there
//! is a way out for the count of one, with nothing changed.
//!
//! **One line, and ways aside.** The back end keeps values in machine
//! registers over a place where ways meet when one of them is warm and the
//! others are cold: a cold one puts everything back where the warm one has
//! it. Two warm ways that meet put it all in the machine's frame. So a
//! question here has the code that goes on in one line, and what is done for
//! a value that owns memory on a way aside, whichever of the two is met more
//! often. None of these ways calls anything, so nothing has to be put back.

use cig_native::block;

use super::*;

/// The words of a block, for the generator's instructions.
const COUNT: i32 = block::COUNT as i32;
const BUSY: i32 = block::BUSY as i32;
const LIST_ITEMS: i32 = block::LIST_ITEMS as i32;
const LIST_LEN: i32 = block::LIST_LEN as i32;
const LIST_ROOM: i32 = block::LIST_ROOM as i32;
const SHAPE: i32 = block::SHAPE as i32;
const SHAPE_BITS: i64 = block::SHAPE_BITS as i64;
const MAP_ITEMS: i32 = block::MAP_ITEMS as i32;
const MAP_LEN: i32 = block::MAP_LEN as i32;

impl Emit<'_> {
    /// Whether a value of `tag` owns memory.
    pub(super) fn owns(&self, b: &mut Builder, tag: Value) -> Value {
        let first = i64::from(value::OWNS);
        b.ins()
            .icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, tag, first)
    }

    /// The code goes on in a block of its own when `yes`, and in `no`
    /// otherwise. On a way aside that block is aside as well.
    pub(super) fn only_if(&mut self, b: &mut Builder, yes: Value, no: Block) {
        let on = b.create_block();
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(yes, on, no);
        b.switch_to_block(on);
    }

    /// The list or the map (`is`) whose block is at `at`: where its first
    /// value lies, and how many it has or its shape. To `fb` when somebody
    /// reads or changes it just now, and for a map that has no shape.
    ///
    /// A map with a shape and no entry gives an address where nothing lies.
    /// Nobody looks there: a site has a shape once it found its field in a
    /// map of it.
    pub(super) fn view_at(
        &mut self,
        b: &mut Builder,
        at: Value,
        is: Is,
        fb: Block,
    ) -> (Value, Value) {
        let busy = b.ins().load(types::I32, at, BUSY);
        let quiet = b.ins().icmp_imm_s(IntCC::Equal, busy, 0);
        self.only_if(b, quiet, fb);
        match is {
            Is::List => {
                let items = b.ins().load(ADDRESS, at, LIST_ITEMS);
                (items, b.ins().load(types::I64, at, LIST_LEN))
            }
            Is::Map => {
                let items = b.ins().load(ADDRESS, at, MAP_ITEMS);
                // The values are found by their address, wherever they lie. So of the word
                // only the shape is of use here.
                let word = b.ins().uload32(at, SHAPE);
                let bits = b.ins().iconst(types::I64, SHAPE_BITS);
                let shape = b.ins().band(word, bits);
                let some = b.ins().icmp_imm_s(IntCC::NotEqual, shape, 0);
                self.only_if(b, some, fb);
                let first = b.ins().iadd_imm_s(items, block::ENTRY_VALUE as i64);
                (first, shape)
            }
        }
    }

    /// The map whose block is at `at` has no entry.
    pub(super) fn has_no_entry(&self, b: &mut Builder, at: Value) -> Value {
        let entries = b.ins().uload32(at, MAP_LEN);
        b.ins().icmp_imm_s(IntCC::Equal, entries, 0)
    }

    /// One holder more of the block at `at`.
    pub(super) fn share(&mut self, b: &mut Builder, at: Value) {
        let holders = b.ins().load(types::I64, at, COUNT);
        let more = b.ins().iadd_imm_s(holders, 1);
        b.ins().store(more, at, COUNT);
    }

    /// One holder more of what a value of `tag` and `bits` points to, when it
    /// points to something.
    pub(super) fn share_any(&mut self, b: &mut Builder, tag: Value, bits: Value) {
        let owns = self.owns(b, tag);
        let (aside, on) = (b.create_block(), b.create_block());
        b.set_cold_block(aside);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(owns, aside, on);
        b.switch_to_block(aside);
        self.share(b, bits);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
    }

    /// One holder less of the block at `at`, in the block being filled, which
    /// is a way aside. Where it is the last one it goes to `last`, with
    /// nothing changed.
    pub(super) fn unshare(&mut self, b: &mut Builder, at: Value, last: Block) {
        let holders = b.ins().load(types::I64, at, COUNT);
        let others = b.ins().icmp_imm_s(IntCC::NotEqual, holders, 1);
        self.only_if(b, others, last);
        let less = b.ins().iadd_imm_s(holders, -1);
        b.ins().store(less, at, COUNT);
    }

    /// Whether the instruction at `pc` may put a value that owns memory where
    /// it stores one, or take one from there, by itself.
    ///
    /// Not into a captured variable: the runtime remembers one that gets its
    /// first list, map or function, which may lead back to it (cig-script's
    /// decision 0027).
    pub(super) fn may_replace(&self, pc: u32) -> bool {
        let into_a_variable = self.code.get(pc as usize).and_then(Option::as_ref);
        !into_a_variable.is_some_and(|d| d.op == Op::SETUP)
    }

    /// `len(x)` and `x.len()`: how many items a list has, and how many
    /// characters a text whose block says that each of them is one byte. The
    /// runtime is asked for the length of any other value, and has the error
    /// where one has none. A map may have a function of its own under the name.
    pub(super) fn length(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let of = length_of(self.f, d).ok_or("a length of nothing")?;
        let (runtimes, join) = (b.create_block(), b.create_block());
        b.set_cold_block(runtimes);
        match self.operand(b, pc, of) {
            Opd::Reg(r) => {
                let (list, other, gives) = (b.create_block(), b.create_block(), b.create_block());
                let count = b.declare_var(types::I64);
                let tag = self.tag(b, r);
                let at = self.bits(b, r);
                let is_list = b
                    .ins()
                    .icmp_imm_s(IntCC::Equal, tag, i64::from(value::LIST));
                b.ins().brif(is_list, list, other);

                b.switch_to_block(list);
                let busy = b.ins().load(types::I32, at, BUSY);
                let quiet = b.ins().icmp_imm_s(IntCC::Equal, busy, 0);
                self.only_if(b, quiet, runtimes);
                let items = b.ins().load(types::I64, at, LIST_LEN);
                b.def_var(count, items);
                b.ins().jump(gives, &[]);

                b.switch_to_block(other);
                let is_text = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(value::STR));
                self.only_if(b, is_text, runtimes);
                let said = b.ins().load(types::I64, at, texts::SAID);
                let one_byte = b.ins().iconst(types::I64, texts::ONE_BYTE);
                let is_known = b.ins().band(said, one_byte);
                let is_known = b.ins().icmp_imm_s(IntCC::NotEqual, is_known, 0);
                self.only_if(b, is_known, runtimes);
                let characters = b.ins().ushr_imm_u(said, 1);
                b.def_var(count, characters);
                b.ins().jump(gives, &[]);

                b.switch_to_block(gives);
                let count = b.use_var(count);
                self.put(b, pc, next, d.a, runtimes, Opd::Int(count));
                b.ins().jump(join, &[]);
            }
            // A number has none.
            _ => {
                b.ins().jump(runtimes, &[]);
            }
        }
        b.switch_to_block(runtimes);
        self.fall_back_here(b, d, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// `list.push(value)`, where the list in register `list` has room for one
    /// more: the value of `tag` and `bits` lies behind its last item then. To
    /// `fb` with nothing changed when it has none, or the register holds no
    /// list that can be added to now. The value is not counted: it moves in,
    /// or was shared before.
    pub(super) fn add(
        &mut self,
        b: &mut Builder,
        list: u32,
        (tag, bits): (Value, Option<Value>),
        fb: Block,
    ) {
        let is_list = self.tag_is(b, list, value::LIST);
        self.only_if(b, is_list, fb);
        let at = self.bits(b, list);
        let busy = b.ins().load(types::I32, at, BUSY);
        let quiet = b.ins().icmp_imm_s(IntCC::Equal, busy, 0);
        self.only_if(b, quiet, fb);
        let len = b.ins().load(types::I64, at, LIST_LEN);
        let room = b.ins().load(types::I32, at, LIST_ROOM);
        let short = b.ins().ireduce(types::I32, len);
        let fits = b.ins().icmp(IntCC::UnsignedLessThan, short, room);
        self.only_if(b, fits, fb);
        let items = b.ins().load(ADDRESS, at, LIST_ITEMS);
        let far = b.ins().imul_imm_s(len, value::SIZE as i64);
        let place = b.ins().iadd(items, far);
        b.ins().store(tag, place, value::TAG as i32);
        if let Some(bits) = bits {
            b.ins().store(bits, place, value::PAYLOAD as i32);
        }
        let more = b.ins().iadd_imm_s(len, 1);
        b.ins().store(more, at, LIST_LEN);
    }
}
