// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What every turn of a loop takes for granted.
//!
//! Nobody can say what a function is given that is called with something out of a JSON text. But
//! `xs[i] - 2` is an error for everything but a list: an int names no field of a map, and a letter of
//! a text is no number. So where every turn does that with a variable that the loop leaves alone,
//! the variable has a list, or the first turn ends the loop. The loop's head asks for it once, and
//! no turn asks again. And where the head knows the list it can keep where the items lie.
//! (`xs[i] * 2` says less: a letter times two is a text.) And what a `for` walks is a list by then,
//! whatever it was: the runtime makes one of a text's letters and of a map's keys.
//!
//! What stands in front of a way out of the loop counts for the turns that go on.
//!
//! If it's something else the body leaves in front of the turn, and the bytecode says what's wrong.
//! That's no guess that failed, unless a `try` in the loop takes the error and there's a next turn.

use super::*;

impl Walk<'_> {
    /// Whether every turn of the loop at `pc` has an error if register `r` holds no list. No turn
    /// writes the register.
    pub(super) fn has_to_be_a_list(&self, pc: u32, r: u32) -> bool {
        let mut written: BTreeSet<u32> = BTreeSet::new();
        let mut at = pc;
        while let Some(d) = self.g.code.get(at as usize).copied().flatten() {
            let by_an_int = |index: u32| self.is_of_kinds((pc, d.pc), index, &written, Kinds::INT);
            let is_one = match d.op {
                Op::SETINDEX => d.a == r && by_an_int(d.b_u),
                Op::GETINDEX => {
                    d.b_u == r && by_an_int(d.c) && self.takes_no_letter(pc, &d, &written)
                }
                Op::ITERNEXT => d.a + 1 == r,
                _ => false,
            };
            if is_one {
                return true;
            }
            let its = typed::writes(&d);
            written.extend(its.regs.iter().map(|(r, _)| *r));
            written.extend(
                its.above
                    .into_iter()
                    .flat_map(|above| above..self.g.flow.reg_count),
            );
            // A turn that goes on, where one of two ways leads out of the loop.
            let end = self.loop_end(pc);
            let goes = self.g.flow.succs.get(&d.pc).into_iter().flatten();
            let mut stays = goes.filter(|to| (pc..end).contains(*to));
            match (stays.next(), stays.next()) {
                (Some(to), None) if *to > d.pc => at = *to,
                _ => return false,
            }
        }
        false
    }

    /// Whether what `d` reads can't be a letter of a text, by what is done with it first: its field is
    /// read, or it's reckoned with as only a number can be. `written` are the registers that got
    /// something since the loop's head at `pc`.
    fn takes_no_letter(&self, pc: u32, d: &DecodedInstr, written: &BTreeSet<u32>) -> bool {
        let r = d.a;
        let mut written = written.clone();
        written.insert(r);
        let mut at = d.pc + d.width;
        while let Some(next) = self.g.code.get(at as usize).copied().flatten() {
            let (one, other) = match next.b_u == r {
                true => (true, next.c),
                false => (next.c == r, next.b_u),
            };
            match next.op {
                Op::SUB | Op::DIV | Op::MOD | Op::POW if one => return true,
                Op::SUBK | Op::DIVK | Op::MODK | Op::NEG if next.b_u == r => return true,
                Op::MUL if one => {
                    return self.is_of_kinds((pc, next.pc), other, &written, Kinds::FLOAT)
                }
                // A letter and a text are a text.
                Op::ADD if one => {
                    return self.is_of_kinds((pc, next.pc), other, &written, Kinds::NUMBER)
                }
                Op::GETFIELD if next.b_u == r => return true,
                Op::SETFIELD if next.a == r => return true,
                _ => {}
            }
            let its = typed::writes(&next);
            let goes = self.g.flow.succs.get(&next.pc);
            if its.above.is_some()
                || its.regs.iter().any(|(of, _)| *of == r)
                || goes.is_none_or(|to| to[..] != [next.pc + next.width])
            {
                return false;
            }
            written.extend(its.regs.iter().map(|(r, _)| *r));
            at = next.pc + next.width;
        }
        false
    }

    /// Whether register `r` holds something of these kinds at `at`, on the way from the loop's head at
    /// `pc` that has no question on it, for all that the program shows.
    fn is_of_kinds(
        &self,
        (pc, at): (u32, u32),
        r: u32,
        written: &BTreeSet<u32>,
        kinds: Kinds,
    ) -> bool {
        let is = |its: Kinds| !its.is_none() && its.or(kinds) == kinds;
        let ty = self.g.types.before(at).get(r as usize).copied();
        let by_type = ty.and_then(kinds_of_type).is_some_and(is);
        by_type || !written.contains(&r) && is(self.known_to_start(pc, r))
    }
}
