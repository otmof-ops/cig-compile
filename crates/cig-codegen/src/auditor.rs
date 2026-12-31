// SPDX-FileCopyrightText: 2027 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! In a build that audits itself: what lies in the places that own nothing.
//!
//! Such a build holds what the walk says of the registers to the frame, block by block. A function
//! with calls in place has some hundred registers, and nearly all of them are nobody's wherever one
//! looks. That nothing in their places owns memory is a load and an "or" for each, at every block:
//! half of what `cig-orchestrator`'s audited build was, which came to more than the 64 MiB that a
//! program may have.
//!
//! So a body asks for 64 of them with one call, by a function of its own behind its code
//! ([`crate::behind`]), the *auditor*. Like the keeper's, its convention leaves every register as it
//! was, and what it finds goes to the context, where the keeper puts what a helper gives.

use cig_native::layout::CONTEXT_LEFT;
use cig_native::value::{OWNS, SIZE, TAG};

use crate::ir::{types, Builder, Callee, Func, Function, IntCC, Signature, ADDRESS};

/// So many registers are asked with one call: a bit for each.
pub(crate) const AT_ONCE: u32 = u64::BITS;
const _: () = assert!(OWNS.is_power_of_two());

/// `auditor(ctx, from, which)`: the places begin at `from`, and `which` has a bit for each that is
/// asked. The tags there go to `ctx.left`, all in one by "or", with what that has already. If none
/// of them owns memory that is below [`OWNS`], which is a power of two and the first that does. And
/// if one does, it isn't.
fn signature() -> Signature {
    Signature::that_keeps_registers(&[ADDRESS, ADDRESS, types::I64])
}

/// The auditor as the body `b` builds calls it.
pub(crate) fn import(b: &mut Builder) -> Func {
    let signature = b.import_signature(signature());
    b.import_function(Callee::Auditor, signature)
}

/// The auditor itself.
pub(crate) fn function() -> Function {
    let mut b = Builder::new(signature());
    let [entry, again, on] = [(); 3].map(|()| b.create_block());
    let params = b.take_params(entry);
    let (ctx, left) = (params[0], CONTEXT_LEFT as i32);
    let from = b.declare_var(ADDRESS);
    let [which, all] = [(); 2].map(|()| b.declare_var(types::I64));
    b.switch_to_block(entry);
    b.def_var(from, params[1]);
    b.def_var(which, params[2]);
    let so_far = b.ins().load(types::I64, ctx, left);
    b.def_var(all, so_far);
    b.ins().jump(again, &[]);
    // The next one, as long as there is a bit for any.
    b.switch_to_block(again);
    let (at, rest) = (b.use_var(from), b.use_var(which));
    let tag = b.ins().load(types::I8, at, TAG as i32);
    let tag = b.ins().uextend(types::I64, tag);
    let one = b.ins().iconst(types::I64, 1);
    let is = b.ins().band(rest, one);
    let whole = b.ins().ineg(is);
    let tag = b.ins().band(tag, whole);
    let so_far = b.use_var(all);
    let so_far = b.ins().bor(so_far, tag);
    b.def_var(all, so_far);
    let at = b.ins().iadd_imm_s(at, SIZE as i64);
    b.def_var(from, at);
    let rest = b.ins().ushr_imm_u(rest, 1);
    b.def_var(which, rest);
    let more = b.ins().icmp_imm_s(IntCC::NotEqual, rest, 0);
    b.ins().brif(more, again, on);
    b.switch_to_block(on);
    let so_far = b.use_var(all);
    b.ins().store(so_far, ctx, left);
    b.ins().return_(&[]);
    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::interpret::{run, World};
    use cig_native::value::TAG_COUNT;

    /// A context and a frame behind it.
    struct Memory(Vec<u8>);

    impl World for Memory {
        fn load(&mut self, at: u64, n: u32) -> Result<u64, String> {
            let bytes = self.0.get(at as usize..at as usize + n as usize);
            let bytes = bytes.ok_or_else(|| format!("nothing lies at {at}"))?;
            Ok(bytes
                .iter()
                .rev()
                .fold(0, |v, byte| v << 8 | u64::from(*byte)))
        }

        fn store(&mut self, at: u64, n: u32, v: u64) -> Result<(), String> {
            assert_eq!((at, n), (CONTEXT_LEFT as u64, 8), "it writes nothing else");
            self.0[at as usize..at as usize + 8].copy_from_slice(&v.to_le_bytes());
            Ok(())
        }

        fn call(&mut self, callee: Callee, _: &[u64]) -> Result<Vec<u64>, String> {
            Err(format!("it calls {callee:?}"))
        }

        fn call_at(&mut self, at: u64, _: &[u64]) -> Result<Vec<u64>, String> {
            Err(format!("it calls what lies at {at}"))
        }
    }

    /// It says that something is owned exactly where one of those that it's asked for owns something,
    /// and reads nothing behind the last of them. What the frame has beside the tags is anything.
    #[test]
    fn it_finds_what_owns_memory_among_those_it_is_asked_for() {
        const FRAME: usize = 1 << 10;
        let f = function();
        f.check().expect("a function");
        let mut random = crate::ir::random::Random::new(11);
        let (mut found, mut none) = (0, 0);
        for turn in 0..4_000 {
            let many = 1 + random.below(AT_ONCE as usize);
            let mut memory = Memory(vec![0xff; FRAME + many * SIZE]);
            let before = random.below(OWNS as usize) as u64;
            memory.0[CONTEXT_LEFT..CONTEXT_LEFT + 8].copy_from_slice(&before.to_le_bytes());
            // Mostly nothing owns any, and now and then one that nobody asks for does.
            let owner = (turn % 3 != 0).then(|| random.below(many));
            for r in 0..many {
                let owns = owner == Some(r);
                let tag = match owns {
                    true => OWNS as usize + random.below((TAG_COUNT - OWNS) as usize),
                    false => random.below(OWNS as usize),
                };
                memory.0[FRAME + r * SIZE + TAG] = tag as u8;
            }
            let bits = u64::MAX >> (AT_ONCE as usize - many);
            let mut which = (random.word() | random.word()) & bits;
            if turn % 5 == 0 {
                which = bits;
            }
            // The last one that is asked for ends the frame.
            which |= 1 << (many - 1);
            let is = owner.is_some_and(|r| which >> r & 1 != 0);
            let gives = run(&f, &[0, FRAME as u64, which], &mut memory, &mut 10_000);
            assert_eq!(gives, Ok(Vec::new()), "{which:#x} of {many}");
            let left = memory.load(CONTEXT_LEFT as u64, 8).expect("the context's");
            assert_eq!(left >= u64::from(OWNS), is, "{which:#x}, {owner:?}: {left}");
            assert_eq!(left & before, before, "what was there already");
            *if is { &mut found } else { &mut none } += 1;
        }
        assert!(found > 1_000 && none > 1_000, "{found} and {none}");
    }
}
