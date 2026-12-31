// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! aarch64's instructions, as words (decision 0011, section 6), and behind
//! them the pass that uses them:
//!
//! - `emit` is the pass;
//! - `lay` lays its code down.
//!
//! One function for each instruction the back end uses, and each appends one
//! word of 32 bits. Nothing is here that a machine of the first aarch64
//! generation does not have, and none moves flags that its name does not
//! speak of.
//!
//! **A number that one instruction cannot hold** has its rule in one place
//! each, and the rule says what is made of it:
//!
//! - a register's constant: [`Asm::constant`], and [`Asm::float`];
//! - a mask: [`mask`], and [`Asm::logic_i`] around it;
//! - a distance from an address: [`Asm::load`] and [`Asm::store`], and
//!   their float ones;
//! - a sum with more than twelve bits: [`Asm::add_i`], and [`Asm::cmp_i`]
//!   for a comparison.
//!
//! A rule that needs a register for itself has [`SPARE`], and a caller of one
//! keeps nothing there.
//!
//! The instructions are held to what an assembler makes of them, with the
//! registers and the constants at their edges (`a64.table`; the tests say
//! how it is made), and the rules to what their words do.

pub(super) mod emit;
mod lay;

/// A general register, by the machine's number: 0 to 30. What 31 names
/// depends on the instruction, the stack's top or a zero, and each function
/// says which where it takes either.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Reg(pub u8);

impl Reg {
    /// The frame record's address.
    pub const FP: Reg = Reg(29);
    /// Where a call returns to.
    pub const LR: Reg = Reg(30);
    /// The stack's top, where an instruction reads 31 so.
    pub const SP: Reg = Reg(31);
    /// A zero, where an instruction reads 31 so.
    pub const ZR: Reg = Reg(31);
}

/// A float register, by its number: the low half of `V0` to `V31`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct D(pub u8);

/// The register a rule of this module has for itself: the first of the two
/// the system's convention leaves to whatever one instruction needs.
pub const SPARE: Reg = Reg(16);

/// How many bytes an instruction works on: two and four of a register's
/// eight for a sum, any for what lies in memory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(missing_docs)]
pub enum Size {
    B = 0,
    H = 1,
    W = 2,
    X = 3,
}

impl Size {
    /// The bit that says all eight bytes.
    fn wide(self) -> u32 {
        u32::from(self == Size::X) << 31
    }

    fn bytes(self) -> i32 {
        1 << self as i32
    }
}

/// A place in memory: an address in a register, where 31 is the stack's top,
/// and so many bytes on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mem {
    /// The register with the address.
    pub base: Reg,
    /// How many bytes on.
    pub disp: i32,
}

impl Mem {
    /// So many bytes on from an address.
    pub fn at(base: Reg, disp: i32) -> Mem {
        Mem { base, disp }
    }
}

/// An operation on two registers, or on one and a constant. The ones with an
/// `s` leave the flags of their result.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(missing_docs)]
pub enum Alu {
    Add,
    Adds,
    Sub,
    Subs,
    And,
    Orr,
    Eor,
    Ands,
}

impl Alu {
    /// Its two bits, and whether it is one of the four that reckon.
    fn bits(self) -> (u32, bool) {
        match self {
            Alu::Add => (0, true),
            Alu::Adds => (1, true),
            Alu::Sub => (2, true),
            Alu::Subs => (3, true),
            Alu::And => (0, false),
            Alu::Orr => (1, false),
            Alu::Eor => (2, false),
            Alu::Ands => (3, false),
        }
    }
}

/// How the second of two registers is moved before it is used.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shift {
    /// Up, zeros behind it.
    Lsl = 0,
    /// Down, zeros behind it.
    Lsr = 1,
    /// Down, its sign behind it.
    Asr = 2,
}

/// An operation on two floats.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(missing_docs)]
pub enum Fop {
    Mul = 0,
    Div = 1,
    Add = 2,
    Sub = 3,
}

/// What the flags say, by the machine's number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cc {
    /// Equal.
    Eq = 0,
    /// Not equal, or one of two floats is a NaN.
    Ne = 1,
    /// Not below, without signs.
    Hs = 2,
    /// Below, without signs.
    Lo = 3,
    /// Below zero; of two floats, less.
    Mi = 4,
    /// Not below zero; of two floats, not less.
    Pl = 5,
    /// It overflowed; of two floats, one is a NaN.
    Vs = 6,
    /// It did not.
    Vc = 7,
    /// Above, without signs.
    Hi = 8,
    /// Not above, without signs; of two floats, less or equal.
    Ls = 9,
    /// Greater or equal.
    Ge = 10,
    /// Less.
    Lt = 11,
    /// Greater.
    Gt = 12,
    /// Less or equal.
    Le = 13,
}

impl Cc {
    /// The one that holds where this one does not.
    pub fn otherwise(self) -> Cc {
        match self {
            Cc::Eq => Cc::Ne,
            Cc::Ne => Cc::Eq,
            Cc::Hs => Cc::Lo,
            Cc::Lo => Cc::Hs,
            Cc::Mi => Cc::Pl,
            Cc::Pl => Cc::Mi,
            Cc::Vs => Cc::Vc,
            Cc::Vc => Cc::Vs,
            Cc::Hi => Cc::Ls,
            Cc::Ls => Cc::Hi,
            Cc::Ge => Cc::Lt,
            Cc::Lt => Cc::Ge,
            Cc::Gt => Cc::Le,
            Cc::Le => Cc::Gt,
        }
    }
}

/// A mask as an instruction holds it: a run of ones, turned round, and said
/// over and over along the word.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mask(u32);

/// The rule for a mask: `n` as an instruction holds it, where one can. That
/// is a run of ones in a piece of 2, 4, 8, 16, 32 or 64 bits, turned round by
/// any number of them, the same in every piece. Neither no bit nor every bit
/// is one. Of four bytes only the low ones of `n` are looked at.
pub fn mask(n: u64, size: Size) -> Option<Mask> {
    let n = match size {
        Size::X => n,
        _ => n & 0xffff_ffff | n << 32,
    };
    if n == 0 || n == u64::MAX {
        return None;
    }
    // The shortest piece that the word is made of.
    let mut long = 64;
    while long > 2 {
        let half = long / 2;
        let low = (1u64 << half) - 1;
        if n & low != n >> half & low {
            break;
        }
        long = half;
    }
    let all = u64::MAX >> (64 - long);
    let piece = n & all;
    let ones = piece.count_ones();
    let run = u64::MAX >> (64 - ones);
    // How far the run was turned to the right.
    let turned = if piece & 1 == 0 {
        let zeros = piece.trailing_zeros();
        if piece >> zeros != run {
            return None;
        }
        (long - zeros) % long
    } else {
        // It may go on at the top.
        let top = (!piece & all).leading_zeros() - (64 - long);
        let back = (piece << top | piece >> ((long - top) % long)) & all;
        let back = if top == 0 { piece } else { back };
        if back != run {
            return None;
        }
        top
    };
    // The length is said by where the zero is above the count.
    let count = !(2 * long - 1) & 0x3f | (ones - 1);
    Some(Mask(u32::from(long == 64) << 12 | turned << 6 | count))
}

/// How a place in memory is said.
#[derive(Clone, Copy)]
enum How {
    /// By a count of the size it holds, 0 to 4,095.
    Scaled(u32),
    /// By bytes, -256 to 255.
    Bytes(i32),
    /// By a register.
    By(Reg),
}

/// The eight bits of a float that one instruction holds, where there are:
/// a sign, three bits of its power of two, and four below the first.
fn short_float(bits: u64) -> Option<u32> {
    let sign = bits >> 63;
    let power = bits >> 52 & 0x7ff;
    let below = bits & ((1 << 52) - 1);
    let short = (0x3fc..=0x403).contains(&power) && below & ((1 << 48) - 1) == 0;
    let power = (power >> 2 & 0x100 ^ 0x100) >> 6 | power & 3;
    short.then_some((sign << 7 | power << 4 | below >> 48) as u32)
}

/// Whether a jump of this many bytes can be said in a field of so many bits,
/// which counts words to either side.
pub fn reaches(away: i64, bits: u32) -> bool {
    let most = 1i64 << (bits + 1);
    away % 4 == 0 && (-most..most).contains(&away)
}

/// Machine code being put together.
#[derive(Clone, Debug, Default)]
pub struct Asm {
    /// The words so far.
    pub words: Vec<u32>,
}

impl Asm {
    fn word(&mut self, w: u32) {
        self.words.push(w);
    }

    /// The same as bytes.
    pub fn bytes(&self) -> Vec<u8> {
        self.words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    // ----- moves -----------------------------------------------------------------

    /// `to = from`, all of it.
    pub fn mov(&mut self, to: Reg, from: Reg) {
        self.alu(Alu::Orr, Size::X, to, Reg::ZR, from);
    }

    /// `to = from`, the low four bytes with zeros above them.
    pub fn mov_w(&mut self, to: Reg, from: Reg) {
        self.alu(Alu::Orr, Size::W, to, Reg::ZR, from);
    }

    /// `to = from`, where either may be the stack's top.
    pub fn mov_sp(&mut self, to: Reg, from: Reg) {
        self.alu_i(Alu::Add, Size::X, to, from, 0, false);
    }

    fn mov_wide(&mut self, op: u32, size: Size, to: Reg, n: u16, part: u8) {
        debug_assert!(part < 4 && (size == Size::X || part < 2));
        let (part, n) = (u32::from(part), u32::from(n));
        self.word(size.wide() | op << 29 | 0x1280_0000 | part << 21 | n << 5 | u32::from(to.0));
    }

    /// `to` has `n` in its sixteen bits number `part`, and zeros elsewhere.
    pub fn movz(&mut self, size: Size, to: Reg, n: u16, part: u8) {
        self.mov_wide(2, size, to, n, part);
    }

    /// `to` has what is not in `n` in its sixteen bits number `part`, and
    /// ones elsewhere.
    pub fn movn(&mut self, size: Size, to: Reg, n: u16, part: u8) {
        self.mov_wide(0, size, to, n, part);
    }

    /// `to` has `n` in its sixteen bits number `part`, and what it had
    /// elsewhere.
    pub fn movk(&mut self, size: Size, to: Reg, n: u16, part: u8) {
        self.mov_wide(3, size, to, n, part);
    }

    /// The rule for a register's constant: `to = n`, in one instruction where
    /// sixteen bits of it differ from all zeros or all ones, or where it is
    /// a mask, and else in one for each sixteen bits that differ from what
    /// most of them are. Four at the most.
    pub fn constant(&mut self, to: Reg, n: u64) {
        let part = |n: u64, at: u8| (n >> (16 * at)) as u16;
        // In four bytes, where the upper four are zero: they are so then.
        let size = if n >> 32 == 0 { Size::W } else { Size::X };
        let parts = if size == Size::W { 2 } else { 4 };
        let ones = if size == Size::W { n ^ 0xffff_ffff } else { !n };
        let differ = |n: u64| (0..parts).filter(|at| part(n, *at) != 0).count();
        if differ(n) > 1 && differ(ones) > 1 {
            if let Some(mask) = mask(n, size) {
                return self.logic_mask(Alu::Orr, size, to, Reg::ZR, mask);
            }
        }
        let (of, first) = match differ(ones) < differ(n) {
            true => (ones, 0),
            false => (n, 2),
        };
        let mut all = (0..parts).filter(|at| part(of, *at) != 0);
        let at = all.next().unwrap_or(0);
        self.mov_wide(first, size, to, part(of, at), at);
        for at in all {
            self.movk(size, to, part(n, at), at);
        }
    }

    // ----- two registers -----------------------------------------------------------

    /// `to = a op b`, where `b` was moved by `n` bits first. 31 is a zero
    /// in each place.
    pub fn alu_moved(&mut self, op: Alu, size: Size, to: Reg, a: Reg, b: Reg, by: (Shift, u8)) {
        let (bits, reckons) = op.bits();
        let kind = if reckons { 0x0b00_0000 } else { 0x0a00_0000 };
        let (shift, n) = (by.0 as u32, u32::from(by.1));
        debug_assert!(n < 32 || (size == Size::X && n < 64));
        let (to, a, b) = (u32::from(to.0), u32::from(a.0), u32::from(b.0));
        self.word(size.wide() | bits << 29 | kind | shift << 22 | b << 16 | n << 10 | a << 5 | to);
    }

    /// `to = a op b`. 31 is a zero in each place.
    pub fn alu(&mut self, op: Alu, size: Size, to: Reg, a: Reg, b: Reg) {
        self.alu_moved(op, size, to, a, b, (Shift::Lsl, 0));
    }

    /// The flags of `a - b`.
    pub fn cmp(&mut self, size: Size, a: Reg, b: Reg) {
        self.alu(Alu::Subs, size, Reg::ZR, a, b);
    }

    /// `to = -from`.
    pub fn neg(&mut self, to: Reg, from: Reg) {
        self.alu(Alu::Sub, Size::X, to, Reg::ZR, from);
    }

    /// `to = a + b`, where `a` is the stack's top or any other, and `to` too.
    pub fn add_to_sp(&mut self, to: Reg, a: Reg, b: Reg) {
        let (to, a, b) = (u32::from(to.0), u32::from(a.0), u32::from(b.0));
        self.word(0x8b20_6000 | b << 16 | a << 5 | to);
    }

    // ----- a register and a constant -------------------------------------------------

    /// `to = a op n` for one of the four that reckon, with `n` below 4,096,
    /// and 4,096 times that where `high`. In `a`, 31 is the stack's top; in
    /// `to` it is that too, and a zero where the flags are left.
    pub fn alu_i(&mut self, op: Alu, size: Size, to: Reg, a: Reg, n: u32, high: bool) {
        let (bits, reckons) = op.bits();
        debug_assert!(reckons && n < 4096);
        let (to, a) = (u32::from(to.0), u32::from(a.0));
        let high = u32::from(high) << 22;
        self.word(size.wide() | bits << 29 | 0x1100_0000 | high | n << 10 | a << 5 | to);
    }

    /// `to = a op mask` for one of the four that do not reckon. In `a`, 31
    /// is a zero; in `to` it is the stack's top, and a zero where the flags
    /// are left.
    pub fn logic_mask(&mut self, op: Alu, size: Size, to: Reg, a: Reg, mask: Mask) {
        let (bits, reckons) = op.bits();
        debug_assert!(!reckons && (size == Size::X || mask.0 >> 12 == 0));
        let (to, a) = (u32::from(to.0), u32::from(a.0));
        self.word(size.wide() | bits << 29 | 0x1200_0000 | mask.0 << 10 | a << 5 | to);
    }

    /// The rule for a mask that is none: `to = a op n` with the constant in
    /// the instruction where it can be, and in [`SPARE`] where not.
    pub fn logic_i(&mut self, op: Alu, size: Size, to: Reg, a: Reg, n: u64) {
        match mask(n, size) {
            Some(mask) => self.logic_mask(op, size, to, a, mask),
            None => {
                self.constant(SPARE, n);
                self.alu(op, size, to, a, SPARE);
            }
        }
    }

    /// The rule for a sum: `to = a + n` in one instruction where `n` or what
    /// it is below zero has twelve bits, in two where it has 24, and else by
    /// way of [`SPARE`]. Either register may be the stack's top. No flags.
    pub fn add_i(&mut self, to: Reg, a: Reg, n: i64) {
        let (op, size) = if n < 0 {
            (Alu::Sub, n.unsigned_abs())
        } else {
            (Alu::Add, n as u64)
        };
        let (low, high) = ((size & 0xfff) as u32, (size >> 12) as u32);
        match size {
            _ if size < 1 << 12 => self.alu_i(op, Size::X, to, a, low, false),
            _ if size < 1 << 24 => {
                self.alu_i(op, Size::X, to, a, high, true);
                if low != 0 {
                    self.alu_i(op, Size::X, to, to, low, false);
                }
            }
            _ => {
                self.constant(SPARE, n as u64);
                self.add_to_sp(to, a, SPARE);
            }
        }
    }

    /// The rule for a comparison: the flags of `a - n`, of eight bytes or of
    /// the low four, by one instruction where `n` or what it is below zero
    /// has twelve bits, or twelve above twelve zeros, and else by way of
    /// [`SPARE`].
    pub fn cmp_i(&mut self, size: Size, a: Reg, n: i64) {
        let n = if size == Size::X {
            n
        } else {
            i64::from(n as i32)
        };
        // To add what it is below zero leaves the same flags, but for zero.
        let (op, of) = if n < 0 {
            (Alu::Adds, n.unsigned_abs())
        } else {
            (Alu::Subs, n as u64)
        };
        if of < 1 << 12 {
            self.alu_i(op, size, Reg::ZR, a, of as u32, false);
        } else if of < 1 << 24 && of & 0xfff == 0 {
            self.alu_i(op, size, Reg::ZR, a, (of >> 12) as u32, true);
        } else {
            self.constant(
                SPARE,
                if size == Size::X {
                    n as u64
                } else {
                    u64::from(n as u32)
                },
            );
            self.cmp(size, a, SPARE);
        }
    }

    fn field(&mut self, op: u32, size: Size, to: Reg, from: Reg, turn: u8, last: u8) {
        let (to, from) = (u32::from(to.0), u32::from(from.0));
        let (turn, last) = (u32::from(turn), u32::from(last));
        let wide = size.wide() | u32::from(size == Size::X) << 22;
        self.word(wide | op << 29 | 0x1300_0000 | turn << 16 | last << 10 | from << 5 | to);
    }

    /// `to = from >> n`, zeros behind it: 0 to 63.
    pub fn lsr_i(&mut self, to: Reg, from: Reg, n: u8) {
        self.field(2, Size::X, to, from, n, 63);
    }

    /// `to = from << n`: 0 to 63.
    pub fn lsl_i(&mut self, to: Reg, from: Reg, n: u8) {
        self.field(2, Size::X, to, from, (64 - n) % 64, 63 - n);
    }

    /// `to = from >> n`, its sign behind it: 0 to 63.
    pub fn asr_i(&mut self, to: Reg, from: Reg, n: u8) {
        self.field(0, Size::X, to, from, n, 63);
    }

    /// `to` is the low byte of `from`, with zeros above it.
    pub fn uxtb(&mut self, to: Reg, from: Reg) {
        self.field(2, Size::W, to, from, 0, 7);
    }

    /// `to` is the low byte of `from`, with its sign above it in four bytes.
    pub fn sxtb(&mut self, to: Reg, from: Reg) {
        self.field(0, Size::W, to, from, 0, 7);
    }

    // ----- one of two, and what holds ------------------------------------------------

    /// `to = if cc { a } else { b }`.
    pub fn csel(&mut self, size: Size, cc: Cc, to: Reg, a: Reg, b: Reg) {
        let (to, a, b) = (u32::from(to.0), u32::from(a.0), u32::from(b.0));
        self.word(size.wide() | 0x1a80_0000 | b << 16 | (cc as u32) << 12 | a << 5 | to);
    }

    /// `to` is 1 where `cc` holds, and 0 where not.
    pub fn cset(&mut self, to: Reg, cc: Cc) {
        let (to, no) = (u32::from(to.0), cc.otherwise() as u32);
        self.word(0x1a9f_07e0 | no << 12 | to);
    }

    /// Where `cc` holds the flags of `a - n`, with `n` below 32, and else
    /// the four bits of `flags`: below zero, zero, carried, overflowed.
    pub fn ccmp_i(&mut self, size: Size, a: Reg, n: u8, flags: u8, cc: Cc) {
        debug_assert!(n < 32 && flags < 16);
        let (a, n, flags) = (u32::from(a.0), u32::from(n), u32::from(flags));
        self.word(size.wide() | 0x7a40_0800 | n << 16 | (cc as u32) << 12 | a << 5 | flags);
    }

    // ----- products and quotients ------------------------------------------------------

    /// `to = plus + a * b`. With a zero for `plus`, the product.
    pub fn madd(&mut self, to: Reg, a: Reg, b: Reg, plus: Reg) {
        let (to, a, b, plus) = (
            u32::from(to.0),
            u32::from(a.0),
            u32::from(b.0),
            u32::from(plus.0),
        );
        self.word(0x9b00_0000 | b << 16 | plus << 10 | a << 5 | to);
    }

    /// `to = from - a * b`.
    pub fn msub(&mut self, to: Reg, a: Reg, b: Reg, from: Reg) {
        let (to, a, b, from) = (
            u32::from(to.0),
            u32::from(a.0),
            u32::from(b.0),
            u32::from(from.0),
        );
        self.word(0x9b00_8000 | b << 16 | from << 10 | a << 5 | to);
    }

    /// `to` is the upper half of `a * b`, both with their signs.
    pub fn smulh(&mut self, to: Reg, a: Reg, b: Reg) {
        let (to, a, b) = (u32::from(to.0), u32::from(a.0), u32::from(b.0));
        self.word(0x9b40_7c00 | b << 16 | a << 5 | to);
    }

    /// `to = a / b`, towards zero. By zero it is zero, and the least int by
    /// -1 is itself: the machine stops for neither.
    pub fn sdiv(&mut self, to: Reg, a: Reg, b: Reg) {
        let (to, a, b) = (u32::from(to.0), u32::from(a.0), u32::from(b.0));
        self.word(0x9ac0_0c00 | b << 16 | a << 5 | to);
    }

    // ----- memory ----------------------------------------------------------------------

    /// One instruction that reads or writes memory: `kind` says which, and
    /// whether it is a float's.
    fn access(&mut self, kind: u32, size: Size, r: u8, base: Reg, how: How) {
        let all = (size as u32) << 30 | kind | u32::from(base.0) << 5 | u32::from(r);
        match how {
            How::Scaled(n) => self.word(all | 0x3900_0000 | n << 10),
            How::Bytes(n) => self.word(all | 0x3800_0000 | (n as u32 & 0x1ff) << 12),
            How::By(index) => self.word(all | 0x3820_6800 | u32::from(index.0) << 16),
        }
    }

    /// The rule for a distance from an address: in the instruction as a count
    /// of what it holds, where the size divides it and it is below 4,096 of
    /// them; as bytes from -256 to 255; and else in [`SPARE`].
    fn reach(&mut self, kind: u32, size: Size, r: u8, at: Mem) {
        let bytes = size.bytes();
        let how = match at.disp {
            n if n >= 0 && n % bytes == 0 && n / bytes < 4096 => How::Scaled((n / bytes) as u32),
            n @ -256..=255 => How::Bytes(n),
            n => {
                self.constant(SPARE, i64::from(n) as u64);
                How::By(SPARE)
            }
        };
        self.access(kind, size, r, at.base, how);
    }

    /// `to` is what lies at a place: so many bytes, with zeros above them.
    pub fn load(&mut self, size: Size, to: Reg, from: Mem) {
        self.reach(1 << 22, size, to.0, from);
    }

    /// The low bytes of `from` are put at a place. 31 is a zero.
    pub fn store(&mut self, size: Size, to: Mem, from: Reg) {
        self.reach(0, size, from.0, to);
    }

    /// `to` is the float at a place.
    pub fn fload(&mut self, to: D, from: Mem) {
        self.reach(1 << 26 | 1 << 22, Size::X, to.0, from);
    }

    /// The float is put at a place.
    pub fn fstore(&mut self, to: Mem, from: D) {
        self.reach(1 << 26, Size::X, from.0, to);
    }

    /// `to` is the four bytes at `base + 4 * index`, with their sign above
    /// them: a word of a table.
    pub fn load_signed_by(&mut self, to: Reg, base: Reg, index: Reg) {
        let (to, base, index) = (u32::from(to.0), u32::from(base.0), u32::from(index.0));
        self.word(0xb8a0_7800 | index << 16 | base << 5 | to);
    }

    /// Two registers are put below the stack's top, which is there from then
    /// on: `n` bytes below, a number of sixteen.
    pub fn push_two(&mut self, a: Reg, b: Reg, n: i32) {
        debug_assert!(n % 16 == 0 && (16..=512).contains(&n));
        let (a, b) = (u32::from(a.0), u32::from(b.0));
        self.word(0xa980_03e0 | ((-n / 8) as u32 & 0x7f) << 15 | b << 10 | a);
    }

    /// Two registers are read from the stack's top, which is `n` bytes
    /// further up from then on.
    pub fn pop_two(&mut self, a: Reg, b: Reg, n: i32) {
        debug_assert!(n % 16 == 0 && (0..=496).contains(&n));
        let (a, b) = (u32::from(a.0), u32::from(b.0));
        self.word(0xa8c0_03e0 | ((n / 8) as u32 & 0x7f) << 15 | b << 10 | a);
    }

    // ----- floats ----------------------------------------------------------------------

    /// `to = from`.
    pub fn fmov(&mut self, to: D, from: D) {
        self.word(0x1e60_4000 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    /// `to` is the float whose bits `from` has. 31 is a zero.
    pub fn fbits(&mut self, to: D, from: Reg) {
        self.word(0x9e67_0000 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    /// `to` has the bits of a float.
    pub fn bits(&mut self, to: Reg, from: D) {
        self.word(0x9e66_0000 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    // ----- sixteen bytes at once -----------------------------------------------------

    /// `to` is the sixteen bytes at a place, whose distance sixteen divides:
    /// 0 to 65,520.
    pub fn load_whole(&mut self, to: D, from: Mem) {
        debug_assert!(from.disp % 16 == 0 && (0..1 << 16).contains(&from.disp));
        let at = (from.disp as u32 / 16) << 10 | u32::from(from.base.0) << 5;
        self.word(0x3dc0_0000 | at | u32::from(to.0));
    }

    /// Each of the sixteen bytes of `to` is the lowest of `from`.
    pub fn each_byte(&mut self, to: D, from: Reg) {
        self.word(0x4e01_0c00 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    /// Each of the sixteen bytes that is the same in `a` and `b` is 255 in
    /// `to`, and each other 0.
    pub fn same_bytes(&mut self, to: D, a: D, b: D) {
        let three = u32::from(b.0) << 16 | u32::from(a.0) << 5 | u32::from(to.0);
        self.word(0x6e20_8c00 | three);
    }

    /// Of each of the sixteen bytes of `from`, which are 255 or 0, `to` has
    /// four bits, those of the first one lowest.
    pub fn four_bits_each(&mut self, to: D, from: D) {
        self.word(0x0f0c_8400 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    /// `to` has the bits of `from` the other way round: the lowest one highest.
    pub fn turn(&mut self, to: Reg, from: Reg) {
        self.word(0xdac0_0000 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    /// `to` is how many zeros `from` has above its highest bit that is one.
    pub fn zeros_above(&mut self, to: Reg, from: Reg) {
        self.word(0xdac0_1000 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    /// `to = from >> by`, zeros behind it: `by` is 0 to 63.
    pub fn lsr(&mut self, to: Reg, from: Reg, by: Reg) {
        let three = u32::from(by.0) << 16 | u32::from(from.0) << 5 | u32::from(to.0);
        self.word(0x9ac0_2400 | three);
    }

    /// The rule for a float's constant: `to` is the float with these bits,
    /// in one instruction where it is zero or has few bits, and else by way
    /// of [`SPARE`].
    pub fn float(&mut self, to: D, bits: u64) {
        match (bits, short_float(bits)) {
            (0, _) => self.fbits(to, Reg::ZR),
            (_, Some(short)) => self.word(0x1e60_1000 | short << 13 | u32::from(to.0)),
            _ => {
                self.constant(SPARE, bits);
                self.fbits(to, SPARE);
            }
        }
    }

    /// `to = a op b`.
    pub fn fop(&mut self, op: Fop, to: D, a: D, b: D) {
        let (to, a, b) = (u32::from(to.0), u32::from(a.0), u32::from(b.0));
        self.word(0x1e60_0800 | b << 16 | (op as u32) << 12 | a << 5 | to);
    }

    /// `to` is the square root of `from`.
    pub fn fsqrt(&mut self, to: D, from: D) {
        self.word(0x1e61_c000 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    /// `to` is `from` with its sign turned round.
    pub fn fneg(&mut self, to: D, from: D) {
        self.word(0x1e61_4000 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    /// The flags of two floats. Where one is a NaN they say that it carried
    /// and overflowed, and nothing else.
    pub fn fcmp(&mut self, a: D, b: D) {
        self.word(0x1e60_2000 | u32::from(b.0) << 16 | u32::from(a.0) << 5);
    }

    /// `to = if cc { a } else { b }`.
    pub fn fcsel(&mut self, cc: Cc, to: D, a: D, b: D) {
        let (to, a, b) = (u32::from(to.0), u32::from(a.0), u32::from(b.0));
        self.word(0x1e60_0c00 | b << 16 | (cc as u32) << 12 | a << 5 | to);
    }

    /// `to` is the float nearest to the int in `from`.
    pub fn float_of(&mut self, to: D, from: Reg) {
        self.word(0x9e62_0000 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    /// `to` is the float in `from` without what is behind its point, where that
    /// is an int.
    pub fn int_of(&mut self, to: Reg, from: D) {
        self.word(0x9e78_0000 | u32::from(from.0) << 5 | u32::from(to.0));
    }

    // ----- jumps and calls ---------------------------------------------------------------

    /// On, so many bytes from this instruction: 26 bits of words.
    pub fn b(&mut self, away: i64) {
        debug_assert!(reaches(away, 26));
        self.word(0x1400_0000 | (away / 4) as u32 & 0x03ff_ffff);
    }

    /// The same, as a call.
    pub fn bl(&mut self, away: i64) {
        debug_assert!(reaches(away, 26));
        self.word(0x9400_0000 | (away / 4) as u32 & 0x03ff_ffff);
    }

    /// On there where `cc` holds: 19 bits of words.
    pub fn b_if(&mut self, cc: Cc, away: i64) {
        debug_assert!(reaches(away, 19));
        self.word(0x5400_0000 | ((away / 4) as u32 & 0x7ffff) << 5 | cc as u32);
    }

    /// On there where the register is zero, or where it is not: 19 bits of
    /// words.
    pub fn cb(&mut self, zero: bool, size: Size, r: Reg, away: i64) {
        debug_assert!(reaches(away, 19));
        let not = u32::from(!zero) << 24;
        let away = ((away / 4) as u32 & 0x7ffff) << 5;
        self.word(size.wide() | 0x3400_0000 | not | away | u32::from(r.0));
    }

    /// On there where one bit of the register is zero, or where it is one:
    /// 14 bits of words.
    pub fn tb(&mut self, zero: bool, r: Reg, bit: u8, away: i64) {
        debug_assert!(bit < 64 && reaches(away, 14));
        let (bit, not) = (u32::from(bit), u32::from(!zero) << 24);
        let away = ((away / 4) as u32 & 0x3fff) << 5;
        let bit = bit >> 5 << 31 | (bit & 31) << 19;
        self.word(0x3600_0000 | bit | not | away | u32::from(r.0));
    }

    /// On at the address in a register.
    pub fn br(&mut self, to: Reg) {
        self.word(0xd61f_0000 | u32::from(to.0) << 5);
    }

    /// A call of the function at the address in a register.
    pub fn blr(&mut self, to: Reg) {
        self.word(0xd63f_0000 | u32::from(to.0) << 5);
    }

    /// Back to the caller.
    pub fn ret(&mut self) {
        self.word(0xd65f_0000 | u32::from(Reg::LR.0) << 5);
    }

    /// `to` is the address so many bytes from this instruction: 21 bits.
    pub fn adr(&mut self, to: Reg, away: i32) {
        debug_assert!((-(1 << 20)..1 << 20).contains(&away));
        let away = away as u32;
        self.word(0x1000_0000 | (away & 3) << 29 | (away >> 2 & 0x7ffff) << 5 | u32::from(to.0));
    }

    /// The machine stops. The number says why, to a person who reads it.
    pub fn udf(&mut self, why: u16) {
        self.word(u32::from(why));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::random::Random;

    /// A register by the name an assembler reads, in a place where 31 is a
    /// zero.
    fn z(size: Size, r: Reg) -> String {
        match (size, r.0) {
            (Size::X, 31) => "xzr".to_string(),
            (_, 31) => "wzr".to_string(),
            (Size::X, n) => format!("x{n}"),
            (_, n) => format!("w{n}"),
        }
    }

    /// The same where 31 is the stack's top.
    fn s(size: Size, r: Reg) -> String {
        match (size, r.0) {
            (Size::X, 31) => "sp".to_string(),
            (_, 31) => "wsp".to_string(),
            _ => z(size, r),
        }
    }

    fn x(r: Reg) -> String {
        z(Size::X, r)
    }

    fn d(r: D) -> String {
        format!("d{}", r.0)
    }

    const CCS: [(Cc, &str); 14] = [
        (Cc::Eq, "eq"),
        (Cc::Ne, "ne"),
        (Cc::Hs, "hs"),
        (Cc::Lo, "lo"),
        (Cc::Mi, "mi"),
        (Cc::Pl, "pl"),
        (Cc::Vs, "vs"),
        (Cc::Vc, "vc"),
        (Cc::Hi, "hi"),
        (Cc::Ls, "ls"),
        (Cc::Ge, "ge"),
        (Cc::Lt, "lt"),
        (Cc::Gt, "gt"),
        (Cc::Le, "le"),
    ];

    /// Masks of every length, at their edges and turned round.
    const MASKS: [u64; 20] = [
        1,
        0xff,
        0xffff,
        0xffff_ffff,
        0x7fff_ffff_ffff_ffff,
        0xffff_ffff_ffff_fffe,
        0x8000_0000_0000_0000,
        0x8000_0000_0000_0001,
        0xffff_ffff_ffff_fff0,
        0x0000_0000_ffff_fff0,
        0x5555_5555_5555_5555,
        0xaaaa_aaaa_aaaa_aaaa,
        0xff00_ff00_ff00_ff00,
        0x0000_ffff_0000_ffff,
        0xe000_00ff_e000_00ff,
        0x3c3c_3c3c_3c3c_3c3c,
        0x7777_7777_7777_7777,
        0x0000_0000_0000_3ffc,
        0xfffe_0000_0000_0000,
        0x8000_0001_8000_0001,
    ];

    /// Every shape: its name, and its instructions as an assembler reads them,
    /// each beside its words from here.
    struct Shapes(Vec<(&'static str, Vec<Said>)>);

    type Said = (String, Vec<u32>);

    impl Shapes {
        fn shape(&mut self, name: &'static str) {
            self.0.push((name, Vec::new()));
        }

        fn one(&mut self, text: String, make: impl FnOnce(&mut Asm)) {
            let mut asm = Asm::default();
            make(&mut asm);
            self.0
                .last_mut()
                .expect("a shape")
                .1
                .push((text, asm.words));
        }
    }

    fn shapes() -> Shapes {
        use Size::{B, H, W, X};
        let regs: Vec<Reg> = (0..31).map(Reg).collect();
        // Each register in each of three places, and 31 in each as well.
        let other = |n: u8, by: u16, of: u16| ((u16::from(n) * by + by / 2) % of) as u8;
        let mut threes: Vec<(Reg, Reg, Reg)> = (0..31u8)
            .map(|n| (Reg(n), Reg(other(n, 7, 31)), Reg(other(n, 11, 31))))
            .collect();
        threes.extend([(Reg(31), Reg(1), Reg(2)), (Reg(1), Reg(31), Reg(2))]);
        threes.push((Reg(1), Reg(2), Reg(31)));
        let floats: Vec<(D, D, D)> = (0..32u8)
            .map(|n| (D(n), D(other(n, 7, 32)), D(other(n, 11, 32))))
            .collect();
        let sizes = [W, X];
        let alus = [
            (Alu::Add, "add"),
            (Alu::Adds, "adds"),
            (Alu::Sub, "sub"),
            (Alu::Subs, "subs"),
            (Alu::And, "and"),
            (Alu::Orr, "orr"),
            (Alu::Eor, "eor"),
            (Alu::Ands, "ands"),
        ];
        let mut t = Shapes(Vec::new());

        t.shape("mov, mov_w, mov_sp");
        for (a, b, _) in &threes {
            t.one(format!("mov {}, {}", x(*a), x(*b)), |asm| asm.mov(*a, *b));
            t.one(format!("mov {}, {}", z(W, *a), z(W, *b)), |asm| {
                asm.mov_w(*a, *b)
            });
        }
        for a in &regs {
            t.one(format!("mov {}, sp", x(*a)), |asm| asm.mov_sp(*a, Reg::SP));
            t.one(format!("mov sp, {}", x(*a)), |asm| asm.mov_sp(Reg::SP, *a));
        }
        t.shape("movz, movn, movk");
        for (n, a) in regs.iter().enumerate() {
            for size in sizes {
                let parts = if size == X { 4 } else { 2 };
                let part = (n % parts) as u8;
                for n in [0, 1, 0x1234, 0x8000, 0xffff] {
                    let with = format!("{}, #{n}, lsl #{}", z(size, *a), 16 * part);
                    t.one(format!("movz {with}"), |asm| asm.movz(size, *a, n, part));
                    t.one(format!("movn {with}"), |asm| asm.movn(size, *a, n, part));
                    t.one(format!("movk {with}"), |asm| asm.movk(size, *a, n, part));
                }
            }
        }
        t.shape("alu, alu_moved");
        for (op, name) in alus {
            for size in sizes {
                for (a, b, c) in &threes {
                    let three = format!("{}, {}, {}", z(size, *a), z(size, *b), z(size, *c));
                    t.one(format!("{name} {three}"), |asm| {
                        asm.alu(op, size, *a, *b, *c)
                    });
                }
                let most = if size == X { 63 } else { 31 };
                for (n, (a, b, c)) in threes.iter().enumerate() {
                    let (by, how) = [
                        (Shift::Lsl, "lsl"),
                        (Shift::Lsr, "lsr"),
                        (Shift::Asr, "asr"),
                    ][n % 3];
                    let far = [0, 1, most / 2, most][n % 4];
                    let three = format!("{}, {}, {}", z(size, *a), z(size, *b), z(size, *c));
                    t.one(format!("{name} {three}, {how} #{far}"), |asm| {
                        asm.alu_moved(op, size, *a, *b, *c, (by, far));
                    });
                }
            }
        }
        t.shape("cmp, neg, add_to_sp");
        for (a, b, c) in &threes {
            for size in sizes {
                t.one(format!("cmp {}, {}", z(size, *a), z(size, *b)), |asm| {
                    asm.cmp(size, *a, *b);
                });
            }
            t.one(format!("neg {}, {}", x(*a), x(*b)), |asm| asm.neg(*a, *b));
            let (to, of, with) = (s(X, *a), s(X, *b), x(*c));
            t.one(format!("add {to}, {of}, {with}, uxtx"), |asm| {
                asm.add_to_sp(*a, *b, *c);
            });
        }
        t.shape("alu_i");
        for (op, name) in &alus[..4] {
            let flags = matches!(op, Alu::Adds | Alu::Subs);
            for size in sizes {
                for (n, (a, b, _)) in threes.iter().enumerate() {
                    let to = if flags { z(size, *a) } else { s(size, *a) };
                    let (far, high) = [(0, false), (1, false), (4095, false), (4095, true)][n % 4];
                    let by = if high { ", lsl #12" } else { "" };
                    t.one(format!("{name} {to}, {}, #{far}{by}", s(size, *b)), |asm| {
                        asm.alu_i(*op, size, *a, *b, far, high);
                    });
                }
            }
        }
        t.shape("logic_mask");
        for (op, name) in &alus[4..] {
            for size in sizes {
                for (n, (a, b, _)) in threes.iter().enumerate() {
                    // 31 is the stack's top there, which nothing writes so.
                    if a.0 == 31 && *op != Alu::Ands {
                        continue;
                    }
                    for of in MASKS.iter().skip(n % 4).step_by(4) {
                        let of = if size == X { *of } else { of & 0xffff_ffff };
                        let Some(mask) = mask(of, size) else {
                            continue;
                        };
                        let (to, from) = (z(size, *a), z(size, *b));
                        t.one(format!("{name} {to}, {from}, #{of}"), |asm| {
                            asm.logic_mask(*op, size, *a, *b, mask);
                        });
                    }
                }
            }
        }
        t.shape("lsr_i, lsl_i, asr_i, uxtb, sxtb");
        let none = |(a, b, c): &&(Reg, Reg, Reg)| a.0 != 31 && b.0 != 31 && c.0 != 31;
        for (n, (a, b, _)) in threes.iter().filter(none).enumerate() {
            let far = [0, 1, 31, 32, 63][n % 5];
            let two = format!("{}, {}", x(*a), x(*b));
            t.one(format!("lsr {two}, #{far}"), |asm| asm.lsr_i(*a, *b, far));
            t.one(format!("lsl {two}, #{far}"), |asm| asm.lsl_i(*a, *b, far));
            t.one(format!("asr {two}, #{far}"), |asm| asm.asr_i(*a, *b, far));
            let two = format!("{}, {}", z(W, *a), z(W, *b));
            t.one(format!("uxtb {two}"), |asm| asm.uxtb(*a, *b));
            t.one(format!("sxtb {two}"), |asm| asm.sxtb(*a, *b));
        }
        t.shape("csel, cset, ccmp_i");
        for (n, (a, b, c)) in threes.iter().enumerate() {
            let (cc, name) = CCS[n % CCS.len()];
            for size in sizes {
                let three = format!("{}, {}, {}", z(size, *a), z(size, *b), z(size, *c));
                t.one(format!("csel {three}, {name}"), |asm| {
                    asm.csel(size, cc, *a, *b, *c)
                });
                let (with, flags) = ([0, 1, 31][n % 3], (n % 16) as u8);
                t.one(
                    format!("ccmp {}, #{with}, #{flags}, {name}", z(size, *a)),
                    |asm| {
                        asm.ccmp_i(size, *a, with, flags, cc);
                    },
                );
            }
            if a.0 != 31 {
                t.one(format!("cset {}, {name}", z(W, *a)), |asm| asm.cset(*a, cc));
            }
        }
        t.shape("madd, msub, smulh, sdiv");
        for (a, b, c) in &threes {
            let three = format!("{}, {}, {}", x(*a), x(*b), x(*c));
            t.one(format!("madd {three}, {}", x(*b)), |asm| {
                asm.madd(*a, *b, *c, *b)
            });
            t.one(format!("msub {three}, {}", x(*a)), |asm| {
                asm.msub(*a, *b, *c, *a)
            });
            t.one(format!("mul {three}"), |asm| asm.madd(*a, *b, *c, Reg::ZR));
            t.one(format!("smulh {three}"), |asm| asm.smulh(*a, *b, *c));
            t.one(format!("sdiv {three}"), |asm| asm.sdiv(*a, *b, *c));
        }
        t.shape("load, store");
        for (size, read, write) in [
            (B, "ldrb", "strb"),
            (H, "ldrh", "strh"),
            (W, "ldr", "str"),
            (X, "ldr", "str"),
        ] {
            let name = if size == X { X } else { W };
            let bytes = size.bytes();
            // The edges of each way to say it, and what is between them.
            let near = [0, bytes, 4095 * bytes, 255, -256, -1, 1, 8, 16, 248];
            for (n, (a, b, c)) in threes.iter().enumerate() {
                for disp in near.iter().skip(n % 2).step_by(2) {
                    let place = format!("[{}, #{disp}]", s(X, *b));
                    t.one(format!("{read} {}, {place}", z(name, *a)), |asm| {
                        asm.load(size, *a, Mem::at(*b, *disp));
                    });
                    t.one(format!("{write} {}, {place}", z(name, *a)), |asm| {
                        asm.store(size, Mem::at(*b, *disp), *a);
                    });
                }
                if c.0 == 31 {
                    continue;
                }
                let place = format!("[{}, {}]", s(X, *b), x(*c));
                t.one(format!("{read} {}, {place}", z(name, *a)), |asm| {
                    asm.access(1 << 22, size, a.0, *b, How::By(*c));
                });
                t.one(format!("{write} {}, {place}", z(name, *a)), |asm| {
                    asm.access(0, size, a.0, *b, How::By(*c));
                });
            }
        }
        t.shape("fload, fstore");
        for (n, (a, _, _)) in floats.iter().enumerate() {
            let (b, c) = (Reg((n * 7 % 32) as u8), Reg((n * 5 % 31) as u8));
            for disp in [0, 8, 32760, 255, -256, -8, 1, 4088] {
                let place = format!("[{}, #{disp}]", s(X, b));
                t.one(format!("ldr {}, {place}", d(*a)), |asm| {
                    asm.fload(*a, Mem::at(b, disp));
                });
                t.one(format!("str {}, {place}", d(*a)), |asm| {
                    asm.fstore(Mem::at(b, disp), *a);
                });
            }
            let place = format!("[{}, {}]", s(X, b), x(c));
            t.one(format!("ldr {}, {place}", d(*a)), |asm| {
                asm.access(1 << 26 | 1 << 22, X, a.0, b, How::By(c));
            });
            t.one(format!("str {}, {place}", d(*a)), |asm| {
                asm.access(1 << 26, X, a.0, b, How::By(c));
            });
        }
        t.shape("load_signed_by, push_two, pop_two");
        for (a, b, c) in threes.iter().filter(none) {
            let place = format!("[{}, {}, lsl #2]", x(*b), x(*c));
            t.one(format!("ldrsw {}, {place}", x(*a)), |asm| {
                asm.load_signed_by(*a, *b, *c);
            });
            for n in [16, 32, 512] {
                t.one(format!("stp {}, {}, [sp, #-{n}]!", x(*a), x(*b)), |asm| {
                    asm.push_two(*a, *b, n);
                });
            }
            // What is read to one register twice is not said.
            for n in [0, 16, 496].into_iter().filter(|_| a != b) {
                t.one(format!("ldp {}, {}, [sp], #{n}", x(*a), x(*b)), |asm| {
                    asm.pop_two(*a, *b, n);
                });
            }
        }
        t.shape("fmov, fbits, bits, float_of, int_of");
        for (n, (a, b, _)) in floats.iter().enumerate() {
            let r = Reg((n * 7 % 32) as u8);
            t.one(format!("fmov {}, {}", d(*a), d(*b)), |asm| asm.fmov(*a, *b));
            t.one(format!("fmov {}, {}", d(*a), x(r)), |asm| asm.fbits(*a, r));
            t.one(format!("fmov {}, {}", x(r), d(*a)), |asm| asm.bits(r, *a));
            t.one(format!("scvtf {}, {}", d(*a), x(r)), |asm| {
                asm.float_of(*a, r)
            });
            t.one(format!("fcvtzs {}, {}", x(r), d(*a)), |asm| {
                asm.int_of(r, *a)
            });
        }
        t.shape("load_whole, each_byte, same_bytes, four_bits_each, turn, zeros_above, lsr");
        for (n, (a, b, c)) in floats.iter().enumerate() {
            let (n, base) = (n as u8, Reg(n as u8 % 32));
            let disp = i32::from(n) * 2112 + 16 * i32::from(n % 3);
            t.one(format!("ldr q{}, [{}, #{disp}]", a.0, s(X, base)), |asm| {
                asm.load_whole(*a, Mem::at(base, disp))
            });
            t.one(format!("dup v{}.16b, {}", a.0, z(W, Reg(b.0))), |asm| {
                asm.each_byte(*a, Reg(b.0))
            });
            t.one(
                format!("cmeq v{}.16b, v{}.16b, v{}.16b", a.0, b.0, c.0),
                |asm| asm.same_bytes(*a, *b, *c),
            );
            t.one(format!("shrn v{}.8b, v{}.8h, #4", a.0, b.0), |asm| {
                asm.four_bits_each(*a, *b)
            });
        }
        for (a, b, c) in &threes {
            let (to, from) = (x(*a), x(*b));
            t.one(format!("rbit {to}, {from}"), |asm| asm.turn(*a, *b));
            t.one(format!("clz {to}, {from}"), |asm| asm.zeros_above(*a, *b));
            t.one(format!("lsr {to}, {from}, {}", x(*c)), |asm| {
                asm.lsr(*a, *b, *c)
            });
        }
        t.shape("float");
        for (n, (a, _, _)) in floats.iter().enumerate() {
            t.one(format!("fmov {}, xzr", d(*a)), |asm| asm.float(*a, 0));
            for of in [1.0, -1.0, 2.0, 0.125, 31.0, -1.9375, 0.5, 17.0, 3.0][n % 3..].iter() {
                let of: f64 = *of;
                t.one(format!("fmov {}, #{of:e}", d(*a)), |asm| {
                    asm.float(*a, of.to_bits());
                });
            }
        }
        t.shape("fop, fsqrt, fneg, fcmp, fcsel");
        for (n, (a, b, c)) in floats.iter().enumerate() {
            let three = format!("{}, {}, {}", d(*a), d(*b), d(*c));
            for (op, name) in [
                (Fop::Add, "fadd"),
                (Fop::Sub, "fsub"),
                (Fop::Mul, "fmul"),
                (Fop::Div, "fdiv"),
            ] {
                t.one(format!("{name} {three}"), |asm| asm.fop(op, *a, *b, *c));
            }
            t.one(format!("fsqrt {}, {}", d(*a), d(*b)), |asm| {
                asm.fsqrt(*a, *b)
            });
            t.one(format!("fneg {}, {}", d(*a), d(*b)), |asm| asm.fneg(*a, *b));
            t.one(format!("fcmp {}, {}", d(*a), d(*b)), |asm| asm.fcmp(*a, *b));
            let (cc, name) = CCS[n % CCS.len()];
            t.one(format!("fcsel {three}, {name}"), |asm| {
                asm.fcsel(cc, *a, *b, *c)
            });
        }
        // A distance is from the instruction itself, as an assembler reads `.`.
        t.shape("b, bl, b_if, cb, tb");
        for away in [0, 4, -4, 4096, (1 << 27) - 4, -(1 << 27)] {
            t.one(format!("b .{away:+}"), |asm| asm.b(away));
            t.one(format!("bl .{away:+}"), |asm| asm.bl(away));
        }
        let near = [0, 4, -4, 4096, (1 << 20) - 4, -(1 << 20)];
        for (cc, name) in CCS {
            for away in near {
                t.one(format!("b.{name} .{away:+}"), |asm| asm.b_if(cc, away));
            }
        }
        for (n, a) in regs.iter().enumerate() {
            let away = near[n % near.len()];
            for size in sizes {
                t.one(format!("cbz {}, .{away:+}", z(size, *a)), |asm| {
                    asm.cb(true, size, *a, away);
                });
                t.one(format!("cbnz {}, .{away:+}", z(size, *a)), |asm| {
                    asm.cb(false, size, *a, away);
                });
            }
            let away = [0, 4, -4, 4096, (1 << 15) - 4, -(1 << 15)][n % 6];
            for bit in [0, 1, 31, 32, 62, 63] {
                let name = z(if bit < 32 { W } else { X }, *a);
                t.one(format!("tbz {name}, #{bit}, .{away:+}"), |asm| {
                    asm.tb(true, *a, bit, away);
                });
                t.one(format!("tbnz {name}, #{bit}, .{away:+}"), |asm| {
                    asm.tb(false, *a, bit, away);
                });
            }
        }
        t.shape("br, blr, ret, adr, udf");
        for (n, a) in regs.iter().enumerate() {
            t.one(format!("br {}", x(*a)), |asm| asm.br(*a));
            t.one(format!("blr {}", x(*a)), |asm| asm.blr(*a));
            let away = [0, 12, 1, -1, (1 << 20) - 1, -(1 << 20)][n % 6];
            t.one(format!("adr {}, .{away:+}", x(*a)), |asm| asm.adr(*a, away));
        }
        t.one("ret".to_string(), |asm| asm.ret());
        for why in [0, 1, 2, 0xffff] {
            t.one(format!("udf #{why}"), |asm| asm.udf(why));
        }
        t
    }

    /// What an assembler made of [`shapes`]: a line for each, its name and
    /// the words of its instructions one after another.
    const TABLE: &str = include_str!("a64.table");

    fn hex(words: &[u32]) -> String {
        words.iter().map(|w| format!("{w:08x}")).collect()
    }

    #[test]
    fn every_instruction_is_what_an_assembler_makes_of_it() {
        let rows: Vec<(&str, &str)> = TABLE
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| line.split_once('\t').expect("a name and its words"))
            .collect();
        let shapes = shapes().0;
        let names: Vec<&str> = shapes.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            rows.iter().map(|(name, _)| *name).collect::<Vec<_>>()
        );
        let mut count = 0;
        for ((name, all), (_, table)) in shapes.iter().zip(&rows) {
            let mut rest = *table;
            for (text, words) in all {
                assert_eq!(words.len(), 1, "`{text}` is one instruction");
                let own = hex(words);
                match rest.strip_prefix(own.as_str()) {
                    Some(on) => rest = on,
                    None => panic!("`{text}` is {own} here, and in the table {}", &rest[..8]),
                }
                count += 1;
            }
            assert_eq!(rest, "", "more in the table of {name}");
        }
        assert!(count > 4_000, "{count}");
    }

    /// Makes `a64.table` with GNU `as`, for a person who changed [`shapes`]:
    /// `cargo test -p cig-codegen flint::a64::tests -- --ignored`.
    #[test]
    #[ignore = "writes the table, with GNU as for aarch64"]
    fn the_table_is_made() {
        let dir = std::env::temp_dir().join(format!("a64-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |tool: &str, args: &[&str]| {
            let status = std::process::Command::new(tool)
                .current_dir(&dir)
                .args(args)
                .status();
            assert!(status.expect(tool).success(), "{tool}");
        };
        let mut table =
            "# What GNU as makes of the instructions of `a64.rs`'s tests, a line a shape.\n"
                .to_string();
        for (name, all) in shapes().0 {
            let mut text = String::new();
            for (one, _) in &all {
                text += one;
                text += "\n";
            }
            std::fs::write(dir.join("a.s"), text).unwrap();
            run("aarch64-linux-gnu-as", &["-o", "a.o", "a.s"]);
            let copy = ["-O", "binary", "-j", ".text", "a.o", "a.bin"];
            run("aarch64-linux-gnu-objcopy", &copy);
            let bytes = std::fs::read(dir.join("a.bin")).unwrap();
            let words = bytes.as_chunks().0.iter().map(|w| u32::from_le_bytes(*w));
            table += &format!("{name}\t{}\n", hex(&words.collect::<Vec<_>>()));
        }
        std::fs::remove_dir_all(&dir).unwrap();
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/src/flint/a64.table");
        std::fs::write(file, table).unwrap();
    }

    // ----- the rules, held to what their words do -------------------------------------

    /// The mask an instruction's thirteen bits say, as the machine reads
    /// them.
    fn said(mask: Mask) -> u64 {
        let (wide, turned, count) = (mask.0 >> 12, mask.0 >> 6 & 63, mask.0 & 63);
        let long = match wide {
            1 => 64,
            _ => 1 << (31 - (!count & 63).leading_zeros()),
        };
        let ones = (count & (long - 1)) + 1;
        let run = u64::MAX >> (64 - ones);
        let all = u64::MAX >> (64 - long);
        let piece = match turned {
            0 => run,
            by => (run >> by | run << (long - by)) & all,
        };
        (0..64 / long).fold(0, |word, n| word | piece << (n * long))
    }

    /// Every mask there is: 5,334 of them.
    fn masks() -> Vec<(u64, Mask)> {
        let mut all = Vec::new();
        for long in [2u32, 4, 8, 16, 32, 64] {
            for ones in 1..long {
                for turned in 0..long {
                    let count = !(2 * long - 1) & 0x3f | (ones - 1);
                    let mask = Mask(u32::from(long == 64) << 12 | turned << 6 | count);
                    all.push((said(mask), mask));
                }
            }
        }
        all
    }

    #[test]
    fn every_mask_is_found_and_nothing_else_is_one() {
        let all = masks();
        assert_eq!(all.len(), 5334);
        for (n, mask) in &all {
            assert_eq!(super::mask(*n, Size::X), Some(*mask), "{n:#x}");
            // In four bytes: the ones that say the same in both halves.
            if mask.0 >> 12 == 0 {
                assert_eq!(super::mask(n & 0xffff_ffff, Size::W), Some(*mask), "{n:#x}");
            }
        }
        // What an assembler says of some of them.
        assert_eq!(super::mask(0xff, Size::X), Some(Mask(0x1007)));
        assert_eq!(super::mask(0x8000_0001, Size::W), Some(Mask(0x0041)));
        assert_eq!(
            super::mask(0x5555_5555_5555_5555, Size::X),
            Some(Mask(0x003c))
        );
        let is: std::collections::HashSet<u64> = all.iter().map(|(n, _)| *n).collect();
        assert_eq!(is.len(), all.len(), "each is said one way");
        let mut random = Random::new(64);
        let mut others = vec![0, u64::MAX, 5, 0x1_0000_0001, 0xff00_ff01];
        // Near a mask, and anywhere.
        for _ in 0..20_000 {
            let near = all[random.below(all.len())].0 ^ 1 << random.below(64);
            others.extend([near, random.word(), random.int() as u64]);
        }
        for n in others {
            assert_eq!(super::mask(n, Size::X).is_some(), is.contains(&n), "{n:#x}");
            let low = n & 0xffff_ffff;
            let twice = is.contains(&(low | low << 32));
            assert_eq!(super::mask(n, Size::W).is_some(), twice, "{n:#x}");
        }
    }

    /// What a few words leave in the registers, for the instructions the
    /// rules make. A register is 31 where it is the stack's top.
    #[derive(Default)]
    struct Machine {
        regs: [u64; 32],
        /// The place that was read or written, and how many bytes.
        touched: Option<(u64, i32)>,
        /// The number that was compared with, and the register.
        compared: Option<(u8, i64, Size)>,
    }

    impl Machine {
        fn run(&mut self, words: &[u32]) {
            for w in words {
                let w = *w;
                let (to, a, b) = (
                    (w & 31) as usize,
                    (w >> 5 & 31) as usize,
                    (w >> 16 & 31) as usize,
                );
                let wide = w >> 31 == 1;
                let cut = |n: u64| if wide { n } else { n & 0xffff_ffff };
                if w & 0x1f80_0000 == 0x1280_0000 {
                    // movn, movz, movk
                    let part = u64::from(w >> 5 & 0xffff) << (16 * (w >> 21 & 3));
                    let field = 0xffffu64 << (16 * (w >> 21 & 3));
                    self.regs[to] = cut(match w >> 29 & 3 {
                        0 => !part,
                        2 => part,
                        3 => self.regs[to] & !field | part,
                        _ => panic!("{w:08x}"),
                    });
                } else if w & 0x7f80_0000 == 0x3200_0000 && a == 31 {
                    // orr with a mask, of a zero
                    self.regs[to] = cut(said(Mask(w >> 10 & 0x1fff)));
                } else if w & 0x1f00_0000 == 0x1100_0000 {
                    // add, sub and the two that leave flags, with a constant
                    let n = u64::from(w >> 10 & 0xfff) << (12 * (w >> 22 & 1));
                    let n = if w >> 30 & 1 == 1 {
                        (n as i64).wrapping_neg()
                    } else {
                        n as i64
                    };
                    match w >> 29 & 1 {
                        0 => self.regs[to] = self.regs[a].wrapping_add(n as u64),
                        _ => {
                            assert_eq!(to, 31, "{w:08x} leaves flags alone");
                            let size = if wide { Size::X } else { Size::W };
                            self.compared = Some((a as u8, n.wrapping_neg(), size));
                        }
                    }
                } else if w & 0xffe0_fc00 == 0x8b20_6000 {
                    self.regs[to] = self.regs[a].wrapping_add(self.regs[b]);
                } else if w & 0x7fe0_fc1f == 0x6b00_001f {
                    // cmp of two registers
                    let size = if wide { Size::X } else { Size::W };
                    let with = match size {
                        Size::X => self.regs[b] as i64,
                        _ => i64::from(self.regs[b] as i32),
                    };
                    self.compared = Some((a as u8, with, size));
                } else if w & 0x3b00_0000 == 0x3900_0000 {
                    let bytes = 1 << (w >> 30);
                    let on = u64::from(w >> 10 & 0xfff) * bytes as u64;
                    self.touched = Some((self.regs[a].wrapping_add(on), bytes));
                } else if w & 0x3b20_0c00 == 0x3800_0000 {
                    let on = i64::from((w >> 12 & 0x1ff) as i32) << 55 >> 55;
                    self.touched = Some((self.regs[a].wrapping_add(on as u64), 1 << (w >> 30)));
                } else if w & 0x3b20_fc00 == 0x3820_6800 {
                    let at = self.regs[a].wrapping_add(self.regs[b]);
                    self.touched = Some((at, 1 << (w >> 30)));
                } else {
                    panic!("{w:08x} is none of a rule's");
                }
            }
        }
    }

    fn numbers() -> Vec<i64> {
        let mut random = Random::new(16);
        let mut all = vec![
            0,
            1,
            -1,
            4095,
            4096,
            -4095,
            -4096,
            0xfff_000,
            0x1_000_000,
            -0xfff_fff,
        ];
        for n in 0..64 {
            let one = 1i64 << n;
            all.extend([
                one,
                one.wrapping_sub(1),
                one.wrapping_neg(),
                !(0xffff << (n & 48)),
            ]);
        }
        all.extend(MASKS.iter().map(|n| *n as i64));
        all.extend((0..4000).flat_map(|_| [random.int(), random.word() as i64]));
        all.push(0x1234_0000_5678_0000);
        all.push(0x1234_ffff_5678_ffff);
        all
    }

    #[test]
    fn a_constant_is_what_its_words_make() {
        let parts = |n: u64, of: u16| (0..4).filter(|at| (n >> (16 * at)) as u16 != of).count();
        for n in numbers() {
            let n = n as u64;
            let mut asm = Asm::default();
            asm.constant(Reg(9), n);
            let mut machine = Machine::default();
            machine.regs[9] = 0x5a5a_5a5a_5a5a_5a5a;
            machine.run(&asm.words);
            assert_eq!(machine.regs[9], n, "{n:#x}: {:x?}", asm.words);
            // One for each sixteen bits that differ from what most are, and
            // one where a mask says it.
            let least = parts(n, 0).min(parts(n, 0xffff)).max(1);
            let most = if mask(n, Size::X).is_some() { 1 } else { least };
            assert!(asm.words.len() <= most, "{n:#x}: {:x?}", asm.words);
        }
    }

    #[test]
    fn a_place_is_reached_however_far_it_is() {
        let far = [
            0, 1, 8, 255, 256, -1, -256, -257, 32760, 32768, 4095, 4096, 16380, 16384,
        ];
        let far = far
            .into_iter()
            .chain([65528, 65536, -65536, i32::MAX, i32::MIN, 1 << 20]);
        for disp in far.collect::<Vec<_>>() {
            for size in [Size::B, Size::H, Size::W, Size::X] {
                for float in [false, true] {
                    if float && size != Size::X {
                        continue;
                    }
                    for write in [false, true] {
                        let mut asm = Asm::default();
                        let at = Mem::at(Reg(31), disp);
                        match (float, write) {
                            (false, false) => asm.load(size, Reg(3), at),
                            (false, true) => asm.store(size, at, Reg(3)),
                            (true, false) => asm.fload(D(3), at),
                            (true, true) => asm.fstore(at, D(3)),
                        }
                        let mut machine = Machine::default();
                        machine.regs[31] = 0x7000_0000_0000;
                        machine.run(&asm.words);
                        let there = machine.regs[31].wrapping_add(i64::from(disp) as u64);
                        assert_eq!(machine.touched, Some((there, size.bytes())), "{disp}");
                        let last = asm.words.last().expect("an instruction");
                        assert_eq!(last & 31, 3, "the register");
                        assert_eq!(last >> 26 & 1 == 1, float, "{disp}");
                        assert_eq!(last >> 22 & 3 == 0, write, "{disp}");
                        let bytes = size.bytes();
                        let near = (-256..256).contains(&disp)
                            || (disp >= 0 && disp % bytes == 0 && disp / bytes < 4096);
                        assert_eq!(asm.words.len() == 1, near, "{disp}: {:x?}", asm.words);
                    }
                }
            }
        }
    }

    #[test]
    fn a_sum_and_a_comparison_take_any_number() {
        for n in numbers() {
            for (to, a) in [
                (Reg(3), Reg(4)),
                (Reg(31), Reg(31)),
                (Reg(5), Reg(31)),
                (Reg(6), Reg(6)),
            ] {
                let mut asm = Asm::default();
                asm.add_i(to, a, n);
                let mut machine = Machine::default();
                machine.regs[usize::from(a.0)] = 0x1111_2222_3333_4440;
                machine.run(&asm.words);
                let sum = 0x1111_2222_3333_4440_u64.wrapping_add(n as u64);
                assert_eq!(
                    machine.regs[usize::from(to.0)],
                    sum,
                    "{n:#x}: {:x?}",
                    asm.words
                );
                let size = n.unsigned_abs();
                let most = if size < 1 << 12 { 1 } else { 2 };
                assert!(size >= 1 << 24 || asm.words.len() <= most, "{n:#x}");
            }
            for size in [Size::W, Size::X] {
                let mut asm = Asm::default();
                asm.cmp_i(size, Reg(7), n);
                let mut machine = Machine::default();
                machine.run(&asm.words);
                let with = if size == Size::X {
                    n
                } else {
                    i64::from(n as i32)
                };
                assert_eq!(
                    machine.compared,
                    Some((7, with, size)),
                    "{n:#x}: {:x?}",
                    asm.words
                );
                // Zero is taken away, never added: adding leaves no carry.
                assert!(with != 0 || asm.words == [size.wide() | 0x7100_001f | 7 << 5]);
            }
        }
        // A mask that is none goes by the spare register.
        let mut asm = Asm::default();
        asm.logic_i(Alu::And, Size::X, Reg(1), Reg(2), 0xff);
        asm.logic_i(Alu::Eor, Size::X, Reg(1), Reg(2), 5);
        asm.logic_i(Alu::Orr, Size::X, Reg(1), Reg(2), 0);
        let (mut one, mut far, mut none) = (Asm::default(), Asm::default(), Asm::default());
        one.logic_mask(
            Alu::And,
            Size::X,
            Reg(1),
            Reg(2),
            mask(0xff, Size::X).unwrap(),
        );
        far.constant(SPARE, 5);
        far.alu(Alu::Eor, Size::X, Reg(1), Reg(2), SPARE);
        none.constant(SPARE, 0);
        none.alu(Alu::Orr, Size::X, Reg(1), Reg(2), SPARE);
        assert_eq!(asm.words, [one.words, far.words, none.words].concat());
    }

    #[test]
    fn a_float_is_short_where_eight_bits_say_it() {
        // Every one of the 256, as the machine reads them.
        let mut short = std::collections::HashSet::new();
        for said in 0..256u64 {
            let (sign, far, low) = (said >> 7, said >> 6 & 1, said & 0x3f);
            let power = (far ^ 1) << 10 | (far * 0xff) << 2 | low >> 4;
            let bits = sign << 63 | power << 52 | (low & 15) << 48;
            assert_eq!(
                short_float(bits),
                Some(said as u32),
                "{}",
                f64::from_bits(bits)
            );
            short.insert(bits);
        }
        let mut random = Random::new(8);
        let near = short
            .iter()
            .flat_map(|bits| [bits ^ 1, bits ^ 1 << 47, bits ^ 1 << 62]);
        let others: Vec<u64> = near.chain((0..4000).map(|_| random.word())).collect();
        for bits in others.into_iter().chain([0, 1 << 63, f64::NAN.to_bits()]) {
            assert_eq!(
                short_float(bits).is_some(),
                short.contains(&bits),
                "{bits:#x}"
            );
            let mut asm = Asm::default();
            asm.float(D(2), bits);
            let one = bits == 0 || short.contains(&bits);
            assert_eq!(asm.words.len() == 1, one, "{bits:#x}");
            if !one {
                let mut machine = Machine::default();
                machine.run(&asm.words[..asm.words.len() - 1]);
                assert_eq!(machine.regs[16], bits, "by the spare register");
                assert_eq!(asm.words.last(), Some(&(0x9e67_0000 | 16 << 5 | 2)));
            }
        }
    }

    #[test]
    fn a_jump_reaches_as_far_as_its_field_says() {
        assert!(reaches((1 << 27) - 4, 26) && reaches(-(1 << 27), 26));
        assert!(!reaches(1 << 27, 26) && !reaches(-(1 << 27) - 4, 26));
        assert!(reaches((1 << 20) - 4, 19) && !reaches(1 << 20, 19));
        assert!(reaches(-(1 << 15), 14) && !reaches(-(1 << 15) - 4, 14));
        assert!(!reaches(2, 26), "a word is four bytes");
    }
}
