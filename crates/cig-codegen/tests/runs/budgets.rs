// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Steps. Machine code takes many with one question, also those of what stands behind an
//! `if` or in front of one, and the bytecode takes each where it stands. Whoever leaves a body
//! goes on with exactly the steps that the bytecode would have there, however many there were
//! at the beginning.

use super::*;

const MODES: [Mode; 2] = [Mode::Walked, Mode::WalkedAudited];

/// Numbers that look random (splitmix64).
struct Any(u64);

impl Any {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ z >> 31) % n
    }

    /// One of the three registers that the function has its numbers in.
    fn number(&mut self) -> u8 {
        self.below(3) as u8
    }

    /// Statements `deep` loops inside: numbers that are added to, an `if` with an `else` or
    /// without, or with a condition of several parts, a loop of none to three turns, and a return.
    /// The first says how deep it is.
    fn statements(&mut self, deep: u8, most: u64) -> Vec<Instr> {
        let mut all = vec![steps(deep, 1 + self.below(4) as u16)];
        for _ in 0..=self.below(3) {
            let what = if most == 0 { 0 } else { self.below(10) };
            match what {
                1..=4 => {
                    let some = self.statements(deep, most - 1);
                    let mut other = match self.below(3) {
                        0 => self.statements(deep, most - 1),
                        _ => Vec::new(),
                    };
                    let mut then = some;
                    if !other.is_empty() {
                        then.push(Instr::asbx(Op::JMP, 0, other.len() as i16));
                    }
                    all.push(Instr::abc(Op::LTJ, self.number(), self.number(), 1));
                    all.push(Instr::asbx(Op::JMP, 0, then.len() as i16));
                    all.extend(then);
                    all.append(&mut other);
                }
                5 | 6 if deep < 2 => {
                    let first = 3 + 4 * deep;
                    let turns = self.below(4) as i16;
                    let window = [(first, 0), (first + 1, turns), (first + 2, 1)];
                    all.extend(window.map(|(r, n)| Instr::asbx(Op::LOADINT, r, n)));
                    let turn = self.statements(deep + 1, most - 1);
                    let len = turn.len() as i16 + 1;
                    all.push(Instr::asbx(Op::FORPREP, first, len));
                    all.extend(turn);
                    all.push(Instr::asbx(Op::FORLOOP, first, -len));
                    all.push(steps(deep, 1 + self.below(3) as u16));
                }
                8 | 9 => {
                    let then = self.statements(deep, most - 1);
                    all.extend(self.condition(deep));
                    all.push(Instr::asbx(Op::TESTN, IS, then.len() as i16));
                    all.extend(then);
                }
                7 => {
                    let r = self.number();
                    all.push(Instr::abc(Op::LTJ, self.number(), r, 1));
                    all.push(Instr::asbx(Op::JMP, 0, 1));
                    all.push(Instr::abc(Op::RET, r, 0, 0));
                }
                _ => {
                    let r = self.number();
                    all.push(Instr::abc(Op::ADDK, r, r, 0));
                }
            }
            if self.below(3) == 0 {
                all.push(steps(deep, 1 + self.below(3) as u16));
            }
        }
        all
    }
}

/// The registers that have an answer: the one that is asked, and one of a condition's own.
const IS: u8 = 12;
const PART: u8 = 13;

impl Any {
    /// `x < y and z < w`, `or`, and more of them. Each part puts its answer into one register, and one
    /// that settles it goes on behind all parts, where that's asked. What stands in front of the
    /// question each way makes for itself (decision 0055). Some have their answer in the program.
    fn condition(&mut self, deep: u8) -> Vec<Instr> {
        if self.below(3) == 0 {
            let says = Instr::abc(Op::LOADBOOL, IS, self.below(2) as u8, 0);
            return match self.below(2) {
                0 => vec![says],
                _ => vec![steps(deep, 1 + self.below(3) as u16), says],
            };
        }
        let is_settled = self.below(2) == 0;
        let mut parts: Vec<Instr> = Vec::new();
        for n in 0..=self.below(3) {
            let mut part = vec![Instr::abc(Op::LT, PART, self.number(), self.number())];
            if self.below(2) == 0 {
                part.push(steps(deep, 1 + self.below(3) as u16));
            }
            if n > 0 {
                let op = if is_settled { Op::TEST } else { Op::TESTN };
                part.push(Instr::asbx(op, PART, parts.len() as i16));
            }
            parts.splice(0..0, part);
        }
        if self.below(2) == 0 {
            parts.push(steps(deep, 1 + self.below(3) as u16));
        }
        parts.push(Instr::abc(Op::MOV, IS, PART, 0));
        parts
    }
}

/// How a run ends: with a number and the steps that are left, or at the instruction whose
/// steps aren't there.
#[derive(Debug, PartialEq)]
enum End {
    Gives(i64, i64),
    Stops(usize, i64),
}

/// A run on the bytecode: its registers, where it is, and the steps that are left.
#[derive(Clone)]
struct Run {
    regs: Vec<Value>,
    pc: usize,
    left: i64,
}

impl Run {
    fn number(&self, r: u8) -> i64 {
        match self.regs[r as usize] {
            Value::Int(n) => n,
            _ => panic!("R{r} has no number at {}", self.pc),
        }
    }

    fn is(&self, r: u8) -> bool {
        match self.regs[r as usize] {
            Value::Bool(is) => is.get(),
            _ => panic!("R{r} has no answer at {}", self.pc),
        }
    }

    /// The next instruction, or how the run ends there.
    fn turns(&mut self, code: &[Instr]) -> Option<End> {
        let (d, pc) = (code[self.pc], self.pc);
        let (a, b, there) = (d.a(), d.b(), |n: i64| (pc as i64 + 1 + n) as usize);
        self.pc = pc + 1;
        match d.op().expect("an instruction") {
            Op::STEPS => {
                let takes = i64::from(d.bx());
                if self.left < takes {
                    return Some(End::Stops(pc, self.left));
                }
                self.left -= takes;
            }
            Op::LOADINT => self.regs[a as usize] = Value::Int(i64::from(d.sbx())),
            Op::LOADBOOL => self.regs[a as usize] = Value::bool(b != 0),
            Op::ADDK => self.regs[a as usize] = Value::Int(self.number(b) + 1),
            Op::LTJ if self.number(a) < self.number(b) => self.pc = there(i64::from(d.c())),
            Op::LTJ => {}
            Op::JMP => self.pc = there(i64::from(d.sbx())),
            Op::LT => {
                let is = self.number(b) < self.number(d.c());
                self.regs[a as usize] = Value::bool(is);
            }
            Op::MOV => self.regs[a as usize] = self.regs[b as usize].clone(),
            op @ (Op::TEST | Op::TESTN) => {
                if self.is(a) == (op == Op::TEST) {
                    self.pc = there(i64::from(d.sbx()));
                }
            }
            Op::FORPREP if self.number(a) >= self.number(a + 1) => {
                self.pc = there(i64::from(d.sbx()));
            }
            Op::FORPREP => self.regs[a as usize + 3] = Value::Int(self.number(a)),
            Op::FORLOOP => {
                let n = self.number(a) + 1;
                if n < self.number(a + 1) {
                    self.regs[a as usize] = Value::Int(n);
                    self.regs[a as usize + 3] = Value::Int(n);
                    self.pc = there(i64::from(d.sbx()));
                }
            }
            Op::RET => return Some(End::Gives(self.number(a), self.left)),
            op => panic!("{op:?} is none of these functions'"),
        }
        None
    }

    fn ends(mut self, code: &[Instr]) -> End {
        loop {
            if let Some(end) = self.turns(code) {
                return end;
            }
        }
    }

    /// The run when it first comes to `pc`, if it does.
    fn comes_to(mut self, code: &[Instr], pc: usize) -> Option<Run> {
        while self.pc != pc {
            if self.turns(code).is_some() {
                return None;
            }
        }
        Some(self)
    }
}

/// Wherever the VM comes into the body, with however many steps.
#[test]
fn a_body_leaves_with_the_steps_that_the_bytecode_has_there() {
    let (mut whole, mut stopped, mut inside) = (0, 0, 0);
    for seed in 0..60 {
        let mut any = Any(seed);
        let mut code = any.statements(0, 4);
        code.push(Instr::abc(Op::RET, any.number(), 0, 0));
        let mut f = function(14, 3, code.clone());
        f.constants = vec![Constant::Int(1)];
        let m = module(f);
        let mut regs = vec![Value::Null; 14];
        regs[..3].fill_with(|| Value::Int(any.below(4) as i64));
        let first = Run {
            regs,
            pc: 0,
            left: 1_000_000,
        };
        for mode in MODES {
            let (body, rows) = load(&m, Rule::Every, mode);
            for from in &rows[0].resumes {
                let Some(there) = first.clone().comes_to(&code, *from as usize) else {
                    continue;
                };
                let End::Gives(_, left) = there.clone().ends(&code) else {
                    panic!("{seed}: it takes too many steps");
                };
                let takes = there.left - left;
                for budget in 0..=(takes + 2).min(80) {
                    let mut frame = there.regs.clone();
                    let mut host = Recording::default();
                    let (stop, ctx) = enter(&body, &rows, *from, &mut frame, budget, &mut host);
                    let Stop::At(pc) = stop else {
                        panic!("{seed} {mode:?} from {from} with {budget}: {stop:?}");
                    };
                    let left_there = Run {
                        regs: frame,
                        pc: pc as usize,
                        left: ctx.steps_left,
                    };
                    let mut want = there.clone();
                    want.left = budget;
                    let (ends, want) = (left_there.ends(&code), want.ends(&code));
                    let how = format!("{seed} {mode:?} from {from} with {budget}, left at {pc}");
                    assert_eq!(ends, want, "{how}");
                    inside += usize::from(*from > 0);
                    match (code[pc as usize].op(), ends) {
                        (Some(Op::RET), _) => whole += 1,
                        (_, End::Stops(..)) => stopped += 1,
                        _ => {}
                    }
                }
            }
        }
    }
    // Each of these happens, and often.
    let all = (whole, stopped, inside);
    assert!(whole > 200 && stopped > 1_000 && inside > 1_000, "{all:?}");
}
