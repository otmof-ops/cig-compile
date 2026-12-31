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
    /// question each way makes for itself (decision 0055).
    fn condition(&mut self, deep: u8) -> Vec<Instr> {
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

/// The bytecode from `pc` on, with these registers and so many steps.
fn goes_on(code: &[Instr], mut pc: usize, regs: &[Value], mut left: i64) -> End {
    let mut all: Vec<Option<i64>> = Vec::new();
    all.extend(regs.iter().map(|v| match v {
        Value::Int(n) => Some(*n),
        Value::Bool(is) => Some(i64::from(is.get())),
        _ => None,
    }));
    let of = |all: &[Option<i64>], r: u8| all[r as usize].expect("a number is there");
    loop {
        let d = code[pc];
        let (a, b, there) = (d.a(), d.b(), |n: i64| (pc as i64 + 1 + n) as usize);
        pc = match d.op().expect("an instruction") {
            Op::STEPS => {
                if left < i64::from(d.bx()) {
                    return End::Stops(pc, left);
                }
                left -= i64::from(d.bx());
                pc + 1
            }
            Op::LOADINT => {
                all[a as usize] = Some(i64::from(d.sbx()));
                pc + 1
            }
            Op::ADDK => {
                all[a as usize] = Some(of(&all, b) + 1);
                pc + 1
            }
            Op::LTJ if of(&all, a) < of(&all, b) => there(i64::from(d.c())),
            Op::LTJ => pc + 1,
            Op::JMP => there(i64::from(d.sbx())),
            Op::LT => {
                all[a as usize] = Some(i64::from(of(&all, b) < of(&all, d.c())));
                pc + 1
            }
            Op::MOV => {
                all[a as usize] = Some(of(&all, b));
                pc + 1
            }
            op @ (Op::TEST | Op::TESTN) => match (of(&all, a) != 0) == (op == Op::TEST) {
                true => there(i64::from(d.sbx())),
                false => pc + 1,
            },
            Op::FORPREP if of(&all, a) >= of(&all, a + 1) => there(i64::from(d.sbx())),
            Op::FORPREP => {
                all[a as usize + 3] = Some(of(&all, a));
                pc + 1
            }
            Op::FORLOOP => {
                let n = of(&all, a) + 1;
                if n < of(&all, a + 1) {
                    all[a as usize] = Some(n);
                    all[a as usize + 3] = Some(n);
                    there(i64::from(d.sbx()))
                } else {
                    pc + 1
                }
            }
            Op::RET => return End::Gives(of(&all, a), left),
            op => panic!("{op:?} is none of these functions'"),
        }
    }
}

#[test]
fn a_body_leaves_with_the_steps_that_the_bytecode_has_there() {
    let (mut whole, mut stopped) = (0, 0);
    for seed in 0..60 {
        let mut any = Any(seed);
        let mut code = any.statements(0, 4);
        code.push(Instr::abc(Op::RET, any.number(), 0, 0));
        let mut f = function(14, 3, code.clone());
        f.constants = vec![Constant::Int(1)];
        let m = module(f);
        let given: Vec<Value> = (0..3).map(|_| Value::Int(any.below(4) as i64)).collect();
        let mut first = vec![Value::Null; 14];
        first[..3].clone_from_slice(&given);
        let all = 1_000_000;
        let End::Gives(_, left) = goes_on(&code, 0, &first, all) else {
            panic!("{seed}: it takes too many steps");
        };
        for mode in MODES {
            let (body, rows) = load(&m, Rule::Every, mode);
            for budget in 0..=(all - left + 2).min(80) {
                let mut frame = first.clone();
                let mut host = Recording::default();
                let (stop, ctx) = enter(&body, &rows, 0, &mut frame, budget, &mut host);
                let Stop::At(pc) = stop else {
                    panic!("{seed} {mode:?} {budget}: {stop:?}");
                };
                let ends = goes_on(&code, pc as usize, &frame, ctx.steps_left);
                let want = goes_on(&code, 0, &first, budget);
                assert_eq!(ends, want, "{seed} {mode:?} {budget}, left at {pc}");
                match (code[pc as usize].op(), ends) {
                    (Some(Op::RET), _) => whole += 1,
                    (_, End::Stops(..)) => stopped += 1,
                    _ => {}
                }
            }
        }
    }
    // Both happen, and often.
    assert!(whole > 200 && stopped > 1_000, "{whole} {stopped}");
}
