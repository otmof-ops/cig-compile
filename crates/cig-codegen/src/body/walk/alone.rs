// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Builtins and methods that are given their arguments and nothing else, called with no frame,
//! and texts put together from parts ([`cig_native::Helpers::builtin`]).

use super::*;
use crate::alone;
use cig_native::layout::{BUILTIN_COUNT, BUILTIN_TAKES, RAISED};

impl Walk<'_> {
    /// The runtime does `d`: with no frame where that is a builtin which needs none, and else
    /// where the frame stands.
    pub(super) fn asks(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        match self.method_by_key(b, d)? || self.looks_into(b, d)? || self.asks_alone(b, d)? {
            true => Ok(()),
            false => self.by_the_runtime(b, d),
        }
    }

    /// `d` calls a builtin or a method that looks at nothing but its arguments: it gets them as
    /// this body has them, lent, and what it gives comes back in two registers of the machine's.
    /// Nothing is written to the frame for it, nothing is counted, and all that is known stays
    /// known.
    ///
    /// **An error** is with the runtime by then. The body returns with the frame as the bytecode
    /// has it at `d`, and by the pc the runtime says where that was.
    ///
    /// **A method** is found by what it's called on, which the runtime looks at. A map may have a
    /// function of its own under the name, and a number has no method at all. Then nothing was
    /// done, and the body returns as well: the bytecode does it. Where the program puts a function
    /// under that name in some map, the runtime does the instruction from the start.
    ///
    /// So a call has one way out, and nothing behind it is made twice. That's why nobody holds the
    /// result to the kind that is expected here either: whoever reads it does.
    ///
    /// **One that changes** the list or the map that it's called on may let go of what lies in
    /// there. So whoever was lent something from inside of a list or a map holds it first, the
    /// arguments too, and behind it nobody knows anything of either.
    ///
    /// False with nothing made where that isn't the way: for a kind that has no such method, and
    /// for a map that may have its own.
    fn asks_alone(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<bool> {
        let is_no_text = |r: u32| {
            let what = self.picture.regs[r as usize].what;
            what.tag().is_some_and(|tag| tag != value::STR) || self.picture.is_a_number(what)
        };
        let Some(asks) = alone::call_where(self.g.f, d, is_no_text) else {
            return Ok(false);
        };
        let (pc, next) = (d.pc, d.pc + d.width);
        let Some(number) = self.known_by(d, &asks) else {
            return Ok(false);
        };
        let of = |arg: &Operand| match arg {
            Operand::Reg(r) => Of::Reg(u32::from(*r)),
            Operand::Const(k) => Of::Const(u32::from(*k)),
        };
        let on = match asks.args.first() {
            Some(first) if asks.is_method => self.tag_of_operand(of(first))?,
            _ => None,
        };
        let name = self.g.reach.name(self.named(d.b_u));
        let has_none = !name.may_be(Kinds::FUNCTION);
        let may = match (asks.is_method, on) {
            (false, _) => true,
            (true, Some(tag)) => asks.is_there(tag) && (tag != value::MAP || has_none),
            (true, None) => has_none,
        };
        if !may {
            return Ok(false);
        }
        self.audit(b, pc);
        let changes = asks.changes(on);
        if changes {
            let given = asks.args.iter().filter_map(|arg| arg.reg());
            self.hold_what_may_go(b, (pc, next), given.clone());
            for r in given {
                self.says_where_it_leads(b, r);
            }
        }
        let what = self.given_alone(b, d, &asks, number)?;
        if changes {
            self.picture.forget(|_| false);
        }
        let likely = self.g.leaves(pc);
        self.gets(b, next, d.a, what, likely);
        // What it gives is mostly new, and goes in the loop's next turn.
        if let Some(at) = what.at() {
            self.made.insert(at);
        }
        Ok(true)
    }

    /// What the runtime knows the builtin by that `d` asks for, if it has a number for it.
    pub(super) fn known_by(&self, d: &DecodedInstr, asks: &alone::Asks) -> Option<u32> {
        asks.number(|list| self.list_of(d.pc, list))
    }

    /// The function that the list `list` of the instruction at `pc` is of, and its number there.
    pub(super) fn list_of(&self, pc: u32, list: u32) -> (u32, u32) {
        let own = self.g.one.map_or(list, |one| one.own_list(pc, list));
        (self.g.function_at(pc), own)
    }

    /// What the runtime's builtin `number` gives for the arguments of `d`, which `asks` has.
    /// It is counted for whoever takes it. Where it was an error, or nothing was done, the
    /// body has left.
    pub(super) fn given_alone(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        asks: &alone::Asks,
        number: u32,
    ) -> Made<What> {
        let pc = d.pc;
        let of = |arg: &Operand| match arg {
            Operand::Reg(r) => Of::Reg(u32::from(*r)),
            Operand::Const(k) => Of::Const(u32::from(*k)),
        };
        let mut given = Vec::with_capacity(asks.args.len());
        for arg in &asks.args {
            given.push(self.whole_of(b, of(arg))?);
        }
        let (gave, word) = self.called_alone(b, pc, number, &given);
        Ok(match asks.is_a_text() {
            true => What::Block(value::STR, word),
            false => What::Any(b.ins().ireduce(types::I8, gave), word),
        })
    }

    /// The runtime's builtin `number` is called with these values: the tag and the word of what
    /// it gives. The body has left at `pc` where it was an error, or nothing was done.
    pub(super) fn called_alone(
        &mut self,
        b: &mut Builder,
        pc: u32,
        number: u32,
        given: &[What],
    ) -> (Value, Value) {
        // The tags that are known are in the code.
        let mut tags = (given.len() as u32) << BUILTIN_COUNT;
        let mut asked: Option<Value> = None;
        let mut words = [self.int(b, 0); BUILTIN_TAKES];
        for ((n, what), word) in (0u32..).zip(given).zip(&mut words) {
            let (tag, bits) = self.parts(b, *what);
            *word = bits;
            if let Some(tag) = what.tag() {
                tags |= u32::from(tag) << (8 * n);
                continue;
            }
            let tag = b.ins().uextend(types::I64, tag);
            let tag = match n {
                0 => tag,
                n => b.ins().imul_imm_s(tag, 1 << (8 * n)),
            };
            asked = Some(match asked {
                None => tag,
                Some(so_far) => b.ins().bor(so_far, tag),
            });
        }
        let known = b.ins().iconst(types::I64, i64::from(tags));
        let tags = match asked {
            None => known,
            Some(asked) => b.ins().bor(known, asked),
        };
        let tags = b.ins().ireduce(types::I32, tags);
        let which = b.ins().iconst(types::I32, i64::from(number as i32));
        let [x, y, z] = words;
        let args = [which, tags, x, y, z];
        let (gave, word) = self.helper_of_two(b, HLP_BUILTIN, self.builtin_sig, &args);

        let (on, not) = (b.create_block(), b.create_block());
        b.set_cold_block(not);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        let raised = RAISED as i64;
        let fine = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, gave, raised);
        b.ins().brif(fine, on, not);
        let was = self.picture.clone();
        b.switch_to_block(not);
        self.whole(b, pc);
        let own = self.says_where(b, pc);
        let is = b.ins().icmp_imm_s(IntCC::Equal, gave, raised);
        let error = b.ins().iconst(types::I64, Stop::Raised(own).bits() as i64);
        let here = b.ins().iconst(types::I64, Stop::At(own).bits() as i64);
        let bits = b.ins().select(is, error, here);
        let nothing = b.ins().iconst(types::I32, 0);
        let guess = b.ins().iconst(types::I32, LEFT_ON_A_GUESS);
        let flag = b.ins().select(is, nothing, guess);
        self.says(b, flag);
        self.stops_there(b, pc, &[], bits);

        b.switch_to_block(on);
        self.picture = was;
        (gave, word)
    }

    /// The tag that an operand is known to have.
    pub(super) fn tag_of_operand(&self, of: Of) -> Made<Option<u8>> {
        Ok(match of {
            Of::Reg(r) => self.what(r)?.tag(),
            Of::Const(k) => match self.g.f.constants.get(k as usize) {
                Some(k) => Some(crate::names::tag_of_constant(k)),
                None => return Err("a constant that there is none of".to_string()),
            },
        })
    }
}
