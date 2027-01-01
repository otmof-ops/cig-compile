// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A builtin's walk over a list, with the function that it calls in place ([`crate::splice`]):
//! the parts of it that are no instruction of the bytecode's.

use super::*;
use cig_native::layout::{PUSH_NOWHERE, PUSH_SHARED};

/// A list of more items than this the builtin walks by itself: how much room a list is to have
/// goes to the runtime in 32 bits, with a sign.
const MOST_WALKED: i64 = i32::MAX as i64;

impl Walk<'_> {
    /// Whether only a list has such a method in this program: there is no map with a function
    /// under that name. Then the call of whatever else is there is an error, and those are the
    /// bytecode's: the body leaves, and no call is made behind the walk.
    pub(super) fn only_a_list_walks(&self, filters: bool) -> bool {
        let name = if filters { "filter" } else { "map" };
        !self.g.reach.name(name).may_be(Kinds::FUNCTION)
    }

    /// Whether the register holds the function that is written in the walk. Else the body
    /// leaves, and the bytecode makes the call.
    pub(super) fn asks_for_its_function(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let func = self.g.one.and_then(|one| one.asks_for(d.pc));
        let func = func.ok_or("no question is asked here")?;
        let (tag, held) = self.look(b, d.a)?;
        let is_none = b
            .ins()
            .icmp_imm_s(IntCC::NotEqual, tag, i64::from(value::FUNC));
        self.leave_if(b, is_none, d.pc, true);
        let row = b.ins().load(ADDRESS, held, block::ROW as i32);
        let rows = b.use_var(self.rows);
        let its = b.ins().iadd_imm_s(rows, i64::from(func) * ROW);
        let another = b.ins().icmp(IntCC::NotEqual, row, its);
        self.leave_if(b, another, d.pc, true);
        self.is_seen_as(d.a, What::Block(value::FUNC, held));
        Ok(())
    }

    /// Whether the register holds a list, and one that isn't too long. Else the call itself
    /// comes, whatever is called there then, or the body leaves where that's an error
    /// ([`Walk::only_a_list_walks`]). The walk's registers are those from `behind` on.
    pub(super) fn asks_for_a_walk(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (behind, filters): (u32, bool),
    ) -> Made<()> {
        let target = flow::target_of(d).ok_or("a jump to nowhere")?;
        // The walk is a loop, which has one version, and nobody leaves where it begins. What a
        // guess in front of it was wrong about would have to be so there. So the call is made.
        if self.is_aside {
            let on = b.create_block();
            b.set_cold_block(on);
            b.ins().jump(on, &[]);
            self.comes_to(b, target, on)?;
            self.filled = true;
            return Ok(());
        }
        let leaves = self.only_a_list_walks(filters);
        let held = match self.what(d.a)? {
            What::Block(value::LIST, held) => held,
            _ if leaves => {
                let (tag, held) = self.look(b, d.a)?;
                let is_none = b
                    .ins()
                    .icmp_imm_s(IntCC::NotEqual, tag, i64::from(value::LIST));
                self.leave_if(b, is_none, d.pc, true);
                held
            }
            _ => {
                let (tag, held) = self.look(b, d.a)?;
                let (is_one, not) = (b.create_block(), b.create_block());
                let is = b
                    .ins()
                    .icmp_imm_s(IntCC::Equal, tag, i64::from(value::LIST));
                b.ins().brif(is, is_one, not);
                self.comes_to(b, target, not)?;
                b.switch_to_block(is_one);
                self.is_seen_as(d.a, What::Block(value::LIST, held));
                held
            }
        };
        // (One way out does for both questions.)
        if leaves {
            let is_no_walk = self.is_no_walk(b, d.pc, held);
            self.leave_if(b, is_no_walk, d.pc, true);
            self.is_seen_as(d.a, What::Block(value::LIST, held));
        }
        // What nobody reads any more goes here, and what an earlier walk left in the places of
        // this one's registers: the body can't leave where the walk begins, as whoever lets go
        // of something may have to. So does what a register that is read had before.
        self.makes_way_for_a_walk(b, d.pc, (d.a, behind));
        let is_left = |r: &u32| {
            let reg = &self.picture.regs[*r as usize];
            *r >= behind || reg.owns && !reg.is_left() && !self.is_live(d.pc, *r)
        };
        let left: Vec<u32> = (0..self.g.flow.reg_count).filter(is_left).collect();
        self.lie_empty(b, d.pc, left.clone());
        // Another register may have the same value, and be asked about it later. That says
        // nothing of these places any more.
        for r in left {
            self.picture.regs[r as usize] = Reg::DEAD;
        }
        if leaves {
            return Ok(());
        }
        let (walks, calls) = (b.create_block(), b.create_block());
        let is_no_walk = self.is_no_walk(b, d.pc, held);
        b.ins().brif(is_no_walk, calls, walks);
        self.comes_to(b, target, calls)?;
        self.comes_to(b, d.pc + d.width, walks)?;
        self.filled = true;
        Ok(())
    }

    /// Whether the list at `held`, which the walk at `pc` is about to go over, has too many items for
    /// it, or has them in another form than the walk expects. A list that nobody can tell about is
    /// made one of values here.
    ///
    /// So the walk itself asks for nothing of that any more ([`Walk::next_item`]). Only one that mostly
    /// has floats takes a list of either form.
    fn is_no_walk(&mut self, b: &mut Builder, pc: u32, held: Value) -> Value {
        let lie = self.lies_at(pc);
        if matches!(lie, Lie::Open | Lie::Unknown) {
            self.as_values(b, held);
        }
        let len = self.length_for_a_walk(b, pc, held);
        let is_long = b
            .ins()
            .icmp_imm_s(IntCC::SignedGreaterThan, len, MOST_WALKED);
        if matches!(lie, Lie::Mostly(_)) || self.has_only_values(held) {
            return is_long;
        }
        let others = Self::other_length(b, held, self.form_of(pc, held));
        let others = b.ins().icmp_imm_s(IntCC::NotEqual, others, 0);
        b.ins().bor(is_long, others)
    }

    /// How many items a walk at `pc` finds in the list at `held`.
    fn length_for_a_walk(&mut self, b: &mut Builder, pc: u32, held: Value) -> Value {
        match self.lies_at(pc) {
            Lie::Mostly(_) if !self.has_only_values(held) => self.whole_length(b, held),
            _ => self.ask_list_as(b, held, self.form_of(pc, held)).len,
        }
    }

    /// The form that a walk's list is filled in, whose builtin is called at this pc of that function. All
    /// that the builtin's function gives may be of one kind, for all that the program shows, or all
    /// that `filter` goes over. Then the list is made for numbers of this kind, and each goes where
    /// it belongs at once. If the function gives something else the body leaves with what there is so
    /// far, and the builtin has the rest.
    ///
    /// Any other list gets values, and so does a copy. The runtime looks through those where the walk is
    /// over ([`Walk::ends_a_walk`]).
    pub(super) fn filled_as(&self, call: Option<(u32, u32)>, filters: bool) -> Form {
        let lie = call.and_then(|(func, pc)| match filters {
            true => Some(self.g.reach.lies(func, pc)),
            false => self.g.reach.makes(func, pc),
        });
        match lie {
            Some(Lie::One(kinds)) => Form::of(kinds),
            _ => Form::Values,
        }
    }

    /// The list of this form that a walk over the one in register `of` makes: with nothing in it, and
    /// room for as many items as that has. Of those that `filter` finds there may be few, so it
    /// has the room there is in the list's own block at most.
    pub(super) fn makes_for_a_walk(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        of: u32,
        (form, filters): (Form, bool),
    ) -> Made<()> {
        let held = self.as_one(b, d.pc, of, value::LIST)?;
        let len = self.length_for_a_walk(b, d.pc, held);
        let room = match filters {
            false => len,
            true => {
                let own = b.ins().iconst(types::I64, block::OWN as i64);
                let is_less = b.ins().icmp(IntCC::SignedLessThan, len, own);
                b.ins().select(is_less, len, own)
            }
        };
        let room = b.ins().ireduce(types::I32, room);
        let made = match form.kind() {
            None => self.helper(b, HLP_NEW_LIST, self.made_sig, &[room]),
            Some(kind) => {
                let kind = b.ins().iconst(types::I32, i64::from(kind));
                self.helper(b, HLP_NEW_FLAT, self.flat_sig, &[kind, room])
            }
        };
        let next = d.pc + d.width;
        self.gets(b, next, d.a, What::Block(value::LIST, made), Kinds::LIST);
        let items = b.ins().load(ADDRESS, made, LIST_ITEMS);
        let len = self.int(b, 0);
        let block = made;
        if form == Form::Values {
            self.is_one_of_values(made);
        }
        self.picture.lists.push(List {
            block,
            form,
            items,
            len,
        });
        self.made.insert(made);
        Ok(())
    }

    /// What the function gave, or the item that it said yes to, goes to the end of the list
    /// that is made. That has room for all, but where it is `filter`'s: then the runtime puts
    /// the item there and makes the room. If it can't, the function returns by the bytecode,
    /// and the builtin has the rest of the walk.
    pub(super) fn gives_a_walk(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (form, filters): (Form, bool),
    ) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        // Behind this the turn ends, and nobody can leave any more.
        let turns = self.instr(next)?;
        let to = flow::target_of(&turns).ok_or("a walk that doesn't turn")?;
        if !self.g.is_sealed(pc) {
            if let Some(head) = self.heads.remove(&to) {
                self.asks_for_the_head(b, pc, &head)?;
                self.heads.insert(to, head);
            }
            if self.picture.is_over {
                return Ok(());
            }
        }
        let made = self.as_one(b, pc, d.a, value::LIST)?;
        self.look_if_unseen(b, d.b_u)?;
        let what = match form.tag() {
            None => self.what(d.b_u)?,
            Some(tag) => What::of(tag, self.as_one(b, pc, d.b_u, tag)?),
        };
        let list = self.ask_list_as(b, made, form);
        let len = b.ins().iadd_imm_s(list.len, 1);
        let grown = match filters {
            false => None,
            true => {
                let full = super::objects::is_full(b, list);
                let [grows, has_room, on] = [(); 3].map(|()| b.create_block());
                b.set_cold_block(grows);
                b.ins().brif(full, grows, has_room);
                let before = self.picture.clone();
                b.switch_to_block(grows);
                // Both have to lie in their places for that, and the item stays in its own.
                self.store(b, pc, d.b_u);
                self.store(b, pc, d.a);
                let pushes = [d.a, d.b_u | PUSH_SHARED, PUSH_NOWHERE];
                let pushes = pushes.map(|r| b.ins().iconst(types::I32, i64::from(r as i32)));
                let done = self.helper(b, HLP_PUSH, self.push_sig, &pushes);
                let not = b.ins().icmp_imm_s(IntCC::Equal, done, 0);
                self.hand_over_if(b, not, pc);
                let items = b.declare_var(ADDRESS);
                let lies = b.ins().load(ADDRESS, made, LIST_ITEMS);
                b.def_var(items, lies);
                // The list holds the item now, so its place never was the last to do so. (No
                // body could leave behind this instruction.)
                self.lend_again(b, pc, &before);
                b.ins().jump(on, &[]);
                self.picture = before;
                b.switch_to_block(has_room);
                Some((items, on))
            }
        };
        self.holds_too(b, next, Some(d.b_u), what);
        let far = b.ins().imul_imm_s(list.len, form.size());
        let at = b.ins().iadd(list.items, far);
        match (form, payload(what)) {
            (Form::Values, _) | (_, None) => self.put(b, what, at, 0),
            (_, Some(number)) => b.ins().store(number, at, 0),
        }
        Self::says_length(b, made, form, len);
        let items = match grown {
            None => list.items,
            Some((items, on)) => {
                b.def_var(items, list.items);
                b.ins().jump(on, &[]);
                b.switch_to_block(on);
                b.use_var(items)
            }
        };
        self.picture.lists.retain(|known| known.block != made);
        let block = made;
        self.picture.lists.push(List {
            block,
            form,
            items,
            len,
        });
        Ok(())
    }

    /// Behind the walk: what it and its function left in the places from `behind` on goes, all
    /// of it with one question. Else every way out of the body that comes later would ask.
    pub(super) fn leaves_a_walk(&mut self, b: &mut Builder, pc: u32, behind: u32) {
        let left = |r: &u32| self.picture.regs[*r as usize].owns;
        let left: Vec<u32> = (behind..self.g.flow.reg_count).filter(left).collect();
        self.lie_empty(b, pc, left.clone());
        for r in left {
            self.picture.regs[r as usize] = Reg::DEAD;
        }
    }

    /// The walk is over: the list that was made goes to where the call leaves it, with the
    /// one holder that it has. The builtin is `filter` if it `filters`, and else `map`. If it's neither,
    /// this is a copy of a list, and the function is about to walk over it.
    pub(super) fn ends_a_walk(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        filters: Option<bool>,
    ) -> Made<()> {
        let next = d.pc + d.width;
        let made = self.as_one(b, d.pc, d.b_u, value::LIST)?;
        // All that a list of values has may be numbers of one kind by now, or bools. Then they lie in
        // it as such from here on ([`cig_native::Helpers::settles`]).
        // Not if somebody reads such a list with others, who takes it for one of values.
        let call = self.whose_lists(d.pc);
        let lie = match filters {
            Some(false) => self.g.reach.makes(call.0, call.1).unwrap_or(Lie::Open),
            _ => self.lies_at(d.pc),
        };
        let is_filled = |filters: bool| self.filled_as(Some(call), filters) != Form::Values;
        match lie {
            Lie::Unknown | Lie::Mostly(_) if filters.is_none() => {}
            _ if filters.is_some_and(is_filled) => {}
            Lie::Values | Lie::Open => {}
            Lie::One(_) | Lie::Unknown => self.settles(b, made, None),
            Lie::Mostly(_) | Lie::Met(_) => self.settles(b, made, Self::named_by(lie).tag()),
        }
        // Nobody else had it up to here, and the walk may have found nothing for it: one over nothing
        // had it made with no memory.
        self.picture.may_be_empty(made);
        let what = What::Block(value::LIST, made);
        self.holds_too(b, next, Some(d.b_u), what);
        self.gets(b, next, d.a, what, Kinds::LIST);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tried::walked;
    use cig_native::Rule;

    /// What a register had before waits behind a value that is lent, and a walk begins. An audited
    /// build says it if the body would have to leave between two calls ([`Walk::whole`]).
    #[test]
    fn what_waits_goes_in_front_of_a_walk() {
        let turns = [
            "s += str(i); s = none; if i { xs.map(pack(x) => x + 1) }",
            "s += o.what; o.l = [i, i]; s = none; if i { o.l = xs.filter(pack(x) => x != i) }",
        ];
        for (n, turn) in turns.into_iter().enumerate() {
            let name = format!("waits_{n}");
            let src = format!(
                "pull {name}(s, o, xs) {{\n  stick none = \"\"\n  roll i = 0\n  while i < 9 {{ {turn}; i += 1 }}\n  snuff s\n}}\n"
            );
            for rule in [Rule::Every, Rule::Loops] {
                walked(&src, &name, rule);
            }
        }
    }
}
