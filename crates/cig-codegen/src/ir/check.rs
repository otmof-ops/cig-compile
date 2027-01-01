// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Whether a [`Function`] is one: what every back end takes for granted,
//! looked at (decision 0011, section 3).
//!
//! A function that passes has:
//!
//! - every block that a way leads to filled, with its end;
//! - every value made before it is used, on every way there;
//! - operands of the types their operation takes, and results of the ones it
//!   gives;
//! - at every end as many values as the block it goes on in takes, and of
//!   the types that one takes;
//! - its first block entered by its call alone;
//! - if it is a body, variables for what all bodies have in common, and if not, no call of one;
//! - no slot read or written but a whole word of its own.
//!
//! What it cannot see is what the numbers are: whether an address is one,
//! and whether a divisor is zero. [`super::interpret`] does.

use super::{
    Block, CheckedOp, End, Function, IntCC, IntImmOp, IntOp, Op, Signature, Slot, Step, Type,
    Value, Variable, ADDRESS, COMMON,
};
use Type::{F64, I32, I64, I8};

impl Function {
    /// The first thing found wrong with it, by the number of its step.
    pub fn check(&self) -> Result<(), String> {
        let check = Check::of(self)?;
        check.is_as_it_says()?;
        check.steps()
    }
}

/// How many bytes a value of the type has in memory.
pub(crate) fn bytes(ty: Type) -> u32 {
    match ty {
        I8 => 1,
        I32 => 4,
        I64 | F64 => 8,
    }
}

struct Check<'a> {
    f: &'a Function,
    /// For each value the block that makes it, and the step there.
    made: Vec<(Block, usize)>,
    /// The blocks a way leads to, numbered so that the ones every way to which passes
    /// a block follow it directly: its number, and the first one behind them. `None`
    /// for a block no way leads to.
    within: Vec<Option<(usize, usize)>>,
    first: usize,
}

impl<'a> Check<'a> {
    fn of(f: &'a Function) -> Result<Check<'a>, String> {
        let first = f.steps.iter().find_map(|(step, _)| match step {
            Step::To(block) => Some(block.index()),
            _ => None,
        });
        let first = first.ok_or("nothing is filled")?;
        let ways = Ways::in_function(f);
        let (order, before) = in_order(&ways, first);
        for (block, reached) in before.iter().enumerate() {
            let steps = &f.blocks[block].steps;
            let ends = matches!(
                f.steps.get(steps.end.wrapping_sub(1)),
                Some((Step::End(_), _))
            );
            if reached.is_some() && (steps.is_empty() || !ends) {
                return Err(format!(
                    "{:?} is gone on in and has no end",
                    Block(block as u32)
                ));
            }
            if reached.is_some() && ways.on(block).contains(&first) {
                return Err("the first block is gone on in".to_string());
            }
        }
        let mut made = vec![(Block(0), usize::MAX); f.values.len()];
        for (n, block) in f.blocks.iter().enumerate() {
            for at in block.steps.clone() {
                let makes = &f.steps[at].1;
                for v in &mut made[makes.start as usize..makes.end as usize] {
                    *v = (Block(n as u32), at + 1);
                }
            }
        }
        // A block's parameters are made before its first step, whichever
        // block was being filled when they were said.
        for (n, block) in f.blocks.iter().enumerate() {
            for v in &block.params {
                made[v.index()] = (Block(n as u32), block.steps.start);
            }
        }
        Ok(Check {
            f,
            made,
            within: numbered(&order, &before),
            first,
        })
    }

    fn steps(&self) -> Result<(), String> {
        for (n, block) in self.f.blocks.iter().enumerate() {
            if self.within[n].is_none() {
                continue;
            }
            if n == self.first && block.params.len() != self.f.signature.params.len() {
                return Err("the first block does not take the parameters".to_string());
            }
            for at in block.steps.clone() {
                let step = &self.f.steps[at].0;
                self.step(Block(n as u32), at, step)
                    .map_err(|what| format!("step {at}, {step:?}: {what}"))?;
            }
        }
        Ok(())
    }

    fn step(&self, here: Block, at: usize, step: &Step) -> Result<(), String> {
        // What it uses is made before it, on every way here.
        let mut wrong = None;
        step.each_use(|v| {
            if wrong.is_none() {
                wrong = self.is_missing(v, here, at);
            }
        });
        if let Some(wrong) = wrong {
            return Err(wrong);
        }
        match step {
            Step::Params(_) | Step::Param(..) | Step::To(_) | Step::Read(_) => Ok(()),
            Step::Write(var, v) => self.is(*v, self.variable(*var)),
            Step::Op(op) => self.op(op),
            Step::End(end) => self.end(end),
        }
    }

    /// What is wrong with a use of `v` by the step `at` of the block `here`, if it is
    /// not made before that on every way.
    fn is_missing(&self, v: Value, here: Block, at: usize) -> Option<String> {
        let made = self.made.get(v.index());
        let Some((block, made)) = made.filter(|(_, made)| *made != usize::MAX) else {
            return Some(format!("{v:?} is made nowhere"));
        };
        let there = match *block == here {
            true => *made <= at,
            false => self.passes(block.index(), here.index()),
        };
        (!there).then(|| format!("{v:?} is not made on every way here"))
    }

    /// Whether every way to `to` passes `block`.
    fn passes(&self, block: usize, to: usize) -> bool {
        match (self.within[block], self.within[to]) {
            (Some((from, behind)), Some((at, _))) => from < at && at < behind,
            _ => false,
        }
    }

    fn variable(&self, var: Variable) -> Type {
        self.f.variables[var.index()]
    }

    fn is(&self, v: Value, ty: Type) -> Result<(), String> {
        match self.f.type_of(v) == ty {
            true => Ok(()),
            false => Err(format!("{v:?} is no {ty:?}")),
        }
    }

    fn all(&self, given: &[Value], types: &[Type]) -> Result<(), String> {
        self.each(given, types.iter().copied())
    }

    fn each(
        &self,
        given: &[Value],
        types: impl ExactSizeIterator<Item = Type>,
    ) -> Result<(), String> {
        if given.len() != types.len() {
            return Err(format!("{} values for {}", given.len(), types.len()));
        }
        let mut each = given.iter().zip(types);
        each.try_for_each(|(v, ty)| self.is(*v, ty))
    }

    fn int(&self, v: Value) -> Result<(), String> {
        match self.f.type_of(v) {
            F64 => Err(format!("{v:?} is no int")),
            _ => Ok(()),
        }
    }

    /// Two ints of one type.
    fn alike(&self, x: Value, y: Value) -> Result<(), String> {
        self.int(x)?;
        self.is(y, self.f.type_of(x))
    }

    fn in_slot(&self, slot: Slot, offset: i32) -> Result<(), String> {
        let bytes = i64::from(self.f.slots[slot.index()]);
        match offset % 8 == 0 && offset >= 0 && i64::from(offset) + 8 <= bytes {
            true => Ok(()),
            false => Err(format!("{slot:?} has no word at {offset}")),
        }
    }

    fn called(&self, sig: &Signature, args: &[Value]) -> Result<(), String> {
        if sig.keeps_registers && !sig.returns.is_empty() {
            return Err("it keeps the registers and returns something".to_string());
        }
        if sig.is_a_body && self.f.common.is_none() {
            return Err("a body is called by what is none".to_string());
        }
        if !sig.is_a_body && sig.further != [0; COMMON] {
            return Err("only a body's own words can be further on".to_string());
        }
        self.all(args, &sig.params)
    }

    /// Whether the function is a body if it says so, and says which variables have what all bodies
    /// have in common.
    fn is_as_it_says(&self) -> Result<(), String> {
        let sig = &self.f.signature;
        let words = sig.params.len().checked_sub(COMMON);
        let is_so = match (sig.is_a_body, self.f.common) {
            (false, None) => true,
            (true, Some(all)) => {
                let as_it_is = |words| *sig == Signature::of_a_body(words);
                let types = all.map(|var| self.variable(var));
                words.is_some_and(as_it_is) && types[..] == sig.params[..COMMON]
            }
            _ => false,
        };
        match is_so {
            true => Ok(()),
            false => Err("a body without what all of them have in common".to_string()),
        }
    }

    fn op(&self, op: &Op) -> Result<(), String> {
        match op {
            Op::Int(ty, _) if *ty == F64 => Err("an int that is a float".to_string()),
            Op::Int(..) | Op::Float(_) => Ok(()),
            Op::IntOp(IntOp::And | IntOp::Or, x, y) | Op::IntCmp(_, x, y) => self.alike(*x, *y),
            Op::IntOp(IntOp::Add | IntOp::Sub | IntOp::Div | IntOp::Rem, x, y) => {
                self.all(&[*x, *y], &[I64, I64])
            }
            Op::IntImmOp(IntImmOp::ShiftDown, _, n) if !(0..64).contains(n) => {
                Err("moved by more bits than there are".to_string())
            }
            Op::IntImmOp(IntImmOp::Mul | IntImmOp::ShiftDown, x, _) | Op::IntNeg(x) => {
                self.is(*x, I64)
            }
            Op::IntImmOp(IntImmOp::Add | IntImmOp::Or | IntImmOp::Xor, x, _)
            | Op::IntCmpImm(_, x, _) => self.int(*x),
            Op::Checked(
                CheckedOp::Add | CheckedOp::Sub | CheckedOp::Mul | CheckedOp::Take,
                x,
                y,
            ) => self.all(&[*x, *y], &[I64, I64]),
            Op::FloatOp(_, x, y) | Op::FloatCmp(_, x, y) => self.all(&[*x, *y], &[F64, F64]),
            Op::FloatNeg(x) | Op::Sqrt(x) => self.is(*x, F64),
            Op::ToFloat(x) => self.is(*x, I64),
            Op::ToInt(x) => self.is(*x, F64),
            Op::Bits(I64, x) => self.is(*x, F64),
            Op::Bits(F64, x) => self.is(*x, I64),
            Op::Bits(..) => Err("bits of another size".to_string()),
            Op::Widen(ty, x) | Op::Narrow(ty, x) => {
                self.int(*x)?;
                let (to, from) = (bytes(*ty), bytes(self.f.type_of(*x)));
                let wider = matches!(op, Op::Widen(..));
                match *ty != F64 && to != from && (to > from) == wider {
                    true => Ok(()),
                    false => Err(format!("from {from} bytes to {to}")),
                }
            }
            Op::Select(c, x, y) => {
                self.int(*c)?;
                self.is(*y, self.f.type_of(*x))
            }
            Op::LoadBy(_, at, index, _) => {
                self.is(*at, ADDRESS)?;
                self.is(*index, I64)
            }
            Op::AddTo(at, ..) => self.is(*at, ADDRESS),
            Op::AddToCmp(how, at, ..) => {
                if !matches!(how, IntCC::Equal | IntCC::NotEqual) {
                    return Err(format!("a word in memory is asked {how:?} zero"));
                }
                self.is(*at, ADDRESS)
            }
            Op::Load(_, at, _) | Op::Load16(at, _) | Op::Load32(at, _) | Op::Store(_, at, _) => {
                self.is(*at, ADDRESS)
            }
            Op::HandBack(steps, ctx) => match self.f.common {
                Some(_) => self.all(&[*steps, *ctx], &[I64, ADDRESS]),
                None => Err("steps are handed back by what is no body".to_string()),
            },
            Op::SlotLoad(slot, offset) => self.in_slot(*slot, *offset),
            Op::SlotStore(v, slot, offset) => {
                self.is(*v, I64)?;
                self.in_slot(*slot, *offset)
            }
            Op::Call(func, args) => {
                let sig = self.f.callees[func.index()].1;
                self.called(&self.f.signatures[sig.index()], args)
            }
            Op::CallAt(sig, at, args) => {
                self.is(*at, ADDRESS)?;
                self.called(&self.f.signatures[sig.index()], args)
            }
        }
    }

    fn end(&self, end: &End) -> Result<(), String> {
        let takes = |block: &Block, given: &[Value]| {
            let params = &self.f.blocks[block.index()].params;
            self.each(given, params.iter().map(|v| self.f.type_of(*v)))
        };
        match end {
            End::Jump(to, with) => takes(to, with),
            End::Branch(c, then, other) => {
                self.int(*c)?;
                takes(then, &[])?;
                takes(other, &[])
            }
            End::Table(n, default, to) => {
                self.is(*n, I32)?;
                let mut each = to.iter().chain([default]);
                each.try_for_each(|to| takes(to, &[]))
            }
            End::Return(with) => self.all(with, &self.f.signature.returns),
        }
    }
}

/// Which blocks each block goes on in, in one list.
pub(super) struct Ways {
    /// Where each block's begin in `to`, and last where all of them end.
    from: Vec<usize>,
    to: Vec<usize>,
}

impl Ways {
    fn in_function(f: &Function) -> Ways {
        let (mut from, mut to) = (Vec::with_capacity(f.blocks.len() + 1), Vec::new());
        from.push(0);
        for block in &f.blocks {
            let last = block.steps.end.wrapping_sub(1);
            if let Some((Step::End(end), _)) = f.steps.get(last) {
                end.each_way(|way| to.push(way.index()));
            }
            from.push(to.len());
        }
        Ways { from, to }
    }

    /// Of a block for each list.
    pub(super) fn of(each: &[Vec<usize>]) -> Ways {
        let ends = each.iter().scan(0, |end, to| {
            *end += to.len();
            Some(*end)
        });
        Ways {
            from: [0].into_iter().chain(ends).collect(),
            to: each.concat(),
        }
    }

    fn blocks(&self) -> usize {
        self.from.len() - 1
    }

    fn on(&self, block: usize) -> &[usize] {
        &self.to[self.from[block]..self.from[block + 1]]
    }

    /// The same ways the other way round, of the blocks in `order` alone.
    fn back(&self, order: &[usize]) -> Ways {
        let mut from = vec![0; self.blocks() + 1];
        for block in order {
            for to in self.on(*block) {
                from[*to + 1] += 1;
            }
        }
        for n in 1..from.len() {
            from[n] += from[n - 1];
        }
        let mut to = vec![0; from[self.blocks()]];
        let mut next = from.clone();
        for block in order {
            for on in self.on(*block) {
                to[next[*on]] = *block;
                next[*on] += 1;
            }
        }
        Ways { from, to }
    }
}

/// The blocks numbered as [`Check::within`] says, from the `order` a way reaches them
/// in and the one that every way to each passes `before` it.
fn numbered(order: &[usize], before: &[Option<usize>]) -> Vec<Option<(usize, usize)>> {
    // How many blocks there are that every way to passes this one, itself too.
    let mut many = vec![1; before.len()];
    for block in order.iter().skip(1).rev() {
        if let Some(before) = before[*block] {
            many[before] += many[*block];
        }
    }
    let mut within: Vec<Option<(usize, usize)>> = vec![None; before.len()];
    let mut next = vec![0; before.len()];
    for (n, block) in order.iter().enumerate() {
        let at = match before[*block] {
            Some(before) if n > 0 => {
                next[before] += many[*block];
                next[before] - many[*block]
            }
            _ => 0,
        };
        next[*block] = at + 1;
        within[*block] = Some((at, at + many[*block]));
    }
    within
}

/// For each block the one that every way from `first` to it passes last
/// before it: `None` for a block no way leads to, and `first`'s is itself.
pub(super) fn passed(ways: &Ways, first: usize) -> Vec<Option<usize>> {
    in_order(ways, first).1
}

/// [`passed`], and the blocks in the order a way reaches them (Cooper, Harvey and
/// Kennedy: they are walked in that order until nothing changes).
fn in_order(ways: &Ways, first: usize) -> (Vec<usize>, Vec<Option<usize>>) {
    // Last to be left first: a block after all it is gone on in from, but
    // for the ways back of loops.
    let (mut order, mut seen) = (Vec::new(), vec![false; ways.blocks()]);
    let mut open = vec![(first, 0)];
    seen[first] = true;
    while let Some((block, next)) = open.pop() {
        match ways.on(block).get(next) {
            Some(to) => {
                open.push((block, next + 1));
                if !std::mem::replace(&mut seen[*to], true) {
                    open.push((*to, 0));
                }
            }
            None => order.push(block),
        }
    }
    order.reverse();
    let mut place = vec![usize::MAX; ways.blocks()];
    for (n, block) in order.iter().enumerate() {
        place[*block] = n;
    }
    let back = ways.back(&order);
    let mut before: Vec<Option<usize>> = vec![None; ways.blocks()];
    before[first] = Some(first);
    loop {
        let mut changed = false;
        for block in order.iter().skip(1) {
            let mut known = back.on(*block).iter().filter(|b| before[**b].is_some());
            let mut meet = known.next().copied();
            for other in known {
                let (mut x, mut y) = (meet.unwrap_or(first), *other);
                while x != y {
                    while place[x] > place[y] {
                        x = before[x].unwrap_or(first);
                    }
                    while place[y] > place[x] {
                        y = before[y].unwrap_or(first);
                    }
                }
                meet = Some(x);
            }
            if before[*block] != meet {
                before[*block] = meet;
                changed = true;
            }
        }
        if !changed {
            return (order, before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Builder, Callee, FloatCC, IntCC};
    use super::*;

    /// What `make` makes of a function of an address and an `i64` that
    /// returns an `i64`, checked: it is given the first block, being filled,
    /// and the two.
    fn checked(make: impl FnOnce(&mut Builder, [Value; 2])) -> Result<(), String> {
        let mut b = Builder::new(Signature::new(&[ADDRESS, I64], &[I64]));
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        make(&mut b, [params[0], params[1]]);
        b.f.check()
    }

    #[test]
    fn what_an_emitter_may_say_passes() {
        let said = checked(|b, [at, n]| {
            // A loop, a value from either side, a slot, a call.
            let (head, body, done) = (b.create_block(), b.create_block(), b.create_block());
            let i = b.declare_var(I64);
            b.def_var(i, n);
            let slot = b.create_slot(16);
            b.ins().stack_store(n, slot, 8);
            b.ins().jump(head, &[]);
            b.switch_to_block(head);
            let now = b.use_var(i);
            let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, now, 0);
            b.ins().brif(more, body, done);
            b.switch_to_block(body);
            let next = b.ins().iadd_imm_s(now, -1);
            b.def_var(i, next);
            b.ins().store(n, at, 0);
            b.ins().jump(head, &[]);
            let sum = b.append_block_param(done, I64);
            b.switch_to_block(done);
            let was = b.ins().stack_load(slot, 8);
            let _ = b.ins().iadd(sum, was);
            b.ins().return_(&[now]);
        });
        // The block with a parameter is gone on in without one.
        assert!(said.unwrap_err().contains("0 values for 1"));
        let said = checked(|b, [at, n]| {
            let sig = b.import_signature(Signature::new(&[ADDRESS, I32], &[I32]));
            let small = b.ins().ireduce(I32, n);
            let got = b.ins().call_indirect(sig, at, &[at, small])[0];
            let wide = b.ins().uextend(I64, got);
            let done = b.create_block();
            let sum = b.append_block_param(done, I64);
            b.ins().jump(done, &[wide]);
            b.switch_to_block(done);
            let float = b.ins().fcvt_from_sint(sum);
            let odd = b.ins().fcmp(FloatCC::Unordered, float, float);
            let one = b.ins().select(odd, n, sum);
            b.ins().return_(&[one]);
        });
        assert_eq!(said, Ok(()));
    }

    #[test]
    fn a_block_is_within_another_where_nothing_leads_there_without_it() {
        // Whether a way leads from the first block to `to` that isn't through `out`.
        let leads = |ways: &[Vec<usize>], out: usize, to: usize| {
            let (mut seen, mut open) = (vec![false; ways.len()], vec![0]);
            while let Some(at) = open.pop() {
                if at != out && !std::mem::replace(&mut seen[at], true) {
                    open.extend(&ways[at]);
                }
            }
            seen[to]
        };
        let mut n = 0x9E37_79B9_7F4A_7C15_u64;
        let mut below = |most: usize| {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            (n % most as u64) as usize
        };
        for _ in 0..2_000 {
            let blocks = 1 + below(11);
            // The first one is gone on in by nothing.
            let ways: Vec<Vec<usize>> = (0..blocks)
                .map(|_| match blocks {
                    1 => Vec::new(),
                    _ => (0..below(4)).map(|_| 1 + below(blocks - 1)).collect(),
                })
                .collect();
            let (order, before) = in_order(&Ways::of(&ways), 0);
            let within = numbered(&order, &before);
            for to in 0..blocks {
                assert_eq!(
                    within[to].is_some(),
                    leads(&ways, usize::MAX, to),
                    "{ways:?}"
                );
                let Some((at, _)) = within[to] else { continue };
                for by in (0..blocks).filter(|by| *by != to) {
                    let is = within[by].is_some_and(|(from, behind)| from < at && at < behind);
                    assert_eq!(is, !leads(&ways, by, to), "{by} and {to} of {ways:?}");
                }
            }
        }
    }

    #[test]
    fn a_value_is_made_on_every_way_to_where_it_is_used() {
        // On one side of a branch, used behind both.
        let said = checked(|b, [_, n]| {
            let (one, both) = (b.create_block(), b.create_block());
            b.ins().brif(n, one, both);
            b.switch_to_block(one);
            let made = b.ins().iadd_imm_s(n, 1);
            b.ins().jump(both, &[]);
            b.switch_to_block(both);
            b.ins().return_(&[made]);
        });
        assert!(said.unwrap_err().contains("not made on every way here"));
        // In the turn of a loop, used where the loop is left before one.
        let said = checked(|b, [_, n]| {
            let (head, body, done) = (b.create_block(), b.create_block(), b.create_block());
            b.ins().jump(head, &[]);
            b.switch_to_block(head);
            b.ins().brif(n, body, done);
            b.switch_to_block(body);
            let made = b.ins().iadd_imm_s(n, 1);
            b.ins().jump(head, &[]);
            b.switch_to_block(done);
            b.ins().return_(&[made]);
        });
        assert!(said.unwrap_err().contains("not made on every way here"));
        // A loop's own head is on every way to its body, and to its end.
        let said = checked(|b, [_, n]| {
            let (head, body, done) = (b.create_block(), b.create_block(), b.create_block());
            b.ins().jump(head, &[]);
            b.switch_to_block(head);
            let made = b.ins().iadd_imm_s(n, 1);
            b.ins().brif(n, body, done);
            b.switch_to_block(body);
            let _ = b.ins().iadd(made, n);
            b.ins().jump(head, &[]);
            b.switch_to_block(done);
            b.ins().return_(&[made]);
        });
        assert_eq!(said, Ok(()));
    }

    #[test]
    fn each_operation_takes_what_it_says() {
        type Make = fn(&mut Builder, [Value; 2]);
        // Each said as steps, past the builder's own look at them.
        let wrong: &[(&str, Make)] = &[
            ("no I64", |b, [_, n]| {
                let small = b.ins().ireduce(I32, n);
                b.say(Step::Op(Op::IntOp(IntOp::And, n, small)), &[I64]);
            }),
            ("no I64", |b, [_, n]| {
                let small = b.ins().ireduce(I32, n);
                b.ins().iadd(small, small);
            }),
            ("no I64", |b, [_, n]| {
                let small = b.ins().ireduce(I32, n);
                b.ins().imul_imm_s(small, 3);
            }),
            ("moved by more bits", |b, [_, n]| {
                b.ins().ushr_imm_u(n, 64);
            }),
            ("no F64", |b, [_, n]| {
                b.say(Step::Op(Op::Sqrt(n)), &[F64]);
            }),
            ("no int", |b, _| {
                let f = b.ins().f64const(1.0);
                b.ins().bxor_imm_s(f, 1);
            }),
            ("an int that is a float", |b, _| {
                b.say(Step::Op(Op::Int(F64, 0)), &[F64]);
            }),
            ("from 8 bytes to 4", |b, [_, n]| {
                b.say(Step::Op(Op::Widen(I32, n)), &[I32]);
            }),
            ("bits of another size", |b, [_, n]| {
                b.say(Step::Op(Op::Bits(I32, n)), &[I32]);
            }),
            ("no word at 16", |b, [_, n]| {
                let slot = b.create_slot(16);
                b.ins().stack_store(n, slot, 16);
            }),
            ("no word at -8", |b, [_, n]| {
                let slot = b.create_slot(16);
                b.ins().stack_store(n, slot, -8);
            }),
            ("no word at 4", |b, _| {
                let slot = b.create_slot(16);
                b.ins().stack_load(slot, 4);
            }),
            ("1 values for 2", |b, [at, _]| {
                let sig = b.import_signature(Signature::new(&[ADDRESS, I32], &[]));
                b.ins().call_indirect(sig, at, &[at]);
            }),
            ("keeps the registers and returns", |b, _| {
                let sig = Signature {
                    returns: vec![I64],
                    ..Signature::that_keeps_registers(&[])
                };
                let sig = b.import_signature(sig);
                let func = b.import_function(Callee::Keeper, sig);
                b.ins().call(func, &[]);
            }),
            ("made nowhere", |b, _| {
                // Past every value there is.
                b.say(Step::Op(Op::IntNeg(Value(99))), &[I64]);
            }),
        ];
        for (what, make) in wrong {
            let said = checked(|b, params| {
                make(b, params);
                b.ins().return_(&[params[1]]);
            });
            let said = said.expect_err(what);
            assert!(said.contains(what), "{what}: {said}");
        }
    }

    #[test]
    fn a_block_that_is_gone_on_in_is_filled() {
        let said = checked(|b, _| {
            let never = b.create_block();
            b.ins().jump(never, &[]);
        });
        assert!(said.unwrap_err().contains("has no end"));
        // One that no way leads to may be anything.
        let said = checked(|b, [_, n]| {
            b.create_block();
            b.ins().return_(&[n]);
        });
        assert_eq!(said, Ok(()));
        let said = checked(|b, _| b.ins().return_(&[]));
        assert!(said.unwrap_err().contains("0 values for 1"));
        let again = checked(|b, _| {
            let first = b.current_block().unwrap();
            b.ins().jump(first, &[]);
        });
        assert!(again.unwrap_err().contains("the first block"));
    }
}
