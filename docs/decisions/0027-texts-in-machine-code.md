<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0027: Texts are compared and loaded by machine code

- Status: accepted and built, 2026-12-27
- Issues: otmof-ops/cig-script#388 (S5, experiment E3)
- Related: cig-script's decision 0029, section 9 (how a text lies), [0025](0025-machine-code-looks-for-itself.md), [0026](0026-one-plan-for-a-module.md)

## Context

Whether two texts are equal was the interpreter's to say. From machine code that took 490 instructions, where the bytecode takes 106. A program that reads text does little else: in `json` four comparisons with one character each made up four of every five trips to the runtime.

## The decision

### 1. A text of the program is a number in the code

`x == "true"` compares the length and then the bytes, both written into the code. The bytes are read from the end: the last eight, or four, two, one, whatever fits the text without reaching past it. A text of five to seven bytes is read as eight, which takes in the upper bytes of the length in front of it. Those were compared already, and they're zero.

There's no mask, and nothing behind a text is ever read. It holds for texts of up to 32 bytes. A longer one is loaded and compared like any other.

### 2. Any other two are compared where they lie

One block is equal to itself. Otherwise the length, then the last eight bytes, then the words before them from the front. Texts of one length that differ mostly differ near the end or in their only word.

### 3. Any two values that own memory

Two kinds are never equal, and one block always is. Two functions, builtins or modules that aren't one aren't equal. Only two lists or two maps are left, and what's in them is the runtime's to compare.

### 4. A text of the program goes into a register

The function's row says where its constants are. The register gets one holder more of the constant's block, and lets go of what it had.

## What it gives

`json` took 1.15 times the cycles of its bytecode. With 0026 and this it takes 0.62 of them. The other eleven programs don't change, and neither do the 25 of `bench/compute`: they hardly compare texts.

## What was considered

- **One helper that compares two texts.** A call costs more than most comparisons do.
- **Interning, so that equal texts are one block.** Every text made would have to be looked up, and most are never compared.
- **Loading a constant only when somebody reads it.** The comparison doesn't, so the load could go. A body that leaves in between would have to go back to it. It's the next step here.

## How it's held

- Every length from 0 to 9 and nine more up to 40, with every byte changed in turn, with and without the mark that says a text is one byte a character, in every shape a comparison has, against the VM's own `equals`.
- Every pair of kinds of values.
- The holders of a constant and of what was in its register are counted after a load.
- A constant of a function in place is that function's, not the caller's of the same number.

## What would undo it

Texts that aren't one block of bytes behind their length: ropes, or short ones inside the value itself.
