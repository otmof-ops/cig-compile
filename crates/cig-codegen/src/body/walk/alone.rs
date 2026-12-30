// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Builtins and methods that are given their arguments and nothing else, called with no frame
//! ([`cig_native::Helpers::builtin`]).

use super::*;
use crate::alone;
use cig_native::layout::{BUILTIN_COUNT, BUILTIN_TAKES, RAISED};

impl Walk<'_> {
    /// The runtime does `d`: with no frame where that is a builtin which needs none, and else
    /// where the frame stands.
    pub(super) fn asks(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        match self.asks_alone(b, d)? {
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
    /// done, and the code goes on aside, where the runtime runs the instruction as it runs any
    /// other.
    ///
    /// **One that changes** the list or the map that it's called on may let go of what lies in
    /// there. So whoever was lent something from inside of a list or a map holds it first, the
    /// arguments too, and behind it nobody knows anything of either.
    ///
    /// False with nothing made where that isn't the way: for a kind that has no such method, and
    /// in the second version where nobody knows of what kind it is, since no way leads aside from
    /// there.
    fn asks_alone(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<bool> {
        let Some(asks) = alone::call_of(self.g.f, d) else {
            return Ok(false);
        };
        let (pc, next) = (d.pc, d.pc + d.width);
        // What a window has of a call in place around it, the runtime reads where that lies.
        let is_a_window = matches!(d.op, Op::CALLB | Op::CALLM);
        if is_a_window && self.g.one.is_some_and(|one| !one.read(pc).is_empty()) {
            return Ok(false);
        }
        let of = |arg: &Operand| match arg {
            Operand::Reg(r) => Of::Reg(u32::from(*r)),
            Operand::Const(k) => Of::Const(u32::from(*k)),
        };
        let on = match asks.args.first() {
            Some(first) if asks.is_method => self.tag_of_operand(of(first))?,
            _ => None,
        };
        let may = match (asks.is_method, on) {
            (false, _) => true,
            (true, Some(tag)) => asks.is_there(tag) && !(self.is_aside && tag == value::MAP),
            (true, None) => !self.is_aside,
        };
        if !may {
            return Ok(false);
        }
        self.audit(b, pc);
        let changes = asks.changes(on);
        if changes {
            let given = asks.args.iter().filter_map(|arg| arg.reg());
            self.hold_what_may_go(b, (pc, next), given);
        }
        let mut given = Vec::with_capacity(asks.args.len());
        for arg in &asks.args {
            given.push(self.whole_of(b, of(arg))?);
        }
        // The tags that are known are in the code.
        let mut tags = (given.len() as u32) << BUILTIN_COUNT;
        let mut asked: Option<Value> = None;
        let mut words = [self.int(b, 0); BUILTIN_TAKES];
        for ((n, what), word) in (0u32..).zip(&given).zip(&mut words) {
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
        let which = b.ins().iconst(types::I32, i64::from(asks.number() as i32));
        let [x, y, z] = words;
        let args = [which, tags, x, y, z];
        let (gave, word) = self.helper_of_two(b, HLP_BUILTIN, self.builtin_sig, &args);

        // One comparison says that it gave something, and of the kind that is expected.
        let likely = self.g.leaves(pc);
        let expected = tag_of(likely).filter(|_| !self.is_aside);
        let fine = match expected {
            Some(tag) => b.ins().icmp_imm_s(IntCC::Equal, gave, i64::from(tag)),
            None => b
                .ins()
                .icmp_imm_s(IntCC::UnsignedLessThan, gave, RAISED as i64),
        };
        let [on, not, raised, other] = [(); 4].map(|()| b.create_block());
        for block in [not, raised, other] {
            b.set_cold_block(block);
        }
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(fine, on, not);
        let was = self.picture.clone();
        b.switch_to_block(not);
        let is = b.ins().icmp_imm_s(IntCC::Equal, gave, RAISED as i64);
        b.ins().brif(is, raised, other);

        b.switch_to_block(raised);
        self.whole(b, pc);
        let own = self.says_where(b, pc);
        let bits = b.ins().iconst(types::I64, Stop::Raised(own).bits() as i64);
        self.stops_there(b, pc, &[], bits);

        b.switch_to_block(other);
        self.picture = was.clone();
        if expected.is_some() {
            let [another, nothing] = [(); 2].map(|()| b.create_block());
            b.set_cold_block(another);
            b.set_cold_block(nothing);
            let is = b
                .ins()
                .icmp_imm_s(IntCC::UnsignedLessThan, gave, RAISED as i64);
            b.ins().brif(is, another, nothing);
            b.switch_to_block(another);
            if changes {
                self.picture.forget(|_| false);
            }
            let tag = b.ins().ireduce(types::I8, gave);
            self.gets(b, next, d.a, What::Any(tag, word), Kinds::ANY);
            self.goes_aside(b, next);
            b.switch_to_block(nothing);
            self.picture = was.clone();
        }
        if self.is_aside {
            // Of a text, a list or a function nothing comes here.
            let yes = b.ins().iconst(types::I8, 1);
            self.hand_over_if(b, yes, pc);
            Self::ends(b, self.g.at(pc).pc);
        } else {
            self.goes_aside(b, pc);
        }

        b.switch_to_block(on);
        self.picture = was;
        if changes {
            self.picture.forget(|_| false);
        }
        let what = match expected {
            Some(tag) => What::of(tag, narrowed(b, tag, word)),
            None => What::Any(b.ins().ireduce(types::I8, gave), word),
        };
        match what.may_own() {
            true => self.gets(b, next, d.a, what, likely),
            false => self.set(b, next, d.a, what, likely),
        }
        // What it gives is mostly new, and goes in the loop's next turn.
        if let Some(at) = what.at() {
            self.made.insert(at);
        }
        Ok(true)
    }

    /// The tag that an operand is known to have.
    fn tag_of_operand(&self, of: Of) -> Made<Option<u8>> {
        Ok(match of {
            Of::Reg(r) => self.what(r)?.tag(),
            Of::Const(k) => match self.g.f.constants.get(k as usize) {
                Some(k) => Some(crate::names::tag_of_constant(k)),
                None => return Err("a constant that there is none of".to_string()),
            },
        })
    }
}
