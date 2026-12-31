// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2

//! x86-64's instructions, as bytes (decision 0011, section 6).
//!
//! One function for each shape an instruction has: which kinds of places it
//! works on. Only what the back end uses is here, and nothing that a machine
//! of the first x86-64 generation does not have. Each takes the shortest
//! encoding there is for its operands, and moves no flags that its name does
//! not speak of.
//!
//! They are held to what an assembler makes of the same instructions, with
//! every register in every place and the edges of every constant
//! (`x64.table`; the tests say how it is made).

/// A general register, by the machine's number.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Reg(pub u8);

#[allow(missing_docs)]
impl Reg {
    pub const RAX: Reg = Reg(0);
    pub const RCX: Reg = Reg(1);
    pub const RDX: Reg = Reg(2);
    pub const RBX: Reg = Reg(3);
    pub const RSP: Reg = Reg(4);
    pub const RBP: Reg = Reg(5);
    pub const RSI: Reg = Reg(6);
    pub const RDI: Reg = Reg(7);
    pub const R8: Reg = Reg(8);
    pub const R9: Reg = Reg(9);
    pub const R10: Reg = Reg(10);
    pub const R11: Reg = Reg(11);
    pub const R12: Reg = Reg(12);
    pub const R13: Reg = Reg(13);
    pub const R14: Reg = Reg(14);
    pub const R15: Reg = Reg(15);
}

/// A float register, by the machine's number.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Xmm(pub u8);

/// How much of a register or of memory an instruction works on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    /// A byte.
    B,
    /// Four bytes. Written to a register, they clear what is above them.
    D,
    /// Eight bytes.
    Q,
}

/// A place in memory: a register, a second one times 1, 2, 4 or 8, and so
/// many bytes on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mem {
    /// The register that is added as it is.
    pub base: Reg,
    /// The one that is multiplied by two to this power, 3 at most. It is
    /// never `RSP`.
    pub index: Option<(Reg, u8)>,
    /// What is added to them.
    pub disp: i32,
}

impl Mem {
    /// So many bytes on from what a register holds.
    pub fn at(base: Reg, disp: i32) -> Mem {
        Mem {
            base,
            index: None,
            disp,
        }
    }
}

/// An operation on two ints that leaves its result in the first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(missing_docs)]
pub enum Alu {
    Add = 0,
    Or = 1,
    And = 4,
    Sub = 5,
    Xor = 6,
    /// Leaves nothing but the flags of `Sub`.
    Cmp = 7,
}

/// An operation on two floats that leaves its result in the first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(missing_docs)]
pub enum Sse {
    Add = 0x58,
    Mul = 0x59,
    Sub = 0x5c,
    Div = 0x5e,
    /// Of the second alone.
    Sqrt = 0x51,
}

/// What the flags have to say.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cc {
    /// Signed overflow.
    O = 0,
    /// None.
    No = 1,
    /// Below, without signs; after a comparison of floats, less or no order.
    B = 2,
    /// At or above, without signs.
    Ae = 3,
    /// Equal, zero; after a comparison of floats, or no order.
    E = 4,
    /// Not equal, not zero.
    Ne = 5,
    /// At or below, without signs.
    Be = 6,
    /// Above, without signs.
    A = 7,
    /// Below zero, as the result is written.
    S = 8,
    /// Not below.
    Ns = 9,
    /// After a comparison of floats: they have no order.
    P = 10,
    /// They have one.
    Np = 11,
    /// Less.
    L = 12,
    /// Greater or equal.
    Ge = 13,
    /// Less or equal.
    Le = 14,
    /// Greater.
    G = 15,
}

impl Cc {
    /// The one with that number.
    pub fn of(number: u8) -> Cc {
        const ALL: [Cc; 16] = [
            Cc::O,
            Cc::No,
            Cc::B,
            Cc::Ae,
            Cc::E,
            Cc::Ne,
            Cc::Be,
            Cc::A,
            Cc::S,
            Cc::Ns,
            Cc::P,
            Cc::Np,
            Cc::L,
            Cc::Ge,
            Cc::Le,
            Cc::G,
        ];
        ALL[usize::from(number & 15)]
    }

    /// What holds where this does not.
    pub fn otherwise(self) -> Cc {
        match self {
            Cc::O => Cc::No,
            Cc::No => Cc::O,
            Cc::B => Cc::Ae,
            Cc::Ae => Cc::B,
            Cc::E => Cc::Ne,
            Cc::Ne => Cc::E,
            Cc::Be => Cc::A,
            Cc::A => Cc::Be,
            Cc::S => Cc::Ns,
            Cc::Ns => Cc::S,
            Cc::P => Cc::Np,
            Cc::Np => Cc::P,
            Cc::L => Cc::Ge,
            Cc::Ge => Cc::L,
            Cc::Le => Cc::G,
            Cc::G => Cc::Le,
        }
    }
}

/// A register or a place in memory, where an instruction takes either.
#[derive(Clone, Copy)]
enum Rm {
    Reg(u8),
    Mem(Mem),
}

/// Machine code being put together.
#[derive(Clone, Debug, Default)]
pub struct Asm {
    /// The bytes so far.
    pub code: Vec<u8>,
}

impl Asm {
    fn byte(&mut self, b: u8) {
        self.code.push(b);
    }

    fn word(&mut self, n: i32) {
        self.code.extend(n.to_le_bytes());
    }

    /// An instruction: its prefix, whether it works on 64 bits, its opcode,
    /// the register in its middle field, and what it takes beside that.
    /// `low` says that a byte register is named, which takes a prefix of its
    /// own for four of them.
    fn op(&mut self, prefix: u8, w: bool, low: bool, opcode: &[u8], reg: u8, rm: Rm) {
        if prefix != 0 {
            self.byte(prefix);
        }
        let (x, b) = match rm {
            Rm::Reg(r) => (0, r >> 3),
            Rm::Mem(m) => (m.index.map_or(0, |(i, _)| i.0 >> 3), m.base.0 >> 3),
        };
        let rex = u8::from(w) << 3 | (reg >> 3) << 2 | x << 1 | b;
        if rex != 0 || low {
            self.byte(0x40 | rex);
        }
        self.code.extend(opcode);
        let reg = (reg & 7) << 3;
        let m = match rm {
            Rm::Reg(r) => return self.byte(0xc0 | reg | r & 7),
            Rm::Mem(m) => m,
        };
        // `RBP` and `R13` with nothing added are the encoding of something
        // else, so a zero is added.
        let far = match m.disp {
            0 if m.base.0 & 7 != 5 => 0x00,
            -128..=127 => 0x40,
            _ => 0x80,
        };
        match m.index {
            // `RSP` and `R12` are the encoding of a second register.
            None if m.base.0 & 7 != 4 => self.byte(far | reg | m.base.0 & 7),
            index => {
                debug_assert_ne!(index.map(|(i, _)| i), Some(Reg::RSP));
                let (index, scale) = index.map_or((4, 0), |(i, scale)| (i.0 & 7, scale));
                self.byte(far | reg | 4);
                self.byte(scale << 6 | index << 3 | m.base.0 & 7);
            }
        }
        match far {
            0x00 => {}
            0x40 => self.byte(m.disp as u8),
            _ => self.word(m.disp),
        }
    }

    /// The same where the opcode for a byte is one less.
    fn sized(&mut self, size: Size, opcode: u8, reg: u8, rm: Rm, low: bool) {
        let opcode = opcode - u8::from(size == Size::B);
        let low = low && size == Size::B;
        self.op(0, size == Size::Q, low, &[opcode], reg, rm);
    }

    // ----- moves -----------------------------------------------------------------

    /// `to = from`, all of it.
    pub fn mov(&mut self, to: Reg, from: Reg) {
        self.op(0, true, false, &[0x89], from.0, Rm::Reg(to.0));
    }

    /// `to = n`. The flags stay as they are.
    pub fn mov_i(&mut self, to: Reg, n: i64) {
        if let Ok(n) = u32::try_from(n) {
            // Four bytes clear the four above them.
            if to.0 > 7 {
                self.byte(0x41);
            }
            self.byte(0xb8 | to.0 & 7);
            self.word(n as i32);
        } else if let Ok(n) = i32::try_from(n) {
            self.op(0, true, false, &[0xc7], 0, Rm::Reg(to.0));
            self.word(n);
        } else {
            self.byte(0x48 | to.0 >> 3);
            self.byte(0xb8 | to.0 & 7);
            self.code.extend(n.to_le_bytes());
        }
    }

    /// `to = 0`, in fewer bytes, and the flags are lost.
    pub fn zero(&mut self, to: Reg) {
        let rm = Rm::Reg(to.0);
        self.op(0, false, false, &[0x31], to.0, rm);
    }

    /// Four or eight bytes of memory. Four clear what is above them.
    pub fn load(&mut self, size: Size, to: Reg, from: Mem) {
        debug_assert_ne!(size, Size::B, "a byte is widened: `load_b`");
        self.sized(size, 0x8b, to.0, Rm::Mem(from), false);
    }

    /// One byte of memory, zeros above it.
    pub fn load_b(&mut self, to: Reg, from: Mem) {
        self.op(0, false, false, &[0x0f, 0xb6], to.0, Rm::Mem(from));
    }

    /// Two bytes of memory, zeros above them.
    pub fn load_w(&mut self, to: Reg, from: Mem) {
        self.op(0, false, false, &[0x0f, 0xb7], to.0, Rm::Mem(from));
    }

    /// Four bytes of memory, their sign above them.
    pub fn load_signed(&mut self, to: Reg, from: Mem) {
        self.op(0, true, false, &[0x63], to.0, Rm::Mem(from));
    }

    /// A register's low bytes go to memory.
    pub fn store(&mut self, size: Size, to: Mem, from: Reg) {
        let low = from.0 > 3;
        self.sized(size, 0x89, from.0, Rm::Mem(to), low);
    }

    /// A constant goes to memory. Of eight bytes the upper four are its sign.
    pub fn store_i(&mut self, size: Size, to: Mem, n: i32) {
        self.sized(size, 0xc7, 0, Rm::Mem(to), false);
        match size {
            Size::B => self.byte(n as u8),
            _ => self.word(n),
        }
    }

    /// `to` is the low byte of `from`, zeros above it.
    pub fn widen_b(&mut self, to: Reg, from: Reg) {
        let low = from.0 > 3;
        self.op(0, false, low, &[0x0f, 0xb6], to.0, Rm::Reg(from.0));
    }

    /// `to` is the low four bytes of `from`, zeros above them.
    pub fn widen_d(&mut self, to: Reg, from: Reg) {
        self.op(0, false, false, &[0x89], from.0, Rm::Reg(to.0));
    }

    /// `to` is the address itself.
    pub fn lea(&mut self, to: Reg, of: Mem) {
        self.op(0, true, false, &[0x8d], to.0, Rm::Mem(of));
    }

    /// `to` is the address so many bytes on from the end of this
    /// instruction. Where the four bytes lie that say how many.
    pub fn lea_here(&mut self, to: Reg, on: i32) -> usize {
        self.byte(0x48 | (to.0 >> 3) << 2);
        self.byte(0x8d);
        self.byte((to.0 & 7) << 3 | 5);
        self.word(on);
        self.code.len() - 4
    }

    // ----- ints ------------------------------------------------------------------

    /// `to = to op with`.
    pub fn alu(&mut self, op: Alu, size: Size, to: Reg, with: Reg) {
        let low = to.0 > 3 || with.0 > 3;
        self.sized(size, (op as u8) << 3 | 1, with.0, Rm::Reg(to.0), low);
    }

    /// `to = to op [with]`.
    pub fn alu_m(&mut self, op: Alu, size: Size, to: Reg, with: Mem) {
        let low = to.0 > 3;
        self.sized(size, (op as u8) << 3 | 3, to.0, Rm::Mem(with), low);
    }

    /// `[to] = [to] op with`.
    pub fn alu_to_m(&mut self, op: Alu, size: Size, to: Mem, with: Reg) {
        let low = with.0 > 3;
        self.sized(size, (op as u8) << 3 | 1, with.0, Rm::Mem(to), low);
    }

    /// `to = to op n`. To eight bytes the constant comes with its sign.
    pub fn alu_i(&mut self, op: Alu, size: Size, to: Reg, n: i32) {
        // `RAX` has a shorter form where the constant does not.
        if to == Reg::RAX && (size == Size::B || i8::try_from(n).is_err()) {
            if size == Size::Q {
                self.byte(0x48);
            }
            self.byte((op as u8) << 3 | 4 | u8::from(size != Size::B));
            return match size {
                Size::B => self.byte(n as u8),
                _ => self.word(n),
            };
        }
        self.alu_any(op, size, Rm::Reg(to.0), to.0 > 3, n);
    }

    /// `[to] = [to] op n`.
    pub fn alu_i_to_m(&mut self, op: Alu, size: Size, to: Mem, n: i32) {
        self.alu_any(op, size, Rm::Mem(to), false, n);
    }

    fn alu_any(&mut self, op: Alu, size: Size, rm: Rm, low: bool, n: i32) {
        let short = i8::try_from(n).is_ok();
        match size {
            Size::B => self.op(0, false, low, &[0x80], op as u8, rm),
            _ => {
                let opcode = if short { 0x83 } else { 0x81 };
                self.op(0, size == Size::Q, false, &[opcode], op as u8, rm);
            }
        }
        match size == Size::B || short {
            true => self.byte(n as u8),
            false => self.word(n),
        }
    }

    /// The flags of `a and b`.
    pub fn test(&mut self, size: Size, a: Reg, b: Reg) {
        let low = a.0 > 3 || b.0 > 3;
        self.sized(size, 0x85, b.0, Rm::Reg(a.0), low);
    }

    /// The flags of `[a] & b`, which reads what lies there.
    pub fn test_m(&mut self, size: Size, a: Mem, b: Reg) {
        self.sized(size, 0x85, b.0, Rm::Mem(a), b.0 > 3);
    }

    /// `to = to * with`; the overflow flag says whether that is it.
    pub fn imul(&mut self, to: Reg, with: Reg) {
        self.op(0, true, false, &[0x0f, 0xaf], to.0, Rm::Reg(with.0));
    }

    /// `to = to * [with]`, the same.
    pub fn imul_m(&mut self, to: Reg, with: Mem) {
        self.op(0, true, false, &[0x0f, 0xaf], to.0, Rm::Mem(with));
    }

    /// `to = from * n`, the same.
    pub fn imul_i(&mut self, to: Reg, from: Reg, n: i32) {
        match i8::try_from(n) {
            Ok(n) => {
                self.op(0, true, false, &[0x6b], to.0, Rm::Reg(from.0));
                self.byte(n as u8);
            }
            Err(_) => {
                self.op(0, true, false, &[0x69], to.0, Rm::Reg(from.0));
                self.word(n);
            }
        }
    }

    /// `to = -to`.
    pub fn neg(&mut self, to: Reg) {
        self.op(0, true, false, &[0xf7], 3, Rm::Reg(to.0));
    }

    /// `to = to >> n`, zeros behind it.
    pub fn shr(&mut self, to: Reg, n: u8) {
        self.shift(5, to, n);
    }

    /// `to = to << n`.
    pub fn shl(&mut self, to: Reg, n: u8) {
        self.shift(4, to, n);
    }

    /// `to = to >> n`, its sign behind it.
    pub fn sar(&mut self, to: Reg, n: u8) {
        self.shift(7, to, n);
    }

    /// `RDX:RAX` is the whole of `RAX * by`.
    pub fn imul_whole(&mut self, by: Reg) {
        self.op(0, true, false, &[0xf7], 5, Rm::Reg(by.0));
    }

    fn shift(&mut self, which: u8, to: Reg, n: u8) {
        debug_assert!(n < 64);
        if n == 1 {
            return self.op(0, true, false, &[0xd1], which, Rm::Reg(to.0));
        }
        self.op(0, true, false, &[0xc1], which, Rm::Reg(to.0));
        self.byte(n);
    }

    /// The bit with that number is set.
    pub fn set_bit(&mut self, to: Reg, n: u8) {
        self.op(0, true, false, &[0x0f, 0xba], 5, Rm::Reg(to.0));
        self.byte(n);
    }

    /// `RDX` is the sign of `RAX`, 64 times.
    pub fn cqo(&mut self) {
        self.code.extend([0x48, 0x99]);
    }

    /// `RDX:RAX` divided by `by`: the quotient in `RAX`, the remainder in
    /// `RDX`. The machine stops where `by` is zero or the quotient is no int.
    pub fn idiv(&mut self, by: Reg) {
        self.op(0, true, false, &[0xf7], 7, Rm::Reg(by.0));
    }

    /// The low byte of `to` is 1 where the flags say so, and else 0.
    pub fn set(&mut self, cc: Cc, to: Reg) {
        self.op(
            0,
            false,
            to.0 > 3,
            &[0x0f, 0x90 | cc as u8],
            0,
            Rm::Reg(to.0),
        );
    }

    /// `to = from` where the flags say so.
    pub fn cmov(&mut self, cc: Cc, to: Reg, from: Reg) {
        self.op(
            0,
            true,
            false,
            &[0x0f, 0x40 | cc as u8],
            to.0,
            Rm::Reg(from.0),
        );
    }

    /// `to = [from]` where the flags say so. The place is read either way.
    pub fn cmov_m(&mut self, cc: Cc, to: Reg, from: Mem) {
        self.op(
            0,
            true,
            false,
            &[0x0f, 0x40 | cc as u8],
            to.0,
            Rm::Mem(from),
        );
    }

    // ----- floats ----------------------------------------------------------------

    /// `to = from`.
    pub fn fmov(&mut self, to: Xmm, from: Xmm) {
        self.op(0, false, false, &[0x0f, 0x28], to.0, Rm::Reg(from.0));
    }

    /// `to = 0.0`.
    pub fn fzero(&mut self, to: Xmm) {
        self.fxor(to, to);
    }

    /// The bits one of the two has.
    pub fn fxor(&mut self, to: Xmm, with: Xmm) {
        self.op(0, false, false, &[0x0f, 0x57], to.0, Rm::Reg(with.0));
    }

    /// A float of memory.
    pub fn fload(&mut self, to: Xmm, from: Mem) {
        self.op(0xf2, false, false, &[0x0f, 0x10], to.0, Rm::Mem(from));
    }

    /// A float goes to memory.
    pub fn fstore(&mut self, to: Mem, from: Xmm) {
        self.op(0xf2, false, false, &[0x0f, 0x11], from.0, Rm::Mem(to));
    }

    /// Sixteen bytes of memory, on any address.
    pub fn fload_whole(&mut self, to: Xmm, from: Mem) {
        self.op(0, false, false, &[0x0f, 0x10], to.0, Rm::Mem(from));
    }

    /// A whole register goes to memory, on any address.
    pub fn fstore_whole(&mut self, to: Mem, from: Xmm) {
        self.op(0, false, false, &[0x0f, 0x11], from.0, Rm::Mem(to));
    }

    /// `to` is the float with these bits.
    pub fn fbits(&mut self, to: Xmm, from: Reg) {
        self.op(0x66, true, false, &[0x0f, 0x6e], to.0, Rm::Reg(from.0));
    }

    /// `to` is the bits of the float.
    pub fn bits(&mut self, to: Reg, from: Xmm) {
        self.op(0x66, true, false, &[0x0f, 0x7e], from.0, Rm::Reg(to.0));
    }

    /// `to = to op with`.
    pub fn sse(&mut self, op: Sse, to: Xmm, with: Xmm) {
        self.op(0xf2, false, false, &[0x0f, op as u8], to.0, Rm::Reg(with.0));
    }

    /// `to = to op [with]`.
    pub fn sse_m(&mut self, op: Sse, to: Xmm, with: Mem) {
        self.op(0xf2, false, false, &[0x0f, op as u8], to.0, Rm::Mem(with));
    }

    /// The flags of two floats: `A`, `Ae`, `E`, `B`, `Be` as of ints without
    /// signs, and where they have no order `P`, `E` and `B` all hold.
    pub fn fcmp(&mut self, a: Xmm, b: Xmm) {
        self.op(0x66, false, false, &[0x0f, 0x2e], a.0, Rm::Reg(b.0));
    }

    /// The same with one of memory.
    pub fn fcmp_m(&mut self, a: Xmm, b: Mem) {
        self.op(0x66, false, false, &[0x0f, 0x2e], a.0, Rm::Mem(b));
    }

    /// `to` is the float nearest to the int. The rest of `to` stays, so the
    /// machine waits for what was last in it: it is cleared first.
    pub fn float_of(&mut self, to: Xmm, from: Reg) {
        self.op(0xf2, true, false, &[0x0f, 0x2a], to.0, Rm::Reg(from.0));
    }

    /// The same of an int in memory.
    pub fn float_of_m(&mut self, to: Xmm, from: Mem) {
        self.op(0xf2, true, false, &[0x0f, 0x2a], to.0, Rm::Mem(from));
    }

    /// `to` is the float without what is behind its point, where that is an int.
    pub fn int_of(&mut self, to: Reg, from: Xmm) {
        self.op(0xf2, true, false, &[0x0f, 0x2c], to.0, Rm::Reg(from.0));
    }

    // ----- sixteen bytes at once -----------------------------------------------------

    /// The low eight bytes of `to` stay, and behind them come those of `with`.
    pub fn low_halves(&mut self, to: Xmm, with: Xmm) {
        self.op(0x66, false, false, &[0x0f, 0x6c], to.0, Rm::Reg(with.0));
    }

    /// Each byte of `to` that is the same in `with` is 255, and each other 0.
    pub fn same_bytes(&mut self, to: Xmm, with: Xmm) {
        self.op(0x66, false, false, &[0x0f, 0x74], to.0, Rm::Reg(with.0));
    }

    /// `to` has the upper bit of each byte of `from`, that of the first one
    /// lowest, and zeros above the sixteen.
    pub fn upper_bits(&mut self, to: Reg, from: Xmm) {
        self.op(0x66, false, false, &[0x0f, 0xd7], to.0, Rm::Reg(from.0));
    }

    /// `to` is the number of the lowest bit that is one in the low 32 of
    /// `from`, which has one there.
    pub fn lowest_bit(&mut self, to: Reg, from: Reg) {
        self.op(0, false, false, &[0x0f, 0xbc], to.0, Rm::Reg(from.0));
    }

    /// The low 32 bits of `to` are moved down by as many as `RCX` says, less
    /// than 32.
    pub fn shr_by_rcx(&mut self, to: Reg) {
        self.op(0, false, false, &[0xd3], 5, Rm::Reg(to.0));
    }

    // ----- where it goes on --------------------------------------------------------

    /// On, so many bytes from the end of this instruction, where the flags
    /// say so. Where the four bytes lie that say how many.
    pub fn jcc(&mut self, cc: Cc, on: i32) -> usize {
        self.code.extend([0x0f, 0x80 | cc as u8]);
        self.word(on);
        self.code.len() - 4
    }

    /// The same, at most 128 bytes away.
    pub fn jcc_near(&mut self, cc: Cc, on: i8) -> usize {
        self.code.extend([0x70 | cc as u8, on as u8]);
        self.code.len() - 1
    }

    /// On, so many bytes from the end of this instruction.
    pub fn jmp(&mut self, on: i32) -> usize {
        self.byte(0xe9);
        self.word(on);
        self.code.len() - 4
    }

    /// The same, at most 128 bytes away.
    pub fn jmp_near(&mut self, on: i8) -> usize {
        self.code.extend([0xeb, on as u8]);
        self.code.len() - 1
    }

    /// On at the address a register holds.
    pub fn jmp_to(&mut self, to: Reg) {
        self.op(0, false, false, &[0xff], 4, Rm::Reg(to.0));
    }

    /// Call the function so many bytes from the end of this instruction.
    pub fn call(&mut self, on: i32) -> usize {
        self.byte(0xe8);
        self.word(on);
        self.code.len() - 4
    }

    /// Call the function whose address a register holds.
    pub fn call_to(&mut self, to: Reg) {
        self.op(0, false, false, &[0xff], 2, Rm::Reg(to.0));
    }

    /// Call the function whose address lies in memory.
    pub fn call_m(&mut self, at: Mem) {
        self.op(0, false, false, &[0xff], 2, Rm::Mem(at));
    }

    /// `RSP` is `RBP`, and `RBP` what lies there.
    pub fn leave(&mut self) {
        self.byte(0xc9);
    }

    /// Back to the caller.
    pub fn ret(&mut self) {
        self.byte(0xc3);
    }

    /// `RSP` goes down by eight, and `from` lies there.
    pub fn push(&mut self, from: Reg) {
        if from.0 > 7 {
            self.byte(0x41);
        }
        self.byte(0x50 | from.0 & 7);
    }

    /// The other way round.
    pub fn pop(&mut self, to: Reg) {
        if to.0 > 7 {
            self.byte(0x41);
        }
        self.byte(0x58 | to.0 & 7);
    }

    /// The machine stops.
    pub fn trap(&mut self) {
        self.code.extend([0x0f, 0x0b]);
    }

    /// One byte that nobody runs, and that stops the machine if somebody does.
    pub fn trap_byte(&mut self) {
        self.byte(0xcc);
    }

    /// Nothing, in so many bytes, as few instructions as there may be.
    pub fn nop(&mut self, mut n: usize) {
        const LONG: [&[u8]; 9] = [
            &[0x90],
            &[0x66, 0x90],
            &[0x0f, 0x1f, 0x00],
            &[0x0f, 0x1f, 0x40, 0x00],
            &[0x0f, 0x1f, 0x44, 0x00, 0x00],
            &[0x66, 0x0f, 0x1f, 0x44, 0x00, 0x00],
            &[0x0f, 0x1f, 0x80, 0x00, 0x00, 0x00, 0x00],
            &[0x0f, 0x1f, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00],
            &[0x66, 0x0f, 0x1f, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00],
        ];
        while n > 0 {
            let one = n.min(LONG.len());
            self.code.extend(LONG[one - 1]);
            n -= one;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [[&str; 16]; 3] = [
        [
            "al", "cl", "dl", "bl", "spl", "bpl", "sil", "dil", "r8b", "r9b", "r10b", "r11b",
            "r12b", "r13b", "r14b", "r15b",
        ],
        [
            "eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "r8d", "r9d", "r10d", "r11d",
            "r12d", "r13d", "r14d", "r15d",
        ],
        [
            "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11",
            "r12", "r13", "r14", "r15",
        ],
    ];

    fn r(size: Size, reg: Reg) -> &'static str {
        NAMES[size as usize][usize::from(reg.0)]
    }

    fn q(reg: Reg) -> &'static str {
        r(Size::Q, reg)
    }

    fn m(bytes: &str, m: Mem) -> String {
        let index = m
            .index
            .map(|(i, scale)| format!("+{}*{}", q(i), 1 << scale));
        let index = index.unwrap_or_default();
        format!("{bytes} ptr [{}{index}{:+}]", q(m.base), m.disp)
    }

    fn sized(size: Size, at: Mem) -> String {
        m(["byte", "dword", "qword"][size as usize], at)
    }

    /// Every shape: its name, and its instructions as an assembler reads them,
    /// each beside its bytes from here.
    struct Shapes(Vec<(&'static str, Vec<Said>)>);

    type Said = (String, Vec<u8>);

    impl Shapes {
        fn shape(&mut self, name: &'static str) {
            self.0.push((name, Vec::new()));
        }

        fn one(&mut self, text: String, make: impl FnOnce(&mut Asm)) {
            let mut asm = Asm::default();
            make(&mut asm);
            self.0.last_mut().expect("a shape").1.push((text, asm.code));
        }
    }

    fn shapes() -> Shapes {
        let regs: Vec<Reg> = (0..16).map(Reg).collect();
        let floats: Vec<Xmm> = (0..16).map(Xmm).collect();
        let pairs: Vec<(Reg, Reg)> = regs
            .iter()
            .flat_map(|a| regs.iter().map(|b| (*a, *b)))
            .collect();
        let sizes = [Size::B, Size::D, Size::Q];
        let edges = [0, 1, -1, 8, 127, -128, 128, -129, 4096, i32::MAX, i32::MIN];
        // Every base with every distance, every second register with every
        // power, and each of the registers that are special with the others.
        let mut places = Vec::new();
        for base in &regs {
            places.extend(edges.map(|disp| Mem::at(*base, disp)));
            for index in regs.iter().filter(|index| **index != Reg::RSP) {
                for (n, disp) in [0, 16, 4096].into_iter().enumerate() {
                    let scale = (index.0 as usize + n) as u8 % 4;
                    let index = Some((*index, scale));
                    places.push(Mem {
                        base: *base,
                        index,
                        disp,
                    });
                }
            }
        }
        let few: Vec<Mem> = places.iter().copied().step_by(37).collect();
        // Which register it is with has nothing to do with the place, but
        // for the prefix both share.
        let with = |n: usize| Reg((n * 7 % 16) as u8);
        let ccs = [
            Cc::O,
            Cc::No,
            Cc::B,
            Cc::Ae,
            Cc::E,
            Cc::Ne,
            Cc::Be,
            Cc::A,
            Cc::S,
            Cc::Ns,
            Cc::P,
            Cc::Np,
            Cc::L,
            Cc::Ge,
            Cc::Le,
            Cc::G,
        ];
        let cc_names = [
            "o", "no", "b", "ae", "e", "ne", "be", "a", "s", "ns", "p", "np", "l", "ge", "le", "g",
        ];
        let alus = [
            (Alu::Add, "add"),
            (Alu::Or, "or"),
            (Alu::And, "and"),
            (Alu::Sub, "sub"),
            (Alu::Xor, "xor"),
            (Alu::Cmp, "cmp"),
        ];
        let sses = [
            (Sse::Add, "addsd"),
            (Sse::Mul, "mulsd"),
            (Sse::Sub, "subsd"),
            (Sse::Div, "divsd"),
            (Sse::Sqrt, "sqrtsd"),
        ];
        let mut s = Shapes(Vec::new());

        s.shape("mov");
        for (a, b) in &pairs {
            s.one(format!("mov {}, {}", q(*a), q(*b)), |x| x.mov(*a, *b));
        }
        s.shape("mov_i");
        for a in &regs {
            for n in [0, 1, 255, i64::from(i32::MAX), i64::from(u32::MAX)] {
                s.one(format!("mov {}, {n}", r(Size::D, *a)), |x| x.mov_i(*a, n));
            }
            for n in [-1, i64::from(i32::MIN)] {
                s.one(format!("mov {}, {n}", q(*a)), |x| x.mov_i(*a, n));
            }
            for n in [i64::MIN, i64::MAX, 1 << 32, i64::from(i32::MIN) - 1] {
                s.one(format!("movabs {}, {n}", q(*a)), |x| x.mov_i(*a, n));
            }
        }
        s.shape("zero");
        for a in &regs {
            s.one(format!("xor {0}, {0}", r(Size::D, *a)), |x| x.zero(*a));
        }
        s.shape("load");
        for (n, at) in places.iter().enumerate() {
            let to = with(n);
            s.one(format!("mov {}, {}", q(to), sized(Size::Q, *at)), |x| {
                x.load(Size::Q, to, *at)
            });
        }
        for size in [Size::D, Size::Q] {
            for to in &regs {
                for at in &few {
                    s.one(format!("mov {}, {}", r(size, *to), sized(size, *at)), |x| {
                        x.load(size, *to, *at)
                    });
                }
            }
        }
        s.shape("load_b, load_w, load_signed");
        for to in &regs {
            for at in &few {
                s.one(
                    format!("movzx {}, {}", r(Size::D, *to), m("byte", *at)),
                    |x| x.load_b(*to, *at),
                );
                s.one(
                    format!("movzx {}, {}", r(Size::D, *to), m("word", *at)),
                    |x| x.load_w(*to, *at),
                );
                s.one(format!("movsxd {}, {}", q(*to), m("dword", *at)), |x| {
                    x.load_signed(*to, *at)
                });
            }
        }
        s.shape("store");
        for size in sizes {
            for from in &regs {
                for at in &few {
                    s.one(
                        format!("mov {}, {}", sized(size, *at), r(size, *from)),
                        |x| x.store(size, *at, *from),
                    );
                }
            }
        }
        s.shape("store_i");
        for size in sizes {
            for at in &few {
                for n in edges
                    .into_iter()
                    .filter(|n| size != Size::B || i8::try_from(*n).is_ok())
                {
                    s.one(format!("mov {}, {n}", sized(size, *at)), |x| {
                        x.store_i(size, *at, n)
                    });
                }
            }
        }
        s.shape("widen_b, widen_d");
        for (a, b) in &pairs {
            s.one(
                format!("movzx {}, {}", r(Size::D, *a), r(Size::B, *b)),
                |x| x.widen_b(*a, *b),
            );
            s.one(format!("mov {}, {}", r(Size::D, *a), r(Size::D, *b)), |x| {
                x.widen_d(*a, *b)
            });
        }
        s.shape("lea");
        for (n, at) in places.iter().enumerate() {
            let to = with(n);
            s.one(format!("lea {}, {}", q(to), m("qword", *at)), |x| {
                x.lea(to, *at)
            });
        }
        s.shape("lea_here");
        for to in &regs {
            for on in [0, 1, -1, 4096, i32::MAX, i32::MIN] {
                s.one(format!("lea {}, [rip{on:+}]", q(*to)), |x| {
                    x.lea_here(*to, on);
                });
            }
        }
        for (op, name) in alus {
            s.shape(
                ["add", "or", "and", "sub", "xor", "cmp"]
                    [alus.iter().position(|a| a.0 == op).unwrap()],
            );
            for size in sizes {
                // Which of them it is has nothing to do with the registers.
                let step = if op == Alu::Add { 1 } else { 11 };
                for (a, b) in pairs.iter().step_by(step) {
                    s.one(format!("{name} {}, {}", r(size, *a), r(size, *b)), |x| {
                        x.alu(op, size, *a, *b)
                    });
                }
                for (n, a) in regs.iter().enumerate() {
                    for at in few.iter().skip(n % 3).step_by(3 * step) {
                        s.one(
                            format!("{name} {}, {}", r(size, *a), sized(size, *at)),
                            |x| x.alu_m(op, size, *a, *at),
                        );
                        s.one(
                            format!("{name} {}, {}", sized(size, *at), r(size, *a)),
                            |x| x.alu_to_m(op, size, *at, *a),
                        );
                    }
                    for n in edges
                        .into_iter()
                        .filter(|n| size != Size::B || i8::try_from(*n).is_ok())
                    {
                        s.one(format!("{name} {}, {n}", r(size, *a)), |x| {
                            x.alu_i(op, size, *a, n)
                        });
                    }
                }
                for at in few.iter().step_by(4) {
                    for n in edges
                        .into_iter()
                        .filter(|n| size != Size::B || i8::try_from(*n).is_ok())
                    {
                        s.one(format!("{name} {}, {n}", sized(size, *at)), |x| {
                            x.alu_i_to_m(op, size, *at, n)
                        });
                    }
                }
            }
        }
        s.shape("test");
        for size in sizes {
            for (a, b) in &pairs {
                s.one(format!("test {}, {}", r(size, *a), r(size, *b)), |x| {
                    x.test(size, *a, *b)
                });
            }
            for (n, at) in few.iter().enumerate() {
                s.one(
                    format!("test {}, {}", sized(size, *at), r(size, with(n))),
                    |x| x.test_m(size, *at, with(n)),
                );
            }
        }
        s.shape("imul");
        for (a, b) in &pairs {
            s.one(format!("imul {}, {}", q(*a), q(*b)), |x| x.imul(*a, *b));
        }
        for (n, at) in few.iter().enumerate() {
            s.one(
                format!("imul {}, {}", q(with(n)), sized(Size::Q, *at)),
                |x| x.imul_m(with(n), *at),
            );
        }
        for (n, (a, b)) in pairs.iter().enumerate() {
            let n = edges[n % edges.len()];
            s.one(format!("imul {}, {}, {n}", q(*a), q(*b)), |x| {
                x.imul_i(*a, *b, n)
            });
        }
        s.shape("neg, idiv, imul_whole, cqo");
        for a in &regs {
            s.one(format!("neg {}", q(*a)), |x| x.neg(*a));
            s.one(format!("idiv {}", q(*a)), |x| x.idiv(*a));
            s.one(format!("imul {}", q(*a)), |x| x.imul_whole(*a));
        }
        s.one("cqo".to_string(), |x| x.cqo());
        s.shape("shr, shl, sar, set_bit");
        for a in &regs {
            for n in [0, 1, 2, 31, 32, 63] {
                s.one(format!("shr {}, {n}", q(*a)), |x| x.shr(*a, n));
                s.one(format!("shl {}, {n}", q(*a)), |x| x.shl(*a, n));
                s.one(format!("sar {}, {n}", q(*a)), |x| x.sar(*a, n));
                s.one(format!("bts {}, {n}", q(*a)), |x| x.set_bit(*a, n));
            }
        }
        s.shape("set");
        for (cc, name) in ccs.into_iter().zip(cc_names) {
            for a in &regs {
                s.one(format!("set{name} {}", r(Size::B, *a)), |x| x.set(cc, *a));
            }
        }
        s.shape("cmov");
        for (n, (a, b)) in pairs.iter().enumerate() {
            let (cc, name) = (ccs[n % ccs.len()], cc_names[n % ccs.len()]);
            s.one(format!("cmov{name} {}, {}", q(*a), q(*b)), |x| {
                x.cmov(cc, *a, *b)
            });
        }
        for (n, at) in few.iter().enumerate() {
            let (cc, name) = (ccs[n % ccs.len()], cc_names[n % ccs.len()]);
            s.one(
                format!("cmov{name} {}, {}", q(with(n)), sized(Size::Q, *at)),
                |x| x.cmov_m(cc, with(n), *at),
            );
        }

        let f = |x: Xmm| format!("xmm{}", x.0);
        s.shape("fmov, fxor, fcmp");
        for a in &floats {
            for b in &floats {
                s.one(format!("movaps {}, {}", f(*a), f(*b)), |x| x.fmov(*a, *b));
                s.one(format!("xorps {}, {}", f(*a), f(*b)), |x| x.fxor(*a, *b));
                s.one(format!("ucomisd {}, {}", f(*a), f(*b)), |x| x.fcmp(*a, *b));
            }
            s.one(format!("xorps {0}, {0}", f(*a)), |x| x.fzero(*a));
        }
        s.shape("fload, fstore, whole ones too");
        for a in &floats {
            for at in &few {
                s.one(format!("movsd {}, {}", f(*a), m("qword", *at)), |x| {
                    x.fload(*a, *at)
                });
                s.one(format!("movsd {}, {}", m("qword", *at), f(*a)), |x| {
                    x.fstore(*at, *a)
                });
                s.one(format!("movups {}, {}", f(*a), m("xmmword", *at)), |x| {
                    x.fload_whole(*a, *at)
                });
                s.one(format!("movups {}, {}", m("xmmword", *at), f(*a)), |x| {
                    x.fstore_whole(*at, *a)
                });
                s.one(format!("ucomisd {}, {}", f(*a), m("qword", *at)), |x| {
                    x.fcmp_m(*a, *at)
                });
            }
        }
        s.shape("fbits, bits, float_of, int_of");
        for a in &floats {
            for b in &regs {
                s.one(format!("movq {}, {}", f(*a), q(*b)), |x| x.fbits(*a, *b));
                s.one(format!("movq {}, {}", q(*b), f(*a)), |x| x.bits(*b, *a));
                s.one(format!("cvtsi2sd {}, {}", f(*a), q(*b)), |x| {
                    x.float_of(*a, *b)
                });
                s.one(format!("cvttsd2si {}, {}", q(*b), f(*a)), |x| {
                    x.int_of(*b, *a)
                });
            }
        }
        s.shape("low_halves, same_bytes, upper_bits, lowest_bit, shr_by_rcx");
        for a in &floats {
            for b in &floats {
                s.one(format!("punpcklqdq {}, {}", f(*a), f(*b)), |x| {
                    x.low_halves(*a, *b)
                });
                s.one(format!("pcmpeqb {}, {}", f(*a), f(*b)), |x| {
                    x.same_bytes(*a, *b)
                });
            }
            for b in &regs {
                s.one(format!("pmovmskb {}, {}", r(Size::D, *b), f(*a)), |x| {
                    x.upper_bits(*b, *a)
                });
            }
        }
        for (a, b) in &pairs {
            s.one(format!("bsf {}, {}", r(Size::D, *a), r(Size::D, *b)), |x| {
                x.lowest_bit(*a, *b)
            });
        }
        for a in &regs {
            s.one(format!("shr {}, cl", r(Size::D, *a)), |x| x.shr_by_rcx(*a));
        }
        s.shape("sse");
        for (op, name) in sses {
            let step = if op == Sse::Add { 1 } else { 11 };
            for (a, b) in pairs.iter().step_by(step) {
                let (a, b) = (Xmm(a.0), Xmm(b.0));
                s.one(format!("{name} {}, {}", f(a), f(b)), |x| x.sse(op, a, b));
            }
            for (n, at) in few.iter().enumerate() {
                let a = Xmm(with(n).0);
                s.one(format!("{name} {}, {}", f(a), m("qword", *at)), |x| {
                    x.sse_m(op, a, *at)
                });
            }
        }
        // A distance is from the end of the instruction here, and from its
        // start where an assembler reads `.`.
        s.shape("jcc, jmp, call");
        for (cc, name) in ccs.into_iter().zip(cc_names) {
            for on in [128, 4096, -200, i32::MAX - 6] {
                s.one(format!("j{name} .{:+}", on + 6), |x| {
                    x.jcc(cc, on);
                });
            }
            for on in [0, 127, -128] {
                s.one(format!("j{name} .{:+}", i32::from(on) + 2), |x| {
                    x.jcc_near(cc, on);
                });
            }
        }
        for on in [128, 4096, -200, i32::MAX - 5] {
            s.one(format!("jmp .{:+}", on + 5), |x| {
                x.jmp(on);
            });
            s.one(format!("call .{:+}", on + 5), |x| {
                x.call(on);
            });
        }
        for on in [0, 127, -128] {
            s.one(format!("jmp .{:+}", i32::from(on) + 2), |x| {
                x.jmp_near(on);
            });
        }
        s.shape("jmp_to, call_to, call_m, push, pop, leave, ret, trap");
        for a in &regs {
            s.one(format!("jmp {}", q(*a)), |x| x.jmp_to(*a));
            s.one(format!("call {}", q(*a)), |x| x.call_to(*a));
            s.one(format!("push {}", q(*a)), |x| x.push(*a));
            s.one(format!("pop {}", q(*a)), |x| x.pop(*a));
        }
        for at in &few {
            s.one(format!("call {}", m("qword", *at)), |x| x.call_m(*at));
        }
        s.one("leave".to_string(), |x| x.leave());
        s.one("ret".to_string(), |x| x.ret());
        s.one("ud2".to_string(), |x| x.trap());
        s.one("int3".to_string(), |x| x.trap_byte());
        s
    }

    /// What an assembler made of [`shapes`]: a line for each, its name and
    /// the bytes of its instructions one after another.
    const TABLE: &str = include_str!("x64.table");

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn every_instruction_is_what_an_assembler_makes_of_it() {
        let rows: Vec<(&str, &str)> = TABLE
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| line.split_once('\t').expect("a name and its bytes"))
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
            for (text, bytes) in all {
                let own = hex(bytes);
                match rest.strip_prefix(own.as_str()) {
                    Some(on) => rest = on,
                    None => panic!(
                        "`{text}` is {own} here, and in the table {}",
                        &rest[..rest.len().min(30)]
                    ),
                }
                count += 1;
            }
            assert_eq!(rest, "", "more in the table of {name}");
        }
        assert!(count > 8_000, "{count}");
    }

    /// Makes `x64.table` with GNU `as`, for a person who changed [`shapes`]:
    /// `cargo test -p cig-codegen flint::x64 -- --ignored`.
    #[test]
    #[ignore = "writes the table, with GNU as"]
    fn the_table_is_made() {
        let dir = std::env::temp_dir().join(format!("x64-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |tool: &str, args: &[&str]| {
            let status = std::process::Command::new(tool)
                .current_dir(&dir)
                .args(args)
                .status();
            assert!(status.expect(tool).success(), "{tool}");
        };
        let mut table =
            "# What GNU as makes of the instructions of `x64.rs`'s tests, a line a shape.\n"
                .to_string();
        for (name, all) in shapes().0 {
            let mut text = ".intel_syntax noprefix\n".to_string();
            for (one, _) in &all {
                text += one;
                text += "\n";
            }
            std::fs::write(dir.join("a.s"), text).unwrap();
            run("as", &["--64", "-o", "a.o", "a.s"]);
            run("objcopy", &["-O", "binary", "-j", ".text", "a.o", "a.bin"]);
            table += &format!(
                "{name}\t{}\n",
                hex(&std::fs::read(dir.join("a.bin")).unwrap())
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/src/flint/x64.table");
        std::fs::write(file, table).unwrap();
    }
}
