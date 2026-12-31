<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0048: A value is made where it stays, and a turn asks at its end

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0011](0011-our-own-back-end.md) (cig Flint, and its passes), [0030](0030-a-body-is-made-from-what-its-registers-hold.md) (what the walk makes), [0045](0045-what-one-operation-wants-from-memory-it-takes-there-itself.md) (reads, counts and places)

## Context

**6.4% of all instructions moved a value from one register to another,** counted in a million single steps of 15 programs: 17% in Sieve, 13% in List, 10% in Queens, 9% in Bounce. The walk ([0030](0030-a-body-is-made-from-what-its-registers-hold.md)) gives each loop variables of its own and writes them where a turn ends. So a value is made in one register and moved to another, a variable of the loop around goes over into one of the loop inside and back, and a value that only a cold way asks for is kept beside the one that took its place.

**An instruction less isn't a cycle less.** A Lion Cove core (Core Ultra 7 255H) counts by itself what each of its eight places a cycle went to:

| | done | wrong guesses | nothing to take from the front end | nowhere to put it |
|---|---:|---:|---:|---:|
| a way through a graph | 33% | 34% | 15% | 18% |
| Storage | 45% | 18% | 20% | 17% |
| CD | 52% | 6% | 29% | 13% |
| Bounce | 58% | 6% | 25% | 11% |
| a table of text | 52% | 8% | 25% | 15% |
| Json | 51% | 9% | 21% | 19% |
| tokens of a text | 52% | 8% | 20% | 20% |
| Towers | 60% | 1% | 4% | 35% |
| List, Permute, Queens, NBody, two tables, Sieve | 66 to 79% | 1 to 4% | 3 to 8% | 9 to 21% |

With the moves gone the programs had 0.94 of their instructions and 0.99 of their cycles. What the front end waits for is jumps: it goes on from one that is taken once a cycle, and a table of text took 105 of them in a thousand instructions, Bounce 98, CD 94. What Towers waits for is memory. So the passes here look for three things: moves, jumps that are taken, and words that go home and come back.

## The decision

### 1. Two variables with a copy between them are one

If neither is ever written while what the other one holds is still asked for, but by a copy of it, one variable does for both. The copies have nothing to do then ([`flint/one.rs`](../../crates/cig-codegen/src/flint/one.rs)). What a variable holds is asked of the ways: a value that was read of it is still that where nothing wrote it in between, on any way there. A variable that is written once, before all else, takes in only what is a copy of it everywhere, since a value that was read of it is known to be there in the whole function. Where no copy goes for it the two stay two: one that does the work of both is asked for in more places.

### 2. A variable is written behind the step that makes the value

The write goes up from the end of the turn, past questions and past ways that part and meet, if it gets all the way to that step and nobody asks for what the variable had ([`flint/early.rs`](../../crates/cig-codegen/src/flint/early.rs)). Then the value is made in the variable's own register.

- **The way aside counts back.** Of the question right behind the step, the cold answer may ask for the older number: how many steps were left, or a counter before it ran over. That is the new one and what was taken from it, so the cold block begins with that sum. The way that runs keeps nothing for it.
- **What the variable has already isn't written.** Two joins in a row bring the same value to the same variable, and only the first one has to.
- **A way that does nothing but write goes on in front of the question.** `if x > most { …; hit = true }` had a block for the other answer that wrote `hit = false`, with a jump there and one back. The write stands in front of the question now, where the block behind it writes its own anyway. Bounce has four such questions a turn, one of them with such a block, and took 1.05 of its cycles with sections 1 to 3 alone. With this it takes 0.93.

### 3. A loop asks at the end of a turn whether there is another one

The bytecode asks in the loop's first block, and each turn ended with a jump back there. The block with the question is there twice: in front of the loop, and at the end of a turn, where its answer goes on in the next turn or leaves ([`flint/turns.rs`](../../crates/cig-codegen/src/flint/turns.rs)). What it makes and others use is read again where they begin.

A block of up to eight steps goes there, to up to three ways back. **A question that only a cold block answers stays where it is.** It isn't the loop's: a body asks about its steps in each turn, and goes on by another question. Two tables that are multiplied took 1.10 of their instructions with those moved as well.

### 4. What a way has lost isn't loaded for whoever comes behind it (x86-64)

Where ways meet again, the first one says in which register each variable is, and the others brought it there. One that had needed the register for something else loaded the variable for a block that mostly didn't ask for it, and that lost it again. So the block that isn't made yet begins without it, unless it asks within 16 steps. An argument on the stack, and a value that has a home for the whole function, aren't brought to a register for a meeting at all.

- **What an instruction makes may lie where it read,** if nobody asks for what was there any more. An instruction reads everything before it writes. Without this a load took a second register, and where none was free it borrowed one of the caller's, for a store and a load.
- **A constant that is asked for soon has a register.** It went home and came back, as one that nobody asks for soon still does.
- **A register whose variable nobody reads any more** is written over at the value's last use, like any other. A product was made beside its first factor before, only because that had been written to a variable.
- **A read goes further** than [0045](0045-what-one-operation-wants-from-memory-it-takes-there-itself.md) let it: to a user behind ways that meet, and into a cold block that several ways lead to, wherever nothing writes on any of them. So the second factor of a product is read as a float, though the first one may have come by a cold way.

### 5. What a value of unknown kind holds is counted on the way that runs

Where the walk doesn't know a value's kind, it asks whether that one has holders, and counted them in a cold block. Not to know is no reason to think that it has none. In a table of text a quarter of the steps in machine code ran in cold blocks, nearly all of them such counts.

## What it gives

Against the same compiler without them, on the fast core, over five layouts of the stack and the heap (the mean of their ratios):

| program | instructions | cycles |
|---|---:|---:|
| two tables, multiplied | 0.82 | 0.91 |
| Bounce | 0.95 | 0.93 |
| List | 0.88 | 0.93 |
| a way through a graph | 0.93 | 0.94 |
| a table of text | 0.94 | 0.95 |
| Towers | 0.97 | 0.96 |
| CD | 0.98 | 0.97 |
| NBody | 0.97 | 0.99 |
| Json | 0.97 | 0.99 |
| Queens | 0.98 | 0.99 |
| Sieve | 0.81 | 1.00 |
| Mandelbrot | 0.78 | 1.00 |
| Permute, Storage, tokens of a text | 0.98 to 1.01 | 1.00 to 1.01 |
| **mean of the 15** | **0.93** | **0.97** |

Sieve and Mandelbrot show what an instruction less is worth where nothing else goes: their moves took no time.

**A program may be unlucky by the size of a frame.** With one form of these passes the tokens of a text took 1.06 of their cycles, over all layouts of the stack and the heap, and 1.01 with a frame of any other size (16, 32, 48, 64, 128 or 256 bytes more). The time was lost in the runtime, by loads that had to wait for a store to an address with the same low twelve bits. Nothing here chooses such a size.

The parts one after the other, each on top of the ones before, in the mean of the 15 (over five layouts, the third row and the fourth over two):

| | instructions | cycles |
|---|---:|---:|
| sections 1 and 2, but for what is in Bounce's row there | 0.950 | 0.994 |
| and section 3 | 0.942 | 0.991 |
| and section 4 without the constants | 0.940 | 0.985 |
| and what a variable has already, and ways that only write | 0.939 | 0.977 |
| and constants in registers | 0.938 | 0.974 |
| and section 5 | 0.936 | 0.969 |

What came last, the reads of section 4, is in the first table alone: two tables went from 0.90 of the instructions to 0.82 by it.

**The machine code is 5% smaller** over the 144 programs of the table of steps, and no way into it closes that didn't.

**To compile takes what it took:** the same number of instructions for a script of 86 lines, 1.2% more for one of 13,000 lines.

aarch64 has sections 1 to 3 and 5. Its emitter writes every variable home at once, so there is no register to bring back where ways meet.

## What was tried and left

**Loops that begin at a multiple of 64, and functions that begin where their loops do.** Permute, Sieve and List took 1.01 to 1.02 with the first, since what fills the way up to a loop is run each time that somebody comes to it. The second costs nothing there, and Bounce, for which it was built, was as slow with its loop at a multiple of 64 as without. Its trouble was the jump in section 2.

**To load what a block will ask for a little later.** Between "never" and 200 steps the number in section 4 makes no difference, but for a table of text, which takes 1.03 of its cycles with 200.

**A register for what a loop reads once a turn.** The loop has them left more often than not. It made no difference.

**A sum that is wanted elsewhere, as one `lea`.** It saves the move, and nothing else: a processor of today drops moves by itself.

7.7% of the instructions still are moves, for 10.3% before (those of floats and of 32 bits counted): 2.3% are for a result beside an operand that lives on, 1.5% for the arguments of a call.

## How it's held

- **By hand** (`ir/held.rs`): copies in both directions, on one of two ways, around a loop, and with somebody who still asks for the older value; writes that go up past a question, two questions, ways that part and meet, and ones that may not; ways that only write, where the other one or the question asks for what the variable had; loops whose first block's values are asked for in the turn, behind it, behind the write of the variable they were read of, in a loop inside, and from a second way out. Tests hold how many of them change, and that both machines do what the IR says.
- **The random functions** hold every pass to the IR's interpreter. A test holds that they have at least 120 writes that go up, 100 copies that go and 40 loops that ask at their end in 400 functions.
- **What moves a write rests on every way there, and two mistakes of that kind showed late.** A circle that is entered in two places is no loop to whoever looks for one ([`flint/ways.rs`](../../crates/cig-codegen/src/flint/ways.rs)), and a write further on in it was taken to come behind. The bodies of cig have such circles wherever the runtime comes back into a loop. And two variables had become one without a copy that went for it, while what is asked for where was still known by their old names. One function in 5,000 shows the first, one in 18,000 the second, so 4,000 random ones showed neither. Both are among the functions by hand, and these passes are held to 40,000 random ones by three tests, and to three million before they ship.
- **Planted mistakes:** twenty-six, and a test sees each. Two variables are one though somebody asks for what one of them held, though something writes in between, or in the first turn alone; or they stay one though no copy goes for it. A write goes up past a question whose other answer asks for the older value, or past a write on one of two ways; the way aside counts back and doesn't write that. What the variable has already is taken from too far away. A way that only writes doesn't ask what the other one wants. A turned loop asks its first question again, or whoever comes behind it gets what that one made. A circle that is entered in two places is forgotten. A register's word is given up though its home hasn't got it, or a value that has no home; a register is written over though its variable is read further on. A cold block reads again though one of the ways to it writes.

## What would undo it

A walk that writes a variable where its value is made, and says a loop's question where the turn ends. Then sections 1 to 3 have nothing left to do.
