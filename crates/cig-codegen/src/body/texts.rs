// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! What machine code does with a text ([`cig_native::text`], decision 0027): it
//! compares two where they lie, and puts one that stands in the program into a
//! register.
//!
//! **A text that stands in the program is compared with its bytes as numbers in
//! the code.** Its length is known, so what is read of the other one is: the
//! length, and the last eight bytes, or four, two or one. Those of a short text
//! reach back over the length in front of it, which has been compared by then,
//! and never over the end.
//!
//! **Any other two are compared a word at a time,** from the end: most texts of
//! one length that differ do so in their last word, and one word is all there is
//! of a text of eight bytes or fewer.
//!
//! **Two values that own memory** are equal when they are one block. Where they
//! are not, two functions are never equal, two texts when their bytes are, and
//! what is in two lists or two maps is the runtime's to compare.

use cig_native::text;

use super::*;

pub(super) const SAID: i32 = text::SAID as i32;
/// The bit beside a text's length that says each character is one byte.
pub(super) const ONE_BYTE: i64 = text::ONE_BYTE as i64;
/// Where the bytes of a text begin on the 64-bit machines that this makes code
/// for, whatever machine it runs on.
pub(super) const BYTES: i32 = 16;
const ROW_CONSTS: i32 = cig_native::layout::FUNCTION_CONSTS as i32;
const _: () = {
    // The two words are side by side, the length in the first of them: bytes
    // read back from a text's end are the length's where they are not its own.
    assert!(SAID == 8);
    assert!(!cfg!(target_pointer_width = "64") || text::BYTES as i32 == BYTES);
    assert!(text::ONE_BYTE == 1);
    assert!(ROW_CONSTS == 16);
};

/// The longest text that is compared with its bytes in the code: four words.
/// A longer one is compared where it lies, as a text nobody knows.
const IN_THE_CODE: usize = 32;

/// How an operand of a comparison is known: the constant that a register was
/// given in the same block.
pub(super) fn known_text(f: &BcFunction, k: Option<u32>) -> Option<&str> {
    match f.constants.get(k? as usize) {
        Some(Constant::Str(text)) => Some(text.as_str()),
        _ => None,
    }
}

/// The bytes of `text`, which stand in the code, are put where the bytes of the text at `at`
/// begin.
pub(super) fn puts(b: &mut Builder, at: Value, text: &[u8]) {
    let (mut rest, mut far) = (text, BYTES);
    while !rest.is_empty() {
        let (ty, len) = match rest.len() {
            8.. => (types::I64, 8),
            4.. => (types::I32, 4),
            _ => (types::I8, 1),
        };
        let (own, more) = rest.split_at(len);
        let word = own
            .iter()
            .rev()
            .fold(0u64, |word, byte| word << 8 | u64::from(*byte));
        let word = b.ins().iconst(ty, word as i64);
        b.ins().store(word, at, far);
        (rest, far) = (more, far + len as i32);
    }
}

/// The bytes of the text at `from`, `len` of them and no more than fifteen, are put where the
/// bytes of the text at `to` begin, and none behind them. What is written in two or three
/// parts goes over some twice.
pub(super) fn copies(b: &mut Builder, from: Value, to: Value, len: Value) {
    let [few, more, four, eight, on] = [(); 5].map(|()| b.create_block());
    let is = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, len, 4);
    b.ins().brif(is, few, more);
    let ends = |b: &mut Builder| (b.ins().iadd(from, len), b.ins().iadd(to, len));
    b.switch_to_block(few);
    let first = b.ins().load(types::I8, from, BYTES);
    b.ins().store(first, to, BYTES);
    let half = b.ins().ushr_imm_u(len, 1);
    let (p, q) = (b.ins().iadd(from, half), b.ins().iadd(to, half));
    let middle = b.ins().load(types::I8, p, BYTES);
    b.ins().store(middle, q, BYTES);
    let (p, q) = ends(b);
    let last = b.ins().load(types::I8, p, BYTES - 1);
    b.ins().store(last, q, BYTES - 1);
    b.ins().jump(on, &[]);
    b.switch_to_block(more);
    let is = b.ins().icmp_imm_s(IntCC::UnsignedLessThan, len, 8);
    b.ins().brif(is, four, eight);
    for (block, ty, wide) in [(four, types::I32, 4), (eight, types::I64, 8)] {
        b.switch_to_block(block);
        let first = b.ins().load(ty, from, BYTES);
        let (p, q) = ends(b);
        let last = b.ins().load(ty, p, BYTES - wide);
        b.ins().store(first, to, BYTES);
        b.ins().store(last, q, BYTES - wide);
        b.ins().jump(on, &[]);
    }
    b.switch_to_block(on);
}

/// Whether a comparison with `text` has its bytes in the code.
pub(super) fn is_in_the_code(text: &str) -> bool {
    text.len() <= IN_THE_CODE
}

/// The bytes of a text of `len` bytes that say whether it is `text`, from the
/// last ones on: how many are read, how far from its block's start, and what
/// they are where it is. Those before a short text are the length's upper ones,
/// which are zero.
fn parts(text: &[u8]) -> Vec<(u32, i32, u64)> {
    let len = text.len();
    let word = |from: isize, bytes: usize| {
        let at = |i: usize| usize::try_from(from + i as isize).ok();
        let byte = |i: usize| at(i).and_then(|at| text.get(at)).copied().unwrap_or(0);
        (0..bytes).fold(0u64, |word, i| word | u64::from(byte(i)) << (8 * i))
    };
    let last = match len {
        0 => return Vec::new(),
        1 => 1,
        2 => 2,
        3 | 4 => 4,
        _ => 8,
    };
    let from = len as isize - last as isize;
    let mut parts = vec![(last as u32, BYTES + from as i32, word(from, last))];
    let words = (0..len.saturating_sub(8)).step_by(8);
    parts.extend(words.map(|from| (8, BYTES + from as i32, word(from as isize, 8))));
    parts
}

/// Whether the text at `at` is `text`: to `no` as soon as it can't be.
pub(super) fn is_the_text(b: &mut Builder, at: Value, text: &str, no: Block) -> Value {
    let said = b.ins().load(types::I64, at, SAID);
    let said = b.ins().bor_imm_s(said, text::ONE_BYTE as i64);
    let len = (text.len() << 1 | text::ONE_BYTE) as i64;
    let same = b.ins().icmp_imm_s(IntCC::Equal, said, len);
    has_the_bytes(b, at, text, same, no)
}

/// Whether the text at `at` begins with `text`: to `no` as soon as it can't.
pub(super) fn begins_with(b: &mut Builder, at: Value, text: &str, no: Block) -> Value {
    let said = b.ins().load(types::I64, at, SAID);
    let len = (text.len() << 1) as i64;
    let is_long = b
        .ins()
        .icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, said, len);
    has_the_bytes(b, at, text, is_long, no)
}

/// Whether [`ends_with`] can say of a text that it ends with `text`, which has eight bytes at
/// the most, and none that is 0 or 1.
pub(super) fn is_read_from_the_end(text: &str) -> bool {
    matches!(text.len(), 1..=8) && text.bytes().all(|byte| byte > 1)
}

/// Whether the text at `at` ends with `text`. What is in front of a text that is shorter are
/// upper bytes of its length, or all of that, and those are 0 or 1: so nobody asks how long it
/// is.
pub(super) fn ends_with(b: &mut Builder, at: Value, text: &str) -> Value {
    let said = b.ins().load(types::I64, at, SAID);
    let len = b.ins().ushr_imm_u(said, 1);
    let end = b.ins().iadd(at, len);
    let bytes = text.len() as i32;
    let has = match bytes {
        1 => {
            let byte = b.ins().load(types::I8, end, BYTES - 1);
            b.ins().uextend(types::I64, byte)
        }
        2 => b.ins().uload16(end, BYTES - 2),
        4 => b.ins().uload32(end, BYTES - 4),
        _ => {
            let word = b.ins().load(types::I64, end, BYTES - 8);
            b.ins().ushr_imm_u(word, i64::from(64 - 8 * bytes))
        }
    };
    let want = text
        .bytes()
        .rev()
        .fold(0, |word, byte| word << 8 | u64::from(byte));
    let want = b.ins().iconst(types::I64, want as i64);
    b.ins().icmp(IntCC::Equal, has, want)
}

/// Where `fits`, whether the text at `at`, which is as long as `text` or longer, has the bytes
/// of that one where it begins.
fn has_the_bytes(b: &mut Builder, at: Value, text: &str, fits: Value, no: Block) -> Value {
    let on_if = |b: &mut Builder, yes: Value| {
        let on = b.create_block();
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(yes, on, no);
        b.switch_to_block(on);
    };
    let mut same = fits;
    for (bytes, offset, want) in parts(text.as_bytes()) {
        on_if(b, same);
        let has = match bytes {
            1 => {
                let byte = b.ins().load(types::I8, at, offset);
                b.ins().uextend(types::I64, byte)
            }
            2 => b.ins().uload16(at, offset),
            4 => b.ins().uload32(at, offset),
            _ => b.ins().load(types::I64, at, offset),
        };
        let want = b.ins().iconst(types::I64, want as i64);
        same = b.ins().icmp(IntCC::Equal, has, want);
    }
    same
}

/// The two texts whose blocks are at `p` and `q`, which are not one: on in `yes`
/// when they say the same, and in `no` when not.
pub(super) fn say_the_same(b: &mut Builder, p: Value, q: Value, (yes, no): (Block, Block)) {
    let on_if = |b: &mut Builder, go: Value, other: Block| {
        let on = b.create_block();
        if b.is_cold() {
            b.set_cold_block(on);
        }
        b.ins().brif(go, on, other);
        b.switch_to_block(on);
    };
    let one_byte = text::ONE_BYTE as i64;
    let said = |b: &mut Builder, at: Value| {
        let said = b.ins().load(types::I64, at, SAID);
        b.ins().bor_imm_s(said, one_byte)
    };
    let (theirs, said) = (said(b, q), said(b, p));
    let same = b.ins().icmp(IntCC::Equal, said, theirs);
    on_if(b, same, no);
    let some = b.ins().icmp_imm_s(IntCC::NotEqual, said, one_byte);
    on_if(b, some, yes);
    // The eight bytes in front of the end.
    let len = b.ins().ushr_imm_u(said, 1);
    let (pe, qe) = (b.ins().iadd(p, len), b.ins().iadd(q, len));
    let (x, y) = [pe, qe]
        .map(|end| b.ins().load(types::I64, end, BYTES - 8))
        .into();
    let same = b.ins().icmp(IntCC::Equal, x, y);
    on_if(b, same, no);
    let long = b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, len, 8);
    on_if(b, long, yes);
    // The words before them, from the first one.
    let from = b.declare_var(ADDRESS);
    let zero = b.ins().iconst(ADDRESS, 0);
    b.def_var(from, zero);
    let word = b.create_block();
    if b.is_cold() {
        b.set_cold_block(word);
    }
    b.ins().jump(word, &[]);
    b.switch_to_block(word);
    let i = b.use_var(from);
    let (px, qx) = (b.ins().iadd(p, i), b.ins().iadd(q, i));
    let (x, y) = [px, qx]
        .map(|at| b.ins().load(types::I64, at, BYTES))
        .into();
    let same = b.ins().icmp(IntCC::Equal, x, y);
    on_if(b, same, no);
    let i = b.use_var(from);
    let next = b.ins().iadd_imm_s(i, 8);
    b.def_var(from, next);
    let left = b.ins().isub(len, next);
    let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 8);
    b.ins().brif(more, word, yes);
}

impl Emit<'_> {
    /// Whether register `r` holds the text `text`.
    pub(super) fn is_text(&mut self, b: &mut Builder, r: u32, text: &str) -> Value {
        let out = b.declare_var(types::I8);
        let (no, done) = (b.create_block(), b.create_block());
        b.set_cold_block(no);
        if b.is_cold() {
            b.set_cold_block(done);
        }
        let is_one = self.tag_is(b, r, value::STR);
        self.only_if(b, is_one, no);
        let at = self.bits(b, r);
        let said = b.ins().load(types::I64, at, SAID);
        let said = b.ins().bor_imm_s(said, text::ONE_BYTE as i64);
        let len = (text.len() << 1 | text::ONE_BYTE) as i64;
        let mut same = b.ins().icmp_imm_s(IntCC::Equal, said, len);
        for (bytes, offset, want) in parts(text.as_bytes()) {
            self.only_if(b, same, no);
            let has = match bytes {
                1 => {
                    let byte = b.ins().load(types::I8, at, offset);
                    b.ins().uextend(types::I64, byte)
                }
                2 => b.ins().uload16(at, offset),
                4 => b.ins().uload32(at, offset),
                _ => b.ins().load(types::I64, at, offset),
            };
            let want = b.ins().iconst(types::I64, want as i64);
            same = b.ins().icmp(IntCC::Equal, has, want);
        }
        b.def_var(out, same);
        b.ins().jump(done, &[]);
        b.switch_to_block(no);
        let false_ = b.ins().iconst(types::I8, 0);
        b.def_var(out, false_);
        b.ins().jump(done, &[]);
        b.switch_to_block(done);
        b.use_var(out)
    }

    /// The operand of the comparison `d` that is a text of the program, whose
    /// bytes are in the code, and the register that is the other one.
    pub(super) fn text_beside(&self, d: &DecodedInstr) -> Option<(&'_ str, u32)> {
        let is = self.written.get(&d.pc)?.is;
        let (first, second) = match d.op {
            Op::EQ | Op::EQK => (d.b_u, d.c),
            _ => (d.a, d.b_u),
        };
        let known = |at: usize| known_text(self.f, is[at]).filter(|text| is_in_the_code(text));
        match (known(0), known(1)) {
            (_, Some(text)) => Some((text, first)),
            (Some(text), None) => Some((text, second)),
            (None, None) => None,
        }
    }

    /// `eq`, `eqk`, `eqj` or `nej` of a register with a text of the program.
    pub(super) fn compare_with_a_text(
        &mut self,
        b: &mut Builder,
        d: &DecodedInstr,
    ) -> Result<(), String> {
        let (pc, next) = (d.pc, d.pc + d.width);
        let (text, other) = self.text_beside(d).ok_or("a comparison with no text")?;
        let text = text.to_string();
        let holds = match self.operand(b, pc, other) {
            Opd::Reg(r) => self.is_text(b, r, &text),
            // What is known to own no memory is no text.
            _ => b.ins().iconst(types::I8, 0),
        };
        let join = b.create_block();
        if matches!(d.op, Op::EQJ | Op::NEJ) {
            let jumps = match d.op {
                Op::NEJ => b.ins().bxor_imm_s(holds, 1),
                _ => holds,
            };
            self.branch(b, d, jumps, join)?;
            b.switch_to_block(join);
            return Ok(());
        }
        let fb = b.create_block();
        let v = b.ins().uextend(types::I64, holds);
        self.over(b, pc, d.a, fb);
        self.write(b, pc, next, d.a, Opd::Bool(v));
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }

    /// Two values of which one owns memory at least, in the registers `p` and
    /// `q` with the tags `tp` and `tq`: on in `yes` when they are equal and in
    /// `no` when not. To `fb` with two lists or two maps that are not one.
    pub(super) fn owners_equal(
        &mut self,
        b: &mut Builder,
        ((p, tp), (q, tq)): ((u32, Value), (u32, Value)),
        (yes, no, fb): (Block, Block, Block),
    ) {
        // A kind is never equal to another.
        let alike = b.ins().icmp(IntCC::Equal, tp, tq);
        self.only_if(b, alike, no);
        let (p, q) = (self.bits(b, p), self.bits(b, q));
        let two = b.ins().icmp(IntCC::NotEqual, p, q);
        self.only_if(b, two, yes);
        let texts = b.create_block();
        let others = b.create_block();
        b.set_cold_block(others);
        if b.is_cold() {
            b.set_cold_block(texts);
        }
        let is_text = b.ins().icmp_imm_s(IntCC::Equal, tp, i64::from(value::STR));
        b.ins().brif(is_text, texts, others);
        b.switch_to_block(others);
        let holds = self.one_of(b, tp, (value::LIST, value::MAP));
        b.ins().brif(holds, fb, no);
        b.switch_to_block(texts);
        self.texts_equal(b, p, q, (yes, no));
    }

    /// The two texts whose blocks are at `p` and `q`: on in `yes` when they say
    /// the same, and in `no` when not.
    fn texts_equal(&mut self, b: &mut Builder, p: Value, q: Value, (yes, no): (Block, Block)) {
        let one_byte = text::ONE_BYTE as i64;
        let said = |b: &mut Builder, at: Value| {
            let said = b.ins().load(types::I64, at, SAID);
            b.ins().bor_imm_s(said, one_byte)
        };
        let (theirs, said) = (said(b, q), said(b, p));
        let same = b.ins().icmp(IntCC::Equal, said, theirs);
        self.only_if(b, same, no);
        let some = b.ins().icmp_imm_s(IntCC::NotEqual, said, one_byte);
        self.only_if(b, some, yes);
        // The eight bytes in front of the end.
        let len = b.ins().ushr_imm_u(said, 1);
        let (pe, qe) = (b.ins().iadd(p, len), b.ins().iadd(q, len));
        let (x, y) = [pe, qe]
            .map(|end| b.ins().load(types::I64, end, BYTES - 8))
            .into();
        let same = b.ins().icmp(IntCC::Equal, x, y);
        self.only_if(b, same, no);
        let long = b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, len, 8);
        self.only_if(b, long, yes);
        // The words before them, from the first one.
        let from = b.declare_var(ADDRESS);
        let zero = b.ins().iconst(ADDRESS, 0);
        b.def_var(from, zero);
        let word = b.create_block();
        if b.is_cold() {
            b.set_cold_block(word);
        }
        b.ins().jump(word, &[]);
        b.switch_to_block(word);
        let i = b.use_var(from);
        let (px, qx) = (b.ins().iadd(p, i), b.ins().iadd(q, i));
        let (x, y) = [px, qx]
            .map(|at| b.ins().load(types::I64, at, BYTES))
            .into();
        let same = b.ins().icmp(IntCC::Equal, x, y);
        self.only_if(b, same, no);
        let i = b.use_var(from);
        let next = b.ins().iadd_imm_s(i, 8);
        b.def_var(from, next);
        let left = b.ins().isub(len, next);
        let more = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, left, 8);
        b.ins().brif(more, word, yes);
    }

    /// Where the block is of the text that constant `k` is.
    pub(super) fn constant_text(&mut self, b: &mut Builder, k: u32) -> Result<Value, String> {
        let (func, k) = match self.one {
            Some(one) => one.constant(k),
            None => (self.func, k),
        };
        let at = called::row(func, ROW_CONSTS).ok_or(called::TOO_HIGH)?;
        let rows = self.table.rows(b)?;
        let consts = b.ins().load(ADDRESS, rows, at);
        let block = Self::slot(k) + value::PAYLOAD as i32;
        Ok(b.ins().load(types::I64, consts, block))
    }

    /// `loadk A, K` of a text: one holder more of the block that the function's
    /// constant is.
    pub(super) fn load_text(&mut self, b: &mut Builder, d: &DecodedInstr) -> Result<(), String> {
        let fb = b.create_block();
        let join = b.create_block();
        let bits = self.constant_text(b, d.b_u)?;
        self.share(b, bits);
        self.over(b, d.pc, d.a, fb);
        let tag = b.ins().iconst(types::I8, i64::from(value::STR));
        self.takes(b, d.a, tag, bits);
        b.ins().jump(join, &[]);
        self.fall_back(b, d, fb, join)?;
        b.switch_to_block(join);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_told_by_its_length_and_its_last_bytes() {
        let of = |text: &str| {
            // The block, as it lies: the holders, what is said of it, the bytes.
            let mut block = vec![1u8, 0, 0, 0, 0, 0, 0, 0];
            block.extend(((text.len() << 1) as u64).to_le_bytes());
            block.extend(text.as_bytes());
            block
        };
        let read = |block: &[u8], bytes: u32, offset: i32| {
            let at = offset as usize;
            let bytes = &block[at..at + bytes as usize];
            bytes
                .iter()
                .rev()
                .fold(0u64, |word, byte| word << 8 | u64::from(*byte))
        };
        let all: Vec<String> = (0..=40)
            .map(|n| (0..n).map(|i| char::from(b'a' + i as u8 % 26)).collect())
            .collect();
        for text in &all {
            let parts = parts(text.as_bytes());
            let block = of(text);
            for (bytes, offset, want) in &parts {
                assert_eq!(read(&block, *bytes, *offset), *want, "{text:?} at {offset}");
                // Never the low byte of the length, which says besides what is
                // known of the text, and nothing behind the end.
                assert!(*offset > SAID, "{text:?} at {offset}");
                assert!(*offset as usize + *bytes as usize <= block.len());
            }
            // Each byte that is another one shows.
            for i in 0..text.len() {
                let mut other = block.clone();
                other[BYTES as usize + i] ^= 1;
                let shows = |(bytes, offset, want): &(u32, i32, u64)| {
                    read(&other, *bytes, *offset) != *want
                };
                assert!(parts.iter().any(shows), "byte {i} of {text:?}");
            }
        }
        assert!(parts(b"").is_empty(), "its length says it");
        assert_eq!(parts(b"\n"), [(1, 16, 10)]);
        assert_eq!(parts(b"end").len(), 1);
        assert_eq!(parts("seventeen letters".as_bytes()).len(), 3);
    }
}
