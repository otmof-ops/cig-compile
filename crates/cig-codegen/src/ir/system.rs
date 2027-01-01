// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A body by the system's convention.
//!
//! Bodies have four words in common, and a back end may keep a register for each
//! ([`Signature::of_a_body`]). One that doesn't is given the body as any other function: it takes
//! the four with its arguments, and gives back two words. Whoever called has the other three
//! still, and the steps are in the context then, where the body put them ([`Op::HandBack`]).
//! It has one way in, at its first byte. What is called by its address is a function of the
//! program, and the address is that of the other way ([`DOOR`]).
//!
//! Nothing here is about a machine, so no such back end has to know what a body is.

use std::borrow::Cow;

use cig_native::layout::DOOR;

use super::{
    End, Function, IntImmOp, Op, Said, Signature, Step, Type, COMMON, COMMON_CONTEXT, COMMON_STEPS,
    CONTEXT_STEPS,
};

impl Signature {
    /// The same function by the system's convention.
    pub(crate) fn by_the_system(&self) -> Signature {
        match self.is_a_body {
            true => Signature::new(&self.params, &self.returns[..self.returns.len() - COMMON]),
            false => self.clone(),
        }
    }
}

impl Function {
    /// The function with nothing in it that is a body's alone.
    pub(crate) fn by_the_system(&self) -> Cow<'_, Function> {
        if !self.signature.is_a_body {
            return Cow::Borrowed(self);
        }
        let mut f = self.clone();
        let own = self.signature.returns.len() - COMMON;
        let mut more: Vec<(usize, Said)> = Vec::new();
        for (at, (step, makes)) in self.steps.iter().enumerate() {
            let (sig, with) = match step {
                Step::Op(Op::HandBack(steps, ctx)) => {
                    let store = Op::Store(*steps, *ctx, CONTEXT_STEPS);
                    f.put_step(at, Step::Op(store));
                    continue;
                }
                Step::End(End::Return(with)) => {
                    f.put_step(at, Step::End(End::Return(with[..own].to_vec())));
                    continue;
                }
                Step::Op(Op::Call(func, with)) => (self.callees[func.index()].1, with),
                Step::Op(Op::CallAt(sig, _, with)) => (*sig, with),
                _ => continue,
            };
            let sig = &self.signatures[sig.index()];
            if !sig.is_a_body {
                continue;
            }
            // What it is given further on is made in front of it, and what it gave of the four is
            // made by a step each behind it.
            let mut given = with.clone();
            for (v, n) in given.iter_mut().zip(sig.further).filter(|(_, n)| *n != 0) {
                let sum = Op::IntImmOp(IntImmOp::Add, *v, n.into());
                *v = f.add_value(self.type_of(*v));
                more.push((at, (Step::Op(sum), v.0..v.0 + 1)));
            }
            if let Step::Op(Op::CallAt(_, to, _)) = step {
                let first = f.add_value(self.type_of(*to));
                let sum = Op::IntImmOp(IntImmOp::Add, *to, -(DOOR as i64));
                more.push((at, (Step::Op(sum), first.0..first.0 + 1)));
                if let Step::Op(Op::CallAt(_, to, _)) = f.step_mut(at) {
                    *to = first;
                }
            }
            if let Step::Op(Op::Call(_, with) | Op::CallAt(_, _, with)) = f.step_mut(at) {
                *with = given;
            }
            let first = makes.end - COMMON as u32;
            f.steps[at].1.end = first;
            let mut behind = |op, n: u32| more.push((at + 1, (Step::Op(op), n..n + 1)));
            for (n, v) in (first..).zip(0..COMMON) {
                let op = match v {
                    COMMON_STEPS => {
                        let now = f.add_value(Type::I64);
                        let load = Op::Load(Type::I64, with[COMMON_CONTEXT], CONTEXT_STEPS);
                        behind(load, now.0);
                        Op::IntImmOp(IntImmOp::Add, now, -i64::from(sig.further[v]))
                    }
                    _ => Op::IntImmOp(IntImmOp::Add, with[v], 0),
                };
                behind(op, n);
            }
        }
        f.edit(Vec::new(), more);
        f.signature = self.signature.by_the_system();
        for sig in &mut f.signatures {
            *sig = sig.by_the_system();
        }
        f.common = None;
        Cow::Owned(f)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{interpret, Builder, Callee, IntCC, ADDRESS, COMMON_FRAME, COMMON_RECORD};
    use super::*;
    use std::collections::BTreeMap;

    /// A body that counts its word down to nothing by calling itself, a step a call: its frame goes
    /// up by sixteen and its record by eight for each, and it gives back where it came to.
    fn counts_down() -> Function {
        let mut b = Builder::new(Signature::of_a_body(1));
        let further = Signature::of_a_body(1).called_further_on([0, 16, 5, 8]);
        let own = b.import_signature(further);
        let own = b.import_function(Callee::Unit(0), own);
        let entry = b.create_block();
        let params = b.take_params(entry);
        b.switch_to_block(entry);
        let types = [ADDRESS, ADDRESS, Type::I64, ADDRESS];
        let vars = types.map(|ty| b.declare_var(ty));
        vars.iter()
            .zip(&params)
            .for_each(|(var, v)| b.def_var(*var, *v));
        b.have_in_common(vars);
        let [ctx, frame, steps, record] = vars;
        let left = b.use_var(steps);
        let left = b.ins().iadd_imm_s(left, -1);
        b.def_var(steps, left);
        let (on, done) = (b.create_block(), b.create_block());
        let n = params[COMMON];
        let is_more = b.ins().icmp_imm_s(IntCC::NotEqual, n, 0);
        b.ins().brif(is_more, on, done);
        b.switch_to_block(on);
        let less = b.ins().iadd_imm_s(n, -1);
        let mut with = vars.map(|var| b.use_var(var)).to_vec();
        with.push(less);
        let gave = b.ins().call(own, &with);
        b.def_var(steps, gave[2 + COMMON_STEPS]);
        // It gives back of the frame and the record what this one has.
        b.def_var(frame, gave[2 + COMMON_FRAME]);
        b.def_var(record, gave[2 + COMMON_RECORD]);
        let (left, at) = (b.use_var(steps), b.use_var(ctx));
        b.ins().hand_back(left, at);
        b.ins().return_(&[gave[0], gave[1]]);
        b.switch_to_block(done);
        let (at, rec) = (b.use_var(frame), b.use_var(record));
        let (left, there) = (b.use_var(steps), b.use_var(ctx));
        b.ins().hand_back(left, there);
        b.ins().return_(&[at, rec]);
        b.finish()
    }

    /// Calls go to the function itself, and memory is the context alone.
    struct Alone<'a> {
        f: &'a Function,
        memory: BTreeMap<u64, u64>,
    }

    impl interpret::World for Alone<'_> {
        fn load(&mut self, at: u64, n: u32) -> Result<u64, String> {
            assert_eq!(n, 8);
            self.memory
                .get(&at)
                .copied()
                .ok_or(format!("nothing at {at}"))
        }
        fn store(&mut self, at: u64, n: u32, v: u64) -> Result<(), String> {
            assert_eq!(n, 8);
            self.memory.insert(at, v);
            Ok(())
        }
        fn call(&mut self, _: Callee, args: &[u64]) -> Result<Vec<u64>, String> {
            let f = self.f;
            interpret::run(f, args, self, &mut 1000).map_err(|e| format!("{e:?}"))
        }
        fn call_at(&mut self, at: u64, _: &[u64]) -> Result<Vec<u64>, String> {
            Err(format!("a call of {at}"))
        }
    }

    #[test]
    fn a_body_gives_back_the_same_by_either_convention() {
        let body = counts_down();
        assert_eq!(body.check(), Ok(()));
        let plain = body.by_the_system();
        assert_eq!(plain.check(), Ok(()));
        assert!(!plain.signature.is_a_body && plain.common().is_none());
        assert!(!plain.signatures().iter().any(|sig| sig.is_a_body));
        let ctx = 64;
        let run = |f: &Function| {
            let mut world = Alone {
                f,
                memory: BTreeMap::new(),
            };
            let gave = interpret::run(f, &[ctx, 1000, 50, 200, 7], &mut world, &mut 1000);
            (gave.expect("it comes back"), world.memory)
        };
        let (gave, memory) = run(&body);
        assert_eq!(gave, [1000 + 7 * 16, 200 + 7 * 8, ctx, 1000, 42, 200]);
        let (same, there) = run(&plain);
        assert_eq!((&same[..], there), (&gave[..2], memory.clone()));
        assert_eq!(memory, BTreeMap::from([(ctx, 42)]));
        // Whatever is no body stays as it is.
        assert!(matches!(plain.by_the_system(), Cow::Borrowed(_)));
    }
}
