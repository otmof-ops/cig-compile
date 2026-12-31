<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0043: A loop that counts has one counter

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0011](0011-our-own-back-end.md) (cig Flint, and what it writes before a question), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (the picture, and what a loop's head knows)

## Context

`for i in 0..n { s += xs[i] }` over a list of floats took 22 instructions a turn, and six of them did nothing that the line says:

- The bytecode keeps the loop's index in one register and gives each turn a copy in another, the variable, since a script may write that. Machine code had two registers for them too, and moved the next index into both.
- One more than the index was asked whether it's still an int. It's always one: the index is below the limit.
- What a turn leaves was written behind the question whether there's another turn. So the new sum and the new index each needed a register beside the old one's, and a move.

## The decision

**A loop is said to count** if nobody comes to its first instruction but its own `forprep` and `forloop`, and if no other instruction in it writes the index, the limit, the step or the variable. Then two things are so wherever anybody is in it, the interpreter as well: the index is below the limit, and where a turn begins the variable is the index.

1. **One variable for both** at the loop's head. A way in from the interpreter reads both, and leaves if they differ, as with any two registers that have one variable.
2. **No question about the last int.** A build that audits itself asks whether the index is below the limit.
3. **The writes come in front of the question.** cig Flint did that already where they stood right behind it ([0011](0011-our-own-back-end.md)). It looks through blocks now that do nothing but go on.

## What it gives

Instructions, cycles and machine code against the same compiler without it, for the programs whose loops are of this kind:

| program | instructions | cycles | code |
|---|---:|---:|---:|
| a loop that adds up ints (`loop`) | 0.83 | 0.87 | 0.93 |
| `spectral` | 0.92 | 1.00 | 0.92 |
| two tables, multiplied | 0.92 | 0.98 | |
| Queens | 0.94 | 0.98 | 0.96 |
| Mandelbrot | 0.95 | 1.00 | 0.98 |
| Sieve | 0.98 | 0.94 | 0.97 |

All twelve ports take 0.99 of each, and the 25 small programs of `bench/compute` 0.98 of the instructions and of the code. The sum over a list takes 17 instructions a turn. Its cycles are what they were, since each addition waits for the one before it.

## How it's held

- `runs/counted.rs`: a loop counts to its limit, with its steps; a turn that writes the variable; a turn that writes the index, which no script can.
- `tests/corpus/walk/a-loop-that-counts.cig`: ranges at both ends of the ints, turns and loops that end early, variables that are written, captured, or read behind an error.
- The random functions of cig Flint, where the writes move.
- **Planted mistakes:** two. A turn that writes the index counts as leaving it alone, and somebody else comes to the block that a write is moved past. A test sees the one, and two scripts of the corpus the other.

## What would undo it

A script that could write the index.
