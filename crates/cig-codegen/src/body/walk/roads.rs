// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! The blocks in their order, and the ways between them.

use super::*;

impl Walk<'_> {
    /// Where a block begins: the plan's blocks, but for those that only the one before
    /// goes on to and nobody enters. The steps of such a one are taken with the first's,
    /// so that a straight way asks for its steps once.
    pub(super) fn leaders(&self) -> Vec<u32> {
        let (flow, plan) = (&self.g.flow, &self.g.plan);
        let is_native = |pc: u32| matches!(plan.how(pc), How::Native);
        let begins = |pc: &u32| {
            let before = flow.pcs.partition_point(|x| x < pc).checked_sub(1);
            let before = before.and_then(|at| flow.pcs.get(at));
            flow.leaders.binary_search(pc).is_ok()
                || plan.resumes.contains(pc)
                || !is_native(*pc)
                || before.is_none_or(|before| !is_native(*before))
        };
        plan.leaders.iter().copied().filter(begins).collect()
    }

    pub(super) fn blocks(&mut self, b: &mut Builder, leaders: &[u32]) -> Made<()> {
        for (i, from) in leaders.iter().enumerate() {
            if self.is_too_long(b) {
                return Err(TOO_LONG.to_string());
            }
            let to = leaders.get(i + 1).copied();
            self.from = *from;
            let knowing = self.those_who_know(*from);
            if self.begin(b, *from)? {
                self.block(b, *from, to)?;
            }
            for ways in knowing {
                self.come_together(b, *from, ways)?;
                self.filled = false;
                self.block(b, *from, to)?;
            }
            self.is_aside = true;
            if let Some(ways) = self.seconds.remove(from) {
                self.come_together(b, *from, ways)?;
                self.filled = false;
                self.block(b, *from, to)?;
            }
            while let Some(pc) = self.asides.keys().next().copied() {
                self.filled = true;
                self.rest(b, pc, to)?;
            }
            self.is_aside = false;
            // The loops that end here and have a second version are walked through again.
            let next = to.unwrap_or(u32::MAX);
            for pc in std::mem::take(&mut self.again) {
                match self.loop_end(pc) <= next {
                    true => self.turns_again(b, pc, leaders)?,
                    false => self.again.push(pc),
                }
            }
        }
        Ok(())
    }

    /// The second version of the loop at `pc`, block by block. Whoever goes aside in the first one
    /// comes here at the end of that turn and stays until the loop ends. It takes whatever
    /// comes, like all code aside, but it's no code that seldom runs: once somebody is here, he may
    /// be for long. So it lies behind the code that runs, and is made like it.
    fn turns_again(&mut self, b: &mut Builder, pc: u32, leaders: &[u32]) -> Made<()> {
        let end = self.loop_end(pc);
        let head = self
            .again_heads
            .remove(&pc)
            .ok_or("a loop with no second head")?;
        b.lays_apart(true);
        (self.is_aside, self.turning) = (true, Some((pc, end)));
        b.switch_to_block(head.block);
        self.stand_at(b, &head);
        self.read_anew(b);
        self.again_heads.insert(pc, head);
        let own = leaders
            .iter()
            .enumerate()
            .filter(|(_, from)| (pc..end).contains(from));
        for (i, from) in own {
            let to = leaders.get(i + 1).copied();
            self.from = *from;
            if *from != pc {
                let Some(ways) = self.again_ways.remove(from) else {
                    continue;
                };
                self.come_together(b, *from, ways)?;
            }
            self.filled = false;
            self.block(b, *from, to)?;
            while let Some(at) = self.asides.keys().next().copied() {
                self.filled = true;
                self.rest(b, at, to)?;
            }
        }
        (self.is_aside, self.turning) = (false, None);
        b.lays_apart(false);
        Ok(())
    }

    /// Whether the body takes more steps than anybody wants ([`MOST`]).
    pub(super) fn is_too_long(&self, b: &Builder) -> bool {
        b.steps_so_far() > MOST << u32::from(self.g.audits)
    }

    /// The block from `from` to the next one, whose start is filled.
    pub(super) fn block(&mut self, b: &mut Builder, from: u32, to: Option<u32>) -> Made<()> {
        self.here = from;
        self.audit(b, from);
        match self.g.plan.how(from) {
            How::Leave => {
                let d = self.instr(from)?;
                match d.op == Op::RET && self.g.door.is_some() {
                    true => self.returns(b, &d),
                    false => {
                        self.leave(b, from);
                        Ok(())
                    }
                }
            }
            How::Stretch => self.stretch(b, from, self.g.plan.stretch_end(from)),
            How::Native => {
                self.take_steps(b, from);
                self.rest(b, from, to)
            }
        }
    }

    /// The instructions from `pc` to the block's end, and the way on from there. The
    /// ways aside to one of them come together there, in the second version.
    fn rest(&mut self, b: &mut Builder, mut pc: u32, to: Option<u32>) -> Made<()> {
        loop {
            let ways = match self.is_aside {
                true => self.asides.remove(&pc),
                false => None,
            };
            if let Some(mut ways) = ways {
                if !self.filled {
                    let block = b.create_block();
                    b.set_cold_block(block);
                    b.ins().jump(block, &[]);
                    ways.push(self.way(block));
                }
                self.filled = false;
                self.come_together(b, pc, ways)?;
            }
            if self.filled || Some(pc) == to {
                break;
            }
            if pc != self.from && self.g.plan.leaders.binary_search(&pc).is_ok() {
                self.audit(b, pc);
            }
            let d = self.instr(pc)?;
            self.instruction(b, &d)?;
            if self.picture.is_over && !self.filled {
                self.ends(b, self.g.at(self.here).pc);
                self.filled = true;
            }
            pc += d.width;
        }
        match self.filled {
            true => Ok(()),
            false => self.go(b, to.ok_or("the code runs out")?),
        }
    }

    /// The block being filled ends here, since no run comes to it ([`Picture::is_over`]).
    pub(super) fn ends(&mut self, b: &mut Builder, pc: u32) {
        let bits = b.ins().iconst(types::I64, Stop::Defect(pc).bits() as i64);
        self.comes_back(b, bits);
    }

    fn way(&self, block: Block) -> Way {
        Way {
            block,
            picture: self.picture.clone(),
            unseen: self.unseen,
            aside: self.is_aside,
            short: (self.g.one).is_some_and(|one| one.is_back_from_a_short_way(self.here)),
        }
    }

    /// The block being filled seldom runs, and what its picture says is not so on the
    /// way that mostly does: it goes on at `pc` in the second version of the
    /// bytecode's block, which takes whatever comes.
    pub(super) fn goes_aside(&mut self, b: &mut Builder, pc: u32) {
        if self.picture.is_over {
            return self.ends(b, self.g.at(self.here).pc);
        }
        let block = b.create_block();
        b.set_cold_block(block);
        b.ins().jump(block, &[]);
        let way = self.way(block);
        self.asides.entry(pc).or_default().push(way);
    }

    /// Where not `fine` this way goes on in the second version of the block at `pc`, from its
    /// beginning.
    pub(super) fn or_second(&mut self, b: &mut Builder, fine: Value, pc: u32) {
        let (on, other) = (b.create_block(), b.create_block());
        b.set_cold_block(other);
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(fine, on, other);
        let way = self.way(other);
        self.seconds.entry(pc).or_default().push(way);
        b.switch_to_block(on);
    }

    /// What these ways bring to `pc` is made one picture, and the code goes on there.
    fn come_together(&mut self, b: &mut Builder, pc: u32, ways: Vec<Way>) -> Made<()> {
        if let [way] = &ways[..] {
            b.switch_to_block(way.block);
            self.picture = way.picture.clone();
            return Ok(());
        }
        let ahead = Self::steps_brought(pc, &ways)?;
        let cold = ways.iter().all(|way| b.is_cold_block(way.block));
        let asked = self.asked_by_all(&ways);
        let head = self.meet(b, pc, &ways, false);
        if cold {
            b.set_cold_block(head.block);
        }
        for way in ways {
            b.switch_to_block(way.block);
            self.picture = way.picture;
            self.fit(b, pc, &head, false)?;
        }
        b.switch_to_block(head.block);
        self.stand_at(b, &head);
        self.picture.ahead = ahead;
        self.read_anew(b);
        for (r, tag) in asked {
            if let What::Any(_, bits) = self.picture.regs[r as usize].what {
                let v = narrowed(b, tag, bits);
                self.is_seen_as(r, What::of(tag, v));
            }
        }
        Ok(())
    }

    /// How many steps are ahead where these ways come to `pc`: as many on each. What comes behind
    /// counts on it, and with one way that brings another number every other would count wrongly.
    fn steps_brought(pc: u32, ways: &[Way]) -> Made<i64> {
        let ahead = ways.first().map_or(0, |way| way.picture.ahead);
        match ways.iter().all(|way| way.picture.ahead == ahead) {
            true => Ok(ahead),
            false => Err(format!("the ways to {pc} don't bring the same steps")),
        }
    }

    pub(super) fn instr(&self, pc: u32) -> Made<DecodedInstr> {
        let d = self.g.code.get(pc as usize).copied().flatten();
        d.ok_or_else(|| format!("nothing at pc {pc}"))
    }

    /// Whether `pc` is in a block that hardly any run comes to.
    pub(super) fn is_seldom(&self, pc: u32) -> bool {
        self.seldom
            .iter()
            .any(|(from, to)| (*from..*to).contains(&pc))
    }

    /// Which steps each block takes ([`ahead`]).
    pub(super) fn pays(&mut self, leaders: &[u32]) {
        let (flow, plan) = (self.g.flow, self.g.plan);
        let mut parts = BTreeMap::new();
        for (i, from) in leaders.iter().enumerate() {
            let runs = plan.how(*from) == How::Native;
            let code = self.g.code.get(*from as usize..).unwrap_or_default();
            let to = leaders.get(i + 1).copied().unwrap_or(u32::MAX);
            let own = code.iter().flatten().take_while(|d| d.pc < to && runs);
            let last = own.clone().last();
            let spent = own.clone().fold(false, |spent, d| match d.op {
                Op::STEPS => false,
                _ => spent || !self.g.flow.is_nothing(d) && may_run_others(self.g.f, d),
            });
            let steps = own.filter(|d| d.op == Op::STEPS);
            let goes = last.and_then(|d| flow.succs.get(&d.pc));
            let around = self.loops.iter().filter(|(a, z)| (*a..*z).contains(from));
            let is_seldom = |one: &Spliced| one.is_seldom(*from);
            let part = ahead::Part {
                own: steps.map(|d| i64::from(d.b_u)).sum(),
                to: goes.cloned().unwrap_or_default(),
                is_bare: !runs
                    || *from == 0
                    || plan.resumes.contains(from)
                    || flow.loop_heads.contains(from),
                is_seldom: self.lost.contains(from) || self.g.one.is_some_and(is_seldom),
                is_spent: spent,
                within: around.min_by_key(|(a, z)| z - a).copied(),
            };
            if part.is_seldom {
                self.seldom.push((*from, to));
            }
            parts.insert(*from, part);
        }
        let all = ahead::ahead(&parts).into_iter();
        let all = all.map(|(pc, of)| {
            let own = parts.get(&pc).map_or(0, |part| part.own);
            (pc, (of.begins, own + of.ends - of.begins))
        });
        self.paid = all.collect();
    }

    /// The steps that the block at `from` takes, if there are so many.
    pub(super) fn take_steps(&mut self, b: &mut Builder, from: u32) {
        let n = self.paid.get(&from).map_or(0, |(_, takes)| *takes);
        if n != 0 {
            self.takes(b, n, from);
        }
    }

    /// `n` steps more are ahead, or the body leaves at `pc` where there aren't so many.
    fn takes(&mut self, b: &mut Builder, n: i64, pc: u32) {
        let left = b.use_var(self.steps);
        let (less, short) = b.ins().take_away(left, n);
        self.hand_over_if(b, short, pc);
        b.def_var(self.steps, less);
        self.picture.ahead += n;
    }

    /// `block` is on the way to `to`, where so many steps are ahead as there are for whoever
    /// comes there. What comes behind `block` then.
    fn brings_steps(&mut self, b: &mut Builder, to: u32, block: Block) -> Block {
        let wants = self.paid.get(&to).map_or(0, |(begins, _)| *begins);
        let more = wants - self.picture.ahead;
        if more == 0 {
            return block;
        }
        b.switch_to_block(block);
        match more > 0 {
            true => self.takes(b, more, to),
            false => {
                let left = b.use_var(self.steps);
                let left = b.ins().iadd_imm_s(left, -more);
                b.def_var(self.steps, left);
                self.picture.ahead = wants;
            }
        }
        let on = b.create_block();
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().jump(on, &[]);
        on
    }

    /// On to `to` from here.
    pub(super) fn go(&mut self, b: &mut Builder, to: u32) -> Made<()> {
        let block = b.create_block();
        if b.is_cold() {
            b.set_cold_block(block);
        }
        b.ins().jump(block, &[]);
        self.comes_to(b, to, block)?;
        self.filled = true;
        Ok(())
    }

    pub(super) fn branch(&mut self, b: &mut Builder, c: Value, yes: u32, no: u32) -> Made<()> {
        let (then, other) = (b.create_block(), b.create_block());
        // Who makes an error does it once. The way that goes on is laid straight.
        for (block, to) in [(then, yes), (other, no)] {
            if self.lost.contains(&to) {
                b.set_cold_block(block);
            }
        }
        b.ins().brif(c, then, other);
        self.was_told(c, false);
        self.comes_to(b, no, other)?;
        self.was_told(c, true);
        self.said_yes(c);
        self.comes_to(b, yes, then)?;
        self.filled = true;
        Ok(())
    }

    /// `block` is on the way to `to` with the picture as it is.
    pub(super) fn comes_to(&mut self, b: &mut Builder, to: u32, block: Block) -> Made<()> {
        if self.picture.is_over {
            b.switch_to_block(block);
            self.ends(b, self.g.at(self.here).pc);
            return Ok(());
        }
        let was = self.picture.clone();
        let is_within = |(from, end): (u32, u32)| (from..end).contains(&to);
        let stays = self.turning.is_none_or(is_within);
        let block = match stays {
            true => block,
            // Behind a loop's second version nobody is in a loop any more that may take long.
            false => {
                let out = b.create_block();
                b.set_cold_block(out);
                b.switch_to_block(block);
                b.ins().jump(out, &[]);
                out
            }
        };
        let block = self.brings_steps(b, to, block);
        if let Some((jump, on)) = self.leads_apart(to) {
            self.jumps_by_itself(b, (to, jump, on), block)?;
            self.picture = was;
            return Ok(());
        }
        if let Some((question, leads)) = self.leads_past(to) {
            self.goes_past(b, (to, question, leads), block)?;
            self.picture = was;
            return Ok(());
        }
        if self.forgives(b, to, block)? {
            self.picture = was;
            return Ok(());
        }
        // Whoever has gone aside in a loop with a second version goes on in that one.
        let again = match self.is_aside {
            true => self.again_heads.remove(&to),
            false => None,
        };
        let is_again = again.is_some();
        if let Some(head) = again.or_else(|| self.heads.remove(&to)) {
            b.switch_to_block(block);
            self.fit(b, to, &head, true)?;
            match is_again {
                true => self.again_heads.insert(to, head),
                false => self.heads.insert(to, head),
            };
        } else if to <= self.from && !(to == 0 && self.from == 0) {
            return Err(format!("a way back to {to}, which is no loop's"));
        } else {
            // The second version goes on by itself, so that the first one goes on
            // knowing what it knows. A loop has one version.
            let way = self.way(block);
            let ways = match self.is_aside && !self.g.flow.loop_heads.contains(&to) {
                true if stays && self.turning.is_some() => &mut self.again_ways,
                true => &mut self.seconds,
                false => &mut self.ways,
            };
            ways.entry(to).or_default().push(way);
        }
        self.picture = was;
        Ok(())
    }

    /// The variables that say how often a whole number was met in a loop over a list of floats.
    pub(super) fn begin_with_no_whole_one(&mut self, b: &mut Builder) {
        let Some(seen) = self.g.seen else { return };
        for pc in seen.wholes.difference(&seen.bets) {
            let met = b.declare_var(types::I64);
            let none = self.int(b, 0);
            b.def_var(met, none);
            self.met_wholes.insert(*pc, met);
        }
    }

    /// `block` is the end of a turn that has gone aside, on its way to the loop at `to`. In a loop
    /// over a list of floats it has met a whole number, and one now and then is what's expected: the
    /// first one of a run through the loop is forgiven, and the way leads back to where it came
    /// from. The second one leads to the general version. False where the loop is none of these.
    ///
    /// A table of 30 by 30 such numbers has one in a loop as a rule, if it has any. But two side by
    /// side aren't forgiven ([`Walk::is_beside_another`]).
    fn forgives(&mut self, b: &mut Builder, to: u32, block: Block) -> Made<bool> {
        let is_one = self.is_aside && self.turning.is_none();
        let has_both = self.heads.contains_key(&to) && self.again_heads.contains_key(&to);
        let Some(met) = (self.met_wholes.get(&to).copied()).filter(|_| is_one && has_both) else {
            return Ok(false);
        };
        b.switch_to_block(block);
        let n = b.use_var(met);
        let more = b.ins().iadd_imm_s(n, 1);
        b.def_var(met, more);
        let [first, others] = [(); 2].map(|()| b.create_block());
        b.set_cold_block(first);
        b.set_cold_block(others);
        b.ins().brif(n, others, first);
        let here = self.picture.clone();
        b.switch_to_block(first);
        let head = self.heads.remove(&to).ok_or("a loop with no head")?;
        self.fit(b, to, &head, true)?;
        self.heads.insert(to, head);
        self.picture = here;
        b.switch_to_block(others);
        let head = (self.again_heads.remove(&to)).ok_or("a loop with no second head")?;
        self.fit(b, to, &head, true)?;
        self.again_heads.insert(to, head);
        Ok(true)
    }

    /// Fill the start of the block at `pc`: what the ways to it bring is made one
    /// picture. False where no way leads there.
    fn begin(&mut self, b: &mut Builder, pc: u32) -> Made<bool> {
        self.filled = false;
        let ways = self.ways.remove(&pc).unwrap_or_default();
        let turns = self.g.flow.loop_heads.contains(&pc);
        if ways.is_empty() {
            let comes_later = turns && self.comes_in_within(pc);
            if comes_later {
                self.begin_with_nobody(b, pc);
            }
            return Ok(comes_later);
        }
        if self.g.one.is_some_and(|one| one.is_seldom(pc)) {
            ways.iter().for_each(|way| b.set_cold_block(way.block));
        }
        if !turns {
            self.come_together(b, pc, ways)?;
            return Ok(true);
        }
        Self::steps_brought(pc, &ways)?;
        let head = self.meet(b, pc, &ways, true);
        for way in ways {
            b.switch_to_block(way.block);
            self.picture = way.picture;
            if let Some(met) = self.met_wholes.get(&pc).copied() {
                let none = self.int(b, 0);
                b.def_var(met, none);
            }
            self.fit(b, pc, &head, false)?;
        }
        b.switch_to_block(head.block);
        self.stand_at(b, &head);
        self.read_anew(b);
        self.heads.insert(pc, head);
        let is_bet = |seen: &Seen| seen.bets.contains(&pc) || seen.wholes.contains(&pc);
        if self.g.seen.is_some_and(is_bet) {
            // Its second version's head is made of what is known here. So what no turn changes is
            // in the same variables for both, and nobody has to bring it there.
            let way = self.way(b.current_block().ok_or("no block is filled")?);
            self.is_general = true;
            let head = self.meet(b, pc, &[way], true);
            self.is_general = false;
            b.set_block_apart(head.block);
            self.again_heads.insert(pc, head);
            self.again.push(pc);
        }
        Ok(true)
    }

    /// Whether anybody comes into the loop at `pc` further down than at its head: the VM, or a
    /// way from in front of it. No other turn comes back to a head that nobody came to. A loop of
    /// a function in place is such a one where it lies behind a catch: only the VM gets there,
    /// and that goes on in the function's own body.
    fn comes_in_within(&self, pc: u32) -> bool {
        let own = pc..self.loop_end(pc);
        let resumes = self.g.plan.resumes.iter().any(|at| own.contains(at));
        let comes = |ways: &BTreeMap<u32, Vec<Way>>| ways.range(own.clone()).next().is_some();
        resumes || comes(&self.ways) || comes(&self.seconds)
    }

    /// The first block of a loop that nothing has come to yet: a turn that begins
    /// further down may come back to it. Its registers are in the frame.
    fn begin_with_nobody(&mut self, b: &mut Builder, pc: u32) {
        let mut regs = Vec::with_capacity(self.picture.regs.len());
        for r in 0..self.picture.regs.len() as u32 {
            regs.push(match self.is_live(pc, r) {
                true => (Reg::found(self.starts(pc, r)), Kept::Frame),
                false => (Reg::DEAD, Kept::Frame),
            });
        }
        let head = Head {
            block: b.create_block(),
            regs,
            sure: Vec::new(),
            either: Vec::new(),
            maps: Vec::new(),
            lists: Vec::new(),
            plain: Vec::new(),
            made_plain: Vec::new(),
            walks: Vec::new(),
            items: Vec::new(),
            fields: Vec::new(),
            keys: Vec::new(),
            placed: Vec::new(),
            ups: Vec::new(),
            numbers: Vec::new(),
            read_out: Vec::new(),
            inside: Vec::new(),
            stops: None,
            most: None,
            asked: Vec::new(),
            known: Vec::new(),
            ahead: Vec::new(),
            letters: Vec::new(),
            anew: BTreeSet::new(),
            empty: BTreeSet::new(),
            shared: Vec::new(),
            unwritten: Vec::new(),
            truths: Vec::new(),
            bytes: Vec::new(),
            innermost: false,
        };
        b.switch_to_block(head.block);
        self.stand_at(b, &head);
        self.heads.insert(pc, head);
    }

    /// The end of the loop whose first block is at `pc`.
    pub(super) fn loop_end(&self, pc: u32) -> u32 {
        let own = self.loops.iter().filter(|(start, _)| *start == pc);
        own.map(|(_, end)| *end).max().unwrap_or(pc)
    }

    /// The first register of the loop at `pc` if that counts and does nothing else with its numbers:
    /// it is come to by its own `forprep` and `forloop` alone, and no turn writes any of the four.
    /// So wherever somebody is in it, the index is below the limit, and where a turn begins the
    /// loop's variable is the index.
    pub(super) fn counted_by(&self, pc: u32) -> Option<u32> {
        let mut from = self.g.flow.succs.iter().filter(|(_, to)| to.contains(&pc));
        let from = [from.next(), from.next(), from.next()].map(|way| way.map(|(from, _)| *from));
        let [Some(first), Some(last), None] = from else {
            return None;
        };
        let at = |pc: u32| self.g.code.get(pc as usize).copied().flatten();
        let (first, last) = (at(first)?, at(last)?);
        let is = first.op == Op::FORPREP && last.op == Op::FORLOOP && first.a == last.a;
        let own = first.a..first.a + 4;
        let writes = |d: &DecodedInstr| {
            let its = typed::writes(d);
            let above = its.above.is_some_and(|above| above < own.end);
            above || its.regs.iter().any(|(r, _)| own.contains(r))
        };
        let is = is && first.pc + first.width == pc && last.pc + last.width == self.loop_end(pc);
        let others = self.turn(pc).filter(|d| d.pc != last.pc);
        (is && !others.into_iter().any(writes)).then_some(first.a)
    }

    /// The instructions of the loop whose first block is at `pc`.
    pub(super) fn turn(&self, pc: u32) -> impl Iterator<Item = &DecodedInstr> {
        let end = self.loop_end(pc) as usize;
        let own = self.g.code.get(pc as usize..end.max(pc as usize));
        own.unwrap_or_default().iter().flatten()
    }
}
