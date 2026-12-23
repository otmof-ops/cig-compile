<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0013: A value inside a value is read and stored where it lies

- Status: accepted
- Date: 2026-12-23
- Issues: [#150](https://github.com/otmof-ops/cig-compile/issues/150), otmof-ops/cig-script#339
- Related: [0008](0008-native-code-on-the-vms-frame.md) (bodies, views, the fall back), [0010](0010-guesses-in-the-generator.md); `otmof-ops/cig-script`'s decision 0013 (the runtime's half: `look` and `take`)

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

- **`rows[i].x += v` is not an access.** cig lowers it with a builtin's call that asks what the row is, and a read by a text: that goes in otmof-ops/cig-script#374. And the row is read twice, for the read and for the store, so a register takes it. The 200 particles above are little else.
- **A character of a text in a list** (`names[i][0]`) asks for a view that is not there. It takes 521 instructions a turn, where it took 598, and 380 on bytecode.
- **A function with a `try`** has no access: an error could go to a handler that reads any register.
