// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random functions with many ways that meet and many variables that live over
//! them: what [`super::random`] hardly makes.
//!
//! One goes forward through up to 24 blocks, and back to one now and then. Most
//! blocks are led to by several others, by tables too. Over all of that live up to
//! 80 variables, and a block makes up to 22 values that others ask for. So registers
//! run out on some of the ways that meet and not on others, and where they do meet
//! each way has the same word somewhere else.
//!
//! They keep the rules that [`super::random`] has for its own: valid by
//! construction, each comes back, and what they did shows, since every variable is
//! summed up where one ends.

use super::check::{passed, Ways};
use super::random::{arena, Random};
use super::{
    types::{F64, I32, I64},
    Block, Builder, Callee, Func, Function, IntCC, Signature, Type, Value, Variable, ADDRESS,
};

/// Functions that call each other, as [`super::random::unit`] gives them: two with
/// many ways, the second of which keeps its caller's registers, and two short ones
/// that ask for many registers at once.
pub fn unit(random: &mut Random) -> Vec<Function> {
    let signature = |random: &mut Random| {
        let more = (0..random.below(12)).map(|_| random.of(&[I64, I64, I64, F64]));
        let takes: Vec<Type> = [ADDRESS].into_iter().chain(more).collect();
        Signature::new(&takes, &[I64])
    };
    let signatures = vec![
        signature(random),
        Signature::that_keeps_registers(&[ADDRESS, I64]),
        signature(random),
        signature(random),
    ];
    let floats = random.percent(25);
    vec![
        Making::function(random, &signatures, 0, floats),
        Making::function(random, &signatures, 1, floats),
        callee(random, &signatures[2]),
        callee(random, &signatures[3]),
    ]
}

/// A short function that says of each argument what it was, and where: a sum in
/// which no two of them could change places.
fn callee(random: &mut Random, signature: &Signature) -> Function {
    let mut b = Builder::new(signature.clone());
    let first = b.create_block();
    let params = b.take_params(first);
    b.switch_to_block(first);
    let mut sum = b.ins().iconst(I64, 17);
    let mut floats = b.ins().f64const(0.5);
    let many: Vec<Value> = (0..random.below(14) as i32)
        .map(|n| {
            let v = b.ins().load(I64, params[0], arena::INTS.start + 8 * n);
            b.ins().iadd_imm_s(v, i64::from(n) + 5)
        })
        .collect();
    for (n, param) in (0..).zip(&params).skip(1) {
        if b.type_of(*param) == F64 {
            floats = b.ins().fadd(floats, *param);
        } else {
            let v = b.ins().imul_imm_s(*param, 2 * n + 3);
            sum = b.ins().iadd(sum, v);
        }
    }
    for v in many {
        let more = b.ins().imul_imm_s(sum, 5);
        sum = b.ins().isub(more, v);
    }
    let at = arena::FLOATS.start + 8 * random.below(8) as i32;
    b.ins().store(floats, params[0], at);
    b.ins().return_(&[sum]);
    b.finish()
}

/// Which nodes each one goes on in. The last one goes on nowhere, and no way
/// leads back to it or to the first.
fn shape(random: &mut Random, nodes: usize) -> Vec<Vec<usize>> {
    let last = nodes - 1;
    let loops = random.percent(50);
    let far = random.of(&[2, 3, 4, 8]);
    let to = |random: &mut Random, from: usize| {
        let any = 1 + random.below(last);
        match loops && random.percent(8) && any < last {
            true => any,
            false => (from + 1 + random.below(far)).min(last),
        }
    };
    let ways = |random: &mut Random, from: usize| match random.below(100) {
        _ if from == last => Vec::new(),
        0..=19 => vec![to(random, from)],
        20..=84 => vec![to(random, from), to(random, from)],
        85..=96 => (0..2 + random.below(4)).map(|_| to(random, from)).collect(),
        _ => Vec::new(),
    };
    (0..nodes).map(|from| ways(random, from)).collect()
}

/// One function being made.
struct Making<'a> {
    random: &'a mut Random,
    b: Builder,
    /// The values that may be used in the block being filled.
    there: Vec<Value>,
    variables: Vec<Variable>,
    kinds: Vec<Type>,
    arena: Variable,
    /// What it did so far, of the ints and of the floats.
    sum: Variable,
    floats: Variable,
    units: Vec<(Func, Signature)>,
    /// Most of what it has are floats.
    floaty: bool,
}

impl Making<'_> {
    fn function(random: &mut Random, unit: &[Signature], own: usize, floaty: bool) -> Function {
        let mut b = Builder::new(unit[own].clone());
        let gives = unit[own].returns.len();
        let nodes = 3 + random.below(if own == 0 { 22 } else { 7 });
        let last = nodes - 1;
        let ways = shape(random, nodes);
        // A node that is gone back to counts, and leaves for the last one at zero.
        let mut counts = vec![false; nodes];
        for (from, to) in ways.iter().enumerate() {
            to.iter().for_each(|to| counts[*to] |= *to <= from);
        }
        let bodies: Vec<Block> = (0..nodes).map(|_| b.create_block()).collect();
        let mut heads = bodies.clone();
        for n in (0..nodes).filter(|n| counts[*n]) {
            heads[n] = b.create_block();
        }
        let cold = random.of(&[0, 15, 40, 60]);
        for body in &bodies[1..] {
            if random.percent(cold) {
                b.set_cold_block(*body);
            }
        }
        // Which blocks every way to a block passes.
        let mut on = vec![Vec::new(); b.f.blocks.len()];
        for n in 0..nodes {
            on[bodies[n].index()] = ways[n].iter().map(|to| heads[*to].index()).collect();
            if counts[n] {
                on[heads[n].index()] = vec![bodies[last].index(), bodies[n].index()];
            }
        }
        let before = passed(&Ways::of(&on), bodies[0].index());

        let most = random.of(&[4, 10, 24, 80]);
        let kinds: Vec<Type> = (0..2 + random.below(most))
            .map(|_| match floaty {
                true => random.of(&[I64, F64, F64, F64, F64]),
                false => random.of(&[I64, I64, I64, I64, I64, I32, F64]),
            })
            .collect();
        let variables = kinds.iter().map(|ty| b.declare_var(*ty)).collect();
        let (arena, sum) = (b.declare_var(ADDRESS), b.declare_var(I64));
        let (floats, left) = (b.declare_var(F64), b.declare_var(I64));
        let units = (own + 1..unit.len())
            .map(|n| {
                let sig = b.import_signature(unit[n].clone());
                (
                    b.import_function(Callee::Unit(n as u32), sig),
                    unit[n].clone(),
                )
            })
            .collect();
        let params = b.take_params(bodies[0]);
        b.switch_to_block(bodies[0]);
        b.def_var(arena, params[0]);
        let turns = b.ins().iconst(I64, if own == 0 { 12 } else { 5 });
        b.def_var(left, turns);

        let mut made: Vec<Vec<Value>> = vec![Vec::new(); on.len()];
        let mut making = Making {
            random,
            b,
            there: params[1..].to_vec(),
            variables,
            kinds,
            arena,
            sum,
            floats,
            units,
            floaty,
        };
        for n in 0..making.variables.len() {
            if making.random.percent(70) {
                making.write(n);
            }
        }
        // The blocks lie in the order they are filled in.
        let mut order: Vec<usize> = (1..nodes).collect();
        if making.random.percent(25) {
            for n in (1..order.len()).rev() {
                order.swap(n, making.random.below(n + 1));
            }
        }
        for n in [0].into_iter().chain(order) {
            let own = bodies[n].index();
            if counts[n] {
                making.b.switch_to_block(heads[n]);
                let was = making.b.use_var(left);
                let is = making.b.ins().iadd_imm_s(was, -1);
                making.b.def_var(left, is);
                let ins = making.b.ins();
                let ends = ins.icmp_imm_s(IntCC::SignedLessThanOrEqual, is, 0);
                making.b.ins().brif(ends, bodies[last], bodies[n]);
            }
            if n > 0 {
                making.b.switch_to_block(bodies[n]);
                making.there.clear();
                let mut at = own;
                while let Some(up) = before[at].filter(|up| *up != at) {
                    at = up;
                    making.there.extend(&made[at]);
                }
            }
            let old = if n == 0 { 0 } else { making.there.len() };
            making.fill(n == 0);
            made[own] = making.there[old..].to_vec();
            let on: Vec<Block> = ways[n].iter().map(|to| heads[*to]).collect();
            making.go_on(&on, gives);
        }
        making.b.finish()
    }

    /// What stands in a block's middle.
    fn fill(&mut self, is_first: bool) {
        if self.random.percent(if is_first { 70 } else { 12 }) {
            for _ in 0..self.random.below(22) {
                let v = match self.random.percent(40) {
                    true => self.value(I64),
                    false if self.floaty => self.float(),
                    false => self.fresh(),
                };
                self.there.push(v);
            }
        }
        for _ in 0..self.random.below(6) {
            let v = match self.random.below(100) {
                0..=39 => {
                    let n = self.random.below(self.variables.len());
                    self.write(n);
                    continue;
                }
                40..=54 => {
                    let var = self.random.of(&self.variables);
                    self.b.use_var(var)
                }
                55..=64 => self.fresh(),
                65..=74 => {
                    let (x, y) = (self.value(I64), self.value(I64));
                    self.b.ins().iadd(x, y)
                }
                75..=79 => {
                    let (x, y) = (self.value(I64), self.value(I64));
                    let y = self.b.ins().bor_imm_s(y, 1);
                    let x = self.b.ins().ushr_imm_u(x, 1);
                    self.b.ins().sdiv(x, y)
                }
                80..=83 => {
                    let (x, y) = (self.value(F64), self.value(F64));
                    self.b.ins().fadd(x, y)
                }
                84..=91 => {
                    let v = self.value(I64);
                    self.sum_up(v);
                    continue;
                }
                _ => self.call(),
            };
            self.there.push(v);
        }
        if self.random.percent(25) {
            let share = self.random.of(&[20, 60, 100]);
            for v in self.there.clone() {
                if self.random.percent(share) {
                    self.sum_up(v);
                }
            }
        }
    }

    /// The function goes on in one of these, or ends where there is none.
    fn go_on(&mut self, on: &[Block], gives: usize) {
        match on {
            [] => {
                if self.random.percent(50) {
                    for v in self.there.clone() {
                        self.sum_up(v);
                    }
                }
                self.leave(gives);
            }
            [one] => self.b.ins().jump(*one, &[]),
            [then, other] => {
                let v = self.value(I64);
                let by = self.random.below(3) as i64;
                let v = self.b.ins().ushr_imm_u(v, by);
                let one = self.b.ins().iconst(I64, 1);
                let bit = self.b.ins().band(v, one);
                let zero = self.b.ins().icmp_imm_s(IntCC::Equal, bit, 0);
                self.b.ins().brif(zero, *then, *other);
            }
            [default, to @ ..] => {
                let v = self.value(I64);
                let most = self.b.ins().iconst(I64, 7);
                let v = self.b.ins().band(v, most);
                let v = self.b.ins().ireduce(I32, v);
                self.b.ins().br_table(v, *default, to);
            }
        }
    }

    /// A value of that type: one that is there, what a variable has, or a new one.
    fn value(&mut self, ty: Type) -> Value {
        let there = self.there.iter().copied();
        let there: Vec<Value> = there.filter(|v| self.b.type_of(*v) == ty).collect();
        let held = self.variables.iter().zip(&self.kinds);
        let held: Vec<Variable> = held
            .filter(|(_, kind)| **kind == ty)
            .map(|(var, _)| *var)
            .collect();
        match self.random.below(10) {
            0..=4 if !there.is_empty() => self.random.of(&there),
            5..=7 if !held.is_empty() => {
                let var = self.random.of(&held);
                self.b.use_var(var)
            }
            _ if ty == I32 => {
                let v = self.value(I64);
                self.b.ins().ireduce(I32, v)
            }
            _ if ty == F64 => self.float(),
            8 => {
                let n = self.random.int();
                self.b.ins().iconst(I64, n)
            }
            _ => self.fresh(),
        }
    }

    /// An int out of the arena, and a little more: no two of them are alike.
    fn fresh(&mut self) -> Value {
        let at = arena::INTS.start + 8 * self.random.below(16) as i32;
        let arena = self.b.use_var(self.arena);
        let v = self.b.ins().load(I64, arena, at);
        let more = 1 + self.random.below(1000) as i64;
        self.b.ins().iadd_imm_s(v, more)
    }

    fn float(&mut self) -> Value {
        let at = arena::FLOATS.start + 8 * self.random.below(5) as i32;
        let arena = self.b.use_var(self.arena);
        self.b.ins().load(F64, arena, at)
    }

    fn write(&mut self, n: usize) {
        let v = self.value(self.kinds[n]);
        self.b.def_var(self.variables[n], v);
    }

    fn call(&mut self) -> Value {
        let which = self.random.below(self.units.len());
        let (func, signature) = self.units[which].clone();
        let mut with = vec![self.b.use_var(self.arena)];
        for ty in &signature.params[1..] {
            with.push(self.value(*ty));
        }
        let given = self.b.ins().call(func, &with);
        match given.first() {
            Some(v) => *v,
            None => self.fresh(),
        }
    }

    /// The value goes into what the function says it did.
    fn sum_up(&mut self, v: Value) {
        let v = match self.b.type_of(v) {
            F64 => {
                let sum = self.b.use_var(self.floats);
                let sum = self.b.ins().fadd(sum, v);
                return self.b.def_var(self.floats, sum);
            }
            I32 => self.b.ins().uextend(I64, v),
            _ => v,
        };
        let sum = self.b.use_var(self.sum);
        let sum = self.b.ins().imul_imm_s(sum, 7);
        let sum = self.b.ins().iadd(sum, v);
        self.b.def_var(self.sum, sum);
    }

    fn leave(&mut self, gives: usize) {
        for var in self.variables.clone() {
            let v = self.b.use_var(var);
            self.sum_up(v);
        }
        let arena = self.b.use_var(self.arena);
        let floats = self.b.use_var(self.floats);
        self.b.ins().store(floats, arena, arena::FLOATS.start + 56);
        let sum = self.b.use_var(self.sum);
        if gives == 0 {
            self.b.ins().store(sum, arena, arena::INTS.start + 40);
            self.b.ins().return_(&[]);
        } else {
            self.b.ins().return_(&[sum]);
        }
    }
}
