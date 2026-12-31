// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! Build the section: an entry wrapper for each body, then every body
//! and every entry one behind the other, each call told where what it
//! calls lies.
//!
//! Each specialization is two functions: its body, and the entry that
//! calls it. Every body comes first, in the order of (module index,
//! row), then every entry in the same order. An entry's offset is what
//! [`cig_native::Entry::offset`] names.

use std::collections::BTreeMap;

use cig_native::{Arch, Entry, Section, Ty as NTy};
use cigscript::lower::cir::ir::FuncId;

use crate::backend::{self, Backend, Made};
use crate::ir::{types, Builder, Callee, IntCC, Signature, ADDRESS};
use crate::lower::LowerOutput;
use crate::qualify::Scalar;
use crate::{Error, SpecKey};

/// Assemble the section from already-compiled bodies.
///
/// - `index` maps CIR `FuncId` to the bytecode module's function
///   index (entries carry this).
/// - `module` is the module's BLAKE3.
/// - `back_end` makes the code, for the section's machine.
/// - `compiled` is the per-spec lowering output, in the order
///   specializations should appear.
pub fn assemble(
    index: &BTreeMap<FuncId, u32>,
    module: [u8; 32],
    back_end: &dyn Backend,
    mut compiled: Vec<(SpecKey, LowerOutput)>,
) -> Result<(Section, Vec<SpecKey>), Error> {
    // By (module index, row): the order the section's entry table has.
    compiled.sort_by(|a, b| {
        let ai = index.get(&a.0 .0).copied().unwrap_or(u32::MAX);
        let bi = index.get(&b.0 .0).copied().unwrap_or(u32::MAX);
        (ai, &a.0 .1).cmp(&(bi, &b.0 .1))
    });

    // Compile each entry wrapper.
    let mut wrappers = Vec::with_capacity(compiled.len());
    for (key, out) in &compiled {
        wrappers.push(entry_wrapper(back_end, key, &out.signature)?);
    }

    // Every body, in the order they were given, then every entry. A body's
    // call is of the body its number names, an entry's is of its own body.
    let arch = back_end.arch();
    let align = match arch {
        Arch::X86_64 => 1,
        Arch::Aarch64 => 4,
    };
    let align = back_end.round().max(align);
    let bodies: BTreeMap<&SpecKey, usize> = compiled
        .iter()
        .enumerate()
        .map(|(i, (key, _))| (key, i))
        .collect();
    let place = |piece: usize, to: Callee| match (piece.checked_sub(compiled.len()), to) {
        (Some(entry), _) => Some(entry),
        (None, Callee::Unit(n)) => {
            let callee = compiled[piece].1.callees.get(n as usize)?;
            bodies.get(callee).copied()
        }
        (None, Callee::Keeper | Callee::Finder | Callee::Auditor) => None,
    };
    let all = compiled.iter().map(|(_, out)| &out.made).chain(&wrappers);
    let pieces = all.map(|made| (&made.code[..], &made.calls[..]));
    let joined = backend::join(arch, align, pieces, place);
    let (code, starts) = joined.map_err(|what| match compiled.first() {
        Some((key, _)) => Error::StrayReloc {
            at: key.clone(),
            what,
        },
        None => Error::Format(cig_native::FormatError::TooShort { len: 0 }),
    })?;
    let entry_offsets = &starts[compiled.len()..];

    // Build entries table.
    let mut section_entries = Vec::with_capacity(compiled.len());
    for (i, (key, out)) in compiled.iter().enumerate() {
        let func_idx = *index.get(&key.0).ok_or_else(|| {
            Error::Format(cig_native::FormatError::EntryOutsideCode {
                at: i,
                offset: 0,
                code_len: 0,
            })
        })?;
        // The row's types and the result's, as the language has them:
        // the VM tests arguments against the one and makes the result's
        // value by the other.
        let args: Vec<NTy> = key
            .1
             .0
            .iter()
            .map(|t| Scalar::from_ty(*t).map(Scalar::as_native))
            .collect::<Option<_>>()
            .ok_or_else(|| Error::Codegen {
                at: key.clone(),
                message: "a row type is not scalar".into(),
            })?;
        let ret_ty = out.ret.as_native();
        // The entry's offset in the code blob: section's entry
        // offset table points at the entry wrapper (not the body).
        let offset = u32::try_from(entry_offsets[i]).map_err(|_| {
            Error::Format(cig_native::FormatError::TooMany {
                what: "bytes of code",
                count: entry_offsets[i],
            })
        })?;
        section_entries.push(Entry {
            func: func_idx,
            offset,
            args,
            ret: ret_ty,
        });
    }
    // Entries must be sorted by function, then by argument types; the
    // sort we did on `compiled` ensures that if the index is
    // monotonic in func_id. We re-sort defensively.
    section_entries.sort_by(|a, b| (a.func, &a.args).cmp(&(b.func, &b.args)));

    // The sites of every function, one after another: each function
    // was compiled with the count of those before it (`site_base`), so
    // the index its code leaves with is its site's place in this table.
    let mut all_sites = Vec::new();
    for (_, out) in &compiled {
        all_sites.extend(out.sites.iter().cloned());
    }

    let section = Section {
        arch,
        module,
        code,
        entries: section_entries,
        sites: all_sites,
        bodies: Vec::new(),
        rule: cig_native::Rule::None,
    };
    // Check the section is well-formed.
    let _ = section.to_bytes().map_err(Error::Format)?;

    let keys: Vec<SpecKey> = compiled.into_iter().map(|(k, _)| k).collect();
    Ok((section, keys))
}

/// The entry wrapper for one body, compiled: the only call in it is of that
/// body.
///
/// Signature: `extern "C" fn(ctx: *mut Context, args: *const u64, ret: *mut u64) -> u32`.
fn entry_wrapper(back_end: &dyn Backend, key: &SpecKey, callee: &Signature) -> Result<Made, Error> {
    let mut b = Builder::new(Signature::new(&[ADDRESS; 3], &[types::I32]));
    let entry = b.create_block();
    let params = b.take_params(entry);
    let (ctx, args_ptr, ret_ptr) = (params[0], params[1], params[2]);
    b.switch_to_block(entry);

    // Each argument is a slot of 64 bits.
    let mut call_args = vec![ctx];
    for (i, ty) in callee.params.iter().skip(1).enumerate() {
        let at = i as i32 * 8;
        let raw = b.ins().load(types::I64, args_ptr, at);
        call_args.push(match *ty {
            types::F64 => b.ins().bitcast(types::F64, raw),
            _ => raw,
        });
    }
    let sig = b.import_signature(callee.clone());
    let func = b.import_function(Callee::Unit(0), sig);
    let results = b.ins().call(func, &call_args);
    let (status, value) = (results[0], results[1]);

    // On status 0, store the value into *ret.
    let ok = b.create_block();
    let done = b.create_block();
    let is_zero = b.ins().icmp_imm_s(IntCC::Equal, status, 0);
    b.ins().brif(is_zero, ok, done);
    b.switch_to_block(ok);
    b.ins().store(value, ret_ptr, 0);
    b.ins().jump(done, &[]);
    b.switch_to_block(done);
    b.ins().return_(&[status]);

    let made = back_end.compile_to_keep(&b.finish());
    let made = made.map_err(|e| Error::Codegen {
        at: key.clone(),
        message: format!("entry wrapper: {e}"),
    })?;
    if let Some(what) = made.stray.first() {
        return Err(Error::StrayReloc {
            at: key.clone(),
            what: what.clone(),
        });
    }
    if !made.faults.is_empty() {
        return Err(Error::Trap {
            at: key.clone(),
            what: format!("{:?}", made.faults),
        });
    }
    Ok(made)
}
