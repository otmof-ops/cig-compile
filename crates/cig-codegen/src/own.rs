// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! cig's own back end (decision 0011): machine code from the IR in one pass,
//! for x86-64 and for aarch64.
//!
//! What every machine has:
//!
//! - `parts` asks a question that has parts part by part;
//! - `fold` says in a function what is known before it runs;
//! - `late` makes what only one way needs on that way;
//! - `early` writes a variable before the question that decides on it;
//! - `taken` makes a variable of what a block takes;
//! - `known` is what is looked up of it then;
//! - `loops` gives each loop's registers to the variables it uses most, of
//!   the registers a machine says it has.
//!
//! And each machine's own:
//!
//! - [`x64`] is x86-64's instructions as bytes, `emit` its pass, and `tight`
//!   lays its code down;
//! - [`a64`] is aarch64's instructions as words, with its pass and what lays
//!   its code down behind it.
//!
//! What it makes does what Cranelift's does, by the same convention, and the
//! same tests hold both.

pub mod a64;
mod blank;
mod early;
mod emit;
mod fold;
mod known;
mod late;
mod live;
mod loops;
mod parts;
mod taken;
mod tight;
mod ways;
pub mod x64;

use cig_native::Arch;

use crate::backend::{Backend, Made};
use crate::ir::Function;

/// cig's own back end, for one machine.
#[derive(Clone, Copy, Debug)]
pub struct Own(Arch);

impl Own {
    /// For `arch`.
    pub fn new(arch: Arch) -> Own {
        Own(arch)
    }
}

impl Backend for Own {
    fn arch(&self) -> Arch {
        self.0
    }

    /// On x86-64 a loop that begins on a round address does so wherever its
    /// function is put.
    fn round(&self) -> usize {
        match self.0 {
            Arch::X86_64 => tight::ROUND,
            Arch::Aarch64 => 1,
        }
    }

    fn compile(&self, f: &Function) -> Result<Made, String> {
        debug_assert_eq!(f.check(), Ok(()));
        match self.0 {
            Arch::X86_64 => emit::made(f),
            Arch::Aarch64 => a64::emit::made(f),
        }
    }
}

/// `f` with what is known before it runs said in its place, for the test that
/// holds the one to the other.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn folded(f: &Function) -> Function {
    fold::folded(f).f
}

/// `f` with a register for each variable of the code in no loop, as far as
/// there are any: what takes many blocks that use a variable takes one here.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn with_registers_everywhere<T>(f: impl FnOnce() -> T) -> T {
    loops::tests::WORTH_HERE.set(Some(1));
    let out = f();
    loops::tests::WORTH_HERE.set(None);
    out
}

/// In how many registers of `f`'s loops, on `arch`, several variables are:
/// those whose lives never meet.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn shared_registers(f: &Function, arch: Arch) -> usize {
    let folded = fold::folded(f);
    let known = known::Known::of(&folded.f, &folded.constants).expect("a function");
    let machine = match arch {
        Arch::X86_64 => &emit::MACHINE,
        Arch::Aarch64 => &a64::emit::MACHINE,
    };
    let regions = loops::Regions::of(&folded.f, &known, machine);
    let mut shared = 0;
    for region in regions.all.iter().skip(1) {
        let mut registers: Vec<loops::Any> = region.kept.iter().map(|(_, r)| *r).collect();
        registers.sort_unstable();
        let all = registers.len();
        registers.dedup();
        shared += usize::from(registers.len() < all);
    }
    shared
}

/// How many values that a block of `f` took are a variable's as it is made.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn taken(f: &Function) -> usize {
    fold::folded(f).taken
}

/// For a person who looks for a defect: `f` as the passes leave it, block by
/// block in the order the code lies in, then the variables whose lives meet
/// (`7x2`), and for each loop which variable has which register on `arch`.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn shown(f: &Function, arch: Arch) -> String {
    use std::fmt::Write as _;
    let folded = fold::folded(f);
    let known = known::Known::of(&folded.f, &folded.constants).expect("a function");
    let machine = match arch {
        Arch::X86_64 => &emit::MACHINE,
        Arch::Aarch64 => &a64::emit::MACHINE,
    };
    let regions = loops::Regions::of(&folded.f, &known, machine);
    let lives = known.lives(&folded.f);
    let mut out = String::new();
    for block in &known.order {
        let cold = if folded.f.is_cold(*block) {
            "  cold"
        } else {
            ""
        };
        let region = regions.of[block.index()];
        writeln!(out, "block {}, loop {region}{cold}", block.index()).expect("written");
        for at in folded.f.steps_of(*block) {
            let (step, makes) = folded.f.step(at);
            let idle = if known.idle[at] { "  not done" } else { "" };
            writeln!(out, "{at:5}  {makes:?}  {step:?}{idle}").expect("written");
        }
    }
    let count = folded.f.variables().len() as u32;
    for a in 0..count {
        for b in (0..a).filter(|b| lives.meet(crate::ir::variable(a), crate::ir::variable(*b))) {
            write!(out, "{a}x{b} ").expect("written");
        }
    }
    writeln!(out).expect("written");
    for (n, region) in regions.all.iter().enumerate() {
        writeln!(out, "loop {n}: {:?}", region.kept).expect("written");
    }
    out
}
