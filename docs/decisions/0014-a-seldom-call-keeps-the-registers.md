<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0014: A call that is seldom made keeps the machine's registers

- Status: accepted
- Date: 2026-12-24
- Issues: [#152](https://github.com/otmof-ops/cig-compile/issues/152), otmof-ops/cig-script#339
- Related: [0008](0008-native-code-on-the-vms-frame.md) (bodies and the runtime's functions), [0010](0010-guesses-in-the-generator.md) (guesses and what a miss costs), [0013](0013-a-value-inside-a-value.md)

## Context

`mandel`'s inner turn was 79 machine instructions for work of about 40, and its floats lay on the stack: 8 loads and 4 stores a turn, with 16 float registers and no more than 9 values. #152 asked what puts them there.

**It is the calls that are never made.** Most of what a body runs as machine code has a test that can fail, and behind the test a call of the runtime. Under the system's convention a call leaves five of the general registers as they were on x86-64, and none of the float registers. The register allocator sees the blocks of a function in one line, and the block with the call lies between the instruction and what comes after it. So a value that lives over the instruction meets a call there and is moved to the stack for it, in every turn of a loop that never makes the call.

## The decision

### 1. A body has a keeper

A body makes its seldom calls through a function of its own, the *keeper* (`crates/cig-codegen/src/keeper.rs`), by a convention that leaves every register as it was (Cranelift's `preserve_all`). The keeper saves what the runtime's function may use, calls it, and puts it back. To the register allocator such a call touches nothing, so nothing is moved for it.

- **It takes two arguments,** the context and one word that names the helper and the number it is for. Each argument of a call has a machine register of its own that has to be free there, on a way that is hardly ever run, and what lived in it lives elsewhere in the loop around.
- **The answer goes to the context,** to the field a view's first value comes in: the convention returns nothing, and nothing is ever left in that field. An address a helper takes goes the same way.
- **Each body has its own, behind its code:** 67 instructions and 437 bytes on x86-64. `cig` maps the bodies of a script one by one, so a body reaches nothing outside its own bytes. A body that makes no such call has none.

### 2. Which calls are seldom

The keeper costs some 60 instructions more than a call by the system's convention, so a call that is made in every turn must not go through it.

| the helper | through the keeper | because |
|---|---|---|
| `again`: the interpreter runs the instruction | always | the runtime counts these calls, and gives a body up whose guesses keep failing |
| `captured`: where a captured variable lies | always | it is asked once a variable |
| `clear`: a register's old value is freed | in a loop that holds nothing that is the runtime's by its nature: no call, no text or list made, no method | beside one of those a register may hold such a value in every turn, and what lives in machine registers goes to the stack around it anyway |
| `quick`: the runtime runs the instruction | where its operands are proven, and for `-`, `/`, `%` and the sign | with proven operands only the register it writes can stand in the way, and `clear` was asked about that. Those operators numbers alone have; a text has `+`, `*` and an order, and a loop over texts comes here in every turn |
| `take`: a value that owns memory goes to a register | where a row that was lent ([0013](0013-a-value-inside-a-value.md), section 6) is handed over | that is on the way out |
| `list`, `fields`, `look`: a view | never | see below |
| `copy`, `push`, `run`, and `take` anywhere else | never | they are what the statement is |

### 3. The block that frees an old value is a cold one

It was laid between the test and the store, so the way that runs in every turn jumped over it.

## What it is worth

43 programs and loops, compiled before and after, instructions (the least of 11 runs) and cycles (the median); `docs/research/data/plan-costs/results/seldom-calls-2026-12-24.tsv`:

| | instructions | cycles |
|---|---:|---:|
| `mandel` | -14.6% | -28.1% |
| sums of whatever is added (`addany`) | -21.6% | -24.7% |
| a list summed by index | -10.4% | -20.0% |
| the game of life | -11.3% | -16.5% |
| the product of two matrices | -6.6% | -8.3% |
| `nbody` | -1.4% | -4.9% |
| `loop` | -15.2% | +1.7% |
| 200 particles as records | +1.9% | +5.7% |
| **all 43, geometric mean** | **-3.9%** | **-3.1%** |

No program of the benchmark set executes more than 0.3% more. `richards`, `words`, `fannkuch` and `loop` take about 2% more cycles for as many instructions: their loops lie elsewhere now, and nothing aligns them. The particles, and two statements of the kit (`rows[i].x += 1` 3.6%, `grid[i][1] += 1` 2.4%), do execute more: they ask for a view in every turn, and the allocator splits what lives over that call into more pieces.

## Tried, and not taken

Against no keeper; the means are of cycles, over the 23 programs and loops of the first trials:

- **More arguments.** The first keeper took four, with the answer's place among them. A fifth, for the address, made `countto` execute 7.9% more and `addany` 7.1%, on calls neither ever makes. With two, `addany` executes 14% less than with four.
- **Every call but `run` through the keeper:** 9.9% more. `mandel` is as fast as it gets (-28.1%), and whatever works on texts or walks from row to row pays 60 instructions a call (`strings` +22%, `matmul` +34%).
- **`again` alone:** 0.5% more. A loop has more `clear`s behind its stores than anything else, and with those left in the way little is won.
- **Every call made in a line with a loop inside it,** since it is made once for the many turns of that loop: 1.2% more cycles over 28 programs. Many of those loops are a few turns long (`fannkuch` +17%, the game of life +17%). In the top level's own line alone it changes nothing.
- **`clear` always:** good on all but `fannkuch`, which copies a list in every turn of its outer loop and freed two registers through the keeper there: 3.4% more instructions.
- **The question for a view, where the innermost loop leaves the view alone:** the game of life looks at its eight neighbors in loops of three turns, so it asks every third turn. It executed 3.4% more with this, and 8.7% fewer without.

## What it does not do

- **A comparison is still made into a boolean** and tested again (#152's first box). `mandel`'s inner turn is 67 instructions now, and that is most of what is left over the work in it.
- **`look` is still a call.** A program that walks from row to row makes it in every turn. It reads a list's or a map's header, which machine code could do itself if the interface said where the parts lie.
