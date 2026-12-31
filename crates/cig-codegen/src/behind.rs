// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What lies behind a body's code: the functions that it calls by their names.
//!
//! `cig` maps the bodies of a script one by one, so a body reaches nothing outside its own
//! bytes. Each has what it calls for itself, and what it doesn't call it hasn't got.

use cig_native::Arch;

use crate::backend::{self, Backend, Made};
use crate::ir::{Callee, Function};
use crate::{auditor, finder, keeper};

/// Those that a body may have, compiled for one machine.
pub(crate) struct Behind(Vec<(Callee, Made)>);

impl Behind {
    /// With the auditor among them where a body `audits` itself.
    pub fn new(back_end: &dyn Backend, audits: bool) -> Result<Behind, String> {
        let alone = |f: &Function| {
            let made = back_end.compile_to_keep(f)?;
            match made.calls.is_empty() && made.stray.is_empty() && made.faults.is_empty() {
                true => Ok(made),
                false => Err("who lies behind a body calls none, and cannot fault".to_string()),
            }
        };
        let mut all = vec![
            (Callee::Keeper, alone(&keeper::function())?),
            (Callee::Finder, finder::made(back_end.arch())),
        ];
        if audits {
            all.push((Callee::Auditor, alone(&auditor::function())?));
        }
        Ok(Behind(all))
    }

    /// A body, with those behind it that it calls.
    pub fn join(&self, arch: Arch, mut body: Made) -> Result<Made, String> {
        if body.calls.is_empty() {
            return Ok(body);
        }
        let is_called = |of: Callee| body.calls.iter().any(|call| call.to == of);
        let its: Vec<_> = self.0.iter().filter(|(of, _)| is_called(*of)).collect();
        let pieces = its.iter().map(|(_, made)| (&made.code[..], &[][..]));
        let pieces = std::iter::once((&body.code[..], &body.calls[..])).chain(pieces);
        let place = |_, to| its.iter().position(|(of, _)| *of == to).map(|n| n + 1);
        let (code, _) = backend::join(arch, arch.code_align() as usize, pieces, place)?;
        // None of them calls another.
        let most = its.iter().map(|(_, made)| made.frame_bytes).max();
        body.code = code;
        body.calls.clear();
        body.frame_bytes += most.unwrap_or(0);
        Ok(body)
    }

    #[cfg(test)]
    pub fn one(&self, of: Callee) -> &Made {
        let mut all = self.0.iter();
        &all.find(|(it, _)| *it == of).expect("one of them").1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cranelift::Cranelift;
    use crate::ir::{types, Builder, Func, Signature, ADDRESS};

    /// A body of nothing but calls of these.
    fn calling(back_end: &dyn Backend, all: &[Callee]) -> Made {
        back_end.compile(&that_calls(all)).expect("compiles")
    }

    fn that_calls(all: &[Callee]) -> Function {
        let mut b = Builder::new(Signature::new(&[ADDRESS], &[]));
        let entry = b.create_block();
        let ctx = b.take_params(entry)[0];
        b.switch_to_block(entry);
        for of in all {
            let what = match of {
                Callee::Finder => b.ins().iconst(types::I64, 38),
                _ => keeper::what(&mut b, 16, 7),
            };
            if *of == Callee::Auditor {
                let auditor = auditor::import(&mut b);
                b.ins().call(auditor, &[ctx, ctx, what]);
                continue;
            }
            let func: Func = match of {
                Callee::Keeper => keeper::import(&mut b),
                Callee::Finder => finder::import(&mut b),
                other => {
                    let nobodys = Signature::new(&[ADDRESS, types::I64], &[]);
                    let nobodys = b.import_signature(nobodys);
                    b.import_function(*other, nobodys)
                }
            };
            b.ins().call(func, &[ctx, what]);
        }
        b.ins().return_(&[]);
        b.finish()
    }

    /// Where the call goes whose four bytes are at `at`, as the machine reads it.
    fn goes_to(arch: Arch, code: &[u8], at: usize) -> usize {
        let word = i32::from_le_bytes(code[at..at + 4].try_into().unwrap());
        let to = match arch {
            // From the end of the four bytes that say how far.
            Arch::X86_64 => at as i64 + 4 + i64::from(word),
            // `bl`, 26 bits of words from the instruction itself.
            Arch::Aarch64 => {
                assert_eq!(word as u32 >> 26, 0b10_0101);
                at as i64 + i64::from(word << 6 >> 6) * 4
            }
        };
        to as usize
    }

    #[test]
    fn a_body_calls_those_that_lie_behind_it_and_has_no_others() {
        let (keeper, finder, auditor) = (Callee::Keeper, Callee::Finder, Callee::Auditor);
        for arch in [Arch::X86_64, Arch::Aarch64] {
            let back_end = Cranelift::new(arch, true).expect("a target");
            let behind = Behind::new(&back_end, true).expect("all three");
            for all in [
                &[keeper][..],
                &[finder],
                &[finder, keeper, finder],
                &[auditor, finder, auditor],
            ] {
                let body = calling(&back_end, all);
                let calls = body.calls.clone();
                let (len, frame) = (body.code.len(), body.frame_bytes);
                assert_eq!(calls.len(), all.len(), "{arch:?} {all:?}");
                let made = behind.join(arch, body).expect("joined");
                let mut long = len;
                for of in [keeper, finder, auditor]
                    .into_iter()
                    .filter(|of| all.contains(of))
                {
                    let its = &behind.one(of).code;
                    let from = long.next_multiple_of(arch.code_align() as usize);
                    long = from + its.len();
                    assert_eq!(&made.code[from..long], &its[..], "{arch:?} {of:?}");
                    for call in calls.iter().filter(|call| call.to == of) {
                        let to = goes_to(arch, &made.code, call.offset as usize);
                        assert_eq!(to, from, "{arch:?} {of:?}");
                    }
                }
                assert_eq!(made.code.len(), long, "{arch:?} {all:?}");
                let its = |of: &Callee| behind.one(*of).frame_bytes;
                let most = all.iter().map(its).max().unwrap_or(0);
                assert_eq!(made.frame_bytes, frame + most, "{arch:?} {all:?}");
            }
            // A body has no other function to call, and one that ships has no auditor.
            let other = calling(&back_end, &[Callee::Unit(0)]);
            assert!(behind.join(arch, other).is_err(), "{arch:?}");
            let ships = Behind::new(&back_end, false).expect("two");
            let audits = calling(&back_end, &[auditor]);
            assert!(ships.join(arch, audits).is_err(), "{arch:?}");
        }
    }
}
