<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0020: A push copies nothing, and a field is looked for where its site found it before

- Status: accepted, 2026-12-25
- Issues: otmof-ops/cig-script#339 (step 4b), otmof-ops/cig-script#279 (S5), otmof-ops/cig-script#256
- Related: [0008](0008-osr-bodies.md) (bodies and their helpers); cig-script's decision 0020 (the runtime's half: a push whose value moves, and the table of what sites found)
- Research: cig-script's [allocation.md](https://github.com/otmof-ops/cig-script/blob/main/docs/research/allocation.md), entry 1 (a list that takes its elements); [study 04](../research/studies/04-spidermonkey-cacheir-and-warp.md), entry 11 (a cache of a few shapes a site, and then a lookup by hash)

## Context

A warmed run still spends time at the edge of machine code: in the runtime's functions that it calls for what it cannot do itself. In a game's loop, which draws a frame of text, that and freeing values were half of the time. Two of these calls stood out.

A `push` in a loop was four of them. The bytecode copies the list and the value to the call's two registers and takes the list back from there; machine code did each of the three as it stood.

A field of maps with more than one shape was a call every time. Machine code knows where a field lies in maps of the shape its site met last. In a loop over things of two kinds that is always the other one.

## The decision

### 1. The copies of a push are left out

`xs.push(v)` adds to the list where the script has it, when nothing between the copy of the list and the call could tell: the instructions run one after the other, none of them reads the copy or writes the list's register, and nobody reads what the call gives. Then the value is taken from where it is, too: a text from the constants, a register's own value shared, and what an instruction just computed moved. That is one call of the runtime (`crates/cig-codegen/src/pushes.rs`).

A value moves only where nothing reads its register after the call, as far as the bytecode says. The bytecode's own call leaves its arguments where they are, and everything else in a body goes by that: the register may be the variable of a loop that the next turn enters. Where something may read it, the list shares the value.

A copy stays where its own register is held in a machine register, on a guess of what was seen at the call: a body counts on such a register having its value there and in the frame, and with the copy left out neither has.

On a way out between the two, the copies are made: the bytecode goes on there and finds what it left there. The runtime is asked for them as it is for a lent argument ([0018](0018-a-function-and-what-it-calls-as-one.md)).

### 2. A second look before the runtime is asked

Where a site's shape is not the map's, machine code looks into the table of what the program's sites held before. It is two loads and two compares more than the first look, and the same read after it.

**The profile says where that is worth its code.** A site that met one shape in the runs that were seen asks the runtime, as before: another shape is news there. One that met several looks, on the way that is expected. A build with no profile looks in loops, on a way aside.

## What it gives

User cycles on one performance core of an Intel Core Ultra 7 255H, warmed, against the build before:

| | |
|---|---:|
| a loop over records of two shapes, of three, of four | 0.19, 0.20, 0.21 |
| the game's loop, which draws a frame of text | 0.70 |
| records that hold their functions | 0.73 |
| a loop that does nothing but push | 0.75 |
| `strings` | 0.86 |
| `regex-ish` | 0.89 |
| a stack | 0.91 |
| `sieve`, `spectral`, `lists` | 0.93, 0.94, 0.95 |

A turn over two shapes takes 156 machine instructions, where it took 876, and 137 with one shape. The 51 other programs run 0.97 to 1.01 of the instructions they ran.

Built with no profile the game takes 0.70 as well, the loop of pushes 0.76 and `strings` 0.86. One program takes 1.04: a loop with functions in place that read many fields of one shape. It never takes the second look, and the look costs it a register.

## What was considered

- **The list's own `push` in machine code**, where it has room. cig-script's decision 0020 says why not yet.
- **Leaving out the copy of the list in general**, for every method that only reads its receiver. The other methods run through the runtime's one door for instructions, which reads the registers the bytecode names. `push` is the one a loop calls most, and the one that had a door of its own.
- **Comparing the shapes the profile names**, one after the other: it needs them translated when the code is loaded. The table finds two shapes and twenty in the same time.
- **Guessing that a branch goes the way it went.** #279 has it on the tier's list. Two things could come of it. Code that no run reached could be left out, and the bytecode go on there. But a record is of the turns that were watched, and not of all of them. In eight programs of the compute set 54 instructions of warm functions have none, and a trace of every instruction that ran has all 54 of them. A body that left there would leave all the time. And what no sample fell in could lie aside, so that the loop runs straight on. That was built and measured over 63 programs: the same instructions, and 1.001 of the cycles at the geometric mean, from 0.95 to 1.04 either way. It isn't kept. What a guess on a type or a function saves is a question at the runtime, and a branch asks none.

## How it is held

- The crate's tests have each copy and each value left out, and made again on each way out; and every reason to keep them, one by one.
- A site finds a shape it met before, and neither another site's row nor another shape's.
- The suite's programs push texts, lists and numbers to lists that are read, returned and walked, and read fields of maps that change their shape.
- A push whose value's register is read again, in a function made by hand and in a loop beside another loop. Machine code that moved it there was caught by the suite's random programs, built from their profiles and audited. They caught the second as well: a push onto what every run had seen as a number.

## What would undo it

A `push` that gives something else than its list, or a runtime that moves a value it was asked to share.
