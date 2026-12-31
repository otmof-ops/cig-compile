<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0052: A register goes where it saves a read

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0011](0011-our-own-back-end.md) (section 4: registers, loop by loop), [0045](0045-what-one-operation-wants-from-memory-it-takes-there-itself.md) (what one operation wants from memory it takes there itself), [0049](0049-a-loop-stops-where-its-shortest-list-does.md) (the limit of a loop over lists), [0050](0050-a-question-that-only-chooses-is-no-jump.md) (a turn that waits for the one before)

## Context

The inner loop of a matrix product, `total += a[i][k] * b[k][j]`, has 26 instructions a turn and takes 3.3 cycles, eight a cycle. So it looked as if each instruction less would show. It was written by hand, and what could go went, one after the other:

| the loop | instructions | reads of memory | cycles a turn |
|---|---:|---:|---:|
| as it is | 26 | 9 | 3.33 |
| without the steps that are counted, or an index that is doubled anew, or a move, or a read by itself | 24 to 25 | 9 | 3.30 to 3.33 |
| without all of those | 20 | 9 | 3.29 |
| **with its limit in a register and not in the frame** | 26 | 8 | **2.96** |
| and the kinds of the rows asked in front of the loop | 20 | 6 | 2.43 |
| and no question about kinds at all | 17 | 5 | 2.05 |

**It waits for its reads.** A Lion Cove core reads three words a cycle, and nothing else in the loop takes as long. `cmp r9, [rbp - 0xd8]` is one instruction and one step, and a read like any other.

Over a whole program, reads a cycle say who is in the same place: Queens 2.4, List 2.3, NBody, Permute and the matrix product 2.0, Towers 1.9. The other 37 of 43 programs are at 1.6 or less.

The limit had no register although three were left. A loop gave its registers to what it uses twice a turn or more, and the limit is read once. And what a block reads of a variable for a way that hardly ever runs counted like any other use, so that three variables no turn asks for stood in front of it.

## The decision

### 1. In a loop that has none inside, a use is what a register saves in a turn

([`flint/loops.rs`](../../crates/cig-codegen/src/flint/loops.rs))

- **A word that somebody who runs asks for: one.** That is one read, by itself or in an operation.
- **A word that says where something lies: two.** Whoever reads there waits for it.
- **A write: two.** It is a store, and whoever reads the word next waits for that.
- **A word that only a cold block asks for: nothing.** It is read there.

Whatever is worth something may have a register, the dearest first. What the loop around has in one gets what is left.

A loop with others inside keeps counting uses, two at the least. Its own turns are few beside those inside, and a register it takes from one of those costs more than it saves.

### 2. Twice a number is a sum

([`flint/fold.rs`](../../crates/cig-codegen/src/flint/fold.rs))

`2 * i + 1` is the way down a heap, and there each turn waits for the one before. A product takes three cycles and a sum one. `2 * i` and `i + i` run over for the same numbers, so it's a sum.

A float and itself is exactly twice the float, for the infinities, both zeros and what isn't a number too. The product takes four cycles there, and the sum three, or two right behind another one. The loop of Mandelbrot waits for `2.0 * zr * zi + ci` in each turn: by hand a turn takes 18.0 cycles with the product and 16.0 with the sum, and the compiled port of Are We Fast Yet takes 0.90 of its cycles.

## What it gives

On the fast core, beside the same compiler without it, over five layouts of the stack and the heap for the compiled programs and three for those that `cig run` has made from what earlier runs met:

| program | compiled: cycles | instructions | from a profile: cycles | instructions |
|---|---:|---:|---:|---:|
| the matrix product | 0.91 | 1.01 | 0.84 | 0.92 |
| NBody | 0.96 | 1.00 | 0.96 | 1.00 |
| Permute | 0.97 | 1.01 | 0.97 | 1.01 |
| List | 0.98 | 0.97 | 0.98 | 0.97 |
| a way through a graph | 0.99 | 1.00 | 0.96 | 1.00 |
| Queens | 0.99 | 1.00 | 0.99 | 0.99 |
| Bounce | 0.98 | 0.99 | 0.99 | 0.99 |
| `nbody` of `bench/compute` | 0.98 | 1.00 | 0.99 | 1.00 |
| mean of 31 compiled ones, and of 25 from a profile | 0.993 | 0.998 | 0.988 | |

Of the compiled ones that aren't here none takes more than 1.01, and from a profile Sieve was at 0.995, 1.00 and 1.03 in three rounds. The matrix product gains more from a profile, since that build has three more words to keep in its inner loop and moved them to the frame and back in each turn.

By itself the sum takes the way through a graph to 0.975. With the registers as well it's at 0.99 where it's compiled, because `pop` takes 5% longer with one instruction and one read a turn less. It's not where the loop lies: it was measured at the beginning of a line of 64 bytes and in its middle. Nobody knows yet what it is.

## What was considered

- **Only to let in what is used once a turn.** The matrix product stayed at 1.00: what only cold blocks ask for still stood in front of the limit. List took 1.05.
- **An address that counts like any other word.** Queens took 1.15. The address of the queens' record went to the frame, right in front of four reads that go by it.
- **A write that counts like a read.** Permute 1.01, and with two 0.98.
- **The same count in the loops around.** 0.998 over thirty programs, and Sieve at 1.04.
- **To let the blocks of a loop lie together,** so that no turn jumps over a way out that lies between them. Mandelbrot, Sieve and List jump once a turn less then. Instructions 0.997 and cycles 1.000 over 23 programs: a jump that is taken each time costs next to nothing where a loop waits for something else.

## How it's held

- **By hand** (`flint/loops.rs`): a loop with a word that is written, one that says where something lies, one that is read once and one that only a cold block asks for, and one register to four of them: each more goes to the next one in that order, and the last one wants none.
- **By hand** (`flint/fold.rs`): a number times two is a sum, whichever of the two is which, and times three or minus two it's a product. Of a float it's the same, and the sum and the product have the same bits for zeros, the least and the greatest numbers, infinities and two kinds of NaN, each with both signs.
- **The random functions** run as they are, with registers borrowed, and with a register for whatever a block uses, against the IR's interpreter. Which variable has a register changes what a function costs and never what it does.
- **Planted mistakes:** nine, and a test sees each. A word that only a cold block asks for counts, an address counts once, or an index does, a write counts once, what is used once is left out, a loop with others inside goes by the same count; three times a number is a sum, or a difference is, or the wrong one of the two is doubled.

## What would undo it

More registers than a loop has words, as on aarch64. There the order hardly matters, and what is counted stays right.
