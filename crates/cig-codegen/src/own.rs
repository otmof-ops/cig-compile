// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! cig's own back end (decision 0011): machine code from the IR in one pass,
//! for x86-64.
//!
//! - [`x64`] is the machine's instructions as bytes;
//! - `parts` asks a question that has parts part by part;
//! - `fold` says in a function what is known before it runs;
//! - `late` makes what only one way needs on that way;
//! - `early` writes a variable before the question that decides on it;
//! - `known` is what is looked up of it then;
//! - `loops` gives each loop's registers to the variables it uses most;
//! - `emit` is the pass;
//! - `tight` lays its code down.
//!
//! What it makes does what Cranelift's does, by the same convention, and the
//! same tests hold both.

mod blank;
mod early;
mod emit;
mod fold;
mod known;
mod late;
mod live;
mod loops;
mod parts;
mod tight;
mod ways;
pub mod x64;

use cig_native::Arch;

use crate::backend::{Backend, Made};
use crate::ir::Function;

/// cig's own back end, for one machine.
#[derive(Clone, Copy, Debug)]
pub struct Own(());

impl Own {
    /// For `arch`. `None` where it has no code for that machine yet.
    pub fn new(arch: Arch) -> Option<Own> {
        (arch == Arch::X86_64).then_some(Own(()))
    }
}

impl Backend for Own {
    fn arch(&self) -> Arch {
        Arch::X86_64
    }

    /// A loop that begins on a round address does so wherever its function is
    /// put.
    fn round(&self) -> usize {
        tight::ROUND
    }

    fn compile(&self, f: &Function) -> Result<Made, String> {
        debug_assert_eq!(f.check(), Ok(()));
        emit::made(f)
    }
}

/// `f` with what is known before it runs said in its place, for the test that
/// holds the one to the other.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn folded(f: &Function) -> Function {
    fold::folded(f).f
}
