// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Where the body leaves, and the ways aside that come back.

use super::*;

impl Walk<'_> {
    pub(super) fn leave_at_last(&mut self, b: &mut Builder) {
        self.leaves = true;
        let waiting = self.exits.iter().flat_map(|exit| exit.picture.waiting());
        self.waiting = waiting.collect();
        while let Some(exit) = self.exits.pop() {
            if self.is_too_long(b) {
                self.broken = Some(TOO_LONG.to_string());
                return;
            }
            b.switch_to_block(exit.block);
            self.picture = exit.picture;
            // Whoever would leave here has left in front of this, and the picture went on
            // without knowing what lies where.
            if self.picture.is_over {
                self.ends(b, self.g.at(exit.pc).pc);
                continue;
            }
            self.leaves_whole(b, exit.pc);
            if exit.counts {
                self.counts(b);
            }
            self.stops(b, Stop::At, exit.pc);
        }
        // (To let go of something asks the runtime, and an audit may find a defect behind that.)
        while let Some((older, end)) = self.tails.pop_first() {
            b.switch_to_block(end);
            self.give_up(b, &older);
            let stop = b.use_var(self.stop);
            self.comes_back(b, stop);
        }
    }

    /// The body comes back with `stop`, and with as many steps left as its variable says.
    pub(super) fn comes_back(&mut self, b: &mut Builder, stop: Value) {
        called::comes_back(b, [self.ctx, self.steps], stop);
    }

    /// The body comes back with `stop`, and the bytecode goes on at `pc`. That has written
    /// over what waits in the place of a register that nobody reads, and may call something
    /// next. So this goes here, as it does in front of a call ([`Walk::makes_way`]).
    /// Whatever is read has a holder of its own by now.
    ///
    /// The ways out that let go of the same registers have one end. So each does it for all
    /// that nobody reads where it goes, and that wait on some way out.
    pub(super) fn leaves_with(&mut self, b: &mut Builder, pc: u32, stop: Value) {
        // A call in place finds what it was lent where it has its arguments.
        let given = self.g.one.map_or(&[][..], |one| one.due(pc));
        let is_left = |r: &u32| !self.is_live(pc, *r) && given.iter().all(|lent| lent.to != *r);
        let mut older: BTreeSet<u32> = self.picture.waiting().filter(is_left).collect();
        if older.is_empty() {
            return self.comes_back(b, stop);
        }
        older.extend(self.waiting.iter().copied().filter(is_left));
        let older: Vec<u32> = older.into_iter().collect();
        self.ends_with(b, older, stop);
    }

    /// The body lets go of these registers and comes back with `stop`, where every way does that
    /// lets go of the same ones.
    pub(super) fn ends_with(&mut self, b: &mut Builder, older: Vec<u32>, stop: Value) {
        b.def_var(self.stop, stop);
        let end = *self.tails.entry(older).or_insert_with(|| {
            let end = b.create_block();
            b.set_cold_block(end);
            end
        });
        b.ins().jump(end, &[]);
    }

    /// The runtime counts this way out.
    pub(super) fn counts(&mut self, b: &mut Builder) {
        let bit = b.ins().iconst(types::I32, LEFT_ON_A_GUESS);
        self.says(b, bit);
    }

    /// The context has this flag too. [`LEFT_ON_A_GUESS`] is what the runtime counts:
    /// a body that leaves so after a few steps, again and again, is given up. So
    /// whatever may happen in every turn of a loop says it. An error does where a `try`
    /// of the function takes it, and the body is entered again at the catch. One that
    /// none takes ends the function.
    pub(super) fn says(&mut self, b: &mut Builder, flag: Value) {
        let ctx = b.use_var(self.ctx);
        let flags = b.ins().load(types::I32, ctx, CTX_FLAGS);
        let flags = b.ins().bor(flags, flag);
        b.ins().store(flags, ctx, CTX_FLAGS);
    }

    /// The runtime does the instruction `d` in a block that seldom runs, which goes
    /// on where it did. The frame has everything then.
    pub(super) fn done_aside(&mut self, b: &mut Builder, d: &DecodedInstr) {
        let pc = d.pc;
        self.whole(b, pc);
        let given = self.given_there(pc, pc + d.width);
        self.give(b, pc, &given);
        let which = match self.g.at(pc).within {
            0 => HLP_QUICK,
            _ => HLP_QUICK_IN,
        };
        self.has_what_they_read(pc, pc + d.width);
        let own = self.says_where(b, pc);
        let done = self.seldom(b, which, own, types::I32);
        self.took_back(&given);
        let (ran, not) = (b.create_block(), b.create_block());
        b.set_cold_block(ran);
        b.set_cold_block(not);
        let one = b.ins().icmp_imm_s(IntCC::Equal, done, 1);
        b.ins().brif(one, ran, not);
        // An error is the runtime's to say, and what it does not run that way is
        // the bytecode's: nothing was done.
        b.switch_to_block(not);
        let two = b.ins().icmp_imm_s(IntCC::Equal, done, 2);
        let raised = b.ins().iconst(types::I64, Stop::Raised(own).bits() as i64);
        let here = b.ins().iconst(types::I64, Stop::At(own).bits() as i64);
        let bits = b.ins().select(two, raised, here);
        let nothing = b.ins().iconst(types::I32, 0);
        let guess = b.ins().iconst(types::I32, LEFT_ON_A_GUESS);
        let flag = b.ins().select(two, nothing, guess);
        self.says(b, flag);
        self.stops_there(b, pc, &given, bits);
        b.switch_to_block(ran);
        self.is_outside(b, pc);
        for (r, _) in typed::writes(d).regs {
            self.has_another(r);
            self.picture.regs[r as usize] = Reg::found(Kinds::ANY);
        }
    }

    /// [`Walk::done_aside`] of an instruction in a call in place that needs a frame of that
    /// function: the interpreter runs it in one.
    pub(super) fn run_aside(&mut self, b: &mut Builder, d: &DecodedInstr) {
        let (pc, next) = (d.pc, d.pc + d.width);
        self.whole(b, pc);
        let given = self.given_there(pc, next);
        self.give(b, pc, &given);
        let stop = self.run(b, pc, next);
        let ran = b.create_block();
        b.set_cold_block(ran);
        self.goes_on(b, stop, (pc, next), &given, ran, (|_, _| {}, |_, _| {}));
        self.took_back(&given);
        b.switch_to_block(ran);
        self.is_outside(b, pc);
        for (r, _) in typed::writes(d).regs {
            self.has_another(r);
            self.picture.regs[r as usize] = Reg::found(Kinds::ANY);
        }
    }

    /// In the block `miss` the runtime runs the field instruction `d`, whose site
    /// did not know the shape of `map`, with the frame as it is before it. The code
    /// goes on in `on`: every map is what it was taken for, `at` is where the field
    /// lies, or nowhere if it was read, and what the instruction left is as `like` says
    /// and the variables' of `value`. Where that isn't so it goes on aside, behind the
    /// instruction. In the second version nobody asks any of it.
    pub(super) fn missed(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        (miss, on): (Block, Block),
        map: Map,
        at: Variable,
        value: Option<(What, Kept)>,
    ) -> Made<()> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let was = self.picture.clone();
        b.switch_to_block(miss);
        // Asked before the runtime does it: that may be the end of the map. If it has the
        // same shape behind that, its values lie where they lay.
        let first = b.ins().load(ADDRESS, map.block, MAP_ITEMS);
        self.done_aside(b, d);
        let mut before = was.clone();
        if let Some((what, _)) = value {
            before.regs[d.a as usize].what = what;
            before.regs[d.a as usize].stored = false;
        }
        if self.is_aside {
            if let Some((_, Kept::Two(tag, bits))) = value {
                let (t, v) = self.look(b, d.a)?;
                before.regs[d.a as usize].what = What::Any(t, v);
                b.def_var(tag, t);
                b.def_var(bits, v);
            }
            self.lend_again(b, next, &before);
            let nowhere = b.ins().iconst(ADDRESS, 0);
            b.def_var(at, nowhere);
            b.ins().jump(on, &[]);
            self.picture = was;
            return Ok(());
        }
        // The site knows the shape now, or the table does, if the map had the field. If
        // not it has another shape, and may lie elsewhere.
        let shape = self.shape_in(b, map.word);
        let (cells, cell) = self.cell(b, pc)?;
        let ctx = b.use_var(self.ctx);
        let site = b.ins().iadd_imm_s(cells, i64::from(cell));
        let spread = b.ins().imul_imm_s(shape, i64::from(WAY_SPREAD));
        let sum = b.ins().iadd(site, spread);
        let bits = b.ins().iconst(ADDRESS, WAY_BITS as i64);
        let eights = b.ins().band(sum, bits);
        let far = b.ins().imul_imm_s(eights, WAY_SIZE as i64 / 8);
        let ways = b.ins().load(ADDRESS, ctx, CTX_WAYS);
        let row = b.ins().iadd(ways, far);
        let of = b.ins().uload32(site, SITE_SHAPE);
        let in_cell = b.ins().icmp(IntCC::Equal, of, shape);
        let row = b.ins().iadd_imm_s(row, i64::from(WAY_CELL));
        let cell = b.ins().select(in_cell, site, row);
        let whose = b.ins().load(ADDRESS, row, WAY_SITE - WAY_CELL);
        let ours = b.ins().icmp(IntCC::Equal, whose, site);
        let ours = b.ins().bor(ours, in_cell);
        let of = b.ins().uload32(cell, SITE_SHAPE);
        let same = b.ins().icmp(IntCC::Equal, of, shape);
        let known = b.ins().band(ours, same);
        if d.op == Op::SETFIELD {
            // It may have got its key only now.
            let here = b.create_block();
            let other = b.create_block();
            b.set_cold_block(here);
            b.set_cold_block(other);
            b.ins().brif(known, here, other);
            b.switch_to_block(other);
            let done = self.picture.clone();
            self.picture.forget(|_| false);
            match self.is_sure(pc) {
                true => self.guessed_wrong(b, next),
                false => self.goes_aside(b, next),
            }
            self.picture = done;
            b.switch_to_block(here);
        }
        let distance = b.ins().uload16(cell, SITE_OFFSET);
        let mut place = b.ins().iadd(first, distance);
        if d.op == Op::GETFIELD {
            // A map with too many keys for a shape has no place to tell, nor has one
            // without this key, nor one that got a key by `m[k] = v`. That matters to whoever
            // writes the field. Where a mark says that such a map has come, or the code that it
            // may (`o?.name`, or where the map went), it goes on aside, and the runtime writes the
            // field there. Elsewhere the body leaves: a second version of all that follows, behind
            // each field that is written, is much for nobody.
            if self.is_written(self.name(d.c)) {
                let (func, own) = (self.g.function_at(pc), self.g.at(pc).pc);
                let may_come = self.is_safe(d) || self.g.reach.may_have_no_place(func, own);
                let has_come = self.g.sites.is_left(next);
                if may_come || has_come {
                    self.or_away(b, known, next, self.is_sure(pc));
                } else {
                    let unknown = b.ins().bxor_imm_s(known, 1);
                    self.leave_if(b, unknown, next, true);
                }
            } else {
                let nowhere = b.ins().iconst(ADDRESS, 0);
                place = b.ins().select(known, place, nowhere);
            }
        }
        if let Some((what, kept)) = value {
            let gives: Vec<(Variable, Value)> = match (kept, what.tag()) {
                (Kept::One(var), Some(tag)) => {
                    // `o?.name` is null where the map has no such field, whatever the
                    // others have there.
                    let (is, bits) = self.look(b, d.a)?;
                    let fine = b.ins().icmp_imm_s(IntCC::Equal, is, i64::from(tag));
                    let sure = self.is_sure(pc);
                    self.or_away(b, fine, next, sure);
                    let v = narrowed(b, tag, bits);
                    self.is_seen_as(d.a, What::of(tag, v));
                    vec![(var, v)]
                }
                (Kept::Two(tag, bits), _) => {
                    let (t, v) = self.look(b, d.a)?;
                    vec![(tag, t), (bits, v)]
                }
                _ => Vec::new(),
            };
            before.regs[d.a as usize].what = self.picture.regs[d.a as usize].what;
            for (var, v) in gives {
                b.def_var(var, v);
            }
        }
        self.lend_again(b, next, &before);
        b.def_var(at, place);
        b.ins().jump(on, &[]);
        self.picture = was;
        Ok(())
    }
}
