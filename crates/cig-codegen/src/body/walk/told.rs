// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A way that knows the answer doesn't come to the question (decision 0055).
//!
//! `if a and b { … }` asks for `a`, and where that isn't so for the whole of it once more: the
//! bytecode puts the answer into a register, all ways come together there, and one question is asked
//! of whatever they bring. A function in place that gives a bool ends the same way. But each of the
//! ways has just been told, and goes on where its answer leads. So it isn't one of those who
//! come together, and the others lose nothing of what they know by it.

use super::*;

/// How many instructions there may be in front of the question, which each way makes for itself.
const BEFORE: usize = 4;

impl Walk<'_> {
    /// The way from here knows whether `answer` is true, if a register has that: somebody may ask it
    /// again.
    pub(super) fn was_told(&mut self, answer: Value, is: bool) {
        let regs = &self.picture.regs;
        let is_kept = |v: Value| regs.iter().any(|reg| reg.what == What::Bool(v));
        let truths = &mut self.picture.truths;
        truths.retain(|(of, _)| *of != answer && is_kept(*of));
        if is_kept(answer) {
            truths.push((answer, is));
        }
    }

    /// Whether the value in register `r` is a true one, if the way here was told.
    pub(super) fn is_told(&self, r: u32) -> Option<bool> {
        match self.picture.regs[r as usize].what {
            // (The variable's cell has the value then, and no register is said to know it.)
            _ if self.is_shared(r) => None,
            What::Null => Some(false),
            What::Bool(v) => {
                let known = self.others.get(&v.index()).map(|is| *is != 0);
                let mut told = self.picture.truths.iter().rev();
                known.or_else(|| told.find(|(of, _)| *of == v).map(|(_, is)| *is))
            }
            _ => None,
        }
    }

    /// Where a way goes on that comes to `to`, if there's hardly more than a question there, and it
    /// knows the answer: the pc of the question, and where that answer leads.
    pub(super) fn leads_past(&self, to: u32) -> Option<(u32, u32)> {
        if self.g.flow.loop_heads.contains(&to) || self.g.is_sealed(to) {
            return None;
        }
        // What is put into registers in front of the question.
        let mut now: Vec<(u32, Option<bool>)> = Vec::new();
        let mut pc = to;
        for _ in 0..=BEFORE {
            let is_met = pc != to && self.g.flow.leaders.binary_search(&pc).is_ok();
            let d = self.g.code.get(pc as usize).copied().flatten()?;
            if is_met || !matches!(self.g.plan.how(pc), How::Native) || !self.is_plain(pc) {
                return None;
            }
            let told = |r: u32| match now.iter().rev().find(|(of, _)| *of == r) {
                Some((_, is)) => *is,
                None => self.is_told(r),
            };
            match d.op {
                Op::TEST | Op::TESTN => {
                    let jumps = told(d.a)? == (d.op == Op::TEST);
                    let leads = match jumps {
                        true => flow::target_of(&d)?,
                        false => pc + d.width,
                    };
                    return Some((pc, leads));
                }
                Op::NOP | Op::STEPS => {}
                Op::MOV if !self.is_shared(d.a) && !self.is_shared(d.b_u) => {
                    let is = told(d.b_u);
                    now.push((d.a, is));
                }
                Op::NOT if !self.is_shared(d.a) => {
                    let is = told(d.b_u).map(|is| !is);
                    now.push((d.a, is));
                }
                Op::LOADNULL => now.push((d.a, Some(false))),
                Op::LOADBOOL => now.push((d.a, Some(d.b_u != 0))),
                _ => return None,
            }
            pc += d.width;
        }
        None
    }

    /// Whether the instruction at `pc` is just that, and no part of what a call in place or a question
    /// about a value's kind makes of it.
    fn is_plain(&self, pc: u32) -> bool {
        let is_its_own = |one: &Spliced| {
            let does_a_part = one.part(pc).is_some() || one.asks_for(pc).is_some();
            !does_a_part && one.begins_to_turn(pc).is_none()
        };
        self.g.flow.names.ended_at(pc).is_none()
            && !self.g.left_out.contains(&pc)
            && self.g.one.is_none_or(is_its_own)
    }

    /// The way that fills `block` next comes to `to` and goes on at `leads`, past the question that
    /// stands at `question`. What is in front of that is made for this way alone.
    pub(super) fn goes_past(
        &mut self,
        b: &mut Builder,
        (to, question, leads): (u32, u32, u32),
        block: Block,
    ) -> Made<()> {
        b.switch_to_block(block);
        let (from, here) = (self.from, self.here);
        self.from = to;
        // (Mostly they are ahead: whoever comes to a place where ways meet has taken its steps.)
        self.take_steps(b, to);
        let mut pc = to;
        while pc < question {
            let d = self.instr(pc)?;
            self.instruction(b, &d)?;
            pc += d.width;
        }
        self.here = question;
        let on = b.create_block();
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().jump(on, &[]);
        self.comes_to(b, leads, on)?;
        (self.from, self.here) = (from, here);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tried::{given_by, on_the_way, shown, walked};
    use super::*;
    use crate::ir::{End, Function, IntImmOp, Op as Does, Step, Type};

    /// How often `f` asks for a bool on the ways that mostly run: one that it has read, or that a variable
    /// has.
    fn asks_a_bool(f: &Function) -> usize {
        fn is_bool(f: &Function, v: Value) -> bool {
            match given_by(f, v) {
                Step::Read(_) => true,
                Step::Op(Does::Load(of, ..)) => *of == Type::I8,
                Step::Op(Does::IntImmOp(IntImmOp::Xor, v, 1)) => is_bool(f, *v),
                _ => false,
            }
        }
        let is = |step: &&Step| matches!(step, Step::End(End::Branch(v, ..)) if is_bool(f, *v));
        on_the_way(f).filter(is).count()
    }

    /// How often it works out which byte a value is: [`NO_BYTE`] if it's none.
    fn looks_up_a_byte(f: &Function) -> usize {
        let none = |v: &Value| matches!(given_by(f, *v), Step::Op(Does::Int(_, NO_BYTE)));
        let is = |step: &&Step| matches!(step, Step::Op(Does::Select(_, _, v)) if none(v));
        on_the_way(f).filter(is).count()
    }

    const DATA: &str = "stick o = {a: true, b: false, c: \" \", d: \"\\t\", n: 0}\n";

    /// Each has two bools, and asks each once. Whoever came to the `if` or the `while` with an answer of
    /// its own would ask for that as well.
    #[test]
    fn a_way_goes_on_where_its_answer_leads() {
        let all = [
            (
                "both_are(o) { snuff o.a and o.b }",
                "if both_are(o) { o.n = 1 }",
            ),
            (
                "one_is(o) { snuff o.a or o.b or o.n > 3 }",
                "if one_is(o) { o.n = 1 }",
            ),
            (
                "none_is(o) { snuff not (o.a or o.b) }",
                "while none_is(o) { o.b = true }",
            ),
        ];
        for (n, (f, asks)) in all.into_iter().enumerate() {
            let name = format!("goes_on_{n}");
            // (Without a loop nobody would want a body of it.)
            let src = format!(
                "{DATA}pull {f}\npull {name}(o) {{ for k in 0..3 {{ {asks} }} }}\n{name}(o)\nexhale o\n"
            );
            let f_is = walked(&src, &name, Rule::Loops);
            assert_eq!(asks_a_bool(&f_is), 2, "{f}\n{}", shown(&f_is));
        }
    }

    /// Four questions about one character are one look at it, also where it's a field.
    #[test]
    fn which_character_it_is_is_looked_up_once() {
        let src = format!(
            "{DATA}\
             pull is_blank(o) {{ snuff o.c == \" \" or o.c == \"\\t\" or \"\\n\" == o.c or o.c == \"\\r\" }}\n\
             pull skips_blanks(o) {{ while is_blank(o) {{ o.c = o.d; o.d = \"x\"; o.n = o.n + 1 }} }}\n\
             skips_blanks(o)\nexhale o\n"
        );
        let f = walked(&src, "skips_blanks", Rule::Loops);
        let asks = (looks_up_a_byte(&f), asks_a_bool(&f));
        assert_eq!(asks, (1, 0), "{}", shown(&f));
    }
}
