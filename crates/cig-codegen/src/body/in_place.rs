// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A call written in place: what a small function does ([`crate::calls`]), as
//! machine code in the middle of its caller's.
//!
//! The function's registers are variables of the caller's body, one for each
//! kind of machine register a register's values go in. None of them is in the
//! frame, and nothing is written there but the result, once nothing can fail
//! any more. So a way that cannot go on just stops: the block the call falls
//! back to finds the frame, the caller's registers and the steps left as they
//! were before the call, and the runtime makes it from its first instruction.

use super::*;
use crate::calls::Written;

/// A small function while it is written.
struct Here<'c> {
    call: &'c Written,
    /// Its registers, where they hold an int or a bool.
    whole: BTreeMap<u32, Variable>,
    /// And where they hold a float.
    float: BTreeMap<u32, Variable>,
    blocks: BTreeMap<u32, Block>,
    /// The steps left.
    left: Variable,
    /// Those counted since `left` was written.
    owed: i64,
    /// Where the call goes when machine code cannot go on with it.
    otherwise: Block,
    /// Where it returns to, and what holds what it gives (null is held by
    /// nothing).
    done: Block,
    gave: Option<Variable>,
}

impl Here<'_> {
    fn block(&self, pc: u32) -> Result<Block, String> {
        let block = self.blocks.get(&pc).copied();
        block.ok_or_else(|| format!("pc {pc} of a call in place starts no block"))
    }

    fn target(&self, d: &DecodedInstr) -> Result<Block, String> {
        self.block(flow::target_of(d).ok_or("a jump before the function")?)
    }

    fn var(&mut self, b: &mut Builder, r: u32, t: Ty) -> Variable {
        let (held, ty) = match t {
            Ty::Float => (&mut self.float, types::F64),
            _ => (&mut self.whole, types::I64),
        };
        *held.entry(r).or_insert_with(|| b.declare_var(ty))
    }

    /// Register `r` as the instruction at `pc` reads it.
    fn get(&mut self, b: &mut Builder, pc: u32, r: u32) -> Result<Opd, String> {
        let t = self.call.types.before(pc).get(r as usize).copied();
        Ok(match t {
            Some(Ty::Null) => Opd::Null,
            Some(t) if is_held(t) => {
                let var = self.var(b, r, t);
                known(t, b.use_var(var))
            }
            _ => return Err(format!("R{r} has no type at pc {pc} of a call in place")),
        })
    }

    fn set(&mut self, b: &mut Builder, r: u32, v: Opd) {
        let (t, x) = match v {
            Opd::Bool(x) | Opd::Int(x) => (Ty::Int, x),
            Opd::Float(x) => (Ty::Float, x),
            // Its type says all of it.
            Opd::Null | Opd::Reg(_) => return,
        };
        let var = self.var(b, r, t);
        b.def_var(var, x);
    }

    /// Have the steps counted so far taken from those left, ahead of a way on.
    fn settle(&mut self, b: &mut Builder) {
        if self.owed != 0 {
            let left = b.use_var(self.left);
            let left = b.ins().iadd_imm_s(left, -self.owed);
            b.def_var(self.left, left);
            self.owed = 0;
        }
    }
}

impl Emit<'_> {
    /// `callf A, B, K` of a small function: its result in `R(A)`, with no call
    /// made.
    ///
    /// The budget and the depth are looked at once, ahead of everything: the
    /// steps of the way that counts most, and the frames that would nest
    /// deepest. Where either has no room for that the runtime makes the call,
    /// and it finds the step or the frame there is none for, if there is one.
    pub(super) fn call_in_place(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
    ) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let call = self.types.call(pc).cloned();
        let call = call.ok_or_else(|| format!("the call at pc {pc} is of no small function"))?;
        let otherwise = b.create_block();
        let join = b.create_block();
        let mut args = Vec::new();
        for (n, t) in call.args() {
            let x = self.operand(b, pc, d.a + 1 + n);
            let tag = tag_of(t).ok_or("an argument of no type")?;
            args.push((n, self.guard(b, x, tag, otherwise)));
        }
        let ctx = b.use_var(self.ctx);
        let depth = b.ins().load(types::I64, ctx, CTX_DEPTH_LEFT);
        let short = b
            .ins()
            .icmp_imm_s(IntCC::SignedLessThan, depth, i64::from(call.deep()));
        self.go_on_unless(b, short, otherwise);
        let had = b.use_var(self.steps);
        if call.steps > 0 {
            let short = b
                .ins()
                .icmp_imm_s(IntCC::SignedLessThan, had, i64::from(call.steps));
            self.go_on_unless(b, short, otherwise);
        }
        let left = b.declare_var(types::I64);
        b.def_var(left, had);
        let gave = self.written_here(b, &call, &args, left, otherwise)?;
        self.put(b, pc, next, d.a, otherwise, gave);
        let left = b.use_var(left);
        b.def_var(self.steps, left);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, otherwise, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// On in a new block, or in `otherwise` where `stops` holds.
    fn go_on_unless(&mut self, b: &mut Builder, stops: Value, otherwise: Block) {
        let on = b.create_block();
        b.ins().brif(stops, otherwise, on);
        b.switch_to_block(on);
    }

    /// The call, from its first instruction to what it gives: the block being
    /// filled goes into it, and the one that is filled after it is where every
    /// way through it returns to.
    fn written_here(
        &mut self,
        b: &mut Builder,
        call: &Written,
        args: &[(u32, Opd)],
        left: Variable,
        otherwise: Block,
    ) -> Result<Opd, String> {
        let gave = match call.gives {
            Ty::Null => None,
            Ty::Float => Some(b.declare_var(types::F64)),
            _ => Some(b.declare_var(types::I64)),
        };
        let leaders = &call.flow().leaders;
        let reached = leaders.iter().filter(|pc| call.types.reached(**pc));
        let blocks = reached.map(|pc| (*pc, b.create_block())).collect();
        let mut here = Here {
            call,
            whole: BTreeMap::new(),
            float: BTreeMap::new(),
            blocks,
            left,
            owed: 0,
            otherwise,
            done: b.create_block(),
            gave,
        };
        for (r, x) in args {
            here.set(b, *r, *x);
        }
        let first = here.block(0)?;
        b.ins().jump(first, &[]);
        let end = call.code().len() as u32;
        for (i, from) in leaders.iter().enumerate() {
            let Some(block) = here.blocks.get(from).copied() else {
                continue;
            };
            let to = leaders.get(i + 1).copied().unwrap_or(end);
            b.switch_to_block(block);
            let mut pc = *from;
            while pc < to {
                let d = call.code().get(pc as usize).copied().flatten();
                let d = d.ok_or("a pc that starts no instruction in a call in place")?;
                if !self.one_here(b, &mut here, &d)? {
                    break;
                }
                pc += d.width;
            }
            if pc >= to {
                here.settle(b);
                let on = here.block(to)?;
                b.ins().jump(on, &[]);
            }
        }
        b.switch_to_block(here.done);
        Ok(match gave {
            Some(gave) => known(call.gives, b.use_var(gave)),
            None => Opd::Null,
        })
    }

    /// One instruction of it. `false` where it ends the block.
    fn one_here(
        &mut self,
        b: &mut Builder,
        here: &mut Here<'_>,
        d: &DecodedInstr,
    ) -> Result<bool, String> {
        let (pc, next, otherwise) = (d.pc, d.pc + d.width, here.otherwise);
        let f = here.call.f();
        // A check of a value's type by its name ([`crate::names`]): what it
        // comes to is known from the type, so its comparison is a constant
        // or the one way on, and nothing is written for what stands in front
        // of it.
        if let Some(named) = here.call.flow().names.at(pc).copied() {
            if pc != named.last {
                return Ok(true);
            }
            let row = here.call.types.before(pc);
            let holds = typed::checked(f, here.call.flow(), d, row);
            let holds = holds.ok_or("a check of no known type in a call in place")?;
            let Some(jumps) = named.jumps(d, holds) else {
                let v = b.ins().iconst(types::I64, i64::from(holds));
                here.set(b, d.a, Opd::Bool(v));
                return Ok(true);
            };
            here.settle(b);
            let on = match jumps {
                true => here.target(d)?,
                false => here.block(next)?,
            };
            b.ins().jump(on, &[]);
            return Ok(false);
        }
        // The second operand: a register, or a constant.
        let second = |b: &mut Builder, here: &mut Here<'_>| match d.op {
            Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK | Op::EQK | Op::LTK | Op::LEK => {
                scalar(b, f, d.c)
            }
            _ => here.get(b, pc, d.c),
        };
        match d.op {
            Op::NOP => {}
            Op::STEPS => here.owed += i64::from(d.b_u),
            Op::LOADNULL => here.set(b, d.a, Opd::Null),
            Op::LOADBOOL => {
                let v = b.ins().iconst(types::I64, i64::from(d.b_u != 0));
                here.set(b, d.a, Opd::Bool(v));
            }
            Op::LOADINT => {
                let v = b.ins().iconst(types::I64, i64::from(d.b_s));
                here.set(b, d.a, Opd::Int(v));
            }
            Op::LOADK => {
                let v = scalar(b, f, d.b_u)?;
                here.set(b, d.a, v);
            }
            Op::MOV => {
                let v = here.get(b, pc, d.b_u)?;
                here.set(b, d.a, v);
            }
            Op::ADD
            | Op::SUB
            | Op::MUL
            | Op::DIV
            | Op::MOD
            | Op::ADDK
            | Op::SUBK
            | Op::MULK
            | Op::DIVK
            | Op::MODK => {
                let x = here.get(b, pc, d.b_u)?;
                let y = second(b, here)?;
                let gives = here.call.types.after(pc, d.a);
                let v = self.reckon(b, d.op, (x, y), gives, otherwise)?;
                here.set(b, d.a, v);
            }
            Op::NEG => {
                let v = match here.get(b, pc, d.b_u)? {
                    Opd::Float(x) => Opd::Float(b.ins().fneg(x)),
                    x => {
                        let x = self.int_of(b, x);
                        let least = b.ins().icmp_imm_s(IntCC::Equal, x, i64::MIN);
                        self.go_on_unless(b, least, otherwise);
                        Opd::Int(b.ins().ineg(x))
                    }
                };
                here.set(b, d.a, v);
            }
            Op::NOT => {
                let x = here.get(b, pc, d.b_u)?;
                let truth = self.truth(b, x, otherwise);
                let not = b.ins().bxor_imm_s(truth, 1);
                let v = b.ins().uextend(types::I64, not);
                here.set(b, d.a, Opd::Bool(v));
            }
            Op::EQ | Op::EQK | Op::LT | Op::LTK | Op::LE | Op::LEK => {
                let x = here.get(b, pc, d.b_u)?;
                let y = second(b, here)?;
                let holds = match d.op {
                    Op::EQ | Op::EQK => self.equal(b, x, y, otherwise),
                    Op::LT | Op::LTK => self.ordered(b, x, y, false, otherwise),
                    _ => self.ordered(b, x, y, true, otherwise),
                };
                let v = b.ins().uextend(types::I64, holds);
                here.set(b, d.a, Opd::Bool(v));
            }
            Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ | Op::TEST | Op::TESTN => {
                here.settle(b);
                let x = here.get(b, pc, d.a)?;
                let jumps = match d.op {
                    Op::TEST | Op::TESTN => self.truth(b, x, otherwise),
                    op => {
                        let y = here.get(b, pc, d.b_u)?;
                        match op {
                            Op::EQJ | Op::NEJ => self.equal(b, x, y, otherwise),
                            Op::LTJ => self.ordered(b, x, y, false, otherwise),
                            _ => self.ordered(b, x, y, true, otherwise),
                        }
                    }
                };
                let (there, on) = (here.target(d)?, here.block(next)?);
                match d.op {
                    Op::NEJ | Op::TESTN => b.ins().brif(jumps, on, there),
                    _ => b.ins().brif(jumps, there, on),
                }
                return Ok(false);
            }
            Op::TESTSET => {
                here.settle(b);
                let x = here.get(b, pc, d.b_u)?;
                let truth = self.truth(b, x, otherwise);
                let stays = b.create_block();
                let (there, on) = (here.target(d)?, here.block(next)?);
                b.ins().brif(truth, stays, there);
                b.switch_to_block(stays);
                here.set(b, d.a, x);
                b.ins().jump(on, &[]);
                return Ok(false);
            }
            Op::JMP => {
                here.settle(b);
                let there = here.target(d)?;
                b.ins().jump(there, &[]);
                return Ok(false);
            }
            Op::CALLF => {
                let call = here.call;
                let inner = call.types.call(pc).ok_or("a call in place that is none")?;
                let mut args = Vec::new();
                for (n, _) in inner.args() {
                    args.push((n, here.get(b, pc, d.a + 1 + n)?));
                }
                let gave = self.written_here(b, inner, &args, here.left, otherwise)?;
                here.set(b, d.a, gave);
            }
            Op::CALLB | Op::CALLB_L => {
                let x = match sqrt_of(f, d) {
                    Some(Operand::Reg(r)) => here.get(b, pc, u32::from(r))?,
                    Some(Operand::Const(k)) => scalar(b, f, u32::from(k))?,
                    None => return Err("a square root with no argument".to_string()),
                };
                let v = self.root_of(b, x, otherwise);
                here.set(b, d.a, v);
            }
            Op::RET => {
                here.settle(b);
                let v = here.get(b, pc, d.a)?;
                if let (Some(gave), Opd::Bool(x) | Opd::Int(x) | Opd::Float(x)) = (here.gave, v) {
                    b.def_var(gave, x);
                }
                b.ins().jump(here.done, &[]);
                return Ok(false);
            }
            op => return Err(format!("{op:?} has no form in a call in place")),
        }
        Ok(true)
    }
}
