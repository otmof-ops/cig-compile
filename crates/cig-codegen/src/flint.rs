// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! cig Flint, cig's own back end (decision 0011): machine code from the IR in
//! one pass, for x86-64 and for aarch64.
//!
//! What every machine has:
//!
//! - `parts` asks a question that has parts part by part;
//! - `fold` says in a function what is known before it runs;
//! - `late` makes what only one way needs on that way;
//! - `chosen` makes a choice of a question that only says what some variables get;
//! - `turns` has a loop ask at the end of a turn whether there is another one;
//! - `one` makes one variable of two with a copy between them;
//! - `early` writes a variable before the question that decides on it;
//! - `taken` makes a variable of what a block takes;
//! - `known` is what is looked up of it then;
//! - `loops` gives each loop's registers to the variables it uses most, of
//!   the registers a machine says it has;
//! - `at_once` puts moves in an order that does what all of them at once do.
//!
//! And each machine's own:
//!
//! - [`x64`] is x86-64's instructions as bytes, `emit` its pass, `places` has an item's
//!   address said by whoever reads it, `counts` adds to a word in memory there, `reads` puts what one
//!   operation reads right in front of it, `later` says what is asked for when, and `tight`
//!   lays its code down;
//! - [`a64`] is aarch64's instructions as words, with its pass and what lays
//!   its code down behind it.
//!
//! What it makes does what Cranelift's does, by the same convention, and the
//! same tests hold both.

pub mod a64;
mod at_once;
mod blank;
mod chosen;
mod counts;
mod early;
mod emit;
mod fold;
mod known;
mod late;
mod later;
mod lists;
mod live;
mod loops;
mod one;
mod parts;
mod places;
mod reads;
mod taken;
mod tight;
mod turns;
mod ways;
pub mod x64;

use cig_native::Arch;

use crate::backend::{Backend, Made};
use crate::ir::Function;

/// cig Flint, for one machine.
#[derive(Clone, Copy, Debug)]
pub struct Flint(Arch);

impl Flint {
    /// For `arch`.
    pub fn new(arch: Arch) -> Flint {
        Flint(arch)
    }
}

impl Backend for Flint {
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

    fn keeps_the_common(&self) -> bool {
        true
    }

    fn compile(&self, f: &Function) -> Result<Made, String> {
        debug_assert_eq!(f.check(), Ok(()));
        self.made(f, true)
    }

    /// Variables whose lives never meet have one register in a loop
    /// (`loops`), and each emitter refuses a function where it finds two of
    /// them together after all. Such a function is made once more with a
    /// register for each variable alone, which is what every function had
    /// before registers were shared: slower code in the loops that shared,
    /// and right.
    fn compile_to_keep(&self, f: &Function) -> Result<Made, String> {
        #[cfg(all(test, target_os = "linux"))]
        if GIVES_ONE_UP.with(|gives| gives.get() == Some(f.signature.is_a_body)) {
            GIVES_ONE_UP.set(None);
            return Err("an instruction has every register".to_string());
        }
        match self.compile(f) {
            Err(refused) if loops::is_together(&refused) => {
                let mut made = self.made(f, false)?;
                made.second = Some(refused);
                Ok(made)
            }
            other => other,
        }
    }
}

impl Flint {
    fn made(&self, f: &Function, shared: bool) -> Result<Made, String> {
        match self.0 {
            Arch::X86_64 => emit::made(f, shared),
            Arch::Aarch64 => a64::emit::made(f, shared),
        }
    }
}

/// How many bytes the runs that are called take below `f`'s frame in
/// x86-64's code (`tight`): none where no run is called.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn runs_below(f: &Function) -> usize {
    emit::made(f, true).expect("code");
    emit::tests::BELOW.get()
}

#[cfg(all(test, target_os = "linux"))]
thread_local! {
    /// The next function that is made to be kept is given up, if it's one of these: a body, or not.
    static GIVES_ONE_UP: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `f` with the first body given up that is made in it, as one is in which some instruction finds no
/// register.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn with_one_given_up<T>(f: impl FnOnce() -> T) -> T {
    GIVES_ONE_UP.set(Some(true));
    let out = f();
    let is_left = GIVES_ONE_UP.replace(None).is_some();
    assert!(!is_left, "no body was made at all");
    out
}

/// `f` with a defect planted in how a loop's registers are shared: variables
/// have one whether their lives meet or not, which the emitters refuse.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn with_variables_together<T>(f: impl FnOnce() -> T) -> T {
    loops::tests::MEET_AND_SHARE.set(true);
    let out = f();
    loops::tests::MEET_AND_SHARE.set(false);
    out
}

/// `f` with each variable as it was said, though another one has the same, and with each loop asking
/// where it did.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn with_copies<T>(f: impl FnOnce() -> T) -> T {
    one::tests::KEEP.set(true);
    let out = f();
    one::tests::KEEP.set(false);
    out
}

/// How many writes of a variable go in it, because another one has the same and is one with it.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn copies(f: &Function) -> usize {
    fold::folded(f).copies
}

/// How many of its writes go behind the step that makes what is written.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn early_writes(f: &Function) -> usize {
    fold::folded(f).early
}

/// How many of its questions choose and are no jump.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn chosen(f: &Function) -> usize {
    fold::folded(f).chosen
}

/// How many of its loops ask at the end of a turn whether there is another one.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn turned(f: &Function) -> usize {
    fold::folded(f).turned
}

/// `f` with what is known before it runs said in its place, as `arch`'s pass begins with it.
#[cfg(all(test, target_os = "linux"))]
fn begun(f: &Function, arch: Arch) -> fold::Folded {
    match arch {
        Arch::X86_64 => reads::beside(counts::in_memory(fold::folded_by_index(f))),
        Arch::Aarch64 => fold::folded(f),
    }
}

/// The same, for the test that holds the one to the other.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn folded(f: &Function, arch: Arch) -> Function {
    begun(f, arch).f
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

/// `f` with a register borrowed wherever the others run out, in x86-64's code
/// outside of loops, and how often they did and one was borrowed.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn with_registers_borrowed_at_once<T>(f: impl FnOnce() -> T) -> (T, (usize, usize)) {
    emit::tests::AT_ONCE.set(true);
    emit::tests::RAN_OUT.set((0, 0));
    let out = f();
    emit::tests::AT_ONCE.set(false);
    (out, emit::tests::RAN_OUT.get())
}

/// How many steps that run in `f`'s loops take a float for its bits again, as the passes on `arch`
/// leave them.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn floats_for_bits(f: &Function, arch: Arch) -> usize {
    use crate::ir::{Block, Op, Step, Type};
    let folded = begun(f, arch);
    let f = &folded.f;
    let known = known::Known::of(f, &folded.constants).expect("a function");
    let machine = match arch {
        Arch::X86_64 => &emit::MACHINE,
        Arch::Aarch64 => &a64::emit::MACHINE,
    };
    let regions = loops::Regions::of(f, &known, machine);
    let runs = |block: &Block| regions.of[block.index()] != 0 && !f.is_cold(*block);
    let steps = f.filled().filter(runs).flat_map(|block| f.steps_of(block));
    let goes_back = |at: &usize| matches!(f.step(*at).0, Step::Op(Op::Bits(Type::I64, _)));
    steps.filter(|at| !known.idle[*at] && goes_back(at)).count()
}

/// In how many registers of `f`'s loops, on `arch`, several variables are:
/// those whose lives never meet.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn shared_registers(f: &Function, arch: Arch) -> usize {
    let folded = begun(f, arch);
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
    let folded = begun(f, arch);
    let known = known::Known::of(&folded.f, &folded.constants).expect("a function");
    let machine = match arch {
        Arch::X86_64 => &emit::MACHINE,
        Arch::Aarch64 => &a64::emit::MACHINE,
    };
    let regions = loops::Regions::of(&folded.f, &known, machine);
    let lives = known.lives(&folded.f, |_| true);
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
