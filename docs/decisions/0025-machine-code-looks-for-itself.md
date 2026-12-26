<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0025: Machine code looks into lists and maps by itself, and counts who holds them

- Status: accepted and built, 2026-12-27
- Issues: otmof-ops/cig-script#388 (S5, experiment E1)
- Related: cig-script's decision 0028 (the layout this rests on), [0008](0008-native-code-on-the-vms-frame.md) (what machine code knew of a value), [0013](0013-a-value-inside-a-value.md) (views, and what ends one), [0014](0014-a-seldom-call-keeps-the-registers.md)

## Context

A body asked the runtime for four things that take a few instructions where the value lies: a view of a list or a map, one holder more, one holder less, and a value moved from one register to another. Each question is a call through a table, 40 to 100 instructions, and what lives in machine registers goes to the stack around it.

With every function in machine code, two of the twelve public programs of Are We Fast Yet ran slower than on the bytecode, and most of the others hardly faster.

## The decision

### 1. What machine code does now

- **It looks.** The tag, the block's address, the flag that says nobody changes it, the address of the first item, and how many there are or the map's shape: five loads and three compares.
- **It shares.** The block of a text, a list, a map or a function gets one holder more.
- **It lets go** of a block that somebody else still holds.
- **It moves.** A `mov` whose source nobody reads again takes the value along, and nothing is counted.
- **It stores** a value that owns memory into a list or a field, and lets go of the one that was there.
- **It pushes** onto a list that has room.

### 2. What stays the runtime's

- **The last holder.** Taking it away frees the block and what's in it, which may run deep.
- **A push that needs room.** It moves the list.
- **A captured variable that gets a value which owns memory.** The runtime remembers one that gets its first list, map or function, since that may lead back to it (cig-script's decision 0027).
- **A store while a row is lent.** What's taken out may be what a register was lent. The runtime does it, once every register has what it was lent.

### 3. A view is kept only where it stands

A view was kept in the machine's frame, tested at every use and wiped at every write, because asking for one was dear. Looking again costs about as much as that. So one is kept only in a loop that doesn't write the register, or anything on the way there. Everywhere else machine code looks at each use, and there's nothing to wipe.

### 4. One line, and ways aside

The back end keeps values in registers over a place where ways meet if one of them is warm: a cold one puts things back where the warm one has them. Where two warm ways meet, everything goes to the stack. So each of these forms is one line, with what it does for a value that owns memory on a way aside, and what follows a cold block is cold too. With two warm ways, as it was built first, `sieve` took 1.13 of the cycles.

## What it gives

User cycles on one performance core of an Intel Core Ultra 7, against the build before, twelve programs of Are We Fast Yet in CigScript, medians of three:

| | every function in machine code |
|---|---:|
| `list` | 0.51 |
| `towers` | 0.62 |
| `queens` | 0.74 |
| `cd`, `json` | 0.80 |
| `havlak`, `bounce`, `permute`, `storage`, `nbody` | 0.86 to 0.90 |
| `mandelbrot`, `sieve` | 1.00 |
| geometric mean of the twelve | 0.81 |

A build doesn't put every function in machine code: the plan does what pays. Its prices are from before, and most of them are about calls, which is the next thing to change. They'll be measured again then. With them as they are, the plan's builds take 0.93: `list` 0.58, `queens` 0.82, and the others what they took.

## What was considered

- **Views in variables, and not in the machine's frame.** It was measured when asking was dear (3.6% more cycles). With looking this cheap the question is gone.
- **No count at all where a value only passes through.** That needs to know who owns what over a whole function. It's the next step on this road, and what's here is what it would leave out.
- **Freeing in machine code.** A text's block could be given back without the runtime. It's rare next to the counts, and the allocator would have to be asked anyway.

## How it's held

- **The audited build asks the runtime again** at every view that machine code read by itself, and stops with a defect where the two differ.
- **Every program of the differential suite leaves as many lists, maps and scopes behind as its bytecode does**, in a build that counts them. One holder too many prints nothing wrong and is never freed. With a count of two planted for one, 84 of 214 runs differed.
- The crate's tests count the holders of a value after each form, and see that a store waits for a row that's lent.

## What would undo it

A layout of lists or maps that takes more than a few loads to look into. The interface version says which one a program was built for.
