// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Random functions, for holding what a back end makes of the IR to what
//! [`super::interpret`] says it means (decision 0011, section 3).
//!
//! [`unit`] makes a few functions that call each other from a number, and
//! the same ones from the same number. They are valid by construction:
//!
//! - [`Function::check`] passes each;
//! - each comes back. Any block may go on in any other, into the middle of a
//!   loop too, as a body does that is entered where the interpreter left
//!   off. But one that is gone back to counts, and leaves at zero;
//! - none does what the IR says nothing of: no division stops the machine,
//!   and every place that is read or written lies in the [`arena`] its
//!   first argument points at.
//!
//! In a block's middle they do what cig does behind nearly every instruction:
//! ask something, and step aside for the answer that hardly ever comes, into
//! a cold block that goes on behind it, or leaves. What is asked in a cold
//! block mostly has cold blocks behind it on both ways, which meet there; and
//! several questions may have one way aside.
//!
//! Every eighth unit is a wide one: its functions ask for more values at once
//! than a machine has registers for, in code that is in no loop too, and
//! return in more places than one. The others hardly ever run out of them.
//! Another eighth is of a kind of its own, with many ways that meet and many
//! variables that live over them ([`super::dense`]). And in one more eighth the first
//! function is a body, and so are most of the others: they call each other by the convention
//! that bodies have ([`Signature::of_a_body`]), the way cig's code does it, and otherwise.
//!
//! What a function did shows: every variable is written to the arena where
//! it ends, and the functions it calls by address are the caller's own.
//!
//! Which NaN a NaN is, the IR does not say. So a float's bits are not looked
//! at as an int's where it is one, and floats have a part of the arena to
//! themselves.

use super::check::{passed, Ways};
use super::{
    types::{F64, I32, I64, I8},
    Block, Builder, Callee, FloatCC, Function, Ins, IntCC, Sig, Signature, Slot, Type, Value,
    Variable, ADDRESS, COMMON, COMMON_CONTEXT, COMMON_FRAME, COMMON_RECORD, COMMON_STEPS,
    TWO_TO_63,
};

/// What the first argument of every function points at, by bytes from there.
pub mod arena {
    use std::ops::Range;

    /// The steps that a body has left: to one it is the context. The words behind it are
    /// nobody's.
    pub const STEPS: Range<i32> = 0..8;
    /// The addresses of the functions it may call ([`super::called`]), a
    /// word each.
    pub const CALLED: Range<i32> = 64..128;
    /// Ints of every width.
    pub const INTS: Range<i32> = 128..256;
    /// Floats. A NaN there may be any NaN.
    pub const FLOATS: Range<i32> = 256..320;
    /// How long it is.
    pub const BYTES: usize = 320;
}

/// The functions a random one calls by address: what each takes and gives.
/// Its first argument is the arena's address.
pub fn called() -> Vec<Signature> {
    vec![
        Signature::new(&[ADDRESS, I32], &[I32]),
        Signature::new(&[ADDRESS, I32, I32], &[I64]),
        Signature::new(&[ADDRESS, I32, I64], &[I32]),
        Signature::new(&[ADDRESS, I32, I32, I32], &[I32]),
        Signature::new(&[ADDRESS, I64, I64], &[I64]),
        Signature::new(&[ADDRESS, I64], &[I32]),
        Signature::new(&[ADDRESS, I32, I32], &[]),
        Signature::new(&[ADDRESS], &[I64]),
    ]
}

/// Numbers that look random, the same ones from the same start (splitmix64).
#[derive(Clone, Debug)]
pub struct Random(u64);

impl Random {
    /// From a number, any number.
    pub fn new(seed: u64) -> Random {
        Random(seed)
    }

    /// The next one: 64 bits.
    pub fn word(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    /// One below `n`, which is not zero.
    pub fn below(&mut self, n: usize) -> usize {
        (self.word() % n as u64) as usize
    }

    /// True so many times in a hundred.
    pub fn percent(&mut self, n: usize) -> bool {
        self.below(100) < n
    }

    /// One of them.
    pub fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }

    /// An int at which something ends, or any.
    pub fn int(&mut self) -> i64 {
        let edge = self.of(&[
            0,
            1,
            2,
            7,
            63,
            64,
            i64::from(i8::MAX),
            i64::from(u8::MAX),
            i64::from(u16::MAX),
            i64::from(i32::MAX),
            i64::from(u32::MAX),
            1 << 53,
            i64::MAX,
        ]);
        match self.below(8) {
            0..=1 => edge,
            2 => !edge,
            3 => edge.wrapping_add(self.below(5) as i64 - 2),
            4..=5 => self.below(200) as i64 - 100,
            6 => self.word() as i32 as i64,
            _ => self.word() as i64,
        }
    }

    /// A float at which something ends, or any.
    pub fn float(&mut self) -> f64 {
        let edge = self.of(&[
            0.0,
            1.0,
            0.5,
            f64::MIN_POSITIVE,
            5e-324,
            f64::EPSILON,
            9_007_199_254_740_992.0,
            9_223_372_036_854_775_808.0,
            f64::MAX,
            f64::INFINITY,
            f64::NAN,
        ]);
        match self.below(8) {
            0..=2 => edge,
            3 => -edge,
            4..=5 => (self.below(400) as f64 - 200.0) / 4.0,
            6 => self.int() as f64,
            _ => f64::from_bits(self.word()),
        }
    }

    /// The bits of a value of the type: whatever above them.
    pub fn bits(&mut self, ty: Type) -> u64 {
        match ty {
            F64 => self.float().to_bits(),
            I64 => self.int() as u64,
            I32 | I8 => self.int() as u64 ^ self.word() << 32,
        }
    }
}

/// Which eighth of the units begin with a body.
pub(crate) const BODIES: u64 = 3;

/// Functions that call each other: the first is called from outside, and
/// each calls ([`Callee::Unit`]) none but those behind it.
pub fn unit(seed: u64) -> Vec<Function> {
    let mut random = Random::new(seed);
    if seed % 8 == 5 {
        return super::dense::unit(&mut random);
    }
    let bodies = seed % 8 == BODIES;
    let count = random.of(if bodies {
        &[2, 2, 3, 4]
    } else {
        &[1, 1, 1, 2, 2, 3]
    });
    let signatures: Vec<Signature> = (0..count)
        .map(|n| match n > 0 && random.percent(25) {
            _ if bodies && (n == 0 || random.percent(75)) => Signature::of_a_body(random.below(5)),
            true => Signature::that_keeps_registers(&[ADDRESS, I64]),
            false => {
                let most = random.of(&[2, 3, 5, 9]);
                let more = (0..random.below(most)).map(|_| random.of(&[I64, I64, I32, F64]));
                let takes: Vec<Type> = [ADDRESS].into_iter().chain(more).collect();
                let gives: &[Type] =
                    random.of(&[&[][..], &[I32], &[I64], &[I32, I64], &[I32, I64]]);
                Signature::new(&takes, gives)
            }
        })
        .collect();
    let wide = seed % 8 == 7;
    (0..count)
        .map(|n| Making::function(&mut random, &signatures, n, wide))
        .collect()
}

/// How a node of a function goes on.
enum Way {
    Jump(usize),
    Branch(usize, usize),
    Table(usize, Vec<usize>),
    Return,
}

impl Way {
    fn to(&self) -> Vec<usize> {
        match self {
            Way::Jump(to) => vec![*to],
            Way::Branch(then, other) => vec![*then, *other],
            Way::Table(default, to) => to.iter().chain([default]).copied().collect(),
            Way::Return => Vec::new(),
        }
    }
}

/// One function being made.
struct Making<'a> {
    random: &'a mut Random,
    b: Builder,
    /// The values that may be used in the block being filled, its own last.
    there: Vec<Value>,
    variables: Vec<Variable>,
    kinds: Vec<Type>,
    slots: Vec<(Slot, u32)>,
    arena: Variable,
    /// Where the function ends.
    out: Block,
    addressed: Vec<(usize, Sig)>,
    units: Vec<(super::Func, Signature)>,
    /// It asks for more values at once than a machine has registers for.
    wide: bool,
    /// Of a body, the variables that have what all bodies have in common.
    common: Option<[Variable; COMMON]>,
}

impl Making<'_> {
    fn function(random: &mut Random, unit: &[Signature], own: usize, wide: bool) -> Function {
        let mut b = Builder::new(unit[own].clone());
        let deep = own > 0;

        // Its shape first: a node goes on in any other, mostly in one behind.
        let nodes = 1 + random.below(if deep { 5 } else { 12 });
        let some = |random: &mut Random, from: usize| match from + 1 < nodes && random.percent(75) {
            true => from + 1 + random.below(nodes - from - 1),
            false => random.below(nodes),
        };
        let way = |random: &mut Random, from: usize| match random.below(100) {
            0..=34 => Way::Jump(some(random, from)),
            35..=79 => Way::Branch(some(random, from), some(random, from)),
            80..=89 => {
                let to = (0..1 + random.below(5)).map(|_| some(random, from));
                let to = to.collect();
                Way::Table(some(random, from), to)
            }
            _ => Way::Return,
        };
        let ways: Vec<Way> = (0..nodes).map(|n| way(random, n)).collect();
        // Where it is entered: at the first node, or at any.
        let enters = match random.below(3) {
            0 => Way::Table(random.below(nodes), (0..nodes).collect()),
            1 => Way::Branch(random.below(nodes), 0),
            _ => Way::Jump(0),
        };
        // A node that is gone back to counts. One that only jumps lead to
        // may take values from them.
        let (mut counts, mut takes) = (vec![false; nodes], vec![None; nodes]);
        for (from, way) in ways.iter().enumerate().chain([(usize::MAX, &enters)]) {
            for to in way.to() {
                counts[to] |= from != usize::MAX && to <= from;
                let jumps = matches!(way, Way::Jump(_));
                takes[to] = Some(jumps && takes[to].unwrap_or(true));
            }
        }

        let first = b.create_block();
        let bodies: Vec<Block> = (0..nodes).map(|_| b.create_block()).collect();
        let heads: Vec<Block> = (0..nodes)
            .map(|n| {
                if counts[n] {
                    b.create_block()
                } else {
                    bodies[n]
                }
            })
            .collect();
        let out = b.create_block();
        for block in bodies.iter().chain([&out]) {
            if random.percent(15) {
                b.set_cold_block(*block);
            }
        }
        let given: Vec<Vec<Value>> = heads
            .iter()
            .zip(&takes)
            .map(|(head, jumps)| {
                let count = if *jumps == Some(true) {
                    random.below(3)
                } else {
                    0
                };
                let mut take = || b.append_block_param(*head, random.of(&[I64, I64, F64, I8]));
                (0..count).map(|_| take()).collect()
            })
            .collect();

        // Which blocks every way to a block passes.
        let mut on = vec![Vec::new(); b.f.blocks.len()];
        let to = |way: &Way| {
            way.to()
                .iter()
                .map(|n| heads[*n].index())
                .collect::<Vec<_>>()
        };
        on[first.index()] = to(&enters);
        for n in 0..nodes {
            on[bodies[n].index()] = to(&ways[n]);
            if counts[n] {
                on[heads[n].index()] = vec![out.index(), bodies[n].index()];
            }
        }
        let before = passed(&Ways::of(&on), first.index());

        let kinds: Vec<Type> = (0..2 + random.below(7))
            .map(|_| random.of(&[I64, I64, I64, F64, F64, I8]))
            .collect();
        let variables = kinds.iter().map(|ty| b.declare_var(*ty)).collect();
        let slots = (0..random.below(3))
            .map(|_| 8 * (1 + random.below(4) as u32))
            .map(|bytes| (b.create_slot(bytes), bytes))
            .collect();
        let (arena, left) = (b.declare_var(ADDRESS), b.declare_var(I64));
        let addressed = called().into_iter().enumerate();
        let addressed = addressed
            .map(|(n, sig)| (n, b.import_signature(sig)))
            .collect();
        // Only a body calls bodies.
        let may_call = |n: &usize| unit[own].is_a_body || !unit[*n].is_a_body;
        let units = (own + 1..unit.len())
            .filter(may_call)
            .map(|n| {
                let sig = b.import_signature(unit[n].clone());
                let func = b.import_function(Callee::Unit(n as u32), sig);
                (func, unit[n].clone())
            })
            .collect();
        let mut this = Making {
            random,
            b,
            there: Vec::new(),
            variables,
            kinds,
            slots,
            arena,
            out,
            addressed,
            units,
            wide,
            common: None,
        };

        // The first block: what the function was given, and what it needs.
        let params = this.b.take_params(first);
        this.b.switch_to_block(first);
        this.b.def_var(arena, params[0]);
        this.there = params[1..].to_vec();
        if unit[own].is_a_body {
            // Its context is the arena.
            let mut common = [arena; COMMON];
            for n in 1..COMMON {
                let ty = this.b.type_of(params[n]);
                common[n] = this.b.declare_var(ty);
                this.b.def_var(common[n], params[n]);
            }
            this.b.have_in_common(common);
            this.common = Some(common);
        }
        let turns = 2 + this.random.below(if deep { 3 } else { 14 });
        let turns = this.b.ins().iconst(I64, turns as i64);
        this.b.def_var(left, turns);
        for (slot, bytes) in this.slots.clone() {
            for at in (0..bytes).step_by(8) {
                let v = this.value(I64);
                this.b.ins().stack_store(v, slot, at as i32);
            }
        }
        for n in 0..this.variables.len() {
            // One that is not written holds zero.
            if this.random.percent(80) {
                this.write(n);
            }
        }
        // The first block is in no loop.
        if wide {
            this.many();
        }
        let mut made: Vec<Vec<Value>> = vec![Vec::new(); on.len()];
        this.end(&enters, &heads, &given, out);
        made[first.index()] = this.there.clone();

        // The nodes, in their order or in any.
        let mut order: Vec<usize> = (0..nodes).collect();
        if this.random.percent(35) {
            for n in (1..nodes).rev() {
                order.swap(n, this.random.below(n + 1));
            }
        }
        for n in order {
            this.there = Vec::new();
            let mut at = heads[n].index();
            while let Some(on_the_way) = before[at].filter(|to| *to != at) {
                at = on_the_way;
                let mut known = made[at].clone();
                known.append(&mut this.there);
                this.there = known;
            }
            this.there.extend(&given[n]);
            if counts[n] {
                this.b.switch_to_block(heads[n]);
                let was = this.b.use_var(left);
                let is = this.b.ins().iadd_imm_s(was, -1);
                this.b.def_var(left, is);
                let over = this.b.ins().icmp_imm_s(IntCC::SignedLessThanOrEqual, is, 0);
                this.b.ins().brif(over, out, bodies[n]);
                made[heads[n].index()] = given[n].clone();
            }
            this.b.switch_to_block(bodies[n]);
            let older = this.there.len();
            if wide && this.random.percent(60) {
                this.many();
            }
            if this.common.is_some() && this.random.percent(60) {
                this.takes_steps();
            }
            for _ in 0..this.random.below(if deep { 5 } else { 9 }) {
                match this.random.below(100) {
                    0..=11 => this.aside(2),
                    12..=17 => this.count(),
                    18..=21 => this.chain(),
                    22..=27 => this.wanted(),
                    28..=31 => this.counted(),
                    32..=36 => this.tossed(),
                    37..=39 => this.sent(),
                    _ => this.step(),
                }
            }
            this.end(&ways[n], &heads, &given, out);
            let own = this.there.split_off(older);
            made[bodies[n].index()] = own;
            if !counts[n] {
                made[bodies[n].index()].extend(&given[n]);
            }
        }

        // Where it ends.
        this.b.switch_to_block(out);
        this.there = Vec::new();
        this.leave();
        this.b.finish()
    }

    /// The function returns: what its variables hold shows.
    fn leave(&mut self) {
        let at = self.b.use_var(self.arena);
        for (n, ty) in self.kinds.clone().into_iter().enumerate() {
            let v = self.b.use_var(self.variables[n]);
            let from = if ty == F64 {
                arena::FLOATS
            } else {
                arena::INTS
            };
            self.b.ins().store(v, at, from.start + 8 * (n % 8) as i32);
        }
        let mut gives = self.b.f.signature.returns.clone();
        if self.common.is_some() {
            gives.truncate(gives.len() - COMMON);
        }
        let with: Vec<Value> = gives.iter().map(|ty| self.value(*ty)).collect();
        if let Some(common) = self.common {
            let [ctx, steps] = [COMMON_CONTEXT, COMMON_STEPS].map(|n| self.b.use_var(common[n]));
            self.b.ins().hand_back(steps, ctx);
        }
        self.b.ins().return_(&with);
    }

    /// A few steps are taken from those that are left.
    fn takes_steps(&mut self) {
        if let Some(common) = self.common {
            let left = self.b.use_var(common[COMMON_STEPS]);
            let less = -(1 + self.random.below(9) as i64);
            let left = self.ins().iadd_imm_s(left, less);
            self.b.def_var(common[COMMON_STEPS], left);
        }
    }

    /// The body `func` of the unit is called with so many `words`. Mostly as cig's code does it:
    /// it is given what this body has in common with it, so much further on, and the steps are
    /// what it left. Or the call is given something else, and its results lie about.
    fn calls_a_body(&mut self, func: super::Func, words: usize) -> Vec<Value> {
        let common = self.common.expect("only a body calls one");
        let words: Vec<Value> = (0..words).map(|_| self.value(I64)).collect();
        let mut further = [0; COMMON];
        if self.random.percent(90) {
            further[COMMON_FRAME] = 16 * self.random.below(24) as i32;
            further[COMMON_RECORD] = 64 * self.random.below(4) as i32;
        }
        if self.random.percent(40) {
            further[COMMON_STEPS] = self.random.below(300) as i32;
        }
        let callee = self.b.f.callees[func.index()].0;
        let sig = Signature::of_a_body(words.len()).called_further_on(further);
        let sig = self.b.import_signature(sig);
        let func = self.b.import_function(callee, sig);
        let mut with = common.map(|var| self.b.use_var(var)).to_vec();
        let as_cig_does = self.random.percent(75);
        if !as_cig_does {
            for n in [COMMON_FRAME, COMMON_STEPS, COMMON_RECORD] {
                if self.random.percent(50) {
                    with[n] = self.value(I64);
                }
            }
        }
        with.extend(words);
        let gave = self.ins().call(func, &with);
        let (own, theirs) = gave.split_at(gave.len() - COMMON);
        if as_cig_does || self.random.percent(50) {
            self.b.def_var(common[COMMON_STEPS], theirs[COMMON_STEPS]);
        }
        match as_cig_does && self.random.percent(80) {
            true => own.to_vec(),
            false => gave,
        }
    }

    fn ins(&mut self) -> Ins<'_> {
        self.b.ins()
    }

    /// A value of the type to use here: one that is there, what a variable
    /// holds, or a constant.
    fn value(&mut self, ty: Type) -> Value {
        let of = |v: &&Value| self.b.type_of(**v) == ty;
        let there: Vec<Value> = self.there.iter().filter(of).copied().collect();
        let held: Vec<usize> = (0..self.kinds.len())
            .filter(|n| self.kinds[*n] == ty)
            .collect();
        match self.random.below(10) {
            // Mostly one of the last ones made.
            0..=5 if !there.is_empty() => {
                let last = there.len().min(self.random.of(&[1, 2, 4, 64]));
                there[there.len() - 1 - self.random.below(last)]
            }
            6..=8 if !held.is_empty() => {
                let var = self.variables[self.random.of(&held)];
                self.b.use_var(var)
            }
            _ if ty == F64 => {
                let f = self.random.float();
                self.ins().f64const(f)
            }
            _ => {
                let n = self.random.int();
                self.ins().iconst(ty, n)
            }
        }
    }

    fn keep(&mut self, v: Value) {
        self.there.push(v);
    }

    fn write(&mut self, n: usize) {
        let v = self.value(self.kinds[n]);
        self.b.def_var(self.variables[n], v);
    }

    /// An address and what to add to it, for `bytes` within a part of the
    /// arena: a place that is said, or one that is reckoned.
    fn place(&mut self, part: std::ops::Range<i32>, bytes: i32) -> (Value, i32) {
        let at = self.b.use_var(self.arena);
        let long = part.end - part.start;
        match self.random.percent(60) {
            true => {
                let n = self.random.below((long / bytes) as usize) as i32;
                let (mut at, mut on) = (at, part.start + n * bytes);
                // Sometimes by a sum or two.
                while self.random.percent(30) {
                    let some = 8 * self.random.below(12) as i32 - 32;
                    at = self.ins().iadd_imm_s(at, i64::from(some));
                    on -= some;
                }
                (at, on)
            }
            // An item's, by its index: a value of two words, or a number.
            false if self.random.percent(40) => {
                let size = self.random.of(&[16, 16, 8]);
                let n = self.value(I64);
                let mask = self.ins().iconst(I64, i64::from(long / size - 1));
                let index = self.ins().band(n, mask);
                let away = self.ins().imul_imm_s(index, i64::from(size));
                let on = self.random.below((size / bytes) as usize) as i32 * bytes;
                (self.ins().iadd(at, away), part.start + on)
            }
            false => {
                let n = self.value(I64);
                let mask = self.ins().iconst(I64, i64::from(long - bytes));
                let away = self.ins().band(n, mask);
                (self.ins().iadd(at, away), part.start)
            }
        }
    }

    fn int_cc(&mut self) -> IntCC {
        self.random.of(&[
            IntCC::Equal,
            IntCC::NotEqual,
            IntCC::SignedLessThan,
            IntCC::SignedLessThanOrEqual,
            IntCC::SignedGreaterThan,
            IntCC::SignedGreaterThanOrEqual,
            IntCC::UnsignedLessThan,
            IntCC::UnsignedLessThanOrEqual,
            IntCC::UnsignedGreaterThan,
            IntCC::UnsignedGreaterThanOrEqual,
        ])
    }

    fn float_cc(&mut self) -> FloatCC {
        self.random.of(&[
            FloatCC::Equal,
            FloatCC::NotEqual,
            FloatCC::LessThan,
            FloatCC::LessThanOrEqual,
            FloatCC::GreaterThan,
            FloatCC::GreaterThanOrEqual,
            FloatCC::Unordered,
        ])
    }

    /// Whether something holds.
    fn holds(&mut self) -> Value {
        // Every now and then two of them put together, or the opposite.
        if self.random.percent(20) {
            let x = self.holds();
            return match self.random.below(5) {
                0 => self.ins().bxor_imm_s(x, 1),
                1 => self.ins().icmp_imm_s(IntCC::Equal, x, 0),
                n => {
                    let y = self.holds();
                    match n {
                        2 => self.ins().bor(x, y),
                        _ => self.ins().band(x, y),
                    }
                }
            };
        }
        match self.random.below(10) {
            0..=3 => {
                let ty = self.random.of(&[I64, I64, I64, I32, I8]);
                let (x, y) = (self.value(ty), self.value(ty));
                let cc = self.int_cc();
                self.ins().icmp(cc, x, y)
            }
            4..=6 => {
                let ty = self.random.of(&[I64, I64, I32, I8]);
                let (x, n) = (self.value(ty), self.random.int());
                let cc = self.int_cc();
                self.ins().icmp_imm_s(cc, x, n)
            }
            _ => {
                let x = self.value(F64);
                // Two of them are not often equal by themselves.
                let y = if self.random.percent(15) {
                    x
                } else {
                    self.value(F64)
                };
                let cc = self.float_cc();
                self.ins().fcmp(cc, x, y)
            }
        }
    }

    /// Two ints for a division that does not stop the machine.
    fn divided(&mut self) -> (Value, Value) {
        let (x, y) = (self.value(I64), self.value(I64));
        match self.random.below(10) {
            0..=2 => {
                let by = self.random.of(&[1, 2, 3, 8, 10, 1000, 1 << 40, -2, -7]);
                (x, self.ins().iconst(I64, by))
            }
            // By any but zero, of any that is not the least.
            3..=7 => {
                let y = self.ins().bor_imm_s(y, 1);
                (self.ins().ushr_imm_u(x, 1), y)
            }
            // Of any, by any that is greater than zero.
            _ => {
                let y = self.ins().ushr_imm_u(y, 1);
                (x, self.ins().bor_imm_s(y, 1))
            }
        }
    }

    /// A step or a few, whose results may be used from here on.
    fn step(&mut self) {
        let made = match self.random.below(100) {
            0..=9 => {
                let (x, y) = (self.value(I64), self.value(I64));
                match self.random.percent(50) {
                    true => self.ins().iadd(x, y),
                    false => self.ins().isub(x, y),
                }
            }
            10..=14 => {
                let ty = self.random.of(&[I64, I32, I8, I8]);
                let (x, y) = (self.value(ty), self.value(ty));
                match self.random.percent(50) {
                    true => self.ins().band(x, y),
                    false => self.ins().bor(x, y),
                }
            }
            15..=17 => {
                let (x, y) = self.divided();
                self.ins().sdiv(x, y)
            }
            18..=20 => {
                let (x, y) = self.divided();
                self.ins().srem(x, y)
            }
            21..=28 => {
                let (ty, n) = (self.random.of(&[I64, I64, I32, I8]), self.random.int());
                let which = self.random.below(5);
                let x = self.value(if which > 2 { I64 } else { ty });
                match which {
                    0 => self.ins().iadd_imm_s(x, n),
                    1 => self.ins().bor_imm_s(x, n),
                    2 => self.ins().bxor_imm_s(x, n),
                    3 => self.ins().imul_imm_s(x, n),
                    _ => self.ins().ushr_imm_u(x, n & 63),
                }
            }
            29..=30 => {
                let x = self.value(I64);
                self.ins().ineg(x)
            }
            31..=35 => {
                let (x, y) = (self.value(I64), self.value(I64));
                let (made, over) = match self.random.below(4) {
                    0 => self.ins().sadd_overflow(x, y),
                    1 => self.ins().ssub_overflow(x, y),
                    2 => self.ins().smul_overflow(x, y),
                    _ => {
                        let n = self.random.int();
                        self.ins().take_away(x, n)
                    }
                };
                self.keep(made);
                over
            }
            36..=44 => {
                let (x, y) = (self.value(F64), self.value(F64));
                match self.random.below(6) {
                    0 => self.ins().fadd(x, y),
                    1 => self.ins().fsub(x, y),
                    2 => self.ins().fmul(x, y),
                    3 => self.ins().fdiv(x, y),
                    4 => self.ins().fneg(x),
                    _ => self.ins().sqrt(x),
                }
            }
            45..=50 => self.holds(),
            51..=52 => {
                let x = self.value(I64);
                self.ins().fcvt_from_sint(x)
            }
            53 => {
                // Of one that has an int, and of 0 for any other.
                let x = self.value(F64);
                let (low, high) = (
                    self.ins().f64const(-TWO_TO_63),
                    self.ins().f64const(TWO_TO_63),
                );
                let over = self.ins().fcmp(FloatCC::GreaterThan, x, low);
                let under = self.ins().fcmp(FloatCC::LessThan, x, high);
                let between = self.ins().band(over, under);
                let zero = self.ins().f64const(0.0);
                let x = self.ins().select(between, x, zero);
                self.ins().fcvt_to_sint(x)
            }
            54..=55 => {
                let x = self.value(I64);
                self.ins().bitcast(F64, x)
            }
            56..=57 => {
                // A NaN's bits are not said.
                let x = self.value(F64);
                let bits = self.ins().bitcast(I64, x);
                let nan = self.ins().fcmp(FloatCC::Unordered, x, x);
                let zero = self.ins().iconst(I64, 0);
                self.ins().select(nan, zero, bits)
            }
            58..=61 => {
                let (from, to) = self
                    .random
                    .of(&[(I8, I64), (I8, I64), (I32, I64), (I8, I32)]);
                let x = self.value(from);
                self.ins().uextend(to, x)
            }
            62..=65 => {
                let (from, to) = self
                    .random
                    .of(&[(I64, I8), (I64, I8), (I64, I32), (I32, I8)]);
                let x = self.value(from);
                self.ins().ireduce(to, x)
            }
            66..=70 => {
                let ty = self.random.of(&[I64, I64, F64, I8, I32]);
                let (x, y) = (self.value(ty), self.value(ty));
                let c = match self.random.percent(70) {
                    true => self.holds(),
                    false => {
                        let ty = self.random.of(&[I8, I32, I64]);
                        self.value(ty)
                    }
                };
                self.ins().select(c, x, y)
            }
            71..=77 => match self.random.below(6) {
                0 => {
                    let (at, on) = self.place(arena::FLOATS, 8);
                    self.ins().load(F64, at, on)
                }
                1 => {
                    let (at, on) = self.place(arena::INTS, 2);
                    self.ins().uload16(at, on)
                }
                2 => {
                    let (at, on) = self.place(arena::INTS, 4);
                    self.ins().uload32(at, on)
                }
                _ => {
                    let (ty, bytes) = self.random.of(&[(I64, 8), (I32, 4), (I8, 1)]);
                    let (at, on) = self.place(arena::INTS, bytes);
                    self.ins().load(ty, at, on)
                }
            },
            78..=84 => {
                let (ty, bytes) =
                    self.random
                        .of(&[(F64, 8), (I64, 8), (I64, 8), (I32, 4), (I8, 1)]);
                let part = if ty == F64 {
                    arena::FLOATS
                } else {
                    arena::INTS
                };
                let v = self.value(ty);
                let (at, on) = self.place(part, bytes);
                return self.ins().store(v, at, on);
            }
            85..=88 if !self.slots.is_empty() => {
                let (slot, bytes) = self.random.of(&self.slots);
                let at = 8 * self.random.below(bytes as usize / 8) as i32;
                if self.random.percent(50) {
                    let v = self.value(I64);
                    return self.ins().stack_store(v, slot, at);
                }
                self.ins().stack_load(slot, at)
            }
            89..=92 => return self.call(),
            _ => {
                let n = self.random.below(self.variables.len());
                return self.write(n);
            }
        };
        self.keep(made);
        // What was made is soon in a variable, and so shows at the end.
        if self.random.percent(30) {
            let ty = self.b.type_of(made);
            if let Some(n) = (0..self.kinds.len()).find(|n| self.kinds[*n] == ty) {
                self.b.def_var(self.variables[n], made);
            }
        }
    }

    /// A question, and a cold block for one of its answers, that mostly goes
    /// on behind it. What was made before is there on both ways.
    fn aside(&mut self, deep: usize) {
        let out = self.out;
        let c = self.holds();
        let (cold, on) = (self.b.create_block(), self.b.create_block());
        if self.random.percent(90) {
            self.b.set_cold_block(cold);
        }
        // Mostly there are two ways to what lies behind it. A value may come
        // by either, and then each has a block of its own to say so.
        let takes = self.random.percent(25);
        // Or a variable of its own, which each way writes and which is read
        // right behind them, once: as cig's code has one at every use of a
        // record's field, for what the way that runs reads and the way aside
        // has a helper find. It is nobody's after that, so the next one's
        // life never meets it.
        let short = (!takes && self.random.percent(45)).then(|| {
            let ty = self.random.of(&[I64, I64, I64, F64]);
            (self.b.declare_var(ty), ty)
        });
        let apart = takes || short.is_some();
        let warm = if apart { self.b.create_block() } else { on };
        self.as_cold(&[cold, on, warm]);
        match self.random.percent(50) {
            true => self.ins().brif(c, cold, warm),
            false => self.ins().brif(c, warm, cold),
        }
        let known = self.there.len();
        self.b.switch_to_block(cold);
        for _ in 0..1 + self.random.below(4) {
            match self.random.below(10) {
                0 if deep > 0 => self.aside(deep - 1),
                1..=3 => self.call(),
                _ => self.step(),
            }
        }
        let with = |this: &mut Self| match takes {
            true => vec![this.value(I64)],
            false => Vec::new(),
        };
        if let Some((var, ty)) = short {
            let v = self.value(ty);
            self.b.def_var(var, v);
        }
        match self.random.below(10) {
            // A wide one has ways out of its own.
            0 if self.wide && self.random.percent(60) => self.leave(),
            0 => self.ins().jump(out, &[]),
            1 if !takes => {
                let c = self.holds();
                self.ins().brif(c, on, out);
            }
            _ => {
                let with = with(self);
                self.ins().jump(on, &with);
            }
        }
        self.there.truncate(known);
        let given = takes.then(|| self.b.append_block_param(on, I64));
        if apart {
            self.b.switch_to_block(warm);
            if let Some((var, ty)) = short {
                let v = self.value(ty);
                self.b.def_var(var, v);
            }
            let with = with(self);
            self.ins().jump(on, &with);
            self.there.truncate(known);
        }
        self.b.switch_to_block(on);
        self.there.extend(given);
        if let Some((var, ty)) = short {
            let v = self.b.use_var(var);
            let w = self.value(ty);
            let both = match ty {
                F64 => self.ins().fadd(v, w),
                _ => self.ins().iadd(v, w),
            };
            self.keep(both);
            // And more of them right behind it, as one use of a field comes
            // behind another: each has its life to itself.
            for _ in 0..self.random.below(4) {
                self.short();
            }
        }
        // What was there before is asked for again.
        for _ in 0..self.random.below(3) {
            self.step();
        }
    }

    /// A word that is read, and one operation that wants it, right behind the read or behind
    /// steps that may write there. Where it's a question a cold block mostly wants it too.
    fn wanted(&mut self) {
        let of = [(I64, 8), (I64, 8), (I64, 8), (I32, 4), (I8, 1), (F64, 8)];
        let (ty, bytes) = self.random.of(&of);
        let part = match ty {
            F64 => arena::FLOATS,
            _ => arena::INTS,
        };
        let (at, on) = self.place(part, bytes);
        let v = self.ins().load(ty, at, on);
        for _ in 0..self.random.below(3) {
            match self.random.below(8) {
                0 => {
                    let other = self.value(ty);
                    self.ins().store(other, at, on);
                }
                1 => self.call(),
                2 => self.aside(0),
                _ => self.step(),
            }
        }
        let x = self.value(ty);
        let (a, b) = match self.random.percent(50) {
            true => (x, v),
            false => (v, x),
        };
        if self.random.percent(45) {
            let made = match (ty, self.random.below(5)) {
                (F64, 0) => self.ins().fadd(a, b),
                (F64, 1) => self.ins().fsub(a, b),
                (F64, 2) => self.ins().fmul(a, b),
                (F64, 3) => self.ins().fdiv(a, b),
                (F64, _) => self.ins().sqrt(v),
                (I64, 0) => {
                    let (made, over) = self.ins().ssub_overflow(a, b);
                    self.keep(made);
                    over
                }
                (I64, 1) => {
                    let (made, over) = self.ins().smul_overflow(a, b);
                    self.keep(over);
                    made
                }
                (I64, 2) => self.ins().isub(a, b),
                (I64, 3) => {
                    let float = self.ins().bitcast(F64, v);
                    let y = self.value(F64);
                    self.ins().fsub(y, float)
                }
                (I64, _) => self.ins().fcvt_from_sint(v),
                (I32, _) => self.ins().bor(a, b),
                (_, 0..=2) => self.ins().uextend(I64, v),
                _ => self.ins().band(a, b),
            };
            return self.keep(made);
        }
        let c = match ty {
            F64 => {
                let cc = self.float_cc();
                self.ins().fcmp(cc, a, b)
            }
            _ if self.random.percent(30) => {
                let (cc, n) = (self.int_cc(), self.random.int());
                self.ins().icmp_imm_s(cc, v, n)
            }
            _ => {
                let cc = self.int_cc();
                self.ins().icmp(cc, a, b)
            }
        };
        let (cold, on_) = (self.b.create_block(), self.b.create_block());
        if self.random.percent(90) {
            self.b.set_cold_block(cold);
        }
        self.as_cold(&[cold, on_]);
        match self.random.percent(50) {
            true => self.ins().brif(c, cold, on_),
            false => self.ins().brif(c, on_, cold),
        }
        let known = self.there.len();
        self.b.switch_to_block(cold);
        if self.random.percent(35) {
            let other = self.value(ty);
            self.ins().store(other, at, on);
        }
        if self.random.percent(80) {
            self.there.push(v);
            self.step();
            let ty = self.b.type_of(v);
            if let Some(n) = (0..self.kinds.len()).find(|n| self.kinds[*n] == ty) {
                self.b.def_var(self.variables[n], v);
            }
        }
        for _ in 0..self.random.below(2) {
            self.step();
        }
        self.ins().jump(on_, &[]);
        self.there.truncate(known);
        self.b.switch_to_block(on_);
    }

    /// A word that gets a constant more, or one less than it was with a question: whether that
    /// was the last. Mostly it's asked as cig's holders are, and sometimes nearly so.
    fn counted(&mut self) {
        let (at, on) = self.place(arena::INTS, 8);
        let most = self.random.of(&[1, 1, 1, 1, 2, -1, 1 << 40]);
        // What random bits are is hardly ever the last one. Which of two it is nobody knows
        // before it runs.
        if self.random.percent(70) {
            let one = self.ins().iconst(I64, most);
            let more = self.ins().iconst(I64, most + 1);
            let c = self.holds();
            let was = self.ins().select(c, one, more);
            self.ins().store(was, at, on);
            // Nor does it know that this is what lies there.
            self.call();
        }
        let was = self.ins().load(I64, at, on);
        if self.random.percent(40) {
            let more = self.ins().iadd_imm_s(was, most);
            if self.random.percent(20) {
                self.step();
            }
            self.ins().store(more, at, on);
            if self.random.percent(15) {
                self.there.push(was);
            }
            return;
        }
        if self.random.percent(10) {
            self.step();
        }
        let equal = self.random.percent(70);
        let cc = match equal {
            true => IntCC::Equal,
            false => IntCC::NotEqual,
        };
        let c = self.ins().icmp_imm_s(cc, was, most);
        let [last, others, behind] = [(); 3].map(|()| self.b.create_block());
        if self.random.percent(80) {
            self.b.set_cold_block(last);
        }
        self.as_cold(&[last, others, behind]);
        match equal {
            true => self.ins().brif(c, last, others),
            false => self.ins().brif(c, others, last),
        }
        let known = self.there.len();
        self.b.switch_to_block(others);
        if self.random.percent(15) {
            self.step();
        }
        let less = match self.random.percent(90) {
            true => most.wrapping_neg(),
            false => self.random.of(&[1, -1, -2]),
        };
        let less = self.ins().iadd_imm_s(was, less);
        let (to, to_on) = match self.random.percent(92) {
            true => (at, on),
            false => self.place(arena::INTS, 8),
        };
        self.ins().store(less, to, to_on);
        self.ins().jump(behind, &[]);
        self.there.truncate(known);
        self.b.switch_to_block(last);
        // Who lets go of it reads it again, now and then in the same code.
        let again = self
            .random
            .percent(30)
            .then(|| self.b.ins().load(I64, at, on));
        self.there.extend(again);
        for _ in 0..self.random.below(3) {
            self.step();
        }
        if let (Some(again), true) = (again, self.random.percent(50)) {
            if let Some(n) = (0..self.kinds.len()).find(|n| self.kinds[*n] == I64) {
                self.b.def_var(self.variables[n], again);
            }
        }
        self.ins().jump(behind, &[]);
        self.there.truncate(known);
        self.b.switch_to_block(behind);
    }

    /// Floats go from one place to another, as two items do that change places. Now and then somebody
    /// reckons with one of them as well, wants its bits, or has it in a variable
    /// ([`Function::sends_words`]).
    fn sent(&mut self) {
        let (one, other) = (self.place(arena::FLOATS, 8), self.place(arena::FLOATS, 8));
        let (x, y) = (
            self.ins().load(F64, one.0, one.1),
            self.ins().load(F64, other.0, other.1),
        );
        for _ in 0..self.random.below(2) {
            self.step();
        }
        match self.random.below(8) {
            0 => {
                let sum = self.ins().fadd(x, y);
                self.keep(sum);
            }
            1 => self.keep(x),
            2..=3 => {
                let bits = self.ins().bitcast(I64, x);
                let more = self.value(I64);
                let bits = self.ins().iadd(bits, more);
                self.keep(bits);
            }
            _ => {}
        }
        if self.random.percent(80) {
            self.ins().store(y, one.0, one.1);
        }
        if self.random.percent(30) {
            self.aside(0);
        }
        self.ins().store(x, other.0, other.1);
    }

    /// Two words of memory are compared by their order, or a byte is asked for being zero, and
    /// either way writes a few variables: what `if a[i] < b[i] { … }` is in a loop. Mostly it's
    /// just that, and sometimes nearly so (`flint::chosen`).
    fn tossed(&mut self) {
        let ints: Vec<usize> = (0..self.kinds.len())
            .filter(|n| self.kinds[*n] == I64)
            .collect();
        if ints.is_empty() {
            return self.step();
        }
        // An index that goes on, so that the place is another one whenever this is come to again.
        let index = self.variables[self.random.of(&ints)];
        let was = self.b.use_var(index);
        if self.random.percent(85) {
            let by = self.random.of(&[1, 1, 3, -1]);
            let next = self.ins().iadd_imm_s(was, by);
            self.b.def_var(index, next);
        }
        // What a variable has, read in front of the question. Now and then something else is
        // written there since.
        let read = self.random.percent(50).then(|| {
            let n = self.random.of(&ints);
            let had = self.b.use_var(self.variables[n]);
            if self.random.percent(40) {
                let next = match self.random.percent(60) {
                    true => self.ins().take_away(had, 2).0,
                    false => self.value(I64),
                };
                self.b.def_var(self.variables[n], next);
                return (n, if self.random.percent(60) { next } else { had });
            }
            (n, had)
        });
        let ty = self.random.of(&[I64, I64, I64, F64, I8]);
        let x = self.word_at(was, ty);
        let c = match ty {
            I8 => {
                let cc = self.random.of(&[IntCC::Equal, IntCC::NotEqual]);
                self.ins().icmp_imm_s(cc, x, 0)
            }
            F64 => {
                let y = self.word_at(was, ty);
                let cc = self.float_cc();
                self.ins().fcmp(cc, x, y)
            }
            _ => {
                let y = self.word_at(was, ty);
                let cc = self.int_cc();
                self.ins().icmp(cc, x, y)
            }
        };
        let [yes, no, on] = [(); 3].map(|()| self.b.create_block());
        self.as_cold(&[yes, no, on]);
        // And a variable that gets just that on one way, and a sum of it on the other.
        let both = read.filter(|_| self.random.percent(40));
        let both = both.map(|(_, had)| (self.random.of(&ints), had));
        // One way may leave all as it is, whichever it is.
        let (then, other) = match self.random.below(10) {
            0 | 1 => (on, no),
            2 | 3 => (yes, on),
            _ => (yes, no),
        };
        self.ins().brif(c, then, other);
        let known = self.there.len();
        for side in [yes, no] {
            self.b.switch_to_block(side);
            // A question of its own, whose seldom answer leaves.
            if self.random.percent(30) {
                let var = self.variables[self.random.of(&ints)];
                let had = self.b.use_var(var);
                let (made, none) = match self.random.below(4) {
                    0 => {
                        let less = self.ins().iadd_imm_s(had, -1);
                        (less, self.ins().icmp_imm_s(IntCC::SignedLessThan, less, 0))
                    }
                    1 | 2 => {
                        let n = self.random.of(&[1, 2, 9, 200]);
                        self.ins().take_away(had, n)
                    }
                    _ => {
                        let y = self.value(I64);
                        match self.random.percent(50) {
                            true => self.ins().sadd_overflow(had, y),
                            false => self.ins().sadd_overflow(y, had),
                        }
                    }
                };
                let (cold, next) = (self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(cold);
                self.as_cold(&[next]);
                self.ins().brif(none, cold, next);
                self.b.switch_to_block(cold);
                self.step();
                let out = self.out;
                self.ins().jump(out, &[]);
                self.there.truncate(known);
                self.b.switch_to_block(next);
                self.b.def_var(var, made);
            }
            for _ in 0..1 + self.random.below(3) {
                let read = read.filter(|_| self.random.percent(40));
                let n = match read {
                    Some((n, _)) => n,
                    None => self.random.below(self.variables.len()),
                };
                let mut v = self.value(self.kinds[n]);
                if self.kinds[n] == I64 && self.random.percent(35) {
                    let more = self.random.int();
                    v = self.ins().iadd_imm_s(v, more);
                }
                // A sum of what the variable has, which the other way may leave as it is.
                if read.is_some() || self.kinds[n] == I64 && self.random.percent(30) {
                    let had = match read {
                        Some((_, had)) => had,
                        None => self.b.use_var(self.variables[n]),
                    };
                    v = match self.random.below(5) {
                        0 => self.ins().iadd_imm_s(had, 1),
                        1 => self.ins().iadd_imm_s(had, -1),
                        2 => self.ins().iadd(had, v),
                        3 => self.ins().iadd(v, had),
                        _ => self.ins().isub(had, v),
                    };
                }
                self.b.def_var(self.variables[n], v);
            }
            if let Some((n, had)) = both {
                let v = match self.random.below(4) {
                    0 | 1 => had,
                    2 => self.ins().iadd_imm_s(had, 1),
                    _ => {
                        let v = self.value(I64);
                        self.ins().isub(had, v)
                    }
                };
                self.b.def_var(self.variables[n], v);
            }
            // Or whatever else, which may have to stay behind the question.
            if self.random.percent(10) {
                self.step();
            }
            self.ins().jump(on, &[]);
            self.there.truncate(known);
        }
        self.b.switch_to_block(on);
    }

    /// A word of the item that `n` says, or mostly so.
    fn word_at(&mut self, n: Value, ty: Type) -> Value {
        if self.random.percent(8) {
            return self.value(ty);
        }
        let part = match ty {
            F64 => arena::FLOATS,
            _ => arena::INTS,
        };
        let size = self.random.of(&[16, 8]);
        let mask = i64::from((part.end - part.start) / size - 1);
        let mask = self.ins().iconst(I64, mask);
        let item = self.ins().band(n, mask);
        let far = self.ins().imul_imm_s(item, i64::from(size));
        let at = self.b.use_var(self.arena);
        let at = self.ins().iadd(at, far);
        let on = part.start + self.random.below((size / 8) as usize) as i32 * 8;
        self.ins().load(ty, at, on)
    }

    /// What a cold block's question leads to is mostly cold as well, all of it.
    fn as_cold(&mut self, blocks: &[Block]) {
        if self.b.is_cold() && self.random.percent(75) {
            for block in blocks {
                self.b.set_cold_block(*block);
            }
        }
    }

    /// More values than a machine has registers for, made one behind another and
    /// all asked for again behind what is done meanwhile: steps, ways aside and
    /// calls.
    fn many(&mut self) {
        let count = 6 + self.random.below(12);
        let mut own: Vec<Value> = Vec::new();
        for n in 0..count {
            let float = self.random.percent(10);
            let part = if float { arena::FLOATS } else { arena::INTS };
            let (at, on) = self.place(part, 8);
            let ty = if float { F64 } else { I64 };
            let v = self.ins().load(ty, at, on);
            // Each is another one, whatever lies there.
            own.push(match float {
                true => v,
                false => self.ins().iadd_imm_s(v, n as i64 + 1),
            });
            // Some of them are variables' as well.
            if self.random.percent(20) {
                let alike = (0..self.kinds.len()).filter(|n| self.kinds[*n] == ty);
                let alike: Vec<usize> = alike.collect();
                if !alike.is_empty() {
                    let var = self.variables[self.random.of(&alike)];
                    self.b.def_var(var, v);
                }
            }
        }
        self.there.extend(&own);
        for _ in 0..self.random.below(5) {
            match self.random.below(10) {
                0..=2 => self.aside(1),
                3 => self.short(),
                4..=5 => self.call(),
                _ => self.step(),
            }
        }
        // In any order.
        for n in (1..own.len()).rev() {
            own.swap(n, self.random.below(n + 1));
        }
        let (floats, ints): (Vec<Value>, Vec<Value>) =
            own.into_iter().partition(|v| self.b.type_of(*v) == F64);
        for (all, float) in [(ints, false), (floats, true)] {
            let sum = all
                .into_iter()
                .reduce(|sum, v| match (float, self.random.percent(50)) {
                    (true, _) => self.b.ins().fadd(sum, v),
                    (_, true) => self.b.ins().iadd(sum, v),
                    (_, false) => self.b.ins().isub(sum, v),
                });
            self.there.extend(sum);
        }
    }

    /// Several questions one behind another, with one cold block for them all: it
    /// does what they were asked for some other way, and goes on where they do.
    fn chain(&mut self) {
        let (cold, behind) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(cold);
        let known = self.there.len();
        let var = self.random.percent(60).then(|| {
            let ty = self.random.of(&[I64, I64, F64]);
            (self.b.declare_var(ty), ty)
        });
        for _ in 0..2 + self.random.below(3) {
            let c = self.holds();
            let on = self.b.create_block();
            self.ins().brif(c, cold, on);
            self.b.switch_to_block(on);
            for _ in 0..self.random.below(3) {
                self.step();
            }
        }
        for (block, aside) in [(None, false), (Some(cold), true)] {
            if let Some(block) = block {
                self.b.switch_to_block(block);
                for _ in 0..1 + self.random.below(3) {
                    match self.random.below(4) {
                        0 => self.aside(1),
                        1 => self.call(),
                        _ => self.step(),
                    }
                }
            }
            if let Some((var, ty)) = var {
                let v = self.value(ty);
                self.b.def_var(var, v);
            }
            let to = match aside && self.random.percent(15) {
                true => self.out,
                false => behind,
            };
            self.ins().jump(to, &[]);
            self.there.truncate(known);
        }
        self.b.switch_to_block(behind);
        if let Some((var, _)) = var {
            let v = self.b.use_var(var);
            self.keep(v);
        }
    }

    /// A question, a cold block for one of its answers that calls and a warm
    /// one for the other, a variable of this place's own that each of them
    /// writes, and its one read behind them.
    fn short(&mut self) {
        let c = self.holds();
        let (cold, warm, on) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        self.b.set_cold_block(cold);
        self.as_cold(&[warm, on]);
        let ty = self.random.of(&[I64, I64, I64, F64]);
        let var = self.b.declare_var(ty);
        match self.random.percent(50) {
            true => self.ins().brif(c, cold, warm),
            false => self.ins().brif(c, warm, cold),
        }
        let known = self.there.len();
        for (block, aside) in [(cold, true), (warm, false)] {
            self.b.switch_to_block(block);
            match (aside, self.random.percent(60)) {
                (true, true) => self.call(),
                (true, false) => self.step(),
                _ => {}
            }
            let v = self.value(ty);
            self.b.def_var(var, v);
            self.ins().jump(on, &[]);
            self.there.truncate(known);
        }
        self.b.switch_to_block(on);
        let v = self.b.use_var(var);
        let w = self.value(ty);
        let both = match ty {
            F64 => self.ins().fadd(v, w),
            _ => self.ins().iadd(v, w),
        };
        self.keep(both);
    }

    /// A variable that counts, as cig's loops do: the new number is made and
    /// asked about, the way that goes on writes it, and the one aside has the
    /// old one and may ask for it.
    fn count(&mut self) {
        let out = self.out;
        let ints = (0..self.variables.len()).filter(|n| self.kinds[*n] == I64);
        let ints: Vec<Variable> = ints.map(|n| self.variables[n]).collect();
        if ints.is_empty() {
            return self.step();
        }
        let var = self.random.of(&ints);
        let old = self.b.use_var(var);
        let n = self.random.of(&[-1, 1, 1, 2, -7, 1 << 40]);
        let (new, c) = match self.random.below(5) {
            0 | 1 => {
                let new = self.ins().iadd_imm_s(old, n);
                let cc = self.random.of(&[
                    IntCC::SignedLessThan,
                    IntCC::Equal,
                    IntCC::SignedGreaterThan,
                ]);
                let with = self.random.of(&[0, 0, 0, 5]);
                (new, self.ins().icmp_imm_s(cc, new, with))
            }
            2 => self.ins().take_away(old, n),
            which => {
                let y = match self.random.percent(50) {
                    true => self.ins().iconst(I64, n),
                    false => self.value(I64),
                };
                match which {
                    3 => self.ins().sadd_overflow(old, y),
                    _ => self.ins().ssub_overflow(old, y),
                }
            }
        };
        let (cold, on, behind) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        self.b.set_cold_block(cold);
        self.as_cold(&[on, behind]);
        self.ins().brif(c, cold, on);
        let known = self.there.len();
        self.b.switch_to_block(cold);
        // It asks for the old one by its name, or for what the variable has.
        if self.random.percent(50) {
            self.there.push(old);
        }
        for _ in 0..self.random.below(3) {
            match self.random.percent(30) {
                true => self.call(),
                false => self.step(),
            }
        }
        match self.random.percent(30) {
            true => self.ins().jump(out, &[]),
            false => self.ins().jump(behind, &[]),
        }
        self.there.truncate(known);
        self.b.switch_to_block(on);
        for _ in 0..self.random.below(3) {
            self.step();
        }
        self.b.def_var(var, new);
        for _ in 0..self.random.below(3) {
            self.step();
        }
        self.ins().jump(behind, &[]);
        self.there.truncate(known);
        self.b.switch_to_block(behind);
    }

    /// A call, behind which now and then everything the slots have is
    /// forgotten: a zero says that nothing is known.
    fn call(&mut self) {
        self.calls();
        if self.random.percent(40) {
            let zero = self.ins().iconst(I64, 0);
            for (slot, bytes) in self.slots.clone() {
                for at in (0..bytes as i32).step_by(8) {
                    self.ins().stack_store(zero, slot, at);
                }
            }
        }
    }

    fn calls(&mut self) {
        let arena = self.b.use_var(self.arena);
        let made = match !self.units.is_empty() && self.random.percent(50) {
            true => {
                let n = self.random.below(self.units.len());
                let (func, sig) = self.units[n].clone();
                if sig.is_a_body {
                    let made = self.calls_a_body(func, sig.params.len() - COMMON);
                    return self.there.extend(made);
                }
                let more: Vec<Value> = sig.params[1..].iter().map(|ty| self.value(*ty)).collect();
                self.ins().call(func, &[&[arena], &more[..]].concat())
            }
            false => {
                let (n, sig) = self.random.of(&self.addressed);
                let takes = called()[n].params.clone();
                let more: Vec<Value> = takes[1..].iter().map(|ty| self.value(*ty)).collect();
                let at = self
                    .ins()
                    .load(ADDRESS, arena, arena::CALLED.start + 8 * n as i32);
                self.ins()
                    .call_indirect(sig, at, &[&[arena], &more[..]].concat())
            }
        };
        self.there.extend(made);
    }

    /// End the block being filled the way it was planned.
    fn end(&mut self, way: &Way, heads: &[Block], given: &[Vec<Value>], out: Block) {
        match way {
            Way::Jump(to) => {
                let takes: Vec<Type> = given[*to].iter().map(|v| self.b.type_of(*v)).collect();
                let with: Vec<Value> = takes.into_iter().map(|ty| self.value(ty)).collect();
                self.ins().jump(heads[*to], &with);
            }
            Way::Branch(then, other) => {
                let c = match self.random.below(10) {
                    0..=6 => self.holds(),
                    7 => {
                        let (x, y) = (self.value(I64), self.value(I64));
                        self.ins().sadd_overflow(x, y).1
                    }
                    _ => {
                        let ty = self.random.of(&[I8, I32, I64]);
                        self.value(ty)
                    }
                };
                self.ins().brif(c, heads[*then], heads[*other]);
            }
            Way::Table(default, to) => {
                let n = self.value(I64);
                let n = match self.random.percent(80) {
                    true => {
                        let mask = self.ins().iconst(I64, 7);
                        self.ins().band(n, mask)
                    }
                    false => n,
                };
                let n = self.ins().ireduce(I32, n);
                let to: Vec<Block> = to.iter().map(|to| heads[*to]).collect();
                self.ins().br_table(n, heads[*default], &to);
            }
            Way::Return if self.wide && self.random.percent(60) => self.leave(),
            Way::Return => self.ins().jump(out, &[]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_one_is_a_function_and_the_same_from_the_same_number() {
        for seed in 0..2000 {
            let unit = unit(seed);
            for (n, f) in unit.iter().enumerate() {
                assert_eq!(f.check(), Ok(()), "{seed}, {n}: {f:?}");
            }
            let again = super::unit(seed);
            assert_eq!(format!("{unit:?}"), format!("{again:?}"), "{seed}");
        }
    }
}
