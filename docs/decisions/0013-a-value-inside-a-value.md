<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0013: A value inside a value is read and stored where it lies

- Status: accepted
- Date: 2026-12-23
- Issues: [#150](https://github.com/otmof-ops/cig-compile/issues/150), otmof-ops/cig-script#339
- Related: [0008](0008-native-code-on-the-vms-frame.md) (bodies, views, the fall back), [0010](0010-guesses-in-the-generator.md); `otmof-ops/cig-script`'s decision 0013 (the runtime's half: `look`, `take` and `captured`)

## Context

Native code reads a list's elements and a map's fields where they lie. The runtime says where the first value is, and that *view* holds until something could move it ([0008](0008-native-code-on-the-vms-frame.md)). It worked for one level. In `rows[i].x` the first instruction gives the row to a register, and a row owns memory: the runtime shared it, freed what the register held, and was asked for a view of it, for one read. The same went for `grid[y][x]`.

It was the one kind of statement on which native code lost to the bytecode it was made from. `richards` is little else and ran at 1.09 to 1.11 of its bytecode's time. So did ordinary programs nobody had put in the benchmark set: a matrix multiplication at 1.21.

## The decision

### 1. An access is one thing to compile

A run of instructions in which each reads what the next one looks into, and nothing else reads that, is an **access** (`crates/cig-codegen/src/paths.rs`). It ends with the read or the store of a value. Indexes computed between its steps belong to it, where they are arithmetic on ints or a plain read: `grid[y][(x + 1) % w]`.

It is compiled ahead of the forms its instructions have by themselves, and is all or nothing. Everything is tested before anything is written, and where a test fails the instructions run by themselves from the first on. They find every register as it was.

### 2. What is learned of a row is kept by the way to it

The list or the map at each step is looked at where it lies (`look`), and the view is kept by its **path**: the register of the outermost one and the steps from there. A second access with the same path uses it. In a loop over `x`, `grid[y]` is asked for once.

An index is named by what it was computed from, down to the variables: `(y + 1) % h`, whatever registers the sum and the remainder lie in. The lowering puts both in temporaries that are written in every turn, so a name by the register would find nothing again.

### 3. What ends a view

- A write to a register the path names.
- The runtime running an instruction that adds to a list or a map or takes from one, or puts a value in the place of another. No register holds what is looked at by a path, so a row that is replaced may be freed.
- Any run of the interpreter, and so any call.
- **A register an access leaves unwritten counts as written.** What lies on the way and an index computed there go to no register. A path that has to stop at such a register's name stands for another value in the next turn.

The last one was missing at first. Every unit test passed, and so did the whole differential suite on audited bodies, 10,111 rows. `t += m.rows[(j + by) % 3].a` then read the first turn's row in every turn.

### 4. Programs that try to make a view stale

So the suite has a third family of random programs (`DIFF_NESTED_RANDOM`, `tests/differential/nested.rs`). They read and write inside a few lists and records that name one another, and among every few statements replace a row, grow it, shrink it, give it a field, put a list in the place of another, lay one row in two places, or call a function that does. 25 of the first 3,000 differed, in the way above. None does now, with every body audited, checked and plain, and as the plan has them.

An audited body asks the runtime again at every view it takes to hold, one of a register's as well as one by a path, and stops with a defect where the answer is another. It found all 25; the plain builds gave a wrong answer in 14 of them.

### 5. A value that owns memory is shared by its address

A text read out of a row goes to its register by `take`, with the address machine code has. So does one read out of a list or a record a register holds, and a `for` loop's item. Before, the runtime found the instruction, the register, the list and the element again.

## What it is worth

One statement in a loop of 100,000 turns, machine instructions and cycles a turn beyond the same loop without it (`docs/research/data/plan-costs`, "a value inside a value, read where it lies"):

| the statement | native code before | with this | bytecode |
|---|---:|---:|---:|
| `a = rows[i % 4].x` | 259 / 41 | 88 / 15 | 248 / 41 |
| `rows[i % 4].x = t` | 256 / 39 | 79 / 10 | 249 / 42 |
| `s = rows[i % 4].n`, a text | 406 / 62 | 155 / 27 | 273 / 53 |
| `a = rows[k].x`, one row | 260 / 46 | 40 / 6 | 195 / 29 |
| `a = grid[i % 4][1]` | 264 / 41 | 82 / 12 | 257 / 47 |
| `grid[i % 4][1] = t` | 259 / 42 | 75 / 12 | 264 / 48 |
| `a = grid[k][i % 2]`, one row | 263 / 46 | 46 / 7 | 257 / 48 |

Programs, in cycles as a share of the bytecode's:

| the program | native code before | with this |
|---|---:|---:|
| `richards` | 1.09 | 0.37 |
| `nbody` | 0.71 | 0.70 |
| the product of two matrices | 1.21 | 0.32 |
| the game of life | 0.68 | 0.34 |
| the longest common part of two sequences | 0.83 | 0.35 |
| 200 particles as records | 1.28 | 0.95 |

`fannkuch` runs 0.6% more instructions and `sieve` 1.2% fewer. Nothing else in the benchmark set moves. cig-orchestrator's script (13,248 lines) has 5% more machine code and takes the same time to build.

## Tried, and not taken

- **By number instead of by address.** The first form of the runtime's half took registers and an index. It reached one step from a register, and cost 105 instructions where this costs 88 (`otmof-ops/cig-script`'s decision 0013, section 3).
- **The tag tested in front of every `look`.** It saves the call where a list holds texts (`names[i][0]`), and costs three instructions at every row: `richards` ran 3.7% more of them. The tag is tested where a register's own view is asked for, which a loop does once.
- **New figures in the plan.** It weighs both steps of an access as inline reads, 18 units together against the VM's 54. That was wrong by a factor of five before. A row that is looked at in every turn measures 26 now and one that is not 8, and no program's plan changes between the two.

## What it does not do

- **`rows[i].x += v` was not an access** when this was written. It is since the amendment below, and since otmof-ops/cig-script#374, which lowers it to one read and one store.
- **A character of a text in a list** (`names[i][0]`) asks for a view that is not there. It takes 521 instructions a turn, where it took 598, and 380 on bytecode.
- **A function with a `try`** has no access: an error could go to a handler that reads any register.

## Amendment: a row with a name, and what a function captured (2026-12-24)

Two kinds of statement were left out, and between them they are how most programs are written. `roll r = rows[i]`, then `r.x` and `r.y`: a second reader, so a register took the row. And `pull step() { … bodies[i].x … }`: the list is a captured variable, and a `getup` was the runtime's, so a register took the list.

### 6. A row that is read more than once is lent

The register is not written. Up to the last instruction that reads it, whatever looks into it looks into the row where it lies: the register has the row on **loan**. It costs one `look`, and nothing is shared or freed.

- **It is handed over when somebody wants it there.** An instruction that reads the register itself, a run of the interpreter, and a leave from a guess each find the row in the register, shared, as the instructions left it. That is done on the way that needs it, which in a loop is most often none.
- **It is lent only where it can stay.** All that reads it between the first and the last use looks into it, in one way, as a map or as a list, and runs as machine code. Nothing in between writes a register or a variable the way to it names. There is one way to each of those instructions. The way is not out of something lent itself, and the function catches no errors. Each of these was found by a program that got slower or a test that got it wrong; a call among the readers makes the loan dearer than the register (`nbody` 21% slower), and so does a way that is lost at once (15%).

### 7. A way may start at a captured variable

`captured(ctx, up)` gives the address of what a captured variable holds, and it stands for as long as the body runs (interface 6, otmof-ops/cig-script#375). `getup` and `setup` of a value that owns no memory are a load and a store there. A path may start at the variable as it does at a register, and an index may be named by one. Writing the variable ends every view that names it, and any run of the interpreter ends them all.

A body keeps the address by the upvalue's number, and so rests on a variable having one number in a function. The lowering sees to that. The format does not forbid the other, so a function with two gets no body.

### 8. What machine code knows lies in the machine's frame

A view, a loan and a captured variable's address are written seldom and read often, and the seldom way changes them: whatever the runtime runs in an instruction's place may end a view. Kept in variables of the generator's, each was two values to merge after every instruction with a test that can fail. In a long function the register allocator copied each of them from one place of the frame to another there, 61 copies in one turn of `nbody`. They are kept in places of the machine's frame now. The way that runs in every turn writes nothing, and reads a view where it uses it. Over 23 programs and loops that is 1.5% fewer instructions and 3.6% fewer cycles.

### What it is worth

Machine instructions and cycles a turn, counted as above. "Before" is the compiler of the sections above on the cig it was built with, and the bytecode is that of otmof-ops/cig-script#375. The first two statements owe a part of it to otmof-ops/cig-script#374, which made each of them one read and one store.

| the statement | before | now | bytecode |
|---|---:|---:|---:|
| `rows[i % 4].x += 1` | 1,321 / 232 | 136 / 18 | 375 / 61 |
| `grid[i % 4][1] += 1` | 1,725 / 301 | 133 / 16 | 387 / 63 |
| `r = rows[i % 4]`, `a = r.x + r.y` | 240 / 35 | 154 / 21 | 382 / 57 |
| in a function: `a = k`, captured | 113 / 13 | 22 / 2 | 68 / 7 |
| in a function: `k += 1`, captured | 652 / 86 | 45 / 5 | 174 / 31 |
| in a function: `a = rows[i % 4].x`, captured | 247 / 40 | 81 / 10 | 312 / 56 |

The programs, in cycles as a share of the bytecode's:

| the program | before | now |
|---|---:|---:|
| `nbody` | 0.70 | 0.59 |
| `richards` | 0.37 | 0.34 |
| `fannkuch` | 0.33 | 0.30 |
| the product of two matrices | 0.33 | 0.30 |
| the longest common part of two sequences | 0.35 | 0.32 |
| 200 particles as records | 1.59 | 0.32 |

(The particles were at 0.95 above. Their bytecode has become faster since, by the same change that made their statements a read and a store.) No other program of the benchmark set executes more than 0.1% more.

The random programs were widened with both: rows and lists with a name of their own that are used several times with changes in between, and functions that work on captured lists by captured indexes, which another function writes.

### Tried, and not taken

- **A question at every use** of a lent row, "is it still in view?", answered from the views every other access shares: each use's seldom way then changed them, and every use after had them to merge.
- **The loan's address handed from block to block** in place of a home of its own: 90 more stores to the stack in a turn of `nbody`.
- **The way gone again to hand a row over,** with the indexes that led there kept: right, and 160 KB of machine code in `nbody` for exits that are never taken, which took its compile from 0.58 to 1.36 billion instructions. A loan keeps the row's own address, and a compile takes 0.81.
- **Keeping the frame's address over an instruction the interpreter ran** when that calls no function, so that it need not be read back: it lies on the stack for another reason, and `fannkuch` took 8% more cycles. The reason is in [#152](https://github.com/otmof-ops/cig-compile/issues/152).
