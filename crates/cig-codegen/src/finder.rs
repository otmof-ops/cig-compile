// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! A character that is looked for in a text, sixteen bytes at a time (decision 0046).
//!
//! `t.replace("&", "&amp;")` mostly finds nothing, and gives the text it was given. The
//! runtime took some 40 cycles to say so, and 66 in a program that does more than that: for
//! the way there and back, for the kinds of three values, and for a search that is made for
//! long texts. What a program looks into is mostly a few words long.
//!
//! So a body looks for itself, by a function of its own behind its code
//! ([`crate::behind`]), the *finder*. A place where something is looked for is a call and
//! a comparison, however the search is made.
//!
//! **A byte below 128 is a character.** No longer one has such a byte in it, so a text
//! has the character wherever it has the byte.
//!
//! **No byte is read that isn't the text's own block's,** and none behind its end. The last
//! sixteen end where the text does. In front of a shorter one is its head, which is sixteen
//! bytes long, and what was found there is moved out of the answer.
//!
//! **It's written for each machine by itself.** The IR has nothing of sixteen bytes, and a
//! loop of eight at a time took twice as long.

use cig_native::{text, Arch};

use crate::backend::Made;
use crate::flint::{a64, x64};
use crate::ir::{types, Builder, Callee, Func, Signature, ADDRESS};

const SAID: i32 = text::SAID as i32;
const BYTES: i32 = text::BYTES as i32;

/// So many bytes are asked at once. A text's head is as long, on the machines that code is made
/// for. (The compiler itself may run on one whose addresses are shorter.)
const AT_ONCE: i32 = 16;
const _: () = assert!(!cfg!(target_pointer_width = "64") || BYTES == AT_ONCE);

/// What the finder says where the text has no such byte, and where it's so long that the
/// runtime is quicker, which looks at more bytes at a time.
pub(crate) const NOWHERE: i64 = -1;
pub(crate) const TOO_LONG: i64 = -2;

/// The longest text that it looks through.
const MOST: i32 = 384;

/// One in each byte of a word.
const ONES: i64 = 0x0101_0101_0101_0101;

/// `finder(text, byte)`: how many bytes of the text at the address are in front of the
/// first that is `byte`, or one of the two above. By the system's convention.
fn signature() -> Signature {
    Signature::new(&[ADDRESS, types::I64], &[types::I64])
}

/// The finder as the body `b` builds calls it.
pub(crate) fn import(b: &mut Builder) -> Func {
    let signature = b.import_signature(signature());
    b.import_function(Callee::Finder, signature)
}

/// The finder itself, for a machine. It has no frame, and calls nothing.
pub(crate) fn made(arch: Arch) -> Made {
    let code = match arch {
        Arch::X86_64 => for_x64(),
        Arch::Aarch64 => for_a64(),
    };
    Made {
        code,
        // The way back, and that a frame's size is a multiple of sixteen.
        frame_bytes: 16,
        calls: Vec::new(),
        stray: Vec::new(),
        faults: Vec::new(),
        second: None,
    }
}

/// The text's address is in `RDI`, and the byte in `RSI`.
fn for_x64() -> Vec<u8> {
    use x64::{Alu, Asm, Cc, Mem, Reg, Size::D, Size::Q, Xmm};
    let (text, byte) = (Reg::RDI, Reg::RSI);
    let (len, front, at) = (Reg::RAX, Reg::RCX, Reg::RDX);
    let (some, each) = (Xmm(0), Xmm(1));
    let mut asm = Asm::default();
    let behind = |base, index, disp| Mem {
        base,
        index: Some((index, 0)),
        disp,
    };
    // Bit by bit where the sixteen that `from` says have the byte, in `to`.
    let ask = |asm: &mut Asm, to: Reg, from: Mem| {
        asm.fload_whole(some, from);
        asm.same_bytes(some, each);
        asm.upper_bits(to, some);
    };
    asm.load(Q, len, Mem::at(text, SAID));
    asm.mov_i(front, ONES);
    asm.imul(byte, front);
    asm.fbits(each, byte);
    asm.low_halves(each, each);
    asm.shr(len, 1);
    asm.mov_i(front, AT_ONCE.into());
    asm.alu(Alu::Sub, Q, front, len);
    let long = asm.jcc_near(Cc::B, 0);
    ask(&mut asm, len, behind(text, len, BYTES - AT_ONCE));
    asm.shr_by_rcx(len);
    // The flags of a move by nothing are older ones.
    asm.test(D, len, len);
    let none = asm.jcc_near(Cc::E, 0);
    asm.lowest_bit(len, len);
    asm.ret();

    here(&mut asm, long);
    asm.alu_i(Alu::Cmp, Q, len, MOST);
    let too_long = asm.jcc_near(Cc::A, 0);
    asm.zero(at);
    let again = asm.code.len();
    ask(&mut asm, front, behind(text, at, BYTES));
    asm.test(D, front, front);
    let found = asm.jcc_near(Cc::Ne, 0);
    asm.alu_i(Alu::Add, Q, at, AT_ONCE);
    asm.lea(byte, Mem::at(at, AT_ONCE));
    asm.alu(Alu::Cmp, Q, byte, len);
    let back = again as i64 - (asm.code.len() as i64 + 2);
    asm.jcc_near(Cc::B, back as i8);
    asm.lea(at, Mem::at(len, -AT_ONCE));
    ask(&mut asm, front, behind(text, at, BYTES));
    asm.test(D, front, front);
    let found_last = asm.jcc_near(Cc::Ne, 0);
    here(&mut asm, none);
    asm.mov_i(len, NOWHERE);
    asm.ret();
    here(&mut asm, too_long);
    asm.mov_i(len, TOO_LONG);
    asm.ret();
    here(&mut asm, found);
    here(&mut asm, found_last);
    asm.lowest_bit(len, front);
    asm.alu(Alu::Add, Q, len, at);
    asm.ret();
    asm.code
}

/// The near jump whose byte lies at `from` goes on here.
fn here(asm: &mut x64::Asm, from: usize) {
    let on = asm.code.len() - from - 1;
    debug_assert!(on < 128, "{on}");
    asm.code[from] = on as u8;
}

/// The text's address is in `X0`, and the byte in `X1`.
fn for_a64() -> Vec<u8> {
    use a64::{Alu, Asm, Cc, Mem, Reg, Shift, Size::X, D};
    let (text, byte) = (Reg(0), Reg(1));
    let (len, last, at, bits, from) = (Reg(2), Reg(3), Reg(4), Reg(5), Reg(6));
    let (some, each) = (D(0), D(1));
    let mut asm = Asm::default();
    // Four bits for each of the sixteen bytes at `from`, `disp` on: where it is the byte.
    let ask = |asm: &mut Asm, disp: i32| {
        asm.load_whole(some, Mem::at(from, disp));
        asm.same_bytes(some, some, each);
        asm.four_bits_each(some, some);
        asm.bits(bits, some);
    };
    let away = |to: usize, from: usize| (to as i64 - from as i64) * 4;
    // Where jumps lie that go on further down, which is said once it is known.
    let (mut to_none, mut to_found) = (Vec::new(), Vec::new());
    asm.load(X, len, Mem::at(text, SAID));
    asm.each_byte(each, byte);
    asm.lsr_i(len, len, 1);
    // An empty one has sixteen bytes in front of it, more than a move has.
    to_none.push(asm.words.len());
    asm.cb(true, X, len, 0);
    asm.add_i(last, len, -i64::from(AT_ONCE));
    asm.cmp_i(X, len, AT_ONCE.into());
    let long = asm.words.len();
    asm.b_if(Cc::Hi, 0);
    asm.alu(Alu::Add, X, from, text, len);
    ask(&mut asm, BYTES - AT_ONCE);
    asm.neg(last, last);
    asm.lsl_i(last, last, 2);
    asm.lsr(bits, bits, last);
    to_none.push(asm.words.len());
    asm.cb(true, X, bits, 0);
    asm.turn(bits, bits);
    asm.zeros_above(bits, bits);
    asm.lsr_i(text, bits, 2);
    asm.ret();

    let its = asm.words.len();
    tell(&mut asm, long, |asm| asm.b_if(Cc::Hi, away(its, long)));
    asm.cmp_i(X, len, MOST.into());
    let too_long = asm.words.len();
    asm.b_if(Cc::Hi, 0);
    asm.constant(at, 0);
    let again = asm.words.len();
    asm.alu(Alu::Add, X, from, text, at);
    ask(&mut asm, BYTES);
    to_found.push(asm.words.len());
    asm.cb(false, X, bits, 0);
    asm.add_i(at, at, AT_ONCE.into());
    asm.cmp(X, at, last);
    let here = asm.words.len();
    asm.b_if(Cc::Lo, away(again, here));
    asm.mov(at, last);
    asm.alu(Alu::Add, X, from, text, at);
    ask(&mut asm, BYTES);
    to_found.push(asm.words.len());
    asm.cb(false, X, bits, 0);
    let none = asm.words.len();
    for from in to_none {
        let r = if from < long { len } else { bits };
        tell(&mut asm, from, |asm| asm.cb(true, X, r, away(none, from)));
    }
    asm.constant(text, NOWHERE as u64);
    asm.ret();
    let its = asm.words.len();
    tell(&mut asm, too_long, |asm| {
        asm.b_if(Cc::Hi, away(its, too_long))
    });
    asm.constant(text, TOO_LONG as u64);
    asm.ret();
    let found = asm.words.len();
    for from in to_found {
        tell(&mut asm, from, |asm| {
            asm.cb(false, X, bits, away(found, from))
        });
    }
    asm.turn(bits, bits);
    asm.zeros_above(bits, bits);
    asm.alu_moved(Alu::Add, X, text, at, bits, (Shift::Lsr, 2));
    asm.ret();
    asm.bytes()
}

/// The instruction at `at` is made once more, now that it is known where it goes.
fn tell(asm: &mut a64::Asm, at: usize, make: impl FnOnce(&mut a64::Asm)) {
    let mut one = a64::Asm::default();
    make(&mut one);
    asm.words[at] = one.words[0];
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Texts, and what is looked for in each. Every length up to five words, and those about
    /// the longest that is looked through, with the character nowhere, at each place, and at
    /// another one behind that; and beside it the bytes that a search is most likely to take
    /// for it.
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    fn asked() -> Vec<(Vec<u8>, u8)> {
        let mut random = crate::ir::random::Random::new(7);
        let mut all = Vec::new();
        for len in (0..=70).chain(MOST as usize - 2..=MOST as usize + 9) {
            for byte in [0, 1, 2, b'&', b'\n', b'\\', 127] {
                let like = [byte ^ 1, byte ^ 2, byte ^ 0x80, 0, 1, 0x80, 0xff];
                let like: Vec<u8> = like.into_iter().filter(|it| *it != byte).collect();
                for first in 0..=len {
                    let mut text: Vec<u8> = (0..len).map(|_| random.of(&like)).collect();
                    if let Some(at) = text.get_mut(first) {
                        *at = byte;
                        for more in &mut text[first + 1..] {
                            if random.percent(20) {
                                *more = byte;
                            }
                        }
                    }
                    all.push((text, byte));
                }
            }
        }
        all
    }

    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    fn place(text: &[u8], byte: u8) -> i64 {
        let at = text.iter().position(|it| *it == byte);
        match text.len() > MOST as usize {
            true => TOO_LONG,
            false => at.map_or(NOWHERE, |at| at as i64),
        }
    }

    /// The finder reads a text's block and nothing else: each text lies where a page begins
    /// that has nobody's in front of it, and then ends where one ends that has nobody's behind.
    /// Its head has the byte that is looked for, and says that each character is a byte or
    /// says nothing.
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    #[test]
    #[allow(unsafe_code)]
    fn it_says_where_the_first_is_and_reads_the_texts_block_alone() {
        const PAGE: usize = 1 << 16;
        let arch = Arch::host().expect("one of the two");
        let prot = libc::PROT_READ | libc::PROT_WRITE;
        // SAFETY: pages of this test's own. The one in the middle may be read and written.
        let page = unsafe {
            let how = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS;
            let at = libc::mmap(std::ptr::null_mut(), 3 * PAGE, libc::PROT_NONE, how, -1, 0);
            assert_ne!(at, libc::MAP_FAILED);
            let page = at.cast::<u8>().add(PAGE);
            assert_eq!(libc::mprotect(page.cast(), PAGE, prot), 0);
            page
        };
        let finder = crate::ir::held::Alone::new(made(arch), &signature()).expect("it is mapped");
        for (n, (text, byte)) in asked().into_iter().enumerate() {
            let said = (text.len() << 1 | n & 1) as u64;
            let mut block = u64::from_ne_bytes([byte; 8]).to_ne_bytes().to_vec();
            block.extend(said.to_ne_bytes());
            block.extend(&text);
            for from in [0, PAGE - block.len()] {
                // SAFETY: the block fits into the page, and nobody else has that.
                let at = unsafe {
                    let at = page.add(from);
                    at.copy_from_nonoverlapping(block.as_ptr(), block.len());
                    at
                };
                let gave = finder.gives(&[at as u64, u64::from(byte)]);
                assert_eq!(
                    gave as i64,
                    place(&text, byte),
                    "{byte} in {text:?}, {from}"
                );
            }
        }
    }

    /// Every body that looks for something has one.
    #[test]
    fn it_is_small() {
        for (arch, most) in [(Arch::X86_64, 176), (Arch::Aarch64, 192)] {
            let long = made(arch).code.len();
            assert!(long <= most, "{arch:?}: {long}");
        }
    }
}
