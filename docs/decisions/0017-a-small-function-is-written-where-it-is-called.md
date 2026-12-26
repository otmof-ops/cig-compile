<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0017: A small function is written where it is called

- Status: accepted, 2026-12-25
- Issues: otmof-ops/cig-script#339 (step 4b), otmof-ops/cig-script#279 (S5), otmof-ops/cig-script#256
- Related: [0008](0008-native-code-on-the-vms-frame.md) (bodies, and what a call is in one), [0010](0010-guesses-in-the-generator.md) (guesses from a profile, and what a mark takes), [0005](0005-what-goes-native-first.md) (typed entries)
- Research: cig-script's [calls.md](https://github.com/otmof-ops/cig-script/blob/main/docs/research/calls.md) (what a call costs on every path, and why moving code does not take it off), and a count of every call 37 programs make, which the text gives

## Context

A loop's machine code stood still at a call. The VM makes the frame, so the body either returns at the call and is entered again after it, or has the runtime carry the call and wait for its return. Either costs more than a short loop wins, so the plan left a loop with a call in it to the bytecode, whole. `spectral` is two such loops around a function of one line. It had no machine code at all.

What such calls go to was counted over the compute set and four larger programs: nearly every one goes to a function of 2 to 27 instructions with no loop in it, and most are a `callf`, which names the function in the instruction. So there is nothing to guess about where most calls go, and little to do there. The call is what costs: on the VM a `callf` and its `ret` take 410 machine instructions, and one instruction beside them 41.

## The decision

**A `callf` of a small function whose arguments have known types is an inline form like any other.** Machine code does what the function does, on values in machine registers, where the call was. It makes no frame, stores no argument for one and reads no result back.

### Which functions are small

- It has 40 instructions at most, with those of the small functions it calls counted in, and no loop.
- Every instruction works on numbers, bools and null alone: constants, moves, arithmetic, comparisons, jumps ahead, `math.sqrt`, and calls of other small functions, three deep at most.
- A check of a value's type by its name (`type_of(n) == "int"`) is such an instruction too (since 2026-12-26; decision 0022, section 5): what it comes to is known from the argument's type where the call is written. A function with one may have anything on a way that only raises, the `cough` behind a check that failed, and that way is not counted among its 40. A call is written in place where the arguments' types say that no such way is taken.
- It has no `try`, no burn and no closure. A `callf`'s callee captures nothing.

Such a function has no effect but its result. That is what the rest stands on.

### Which calls

The type pass runs on the callee with the types the arguments have at the call. Where that gives a type to everything the function reads and to what it gives, the call can be written in place. An argument the function never reads may be anything. The caller learns something as well: **what a call gives has a type**, so a total that goes through a function in every turn stays in its register. That holds whoever makes the call, so it is no guess.

One type depends on values: an int by an int is an int where it divides and a float where it does not. There a profile decides, and the division is tested. The record is the callee's where an instruction of its own reads the quotient, and the caller's where the quotient is what the function gives.

### When it cannot go on

An overflow, a zero divisor, a NaN that is ordered, a quotient of the other kind. Machine code forgets what it did, which nobody has seen, and **the runtime makes the whole call, from its first instruction**, as for any inline form that meets what it does not cover (`again`). The error, the line it names and the step it is raised at are the VM's own. A call that keeps ending so is counted as a guess that keeps failing, and the bytecode gets the loop back.

Two things are asked once, before anything else: whether the budget holds the steps of the way through the function that counts most, and whether so many calls may still nest. If not, the runtime makes the call, and finds the step or the frame that there is none for.

### What a mark takes

A call in place is a guess, as an operand's is ([0010](0010-guesses-in-the-generator.md), section 5), even where every type is proven: values that overflow at every call would lose there. So none is in the region of a closed point, and none is in a function after two lost builds. A `left` where the bytecode goes on after a call takes what the records say of its result.

### What the plan and the rule of volume count

The plan weighs a call in place as the instructions it runs, against the call, the return and those instructions on the VM (`Costs::call`, 150 units). A function's typed entry is no longer credited with the calls that bodies have in place: those never enter it.

### Where it is not done

- **In a function that makes cells.** A call ends the cells of the registers above it, which one written in place would not.
- **In the checked build**, which leaves every call to the VM so that the tests run both ways of making one.
- **In typed entries.** They call one another as machine code already.

## What it gives

Warmed runs, one performance core of an Intel Core Ultra 7 255H, user cycles, medians of three:

| | without | with | |
|---|---:|---:|---:|
| `spectral`, the whole run | 69.0 M | 7.2 M | 0.104 |
| a loop in `main()` that calls a function of one line, 10,000,000 turns | 1,214 M | 171 M | 0.141 |

A turn of that loop takes 3.4 ns, and 27 as bytecode. The other 41 of the 43 programs measured run the same machine code as before. Built without a profile, that loop gains as much, `spectral` nothing (the kind of its quotient is known from a profile alone), and the other 44 programs are the same, byte for byte.

The largest program there is, cig-orchestrator's 20,664 lines, gets nine calls in place in five loops. Its machine code grows from 104 to 137 KiB, and compiling it costs 5% more.

## What was considered

- **A machine call from the body to the function's typed entry.** It keeps the frame, the arguments through the context and a status to look at, and the types of the caller's loop still end at the call. It is what remains to be done for functions too long to be written in place.
- **Writing the typed entry's code in place, from cig's IR.** Bodies are made from the bytecode alone, for modules that come without a source as well, and the next step (a function that works on lists and maps) needs the bytecode's registers.
- **A limit by the callee's bytes or by how often it is called.** The plan already weighs what a call saves, and with a profile the rule of volume weighs what its code costs. A length is what keeps the compile time and a body's size bounded.

## How it is held

- `tests/corpus/calls/`: a script for each edge (every error, every kind of result, the depth at its limit and one past it, steps inside, one call in another, arguments that change their type), through every build the suite makes and every budget.
- `DIFF_CALLED_RANDOM`: random programs whose loops call small functions with whatever a loop has. 500 of them, 29,400 comparisons with both back ends: none differs.
- A floor for the scripts whose builds have a call in place, so that a build with none does not pass for one.

## What would undo it

A row that differs and cannot be put right in the same release. Then `Smalls::of` finds none, and every call is made as it was.
