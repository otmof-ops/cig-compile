// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A back end held to what the IR means: random functions
//! ([`super::random`]) are run by the interpreter and as machine code, from
//! the same arguments and the same memory. What they return, what they leave
//! in memory and which functions they call with what has to be the same.
//!
//! Whether that sees anything is tested too. Each of [`FAULTS`] is something
//! a back end may get wrong, planted in every function, and each has to be
//! found. Wrong machine code may do anything, so it runs in a process of its
//! own.
//!
//! `CIG_IR_UNITS` says how many units the comparison takes (400), and
//! `CIG_IR_FROM` the first one's number.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::io::{Read as _, Write as _};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use cig_native::{Arch, Code, Context, Entry, Mapped, Rule, Section, Tables, Ty};
use cranelift_codegen::ir::{self as clif, condcodes, InstructionData, Opcode};

use super::check::bytes;
use super::interpret::{run, Stopped, World};
use super::random::{self, arena, called, Random};
use super::types::{I32, I64};
use super::{
    Builder, Callee, CheckedOp, End, FloatCC, FloatOp, Function, IntCC, IntImmOp, IntOp, Op,
    Signature, Step, Type, Value, ADDRESS,
};
use crate::backend::{self, Backend, Made};
use crate::cranelift::Cranelift;

// ----- the two ways to run one ------------------------------------------------

/// The words of the arena, and some behind it that nothing may write.
const WORDS: usize = arena::BYTES / 8 + 8;

/// The arena, and what a unit is given and gives beside it.
#[repr(C, align(16))]
struct Memory {
    arena: [u64; WORDS],
    given: [u64; 16],
    returned: [u64; 2],
}

/// Everything one call of a unit left.
#[derive(Clone, PartialEq, Debug)]
struct Left {
    returned: Vec<u64>,
    arena: Vec<u64>,
    /// The functions called by address, with what each was given.
    called: Vec<(usize, Vec<u64>)>,
}

impl Left {
    /// Any NaN is any other, where floats lie.
    fn of(returned: Vec<u64>, arena: &[u64], called: Vec<(usize, Vec<u64>)>) -> Left {
        let floats = arena::FLOATS.start as usize / 8..arena::FLOATS.end as usize / 8;
        let word = |(n, v): (usize, &u64)| match floats.contains(&n) && f64::from_bits(*v).is_nan()
        {
            true => f64::NAN.to_bits(),
            false => *v,
        };
        let arena = arena.iter().enumerate().map(word).collect();
        Left {
            returned,
            arena,
            called,
        }
    }
}

/// The low bytes, as many as the type has.
fn cut(v: u64, ty: Type) -> u64 {
    match bytes(ty) {
        8 => v,
        n => v & ((1 << (8 * n)) - 1),
    }
}

/// What the function that is called by address number `n` does: it gives a
/// number that everything it was given goes into, and writes a word of the
/// arena, as the runtime does with a frame.
fn answer(n: usize, given: &[u64], arena: &mut [u64]) -> u64 {
    let mixed = given
        .iter()
        .fold(n as u64, |sum, v| Random::new(sum ^ v).word());
    let mut random = Random::new(mixed);
    let ints = arena::INTS.start as usize / 8..arena::INTS.end as usize / 8;
    arena[ints.start + random.below(ints.len())] = random.int() as u64;
    random.int() as u64
}

thread_local! {
    static CALLED: RefCell<Vec<(usize, Vec<u64>)>> = const { RefCell::new(Vec::new()) };
}

/// The same as machine code calls it. A register says nothing above what its
/// type has, neither here nor there.
extern "C" fn by_address<const N: usize>(at: *mut u64, a: u64, b: u64, c: u64) -> u64 {
    let sig = &called()[N];
    let given = [at as u64, a, b, c].into_iter().zip(&sig.params);
    let given: Vec<u64> = given.map(|(v, ty)| cut(v, *ty)).collect();
    // SAFETY: the first argument is the arena's address, which is
    // [`Memory`]'s own and `WORDS` long. Nothing borrows it while machine
    // code runs. (Where a planted fault makes it something else, this is
    // the process that may crash.)
    let made = answer(N, &given, unsafe {
        std::slice::from_raw_parts_mut(at, WORDS)
    });
    CALLED.with(|called| called.borrow_mut().push((N, given)));
    match sig.returns.first() {
        Some(ty) if bytes(*ty) < 8 => cut(made, *ty) | 0xdead_beef << 32,
        _ => made,
    }
}

/// Their addresses.
fn addresses() -> [u64; 8] {
    type Called = extern "C" fn(*mut u64, u64, u64, u64) -> u64;
    let all: [Called; 8] = [
        by_address::<0>,
        by_address::<1>,
        by_address::<2>,
        by_address::<3>,
        by_address::<4>,
        by_address::<5>,
        by_address::<6>,
        by_address::<7>,
    ];
    assert_eq!(all.len(), called().len());
    all.map(|f| f as usize as u64)
}

/// The interpreter's world: the arena at the address it has in the other
/// one, and the unit's functions.
struct Said<'a> {
    unit: &'a [Function],
    at: u64,
    arena: Vec<u64>,
    called: Vec<(usize, Vec<u64>)>,
    /// The steps that are left, for this call and for the ones in it.
    fuel: u64,
    /// They were not enough.
    long: bool,
}

impl Said<'_> {
    fn word(&mut self, at: u64, n: u32) -> Result<(&mut u64, u32), String> {
        let from = at.wrapping_sub(self.at);
        match from.checked_add(n.into()) {
            Some(to) if to <= arena::BYTES as u64 => {
                Ok((&mut self.arena[from as usize / 8], from as u32 % 8 * 8))
            }
            _ => Err(format!("{n} bytes at {from} of the arena")),
        }
    }
}

impl World for Said<'_> {
    fn load(&mut self, at: u64, n: u32) -> Result<u64, String> {
        let (word, by) = self.word(at, n)?;
        let above = 64 - 8 * n;
        Ok(*word >> by << above >> above)
    }

    fn store(&mut self, at: u64, n: u32, v: u64) -> Result<(), String> {
        let (word, by) = self.word(at, n)?;
        let mask = u64::MAX >> (64 - 8 * n) << by;
        *word = *word & !mask | v << by & mask;
        Ok(())
    }

    fn call(&mut self, callee: Callee, args: &[u64]) -> Result<Vec<u64>, String> {
        let unit = self.unit;
        let Callee::Unit(n) = callee else {
            return Err("no keeper here".to_string());
        };
        // Half of them, so that a call in it finds some.
        let mut fuel = self.fuel / 2;
        self.fuel -= fuel;
        let gives = run(&unit[n as usize], args, self, &mut fuel);
        self.fuel += fuel;
        self.long |= gives == Err(Stopped::Fuel);
        gives.map_err(|stopped| format!("{stopped:?}"))
    }

    fn call_at(&mut self, at: u64, args: &[u64]) -> Result<Vec<u64>, String> {
        let n = addresses()
            .iter()
            .position(|f| *f == at)
            .ok_or("no function there")?;
        let made = answer(n, args, &mut self.arena);
        self.called.push((n, args.to_vec()));
        let gives = called()[n]
            .returns
            .iter()
            .map(|ty| cut(made, *ty))
            .collect();
        Ok(gives)
    }
}

/// The function a unit is called through: by the one convention there is for
/// an entry, with the address of [`Memory::given`] as its one argument.
fn wrapper(first: &Signature) -> Function {
    let mut b = Builder::new(Signature::new(&[ADDRESS; 3], &[I32]));
    let entry = b.create_block();
    let params = b.take_params(entry);
    b.switch_to_block(entry);
    let given = b.ins().load(ADDRESS, params[1], 0);
    let mut with = Vec::new();
    for (n, ty) in first.params.iter().enumerate() {
        let slot = 8 * n as i32;
        with.push(match ty {
            Type::F64 => b.ins().load(Type::F64, given, slot),
            ty => {
                let v = b.ins().load(I64, given, slot);
                if *ty == I64 {
                    v
                } else {
                    b.ins().ireduce(*ty, v)
                }
            }
        });
    }
    let sig = b.import_signature(first.clone());
    let func = b.import_function(Callee::Unit(0), sig);
    for (n, v) in b.ins().call(func, &with).into_iter().enumerate() {
        let v = if b.type_of(v) == I64 {
            v
        } else {
            b.ins().uextend(I64, v)
        };
        b.ins().store(v, given, 8 * (16 + n) as i32);
    }
    let fine = b.ins().iconst(I32, 0);
    b.ins().return_(&[fine]);
    b.finish()
}

/// Units as machine code, an entry each, mapped as the runtime maps them.
struct Loaded {
    code: Code,
    _file: tempfile::NamedTempFile,
}

fn loaded(back_end: &dyn Backend, units: &[Vec<Function>]) -> Result<Loaded, String> {
    let (mut made, mut starts): (Vec<Made>, Vec<usize>) = Default::default();
    for unit in units {
        starts.push(made.len());
        for (n, f) in [&wrapper(&unit[0].signature)]
            .into_iter()
            .chain(unit)
            .enumerate()
        {
            let one = back_end.compile(f);
            let one = one.map_err(|what| format!("function {n} (0 is the wrapper): {what}"))?;
            if !one.stray.is_empty() {
                return Err(format!("{:?}", one.stray));
            }
            made.push(one);
        }
    }
    // A unit's own functions lie behind its wrapper.
    let place = |piece, to| match to {
        Callee::Unit(n) => {
            let unit = starts.partition_point(|start| *start <= piece) - 1;
            Some(starts[unit] + 1 + n as usize)
        }
        Callee::Keeper => None,
    };
    let arch = back_end.arch();
    let pieces = made.iter().map(|one| (&one.code[..], &one.calls[..]));
    let (code, at) = backend::join(arch, arch.code_align() as usize, pieces, place)?;
    let entries = starts.iter().enumerate().map(|(n, piece)| Entry {
        func: n as u32,
        offset: at[*piece] as u32,
        args: vec![Ty::Int],
        ret: Ty::Int,
    });
    let section = Section {
        arch,
        module: [0; 32],
        entries: entries.collect(),
        code,
        sites: Vec::new(),
        bodies: Vec::new(),
        rule: Rule::None,
    };
    let body = section.to_bytes().map_err(|e| format!("{e:?}"))?;
    let tables = Tables::parse(&body).map_err(|e| format!("{e:?}"))?;
    let mut file = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    let written = file.write_all(&body).and_then(|()| file.flush());
    written.map_err(|e| e.to_string())?;
    let long = tables.code_len as usize;
    let mapped = Mapped::map(file.as_file(), 0, long).map_err(|e| format!("{e:?}"))?;
    // SAFETY: the file is this function's own and nothing writes it after
    // the flush; the code is what the back end made a moment ago for this
    // machine, entered by the convention `wrapper` has. (What a planted
    // fault makes of it runs in a process of its own.)
    let code = unsafe { mapped.arm(&body[..long], &tables) }.map_err(|e| format!("{e:?}"))?;
    Ok(Loaded { code, _file: file })
}

/// What the interpreter says one call of a unit leaves, or `None` where it
/// takes too long. The memory has the arena and the arguments in it.
fn said(unit: &[Function], memory: &Memory) -> Result<Option<Left>, String> {
    let mut world = Said {
        unit,
        at: memory.arena.as_ptr() as u64,
        arena: memory.arena.to_vec(),
        called: Vec::new(),
        fuel: 200_000,
        long: false,
    };
    let args = unit[0].signature.params.iter().zip(memory.given);
    let args: Vec<u64> = args.map(|(ty, v)| cut(v, *ty)).collect();
    match world.call(Callee::Unit(0), &args) {
        Err(_) if world.long => Ok(None),
        Err(what) => Err(what),
        Ok(returned) => Ok(Some(Left::of(returned, &world.arena, world.called))),
    }
}

/// Fill the memory for one call: the same for every way to make it.
fn fill(memory: &mut Memory, signature: &Signature, random: &mut Random) {
    let at = memory.arena.as_ptr() as u64;
    for (n, word) in memory.arena.iter_mut().enumerate() {
        let floats = arena::FLOATS.contains(&(8 * n as i32));
        *word = match n < 8 {
            true => addresses()[n],
            false => random.bits(if floats { Type::F64 } else { I64 }),
        };
    }
    for (n, ty) in signature.params.iter().enumerate() {
        memory.given[n] = if n == 0 { at } else { random.bits(*ty) };
    }
}

/// What was compared, in numbers.
#[derive(Default, Debug)]
struct Seen {
    units: usize,
    functions: usize,
    calls: usize,
    /// Calls that took more steps than they were given, and are not looked at.
    long: usize,
}

/// Hold `back_end` to the interpreter over `units` units from number `from`:
/// what was seen, or the first difference.
fn hold(back_end: &dyn Backend, from: u64, units: u64) -> Result<Seen, String> {
    let mut seen = Seen::default();
    let mut memory = Box::new(Memory {
        arena: [0; WORDS],
        given: [0; 16],
        returned: [0; 2],
    });
    let numbers: Vec<u64> = (from..from + units).collect();
    for some in numbers.chunks(16) {
        let made: Vec<Vec<Function>> = some.iter().map(|n| random::unit(*n)).collect();
        let native = loaded(back_end, &made).map_err(|what| {
            // Which of them it is.
            let one =
                |unit: &&Vec<Function>| loaded(back_end, std::slice::from_ref(*unit)).is_err();
            let n = made.iter().position(|unit| one(&unit)).map(|n| some[n]);
            format!("unit {n:?}: {what}")
        })?;
        for (at, (number, unit)) in some.iter().zip(&made).enumerate() {
            seen.units += 1;
            seen.functions += unit.len();
            let mut random = Random::new(!number);
            for call in 0..6 {
                // The same memory and the same arguments for both.
                let signature = &unit[0].signature;
                fill(&mut memory, signature, &mut random);
                let said =
                    said(unit, &memory).map_err(|e| format!("unit {number} is none: {e}"))?;
                let Some(said) = said else {
                    seen.long += 1;
                    continue;
                };
                CALLED.with(|called| called.borrow_mut().clear());
                let given = [memory.given.as_ptr() as u64];
                let status = native.code.call(at, &mut Context::new(0, 0), &given);
                let returned = memory.returned[..signature.returns.len()].to_vec();
                let did = Left::of(returned, &memory.arena, CALLED.with(|c| c.borrow().clone()));
                if status.map(|(status, _)| status) != Some(0) || said != did {
                    return Err(format!(
                        "unit {number}, call {call}, {status:?}:\n said {said:x?}\n did  {did:x?}"
                    ));
                }
                seen.calls += 1;
            }
        }
    }
    Ok(seen)
}

// ----- what a back end may get wrong --------------------------------------------

/// A fault: its name, and how it is planted.
struct Fault(&'static str, Plant);

/// Where a fault is planted, wherever it fits.
enum Plant {
    /// In a step of the function, before the back end sees it.
    Step(fn(&Function, &mut Step)),
    /// In an instruction Cranelift makes machine code of.
    Clif(fn(&mut InstructionData)),
}

/// The other of two, or neither.
fn swap<T: PartialEq + Copy>(one: &mut T, pairs: &[(T, T)]) {
    let pair = pairs.iter().find(|(a, b)| a == one || b == one);
    if let Some((a, b)) = pair {
        *one = if one == a { *b } else { *a };
    }
}

/// The two values swapped, where they are of one type.
fn turn(f: &Function, vs: &mut [Value]) {
    for n in 1..vs.len() {
        if f.type_of(vs[n - 1]) == f.type_of(vs[n]) && vs[n - 1] != vs[n] {
            return vs.swap(n - 1, n);
        }
    }
}

macro_rules! op {
    ($name:literal, $f:pat, $op:pat => $do:expr) => {
        Fault(
            $name,
            Plant::Step(|$f, step| {
                if let Step::Op($op) = step {
                    $do;
                }
            }),
        )
    };
}

macro_rules! clif {
    ($name:literal, $from:ident => $to:ident) => {
        Fault(
            $name,
            Plant::Clif(|data| match data {
                InstructionData::Unary { opcode, .. }
                | InstructionData::Binary { opcode, .. }
                | InstructionData::Load { opcode, .. }
                    if *opcode == Opcode::$from =>
                {
                    *opcode = Opcode::$to
                }
                _ => {}
            }),
        )
    };
    ($name:literal, float $from:ident => $to:ident) => {
        Fault(
            $name,
            Plant::Clif(|data| {
                if let InstructionData::FloatCompare { cond, .. } = data {
                    if *cond == condcodes::FloatCC::$from {
                        *cond = condcodes::FloatCC::$to;
                    }
                }
            }),
        )
    };
}

/// What is planted first: nothing, which nobody may find.
const NOTHING: &str = "nothing";

static FAULTS: &[Fault] = &[
    Fault(NOTHING, Plant::Step(|_, _| {})),
    // ints
    op!("add and sub", _, Op::IntOp(op, ..) => swap(op, &[(IntOp::Add, IntOp::Sub)])),
    op!("and and or", _, Op::IntOp(op, ..) => swap(op, &[(IntOp::And, IntOp::Or)])),
    op!("a quotient for a remainder", _, Op::IntOp(op, ..) => {
        if *op == IntOp::Rem { *op = IntOp::Sub }
    }),
    op!("the operands of a difference", _, Op::IntOp(IntOp::Sub, x, y) => std::mem::swap(x, y)),
    op!("a constant that is added", _, Op::IntImmOp(IntImmOp::Add, _, n) => *n ^= 2),
    op!("a constant that is multiplied by", _, Op::IntImmOp(IntImmOp::Mul, _, n) => {
        *n = i64::from(*n as i32)
    }),
    op!("a wide constant that is added", _, Op::IntImmOp(IntImmOp::Add, _, n) => {
        *n = i64::from(*n as i32)
    }),
    op!("or for xor", _, Op::IntImmOp(op, ..) => swap(op, &[(IntImmOp::Or, IntImmOp::Xor)])),
    op!("a shift by one more", _, Op::IntImmOp(IntImmOp::ShiftDown, _, n) => *n = (*n + 1) & 63),
    op!("a shift by 32 and more", _, Op::IntImmOp(IntImmOp::ShiftDown, _, n) => *n &= 31),
    clif!("the sign moved down", Ushr => Sshr),
    clif!("a quotient without a sign", Sdiv => Udiv),
    clif!("a remainder without a sign", Srem => Urem),
    clif!("the bits turned round for a negation", Ineg => Bnot),
    op!("a constant", _, Op::Int(ty, n) => if *ty == I64 { *n = i64::from(*n as i32) }),
    // whether a result is one
    op!("checked add and sub", _, Op::Checked(op, ..) => swap(op, &[(CheckedOp::Add, CheckedOp::Sub)])),
    Fault(
        "a carry for an overflow of a sum",
        Plant::Clif(|data| over(data, Opcode::SaddOverflow, Opcode::UaddOverflow)),
    ),
    Fault(
        "a borrow for an overflow of a difference",
        Plant::Clif(|data| over(data, Opcode::SsubOverflow, Opcode::UsubOverflow)),
    ),
    Fault(
        "an overflow of a product without signs",
        Plant::Clif(|data| over(data, Opcode::SmulOverflow, Opcode::UmulOverflow)),
    ),
    // floats
    op!("float add and sub", _, Op::FloatOp(op, ..) => swap(op, &[(FloatOp::Add, FloatOp::Sub)])),
    op!("float mul and div", _, Op::FloatOp(op, ..) => swap(op, &[(FloatOp::Mul, FloatOp::Div)])),
    op!("the operands of a float division", _, Op::FloatOp(FloatOp::Div | FloatOp::Sub, x, y) => std::mem::swap(x, y)),
    clif!("no sign for a turned one", Fneg => Fabs),
    clif!("a square root rounded", Sqrt => Nearest),
    op!("a float's last bit", _, Op::Float(bits) => *bits ^= 1),
    op!("the sign of a float zero", _, Op::Float(bits) => if *bits << 1 == 0 { *bits ^= 1 << 63 }),
    clif!("an int without its sign as a float", FcvtFromSint => FcvtFromUint),
    // what holds
    op!("a limit that belongs to it", _, Op::IntCmp(cc, ..) => strict(cc)),
    op!("a limit that is a constant", _, Op::IntCmpImm(cc, ..) => strict(cc)),
    op!("a comparison without signs", _, Op::IntCmp(cc, ..) => unsigned(cc)),
    op!("a comparison with a constant without signs", _, Op::IntCmpImm(cc, ..) => unsigned(cc)),
    op!("a comparison's constant", _, Op::IntCmpImm(_, _, n) => *n = n.wrapping_add(1)),
    op!("a comparison's wide constant", f, Op::IntCmpImm(_, x, n) => {
        if f.type_of(*x) == I64 { *n = i64::from(*n as i32) }
    }),
    op!("equal and not", _, Op::IntCmp(cc, ..) => swap(cc, &[(IntCC::Equal, IntCC::NotEqual)])),
    op!("a float's limit that belongs to it", _, Op::FloatCmp(cc, ..) => {
        swap(cc, &[(FloatCC::LessThan, FloatCC::LessThanOrEqual), (FloatCC::GreaterThan, FloatCC::GreaterThanOrEqual)])
    }),
    clif!("a NaN that is equal", float Equal => UnorderedOrEqual),
    clif!("a NaN that is not not equal", float NotEqual => OrderedNotEqual),
    clif!("a NaN that is less", float LessThan => UnorderedOrLessThan),
    clif!("a NaN that is less or equal", float LessThanOrEqual => UnorderedOrLessThanOrEqual),
    clif!("a NaN that is greater", float GreaterThan => UnorderedOrGreaterThan),
    clif!("a NaN that is greater or equal", float GreaterThanOrEqual => UnorderedOrGreaterThanOrEqual),
    clif!("a NaN that is none", float Unordered => Ordered),
    op!("the other of two", _, Op::Select(_, x, y) => std::mem::swap(x, y)),
    // from one type to another
    clif!("a sign above it", Uextend => Sextend),
    // memory
    op!("a word further on", _, Op::Load(ty, _, at) => if bytes(*ty) == 8 { *at += 8 }),
    op!("a byte further on", _, Op::Load(Type::I8, _, at) => *at ^= 1),
    op!("half a word further on", _, Op::Load(I32, _, at) => *at ^= 4),
    op!("a store a word further on", f, Op::Store(v, _, at) => if bytes(f.type_of(*v)) == 8 { *at += 8 }),
    op!("a store of a byte further on", f, Op::Store(v, _, at) => if f.type_of(*v) == Type::I8 { *at ^= 1 }),
    clif!("two bytes with their sign", Uload16 => Sload16),
    clif!("four bytes with their sign", Uload32 => Sload32),
    op!("another word of a slot", f, Op::SlotLoad(slot, at) => {
        *at = (*at + 8) % f.slots()[slot.index()] as i32
    }),
    op!("a store to another word of a slot", f, Op::SlotStore(_, slot, at) => {
        *at = (*at + 8) % f.slots()[slot.index()] as i32
    }),
    // calls
    op!("the arguments of a call by name", f, Op::Call(_, with) => turn(f, with)),
    op!("the arguments of a call by address", f, Op::CallAt(_, _, with) => turn(f, &mut with[1..])),
    // where it goes on
    Fault(
        "the other way of a branch",
        Plant::Step(|_, step| {
            if let Step::End(End::Branch(_, then, other)) = step {
                std::mem::swap(then, other)
            }
        }),
    ),
    Fault(
        "a table's next way",
        Plant::Step(|_, step| {
            if let Step::End(End::Table(_, _, to)) = step {
                to.rotate_left(1)
            }
        }),
    ),
    Fault(
        "a table one longer",
        Plant::Step(|_, step| {
            if let Step::End(End::Table(_, _, to)) = step {
                to.push(to[0])
            }
        }),
    ),
    Fault(
        "the values of a jump",
        Plant::Step(|f, step| {
            if let Step::End(End::Jump(_, with)) = step {
                turn(f, with)
            }
        }),
    ),
    // variables
    Fault(
        "another variable read",
        Plant::Step(|f, step| {
            if let Step::Read(var) = step {
                *var = beside(f, *var)
            }
        }),
    ),
    Fault(
        "another variable written",
        Plant::Step(|f, step| {
            if let Step::Write(var, _) = step {
                *var = beside(f, *var)
            }
        }),
    ),
];

/// A limit that belongs to it, and one that does not.
fn strict(cc: &mut IntCC) {
    use IntCC::*;
    swap(
        cc,
        &[
            (SignedLessThan, SignedLessThanOrEqual),
            (SignedGreaterThan, SignedGreaterThanOrEqual),
            (UnsignedLessThan, UnsignedLessThanOrEqual),
            (UnsignedGreaterThan, UnsignedGreaterThanOrEqual),
        ],
    );
}

/// Without a sign where there is one, and the other way round.
fn unsigned(cc: &mut IntCC) {
    use IntCC::*;
    swap(
        cc,
        &[
            (SignedLessThan, UnsignedLessThan),
            (SignedLessThanOrEqual, UnsignedLessThanOrEqual),
            (SignedGreaterThan, UnsignedGreaterThan),
            (SignedGreaterThanOrEqual, UnsignedGreaterThanOrEqual),
        ],
    );
}

fn over(data: &mut InstructionData, from: Opcode, to: Opcode) {
    if let InstructionData::Binary { opcode, .. } = data {
        if *opcode == from {
            *opcode = to;
        }
    }
}

/// The variable of the same type before it, or the last one.
fn beside(f: &Function, var: super::Variable) -> super::Variable {
    let all = f.variables();
    let alike = |n: &usize| all[*n] == all[var.index()];
    let before = (0..var.index()).rev().find(alike);
    let n = before.or((0..all.len()).rev().find(alike));
    super::Variable(n.unwrap_or(var.index()) as u32)
}

/// Cranelift with a fault.
struct Wrong(Cranelift, &'static Fault);

impl Backend for Wrong {
    fn arch(&self) -> Arch {
        self.0.arch()
    }

    fn compile(&self, f: &Function) -> Result<Made, String> {
        match &self.1 .1 {
            Plant::Step(plant) => {
                let mut wrong = f.clone();
                for (step, _) in &mut wrong.steps {
                    plant(f, step);
                }
                self.0.compile(&wrong)
            }
            Plant::Clif(plant) => {
                let mut func = self.0.translated(f);
                let all: Vec<clif::Inst> = func
                    .layout
                    .blocks()
                    .flat_map(|block| func.layout.block_insts(block))
                    .collect();
                for inst in all {
                    plant(&mut func.dfg.insts[inst]);
                }
                self.0.finished(func)
            }
        }
    }
}

// ----- the tests ------------------------------------------------------------------

fn number(name: &str, or: u64) -> u64 {
    let given = std::env::var(name).ok();
    given.map_or(or, |n| n.parse().expect("a number"))
}

fn right() -> Cranelift {
    let here = Arch::host().expect("a machine with a loader");
    Cranelift::new(here, true).expect("a target")
}

fn does_what_the_ir_says(back_end: &dyn Backend) {
    let units = number("CIG_IR_UNITS", 400);
    let seen = hold(back_end, number("CIG_IR_FROM", 0), units).unwrap_or_else(|e| panic!("{e}"));
    println!("{seen:?}");
    assert_eq!(seen.units as u64, units);
    // It is not that nothing was looked at.
    assert!(seen.long * 50 < seen.calls, "{seen:?}");
}

#[test]
fn cranelift_does_what_the_ir_says() {
    does_what_the_ir_says(&right());
}

/// Whether the system has given this process the page with the address.
#[cfg(target_os = "linux")]
fn is_there(at: usize) -> bool {
    use std::io::Seek as _;
    let mut map = std::fs::File::open("/proc/self/pagemap").expect("the page map");
    let place = std::io::SeekFrom::Start(at as u64 / PAGE as u64 * 8);
    map.seek(place).expect("the page's place");
    let mut word = [0; 8];
    map.read_exact(&mut word).expect("the page's word");
    // Bit 63 says that it is in memory, bit 62 that it was put aside.
    u64::from_ne_bytes(word) >> 62 != 0
}

/// The least a stack has behind its end that nothing may touch.
#[cfg(target_os = "linux")]
const PAGE: usize = 4096;

/// How large a page is on this machine, as the system told the process.
#[cfg(target_os = "linux")]
fn page_size() -> usize {
    const AT_PAGESZ: usize = 6;
    let told = std::fs::read("/proc/self/auxv").expect("what the process was told");
    let words = told.as_chunks().0.iter();
    let words: Vec<usize> = words.map(|word| usize::from_ne_bytes(*word)).collect();
    let page = words
        .as_chunks()
        .0
        .iter()
        .find(|[what, _]| *what == AT_PAGESZ);
    page.expect("the page's size")[1]
}

/// A frame of several pages has each of them touched before anything lies in
/// it. A function that stepped over one could step over the page that ends the
/// stack, and write to what lies behind it.
#[test]
#[cfg(target_os = "linux")]
fn a_large_frame_touches_every_page() {
    // Where a page is larger, which ones were touched says less than this
    // asks.
    if page_size() != PAGE {
        return println!("a page has {} bytes here", page_size());
    }
    const PAGES: usize = 9;
    struct Sent(Loaded);
    // SAFETY: one thread makes it, and then another one calls it and drops
    // it. What it points to is this process's, whoever asks.
    unsafe impl Send for Sent {}
    let mut b = Builder::new(Signature {
        params: vec![I64],
        returns: vec![I64],
        keeps_registers: false,
    });
    let first = b.create_block();
    let given = b.take_params(first)[0];
    b.switch_to_block(first);
    // One word is written, the one that is furthest away.
    let slot = b.create_slot((PAGES * PAGE) as u32);
    b.ins().stack_store(given, slot, 0);
    let back = b.ins().stack_load(slot, 0);
    b.ins().return_(&[back]);
    let unit = [vec![b.finish()]];
    let own = crate::own::Own::new(Arch::host().expect("a machine with a loader"));
    let own = own.map(|own| ("own", Box::new(own) as Box<dyn Backend>));
    let all = [("cranelift", Box::new(right()) as Box<dyn Backend>)];
    for (n, (name, back_end)) in all.into_iter().chain(own).enumerate() {
        let native = Sent(loaded(&*back_end, &unit).expect("machine code"));
        let call = move || {
            let Sent(native) = { native };
            let mut memory = Box::new(Memory {
                arena: [0; WORDS],
                given: [0; 16],
                returned: [0; 2],
            });
            memory.given[0] = 0x5a5a;
            let mut context = Context::new(0, 0);
            let given = [memory.given.as_ptr() as u64];
            let here = std::ptr::from_ref(&given) as usize;
            // The code that is loaded has a frame or two before this one's.
            let pages = || (2..PAGES).map(|n| is_there(here - n * PAGE)).collect();
            let before: Vec<bool> = pages();
            let status = native.code.call(0, &mut context, &given);
            let after: Vec<bool> = pages();
            (status, memory.returned[0], before, after)
        };
        // A stack that nothing was on yet: larger than the one before it,
        // which is kept for another thread to have.
        let thread = std::thread::Builder::new().stack_size((32 * PAGE) << n);
        let ran = thread.spawn(call).expect("a thread").join();
        let (status, returned, before, after) = ran.expect("it came back");
        assert_eq!((status, returned), (Some((0, 0)), 0x5a5a), "{name}");
        assert_eq!(before, [false; PAGES - 2], "{name}: something was there");
        assert_eq!(after, [true; PAGES - 2], "{name} stepped over a page");
    }
}

/// What our own back end says in a function's place before it makes code of it
/// does what the function does.
#[test]
fn a_folded_function_does_what_it_did() {
    let units = number("CIG_IR_UNITS", 400);
    let from = number("CIG_IR_FROM", 0);
    let mut memory = Box::new(Memory {
        arena: [0; WORDS],
        given: [0; 16],
        returned: [0; 2],
    });
    for number in from..from + units {
        let unit = random::unit(number);
        let folded: Vec<Function> = unit.iter().map(crate::own::folded).collect();
        let mut random = Random::new(!number);
        for _ in 0..6 {
            fill(&mut memory, &unit[0].signature, &mut random);
            let (one, other) = (said(&unit, &memory), said(&folded, &memory));
            assert_eq!(one, other, "unit {number}");
        }
    }
}

#[test]
#[cfg(target_arch = "x86_64")]
fn our_own_does_what_the_ir_says() {
    does_what_the_ir_says(&crate::own::Own::new(Arch::X86_64).expect("this machine"));
}

/// For a person who looks for a defect: unit `CIG_IR_FROM`, its steps, and
/// what our own back end makes of each function, in a file to take apart:
/// `objdump -D -b binary -m i386:x86-64 -M intel FILE`.
#[test]
#[cfg(target_arch = "x86_64")]
#[ignore = "shows one unit"]
fn a_unit_is_shown() {
    let number = number("CIG_IR_FROM", 0);
    let own = crate::own::Own::new(Arch::X86_64).expect("this machine");
    let unit = random::unit(number);
    // The last one is what the first is called through.
    let last = wrapper(&unit[0].signature);
    for (n, f) in unit.iter().chain([&last]).enumerate() {
        println!("function {n}: {:?}, slots {:?}", f.signature, f.slots());
        for (at, (step, makes)) in f.steps().enumerate() {
            println!("{at:5}  {makes:?}  {step:?}");
        }
        let file = std::env::temp_dir().join(format!("cig-ir-{number}-{n}.bin"));
        match own.compile(f) {
            Ok(made) => std::fs::write(&file, made.code).expect("written"),
            Err(what) => println!("no code: {what}"),
        }
        println!("{}", file.display());
    }
}

/// The name of the fault, for the process of [`each_fault_is_found`].
const PLANTED: &str = "CIG_IR_FAULT";

/// How many units each has to be found in.
const ENOUGH: u64 = 600;

#[test]
fn a_fault_that_was_planted() {
    let Ok(name) = std::env::var(PLANTED) else {
        return;
    };
    let fault = FAULTS
        .iter()
        .find(|fault| fault.0 == name)
        .expect("a fault");
    let wrong = Wrong(right(), fault);
    for from in (0..ENOUGH).step_by(16) {
        // It is said before they are run: they may not come back.
        println!("UNITS {from}");
        if let Err(what) = hold(&wrong, from, 16) {
            println!("FOUND {}", what.lines().next().unwrap_or_default());
            return;
        }
    }
    println!("MISSED");
}

/// How the process with that fault ended, and how many units it began.
fn planted(name: &str) -> (&'static str, u64, bool) {
    let test = concat!(module_path!(), "::a_fault_that_was_planted");
    let test = test.split_once("::").expect("a crate and a path").1;
    let mut child = Command::new(std::env::current_exe().expect("this binary"))
        .args(["--exact", test, "--nocapture"])
        .env(PLANTED, name)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("started");
    let start = Instant::now();
    let how = loop {
        match child.try_wait().expect("waited for") {
            Some(status) if status.success() => break "it ends",
            Some(_) => break "it crashed",
            // Code that never ends is as wrong as any.
            None if start.elapsed() > Duration::from_secs(60) => {
                let _ = child.kill();
                let _ = child.wait();
                break "it does not end";
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    let mut said = String::new();
    let out = child.stdout.as_mut().expect("its output");
    out.read_to_string(&mut said).expect("read");
    let units = said.lines().filter(|line| line.starts_with("UNITS"));
    let units = units.count() as u64 * 16;
    (how, units, units > 0 && !said.contains("MISSED"))
}

#[test]
fn each_fault_is_found() {
    let next = AtomicUsize::new(0);
    let told = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(Fault(name, _)) = FAULTS.get(next.fetch_add(1, Relaxed)) {
                    told.lock().unwrap().push((*name, planted(name)));
                }
            });
        }
    });
    let told = told.into_inner().unwrap();
    let report: Vec<String> = told
        .iter()
        .map(|(name, (how, units, _))| format!("{units:5} units, {how}: {name}"))
        .collect();
    println!("{}", report.join("\n"));
    let wrong: Vec<_> = told
        .iter()
        .filter(|(name, (_, _, found))| *found == (*name == NOTHING))
        .collect();
    assert!(wrong.is_empty(), "not as it should be: {wrong:?}");
    assert_eq!(told.len(), FAULTS.len());
}
