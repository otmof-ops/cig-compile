// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What is looked for in a text, where the program says what: `t.replace("&", "&amp;")`,
//! `t.contains(",")`, `t.find("=")`, `t.starts_with("#")` and `t.ends_with("\n")` (decision
//! 0046).
//!
//! **One character** is looked for by the finder behind the body ([`crate::finder`]), and what
//! a text begins or ends with is compared where it lies. The runtime is asked for three things
//! only: to put a text together, where something in it is to be replaced, to say which
//! character it is that was found, where those in front of it may take more than a byte, and
//! to look through a long text.
//!
//! **A `replace` that finds nothing gives the text it was given.** Most are like that: a page
//! asks each name for what has to be escaped, and hardly any has it. The result mostly goes to
//! the register that has the text, and then nothing at all happens to that: no holder is
//! counted, and nothing is written.

use super::*;
use crate::{alone, finder};

/// What is asked.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Looks {
    Replace,
    Contains,
    Find,
    Begins,
    Ends,
}

impl Looks {
    fn named(name: &str) -> Option<Looks> {
        Some(match name {
            "replace" => Looks::Replace,
            "contains" => Looks::Contains,
            "find" => Looks::Find,
            "starts_with" => Looks::Begins,
            "ends_with" => Looks::Ends,
            _ => return None,
        })
    }

    /// Whether `what` is looked for by the code itself.
    fn is_for(self, what: &str) -> bool {
        match self {
            Looks::Replace | Looks::Contains | Looks::Find => what.len() == 1,
            Looks::Begins => !what.is_empty() && texts::is_in_the_code(what),
            Looks::Ends => texts::is_read_from_the_end(what),
        }
    }

    /// Whether nothing but a text has such a method.
    fn is_a_texts_alone(self) -> bool {
        matches!(self, Looks::Replace | Looks::Begins | Looks::Ends)
    }
}

impl<'a> Walk<'a> {
    /// The text that an operand is, if it is one of the program's.
    fn said_in_the_program(&self, of: Of) -> Made<Option<&'a str>> {
        let k = match of {
            Of::Const(k) => Some(k),
            Of::Reg(r) => match self.what(r)? {
                What::Block(value::STR, at) => self.texts.get(&at.index()).copied(),
                _ => None,
            },
        };
        Ok(texts::known_text(self.g.f, k))
    }
}

impl Walk<'_> {
    /// `d`, if it is such a method and the program says what is looked for. What it's called on
    /// needn't be known for a text. It's enough that it's expected to be one, or that nothing
    /// else has a method of that name: the body leaves if it's none.
    ///
    /// False with nothing made for any other call, and in a block that seldom runs: there the
    /// runtime does it all, which is less code.
    pub(super) fn looks_into(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<bool> {
        if !matches!(d.op, Op::CALLM | Op::CALLM_L) || b.is_cold() {
            return Ok(false);
        }
        let name = self.named(d.b_u);
        let (Some(looks), Some(asks)) = (Looks::named(name), alone::call_of(self.g.f, d)) else {
            return Ok(false);
        };
        let has_its_own = self.g.reach.name(name).may_be(Kinds::FUNCTION);
        let of = |arg: &Operand| match arg {
            Operand::Reg(r) => Of::Reg(u32::from(*r)),
            Operand::Const(k) => Of::Const(u32::from(*k)),
        };
        let args: Vec<Of> = asks.args.iter().map(of).collect();
        let (text, what, with) = match (looks, &args[..]) {
            (Looks::Replace, [text, what, with]) => (*text, *what, Some(*with)),
            (Looks::Replace, _) => return Ok(false),
            (_, [text, what]) => (*text, *what, None),
            _ => return Ok(false),
        };
        let Some(what) = self.said_in_the_program(what)? else {
            return Ok(false);
        };
        // What is no text there is an error, found or not.
        let is_a_text = |of: Of| -> Made<bool> { Ok(self.tag_of_operand(of)? == Some(value::STR)) };
        if !looks.is_for(what) || !with.map_or(Ok(true), is_a_text)? {
            return Ok(false);
        }
        let is_one = match (self.tag_of_operand(text)?, text) {
            (Some(tag), _) => tag == value::STR,
            (None, Of::Const(_)) => false,
            (None, Of::Reg(r)) => {
                let likely = self.picture.regs[r as usize].likely;
                let is_likely = tag_but_null(likely) == Some(value::STR);
                let may_be = looks.is_a_texts_alone() && likely.may_be(Kinds::TEXT);
                !has_its_own && (is_likely || may_be)
            }
        };
        let Some(number) = self.known_by(d, &asks).filter(|_| is_one) else {
            return Ok(false);
        };
        let (pc, next) = (d.pc, d.pc + d.width);
        self.audit(b, pc);
        let at = self.one_of(b, pc, text, value::STR)?;
        let byte = what.as_bytes()[0];
        match looks {
            Looks::Replace => self.is_replaced(b, d, (&asks, number), (text, at), byte)?,
            Looks::Contains | Looks::Find => {
                self.says_where_it_is(b, d, (&asks, number), at, looks, byte)?;
            }
            Looks::Begins => {
                let holds = b.declare_var(types::I8);
                let no = b.ins().iconst(types::I8, 0);
                b.def_var(holds, no);
                let on = b.create_block();
                let is = texts::begins_with(b, at, what, on);
                b.def_var(holds, is);
                b.ins().jump(on, &[]);
                b.switch_to_block(on);
                self.read_anew(b);
                let is = b.use_var(holds);
                self.set(b, next, d.a, What::Bool(is), Kinds::BOOL);
            }
            Looks::Ends => {
                let is = texts::ends_with(b, at, what);
                self.set(b, next, d.a, What::Bool(is), Kinds::BOOL);
            }
        }
        Ok(true)
    }

    /// How many bytes of the text at `at` are in front of the first that is `byte`, or what
    /// [`finder`] says where it found none.
    fn finds(&mut self, b: &mut Builder, at: Value, byte: u8) -> Value {
        let byte = b.ins().iconst(types::I64, i64::from(byte));
        b.ins().call(self.finder, &[at, byte])[0]
    }

    /// `text.replace(what, with)`, of the text at `at` and a character that is `byte`.
    ///
    /// Where the result goes to the register that has the text, that one's place has it before
    /// anybody looks: so it does if nothing is found, and the runtime's text takes its place if
    /// something is. Of one `replace` behind another each has a register of its own, and the
    /// last one's is read by nobody then: its place gives the holder that it was.
    ///
    /// Anywhere else one holder more is counted for the text, or the runtime's is new.
    fn is_replaced(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (asks, number): (&alone::Asks, u32),
        (text, at): (Of, Value),
        byte: u8,
    ) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let likely = self.g.leaves(pc);
        let stays = text == Of::Reg(d.a);
        if stays {
            let reg = self.picture.regs[d.a as usize];
            if let (By::Place(from), false, false) = (reg.by, reg.stored, reg.counted) {
                self.holds_too(b, pc, Some(from), reg.what);
                self.picture.regs[d.a as usize].counted = true;
            }
            self.store(b, pc, d.a);
            // Whoever is lent it from there has it for itself, whether it goes or not.
            self.hold_what_is_lent(b, (pc, next), By::Place(d.a), None);
        }
        let place = self.finds(b, at, byte);
        let gives = b.declare_var(ADDRESS);
        b.def_var(gives, at);
        let [some, none, on] = [(); 3].map(|()| b.create_block());
        let is = b.ins().icmp_imm_s(IntCC::Equal, place, finder::NOWHERE);
        b.ins().brif(is, none, some);

        b.switch_to_block(some);
        let was = self.picture.clone();
        let made = match self.given_alone(b, d, asks, number)? {
            What::Any(tag, made) if self.g.audits => {
                let other = b
                    .ins()
                    .icmp_imm_s(IntCC::NotEqual, tag, i64::from(value::STR));
                self.is_so(b, other);
                made
            }
            What::Any(_, made) | What::Block(_, made) => made,
            _ => return Err("a text that owns nothing".to_string()),
        };
        b.def_var(gives, made);
        if stays {
            self.gets(b, next, d.a, What::Block(value::STR, made), likely);
        }
        let its = self.picture.regs[d.a as usize];
        b.ins().jump(on, &[]);

        b.switch_to_block(none);
        self.picture = was;
        if !stays {
            one_more(b, at);
        }
        b.ins().jump(on, &[]);

        b.switch_to_block(on);
        self.read_anew(b);
        let what = What::Block(value::STR, b.use_var(gives));
        match stays {
            true => {
                self.has_another(d.a);
                self.picture.regs[d.a as usize] = Reg { what, ..its };
            }
            false => self.gets(b, next, d.a, what, likely),
        }
        Ok(())
    }

    /// `text.contains(what)` and `text.find(what)`, of the text at `at` and a character that is
    /// `byte`.
    ///
    /// Its place is how many characters are in front of it. That is how many bytes, in a text
    /// of which each is known to be one, and in front of the first there are none. Any other
    /// the runtime counts, and it looks through what is too long for the finder.
    fn says_where_it_is(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (asks, number): (&alone::Asks, u32),
        at: Value,
        looks: Looks,
        byte: u8,
    ) -> Made<()> {
        let place = self.finds(b, at, byte);
        let (ty, is) = match looks {
            Looks::Contains => (types::I8, value::BOOL),
            _ => (types::I64, value::INT),
        };
        let (gives, fine) = match looks {
            Looks::Contains => {
                let has = b
                    .ins()
                    .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, place, 0);
                let fine = b.ins().icmp_imm_s(IntCC::NotEqual, place, finder::TOO_LONG);
                (has, fine)
            }
            _ => {
                let said = b.ins().load(types::I64, at, texts::SAID);
                let each = b
                    .ins()
                    .iconst(types::I64, cig_native::text::ONE_BYTE as i64);
                let each = b.ins().band(said, each);
                let each = b.ins().icmp_imm_s(IntCC::NotEqual, each, 0);
                let some = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, place, 0);
                let some = b.ins().band(some, each);
                // The first, or none.
                let near = b.ins().iadd_imm_s(place, 1);
                let near = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, near, 2);
                (place, b.ins().bor(some, near))
            }
        };
        let holds = b.declare_var(ty);
        b.def_var(holds, gives);
        let (asked, on) = (b.create_block(), b.create_block());
        b.set_cold_block(asked);
        b.ins().brif(fine, on, asked);
        b.switch_to_block(asked);
        let was = self.picture.clone();
        let What::Any(tag, bits) = self.given_alone(b, d, asks, number)? else {
            return Err("an answer that is a text".to_string());
        };
        if self.g.audits {
            let other = b.ins().icmp_imm_s(IntCC::NotEqual, tag, i64::from(is));
            self.is_so(b, other);
        }
        let bits = narrowed(b, is, bits);
        b.def_var(holds, bits);
        b.ins().jump(on, &[]);
        self.picture = was;
        b.switch_to_block(on);
        self.read_anew(b);
        let what = What::of(is, b.use_var(holds));
        self.set(b, d.pc + d.width, d.a, what, kinds_with(is));
        Ok(())
    }
}
