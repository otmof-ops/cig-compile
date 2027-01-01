// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What turns the IR into machine code, and what its callers get
//! (decision 0011).
//!
//! A [`Backend`] is for one machine. It takes one [`Function`] and gives its
//! code by itself; which functions lie together, and where, is the callers'
//! ([`join`]), so nothing about a section is a back end's to know.
//!
//! There are two, and each makes code for both machines: [`crate::cranelift`],
//! and cig Flint, cig's own, [`crate::flint`]. Which of them does is said where the machine
//! is ([`For`]).

use cig_native::Arch;

use crate::cranelift::Cranelift;
use crate::flint::Flint;
use crate::ir::{Callee, Function};
use crate::Error;

/// Which back end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BackEnd {
    /// Cranelift's.
    Cranelift,
    /// cig Flint, cig's own (decision 0011).
    Flint,
}

impl BackEnd {
    /// Every one.
    pub const ALL: [BackEnd; 2] = [BackEnd::Cranelift, BackEnd::Flint];

    /// The one that is taken for a machine where nothing is said, or `auto`.
    /// Flint takes a machine over once it has passed decision 0011's
    /// gates there: x86-64 (decision 0016) and aarch64 (decision 0024).
    pub const fn auto(arch: Arch) -> BackEnd {
        match arch {
            Arch::X86_64 | Arch::Aarch64 => BackEnd::Flint,
        }
    }

    /// The name a person gives it.
    pub const fn name(self) -> &'static str {
        match self {
            BackEnd::Cranelift => "cranelift",
            BackEnd::Flint => "flint",
        }
    }

    /// The one with that name.
    pub fn named(name: &str) -> Option<BackEnd> {
        BackEnd::ALL.into_iter().find(|one| one.name() == name)
    }

    /// What makes the code, as one word with no space in it: this crate's
    /// version, and which back end, with its own version where it has one.
    /// Code kept from one build of the generator is named by it, so that
    /// another's is told apart.
    pub fn generator(self) -> String {
        let this = crate::VERSION;
        match self {
            BackEnd::Cranelift => {
                let cranelift = cranelift_codegen::VERSION;
                format!("cig-codegen-{this}+cranelift-{cranelift}")
            }
            BackEnd::Flint => format!("cig-codegen-{this}+flint"),
        }
    }
}

/// What machine code is made for, and by what. A machine by itself is for it
/// by the back end that is taken there where nothing is said
/// ([`BackEnd::auto`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct For {
    /// The machine.
    pub arch: Arch,
    /// The back end.
    pub by: BackEnd,
}

impl From<Arch> for For {
    fn from(arch: Arch) -> For {
        let by = BackEnd::auto(arch);
        For { arch, by }
    }
}

impl For {
    /// The back end itself. Cranelift's looks its own work over
    /// (`isa::target`) where `verified`.
    pub(crate) fn back_end(self, verified: bool) -> Result<Box<dyn Backend>, Error> {
        match self.by {
            BackEnd::Cranelift => Ok(Box::new(Cranelift::new(self.arch, verified)?)),
            BackEnd::Flint => Ok(Box::new(Flint::new(self.arch))),
        }
    }
}

/// Turns the IR into machine code for one machine. Several threads may ask the
/// same one at once.
pub trait Backend: Sync {
    /// The machine.
    fn arch(&self) -> Arch;

    /// What has to divide the address of a function's code, beside what the
    /// machine asks for.
    fn round(&self) -> usize {
        1
    }

    /// Whether what bodies have in common has registers of its own, the same ones in every body
    /// ([`Signature::of_a_body`](crate::ir::Signature::of_a_body)). Without them a body is given it
    /// as any function its arguments, and whoever calls has its own all along.
    fn keeps_the_common(&self) -> bool {
        false
    }

    /// The code of `f`, by the system's convention, or by the one its
    /// signature asks for. An error is a defect: of `f`, or of the back end.
    fn compile(&self, f: &Function) -> Result<Made, String>;

    /// The same, for code that a person is given. Where the back end has a
    /// plainer way to make a function's code, and refuses the function the
    /// first way for a reason that way alone can have, this is the code made
    /// the plainer way, and [`Made::second`] says what was refused.
    ///
    /// Such a refusal is a defect of the back end all the same, found before
    /// any code of it ran. A test asks [`Backend::compile`], where it is the
    /// error it is, and no test takes code made the second way for the
    /// first way's.
    fn compile_to_keep(&self, f: &Function) -> Result<Made, String> {
        self.compile(f)
    }
}

/// The machine code of one function.
#[derive(Clone, Debug)]
pub struct Made {
    /// The code. It runs wherever it is put, once each of `calls` was told
    /// where the function it calls lies.
    pub code: Vec<u8>,
    /// The stack one call of it uses, functions it calls aside: its frame,
    /// with the saved frame pointer and the return address.
    pub frame_bytes: usize,
    /// Its calls of functions by name.
    pub calls: Vec<Call>,
    /// Anything else in it that would have to be told an address, which no
    /// function here may have.
    pub stray: Vec<String>,
    /// Every way it has to stop the machine.
    pub faults: Vec<Fault>,
    /// Where the back end made it the plainer of two ways it has: what the
    /// first way was refused for ([`Backend::compile_to_keep`]).
    pub second: Option<String>,
}

/// A call of a function that lies in the same code.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Call {
    /// Where the four bytes start that say how far away it is.
    pub offset: u32,
    /// Which function.
    pub to: Callee,
}

/// A way to stop the machine.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Fault {
    /// A division by zero.
    DivisionByZero,
    /// The least int divided by -1.
    DivisionOverflow,
    /// Anything else, in the back end's own words.
    Other(String),
}

/// Put `pieces` one behind the other, each on an address that `align`
/// divides, with zeros between them, and tell every call where the function
/// it calls starts: `place` says which piece that is. A call goes as many bytes
/// behind that as its own four bytes say before. The code, and where each piece
/// starts.
pub fn join<'a>(
    arch: Arch,
    align: usize,
    pieces: impl IntoIterator<Item = (&'a [u8], &'a [Call])>,
    place: impl Fn(usize, Callee) -> Option<usize>,
) -> Result<(Vec<u8>, Vec<usize>), String> {
    let (mut code, mut starts, mut calls) = (Vec::new(), Vec::new(), Vec::new());
    for (piece, its) in pieces {
        code.resize(code.len().next_multiple_of(align), 0);
        starts.push(code.len());
        code.extend_from_slice(piece);
        calls.push(its);
    }
    for (n, its) in calls.into_iter().enumerate() {
        for call in its {
            let nowhere = || format!("the function {:?} calls is not there", call.to);
            let to = *place(n, call.to)
                .and_then(|piece| starts.get(piece))
                .ok_or_else(nowhere)?;
            tell(arch, &mut code, starts[n] + call.offset as usize, to)?;
        }
    }
    Ok((code, starts))
}

/// Write how far the function that starts at `to` is into the call at `at`, with what stands
/// there added to it.
fn tell(arch: Arch, code: &mut [u8], at: usize, to: usize) -> Result<(), String> {
    let far = || format!("a call at {at} does not reach {to}");
    let word = code
        .get_mut(at..)
        .and_then(|rest| rest.first_chunk_mut::<4>())
        .ok_or_else(|| format!("a call at {at} lies outside of the code"))?;
    let away = to as i64 - at as i64;
    let told = match arch {
        // From the end of the four bytes on.
        Arch::X86_64 => {
            let away = away - 4 + i64::from(i32::from_le_bytes(*word));
            i32::try_from(away).map_err(|_| far())? as u32
        }
        // `bl`: how many instructions from itself, in its low 26 bits.
        Arch::Aarch64 => {
            let bl = u32::from_le_bytes(*word);
            let away = away + i64::from((bl << 6) as i32 >> 4);
            let reach = -(1 << 27)..1 << 27;
            if bl >> 26 != 0b10_0101 || away % 4 != 0 || !reach.contains(&away) {
                return Err(far());
            }
            bl & !0x03ff_ffff | (away / 4) as u32 & 0x03ff_ffff
        }
    };
    *word = told.to_le_bytes();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Callee = Callee::Keeper;

    fn call(offset: u32, to: Callee) -> Call {
        Call { offset, to }
    }

    #[test]
    fn a_call_is_told_where_the_function_is_on_either_side() {
        // `call`, then the second piece; and back.
        let there = [0xe8, 0, 0, 0, 0, 0xc3];
        let back = [0x90, 0xe8, 0, 0, 0, 0];
        let (one, two) = ([call(1, HERE)], [call(2, HERE)]);
        let pieces = [(&there[..], &one[..]), (&back[..], &two[..])];
        let (code, starts) = join(Arch::X86_64, 16, pieces, |n, _| Some(1 - n)).unwrap();
        assert_eq!(starts, [0, 16]);
        assert_eq!(code.len(), 16 + 6);
        assert_eq!(code[6..16], [0; 10], "zeros between them");
        assert_eq!(code[1..5], 11i32.to_le_bytes(), "from byte 5 to 16");
        assert_eq!(code[18..22], (-22i32).to_le_bytes(), "from byte 22 to 0");

        // `bl`, whose low bits are how many instructions it is.
        let bl = 0x9400_0000u32.to_le_bytes();
        let pieces = [(&bl[..], &[call(0, HERE)][..]), (&bl[..], &[call(0, HERE)])];
        let (code, _) = join(Arch::Aarch64, 4, pieces, |n, _| Some(1 - n)).unwrap();
        assert_eq!(code[..4], 0x9400_0001u32.to_le_bytes(), "one on");
        assert_eq!(code[4..], 0x97ff_ffffu32.to_le_bytes(), "one back");
    }

    #[test]
    fn a_call_goes_as_far_behind_a_functions_beginning_as_it_says() {
        let (on, before) = ([0xe8, 64, 0, 0, 0], [0xe8, 0xf0, 0xff, 0xff, 0xff]);
        let its = [call(1, HERE)];
        let pieces = [(&on[..], &its[..]), (&before[..], &its[..])];
        let (code, _) = join(Arch::X86_64, 16, pieces, |n, _| Some(1 - n)).unwrap();
        assert_eq!(code[1..5], (16 + 64 - 5i32).to_le_bytes());
        assert_eq!(code[17..21], (-16 - 21i32).to_le_bytes());

        let (on, before) = (0x9400_0010u32.to_le_bytes(), 0x97ff_fff0u32.to_le_bytes());
        let its = [call(0, HERE)];
        let pieces = [(&on[..], &its[..]), (&before[..], &its[..])];
        let (code, _) = join(Arch::Aarch64, 4, pieces, |n, _| Some(1 - n)).unwrap();
        assert_eq!(code[..4], 0x9400_0011u32.to_le_bytes(), "one on, and 16");
        assert_eq!(code[4..], 0x97ff_ffefu32.to_le_bytes(), "one back, and 16");
    }

    #[test]
    fn a_call_that_cannot_be_told_is_an_error() {
        let there = [0xe8, 0, 0, 0, 0];
        let told = |arch, code: &[u8], at, to| {
            let calls = [call(at, HERE)];
            join(arch, 4, [(code, &calls[..])], move |_, _| to).map(|_| ())
        };
        assert!(told(Arch::X86_64, &there, 1, Some(0)).is_ok());
        assert!(told(Arch::X86_64, &there, 1, None).is_err(), "no such one");
        assert!(told(Arch::X86_64, &there, 1, Some(1)).is_err(), "no piece");
        assert!(told(Arch::X86_64, &there, 2, Some(0)).is_err(), "outside");
        assert!(told(Arch::Aarch64, &[0; 4], 0, Some(0)).is_err(), "no `bl`");
    }
}
