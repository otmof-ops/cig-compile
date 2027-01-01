// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A back end held to what the IR means: random functions
//! ([`super::random`]) are run by the interpreter and as machine code, from
//! the same arguments and the same memory. What they return, what they leave
//! in memory and which functions they call with what has to be the same, and
//! on x86-64 the registers that are the caller's have to be as they were.
//!
//! Whether that sees anything is tested too. Each of [`FAULTS`] is something
//! a back end may get wrong, planted in every function, and each has to be
//! found. Wrong machine code may do anything, so it runs in a process of its
//! own.
//!
//! `CIG_IR_UNITS` says how many units the comparison takes (400), and
//! `CIG_IR_FROM` the first one's number. Where the tests run under an
//! emulator, which the system cannot start a process of by itself,
//! `CIG_IR_RUNNER` names the emulator.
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
use super::types::{F64, I32, I64, I8};
use super::{
    Builder, Callee, CheckedOp, End, FloatCC, FloatOp, Function, IntCC, IntImmOp, IntOp, Op,
    Signature, Step, Type, Value, Variable, ADDRESS, COMMON, COMMON_CONTEXT, COMMON_FRAME,
    COMMON_RECORD, COMMON_STEPS,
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
            return Err(format!("no {callee:?} here"));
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

/// What a wrapper is called through, so that a register that is not the
/// function's to change is seen when it was: each of those the convention
/// leaves to the caller has a number of its own when the wrapper is called,
/// and where one of them has another when it returns, so does the status
/// ([`CHANGED`]). The caller is this test's own code, which would not know, or
/// crash somewhere else.
///
/// The stack below has a number too, in every word of the first pages. So a
/// function that reads a word of its frame that it never wrote differs, whatever
/// ran before it.
#[cfg(target_arch = "x86_64")]
fn guard() -> Option<Made> {
    use crate::flint::x64::{Alu, Asm, Cc, Mem, Reg, Size};
    const WORDS_BELOW: i64 = 1024;
    let kept = [Reg::RBX, Reg::RBP, Reg::R12, Reg::R13, Reg::R14, Reg::R15];
    let number = |r: Reg| 0x5afe_0000_1234_5600 + i64::from(r.0);
    let mut asm = Asm::default();
    kept.iter().for_each(|r| asm.push(*r));
    asm.alu_i(Alu::Sub, Size::Q, Reg::RSP, 8);
    let (at, word) = (Reg::RAX, Reg::RCX);
    asm.mov_i(at, -8 * WORDS_BELOW);
    asm.mov_i(word, number(word));
    let again = asm.code.len();
    let to = Mem {
        base: Reg::RSP,
        index: Some((at, 0)),
        disp: 0,
    };
    asm.store(Size::Q, to, word);
    asm.alu_i(Alu::Add, Size::Q, at, 8);
    let back = again as i64 - (asm.code.len() as i64 + 2);
    asm.jcc_near(Cc::Ne, back as i8);
    kept.iter().for_each(|r| asm.mov_i(*r, number(*r)));
    let offset = asm.call(0) as u32;
    // What is left of each without its number, and of all of them together.
    for r in kept {
        asm.mov_i(Reg::RCX, number(r));
        asm.alu(Alu::Xor, Size::Q, r, Reg::RCX);
    }
    for r in &kept[1..] {
        asm.alu(Alu::Or, Size::Q, kept[0], *r);
    }
    asm.test(Size::Q, kept[0], kept[0]);
    asm.set(Cc::Ne, Reg::RCX);
    asm.widen_b(Reg::RCX, Reg::RCX);
    asm.shl(Reg::RCX, CHANGED.trailing_zeros() as u8);
    asm.alu(Alu::Or, Size::Q, Reg::RAX, Reg::RCX);
    asm.alu_i(Alu::Add, Size::Q, Reg::RSP, 8);
    kept.iter().rev().for_each(|r| asm.pop(*r));
    asm.ret();
    // It calls nothing but the wrapper behind it.
    let to = Callee::Keeper;
    Some(Made {
        code: asm.code,
        frame_bytes: 8 * (kept.len() + 2),
        calls: vec![backend::Call { offset, to }],
        stray: Vec::new(),
        faults: Vec::new(),
        second: None,
    })
}

/// Only x86-64 has one.
#[cfg(not(target_arch = "x86_64"))]
fn guard() -> Option<Made> {
    None
}

/// What the status has where a register that is the caller's was changed.
#[cfg(target_arch = "x86_64")]
const CHANGED: i32 = 0x100;

/// Units as machine code, an entry each, mapped as the runtime maps them.
struct Loaded {
    code: Code,
    _file: tempfile::NamedTempFile,
}

fn loaded(back_end: &dyn Backend, units: &[Vec<Function>]) -> Result<Loaded, String> {
    let (mut made, mut starts): (Vec<Made>, Vec<usize>) = Default::default();
    let guard = guard();
    let before = guard.iter().len();
    for unit in units {
        starts.push(made.len());
        made.extend(guard.clone());
        // A body is gone into by the system's convention here, as the runtime does it.
        for (n, f) in [&wrapper(&unit[0].signature.by_the_system())]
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
    // A unit's own functions lie behind its wrapper, and that one behind what
    // it is called through.
    let place = |piece, to| {
        let unit = starts.partition_point(|start| *start <= piece) - 1;
        let wrapper = starts[unit] + before;
        match to {
            Callee::Unit(n) => Some(wrapper + 1 + n as usize),
            Callee::Keeper => (piece == starts[unit] && before > 0).then_some(wrapper),
            Callee::Finder | Callee::Auditor => None,
        }
    };
    let arch = back_end.arch();
    let pieces = made.iter().map(|one| (&one.code[..], &one.calls[..]));
    let (code, at) = backend::join(arch, arch.code_align() as usize, pieces, place)?;
    let starts: Vec<usize> = starts.iter().map(|piece| at[*piece]).collect();
    mapped(arch, code, &starts)
}

/// Code, mapped as the runtime maps it, with an entry at each of `starts`.
fn mapped(arch: Arch, code: Vec<u8>, starts: &[usize]) -> Result<Loaded, String> {
    let entries = starts.iter().enumerate().map(|(n, start)| Entry {
        func: n as u32,
        offset: *start as u32,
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

/// A function that no back end made, and that calls none, called by itself: through the
/// guard, so it has to leave the caller's registers as they were.
pub(crate) struct Alone(Loaded);

impl Alone {
    /// `made`, which takes ints and gives one.
    pub(crate) fn new(made: Made, signature: &Signature) -> Result<Alone, String> {
        let (guard, arch) = (guard(), Arch::host().ok_or("no such machine")?);
        let wrapper = crate::flint::Flint::new(arch).compile(&wrapper(signature))?;
        let before = guard.iter().len();
        let all: Vec<Made> = guard.into_iter().chain([wrapper, made]).collect();
        let pieces = all.iter().map(|one| (&one.code[..], &one.calls[..]));
        let place = |_, to| match to {
            Callee::Keeper => Some(before),
            _ => Some(before + 1),
        };
        let (code, _) = backend::join(arch, arch.code_align() as usize, pieces, place)?;
        Ok(Alone(mapped(arch, code, &[0])?))
    }

    /// What it gives for `args`.
    pub(crate) fn gives(&self, args: &[u64]) -> u64 {
        let mut words = [0_u64; 18];
        words[..args.len()].copy_from_slice(args);
        // The wrapper writes behind the sixteen that it reads.
        let given = [words.as_mut_ptr() as u64];
        let status = self.0.code.call(0, &mut Context::new(0, 0), &given);
        assert_eq!(status.map(|(status, _)| status), Some(0));
        // SAFETY: the words are this function's, and the call is over.
        unsafe { words.as_ptr().add(16).read_volatile() }
    }
}

/// What the interpreter says one call of a unit leaves, or `None` where it
/// takes too long. The memory has the arena and the arguments in it. Of what a
/// body gives back, its own words: the rest is for another body.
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
        Ok(mut returned) => {
            returned.truncate(unit[0].signature.by_the_system().returns.len());
            Ok(Some(Left::of(returned, &world.arena, world.called)))
        }
    }
}

/// Fill the memory for one call: the same for every way to make it.
fn fill(memory: &mut Memory, signature: &Signature, random: &mut Random) {
    let at = memory.arena.as_ptr() as u64;
    for (n, word) in memory.arena.iter_mut().enumerate() {
        let on = 8 * n as i32;
        let floats = arena::FLOATS.contains(&on);
        *word = match arena::CALLED.contains(&on) {
            true => addresses()[(on - arena::CALLED.start) as usize / 8],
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
    /// How many of the calls were of a body.
    bodies: usize,
}

/// Hold `back_end` to the interpreter over `units` units from number `from`:
/// what was seen, or the first difference.
fn hold(back_end: &dyn Backend, from: u64, units: u64) -> Result<Seen, String> {
    let units = (from..from + units).map(|n| (n, random::unit(n)));
    hold_these(back_end, units)
}

/// The same of any units, each with a number to call it by.
fn hold_these(
    back_end: &dyn Backend,
    units: impl Iterator<Item = (u64, Vec<Function>)>,
) -> Result<Seen, String> {
    let mut seen = Seen::default();
    let mut memory = Box::new(Memory {
        arena: [0; WORDS],
        given: [0; 16],
        returned: [0; 2],
    });
    let mut units = units.peekable();
    while units.peek().is_some() {
        let (some, made): (Vec<u64>, Vec<Vec<Function>>) = units.by_ref().take(16).unzip();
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
                let gives = signature.by_the_system().returns.len();
                let returned = memory.returned[..gives].to_vec();
                let did = Left::of(returned, &memory.arena, CALLED.with(|c| c.borrow().clone()));
                seen.bodies += usize::from(signature.is_a_body);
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
    op!("too few for an overflow", _, Op::Checked(op, ..) => swap(op, &[(CheckedOp::Take, CheckedOp::Sub)])),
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
        ..Signature::default()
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
    let all = [
        ("cranelift", Box::new(right()) as Box<dyn Backend>),
        ("flint", Box::new(flint())),
    ];
    for (n, (name, back_end)) in all.into_iter().enumerate() {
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

/// A frame of exactly a page is touched before it is taken, as a larger one
/// is: on x86-64 Flint's `sub rsp, 4096` never stands without the
/// `test` of the page it steps onto before it. It is held on the bytes, for
/// every system: where a stack is committed a page at a time (Windows), a
/// page taken untouched is a fault at the function's first call.
#[test]
fn a_frame_of_exactly_a_page_is_touched_before_it_is_taken() {
    let own = crate::flint::Flint::new(Arch::X86_64);
    // `sub rsp, 4096`, and `test [rsp - 4096], eax`.
    const TAKEN: [u8; 7] = [0x48, 0x81, 0xEC, 0x00, 0x10, 0x00, 0x00];
    const TOUCHED: [u8; 7] = [0x85, 0x84, 0x24, 0x00, 0xF0, 0xFF, 0xFF];
    let mut met = 0;
    for bytes in (3_800..4_300u32).step_by(8) {
        let mut b = Builder::new(Signature {
            params: vec![I64],
            returns: vec![I64],
            ..Signature::default()
        });
        let first = b.create_block();
        let given = b.take_params(first)[0];
        b.switch_to_block(first);
        let slot = b.create_slot(bytes);
        b.ins().stack_store(given, slot, 0);
        let back = b.ins().stack_load(slot, 0);
        b.ins().return_(&[back]);
        let made = own.compile(&b.finish()).expect("machine code");
        for at in 0..made.code.len().saturating_sub(6) {
            if made.code[at..at + 7] == TAKEN {
                met += 1;
                assert!(
                    at >= 7 && made.code[at - 7..at] == TOUCHED,
                    "a slot of {bytes} bytes: a frame of a page is taken untouched"
                );
            }
        }
    }
    assert!(met > 0, "no slot of these gave a frame of exactly a page");
}

/// What Flint says in a function's place before it makes code of it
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
        let folded = [Arch::X86_64, Arch::Aarch64].map(|arch| {
            let folded = unit.iter().map(|f| crate::flint::folded(f, arch));
            folded.collect::<Vec<Function>>()
        });
        for f in folded.iter().flatten() {
            assert_eq!(f.check(), Ok(()), "unit {number}");
        }
        let mut random = Random::new(!number);
        for _ in 0..6 {
            fill(&mut memory, &unit[0].signature, &mut random);
            // One that takes too long says nothing. What is made of it takes
            // fewer steps, and may have enough of them.
            let one = said(&unit, &memory);
            if one != Ok(None) {
                for folded in &folded {
                    assert_eq!(one, said(folded, &memory), "unit {number}");
                }
            }
        }
    }
}

/// Functions that a back end got wrong once, or may, written by hand: what
/// makes a random one of each kind may change.
fn by_hand() -> Vec<Vec<Function>> {
    let takes = |params: usize| {
        let mut b = Builder::new(Signature {
            params: vec![I64; params],
            returns: vec![I64],
            ..Signature::default()
        });
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        (b, params)
    };
    // In a loop: what a variable held when the turn began, asked for in a
    // block that is reached by two ways. On the second one the variable was
    // written, and by a block that is not cold.
    let mut held = takes(3);
    {
        let (b, params) = (&mut held.0, &held.1);
        let vars = [b.declare_var(I64), b.declare_var(I64), b.declare_var(I64)];
        let [var, turns, sum] = vars;
        let (turn, next, cold) = (b.create_block(), b.create_block(), b.create_block());
        let (again, on, end) = (b.create_block(), b.create_block(), b.create_block());
        b.set_cold_block(cold);
        b.def_var(var, params[1]);
        b.def_var(sum, params[2]);
        let few = b.ins().iconst(I64, 9);
        b.def_var(turns, few);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let was = b.use_var(var);
        let left = b.use_var(turns);
        let c = b.ins().icmp_imm_s(IntCC::Equal, left, 7);
        b.ins().brif(c, again, next);
        b.switch_to_block(next);
        let more = b.ins().imul_imm_s(was, 3);
        let more = b.ins().iadd(more, left);
        b.def_var(var, more);
        let d = b.ins().icmp_imm_s(IntCC::SignedLessThan, more, 0);
        b.ins().brif(d, cold, on);
        b.switch_to_block(cold);
        let so_far = b.use_var(sum);
        let more = b.ins().iadd_imm_s(so_far, 100);
        b.def_var(sum, more);
        b.ins().jump(again, &[]);
        b.switch_to_block(again);
        let word = b.use_var(var);
        let so_far = b.use_var(sum);
        let more = b.ins().iadd(was, so_far);
        let more = b.ins().isub(more, word);
        b.def_var(sum, more);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let left = b.use_var(turns);
        let left = b.ins().iadd_imm_s(left, -1);
        b.def_var(turns, left);
        let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 0);
        b.ins().brif(more, turn, end);
        b.switch_to_block(end);
        let word = b.use_var(var);
        let so_far = b.use_var(sum);
        let both = b.ins().iadd(word, so_far);
        b.ins().return_(&[both]);
    }
    // The same where the way that is not cold passes a block that is itself
    // reached by two ways, and the write lies on the one of them it does not
    // come by.
    let mut twice = takes(3);
    {
        let (b, params) = (&mut twice.0, &twice.1);
        let vars = [b.declare_var(I64), b.declare_var(I64), b.declare_var(I64)];
        let [var, turns, sum] = vars;
        let (turn, next, cold) = (b.create_block(), b.create_block(), b.create_block());
        let (inner, join, end) = (b.create_block(), b.create_block(), b.create_block());
        b.set_cold_block(cold);
        b.def_var(var, params[1]);
        b.def_var(sum, params[2]);
        let few = b.ins().iconst(I64, 9);
        b.def_var(turns, few);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let left = b.use_var(turns);
        let far = b.ins().imul_imm_s(left, 1_000_003);
        let was = b.ins().iadd(far, params[1]);
        b.def_var(var, was);
        let c = b.ins().icmp_imm_s(IntCC::Equal, left, 7);
        b.ins().brif(c, join, next);
        b.switch_to_block(next);
        let d = b.ins().icmp_imm_s(IntCC::SignedLessThan, was, 0);
        b.ins().brif(d, cold, inner);
        b.switch_to_block(cold);
        let one = b.ins().iconst(I64, 1);
        b.def_var(var, one);
        b.ins().jump(inner, &[]);
        b.switch_to_block(inner);
        let so_far = b.use_var(sum);
        let word = b.use_var(var);
        let more = b.ins().isub(so_far, word);
        b.def_var(sum, more);
        b.ins().jump(join, &[]);
        b.switch_to_block(join);
        let so_far = b.use_var(sum);
        let more = b.ins().iadd(was, so_far);
        b.def_var(sum, more);
        let left = b.use_var(turns);
        let left = b.ins().iadd_imm_s(left, -1);
        b.def_var(turns, left);
        let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 0);
        b.ins().brif(more, turn, end);
        b.switch_to_block(end);
        let word = b.use_var(var);
        let so_far = b.use_var(sum);
        let both = b.ins().iadd(word, so_far);
        b.ins().return_(&[both]);
    }
    // A block that asks whether a variable is below zero lies right behind the
    // step that wrote it, and the flags of that step would say so. Who comes
    // by the other way has other flags.
    let mut flags = takes(3);
    {
        let (b, params) = (&mut flags.0, &flags.1);
        let vars = [b.declare_var(I64), b.declare_var(I64), b.declare_var(I64)];
        let [var, turns, sum] = vars;
        let (turn, cold, on) = (b.create_block(), b.create_block(), b.create_block());
        let (join, zero, last) = (b.create_block(), b.create_block(), b.create_block());
        let end = b.create_block();
        b.set_cold_block(cold);
        b.def_var(var, params[1]);
        b.def_var(sum, params[2]);
        let few = b.ins().iconst(I64, 9);
        b.def_var(turns, few);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let left = b.use_var(turns);
        let c = b.ins().icmp_imm_s(IntCC::Equal, left, 7);
        b.ins().brif(c, cold, on);
        b.switch_to_block(cold);
        let nothing = b.ins().iconst(I64, 0);
        b.def_var(var, nothing);
        let so_far = b.use_var(sum);
        let more = b.ins().iadd_imm_s(so_far, 3);
        b.def_var(sum, more);
        b.ins().jump(join, &[]);
        b.switch_to_block(on);
        let word = b.use_var(var);
        let word = b.ins().bxor_imm_s(word, -5);
        b.def_var(var, word);
        b.ins().jump(join, &[]);
        b.switch_to_block(join);
        let word = b.use_var(var);
        let c = b.ins().icmp_imm_s(IntCC::SignedLessThan, word, 0);
        b.ins().brif(c, zero, last);
        b.switch_to_block(zero);
        let so_far = b.use_var(sum);
        let more = b.ins().iadd_imm_s(so_far, 1000);
        b.def_var(sum, more);
        b.ins().jump(last, &[]);
        b.switch_to_block(last);
        let left = b.use_var(turns);
        let left = b.ins().iadd_imm_s(left, -1);
        b.def_var(turns, left);
        let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 0);
        b.ins().brif(more, turn, end);
        b.switch_to_block(end);
        let so_far = b.use_var(sum);
        b.ins().return_(&[so_far]);
    }
    // A frame with a slot of ten pages below the variables' homes: each of
    // them lies further from the stack's top than an instruction can say by
    // itself where the frame is said from there. A loop has the variables in
    // registers, and reads and writes the homes where it is entered and left.
    let mut far = takes(3);
    {
        let (b, params) = (&mut far.0, &far.1);
        const LAST: i32 = 40_000 - 8;
        let slot = b.create_slot(40_000);
        b.ins().stack_store(params[1], slot, 0);
        b.ins().stack_store(params[2], slot, LAST);
        let vars = [b.declare_var(I64), b.declare_var(I64), b.declare_var(I64)];
        let [x, y, turns] = vars;
        let (turn, end) = (b.create_block(), b.create_block());
        b.def_var(x, params[1]);
        b.def_var(y, params[2]);
        let few = b.ins().iconst(I64, 5);
        b.def_var(turns, few);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let was = b.use_var(x);
        let other = b.use_var(y);
        let more = b.ins().imul_imm_s(was, 3);
        let more = b.ins().iadd(more, other);
        b.def_var(x, more);
        let kept = b.ins().stack_load(slot, LAST);
        let mixed = b.ins().bxor_imm_s(kept, 0x5a5a);
        let mixed = b.ins().iadd(mixed, other);
        b.def_var(y, mixed);
        b.ins().stack_store(more, slot, LAST);
        let left = b.use_var(turns);
        let left = b.ins().iadd_imm_s(left, -1);
        b.def_var(turns, left);
        b.ins().brif(left, turn, end);
        b.switch_to_block(end);
        let (one, two) = (b.use_var(x), b.use_var(y));
        let first = b.ins().stack_load(slot, 0);
        let both = b.ins().iadd(one, two);
        let all = b.ins().isub(both, first);
        b.ins().return_(&[all]);
    }
    let alone = [held, twice, flags, far];
    let mut all: Vec<Vec<Function>> = alone.map(|(b, _)| vec![b.finish()]).into();

    // A way out of a table that other blocks go to as well, and that needs
    // more than there are registers for. An argument that came on the stack
    // was in one and lost it, so it goes from memory to memory there, while
    // the table's number waits: that must not be in the register it goes
    // through.
    const WAYS: i64 = 4;
    let mut caller = takes(3);
    {
        let (b, params) = (&mut caller.0, &caller.1);
        let takes: Vec<Type> = [ADDRESS].into_iter().chain([I64; MANY]).collect();
        let sig = b.import_signature(Signature::new(&takes, &[I64]));
        let func = b.import_function(Callee::Unit(1), sig);
        let sum = b.declare_var(I64);
        let nothing = b.ins().iconst(I64, 0);
        b.def_var(sum, nothing);
        // Every way of the table, and past its end.
        for way in 0..=WAYS {
            let mut with = vec![params[0], b.ins().iconst(I64, way)];
            for n in 1..MANY as i64 {
                let v = b.ins().imul_imm_s(params[1], 2 * n + 1);
                with.push(b.ins().iadd(v, params[2]));
            }
            let made = b.ins().call(func, &with);
            let so_far = b.use_var(sum);
            let so_far = b.ins().imul_imm_s(so_far, 31);
            let so_far = b.ins().iadd(so_far, made[0]);
            b.def_var(sum, so_far);
        }
        let all = b.use_var(sum);
        b.ins().return_(&[all]);
    }
    let wide: Vec<Type> = [ADDRESS].into_iter().chain([I64; MANY]).collect();
    let mut called = Builder::new(Signature::new(&wide, &[I64]));
    {
        let b = &mut called;
        let (first, join) = (b.create_block(), b.create_block());
        let ways: Vec<super::Block> = (1..WAYS).map(|_| b.create_block()).collect();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let var = b.declare_var(I64);
        b.def_var(var, params[MANY]);
        let which = b.ins().ireduce(Type::I32, params[1]);
        // Every one is in a register once, and what is made of them is asked
        // for here and behind the table.
        let mut all = b.ins().iconst(I64, 0);
        for v in &params[2..] {
            all = b.ins().iadd(all, *v);
        }
        b.ins().store(all, params[0], arena::INTS.start);
        let made: Vec<Value> = (1..WAYS + 1)
            .map(|n| {
                let v = b.ins().imul_imm_s(all, 2 * n + 1);
                b.ins()
                    .store(v, params[0], arena::INTS.start + 8 * n as i32);
                v
            })
            .collect();
        let to: Vec<super::Block> = [join].into_iter().chain(ways.iter().copied()).collect();
        b.ins().br_table(which, join, &to);
        for (n, way) in ways.iter().enumerate() {
            b.switch_to_block(*way);
            let v = b.ins().iadd_imm_s(params[MANY - 1], 1000 * (n as i64 + 1));
            b.def_var(var, v);
            b.ins().jump(join, &[]);
        }
        b.switch_to_block(join);
        let mut sum = b.use_var(var);
        for (n, v) in made.iter().chain(&params[1..]).enumerate() {
            let v = b.ins().imul_imm_s(*v, 5 * n as i64 + 1);
            sum = b.ins().iadd(sum, v);
        }
        b.ins().return_(&[sum]);
    }
    all.push(vec![caller.0.finish(), called.finish()]);

    // More arguments than there are registers for, of both kinds: the rest
    // lies on the stack, where the caller put it and the function called
    // finds it. Each goes into the result with a weight of its own, so that
    // none can stand for another.
    const MANY: usize = 11;
    let mut caller = takes(3);
    {
        let (b, params) = (&mut caller.0, &caller.1);
        let takes: Vec<Type> = [ADDRESS].into_iter().chain([I64; MANY]).collect();
        let takes = [&takes[..], &[Type::F64; MANY]].concat();
        let sig = b.import_signature(Signature::new(&takes, &[I64, I64]));
        let func = b.import_function(Callee::Unit(1), sig);
        let mut with = vec![params[0]];
        for n in 0..MANY as i64 {
            let v = b.ins().imul_imm_s(params[1], 2 * n + 1);
            with.push(b.ins().iadd(v, params[2]));
        }
        for n in 0..MANY as i64 {
            let v = b.ins().iadd_imm_s(params[2], n);
            let v = b.ins().ushr_imm_u(v, 12);
            with.push(b.ins().fcvt_from_sint(v));
        }
        let made = b.ins().call(func, &with);
        let both = b.ins().bxor_imm_s(made[1], -1);
        let both = b.ins().iadd(made[0], both);
        b.ins().return_(&[both]);
    }
    let takes: Vec<Type> = [ADDRESS].into_iter().chain([I64; MANY]).collect();
    let takes = [&takes[..], &[Type::F64; MANY]].concat();
    let mut called = Builder::new(Signature::new(&takes, &[I64, I64]));
    {
        let b = &mut called;
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        // The last ones first: they are the ones on the stack.
        let mut sum = b.ins().iconst(I64, 0);
        for (n, v) in params[1..=MANY].iter().enumerate().rev() {
            let v = b.ins().imul_imm_s(*v, 3 * n as i64 + 2);
            sum = b.ins().iadd(sum, v);
        }
        let mut floats = b.ins().f64const(0.5);
        for (n, v) in params[1 + MANY..].iter().enumerate().rev() {
            let weight = b.ins().f64const(n as f64 + 1.25);
            let v = b.ins().fmul(*v, weight);
            floats = b.ins().fadd(floats, v);
        }
        // None of them is a NaN: each came from an int.
        let floats = b.ins().bitcast(I64, floats);
        let word = b.ins().load(I64, params[0], arena::INTS.start);
        let sum = b.ins().iadd(sum, word);
        b.ins().return_(&[sum, floats]);
    }
    all.push(vec![caller.0.finish(), called.finish()]);
    // A value lies in the frame over a call, and one way out gives it back:
    // its word is free there. On the way whose code lies behind that one's it
    // is the value's home as before, and what is saved over a call there has
    // a word of its own.
    let mut called = Builder::new(Signature::new(&[ADDRESS, I64], &[I64]));
    {
        let first = called.create_block();
        let params = called.take_params(first);
        called.switch_to_block(first);
        let word = called.ins().load(I64, params[0], arena::INTS.start);
        let both = called.ins().iadd(word, params[1]);
        let both = called.ins().imul_imm_s(both, 31);
        called.ins().return_(&[both]);
    }
    let mut caller = Builder::new(Signature {
        params: vec![I64; 3],
        returns: vec![I64],
        ..Signature::default()
    });
    {
        let b = &mut caller;
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let sig = b.import_signature(Signature::new(&[ADDRESS, I64], &[I64]));
        let func = b.import_function(Callee::Unit(1), sig);
        let (out, on) = (b.create_block(), b.create_block());
        let kept = b.ins().imul_imm_s(params[1], 1_000_003);
        let one = b.ins().call(func, &[params[0], params[1]])[0];
        let c = b.ins().icmp_imm_s(IntCC::SignedLessThan, params[2], 0);
        b.ins().brif(c, out, on);
        b.switch_to_block(out);
        b.ins().return_(&[kept]);
        b.switch_to_block(on);
        let saved = b.ins().imul_imm_s(one, 7);
        let two = b.ins().call(func, &[params[0], saved])[0];
        let sum = b.ins().iadd(two, saved);
        let sum = b.ins().imul_imm_s(sum, 5);
        let sum = b.ins().iadd(sum, kept);
        b.ins().return_(&[sum]);
    }
    all.push(vec![caller.finish(), called.finish()]);
    all.extend(late_homes());
    all.extend(read_before());
    all.extend(counted());
    all.extend(placed());
    all.extend(copied());
    all.extend(written_late());
    all.extend(only_writes());
    all.extend(entered_twice());
    all.extend(only_chooses());
    all.extend(bodies());
    all.extend(given_away());
    all.extend(steps_at_the_end());
    all.extend(takes_all());
    all.extend(turned());
    all.extend(short_lives());
    all
}

/// Loops whose variables have as many registers as a loop may give them, with a choice in each turn
/// that takes all the others. Its question reads an item by its index, and a value that one of its
/// two sides has is read again behind it.
fn takes_all() -> Vec<Vec<Function>> {
    const INTS: i32 = arena::INTS.start;
    let mut all = Vec::new();
    for n in 0..8 {
        let mut b = Builder::new(Signature::new(&[ADDRESS, I64, I64], &[I64]));
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let [left, sum, at, other] = [(); 4].map(|()| b.declare_var(I64));
        let [turn, yes, no, on, end] = [(); 5].map(|()| b.create_block());
        let few = b.ins().iconst(I64, 7);
        b.def_var(left, few);
        b.def_var(sum, params[1]);
        b.def_var(at, params[2]);
        b.def_var(other, params[1]);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let (was, t) = (b.use_var(sum), b.use_var(left));
        let by = b.ins().imul_imm_s(t, 1_000_003);
        let i = b.use_var(at);
        let next = b.ins().iadd_imm_s(i, 3);
        b.def_var(at, next);
        let few = b.ins().iconst(I64, 7);
        let i = b.ins().band(i, few);
        let far = b.ins().imul_imm_s(i, 16);
        let item = b.ins().iadd(params[0], far);
        let [x, y] = [INTS, INTS + 8].map(|on| b.ins().load(I64, item, on));
        let less = b.ins().icmp(IntCC::UnsignedLessThan, x, y);
        b.ins().brif(less, yes, no);
        // One of the two ways adds the number or takes it away, and the other leaves the sum alone or
        // gives it something else.
        let changed = match n & 1 {
            0 => |b: &mut Builder, was, by| b.ins().isub(was, by),
            _ => |b: &mut Builder, was, by| b.ins().iadd(was, by),
        };
        for (side, adds) in [(yes, n & 2 != 0), (no, n & 2 == 0)] {
            b.switch_to_block(side);
            let gets = match (adds, n & 4 != 0) {
                (true, _) => changed(&mut b, was, by),
                (false, true) => t,
                (false, false) => was,
            };
            b.def_var(sum, gets);
            b.ins().jump(on, &[]);
        }
        b.switch_to_block(on);
        let so_far = b.use_var(other);
        let both = b.ins().iadd(so_far, by);
        b.def_var(other, both);
        let less = b.ins().iadd_imm_s(t, -1);
        b.def_var(left, less);
        let go = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, less, 0);
        b.ins().brif(go, turn, end);
        b.switch_to_block(end);
        let (one, two) = (b.use_var(sum), b.use_var(other));
        let gives = b.ins().imul_imm_s(one, 3);
        let gives = b.ins().iadd(gives, two);
        b.ins().return_(&[gives]);
        all.push(vec![b.finish()]);
    }
    all
}

/// The first block of a body: what it's given, and the variables that have what all bodies have in
/// common.
fn begins(b: &mut Builder) -> (Vec<Value>, [Variable; COMMON]) {
    let first = b.create_block();
    let params = b.take_params(first);
    b.switch_to_block(first);
    let common = std::array::from_fn(|n| {
        let var = b.declare_var(b.type_of(params[n]));
        b.def_var(var, params[n]);
        var
    });
    b.have_in_common(common);
    (params, common)
}

/// A body comes back with these two words.
fn comes_back(b: &mut Builder, common: [Variable; COMMON], gives: &[Value]) {
    let [steps, context] = [COMMON_STEPS, COMMON_CONTEXT].map(|n| b.use_var(common[n]));
    b.ins().hand_back(steps, context);
    b.ins().return_(gives);
}

/// A body calls another one. It gives it its own frame and record, each some way on, as cig's code
/// does; or something else in the place of one of them, or of both. And it asks for all that comes
/// back, some of it behind the next question alone, or in the turns of a loop there.
fn bodies() -> Vec<Vec<Function>> {
    const INTS: i32 = arena::INTS.start;
    let calls = |n: u32| {
        let mut b = Builder::new(Signature::of_a_body(1));
        let (params, common) = begins(&mut b);
        let left = b.declare_var(I64);
        let two = b.ins().iconst(I64, 2);
        b.def_var(left, two);
        let sig = Signature::of_a_body(1).called_further_on([0, 352, 0, 192]);
        let sig = b.import_signature(sig);
        let called = b.import_function(Callee::Unit(1), sig);
        let mut with = common.map(|var| b.use_var(var)).to_vec();
        with.push(with[COMMON_FRAME]);
        if n & 1 != 0 {
            with[COMMON_FRAME] = params[COMMON];
        }
        if n & 2 != 0 {
            with[COMMON_RECORD] = params[COMMON_STEPS];
        }
        let gave = b.ins().call(called, &with);
        b.def_var(common[COMMON_STEPS], gave[2 + COMMON_STEPS]);
        if n & 4 != 0 {
            for (at, v) in (INTS..).step_by(8).zip(&gave) {
                b.ins().store(*v, params[COMMON_CONTEXT], at);
            }
        }
        let [aside, on] = [(); 2].map(|()| b.create_block());
        let less = b.ins().icmp_imm_s(IntCC::SignedLessThan, gave[1], 0);
        b.ins().brif(less, aside, on);
        b.switch_to_block(aside);
        let more = b.ins().iadd(gave[0], params[COMMON]);
        b.ins().store(more, params[COMMON_CONTEXT], INTS + 64);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        for (at, v) in (INTS + 72..).step_by(8).zip(&gave) {
            b.ins().store(*v, params[COMMON_CONTEXT], at);
        }
        if n & 8 != 0 {
            let end = b.create_block();
            let less = b.use_var(left);
            let less = b.ins().iadd_imm_s(less, -1);
            b.def_var(left, less);
            let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, less, 0);
            b.ins().brif(more, on, end);
            b.switch_to_block(end);
        }
        comes_back(&mut b, common, &gave[..2]);
        b.finish()
    };
    // The steps that it was given are asked for as a word, where one way has called a body and has
    // others left, and the other way hasn't.
    let parts = |is_cold: bool| {
        let mut b = Builder::new(Signature::of_a_body(1));
        let (params, common) = begins(&mut b);
        let sig = b.import_signature(Signature::of_a_body(1));
        let called = b.import_function(Callee::Unit(1), sig);
        let [aside, on] = [(); 2].map(|()| b.create_block());
        if is_cold {
            b.set_cold_block(aside);
        }
        let less = b.ins().icmp_imm_s(IntCC::SignedLessThan, params[COMMON], 0);
        b.ins().brif(less, aside, on);
        let calls = |b: &mut Builder, word: Value| {
            let mut with = common.map(|var| b.use_var(var)).to_vec();
            with[COMMON_STEPS] = params[COMMON_RECORD];
            with.push(word);
            b.ins().call(called, &with)
        };
        b.switch_to_block(aside);
        calls(&mut b, params[COMMON]);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let gave = calls(&mut b, params[COMMON_STEPS]);
        b.def_var(common[COMMON_STEPS], gave[2 + COMMON_STEPS]);
        comes_back(&mut b, common, &gave[..2]);
        b.finish()
    };
    // Something else goes in the place of what it was given, which is asked for again behind the
    // call, and nothing was ever written or parted.
    let straight = |n: u32| {
        let mut b = Builder::new(Signature::of_a_body(1));
        let (params, common) = begins(&mut b);
        let sig = b.import_signature(Signature::of_a_body(1));
        let called = b.import_function(Callee::Unit(1), sig);
        let nothing = b.ins().iconst(I64, 0);
        let mut with = params[..COMMON].to_vec();
        for n in [COMMON_FRAME, COMMON_STEPS, COMMON_RECORD]
            .into_iter()
            .filter(|at| n >> at & 1 != 0)
        {
            with[n] = nothing;
        }
        with.push(params[COMMON_RECORD]);
        let gave = b.ins().call(called, &with);
        for (at, v) in (INTS..).step_by(8).zip(&params[1..]) {
            b.ins().store(*v, params[COMMON_CONTEXT], at);
        }
        comes_back(&mut b, common, &gave[..2]);
        b.finish()
    };
    let all = (0..16).map(calls).chain([true, false].map(parts));
    let all = all.chain([2, 4, 8, 14].map(straight));
    all.map(|f| vec![f, gives_the_common_back()]).collect()
}

/// A body that takes three steps, and gives the sum of its frame and its record and three times the
/// word it was given.
fn gives_the_common_back() -> Function {
    let mut b = Builder::new(Signature::of_a_body(1));
    let (params, common) = begins(&mut b);
    let less = b.ins().iadd_imm_s(params[COMMON_STEPS], -3);
    b.def_var(common[COMMON_STEPS], less);
    let sum = b.ins().iadd(params[COMMON_FRAME], params[COMMON_RECORD]);
    let more = b.ins().imul_imm_s(params[COMMON], 3);
    comes_back(&mut b, common, &[sum, more]);
    b.finish()
}

/// A loop of a body's with more variables than registers, which seldom calls another body. So what
/// they have in common has given its registers away there. One of the variables gets what comes
/// back in the place of the frame, the record or the context, and what it had is asked for again.
fn given_away() -> Vec<Vec<Function>> {
    const INTS: i32 = arena::INTS.start;
    const MANY: usize = 12;
    let calls = |own: usize, of: usize| {
        let mut b = Builder::new(Signature::of_a_body(1));
        let (params, common) = begins(&mut b);
        let sig = Signature::of_a_body(1).called_further_on([0, 64, 0, 64]);
        let sig = b.import_signature(sig);
        let called = b.import_function(Callee::Unit(1), sig);
        let left = b.declare_var(I64);
        let all: [Variable; MANY] = std::array::from_fn(|_| b.declare_var(I64));
        let few = b.ins().iconst(I64, 9);
        b.def_var(left, few);
        for (n, var) in (1..).zip(all) {
            let v = b.ins().imul_imm_s(params[COMMON], n);
            b.def_var(var, v);
        }
        let [turn, aside, on, end] = [(); 4].map(|()| b.create_block());
        b.set_cold_block(aside);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let less = b.use_var(left);
        let less = b.ins().iadd_imm_s(less, -1);
        b.def_var(left, less);
        for (n, var) in all.into_iter().enumerate() {
            let [x, y] = [var, all[(n + 1) % MANY]].map(|var| b.use_var(var));
            let sum = b.ins().iadd(x, y);
            b.def_var(var, sum);
        }
        let had = b.use_var(all[own]);
        let fifth = b.ins().icmp_imm_s(IntCC::Equal, less, 5);
        b.ins().brif(fifth, aside, on);
        b.switch_to_block(aside);
        let mut with = common.map(|var| b.use_var(var)).to_vec();
        with.push(had);
        let gave = b.ins().call(called, &with);
        b.def_var(all[own], gave[2 + of]);
        b.def_var(common[COMMON_STEPS], gave[2 + COMMON_STEPS]);
        b.ins().store(had, params[COMMON_CONTEXT], INTS);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let again = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, less, 0);
        b.ins().brif(again, turn, end);
        b.switch_to_block(end);
        for (at, var) in (INTS + 8..).step_by(8).zip(all) {
            let v = b.use_var(var);
            b.ins().store(v, params[COMMON_CONTEXT], at);
        }
        let gives = [all[0], all[1]].map(|var| b.use_var(var));
        comes_back(&mut b, common, &gives);
        b.finish()
    };
    let each = [COMMON_CONTEXT, COMMON_FRAME, COMMON_RECORD].into_iter();
    let each = each.flat_map(|of| (0..MANY).map(move |own| (own, of)));
    each.map(|(own, of)| vec![calls(own, of), gives_the_common_back()])
        .collect()
}

/// A loop of a body's whose turns end with other steps than they began with, and never ask for those.
/// So by what is read and written, another variable could have the register of the steps in the
/// first part of each turn. But a body that is seldom called there gives back its own steps in it,
/// and what was read of the other variable is used behind that. In the last one nobody takes what
/// the body gives back, and the steps from before the call are asked for at the end.
fn steps_at_the_end() -> Vec<Vec<Function>> {
    const INTS: i32 = arena::INTS.start;
    let calls = |n: u32| {
        let mut b = Builder::new(Signature::of_a_body(1));
        let (params, common) = begins(&mut b);
        let sig = b.import_signature(Signature::of_a_body(1));
        let called = b.import_function(Callee::Unit(1), sig);
        let [left, word, sum] = [(); 3].map(|()| b.declare_var(I64));
        let [turn, calls, on, end] = [(); 4].map(|()| b.create_block());
        b.set_cold_block(calls);
        let few = b.ins().iconst(I64, 5);
        b.def_var(left, few);
        b.def_var(sum, params[COMMON]);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        // These two are asked for more often than the other.
        let t = b.use_var(left);
        let so_far = b.use_var(sum);
        let more = b.ins().iadd(so_far, t);
        b.def_var(sum, more);
        let far = b.ins().imul_imm_s(t, 8);
        let at = b.ins().iadd(params[COMMON_CONTEXT], far);
        let v = b.ins().load(I64, at, INTS);
        // One of two, so that what is read of it has no other name.
        either(&mut b, v, 0, word, v, params[COMMON]);
        let x = b.use_var(word);
        let other = b.ins().load(I64, at, INTS + 8);
        let less = b.ins().icmp_imm_s(IntCC::SignedLessThan, other, 0);
        b.ins().brif(less, calls, on);
        b.switch_to_block(calls);
        // (Whoever asked for the steps would have them alive up to here.)
        let has = |at: usize| match at {
            COMMON_STEPS => b.ins().iconst(I64, 0),
            at => b.use_var(common[at]),
        };
        let mut with: Vec<Value> = (0..COMMON).map(has).collect();
        with.push(if n == 0 { x } else { t });
        let gave = b.ins().call(called, &with);
        b.ins().store(gave[1], at, INTS + 40);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let so_far = b.use_var(sum);
        let more = b.ins().imul_imm_s(so_far, 7);
        let more = b.ins().iadd(more, x);
        b.def_var(sum, more);
        either(&mut b, t, 2, common[COMMON_STEPS], t, more);
        let less = b.ins().iadd_imm_s(t, -1);
        b.def_var(left, less);
        let again = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, less, 0);
        b.ins().brif(again, turn, end);
        b.switch_to_block(end);
        let gives = b.use_var(sum);
        comes_back(&mut b, common, &[gives, gives]);
        b.finish()
    };
    let older = || {
        let mut b = Builder::new(Signature::of_a_body(1));
        let (params, common) = begins(&mut b);
        let sig = b.import_signature(Signature::of_a_body(1));
        let called = b.import_function(Callee::Unit(1), sig);
        let [left, word, sum] = [(); 3].map(|()| b.declare_var(I64));
        let [turn, calls, end] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(calls);
        let few = b.ins().iconst(I64, 5);
        b.def_var(left, few);
        b.def_var(sum, params[COMMON]);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let t = b.use_var(left);
        let far = b.ins().imul_imm_s(t, 1_000_003);
        b.def_var(common[COMMON_STEPS], far);
        either(&mut b, t, 2, word, params[COMMON], t);
        let x = b.use_var(word);
        let more = b.ins().imul_imm_s(x, 7);
        b.ins().jump(calls, &[]);
        b.switch_to_block(calls);
        let has = |at: usize| match at {
            COMMON_STEPS => b.ins().iconst(I64, 0),
            at => b.use_var(common[at]),
        };
        let mut with: Vec<Value> = (0..COMMON).map(has).collect();
        with.push(more);
        let gave = b.ins().call(called, &with);
        let so_far = b.use_var(sum);
        let more = b.ins().iadd(so_far, gave[0]);
        let more = b.ins().iadd(more, gave[1]);
        b.def_var(sum, more);
        let less = b.ins().iadd_imm_s(t, -1);
        b.def_var(left, less);
        let again = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, less, 0);
        b.ins().brif(again, turn, end);
        b.switch_to_block(end);
        let gives = b.use_var(sum);
        comes_back(&mut b, common, &[gives, gives]);
        b.finish()
    };
    let all = (0..2).map(calls).chain([older()]);
    all.map(|f| vec![f, gives_the_common_back()]).collect()
}

/// A word gets one less, or is found to be the last one: as cig counts a block's holders, and
/// nearly so. Where it's just that, x86-64 counts in memory (`flint::counts`).
fn counted() -> Vec<Vec<Function>> {
    const AT: i32 = arena::INTS.start + 24;
    let mut all = Vec::new();
    for n in 0..10 {
        let mut b = Builder::new(Signature::new(&[ADDRESS, I64, I64], &[I64]));
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let at = params[0];
        let gives = b.declare_var(I64);
        let [last, others, on] = [(); 3].map(|()| b.create_block());
        b.set_cold_block(last);
        // The word is the last one, or it isn't: nobody knows before it runs, and that it's what
        // lies there isn't known either behind a store that may be to the same place.
        let [one, more] = [1, 7].map(|n| b.ins().iconst(I64, n));
        let c = b.ins().icmp_imm_s(IntCC::SignedLessThan, params[2], 0);
        let begins = b.ins().select(c, one, more);
        b.ins().store(begins, at, AT);
        let far = b.ins().iconst(I64, 8);
        let far = b.ins().band(params[1], far);
        let other = b.ins().iadd(at, far);
        b.ins().store(params[2], other, AT + 16);
        b.def_var(gives, params[2]);
        let was = b.ins().load(I64, at, AT);
        if n == 8 {
            // What was read may be another word by now.
            b.ins().store(params[1], other, AT);
        }
        let c = b.ins().icmp_imm_s(IntCC::Equal, was, 1);
        match n {
            // Somebody else comes to where there's one less.
            1 => {
                let more = b.create_block();
                b.ins().brif(c, last, more);
                b.switch_to_block(more);
                let odd = b.ins().icmp_imm_s(IntCC::SignedLessThan, params[1], 0);
                b.ins().brif(odd, on, others);
            }
            _ => b.ins().brif(c, last, others),
        }
        b.switch_to_block(others);
        // Or what lies there, which is read in front of the store and asked for behind it.
        let there = match n {
            3 => Some(b.ins().uload32(at, AT)),
            // By an index that nobody knows to be zero.
            9 => {
                let index = b.ins().ushr_imm_u(params[1], 63);
                let far = b.ins().imul_imm_s(index, 16);
                let item = b.ins().iadd(at, far);
                Some(b.ins().load(I64, item, AT))
            }
            _ => None,
        };
        if n == 2 {
            // What it was is wanted there.
            b.def_var(gives, was);
        }
        // Two less, or one, and at the word beside it.
        let less = b.ins().iadd_imm_s(was, if n == 4 { -2 } else { -1 });
        b.ins().store(less, at, if n == 5 { AT + 8 } else { AT });
        if let Some(there) = there {
            b.ins().store(there, at, AT + 32);
        }
        if n == 6 {
            b.def_var(gives, less);
        }
        b.ins().jump(on, &[]);
        b.switch_to_block(last);
        // Who lets go of it reads it again.
        let there = b.ins().load(I64, at, AT);
        let there = b.ins().imul_imm_s(there, 1_000_003);
        b.def_var(gives, there);
        if n == 7 {
            b.ins().jump(others, &[]);
        } else {
            b.ins().jump(on, &[]);
        }
        b.switch_to_block(on);
        // (In another way than before, so that nobody takes it for what was stored.)
        let there = b.ins().uload32(at, AT);
        let left = b.ins().uload32(at, AT + 32);
        let there = b.ins().isub(there, left);
        let gives = b.use_var(gives);
        let both = b.ins().isub(there, gives);
        b.ins().return_(&[both]);
        all.push(vec![b.finish()]);
    }
    all
}

/// Items of sixteen bytes are read, a byte and a word of each, by what an index says. x86-64
/// has the index in the address where the loop writes no item (`flint::places`).
fn placed() -> Vec<Vec<Function>> {
    const AT: i32 = arena::INTS.start;
    let mut all = Vec::new();
    for n in 0..12 {
        let mut b = Builder::new(Signature::new(&[ADDRESS, I64, I64], &[I64]));
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let at = params[0];
        let [i, sum, gone] = [(); 3].map(|()| b.declare_var(I64));
        let [turn, cold, on, end] = [(); 4].map(|()| b.create_block());
        b.set_cold_block(cold);
        // From one of the first two items on, two or three of them.
        let one = b.ins().iconst(I64, 1);
        let begins = b.ins().band(params[1], one);
        b.def_var(i, begins);
        b.def_var(sum, params[2]);
        let few = b.ins().band(params[2], one);
        let few = b.ins().iadd_imm_s(few, 2);
        b.def_var(gone, few);
        b.ins().jump(turn, &[]);

        b.switch_to_block(turn);
        let index = b.use_var(i);
        let far = b.ins().imul_imm_s(index, 16);
        let item = match n {
            1 => b.ins().iadd(far, at),
            _ => b.ins().iadd(at, far),
        };
        let byte = b.ins().load(I8, item, AT);
        let byte = b.ins().uextend(I64, byte);
        match n {
            // An item is written, this one or the next: in a loop that does so none is read by
            // its index, and what is read has to be what was written either way.
            2 => b.ins().store(params[1], item, AT + 8),
            3 => b.ins().store(params[1], item, AT + 24),
            // The index is another one by the time that the word is read.
            4 => {
                let more = b.ins().iadd_imm_s(index, 1);
                b.def_var(i, more);
            }
            _ => {}
        }
        let word = b.ins().load(I64, item, AT + 8);
        let mut made = b.ins().imul_imm_s(byte, 31);
        made = match n {
            // As a float.
            5 => {
                let x = b.ins().load(F64, item, AT + 8);
                let none = b.ins().f64const(0.0);
                let c = b.ins().fcmp(FloatCC::GreaterThan, x, none);
                let c = b.ins().uextend(I64, c);
                b.ins().iadd(made, c)
            }
            6 => {
                let half = b.ins().load(I32, item, AT + 8);
                let half = b.ins().uextend(I64, half);
                b.ins().isub(made, half)
            }
            _ => b.ins().isub(made, word),
        };
        if n == 7 {
            // Where the item lies is wanted by itself, too.
            let far = b.ins().isub(item, at);
            made = b.ins().iadd(made, far);
        }
        if n == 8 {
            // An item of another list has the same index.
            let other = b.ins().iadd_imm_s(at, 32);
            let other = b.ins().iadd(other, far);
            let word = b.ins().load(I64, other, AT + 8);
            made = b.ins().iadd(made, word);
        }
        let c = b.ins().icmp_imm_s(IntCC::SignedLessThan, word, 0);
        b.ins().brif(c, cold, on);

        b.switch_to_block(cold);
        // The way that seldom runs wants the word again, and the address if it writes one.
        let there = b.ins().load(I64, item, AT + 8);
        let there = b.ins().ushr_imm_u(there, 3);
        if n == 9 {
            b.ins().store(there, item, AT + 8);
        }
        let was = b.use_var(sum);
        let more = b.ins().iadd(was, there);
        b.def_var(sum, more);
        b.ins().jump(on, &[]);

        b.switch_to_block(on);
        let was = b.use_var(sum);
        let was = b.ins().imul_imm_s(was, 5);
        let more = b.ins().iadd(was, made);
        b.def_var(sum, more);
        if n != 4 {
            let more = b.ins().iadd_imm_s(index, 1);
            b.def_var(i, more);
        }
        let left = b.use_var(gone);
        let left = b.ins().iadd_imm_s(left, -1);
        b.def_var(gone, left);
        let c = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 0);
        b.ins().brif(c, turn, end);

        b.switch_to_block(end);
        let index = b.use_var(i);
        let gives = b.use_var(sum);
        let gives = match n {
            // Behind the loop, where one is written and one isn't.
            10 | 11 => {
                let far = b.ins().imul_imm_s(index, 16);
                let item = b.ins().iadd(at, far);
                if n == 11 {
                    b.ins().store(gives, item, AT + 8);
                }
                let word = b.ins().load(I64, item, AT + 8);
                b.ins().isub(gives, word)
            }
            _ => gives,
        };
        b.ins().return_(&[gives]);
        all.push(vec![b.finish()]);
    }
    all
}

/// A word is read, something may write another one there, and what was read is used. The one
/// that uses it could read it by itself on x86-64, if nothing wrote (`flint::reads`).
fn read_before() -> Vec<Vec<Function>> {
    const AT: i32 = arena::INTS.start + 16;
    type Between<'a> = &'a dyn Fn(&mut Builder, &[Value], Value) -> Value;
    let of = |between: Between| {
        let mut b = Builder::new(Signature::new(&[ADDRESS, I64, I64], &[I64]));
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let was = b.ins().load(I64, params[0], AT);
        let gives = between(&mut b, &params, was);
        b.ins().return_(&[gives]);
        b.finish()
    };
    let mut writer = Builder::new(Signature::new(&[ADDRESS, I64], &[I64]));
    {
        let first = writer.create_block();
        let params = writer.take_params(first);
        writer.switch_to_block(first);
        writer.ins().store(params[1], params[0], AT);
        writer.ins().return_(&[params[1]]);
    }
    let writer = writer.finish();
    let calls = |b: &mut Builder, with: &[Value]| {
        let sig = b.import_signature(Signature::new(&[ADDRESS, I64], &[I64]));
        let func = b.import_function(Callee::Unit(1), sig);
        b.ins().call(func, &with[..2])[0]
    };
    let mut all = vec![
        // Nothing.
        vec![of(&|b, params, was| b.ins().isub(params[1], was))],
        // A store.
        vec![of(&|b, params, was| {
            b.ins().store(params[2], params[0], AT);
            b.ins().isub(params[1], was)
        })],
        // A function that is called.
        vec![
            of(&|b, params, was| {
                let made = calls(b, params);
                b.ins().isub(made, was)
            }),
            writer.clone(),
        ],
    ];
    // Two ways to the one that uses it, and one of them writes: each of the two is the cold
    // one once. In the last one that way writes nothing.
    for cold in 0..4 {
        all.push(vec![of(&|b, params, was| {
            let (writes, on) = (b.create_block(), b.create_block());
            if cold == 1 {
                b.set_cold_block(writes);
            }
            let c = b.ins().icmp(IntCC::SignedLessThan, params[1], params[2]);
            if cold == 2 {
                // By a block of its own.
                let other = b.create_block();
                b.set_cold_block(other);
                b.ins().brif(c, writes, other);
                b.switch_to_block(other);
                b.ins().jump(on, &[]);
            } else {
                b.ins().brif(c, writes, on);
            }
            b.switch_to_block(writes);
            if cold < 3 {
                b.ins().store(params[2], params[0], AT);
            }
            b.ins().jump(on, &[]);
            b.switch_to_block(on);
            b.ins().isub(params[1], was)
        })]);
    }
    // A cold block that wants what the way that runs has asked about: at once, behind a store
    // of its own, behind one of the way that runs, and behind a call there.
    for n in 0..4 {
        let f = of(&|b, params, was| {
            let (between, cold, on) = (b.create_block(), b.create_block(), b.create_block());
            b.set_cold_block(cold);
            let gives = b.declare_var(I64);
            let c = b.ins().icmp(IntCC::SignedLessThan, was, params[1]);
            b.def_var(gives, params[2]);
            match n {
                0 | 1 => b.ins().brif(c, cold, on),
                _ => b.ins().brif(c, between, on),
            }
            b.switch_to_block(between);
            match n {
                0 | 1 => {}
                2 => b.ins().store(params[2], params[0], AT),
                _ => drop(calls(b, params)),
            }
            let odd = b.ins().icmp_imm_s(IntCC::SignedLessThan, params[2], 0);
            b.ins().brif(odd, cold, on);
            b.switch_to_block(cold);
            if n == 1 {
                b.ins().store(params[2], params[0], AT);
            }
            let less = b.ins().imul_imm_s(was, 3);
            b.def_var(gives, less);
            b.ins().jump(on, &[]);
            b.switch_to_block(on);
            b.use_var(gives)
        });
        all.push(if n == 3 {
            vec![f, writer.clone()]
        } else {
            vec![f]
        });
    }
    // One that two questions lead to: with nothing between them, with a store there, and with
    // one on a cold way of its own.
    for n in 0..3 {
        all.push(vec![of(&|b, params, was| {
            let [next, cold, on] = [(); 3].map(|()| b.create_block());
            b.set_cold_block(cold);
            let gives = b.declare_var(I64);
            let c = b.ins().icmp(IntCC::SignedLessThan, was, params[1]);
            b.def_var(gives, params[2]);
            if n == 2 {
                let writes = b.create_block();
                b.set_cold_block(writes);
                b.ins().brif(c, writes, next);
                b.switch_to_block(writes);
                b.ins().store(params[2], params[0], AT);
                b.ins().jump(cold, &[]);
            } else {
                b.ins().brif(c, cold, next);
            }
            b.switch_to_block(next);
            if n == 1 {
                b.ins().store(params[2], params[0], AT);
            }
            let odd = b.ins().icmp_imm_s(IntCC::SignedLessThan, params[2], 0);
            b.ins().brif(odd, cold, on);
            b.switch_to_block(cold);
            let less = b.ins().imul_imm_s(was, 3);
            b.def_var(gives, less);
            b.ins().jump(on, &[]);
            b.switch_to_block(on);
            b.use_var(gives)
        })]);
    }
    // Two that one operation wants, and one that is taken from the other.
    all.push(vec![of(&|b, params, was| {
        let other = b.ins().load(I64, params[0], AT + 8);
        b.ins().isub(was, other)
    })]);
    all.push(vec![of(&|b, params, was| b.ins().isub(was, params[1]))]);
    // In a loop, where each turn writes what the next one would read.
    all.push(vec![of(&|b, params, was| {
        let (turns, sum) = (b.declare_var(I64), b.declare_var(I64));
        let (turn, end) = (b.create_block(), b.create_block());
        let few = b.ins().iconst(I64, 5);
        b.def_var(turns, few);
        b.def_var(sum, params[1]);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let so_far = b.use_var(sum);
        let more = b.ins().isub(so_far, was);
        b.def_var(sum, more);
        b.ins().store(more, params[0], AT);
        let left = b.use_var(turns);
        let left = b.ins().iadd_imm_s(left, -1);
        b.def_var(turns, left);
        let c = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 0);
        b.ins().brif(c, turn, end);
        b.switch_to_block(end);
        b.use_var(sum)
    })]);
    all
}

/// In code outside of loops: registers that are borrowed from the caller, and
/// variables whose words are in registers alone, their homes being behind
/// (`flint::emit`). Each unit is one function and the one it calls.
fn late_homes() -> Vec<Vec<Function>> {
    let mut called = Builder::new(Signature::new(&[ADDRESS, I64], &[I64]));
    {
        let first = called.create_block();
        let params = called.take_params(first);
        called.switch_to_block(first);
        let word = called.ins().load(I64, params[0], arena::INTS.start);
        let both = called.ins().iadd(word, params[1]);
        let both = called.ins().imul_imm_s(both, 31);
        called.ins().return_(&[both]);
    }
    let called = called.finish();
    let one = |body: &dyn Fn(&mut Builder, &[Value], super::Func)| {
        let mut b = Builder::new(Signature {
            params: vec![I64; 3],
            returns: vec![I64],
            ..Signature::default()
        });
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let sig = b.import_signature(Signature::new(&[ADDRESS, I64], &[I64]));
        let func = b.import_function(Callee::Unit(1), sig);
        body(&mut b, &params, func);
        vec![b.finish(), called.clone()]
    };
    // So many values that nothing knows of beforehand.
    let many = |b: &mut Builder, params: &[Value], count: i32| -> Vec<Value> {
        let each = (0..count).map(|n| {
            let v = b.ins().load(I64, params[0], arena::INTS.start + 8 * n);
            b.ins().iadd_imm_s(v, i64::from(n) + 1)
        });
        each.collect()
    };
    // All of them, each with a weight of its own.
    let sum_of = |b: &mut Builder, first: Value, values: &[Value]| -> Value {
        let mut sum = first;
        for (n, v) in values.iter().enumerate() {
            let v = b.ins().imul_imm_s(*v, 2 * n as i64 + 3);
            sum = b.ins().iadd(sum, v);
        }
        sum
    };
    let mut all = Vec::new();
    // Twelve values, each of them the argument of one call and nothing after
    // that. Some are in borrowed registers. Such a one is empty when its
    // call is made, and what is asked for behind the call may go there, but
    // not before the argument has left.
    all.push(one(&|b, params, func| {
        let values = many(b, params, 12);
        let mut sum = params[1];
        for v in &values {
            let made = b.ins().call(func, &[params[0], *v])[0];
            let more = b.ins().imul_imm_s(sum, 3);
            sum = b.ins().iadd(more, made);
        }
        b.ins().return_(&[sum]);
    }));
    // A loop is entered by a table alone, and the way out of it lies before
    // those ways' own code: it gives back what they borrow.
    all.push(one(&|b, params, func| {
        let (turn, aside, on, out) = (
            b.create_block(),
            b.create_block(),
            b.create_block(),
            b.create_block(),
        );
        b.set_cold_block(aside);
        let (turns, sum) = (b.declare_var(I64), b.declare_var(I64));
        let few = b.ins().iconst(I64, 6);
        b.def_var(turns, few);
        b.def_var(sum, params[2]);
        let which = b.ins().ireduce(I32, params[1]);
        b.ins().br_table(which, turn, &[turn, turn]);
        b.switch_to_block(turn);
        let left = b.use_var(turns);
        let left = b.ins().iadd_imm_s(left, -1);
        b.def_var(turns, left);
        let c = b.ins().icmp_imm_s(IntCC::Equal, left, 3);
        b.ins().brif(c, aside, on);
        b.switch_to_block(aside);
        let made = b.ins().call(func, &[params[0], params[1]])[0];
        add_to(b, sum, made);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        add_to(b, sum, left);
        let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 0);
        b.ins().brif(more, turn, out);
        b.switch_to_block(out);
        let all = b.use_var(sum);
        b.ins().return_(&[all]);
    }));
    // A block's end leads to two blocks that others lead to as well. The first
    // finds a variable in a register. The second asks for what eighteen others
    // held, which one of its ways has written since, so each of those comes to
    // a register of its own while there is one: to none that the first block
    // looks in.
    all.push(one(&|b, params, _| {
        let vars: Vec<super::Variable> = (0..19).map(|_| b.declare_var(I64)).collect();
        let blocks: Vec<super::Block> = (0..6).map(|_| b.create_block()).collect();
        let [cold_a, next, cold_c, on, a, c] = blocks[..] else {
            unreachable!()
        };
        b.set_cold_block(cold_a);
        b.set_cold_block(cold_c);
        for (n, var) in (0..).zip(&vars) {
            // Written on two ways, so that nobody knows what it has.
            let v = b
                .ins()
                .load(I64, params[0], arena::INTS.start + 8 * (n % 14));
            either(b, params[1], 100 + i64::from(n), *var, v, params[2]);
        }
        let held: Vec<Value> = vars[1..].iter().map(|var| b.use_var(*var)).collect();
        let q = b.ins().icmp_imm_s(IntCC::Equal, params[1], 1);
        b.ins().brif(q, cold_a, next);
        b.switch_to_block(cold_a);
        b.def_var(vars[0], params[2]);
        b.ins().jump(a, &[]);
        b.switch_to_block(next);
        let q = b.ins().icmp_imm_s(IntCC::Equal, params[2], 1);
        b.ins().brif(q, cold_c, on);
        b.switch_to_block(cold_c);
        for var in &vars[1..] {
            b.def_var(*var, params[1]);
        }
        b.ins().jump(c, &[]);
        b.switch_to_block(on);
        let now = b.use_var(vars[0]);
        b.ins().store(now, params[0], arena::INTS.start + 8 * 15);
        let q = b.ins().icmp(IntCC::SignedLessThan, params[1], params[2]);
        b.ins().brif(q, a, c);
        // The second one's code lies first, so what the first one asks for is
        // what is asked for last.
        b.switch_to_block(c);
        let mut sum = sum_of(b, params[1], &held);
        for var in &vars[1..] {
            let v = b.use_var(*var);
            sum = b.ins().isub(sum, v);
        }
        b.ins().return_(&[sum]);
        b.switch_to_block(a);
        let sum = b.use_var(vars[0]);
        let sum = b.ins().imul_imm_s(sum, 1_000_003);
        b.ins().return_(&[sum]);
    }));
    // Ways out with more and with fewer registers to give back than the one
    // that lies before them, some of them seldom gone.
    all.push(one(&|b, params, func| {
        let some = many(b, params, 6);
        let sum = sum_of(b, params[1], &some);
        let (early, on) = (b.create_block(), b.create_block());
        let c = b.ins().icmp_imm_s(IntCC::SignedLessThan, sum, 0);
        b.ins().brif(c, early, on);
        b.switch_to_block(early);
        b.ins().return_(&[sum]);
        b.switch_to_block(on);
        let more = many(b, params, 13);
        let (cold, on) = (b.create_block(), b.create_block());
        b.set_cold_block(cold);
        let c = b.ins().icmp_imm_s(IntCC::Equal, more[3], 4);
        b.ins().brif(c, cold, on);
        b.switch_to_block(cold);
        let made = b.ins().call(func, &[params[0], more[12]])[0];
        let part = sum_of(b, made, &more[..4]);
        b.ins().return_(&[part]);
        b.switch_to_block(on);
        let most = sum_of(b, sum, &more);
        let all = sum_of(b, most, &some);
        let (cold, on) = (b.create_block(), b.create_block());
        b.set_cold_block(cold);
        let c = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, all, 1 << 60);
        b.ins().brif(c, cold, on);
        b.switch_to_block(cold);
        b.ins().return_(&[most]);
        b.switch_to_block(on);
        b.ins().return_(&[all]);
    }));
    // A variable has a register of its own in the loop around, one that it
    // has together with a variable of the loop inside, and so none in there.
    // The loop inside writes it for a way out alone, and lets go of its word
    // behind that. The loop around writes it anew, to its own register, and
    // asks for it at its next turn.
    all.push(one(&|b, params, _| {
        let vars: Vec<super::Variable> = (0..5).map(|_| b.declare_var(I64)).collect();
        let [turns, left, sum, inside, both] = vars[..] else {
            unreachable!()
        };
        let blocks: Vec<super::Block> = (0..6).map(|_| b.create_block()).collect();
        let [around, turn, on, again, found, out] = blocks[..] else {
            unreachable!()
        };
        let few = b.ins().iconst(I64, 4);
        b.def_var(turns, few);
        b.def_var(sum, params[1]);
        b.def_var(both, params[2]);
        b.ins().jump(around, &[]);
        b.switch_to_block(around);
        let v = b.use_var(both);
        add_to(b, sum, v);
        let few = b.ins().iconst(I64, 3);
        b.def_var(left, few);
        let c = b.ins().icmp_imm_s(IntCC::Equal, v, 1);
        b.ins().brif(c, found, turn);
        b.switch_to_block(turn);
        let t = b.use_var(left);
        let far = b.ins().imul_imm_s(t, 1_000_003);
        either(b, t, 2, inside, far, params[1]);
        let v = b.use_var(inside);
        add_to(b, sum, v);
        let so_far = b.use_var(sum);
        let v = b.ins().imul_imm_s(so_far, 7);
        b.def_var(both, v);
        let c = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, v, 1 << 62);
        b.ins().brif(c, found, on);
        b.switch_to_block(on);
        either(b, t, 1, inside, t, params[2]);
        let v = b.use_var(inside);
        add_to(b, sum, v);
        let less = b.ins().iadd_imm_s(t, -1);
        b.def_var(left, less);
        let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, less, 0);
        b.ins().brif(more, turn, again);
        b.switch_to_block(again);
        let so_far = b.use_var(sum);
        let v = b.ins().imul_imm_s(so_far, 5);
        b.def_var(both, v);
        let less = b.use_var(turns);
        let less = b.ins().iadd_imm_s(less, -1);
        b.def_var(turns, less);
        let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, less, 0);
        b.ins().brif(more, around, out);
        b.switch_to_block(found);
        let v = b.use_var(both);
        b.ins().return_(&[v]);
        b.switch_to_block(out);
        let all = b.use_var(sum);
        b.ins().return_(&[all]);
    }));
    all
}

/// A loop inside gives a variable a word in each turn, and other variables have all the registers
/// there. Somebody else wants the one that the word is in, so it goes home. Behind that loop
/// nobody asks for the variable until it has another word, and in the loop around it shares a
/// register with one that is written meanwhile. The word is asked for behind that, so the
/// variable's place is not where it goes.
///
/// Or the other variable is written on a cold way out, which still has the registers of the loop
/// inside, and both are asked for where that comes to the loop around.
fn given_in_a_loop_inside(on_a_cold_way: bool) -> Function {
    const INTS: i32 = arena::INTS.start;
    let mut b = Builder::new(Signature::new(&[ADDRESS, I64, I64], &[I64]));
    let first = b.create_block();
    let params = b.take_params(first);
    b.switch_to_block(first);
    // Places that the loop inside reads from in each turn.
    let places = [3, 5, 7, 9, 11, 13].map(|n| {
        let var = b.declare_var(I64);
        let mask = b.ins().iconst(I64, 24);
        let on = b.ins().imul_imm_s(params[1], n);
        let on = b.ins().band(on, mask);
        let at = b.ins().iadd(params[0], on);
        b.def_var(var, at);
        var
    });
    let [given, other, left, turns, sum] = [(); 5].map(|()| b.declare_var(I64));
    b.def_var(sum, params[2]);
    b.def_var(given, params[1]);
    let nine = b.ins().iconst(I64, 9);
    b.def_var(turns, nine);
    let [around, inside, asks, gives, goes_on] = [(); 5].map(|()| b.create_block());
    let [middle, aside, behind, last, end] = [(); 5].map(|()| b.create_block());
    b.set_cold_block(middle);
    b.set_cold_block(aside);
    b.ins().jump(around, &[]);
    b.switch_to_block(around);
    let four = b.ins().iconst(I64, 4);
    b.def_var(left, four);
    let t = b.use_var(turns);
    let c = b.ins().icmp_imm_s(IntCC::Equal, t, 6);
    b.ins().brif(c, middle, inside);
    // Once the loop inside begins in its middle, and the variable has another word.
    b.switch_to_block(middle);
    b.def_var(given, params[2]);
    b.ins().jump(goes_on, &[]);
    b.switch_to_block(inside);
    let n = b.use_var(left);
    let mut all = n;
    for place in places {
        let at = b.use_var(place);
        let v = b.ins().load(I64, at, INTS);
        all = b.ins().iadd(all, v);
    }
    add_to(&mut b, sum, all);
    let read = [8, 16, 24].map(|on| b.ins().load(I64, params[0], INTS + on));
    let word = b.ins().load(I64, params[0], INTS);
    let c = b.ins().icmp_imm_s(IntCC::Equal, all, 77);
    b.ins().brif(c, aside, asks);
    b.switch_to_block(asks);
    // The write comes in front of the last question, and behind it each of these wants a register.
    let mut asked = b.ins().iadd_imm_s(n, -1);
    let (behind_it, out) = (b.create_block(), b.create_block());
    if on_a_cold_way {
        b.ins().brif(asked, behind_it, out);
        b.switch_to_block(behind_it);
        asked = b.ins().iadd_imm_s(all, -78);
    }
    let made = [0, 1, 2].map(|n| b.ins().isub(read[n], read[(n + 1) % 3]));
    for (v, w) in made.into_iter().zip(read) {
        let both = b.ins().band(v, w);
        add_to(&mut b, sum, both);
    }
    let found = b.create_block();
    b.ins()
        .brif(asked, gives, if on_a_cold_way { found } else { out });
    if on_a_cold_way {
        b.set_cold_block(found);
        b.switch_to_block(found);
        let ways = [(); 2].map(|()| b.create_block());
        let c = b.ins().icmp_imm_s(IntCC::Equal, t, 5);
        b.ins().brif(c, ways[0], ways[1]);
        for (way, v) in ways.into_iter().zip([params[1], all]) {
            b.set_cold_block(way);
            b.switch_to_block(way);
            b.def_var(other, v);
            b.ins().jump(behind, &[]);
        }
    }
    b.switch_to_block(gives);
    b.def_var(given, word);
    b.ins().jump(goes_on, &[]);
    b.switch_to_block(goes_on);
    let n = b.use_var(left);
    let n = b.ins().iadd_imm_s(n, -1);
    b.def_var(left, n);
    b.ins().jump(inside, &[]);
    // This way out asks for what the variable was given a turn before.
    b.switch_to_block(aside);
    let v = b.use_var(given);
    add_to(&mut b, sum, v);
    b.ins().jump(last, &[]);
    b.switch_to_block(out);
    let v = b.ins().isub(params[2], t);
    either(&mut b, t, 5, other, v, params[1]);
    b.ins().jump(behind, &[]);
    b.switch_to_block(behind);
    let v = b.use_var(other);
    add_to(&mut b, sum, v);
    let n = b.use_var(left);
    add_to(&mut b, sum, n);
    b.def_var(given, word);
    let next = b.create_block();
    b.ins().jump(next, &[]);
    b.switch_to_block(next);
    let v = b.use_var(given);
    let v = b.ins().imul_imm_s(v, 7);
    add_to(&mut b, sum, v);
    b.ins().jump(last, &[]);
    b.switch_to_block(last);
    let t = b.use_var(turns);
    let less = b.ins().iadd_imm_s(t, -1);
    b.def_var(turns, less);
    b.ins().brif(less, around, end);
    b.switch_to_block(end);
    let all = b.use_var(sum);
    b.ins().return_(&[all]);
    b.finish()
}

/// How many of [`by_hand`]'s units [`short_lives`] makes, the last ones.
const SHORT_LIVES: usize = 13;

/// A loop of nine turns for the functions below: `turns` counts them, `sum`
/// is what the function gives back, and `body` fills the turn from the block
/// it is handed to the block it gives back, which goes on to the next turn.
fn nine_turns(
    body: impl FnOnce(&mut Builder, &[Value], Value, super::Variable) -> super::Block,
) -> Function {
    let mut b = Builder::new(Signature {
        params: vec![I64; 3],
        returns: vec![I64],
        ..Signature::default()
    });
    let first = b.create_block();
    let params = b.take_params(first);
    b.switch_to_block(first);
    let (turns, sum) = (b.declare_var(I64), b.declare_var(I64));
    let (turn, end) = (b.create_block(), b.create_block());
    let few = b.ins().iconst(I64, 9);
    b.def_var(turns, few);
    b.def_var(sum, params[2]);
    b.ins().jump(turn, &[]);
    b.switch_to_block(turn);
    let t = b.use_var(turns);
    let last = body(&mut b, &params, t, sum);
    b.switch_to_block(last);
    let left = b.ins().iadd_imm_s(t, -1);
    b.def_var(turns, left);
    let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 0);
    b.ins().brif(more, turn, end);
    b.switch_to_block(end);
    let all = b.use_var(sum);
    b.ins().return_(&[all]);
    b.finish()
}

/// `sum` and `v` together are `sum` from here on.
fn add_to(b: &mut Builder, sum: super::Variable, v: Value) {
    let so_far = b.use_var(sum);
    let more = b.ins().iadd(so_far, v);
    b.def_var(sum, more);
}

/// A question about `about`, and a variable that the way that runs writes
/// `warm` to and the cold way `cold`: the block where the two meet, which is
/// the one being filled then.
fn either(b: &mut Builder, about: Value, is: i64, var: super::Variable, warm: Value, cold: Value) {
    let (aside, on, behind) = (b.create_block(), b.create_block(), b.create_block());
    b.set_cold_block(aside);
    let c = b.ins().icmp_imm_s(IntCC::Equal, about, is);
    b.ins().brif(c, aside, on);
    b.switch_to_block(aside);
    b.def_var(var, cold);
    b.ins().jump(behind, &[]);
    b.switch_to_block(on);
    b.def_var(var, warm);
    b.ins().jump(behind, &[]);
    b.switch_to_block(behind);
}

/// Variables that live for a few steps, in loops: what can go wrong where
/// those whose lives never meet have one register (`flint::loops`), and where
/// what a block takes is a variable's (`flint::taken`). Each unit is one
/// function, but for the one that calls.
fn short_lives() -> Vec<Vec<Function>> {
    let mut all = Vec::new();
    // Two variables, each written on a way that runs and on a cold one and
    // read once behind them, one after the other in a turn: one register.
    all.push(vec![nine_turns(|b, params, t, sum| {
        let (one, two) = (b.declare_var(I64), b.declare_var(I64));
        let far = b.ins().imul_imm_s(t, 1_000_003);
        let other = b.ins().iadd(params[1], t);
        either(b, t, 4, one, far, other);
        let a = b.use_var(one);
        add_to(b, sum, a);
        // A block of its own for the second question: a write that goes
        // before its question (`flint::early`) goes no further up than that.
        let next = b.create_block();
        b.ins().jump(next, &[]);
        b.switch_to_block(next);
        let again = b.ins().isub(params[2], t);
        either(b, t, 7, two, t, again);
        let c = b.use_var(two);
        let c = b.ins().imul_imm_s(c, 3);
        add_to(b, sum, c);
        let last = b.create_block();
        b.ins().jump(last, &[]);
        last
    })]);
    // The same where the cold way calls between the write and the read: a
    // variable that no call that runs finds asked for has a register the
    // call may use, and the call on the cold way saves it and brings it back.
    {
        let mut called = Builder::new(Signature::new(&[ADDRESS, I64], &[I64]));
        let first = called.create_block();
        let params = called.take_params(first);
        called.switch_to_block(first);
        let word = called.ins().load(I64, params[0], arena::INTS.start);
        let both = called.ins().iadd(word, params[1]);
        let both = called.ins().imul_imm_s(both, 31);
        called.ins().return_(&[both]);
        let caller = nine_turns(|b, params, t, sum| {
            let sig = b.import_signature(Signature::new(&[ADDRESS, I64], &[I64]));
            let func = b.import_function(Callee::Unit(1), sig);
            let (one, two) = (b.declare_var(I64), b.declare_var(I64));
            for (var, is) in [(one, 3), (two, 6)] {
                let far = b.ins().imul_imm_s(t, 1_000_003 + is);
                b.def_var(var, far);
                let (aside, behind) = (b.create_block(), b.create_block());
                b.set_cold_block(aside);
                let c = b.ins().icmp_imm_s(IntCC::Equal, t, is);
                b.ins().brif(c, aside, behind);
                b.switch_to_block(aside);
                let made = b.ins().call(func, &[params[0], params[1]]);
                add_to(b, sum, made[0]);
                b.ins().jump(behind, &[]);
                b.switch_to_block(behind);
                let v = b.use_var(var);
                add_to(b, sum, v);
            }
            let last = b.create_block();
            b.ins().jump(last, &[]);
            last
        });
        all.push(vec![caller, called.finish()]);
    }
    // One variable is read for the last time where the other is written, on
    // the way that runs: their lives touch and never meet, they have one
    // register, and that write is no code.
    all.push(vec![nine_turns(|b, params, t, sum| {
        let (one, two) = (b.declare_var(I64), b.declare_var(I64));
        // The first turn reads what nothing wrote: zero.
        let was = b.use_var(one);
        either(b, t, 3, two, was, params[1]);
        let now = b.use_var(two);
        add_to(b, sum, now);
        let next = b.ins().iadd(now, params[1]);
        let next = b.ins().iadd(next, t);
        b.def_var(one, next);
        let last = b.create_block();
        b.ins().jump(last, &[]);
        last
    })]);
    // What was read of a variable is given back on a way out of the loop, and
    // a cold way, whose code lies behind that one's, writes it to another
    // variable. That is its last use there, whatever the way out used it for:
    // one register, and that write is no code.
    all.push(vec![nine_turns(|b, params, t, sum| {
        let (one, two) = (b.declare_var(I64), b.declare_var(I64));
        // The first turn reads what nothing wrote: zero.
        let was = b.use_var(one);
        let (out, on) = (b.create_block(), b.create_block());
        let c = b.ins().icmp_imm_s(IntCC::Equal, t, 2);
        b.ins().brif(c, out, on);
        b.switch_to_block(out);
        b.ins().return_(&[was]);
        b.switch_to_block(on);
        let other = b.ins().iadd(params[1], t);
        either(b, t, 5, two, other, was);
        let now = b.use_var(two);
        add_to(b, sum, now);
        let next = b.ins().iadd(now, t);
        let next = b.ins().imul_imm_s(next, 1_000_003);
        b.def_var(one, next);
        let last = b.create_block();
        b.ins().jump(last, &[]);
        last
    })]);
    all.push(vec![given_in_a_loop_inside(false)]);
    all.push(vec![given_in_a_loop_inside(true)]);
    // A loop's first block takes two values, and the way back brings them the
    // other way round: each is written while the other is still to be read.
    {
        let mut b = Builder::new(Signature {
            params: vec![I64; 3],
            returns: vec![I64],
            ..Signature::default()
        });
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let (turn, end) = (b.create_block(), b.create_block());
        let x = b.append_block_param(turn, I64);
        let y = b.append_block_param(turn, I64);
        let n = b.append_block_param(turn, I64);
        let few = b.ins().iconst(I64, 9);
        b.ins().jump(turn, &[params[1], params[2], few]);
        b.switch_to_block(turn);
        let more = b.ins().iadd_imm_s(x, 1);
        let left = b.ins().iadd_imm_s(n, -1);
        let go = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 0);
        let (again, out) = (b.create_block(), b.create_block());
        b.ins().brif(go, again, out);
        b.switch_to_block(again);
        b.ins().jump(turn, &[y, more, left]);
        b.switch_to_block(out);
        b.ins().jump(end, &[]);
        b.switch_to_block(end);
        let both = b.ins().imul_imm_s(x, 1_000_003);
        let both = b.ins().iadd(both, y);
        b.ins().return_(&[both]);
        all.push(vec![b.finish()]);
    }
    // A value that a block takes on two ways is used behind another block
    // that two ways lead to, of which one is a loop's way back: nothing is
    // known there of where it was, and it is read from where it lies.
    all.push(vec![nine_turns(|b, params, t, sum| {
        let (cold, warm, takes) = (b.create_block(), b.create_block(), b.create_block());
        b.set_cold_block(cold);
        let given = b.append_block_param(takes, I64);
        let c = b.ins().icmp_imm_s(IntCC::Equal, t, 5);
        b.ins().brif(c, cold, warm);
        b.switch_to_block(cold);
        let other = b.ins().iadd(params[1], t);
        b.ins().jump(takes, &[other]);
        b.switch_to_block(warm);
        let far = b.ins().imul_imm_s(t, 1_000_003);
        b.ins().jump(takes, &[far]);
        b.switch_to_block(takes);
        // A loop inside, whose first block is reached from here and from its
        // own end.
        let (inner, behind) = (b.create_block(), b.create_block());
        let k = b.declare_var(I64);
        let three = b.ins().iconst(I64, 3);
        b.def_var(k, three);
        b.ins().jump(inner, &[]);
        b.switch_to_block(inner);
        add_to(b, sum, given);
        let left = b.use_var(k);
        let left = b.ins().iadd_imm_s(left, -1);
        b.def_var(k, left);
        b.ins().brif(left, inner, behind);
        behind
    })]);
    // A value is made in a variable's register and used again behind the
    // write, on a way where the variable itself is asked for no more and
    // another one is written. The two are not in one register: the value is
    // in the first one's place for as long as it is used.
    all.push(vec![nine_turns(|b, params, t, sum| {
        let (one, two) = (b.declare_var(I64), b.declare_var(I64));
        let far = b.ins().imul_imm_s(t, 1_000_003);
        b.def_var(one, far);
        let (reads, writes, last) = (b.create_block(), b.create_block(), b.create_block());
        let c = b.ins().icmp_imm_s(IntCC::Equal, t, 7);
        b.ins().brif(c, reads, writes);
        // This way reads the first variable, behind a cold way that wrote
        // it: so it is a variable, and what it has is not known.
        b.switch_to_block(reads);
        either(b, params[1], 1, one, far, params[2]);
        let a = b.use_var(one);
        add_to(b, sum, a);
        b.ins().jump(last, &[]);
        // And this one writes the second, and then uses the value.
        b.switch_to_block(writes);
        let other = b.ins().iadd(params[1], t);
        either(b, t, 2, two, other, params[2]);
        let c = b.use_var(two);
        add_to(b, sum, c);
        add_to(b, sum, far);
        b.ins().jump(last, &[]);
        last
    })]);
    // A variable is read at the top of the turn and written at its end, and
    // what was read is used behind the write of another one, whose own life
    // lies between the two. They are not in one register either.
    all.push(vec![nine_turns(|b, params, t, sum| {
        let (one, two) = (b.declare_var(I64), b.declare_var(I64));
        let was = b.use_var(one);
        let other = b.ins().iadd(params[1], t);
        either(b, t, 2, two, other, params[2]);
        let c = b.use_var(two);
        add_to(b, sum, c);
        add_to(b, sum, was);
        let next = b.ins().imul_imm_s(t, 1_000_003);
        b.def_var(one, next);
        let last = b.create_block();
        b.ins().jump(last, &[]);
        last
    })]);
    // The same where what was read is used behind the variable's own next
    // write: the write moves it out of the register, and until then it is
    // there, over the write of the other one.
    all.push(vec![nine_turns(|b, params, t, sum| {
        let (one, two) = (b.declare_var(I64), b.declare_var(I64));
        let was = b.use_var(one);
        let other = b.ins().iadd(params[1], t);
        either(b, t, 2, two, other, params[2]);
        let c = b.use_var(two);
        add_to(b, sum, c);
        let next = b.ins().imul_imm_s(t, 1_000_003);
        b.def_var(one, next);
        add_to(b, sum, was);
        let last = b.create_block();
        b.ins().jump(last, &[]);
        last
    })]);
    // What is narrowed of a variable's word is the same word in the same
    // place: it is used behind the write of another one, where what was read
    // is used no more.
    all.push(vec![nine_turns(|b, params, t, sum| {
        let (one, two) = (b.declare_var(I64), b.declare_var(I64));
        let was = b.use_var(one);
        let low = b.ins().ireduce(I32, was);
        let other = b.ins().iadd(params[1], t);
        either(b, t, 2, two, other, params[2]);
        let c = b.use_var(two);
        add_to(b, sum, c);
        let low = b.ins().uextend(I64, low);
        add_to(b, sum, low);
        let next = b.ins().imul_imm_s(t, 1_000_003);
        b.def_var(one, next);
        let last = b.create_block();
        b.ins().jump(last, &[]);
        last
    })]);
    // And a value in two variables' places, one after the other: narrowed of
    // the first one's word, written to the second by the next step, and used
    // again behind that write. The second one's own life ends before the
    // first is written, so only this value says that the two meet.
    all.push(vec![nine_turns(|b, params, t, sum| {
        let (one, two) = (b.declare_var(I64), b.declare_var(I32));
        // The first turn reads what nothing wrote: zero.
        let was = b.use_var(two);
        let was = b.ins().uextend(I64, was);
        add_to(b, sum, was);
        let other = b.ins().iadd(params[1], t);
        either(b, t, 2, one, other, params[2]);
        let word = b.use_var(one);
        let low = b.ins().ireduce(I32, word);
        b.def_var(two, low);
        let wide = b.ins().uextend(I64, low);
        add_to(b, sum, wide);
        let last = b.create_block();
        b.ins().jump(last, &[]);
        last
    })]);
    debug_assert_eq!(all.len(), SHORT_LIVES);
    all
}

/// A variable gets what another one holds, in a loop: as the generator has them, where the two
/// are one from there on (`flint::one`), and nearly so. In each of the others somebody still
/// asks for what one of them held when the other one, or the same, is written.
fn copied() -> Vec<Vec<Function>> {
    let mut all = Vec::new();
    // A loop has variables of its own for what the loop around has, and gives them back. It
    // changes one of the two on a cold way.
    for changes in [false, true] {
        all.push(vec![nine_turns(|b, params, t, sum| {
            let [a, c, own, other, left] = [(); 5].map(|()| b.declare_var(I64));
            let (x, y) = (b.use_var(a), b.use_var(c));
            let x = b.ins().iadd(x, params[1]);
            b.def_var(a, x);
            b.def_var(own, x);
            b.def_var(other, y);
            let two = b.ins().iconst(I64, 2);
            b.def_var(left, two);
            let (turn, cold, on, last) = (
                b.create_block(),
                b.create_block(),
                b.create_block(),
                b.create_block(),
            );
            b.set_cold_block(cold);
            b.ins().jump(turn, &[]);
            b.switch_to_block(turn);
            let (x, y) = (b.use_var(own), b.use_var(other));
            let both = b.ins().isub(x, y);
            add_to(b, sum, both);
            let odd = b.ins().icmp_imm_s(IntCC::SignedLessThan, both, 0);
            b.ins().brif(odd, cold, on);
            b.switch_to_block(cold);
            if changes {
                let more = b.ins().iadd(x, t);
                b.def_var(own, more);
            }
            b.ins().jump(on, &[]);
            b.switch_to_block(on);
            let gone = b.use_var(left);
            let gone = b.ins().iadd_imm_s(gone, -1);
            b.def_var(left, gone);
            let again = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, gone, 0);
            b.ins().brif(again, turn, last);
            b.switch_to_block(last);
            let (x, y) = (b.use_var(own), b.use_var(other));
            b.def_var(a, x);
            let y = if changes { b.ins().iadd(y, t) } else { y };
            b.def_var(c, y);
            let on = b.create_block();
            b.ins().jump(on, &[]);
            on
        })]);
    }
    for n in 0..9 {
        all.push(vec![nine_turns(|b, params, t, sum| {
            let [a, c] = [(); 2].map(|()| b.declare_var(I64));
            let on = b.create_block();
            match n {
                // The two change places.
                0 => {
                    let (x, y) = (b.use_var(a), b.use_var(c));
                    let more = b.ins().iadd(x, t);
                    b.def_var(a, y);
                    b.def_var(c, more);
                    add_to(b, sum, x);
                }
                // The first one changes, and the second one had it before.
                1 => {
                    let x = b.use_var(a);
                    b.def_var(c, x);
                    let more = b.ins().iadd(x, params[1]);
                    b.def_var(a, more);
                    let next = b.create_block();
                    b.ins().jump(next, &[]);
                    b.switch_to_block(next);
                    let y = b.use_var(c);
                    add_to(b, sum, y);
                }
                // The second one gets it on one way, and something else on the other.
                2 => {
                    let x = b.use_var(a);
                    let far = b.ins().imul_imm_s(t, 1_000_003);
                    either(b, t, 4, c, x, far);
                    let (x, y) = (b.use_var(a), b.use_var(c));
                    let both = b.ins().isub(x, y);
                    add_to(b, sum, both);
                    let more = b.ins().iadd(y, params[1]);
                    b.def_var(a, more);
                }
                // What was read is written behind a way that changed the one it was read of.
                3 => {
                    let x = b.use_var(a);
                    either(b, t, 5, a, x, params[1]);
                    b.def_var(c, x);
                    let next = b.create_block();
                    b.ins().jump(next, &[]);
                    b.switch_to_block(next);
                    let (x, y) = (b.use_var(a), b.use_var(c));
                    let both = b.ins().isub(x, y);
                    add_to(b, sum, both);
                    let more = b.ins().iadd(both, t);
                    b.def_var(a, more);
                }
                // The first one is the function's for good, and the second one always has it.
                4 => {
                    let x = b.use_var(c);
                    add_to(b, sum, x);
                    b.def_var(c, params[1]);
                }
                // Or has it but once.
                5 => {
                    let far = b.ins().imul_imm_s(t, 1_000_003);
                    either(b, t, 5, c, params[1], far);
                    let y = b.use_var(c);
                    add_to(b, sum, y);
                }
                // What is read of the second one is asked for when the first one is written.
                6 => {
                    let x = b.use_var(a);
                    b.def_var(c, x);
                    let y = b.use_var(c);
                    let more = b.ins().iadd(y, params[1]);
                    b.def_var(a, more);
                    add_to(b, sum, y);
                    let z = b.use_var(c);
                    let z = b.ins().imul_imm_s(z, 3);
                    add_to(b, sum, z);
                }
                // One value for both, and then each goes its own way.
                7 => {
                    let far = b.ins().imul_imm_s(t, 1_000_003);
                    b.def_var(a, far);
                    b.def_var(c, far);
                    either(b, t, 3, a, far, params[1]);
                    let (x, y) = (b.use_var(a), b.use_var(c));
                    let both = b.ins().isub(x, y);
                    add_to(b, sum, both);
                }
                // The way back brings the second one what the first one had a turn before.
                _ => {
                    let (x, y) = (b.use_var(a), b.use_var(c));
                    let both = b.ins().isub(x, y);
                    add_to(b, sum, both);
                    b.def_var(c, x);
                    let more = b.ins().iadd(x, params[1]);
                    b.def_var(a, more);
                }
            }
            b.ins().jump(on, &[]);
            on
        })]);
    }
    // Both are one's for a while, and the copy between them isn't idle. A question in front of
    // that has a cold way which leaves the first one as it is.
    all.push(vec![nine_turns(|b, params, t, sum| {
        let [a, c] = [(); 2].map(|()| b.declare_var(I64));
        let [cold, warm, on, last] = [(); 4].map(|()| b.create_block());
        b.set_cold_block(cold);
        let x = b.use_var(a);
        let more = b.ins().iadd_imm_s(x, 2);
        let is = b.ins().icmp(IntCC::SignedGreaterThan, more, params[1]);
        b.ins().brif(is, cold, warm);
        b.switch_to_block(cold);
        b.ins().jump(on, &[]);
        b.switch_to_block(warm);
        b.def_var(a, more);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let now = b.use_var(a);
        add_to(b, sum, now);
        let far = b.ins().imul_imm_s(t, 3);
        b.def_var(c, far);
        let which = b.declare_var(I64);
        either(b, t, 6, which, t, params[2]);
        let which = b.use_var(which);
        add_to(b, sum, which);
        let was = b.use_var(c);
        let less = b.ins().isub(now, t);
        b.def_var(a, less);
        either(b, t, 4, a, less, params[2]);
        let y = b.use_var(a);
        add_to(b, sum, y);
        b.def_var(a, was);
        b.ins().jump(last, &[]);
        last
    })]);
    // What was read in front of a loop is written in it, where the one it was read of changes
    // behind that: what is written is right in the first turn alone.
    all.push(vec![{
        let mut b = Builder::new(Signature {
            params: vec![I64; 3],
            returns: vec![I64],
            ..Signature::default()
        });
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let [a, c, sum, left] = [(); 4].map(|()| b.declare_var(I64));
        let (turn, on, end) = (b.create_block(), b.create_block(), b.create_block());
        // One of two, so that what is read of it has no other name.
        either(&mut b, params[1], 1, a, params[1], params[2]);
        b.def_var(sum, params[2]);
        let few = b.ins().iconst(I64, 5);
        b.def_var(left, few);
        let next = b.create_block();
        b.ins().jump(next, &[]);
        b.switch_to_block(next);
        let x = b.use_var(a);
        add_to(&mut b, sum, x);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        b.def_var(c, x);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
        let (w, y) = (b.use_var(a), b.use_var(c));
        let both = b.ins().isub(w, y);
        add_to(&mut b, sum, both);
        let more = b.ins().iadd(w, params[2]);
        b.def_var(a, more);
        let gone = b.use_var(left);
        let gone = b.ins().iadd_imm_s(gone, -1);
        b.def_var(left, gone);
        let again = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, gone, 0);
        b.ins().brif(again, turn, end);
        b.switch_to_block(end);
        let gives = b.use_var(sum);
        b.ins().return_(&[gives]);
        b.finish()
    }]);
    all
}

/// A loop writes a variable where its turn ends, as the generator does, and what it writes was
/// made blocks before: behind it, if nobody asks for what the variable had (`flint::early`).
fn written_late() -> Vec<Vec<Function>> {
    let mut all = Vec::new();
    for n in 0..10 {
        all.push(vec![nine_turns(|b, params, t, sum| {
            let [a, c] = [(); 2].map(|()| b.declare_var(I64));
            let (was, other) = (b.use_var(a), b.use_var(c));
            // What the two are to get.
            let (more, over) = b.ins().sadd_overflow(was, params[1]);
            let twice = b.ins().imul_imm_s(other, 3);
            let [cold, second, aside, on, last] = [(); 5].map(|()| b.create_block());
            b.set_cold_block(cold);
            b.set_cold_block(aside);
            // The question right behind it, and one that others ask as well.
            b.ins().brif(over, cold, second);
            b.switch_to_block(second);
            if n == 1 {
                // On the way.
                add_to(b, sum, was);
            }
            let made = b.ins().isub(twice, t);
            let odd = b.ins().icmp_imm_s(IntCC::Equal, t, 5);
            match n {
                // The second question's other answer leads to where the first one's does.
                2 | 3 => b.ins().brif(odd, cold, on),
                _ => b.ins().brif(odd, aside, on),
            }
            b.switch_to_block(cold);
            // The way aside asks for the old one, or for the new one, or for neither.
            let gives = match n {
                0 | 2 => was,
                3 => t,
                _ => b.use_var(a),
            };
            let gives = b.ins().imul_imm_s(gives, 7);
            add_to(b, sum, gives);
            match n {
                // It leaves, or it comes back.
                4 | 5 => {
                    let far = b.ins().iadd(gives, t);
                    b.def_var(a, far);
                    b.def_var(c, far);
                    b.ins().jump(last, &[]);
                }
                _ => {
                    let so_far = b.use_var(sum);
                    b.ins().return_(&[so_far]);
                }
            }
            if n != 2 && n != 3 {
                b.switch_to_block(aside);
                let gives = match n {
                    6 => was,
                    7 => other,
                    8 => b.use_var(c),
                    _ => t,
                };
                add_to(b, sum, gives);
                b.ins().jump(on, &[]);
            }
            b.switch_to_block(on);
            if n == 9 {
                // Behind the write.
                add_to(b, sum, other);
            }
            b.def_var(a, more);
            b.def_var(c, made);
            b.ins().jump(last, &[]);
            b.switch_to_block(last);
            let (x, y) = (b.use_var(a), b.use_var(c));
            let both = b.ins().isub(x, y);
            add_to(b, sum, both);
            let on = b.create_block();
            b.ins().jump(on, &[]);
            on
        })]);
    }
    all
}

/// A loop asks in its first block whether there is another turn, and `flint::turns` has it ask at
/// the end of a turn. Somebody else asks for what that block makes, in a way of his own in each of
/// these, or the block is one that has to stay where it is.
fn turned() -> Vec<Vec<Function>> {
    let mut all = Vec::new();
    for n in 0..12 {
        let mut b = Builder::new(Signature {
            params: vec![I64; 3],
            returns: vec![I64],
            ..Signature::default()
        });
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let [left, sum, other] = [(); 3].map(|()| b.declare_var(I64));
        let [turn, body, next, out, behind, cold] = [(); 6].map(|()| b.create_block());
        b.set_cold_block(cold);
        // No turn at all in the second one.
        let few = b.ins().iconst(I64, if n == 1 { 0 } else { 7 });
        b.def_var(left, few);
        b.def_var(sum, params[2]);
        b.def_var(other, params[1]);
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let was = b.use_var(left);
        let mut made = match n {
            2 | 3 | 8 => b.ins().imul_imm_s(was, 1_000_003),
            _ => was,
        };
        match n {
            // It writes what it read, and is asked for the older one.
            4 => {
                let less = b.ins().iadd_imm_s(was, -1);
                b.def_var(left, less);
            }
            // It does the whole turn.
            9 => {
                add_to(&mut b, sum, was);
                let less = b.ins().iadd_imm_s(was, -1);
                b.def_var(left, less);
            }
            // It does a lot.
            10 => {
                for k in 0..9 {
                    made = b.ins().iadd(made, params[1]);
                    made = b.ins().imul_imm_s(made, 3 + k);
                }
            }
            _ => {}
        }
        match n {
            // The other answer goes on.
            6 => {
                let done = b.ins().icmp_imm_s(IntCC::SignedLessThanOrEqual, was, 0);
                b.ins().brif(done, out, body);
            }
            // It hardly ever ends.
            5 => {
                let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, was, 0);
                b.ins().brif(more, body, cold);
            }
            _ => {
                let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, was, 0);
                b.ins().brif(more, body, out);
            }
        }
        b.switch_to_block(body);
        if n != 4 && n != 9 {
            let less = b.ins().iadd_imm_s(was, -1);
            b.def_var(left, less);
        }
        match n {
            // What was read is asked for behind the write.
            0 | 4 => add_to(&mut b, sum, was),
            2 | 10 => add_to(&mut b, sum, made),
            _ => {}
        }
        let odd = b.ins().icmp_imm_s(IntCC::Equal, was, 3);
        match n {
            // Two ways back.
            7 => {
                b.ins().brif(odd, behind, next);
                b.switch_to_block(behind);
                add_to(&mut b, sum, was);
                b.ins().jump(turn, &[]);
            }
            // It is left in the middle as well.
            8 => b.ins().brif(odd, behind, next),
            // A loop inside, which asks for what this one's first block has.
            11 => {
                let [inner, inside] = [(); 2].map(|()| b.create_block());
                let two = b.ins().iconst(I64, 2);
                b.def_var(other, two);
                b.ins().jump(inner, &[]);
                b.switch_to_block(inner);
                let k = b.use_var(other);
                let both = b.ins().iadd(k, was);
                let more = b.ins().icmp(IntCC::SignedGreaterThan, both, was);
                b.ins().brif(more, inside, next);
                b.switch_to_block(inside);
                add_to(&mut b, sum, both);
                let less = b.ins().iadd_imm_s(k, -1);
                b.def_var(other, less);
                b.ins().jump(inner, &[]);
            }
            9 => b.ins().jump(turn, &[]),
            _ => b.ins().jump(next, &[]),
        }
        if n != 9 {
            b.switch_to_block(next);
            // Asked for behind another block.
            if n == 3 {
                add_to(&mut b, sum, made);
            }
            let so_far = b.use_var(sum);
            let more = b.ins().imul_imm_s(so_far, 31);
            b.def_var(sum, more);
            b.ins().jump(turn, &[]);
        }
        let gives_back = |b: &mut Builder, v: Value| {
            add_to(b, sum, v);
            let all = b.use_var(sum);
            b.ins().return_(&[all]);
        };
        match n {
            5 => {
                b.switch_to_block(cold);
                gives_back(&mut b, was);
            }
            8 => {
                b.switch_to_block(out);
                b.ins().jump(behind, &[]);
                b.switch_to_block(behind);
                gives_back(&mut b, made);
            }
            _ => {
                b.switch_to_block(out);
                let far = b.ins().imul_imm_s(made, 7);
                gives_back(&mut b, far);
            }
        }
        all.push(vec![b.finish()]);
    }
    all
}

/// A way that does nothing but write goes on where another one does that writes something else:
/// it writes in front of the question then (`flint::early`). Not where the other way, or the
/// question, asks for what the variable had.
fn only_writes() -> Vec<Vec<Function>> {
    let mut all = Vec::new();
    for n in 0..8 {
        all.push(vec![nine_turns(|b, params, t, sum| {
            let [a, c] = [(); 2].map(|()| b.declare_var(I64));
            let was = b.use_var(a);
            add_to(b, sum, was);
            let [writes, other, on] = [(); 3].map(|()| b.create_block());
            let far = b.ins().imul_imm_s(t, 1_000_003);
            // The question asks for what the variable had, or not.
            let is = match n {
                1 => b.ins().icmp_imm_s(IntCC::SignedLessThan, was, 5),
                _ => b.ins().icmp_imm_s(IntCC::SignedLessThan, t, 5),
            };
            b.ins().brif(is, writes, other);
            b.switch_to_block(writes);
            match n {
                // Two of them, the second one gets what the first one had.
                2 => {
                    b.def_var(c, was);
                    b.def_var(a, params[1]);
                }
                // It has more to do.
                3 => {
                    b.def_var(a, far);
                    add_to(b, sum, t);
                }
                _ => {
                    let two = b.ins().iconst(I64, 2);
                    b.def_var(a, two);
                }
            }
            b.ins().jump(on, &[]);
            b.switch_to_block(other);
            match n {
                // It asks for what the variable had, by its name or by the value's.
                4 => {
                    let had = b.use_var(a);
                    let more = b.ins().iadd(had, far);
                    b.def_var(a, more);
                }
                5 => {
                    let more = b.ins().iadd(was, far);
                    b.def_var(a, more);
                }
                // It leaves the variable as it is.
                6 => add_to(b, sum, far),
                // It leaves.
                7 => {
                    let so_far = b.use_var(sum);
                    b.ins().return_(&[so_far]);
                }
                _ => {
                    b.def_var(a, far);
                    let less = b.ins().iadd_imm_s(far, -1);
                    b.def_var(c, less);
                }
            }
            if n != 7 {
                b.ins().jump(on, &[]);
            }
            b.switch_to_block(on);
            let (x, y) = (b.use_var(a), b.use_var(c));
            let both = b.ins().isub(x, y);
            add_to(b, sum, both);
            let last = b.create_block();
            b.ins().jump(last, &[]);
            last
        })]);
    }
    all
}

/// A circle that is entered in two places, as that of a body is which the runtime comes back into:
/// no block of it lies on every way there, so it's no loop to whoever looks for one
/// (`flint::ways`). A turn writes a variable behind a block that asks what it has, or that writes
/// there what it had in front of the circle.
fn entered_twice() -> Vec<Vec<Function>> {
    let mut all = Vec::new();
    for n in 0..3 {
        let mut b = Builder::new(Signature {
            params: vec![I64; 3],
            returns: vec![I64],
            ..Signature::default()
        });
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let [a, c, sum, left, which] = [(); 5].map(|()| b.declare_var(I64));
        let [one, asks, writes, other, end] = [(); 5].map(|()| b.create_block());
        // One of two, so that what is read of it has no other name.
        either(&mut b, params[1], 1, a, params[1], params[2]);
        let few = b.ins().iconst(I64, 6);
        b.def_var(left, few);
        b.def_var(sum, params[2]);
        let was = b.use_var(a);
        if n == 1 {
            b.def_var(c, params[1]);
        }
        let odd = b.ins().icmp_imm_s(IntCC::SignedLessThan, params[2], 5);
        b.ins().brif(odd, one, other);
        b.switch_to_block(one);
        let t = b.use_var(left);
        add_to(&mut b, sum, t);
        b.ins().jump(asks, &[]);
        b.switch_to_block(asks);
        match n {
            // What the first one had, the second one gets; or what it was given before.
            0 => b.def_var(c, was),
            1 => b.def_var(c, params[1]),
            _ => {
                b.def_var(c, t);
            }
        }
        // Ways that meet, so that nobody knows by its name what is read behind them.
        either(&mut b, t, 3, which, t, params[1]);
        let which = b.use_var(which);
        add_to(&mut b, sum, which);
        let (x, y) = (b.use_var(a), b.use_var(c));
        let both = b.ins().isub(x, y);
        add_to(&mut b, sum, both);
        b.ins().jump(writes, &[]);
        b.switch_to_block(writes);
        let more = b.ins().iadd(x, params[1]);
        b.def_var(a, more);
        if n != 0 {
            let far = b.ins().imul_imm_s(both, 1_000_003);
            b.def_var(c, far);
        }
        b.ins().jump(other, &[]);
        b.switch_to_block(other);
        let so_far = b.use_var(sum);
        let y = b.use_var(c);
        let more = b.ins().iadd(so_far, y);
        b.def_var(sum, more);
        let less = b.use_var(left);
        let less = b.ins().iadd_imm_s(less, -1);
        b.def_var(left, less);
        let go = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, less, 0);
        b.ins().brif(go, one, end);
        b.switch_to_block(end);
        let gives = b.use_var(sum);
        b.ins().return_(&[gives]);
        all.push(vec![b.finish()]);
    }
    all
}

/// Two words of memory are compared in each turn of a loop, and the answer says what some variables
/// get (`flint::chosen`). In some of these it has to stay a jump, or could be told from one.
fn only_chooses() -> Vec<Vec<Function>> {
    const INTS: i32 = arena::INTS.start;
    let mut all = Vec::new();
    for n in 0..46 {
        let mut b = Builder::new(Signature::new(&[ADDRESS, I64, I64], &[I64]));
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let [left, sum, a, c, fuel] = [(); 5].map(|()| b.declare_var(I64));
        let narrow = b.declare_var(I32);
        let [turn, yes, no, on, end, cold] = [(); 6].map(|()| b.create_block());
        b.set_cold_block(cold);
        let few = b.ins().iconst(I64, 7);
        b.def_var(left, few);
        b.def_var(sum, params[2]);
        b.def_var(a, params[1]);
        b.def_var(c, params[2]);
        let all_bits = b.ins().iconst(I32, -1);
        b.def_var(narrow, all_bits);
        // It lasts for three times the way that takes some of it.
        let some = b.ins().iconst(I64, if n == 37 { 12 } else { 3 });
        b.def_var(fuel, some);
        // Two words that are read once, where the loop begins to count, and it may begin further
        // on.
        let [aside, begins] = [(); 2].map(|()| b.create_block());
        let less = b.ins().icmp_imm_s(IntCC::SignedLessThan, params[1], 0);
        b.ins().brif(less, aside, begins);
        b.switch_to_block(aside);
        let few = b.ins().iconst(I64, 6);
        b.def_var(left, few);
        b.ins().jump(begins, &[]);
        b.switch_to_block(begins);
        let early = b.use_var(left);
        let early = b.ins().imul_imm_s(early, 8);
        let early = b.ins().iadd(params[0], early);
        let early = [INTS, INTS + 8].map(|on| b.ins().load(I64, early, on));
        b.ins().jump(turn, &[]);
        b.switch_to_block(turn);
        let t = b.use_var(left);
        let far = b.ins().imul_imm_s(t, 8);
        let at = b.ins().iadd(params[0], far);
        let x = match n {
            // At a place that the loop remembers, or one that it works out anew.
            24..=27 | 30 => {
                let had = b.use_var(if n > 25 { c } else { a });
                let few = b.ins().iconst(I64, 7);
                let had = b.ins().band(had, few);
                let far = b.ins().imul_imm_s(had, 8);
                let at = b.ins().iadd(params[0], far);
                b.ins().load(I64, at, INTS)
            }
            _ => b.ins().load(I64, at, INTS),
        };
        let y = b.ins().load(I64, at, INTS + 8);
        let (x, y) = match n {
            29 => (early[0], early[1]),
            _ => (x, y),
        };
        if n == 28 {
            // Somebody else comes to where the two meet, and the same is asked there again.
            let [aside, asks] = [(); 2].map(|()| b.create_block());
            b.set_cold_block(aside);
            let third = b.ins().icmp_imm_s(IntCC::Equal, t, 3);
            b.ins().brif(third, aside, asks);
            b.switch_to_block(aside);
            let more = b.ins().iadd_imm_s(t, 1000);
            b.def_var(c, more);
            b.ins().jump(on, &[]);
            b.switch_to_block(asks);
        }
        // What a turn has read already, or worked out: that's what the variables have where it's
        // asked, but for one that was written since.
        let was = b.use_var(a);
        if n == 45 {
            // On one of two ways alone.
            let [aside, asks] = [(); 2].map(|()| b.create_block());
            let third = b.ins().icmp_imm_s(IntCC::Equal, t, 3);
            b.ins().brif(third, aside, asks);
            b.switch_to_block(aside);
            let more = b.ins().iadd_imm_s(t, 1000);
            b.def_var(a, more);
            b.ins().jump(asks, &[]);
            b.switch_to_block(asks);
        }
        let mut steps = b.use_var(fuel);
        if n == 37 {
            let (less, none) = b.ins().take_away(steps, 1);
            let on_ = b.create_block();
            b.ins().brif(none, cold, on_);
            b.switch_to_block(on_);
            b.def_var(fuel, less);
            steps = less;
        }
        if n == 38 {
            let more = b.ins().iadd_imm_s(t, 100);
            b.def_var(a, more);
        }
        let is = match n {
            // Whether they are equal, whether one is less than a constant or than what is known
            // from the turns before, whether one is less than a number that no memory had, and
            // the order of two floats.
            1 => b.ins().icmp(IntCC::Equal, x, y),
            2 => b.ins().icmp_imm_s(IntCC::SignedLessThan, x, 5),
            3 => {
                let most = b.use_var(a);
                b.ins().icmp(IntCC::SignedLessThan, x, most)
            }
            4 => b.ins().icmp(IntCC::SignedLessThan, x, params[2]),
            5 => {
                let x = b.ins().load(Type::F64, at, arena::FLOATS.start - 8);
                let y = b.ins().load(Type::F64, at, arena::FLOATS.start);
                b.ins().fcmp(FloatCC::LessThan, x, y)
            }
            // A byte that is zero, or not.
            6 => {
                let byte = b.ins().load(Type::I8, at, INTS);
                b.ins().icmp_imm_s(IntCC::Equal, byte, 0)
            }
            7 => b.ins().icmp(IntCC::UnsignedLessThan, x, y),
            _ => b.ins().icmp(IntCC::SignedLessThan, x, y),
        };
        match n {
            8 | 31 | 32 | 34 | 36..=40 | 45 => b.ins().brif(is, yes, on),
            33 => b.ins().brif(is, on, yes),
            _ => b.ins().brif(is, yes, no),
        }
        b.switch_to_block(yes);
        match n {
            // One is counted, and it takes a step. The other way leaves all as it is; or this is
            // the way that yes leads to.
            31 | 33 => {
                let had = b.use_var(fuel);
                let (less, none) = b.ins().take_away(had, 1);
                let on_ = b.create_block();
                b.ins().brif(none, cold, on_);
                b.switch_to_block(on_);
                b.def_var(fuel, less);
                let was = b.use_var(a);
                let one = b.ins().iconst(I64, 1);
                let (more, over) = b.ins().sadd_overflow(was, one);
                let on_ = b.create_block();
                b.ins().brif(over, cold, on_);
                b.switch_to_block(on_);
                b.def_var(a, more);
            }
            // More than one, and what the memory has. What the sum is goes on.
            32 => {
                let had = b.use_var(fuel);
                let (less, none) = b.ins().take_away(had, 2);
                let on_ = b.create_block();
                b.ins().brif(none, cold, on_);
                b.switch_to_block(on_);
                b.def_var(fuel, less);
                let was = b.use_var(a);
                let more = b.ins().isub(was, y);
                b.def_var(a, more);
                b.def_var(c, more);
            }
            // To what was read in front of the question.
            36 | 37 => {
                let (less, none) = b.ins().take_away(steps, 1);
                let on_ = b.create_block();
                b.ins().brif(none, cold, on_);
                b.switch_to_block(on_);
                b.def_var(fuel, less);
                let one = b.ins().iconst(I64, 1);
                let more = match n {
                    36 => b.ins().iadd(one, was),
                    _ => b.ins().iadd(was, one),
                };
                b.def_var(a, more);
            }
            // To what the variable had before something else was written there.
            38 | 45 => {
                let more = b.ins().iadd_imm_s(was, 1);
                b.def_var(a, more);
            }
            // To an int of 32 bits, which is one of 32 bits behind that as well.
            39 => {
                let had = b.use_var(narrow);
                let more = b.ins().iadd_imm_s(had, 1);
                b.def_var(narrow, more);
            }
            // Both get the sum of both.
            40 => {
                let [x, y] = [a, c].map(|var| b.use_var(var));
                let more = b.ins().iadd(x, y);
                b.def_var(a, more);
                b.def_var(c, more);
            }
            // What a variable of another name had, and one more: read on either way, or in front of
            // the question; or what the two have there isn't the same.
            41..=43 => {
                let had = if n == 41 { b.use_var(a) } else { was };
                let more = b.ins().iadd_imm_s(had, 1);
                b.def_var(c, more);
            }
            // Either way counts something of its own.
            44 => {
                let had = b.use_var(a);
                let more = b.ins().iadd_imm_s(had, 1);
                b.def_var(a, more);
            }
            // The same is added twice, and then to what is no longer that.
            34 => {
                let was = b.use_var(a);
                let more = b.ins().iadd_imm_s(was, 9);
                b.def_var(a, more);
                let was = b.use_var(c);
                let more = b.ins().iadd_imm_s(was, 9);
                b.def_var(c, more);
                let was = b.use_var(c);
                let more = b.ins().iadd_imm_s(was, -1);
                b.def_var(c, more);
            }
            // They change places.
            9 => {
                let (was, had) = (b.use_var(a), b.use_var(c));
                b.def_var(a, had);
                b.def_var(c, was);
            }
            // It asks for a step, and there may be none.
            10 | 11 => {
                let had = b.use_var(fuel);
                let less = b.ins().iadd_imm_s(had, -1);
                let on_ = b.create_block();
                let none = b.ins().icmp_imm_s(IntCC::SignedLessThan, less, 0);
                b.ins().brif(none, cold, on_);
                b.switch_to_block(on_);
                b.def_var(fuel, less);
                let was = b.use_var(a);
                if n == 11 {
                    // And a sum may run over, too.
                    let more = b.ins().imul_imm_s(x, 1 << 40);
                    let (more, over) = b.ins().sadd_overflow(was, more);
                    let on_ = b.create_block();
                    b.ins().brif(over, cold, on_);
                    b.switch_to_block(on_);
                    b.def_var(a, more);
                } else {
                    b.def_var(a, x);
                }
            }
            // It reads, which it may only do where it is.
            12 => {
                let word = b.ins().load(I64, at, INTS + 16);
                b.def_var(a, word);
            }
            // It writes to memory.
            13 => {
                b.ins().store(y, at, INTS);
                b.def_var(a, x);
            }
            // It leaves.
            14 => {
                let so_far = b.use_var(sum);
                b.ins().return_(&[so_far]);
            }
            // Its own variable is written and read again.
            15 => {
                b.def_var(a, y);
                let had = b.use_var(a);
                let more = b.ins().iadd(had, x);
                b.def_var(c, more);
            }
            // It makes a good deal.
            16 => {
                let mut made = x;
                for k in 0..8 {
                    made = b.ins().imul_imm_s(made, 3 + k);
                    made = b.ins().bxor_imm_s(made, 5);
                }
                b.def_var(a, made);
            }
            // It has a question whose seldom answer comes back further on, and what was written
            // before that is read behind it.
            20 => {
                let [aside, on_] = [(); 2].map(|()| b.create_block());
                b.set_cold_block(aside);
                b.def_var(a, x);
                let third = b.ins().icmp_imm_s(IntCC::Equal, t, 3);
                b.ins().brif(third, aside, on_);
                b.switch_to_block(aside);
                b.def_var(a, y);
                b.ins().jump(on_, &[]);
                b.switch_to_block(on_);
                let had = b.use_var(a);
                let more = b.ins().iadd_imm_s(had, 7);
                b.def_var(c, more);
            }
            // The two meet in front of a block that they share.
            21 => b.def_var(a, x),
            // It goes round by itself.
            22 => {
                let round = b.create_block();
                b.def_var(a, x);
                b.ins().jump(round, &[]);
                b.switch_to_block(round);
                let had = b.use_var(a);
                let less = b.ins().ushr_imm_u(had, 9);
                b.def_var(a, less);
                let more = b.ins().icmp_imm_s(IntCC::NotEqual, less, 0);
                let on_ = b.create_block();
                b.ins().brif(more, round, on_);
                b.switch_to_block(on_);
            }
            // Six variables, of which the loop asks for three.
            23 => {
                for k in 0..3 {
                    let nobody = b.declare_var(I64);
                    let v = b.ins().iadd_imm_s(x, k);
                    b.def_var(nobody, v);
                }
                b.def_var(a, y);
                b.def_var(c, x);
                b.def_var(fuel, t);
            }
            24 => b.def_var(a, t),
            // The place itself is remembered, and the other way works the same one out once more;
            // or that one works out another.
            26 | 27 | 30 => {
                b.def_var(a, t);
                b.def_var(c, t);
            }
            // The other way has the same for one of them.
            17 => {
                b.def_var(a, y);
                b.def_var(c, x);
            }
            _ => {
                let more = b.ins().iadd_imm_s(t, 100);
                b.def_var(a, more);
                b.def_var(c, x);
            }
        }
        let shared = b.create_block();
        let on_ = if n == 21 { shared } else { on };
        if n != 14 {
            b.ins().jump(on_, &[]);
        }
        if ![8, 31, 32, 33, 34, 36, 37, 38, 39, 40, 45].contains(&n) {
            b.switch_to_block(no);
            match n {
                17 => {
                    b.def_var(a, y);
                    let less = b.ins().isub(x, y);
                    b.def_var(c, less);
                }
                24 => b.def_var(c, y),
                41 => {
                    let had = b.use_var(a);
                    b.def_var(c, had);
                }
                42 => b.def_var(c, was),
                44 => {
                    let had = b.use_var(c);
                    let more = b.ins().iadd_imm_s(had, 1);
                    b.def_var(c, more);
                }
                43 => {
                    let had = b.use_var(fuel);
                    b.def_var(c, had);
                }
                // Two places take turns, and the loop remembers both.
                30 => {
                    let (was, had) = (b.use_var(a), b.use_var(c));
                    b.def_var(a, had);
                    b.def_var(c, was);
                }
                26 | 27 => {
                    let had = b.use_var(c);
                    let two = b.ins().iconst(I64, if n == 26 { 0 } else { 1 });
                    let again = b.ins().iadd(had, two);
                    b.def_var(c, again);
                    b.def_var(a, y);
                }
                // The question's own words are what it writes.
                18 => {
                    b.def_var(c, y);
                    b.def_var(sum, x);
                }
                _ => b.def_var(a, y),
            }
            b.ins().jump(on_, &[]);
        }
        if n == 21 {
            b.switch_to_block(shared);
            let had = b.use_var(a);
            let more = b.ins().iadd_imm_s(had, 7);
            b.def_var(c, more);
            b.ins().jump(on, &[]);
        }
        b.switch_to_block(cold);
        let so_far = b.use_var(sum);
        let gives = b.ins().bxor_imm_s(so_far, 77);
        b.ins().return_(&[gives]);
        b.switch_to_block(on);
        if n == 28 {
            let is = b.ins().icmp(IntCC::SignedLessThan, x, y);
            let [five, nine] = [5, 9].map(|k| b.ins().iconst(I64, k));
            let which = b.ins().select(is, five, nine);
            add_to(&mut b, sum, which);
        }
        if n == 39 {
            let had = b.use_var(narrow);
            let wide = b.ins().uextend(I64, had);
            add_to(&mut b, sum, wide);
        }
        for var in [a, c, fuel] {
            let v = b.use_var(var);
            let so_far = b.use_var(sum);
            let more = b.ins().imul_imm_s(so_far, 31);
            let more = b.ins().iadd(more, v);
            b.def_var(sum, more);
        }
        let less = b.ins().iadd_imm_s(t, -1);
        b.def_var(left, less);
        let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, less, 0);
        // No loop: nothing is asked again.
        let head = if n == 19 { end } else { turn };
        b.ins().brif(more, head, end);
        b.switch_to_block(end);
        let gives = b.use_var(sum);
        b.ins().return_(&[gives]);
        all.push(vec![b.finish()]);
    }
    all
}

/// The functions by hand of [`copied`], [`written_late`], [`only_writes`], [`only_chooses`] and
/// [`turned`] have what they are made for, and don't have it where it would be wrong.
#[test]
fn the_functions_by_hand_have_what_moves_go_by() {
    let copies: Vec<usize> = (copied().iter())
        .map(|unit| crate::flint::copies(&unit[0]))
        .collect();
    assert_eq!(copies, [3, 2, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
    let early: Vec<usize> = (written_late().iter())
        .map(|unit| crate::flint::early_writes(&unit[0]))
        .collect();
    assert_eq!(early, [0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    let early: Vec<usize> = (only_writes().iter())
        .map(|unit| crate::flint::early_writes(&unit[0]))
        .collect();
    assert_eq!(early, [1, 0, 2, 1, 0, 0, 0, 1]);
    let chosen: Vec<usize> = (only_chooses().iter())
        .map(|unit| crate::flint::chosen(&unit[0]))
        .collect();
    assert_eq!(
        chosen,
        [
            1, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 1, 0, 1, 1, 0, 1, 1, 0, 1, 0, 1, 0, 1, 1,
            0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1
        ]
    );
    // What is left of choices between two sums: the number is chosen, and the answer is the number
    // where that is one.
    let selects: Vec<usize> = (only_chooses()[31..].iter())
        .map(|unit| {
            let f = crate::flint::folded(&unit[0], Arch::X86_64);
            let is = |at: &usize| matches!(f.step(*at).0, Step::Op(Op::Select(..)));
            (0..f.len()).filter(is).count()
        })
        .collect();
    assert_eq!(selects, [0, 3, 0, 2, 2, 0, 0, 1, 1, 2, 0, 0, 1, 0, 1]);
    let turned: Vec<usize> = (turned().iter())
        .map(|unit| crate::flint::turned(&unit[0]))
        .collect();
    assert_eq!(turned, [1, 1, 1, 1, 1, 0, 1, 1, 0, 0, 0, 2]);
}

/// The functions by hand of [`short_lives`] are what they say they are, on
/// both machines: in the first six two variables have one register in a
/// loop, and in the last five, where the lives meet by a value alone, none
/// have; and what a block took is a variable's in the two that have such.
#[test]
fn the_functions_by_hand_have_short_lives() {
    let units = by_hand();
    let own = &units[units.len() - SHORT_LIVES..];
    for arch in [Arch::X86_64, Arch::Aarch64] {
        let shared: Vec<usize> = own
            .iter()
            .map(|unit| crate::flint::shared_registers(&unit[0], arch))
            .collect();
        assert_eq!(shared, [1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0], "{arch:?}");
    }
    let taken: Vec<usize> = own
        .iter()
        .map(|unit| crate::flint::taken(&unit[0]))
        .collect();
    assert_eq!(taken, [0, 0, 0, 0, 0, 0, 3, 1, 0, 0, 0, 0, 0]);
}

/// What the product asks for code, as a back end of its own: a function our
/// own refuses for its shared registers is made once more with none shared.
struct ToKeep(crate::flint::Flint);

impl Backend for ToKeep {
    fn arch(&self) -> Arch {
        self.0.arch()
    }

    fn round(&self) -> usize {
        self.0.round()
    }

    fn compile(&self, f: &Function) -> Result<Made, String> {
        self.0.compile_to_keep(f)
    }
}

/// A function that Flint refuses because variables are together
/// in a register is an error to whoever asks `compile`, as every test here
/// does: no run of random functions takes a refusal for code. What a person
/// is given is asked for by `compile_to_keep`: the function is made once
/// more with a register for each variable alone, says so, and does what the
/// IR says. The defect is planted: every one of the functions by hand whose
/// variables may not share is refused with it.
#[test]
fn a_refused_function_is_an_error_here_and_code_for_the_product() {
    let units = by_hand();
    let apart = &units[units.len() - 5..];
    let numbered = || {
        apart
            .iter()
            .cloned()
            .enumerate()
            .map(|(n, unit)| (n as u64, unit))
    };
    crate::flint::with_variables_together(|| {
        for unit in apart {
            let refused = flint().compile(&unit[0]).expect_err("refused");
            assert!(
                refused.contains("two variables in one register: "),
                "{refused}"
            );
            let made = flint()
                .compile_to_keep(&unit[0])
                .expect("made the second way");
            assert_eq!(made.second, Some(refused));
        }
        assert!(hold_these(&flint(), numbered()).is_err());
        let units =
            numbered().flat_map(|(n, unit)| (0..64).map(move |m| (64 * n + m, unit.clone())));
        hold_these(&ToKeep(flint()), units).unwrap_or_else(|e| panic!("{e}"));
    });
    // With no defect nothing is made the second way.
    for unit in &units {
        for f in unit {
            let made = flint().compile_to_keep(f).expect("made");
            assert_eq!(made.second, None);
        }
    }
}

/// Four ways aside, one behind the other, that do the same: each calls a
/// function with the same two arguments and adds what it gives to `sum`, and
/// reckons on with it for `more` times two instructions.
fn four_asides(b: &mut Builder, params: &[Value], about: Value, sum: super::Variable, more: usize) {
    let sig = b.import_signature(Signature::new(&[ADDRESS, I64], &[I64]));
    let func = b.import_function(Callee::Unit(1), sig);
    for is in [2, 4, 6, 8] {
        let (aside, behind) = (b.create_block(), b.create_block());
        b.set_cold_block(aside);
        let c = b.ins().icmp_imm_s(IntCC::Equal, about, is);
        b.ins().brif(c, aside, behind);
        b.switch_to_block(aside);
        let mut x = b.ins().call(func, &[params[0], params[1]])[0];
        add_to(b, sum, x);
        for _ in 0..more {
            x = b.ins().iadd(x, params[1]);
            add_to(b, sum, x);
        }
        b.ins().jump(behind, &[]);
        b.switch_to_block(behind);
    }
}

/// x86-64's cold code is laid small: a run of it that is there often is
/// there once, and called (`flint::tight`). A short run is not: cold code comes
/// back, a typed list's records that way for every element, and a call and a
/// return for a few instructions are what it waits for then. So the same four ways
/// aside are one run that is called or are not, by how long they are, in a loop as
/// outside of one, and all of them do what the IR says.
#[test]
fn a_short_run_of_cold_code_is_not_called() {
    let mut called = Builder::new(Signature::new(&[ADDRESS, I64], &[I64]));
    let first = called.create_block();
    let params = called.take_params(first);
    called.switch_to_block(first);
    let word = called.ins().load(I64, params[0], arena::INTS.start);
    let both = called.ins().iadd(word, params[1]);
    called.ins().return_(&[both]);
    let called = called.finish();
    // Straight: the question is about an argument.
    let straight = |more: usize| {
        let mut b = Builder::new(Signature {
            params: vec![I64; 3],
            returns: vec![I64],
            ..Signature::default()
        });
        let first = b.create_block();
        let params = b.take_params(first);
        b.switch_to_block(first);
        let sum = b.declare_var(I64);
        b.def_var(sum, params[2]);
        four_asides(&mut b, &params, params[1], sum, more);
        let all = b.use_var(sum);
        b.ins().return_(&[all]);
        b.finish()
    };
    // In a loop: about the turn.
    let looped = |more: usize| {
        nine_turns(|b, params, t, sum| {
            four_asides(b, params, t, sum, more);
            let last = b.create_block();
            b.ins().jump(last, &[]);
            last
        })
    };
    // Whatever machine this is: the code that is looked at is x86-64's.
    let least = |of: &dyn Fn(usize) -> Function| {
        let called = (0..20).find(|more| crate::flint::runs_below(&of(*more)) > 0);
        called.expect("some length is called")
    };
    let (one, other) = (least(&straight), least(&looped));
    assert!(
        one > 0 && other > 0,
        "a short one is called: {one}, {other}"
    );
    let units = [straight(0), straight(one), looped(0), looped(other)];
    let units = units.map(|f| vec![f, called.clone()]);
    let units = units.into_iter().enumerate();
    let units = units.flat_map(|(n, unit)| (0..64).map(move |m| (64 * n as u64 + m, unit.clone())));
    for back_end in [Box::new(right()) as Box<dyn Backend>, Box::new(flint())] {
        hold_these(&*back_end, units.clone()).unwrap_or_else(|e| panic!("{e}"));
    }
}

#[test]
fn what_was_wrong_once_is_right() {
    by_hand_is_right();
    // And with variables that have one register, where two of them would be one.
    crate::flint::with_copies(by_hand_is_right);
}

fn by_hand_is_right() {
    for back_end in [Box::new(right()) as Box<dyn Backend>, Box::new(flint())] {
        let units = by_hand().into_iter().enumerate();
        // Each with arguments enough to go every way.
        let units =
            units.flat_map(|(n, unit)| (0..64).map(move |m| (64 * n as u64 + m, unit.clone())));
        hold_these(&*back_end, units).unwrap_or_else(|e| panic!("{e}"));
    }
}

/// Flint for the machine the tests run on.
fn flint() -> crate::flint::Flint {
    crate::flint::Flint::new(Arch::host().expect("a machine with a loader"))
}

/// This test binary once more, as a process of its own.
fn again() -> Command {
    let this = std::env::current_exe().expect("this binary");
    match std::env::var_os("CIG_IR_RUNNER") {
        Some(runner) => {
            let mut by = Command::new(runner);
            by.arg(this);
            by
        }
        None => Command::new(this),
    }
}

/// How long a process may take that is given so many seconds: twenty times
/// as long under an emulator.
fn patience(seconds: u64) -> Duration {
    let slow = std::env::var_os("CIG_IR_RUNNER").is_some();
    Duration::from_secs(if slow { 20 * seconds } else { seconds })
}

#[test]
fn flint_does_what_the_ir_says() {
    does_what_the_ir_says(&flint());
}

/// The same with a register for every variable of the code in no loop. Few
/// random functions have so much of it that one is worth its store and load.
#[test]
fn straight_code_in_registers_does_what_the_ir_says() {
    crate::flint::with_registers_everywhere(|| does_what_the_ir_says(&flint()));
}

/// The same with a register borrowed from the caller wherever the others run
/// out, and not only where that pays. Random functions do run out of them in
/// code that is in no loop: else nothing of it would be looked at here.
#[test]
fn registers_borrowed_at_once_do_what_the_ir_says() {
    let run = || does_what_the_ir_says(&flint());
    let ((), (ran_out, borrowed)) = crate::flint::with_registers_borrowed_at_once(run);
    println!("registers ran out {ran_out} times outside of loops, and {borrowed} were borrowed");
    let units = number("CIG_IR_UNITS", 400) as usize;
    // (One unit that somebody looks at has no share of anything.)
    if Arch::host() == Some(Arch::X86_64) && units >= 100 {
        assert!(
            ran_out > units / 2 && borrowed > units / 4,
            "{ran_out}, {borrowed}"
        );
    }
}

/// Flint refuses no function, for either machine: both are asked whichever
/// one this is, because a refusal comes while the code is made and nothing of
/// it has to run. What it makes is held to the IR above, for the machine the
/// tests run on alone.
#[test]
fn flint_makes_every_unit_for_both_machines() {
    let units = number("CIG_IR_UNITS", 400);
    let from = number("CIG_IR_FROM", 0);
    let all = || {
        for arch in [Arch::X86_64, Arch::Aarch64] {
            let flint = crate::flint::Flint::new(arch);
            for (n, unit) in by_hand().iter().enumerate() {
                for (at, f) in unit.iter().enumerate() {
                    if let Err(what) = flint.compile(f) {
                        panic!("{arch:?}, by hand {n}, function {at}: {what}");
                    }
                }
            }
            for n in from..from + units {
                for (at, f) in random::unit(n).iter().enumerate() {
                    if let Err(what) = flint.compile(f) {
                        panic!("{arch:?}, unit {n}, function {at}: {what}");
                    }
                }
            }
        }
    };
    all();
    crate::flint::with_registers_everywhere(all);
    crate::flint::with_registers_borrowed_at_once(all);
}

/// For a person who looks for a defect: unit `CIG_IR_FROM`, its steps, and
/// what Flint makes of each function, in a file to take apart:
/// `objdump -D -b binary -m i386:x86-64 -M intel FILE`, or `-m aarch64`
/// alone. With `CIG_IR_HAND` it is the one of [`by_hand`] with that number,
/// and with `CIG_IR_MACHINE=aarch64` or `x86-64` the code is that machine's,
/// whichever one this is. `CIG_IR_TO` names the folder the files go to,
/// where the one for temporary files does not stay. With `CIG_IR_PASSES`
/// each function is shown a second time as Flint's passes leave it, with
/// the variables whose lives meet and the registers of each loop.
#[test]
#[ignore = "shows one unit"]
fn a_unit_is_shown() {
    let number = number("CIG_IR_FROM", 0);
    match std::env::var_os("CIG_IR_HAND") {
        Some(_) => show(number, &by_hand()[number as usize]),
        None => show(number, &random::unit(number)),
    }
}

/// What is taken from a unit, for the process of [`a_unit_is_made_small`]
/// that tries whether what is left still differs.
const LESS: &str = "CIG_IR_LESS";

/// The unit with less: of which function, at which step, and which of the
/// ways [`with_less`] has, one after another.
fn unit_with(number: u64, less: &str) -> Option<Vec<Function>> {
    let mut unit = random::unit(number);
    for one in less.split(',').filter(|one| !one.is_empty()) {
        let mut parts = one.split(':').map(|n| n.parse::<usize>().ok());
        let (n, at, way) = (parts.next()??, parts.next()??, parts.next()??);
        unit[n] = with_less(&unit[n], at).into_iter().nth(way)?;
    }
    let is_one = |f: &Function| f.check().is_ok() && keeps_the_common(f);
    unit.iter().all(is_one).then_some(unit)
}

/// Whether a body still keeps what it owes its caller: it gives back what they have in common, all
/// but the steps as it was given them, and has said in the context how many steps are left. After
/// one that doesn't its caller may do anything, and no back end is to blame.
fn keeps_the_common(f: &Function) -> bool {
    if !f.signature.is_a_body {
        return true;
    }
    let Some(common) = f.common else {
        return false;
    };
    let steps = || f.steps.iter();
    let params = steps().find_map(|(step, makes)| match step {
        Step::Params(_) => Some(makes.start),
        _ => None,
    });
    let writes = |var: Variable| {
        steps().filter_map(move |(step, _)| match step {
            Step::Write(to, v) if *to == var => Some(*v),
            _ => None,
        })
    };
    let is_steady = |n: usize| {
        let param = params.map(|first| Value(first + n as u32));
        match n {
            COMMON_STEPS => writes(common[n]).next() == param,
            _ => writes(common[n]).eq(param),
        }
    };
    let reads = |v: Value, var: Variable| {
        let mut made = steps().filter(|(_, makes)| makes.start as usize == v.index());
        made.any(|(step, _)| *step == Step::Read(var))
    };
    let ends_well = |block| {
        let own = &f.steps[f.steps_of(block)];
        let Some((Step::End(End::Return(with)), _)) = own.last() else {
            return true;
        };
        let theirs = &with[with.len() - COMMON..];
        let says_the_steps = |(step, _): &super::Said| match step {
            Step::Op(Op::HandBack(steps, context)) => {
                reads(*steps, common[COMMON_STEPS]) && reads(*context, common[COMMON_CONTEXT])
            }
            _ => false,
        };
        own.iter().any(says_the_steps) && theirs.iter().zip(common).all(|(v, var)| reads(*v, var))
    };
    (0..COMMON).all(is_steady) && f.filled().all(ends_well)
}

/// The same of a unit that Flint gets wrong, made as small as it
/// can be with the difference still there. Wrong code may do anything, so
/// each try is a process of its own. With `CIG_IR_STRAIGHT` every variable of
/// the code in no loop has a register, as in one of the runs above, and with
/// `CIG_IR_BORROWS` registers are borrowed at once, as in another.
#[test]
#[ignore = "makes one unit small"]
fn a_unit_is_made_small() {
    let number = number("CIG_IR_FROM", 0);
    let own = flint();
    if let Ok(less) = std::env::var(LESS) {
        let Some(unit) = unit_with(number, &less) else {
            return println!("NONE");
        };
        // What a called function gives goes by where the arena lies, so there
        // is more than one of each unit to try, each at another place.
        let held = |n: usize| {
            std::mem::forget(vec![0u8; 4096 + 16 * n]);
            let unit = [(number, unit.clone())].into_iter();
            let hold = || hold_these(&own, unit);
            match ["CIG_IR_STRAIGHT", "CIG_IR_BORROWS"].map(|way| std::env::var_os(way).is_some()) {
                [true, _] => crate::flint::with_registers_everywhere(hold),
                [_, true] => crate::flint::with_registers_borrowed_at_once(hold).0,
                _ => hold(),
            }
        };
        let differs = |held: Result<Seen, String>| held.err().filter(|e| !e.contains("is none"));
        match (0..100).map(held).find_map(differs) {
            Some(what) if what.contains("unit Some(") => println!("{what}\nREFUSED"),
            Some(what) => println!("{what}\nDIFFERS"),
            None => println!("NONE"),
        }
        return;
    }
    let test = concat!(module_path!(), "::a_unit_is_made_small");
    let test = test.split_once("::").expect("a crate and a path").1;
    // How it goes wrong: another way than at first may be a mistake of the unit's own by then.
    let goes_wrong = |less: &str| {
        let mut child = again()
            .args(["--exact", test, "--nocapture", "--ignored"])
            .env(LESS, less)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("started");
        let start = Instant::now();
        while child.try_wait().expect("waited for").is_none() {
            // It goes round for ever: wrong too, and of no use here.
            if start.elapsed() > patience(2) {
                child.kill().expect("stopped");
                child.wait().expect("waited for");
                return None;
            }
            std::thread::sleep(Duration::from_micros(200));
        }
        let ended = child.wait_with_output().expect("waited for");
        // One that crashed was wrong as well.
        let said = String::from_utf8_lossy(&ended.stdout);
        let is = |way: &&str| said.contains(way) || *way == "DIFFERS" && !ended.status.success();
        ["REFUSED", "DIFFERS"].into_iter().find(is)
    };
    let mut less = String::new();
    let at_first = goes_wrong(&less);
    assert!(at_first.is_some(), "it does what the IR says");
    let differs = |less: &str| goes_wrong(less) == at_first;
    loop {
        let before = less.len();
        let mut unit = unit_with(number, &less).expect("a unit");
        for (n, own) in unit.iter_mut().enumerate() {
            // From the last step on: what uses a value goes before it does.
            for at in (0..own.len()).rev() {
                for (way, f) in with_less(own, at).into_iter().enumerate() {
                    let more = format!("{less}{n}:{at}:{way},");
                    if f.check().is_ok() && keeps_the_common(&f) && differs(&more) {
                        (*own, less) = (f, more);
                        break;
                    }
                }
            }
        }
        if less.len() == before {
            break;
        }
    }
    let unit = unit_with(number, &less).expect("a unit");
    match std::env::var_os("CIG_IR_STRAIGHT") {
        Some(_) => crate::flint::with_registers_everywhere(|| show(number, &unit)),
        None => show(number, &unit),
    }
    println!("{LESS}={less}");
}

/// The function with less at one of its steps: without it, with a constant
/// in its place, or with one way for several.
fn with_less(f: &Function, at: usize) -> Vec<Function> {
    let Some((step, makes)) = f.steps.get(at).cloned() else {
        return Vec::new();
    };
    let with = |step: Option<Step>| {
        let mut less = f.clone();
        match step {
            Some(step) => less.steps[at].0 = step,
            None => {
                less.steps.remove(at);
                for block in &mut less.blocks {
                    block.steps.start -= usize::from(block.steps.start > at);
                    block.steps.end -= usize::from(block.steps.end > at);
                }
            }
        }
        less
    };
    let mut all: Vec<Function> = match &step {
        Step::End(End::Branch(_, a, b)) => vec![*a, *b],
        Step::End(End::Table(_, default, to)) => [&[*default], &to[..]].concat(),
        _ => Vec::new(),
    }
    .into_iter()
    .map(|to| with(Some(Step::End(End::Jump(to, Vec::new())))))
    .collect();
    match &step {
        Step::Write(..) | Step::Op(Op::Store(..) | Op::SlotStore(..)) => all.push(with(None)),
        Step::Op(Op::Int(..) | Op::Float(_)) | Step::Read(_) | Step::Op(_) => {
            let used = f.steps.iter().any(|(step, _)| {
                let mut used = false;
                step.each_use(|v| used |= makes.contains(&(v.index() as u32)));
                used
            });
            if !used {
                all.push(with(None));
            } else if makes.len() == 1 && !matches!(step, Step::Op(Op::Int(..) | Op::Float(_))) {
                let ty = f.type_of(Value(makes.start));
                let ops = match ty {
                    Type::F64 => vec![Op::Float(0), Op::Float(f64::NAN.to_bits())],
                    ty => vec![Op::Int(ty, 0), Op::Int(ty, 1), Op::Int(ty, -5)],
                };
                all.extend(ops.into_iter().map(|op| with(Some(Step::Op(op)))));
            }
        }
        // What nothing leads to any more.
        Step::To(block) => {
            let first = f.filled().next();
            let mut reached = vec![false; f.blocks()];
            let mut open: Vec<super::Block> = first.into_iter().collect();
            while let Some(block) = open.pop() {
                if !std::mem::replace(&mut reached[block.index()], true) {
                    f.each_way(block, |to| open.push(to));
                }
            }
            if !reached[block.index()] {
                let left = f.filled().filter(|b| reached[b.index()]);
                let left = left.map(|b| (b, f.steps_of(b).map(|at| f.said(at)).collect()));
                let left = left.collect();
                let mut less = f.clone();
                less.fill_anew(left);
                all.push(less);
            }
        }
        _ => {}
    }
    all
}

fn show(number: u64, unit: &[Function]) {
    let own = match std::env::var("CIG_IR_MACHINE").as_deref() {
        Ok("aarch64") => crate::flint::Flint::new(Arch::Aarch64),
        Ok("x86-64") => crate::flint::Flint::new(Arch::X86_64),
        _ => flint(),
    };
    // The last one is what the first is called through.
    let last = wrapper(&unit[0].signature);
    for (n, f) in unit.iter().chain([&last]).enumerate() {
        println!("function {n}: {:?}, slots {:?}", f.signature, f.slots());
        for (at, (step, makes)) in f.steps().enumerate() {
            let cold = matches!(step, Step::To(block) if f.is_cold(*block));
            println!(
                "{at:5}  {makes:?}  {step:?}{}",
                if cold { "  cold" } else { "" }
            );
        }
        if std::env::var_os("CIG_IR_PASSES").is_some() {
            println!("{}", crate::flint::shown(f, own.arch()));
        }
        let to = std::env::var_os("CIG_IR_TO").map(std::path::PathBuf::from);
        let to = to.unwrap_or_else(std::env::temp_dir);
        let file = to.join(format!("cig-ir-{number}-{n}.bin"));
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
    let mut child = again()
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
            None if start.elapsed() > patience(60) => {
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
