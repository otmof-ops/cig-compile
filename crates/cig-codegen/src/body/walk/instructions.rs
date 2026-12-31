// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! One instruction after another.

use super::*;

impl Walk<'_> {
    /// The check of a value's kind by its name that ends at `d`
    /// ([`crate::names`]): its tag says it. Where it holds the value's kind is known
    /// from there on.
    fn check_kind(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let names = &self.g.flow.names;
        let named = *names.ended_at(d.pc).ok_or("a check of nothing")?;
        let next = d.pc + d.width;
        let known = match named.of {
            Operand::Reg(r) => self.what(u32::from(r))?.tag(),
            Operand::Const(k) => match self.g.f.constants.get(usize::from(k)) {
                Some(k) => Some(crate::names::tag_of_constant(k)),
                None => return Err("a constant that there is none of".to_string()),
            },
        };
        let goes = |holds: bool| match named.jumps(d, holds) {
            Some(true) => flow::target_of(d).ok_or("a jump to nowhere").map(Some),
            Some(false) => Ok(Some(next)),
            None => Ok(None),
        };
        if let Some(tag) = known {
            let holds = named.tags.has(tag);
            return match goes(holds)? {
                Some(to) => self.go(b, to),
                None => {
                    let v = self.bool(b, holds);
                    self.gives(b, d, What::Bool(v));
                    Ok(())
                }
            };
        }
        let Operand::Reg(r) = named.of else {
            return Err("a constant of no known kind".to_string());
        };
        let r = u32::from(r);
        let frame = b.use_var(self.frame);
        let tag = match self.what(r)? {
            What::Any(tag, _) => tag,
            _ => b.ins().load(types::I8, frame, Self::slot(r) + TAG),
        };
        let all: Vec<u8> = (0..value::TAG_COUNT)
            .filter(|tag| named.tags.has(*tag))
            .collect();
        let holds = match all[..] {
            [] => b.ins().iconst(types::I8, 0),
            [one] => b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(one)),
            _ => {
                let mut any: Option<Value> = None;
                for one in &all {
                    let is = b.ins().icmp_imm_s(IntCC::Equal, tag, i64::from(*one));
                    any = Some(match any {
                        None => is,
                        Some(so_far) => b.ins().bor(so_far, is),
                    });
                }
                any.ok_or("no kind")?
            }
        };
        let (Some(yes_to), Some(no_to)) = (goes(true)?, goes(false)?) else {
            self.gives(b, d, What::Bool(holds));
            return Ok(());
        };
        let (yes, no) = (b.create_block(), b.create_block());
        b.ins().brif(holds, yes, no);
        self.comes_to(b, no_to, no)?;
        b.switch_to_block(yes);
        if let [one] = all[..] {
            let v = match self.what(r)? {
                What::Any(_, bits) => narrowed(b, one, bits),
                _ => {
                    let frame = b.use_var(self.frame);
                    b.ins().load(type_of(one), frame, Self::slot(r) + PAYLOAD)
                }
            };
            self.is_seen_as(r, What::of(one, v));
        }
        self.go(b, yes_to)
    }

    pub(super) fn instruction(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        if self.passed.take() == Some(d.pc) {
            return Ok(());
        }
        let (pc, next) = (d.pc, d.pc + d.width);
        self.here = pc;
        self.keeps_what_is_fresh(d);
        if !self.picture.unheld.is_empty() || !self.picture.unwritten.is_empty() {
            let has = |r: u32| self.picture.regs[r as usize].what;
            if !self.lets_nothing_go(d, &has) {
                self.count_the_unheld(b);
                if d.op != Op::RET {
                    self.write_the_unwritten(b, &[]);
                }
            }
        }
        if let Some(one) = self.g.one {
            // A way aside gives the call in place what it was lent, and comes back. What
            // is known to lie there goes before that.
            for lent in one.read(pc).iter().chain(one.framed(pc)) {
                let reg = self.picture.regs[lent.to as usize];
                let goes = reg.owns && !reg.is_left() && !b.is_cold();
                if goes && !self.lends(&self.picture, pc, lent.to, &[]) {
                    self.let_go_of(b, pc, lent.to);
                }
                let reg = &mut self.picture.regs[lent.to as usize];
                *reg = reg.or_another();
            }
        }
        if self.g.flow.names.ended_at(pc).is_some() {
            return self.check_kind(b, d);
        }
        if self.g.left_out.contains(&pc) {
            for (r, _) in typed::writes(d).regs {
                self.set(b, next, r, What::Dead, Kinds::ANY);
            }
            return Ok(());
        }
        for (r, seen) in self.g.seen(d) {
            let reg = &mut self.picture.regs[r as usize];
            reg.likely = narrower(reg.likely, seen);
        }
        if let Some(to) = self.g.one.and_then(|one| one.begins_to_turn(pc)) {
            self.makes_way_in_place(b, pc, to);
        }
        let target = || flow::target_of(d).ok_or("a jump to nowhere");
        match self.g.one.and_then(|one| one.part(pc)) {
            Some(Part::Asks { behind, filters }) => {
                return self.asks_for_a_walk(b, d, (behind, filters));
            }
            Some(Part::Holds { filters }) if self.only_a_list_walks(filters) => {
                return self.asks_for_its_function(b, d);
            }
            Some(Part::Makes { of, filters }) => return self.makes_for_a_walk(b, d, of, filters),
            Some(Part::Gives { filters }) => return self.gives_a_walk(b, d, filters),
            Some(Part::Made) => return self.ends_a_walk(b, d),
            Some(Part::Ends { behind }) => self.leaves_a_walk(b, pc, behind),
            Some(Part::Next { .. } | Part::Holds { .. }) | None => {}
        }
        match d.op {
            Op::NOP => {}
            _ if self.g.flow.is_nothing(d) => {}
            // In how many loops that is the runtime finds by itself.
            Op::STEPS => self.picture.ahead -= i64::from(d.b_u),
            Op::LOADNULL => self.set(b, next, d.a, What::Null, Kinds::NULL),
            Op::LOADINT => {
                let v = self.int(b, i64::from(d.b_s));
                self.set(b, next, d.a, What::Int(v), Kinds::INT);
            }
            Op::LOADBOOL => {
                let v = self.bool(b, d.b_u != 0);
                self.set(b, next, d.a, What::Bool(v), Kinds::BOOL);
            }
            Op::LOADK => {
                let what = self.konst(b, d.b_u)?;
                self.gives(b, d, what);
                self.is_lent(d.a, By::Always, None);
            }
            Op::MOV if self.is_shared(d.b_u) => self.gets_shared(b, d),
            Op::MOV if self.is_shared(d.a) => self.puts_shared(b, d)?,
            Op::MOV => {
                self.look_if_unseen(b, d.b_u)?;
                let of = self.picture.regs[d.b_u as usize];
                self.set(b, next, d.a, of.what, of.likely);
                self.picture.regs[d.a as usize].null_of = of.null_of;
                self.is_lent(
                    d.a,
                    match of.stored {
                        true => By::Place(d.b_u),
                        false => of.by,
                    },
                    of.root(),
                );
                self.goes_along(next, d.b_u, d.a);
            }
            Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD => {
                self.arithmetic(b, d, Of::Reg(d.b_u), Of::Reg(d.c))?;
            }
            Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK => {
                self.arithmetic(b, d, Of::Reg(d.b_u), Of::Const(d.c))?;
            }
            Op::NEG => {
                let x = Of::Reg(d.b_u);
                let what = match self.is(d.b_u)? {
                    Is::Another(_) => return self.by_the_runtime(b, d),
                    Is::Number(tag) => {
                        let x = self.get(b, pc, x, tag)?;
                        self.negated(b, pc, x)?
                    }
                    _ if self.goes_on_with(b, pc, &[(x, value::INT)])? => {
                        let x = self.get(b, pc, x, value::INT)?;
                        self.negated(b, pc, x)?
                    }
                    _ => {
                        let ints_first = [value::INT, value::FLOAT];
                        self.of_either(b, d, &[x], ints_first, |w, b, x| w.negated(b, pc, x[0]))?
                    }
                };
                self.gives(b, d, what);
            }
            Op::NOT => match self.truth(b, pc, d.b_u)? {
                Some(yes) => {
                    let no = b.ins().bxor_imm_s(yes, 1);
                    self.gives(b, d, What::Bool(no));
                }
                None => self.by_the_runtime(b, d)?,
            },
            Op::LTJ | Op::LEJ if self.are_floats(d)? => {
                let of = |w: &Self, r: u32| match w.is(r) {
                    Ok(Is::Number(tag)) => tag,
                    _ => value::FLOAT,
                };
                let (p, q) = (of(self, d.a), of(self, d.b_u));
                let x = self.get(b, pc, Of::Reg(d.a), p)?;
                let y = self.get(b, pc, Of::Reg(d.b_u), q)?;
                let (x, y) = (self.float(b, x)?, self.float(b, y)?);
                let how = match d.op {
                    Op::LEJ => FloatCC::LessThanOrEqual,
                    _ => FloatCC::LessThan,
                };
                let holds = b.ins().fcmp(how, x, y);
                let (yes, no) = (b.create_block(), b.create_block());
                b.ins().brif(holds, yes, no);
                // Two that are in order are no NaN.
                b.switch_to_block(no);
                let nan = b.ins().fcmp(FloatCC::Unordered, x, y);
                self.leave_if(b, nan, pc, false);
                let on = b.create_block();
                b.ins().jump(on, &[]);
                self.comes_to(b, next, on)?;
                self.comes_to(b, target()?, yes)?;
                self.filled = true;
            }
            Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ => {
                let (x, y) = (Of::Reg(d.a), Of::Reg(d.b_u));
                match self.compare(b, d, x, y)? {
                    Some(yes) => match d.op {
                        Op::NEJ => self.branch(b, yes, next, target()?)?,
                        _ => self.branch(b, yes, target()?, next)?,
                    },
                    None => self.by_the_runtime(b, d)?,
                }
            }
            Op::EQ | Op::LT | Op::LE | Op::EQK | Op::LTK | Op::LEK => {
                let y = match d.op {
                    Op::EQK | Op::LTK | Op::LEK => Of::Const(d.c),
                    _ => Of::Reg(d.c),
                };
                match self.compare(b, d, Of::Reg(d.b_u), y)? {
                    Some(yes) => self.gives(b, d, What::Bool(yes)),
                    None => self.by_the_runtime(b, d)?,
                }
            }
            Op::TEST if self.g.one.is_some_and(|one| one.asks_for(pc).is_some()) => {
                self.ask(b, d)?;
            }
            Op::TEST | Op::TESTN if self.is_told(d.a).is_some() => {
                let jumps = self.is_told(d.a) == Some(d.op == Op::TEST);
                self.go(b, if jumps { target()? } else { next })?;
            }
            Op::TEST | Op::TESTN => match self.truth(b, pc, d.a)? {
                Some(yes) => match d.op {
                    Op::TEST => self.branch(b, yes, target()?, next)?,
                    _ => self.branch(b, yes, next, target()?)?,
                },
                None => self.by_the_runtime(b, d)?,
            },
            // Where it jumps it writes nothing.
            Op::TESTSET => match self.truth(b, pc, d.b_u)? {
                Some(yes) => {
                    let (stays, jumps) = (b.create_block(), b.create_block());
                    b.ins().brif(yes, stays, jumps);
                    self.comes_to(b, target()?, jumps)?;
                    b.switch_to_block(stays);
                    let of = self.picture.regs[d.b_u as usize];
                    if d.a != d.b_u {
                        self.set(b, next, d.a, of.what, of.likely);
                    }
                }
                None => self.by_the_runtime(b, d)?,
            },
            Op::JMP | Op::LOOP => self.go(b, target()?)?,
            Op::FORPREP => {
                let (start, limit) = self.window(b, d)?;
                let none = b.ins().icmp(IntCC::SignedGreaterThanOrEqual, start, limit);
                let (skip, runs) = (b.create_block(), b.create_block());
                b.ins().brif(none, skip, runs);
                self.comes_to(b, target()?, skip)?;
                b.switch_to_block(runs);
                let width = b.ins().isub(limit, start);
                let wide = b
                    .ins()
                    .icmp_imm_s(IntCC::UnsignedGreaterThan, width, MAX_TURNS);
                self.leave_if(b, wide, pc, false);
                self.set(b, next, d.a + 3, What::Int(start), Kinds::INT);
            }
            Op::FORLOOP => {
                let (now, limit) = self.window(b, d)?;
                let n = if self.counted_by(target()?) == Some(d.a) {
                    // An index below the limit isn't the last int there is.
                    if self.g.audits {
                        let past = b.ins().icmp(IntCC::SignedGreaterThanOrEqual, now, limit);
                        self.is_so(b, past);
                    }
                    b.ins().iadd_imm_s(now, 1)
                } else {
                    let one = self.int(b, 1);
                    let (n, over) = b.ins().sadd_overflow(now, one);
                    self.leave_if(b, over, pc, false);
                    n
                };
                // Where a list that every turn reads ends in front of the limit, this one does
                // too, and the VM goes on with the turn that has no such item.
                let head = target()?;
                let most = self.picture.most.as_ref();
                let most = most.filter(|least| least.pc == head).map(|least| least.is);
                let stop = most.unwrap_or(limit);
                let more = b.ins().icmp(IntCC::SignedLessThan, n, stop);
                let (again, mut out) = (b.create_block(), b.create_block());
                b.ins().brif(more, again, out);
                if most.is_some() {
                    b.switch_to_block(out);
                    let left = b.ins().icmp(IntCC::SignedLessThan, n, limit);
                    let was = self.picture.clone();
                    self.set(b, head, d.a, What::Int(n), Kinds::INT);
                    self.set(b, head, d.a + 3, What::Int(n), Kinds::INT);
                    self.leave_if(b, left, head, false);
                    self.picture = was;
                    out = b.create_block();
                    b.ins().jump(out, &[]);
                }
                self.comes_to(b, next, out)?;
                b.switch_to_block(again);
                let was = self.picture.clone();
                self.set(b, target()?, d.a, What::Int(n), Kinds::INT);
                self.set(b, target()?, d.a + 3, What::Int(n), Kinds::INT);
                let on = b.create_block();
                b.ins().jump(on, &[]);
                self.comes_to(b, target()?, on)?;
                self.picture = was;
                self.filled = true;
            }
            Op::GETFIELD => self.getfield(b, d)?,
            Op::SETFIELD => {
                let put = self.will_put(b, d.a, d.c)?;
                self.setfield(b, d)?;
                self.into = None;
                self.tells(b, put)?;
            }
            Op::GETINDEX => self.getindex(b, d)?,
            Op::SETINDEX => {
                let put = self.will_put(b, d.a, d.c)?;
                self.setindex(b, d)?;
                self.into = None;
                self.tells(b, put)?;
            }
            Op::GETUP => self.getup(b, d)?,
            Op::SETUP => self.setup(b, d)?,
            Op::ITERPREP if self.g.flow.begins.contains_key(&pc) => self.begins_a_walk(b, d)?,
            Op::ITERNEXT => {
                let list = self.as_one(b, pc, d.a + 1, value::LIST)?;
                let n = self.as_one(b, pc, d.a + 2, value::INT)?;
                let list = self.ask_list(b, list);
                let more = b.ins().icmp(IntCC::UnsignedLessThan, n, list.len);
                let (has, out) = (b.create_block(), b.create_block());
                b.ins().brif(more, has, out);
                self.comes_to(b, target()?, out)?;
                b.switch_to_block(has);
                let likely = self.g.leaves(pc);
                let far = b.ins().imul_imm_s(n, value::SIZE as i64);
                let at = b.ins().iadd(list.items, far);
                // What a builtin hands its function is whatever it is: only in the function can
                // the body leave where that isn't as expected.
                let asked = match self.g.is_sealed(pc) {
                    true => Kinds::ANY,
                    false => likely,
                };
                let what = self.read(b, pc, at, asked, Holds::Nobody);
                let n = b.ins().iadd_imm_s(n, 1);
                let from = self.picture.regs[d.a as usize + 1].root();
                let of = self.block_in(d.a + 1);
                self.set(b, next, d.a + 2, What::Int(n), Kinds::INT);
                self.set(b, next, d.a + 3, what, likely);
                self.is_lent(d.a + 3, By::Item, from);
                self.came_out_of(d.a + 3, of, By::Item);
            }
            Op::INTERP | Op::INTERP_L if self.goes_behind(b, d)? => {}
            Op::MAPOF => self.mapof(b, d)?,
            Op::LISTOF => self.listof(b, d)?,
            Op::NEWMAP | Op::NEWLIST => self.new_one(b, d)?,
            Op::CLOSURE => self.closure(b, d)?,
            Op::RET => self.returns(b, d)?,
            Op::CALLF | Op::CALL => self.call(b, d)?,
            Op::CALLM | Op::CALLM_L if self.g.flow.method(self.g.f, d).is_some() => {
                self.call_method(b, d)?;
            }
            Op::CALLM if is_push(self.g.f, d) => {
                let put = self.will_put(b, d.a, d.a + 1)?;
                self.push(b, d)?;
                self.into = None;
                self.tells(b, put)?;
            }
            Op::CALLM | Op::CALLM_L if popped_from(self.g.f, d).is_some() => self.pop(b, d)?,
            Op::CALLM if is_repeat(self.g.f, d) => self.repeats(b, d)?,
            _ if length_of(self.g.f, d).is_some() => self.length(b, d)?,
            _ => match numbers::call_of(self.g.f, d) {
                Some((does, args)) => self.builtin(b, d, does, &args)?,
                None => self.asks(b, d)?,
            },
        }
        Ok(())
    }

    /// Whether the register holds the function that is written behind this question:
    /// it goes on where it does, and jumps where not.
    fn ask(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let one = self.g.one.ok_or("a question about no call in place")?;
        let func = one.asks_for(d.pc).ok_or("no question is asked here")?;
        let target = flow::target_of(d).ok_or("a jump to nowhere")?;
        let (tag, held) = self.look(b, d.a)?;
        let (some, ours, other) = (b.create_block(), b.create_block(), b.create_block());
        let not = b.create_block();
        let is = b
            .ins()
            .icmp_imm_s(IntCC::Equal, tag, i64::from(value::FUNC));
        b.ins().brif(is, some, not);
        self.comes_to(b, target, not)?;
        b.switch_to_block(some);
        self.is_seen_as(d.a, What::Block(value::FUNC, held));
        let row = b.ins().load(ADDRESS, held, block::ROW as i32);
        let rows = b.use_var(self.rows);
        let its = b.ins().iadd_imm_s(rows, i64::from(func) * ROW);
        let same = b.ins().icmp(IntCC::Equal, row, its);
        b.ins().brif(same, ours, other);
        self.comes_to(b, target, other)?;
        self.comes_to(b, d.pc + d.width, ours)?;
        self.filled = true;
        Ok(())
    }

    /// `d` leaves `what` in its first register.
    pub(super) fn gives(&mut self, b: &mut Builder, d: &DecodedInstr, what: What) {
        let likely = match what {
            What::Any(..) => self.g.leaves(d.pc),
            what => match what.tag() {
                Some(value::INT) => Kinds::INT,
                Some(value::FLOAT) => Kinds::FLOAT,
                Some(value::BOOL) => Kinds::BOOL,
                Some(value::NULL) => Kinds::NULL,
                _ => self.g.leaves(d.pc),
            },
        };
        self.set(b, d.pc + d.width, d.a, what, likely);
    }

    pub(super) fn konst(&mut self, b: &mut Builder, k: u32) -> Made<What> {
        match self.g.f.constants.get(k as usize) {
            Some(Constant::Int(n)) => Ok(What::Int(self.int(b, *n))),
            Some(Constant::Float(n)) => {
                let v = match self.everywhere.get(&(value::FLOAT, n.to_bits())) {
                    Some(v) => *v,
                    None => b.ins().f64const(*n),
                };
                self.others.insert(v.index(), n.to_bits());
                Ok(What::Float(v))
            }
            Some(Constant::Bool(is)) => Ok(What::Bool(self.bool(b, *is))),
            // The function's constants hold it for as long as the program runs.
            Some(Constant::Str(_)) => {
                if let Some(text) = self.read.get(&k) {
                    return Ok(What::Block(value::STR, *text));
                }
                let (func, own) = match self.g.one {
                    Some(one) => one.constant(k),
                    None => (self.g.func, k),
                };
                let rows = b.use_var(self.rows);
                let at = called::row(func, ROW_CONSTS).ok_or(called::TOO_HIGH)?;
                let all = b.ins().load(ADDRESS, rows, at);
                let text = b.ins().load(types::I64, all, Self::slot(own) + PAYLOAD);
                self.texts.insert(text.index(), k);
                Ok(What::Block(value::STR, text))
            }
            _ => Err("a constant of no kind".to_string()),
        }
    }

    /// What a register is, as far as anybody can say before it is asked. Null is
    /// left out: whoever wants a number of it has an error.
    pub(super) fn is(&self, r: u32) -> Made<Is> {
        let of = |tag: u8| match tag {
            value::INT | value::FLOAT => Is::Number(tag),
            tag => Is::Another(tag),
        };
        if let Some(tag) = self.what(r)?.tag() {
            return Ok(of(tag));
        }
        let likely = self.picture.regs[r as usize].likely;
        if likely == Kinds::ANY {
            return Ok(Is::Nobody);
        }
        let likely = likely.without(Kinds::NULL);
        if likely == Kinds::INT.or(Kinds::FLOAT) {
            return Ok(Is::Either);
        }
        Ok(tag_of(likely).map_or(Is::Nobody, of))
    }

    pub(super) fn is_of(&self, of: Of) -> Made<Is> {
        Ok(match of {
            Of::Reg(r) => self.is(r)?,
            Of::Const(k) => match self.g.f.constants.get(k as usize) {
                Some(Constant::Int(_)) => Is::Number(value::INT),
                Some(Constant::Float(_)) => Is::Number(value::FLOAT),
                Some(Constant::Bool(_)) => Is::Another(value::BOOL),
                _ => Is::Another(value::STR),
            },
        })
    }

    /// The operand as a value of `tag`: the body leaves at `pc` where it is none.
    pub(super) fn get(&mut self, b: &mut Builder, pc: u32, of: Of, tag: u8) -> Made<What> {
        match of {
            Of::Reg(r) => {
                let v = self.as_one(b, pc, r, tag)?;
                Ok(What::of(tag, v))
            }
            Of::Const(k) => self.konst(b, k),
        }
    }

    /// The operand, whatever it is.
    pub(super) fn whole_of(&mut self, b: &mut Builder, of: Of) -> Made<What> {
        match of {
            Of::Reg(r) => {
                self.look_if_unseen(b, r)?;
                self.what(r)
            }
            Of::Const(k) => self.konst(b, k),
        }
    }

    /// The runtime does `d` in a block that seldom runs, and what it left is the
    /// variables' of `gives`: a value of the tag `is`, or the body leaves behind `d`.
    /// The picture is the one before it.
    ///
    /// So `d` may run no function of the script's, which could change what the picture has: a
    /// method comes here where its receiver is known to be a list, and `x.len()` for a text
    /// alone ([`Walk::length`]).
    pub(super) fn aside_gives(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
        gives: (Variable, Variable),
        is: Option<u8>,
    ) -> Made<()> {
        let (r, next) = (d.a as usize, d.pc + d.width);
        let of = self.picture.regs[r].what;
        let is_a_list = d.op == Op::CALLM && matches!(of, What::Block(value::LIST, _));
        if may_run_others(self.g.f, d) && !is_a_list && length_of(self.g.f, d).is_none() {
            return Err(format!(
                "{} runs a function aside, at {}",
                d.op.mnemonic(),
                d.pc
            ));
        }
        let mut was = self.picture.clone();
        self.keep_what_it_lent(&mut was, d);
        self.done_aside(b, d);
        let (tag, bits) = self.look(b, d.a)?;
        if let Some(is) = is {
            self.has_to_be(b, next, tag, is);
        }
        // What it left may be new, a text say, and nobody but its place holds it. So
        // it stays there. Where the code goes on taking that place for one that owns
        // nothing, it is not gone on with.
        let is_plain = is.is_some_and(|is| is < value::OWNS);
        if !is_plain && !was.regs[r].owns {
            if self.is_aside {
                was.regs[r].owns = true;
            } else {
                let owns = i64::from(value::OWNS);
                let plain = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, tag, owns);
                self.or_aside(b, plain, next);
            }
        }
        self.picture.regs[r].owns = was.regs[r].owns && !is_plain;
        b.def_var(gives.0, tag);
        b.def_var(gives.1, bits);
        let mut before = was.clone();
        before.regs[r] = Reg {
            what: What::Any(tag, bits),
            stored: false,
            ..was.regs[r]
        };
        self.lend_again(b, next, &before);
        self.picture = was;
        Ok(())
    }

    /// The kinds an operand can be of, whatever anybody expects.
    pub(super) fn can_be(&self, of: Of) -> Made<Kinds> {
        match of {
            Of::Reg(r) => Ok(self.what(r)?.tag().map_or(Kinds::ANY, kinds_with)),
            Of::Const(_) => self.kinds_of(of),
        }
    }

    /// The kinds an operand is expected to be of. That is no proof: who takes it
    /// for one of them has to ask.
    pub(super) fn kinds_of(&self, of: Of) -> Made<Kinds> {
        Ok(match of {
            Of::Reg(r) => match self.what(r)?.tag() {
                Some(tag) => kinds_with(tag),
                // Where no call that the program names brings a value, nobody knows.
                None => match self.picture.regs[r as usize].likely {
                    none if none == Kinds::default() => Kinds::ANY,
                    likely => likely,
                },
            },
            Of::Const(k) => match self.g.f.constants.get(k as usize) {
                Some(Constant::Int(_)) => Kinds::INT,
                Some(Constant::Float(_)) => Kinds::FLOAT,
                Some(Constant::Bool(_)) => Kinds::BOOL,
                _ => Kinds::TEXT,
            },
        })
    }

    pub(super) fn returns(&mut self, b: &mut Builder, d: &DecodedInstr) -> Made<()> {
        let pc = d.pc;
        self.look_if_unseen(b, d.a)?;
        let what = self.what(d.a)?;
        if !self.picture.called {
            let by_the_vm = IntCC::SignedGreaterThanOrEqual;
            let by_the_vm = b.ins().icmp_imm_s(by_the_vm, self.at, 0);
            self.hand_over_if(b, by_the_vm, pc);
        }
        self.count_the_unheld(b);
        // The result is counted for the caller, or moves out of the place that has it here. Nobody
        // reads any register behind this.
        match self.lender(d.a, what, |_| false) {
            Some(r) => {
                self.gives_it_away(b, r);
                self.picture.regs[r as usize] = Reg::DEAD;
            }
            None => self.count(b, what),
        }
        self.leaves_nothing(b);
        let (ctx, frame) = (b.use_var(self.ctx), b.use_var(self.frame));
        let left = b.use_var(self.steps);
        b.ins().store(left, ctx, CTX_STEPS_LEFT);
        let (tag, bits) = self.parts(b, what);
        let tag = what.tag().map_or(Tag::Is(tag), Tag::Known);
        Door::is_over(b, ctx, frame, (tag, bits));
        self.filled = true;
        Ok(())
    }
}
