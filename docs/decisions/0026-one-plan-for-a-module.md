<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0026: Machine code calls machine code, and a module has one plan

- Status: accepted and built, 2026-12-27
- Issues: otmof-ops/cig-script#388 (S5, experiment E2)
- Related: cig-script's decision 0029 (what a call leaves for the runtime to find), [0008](0008-native-code-on-the-vms-frame.md) (the plan), [0018](0018-a-function-and-what-it-calls-as-one.md) and [0019](0019-a-call-through-a-value-is-written-for-the-functions-it-had.md) (calls in place), [0025](0025-machine-code-looks-for-itself.md)

## Context

A body couldn't call another one. It asked the runtime, which made a frame, found the other body, and entered it: some 700 machine instructions a call, where the bytecode takes 530. So machine code paid in loops and hardly anywhere else. A program made of small functions, which is most programs, ran on its bytecode.

## The decision

### 1. A body enters another one

- **It looks in the function's row** for an address: by number for a call by index, through the value's block for a call of a value. With no address there, the runtime makes the call as before.
- **The two bodies share the work.** The caller says where it is and how many loops it is in. The body that's entered makes sure there's room, leaves one word by which the runtime can find the call, and makes its registers ready. So a call is small where it's made, and what's long about it is there once.
- **Three things can come back.** The function returned, and its result is where the caller has it. Or its body stopped early, and the runtime runs the function on from there (`carry`). Or it was never entered, and nothing happened.
- **A call inside a call in place** leaves a word for each call that has no frame, and takes them away again.

### 2. A typed entry is called with its numbers

A function that takes only numbers and gives one has a typed entry. It works on its arguments alone, so a body calls it with them in the machine's registers: 96 instructions a turn of a small loop, where asking the runtime took 1,095. When the entry fails, nothing of it can be seen. The caller puts the steps back, and the runtime makes the call and raises the exact error.

### 3. One plan for a module

Whether a function is worth machine code rests on who calls it: the VM's way into a body and out of it costs 310 units of the plan, another body's costs 64 with the call. And whether a call is worth it rests on whether the function called has machine code.

So the plan is settled for the whole module (`together.rs`):

1. Every function that a body could enter is taken to begin in its machine code.
2. Each one is planned, and told which of its calls go to machine code and what share of its own calls the VM makes.
3. One that doesn't begin in its machine code is out. Its callers are planned again, and so is everybody it called.
4. When nothing changes, that is the plan. Nothing that was out comes back, so it ends.

A build with a profile leaves out what doesn't pay by its volume ([0010](0010-guesses-in-the-generator.md)). Where the plans of others rested on such a body, they're made again without it.

### 4. What a run looks like, with no profile

The settling needs to know which places run more often. A profile says it. Without one it's read from the program's shape (`often.rs`): a loop turns 20 times, and a function runs as often as the places that call it. A call of a value may reach any function that the program uses as a value and that takes as many arguments. Where more than 16 do, nothing is said.

Those numbers also decide how much of a function is looked at:

| the program calls it | what may become machine code |
|---|---|
| nowhere | nothing |
| fewer than four times | its loops |
| more often, or it's a value and nobody can say who calls it | all of it |
| over and over: in a loop, by itself, or it's given to a method that calls it | all of it, with small callees written in place outside of loops too |

A build with a profile of a run goes by where the run came.

### 5. Prices from today

Every figure of the plan that a decision rested on was measured again ([the kit](../research/data/plan-costs/README.md)). Three had gone stale by enough to turn decisions:

- **Copying a value** was a guess that fails (19 units). Machine code counts holders since 0025, and it costs 8.
- **A loop's next item that owns memory** was a miss at every turn. It costs what any item does.
- **A loop left to the interpreter inside a native one** was free to hold. It runs a fifth slower there, and each call in it costs 100 units more. So such a loop is mostly left, and the body with it. Two special rules that stood in for this price are gone.

A `throw` ends a function's frame, as a return does. What leads only to one is taken to be hardly ever reached.

**A builtin calls on a frame** (amended 2026-12-30). The VM's loop has a function's body run a call with no frame, if a frame of it is its registers alone. That costs 25 units, not 310. `rows.map(quote)` isn't such a call: a builtin has a frame for each call of what it was given. The plan took one for the other, so a function that a builtin calls had a body for the sake of a few instructions. Now the calls of a function that come from no place known to call it are a builtin's (`Together::framed`), and cost what any way in on a frame does. @FRAMED@

## What it gives

User cycles of a default build over the same program's on bytecode, for twelve programs of Are We Fast Yet in CigScript. Medians of three on one performance core of an Intel Core Ultra 7, with the static runtime a release has. "Now" is this decision, [0027](0027-texts-in-machine-code.md) and the two rules about types that came with them: a float on one side makes a float, and a value is asked what it is before it's read.

| | before | now |
|---|---:|---:|
| Bounce | 1.11 | 0.33 |
| CD | 1.04 | 0.79 |
| Havlak | 0.99 | 1.07 |
| JSON | 1.15 | 0.62 |
| List | 0.58 | 0.25 |
| Mandelbrot | 0.82 | 0.14 |
| NBody | 0.67 | 0.58 |
| Permute | 0.78 | 0.13 |
| Queens | 0.26 | 0.11 |
| Sieve | 0.16 | 0.17 |
| Storage | 1.00 | 0.61 |
| Towers | 1.00 | 0.21 |
| geometric mean | 0.70 | 0.32 |

The twelve take 0.45 of the cycles they took. The 25 programs of cig-script's `bench/compute` take 0.96, `trees` 0.59 and `spectral` 0.71 among them. The seventeen of cigar-script's `bench/systems` take 0.91: `binary-trees` and `regex-redux` 0.67, `json` and `reverse-complement` 0.73.

**Havlak is behind.** It takes 1.05 times the cycles it took. Its functions are methods held in maps, which the VM calls, and the VM's way into machine code and back is long: some 1,600 instructions. That way is cig-script's to shorten.

Two of the seventeen systems programs are slower too. `nbody` takes 1.07 for the same reason. `spectral-norm` takes 1.08: it asks the runtime for `float(x)` at every step, and each question costs 5 cycles more, since the host first looks at which record it stands.

## What it costs

- **Machine code grows.** A script of 948 KB with 1,037 functions has 311 of them compiled where it had 95, and 3.3 MB of machine code where it had 0.6. Its start takes no longer: a build's code is read from the file as it's needed.
- **A kept answer is judged by its bytes** as before, so a warmed script holds what pays for itself.

## What was considered

- **Every function that can be compiled.** It gives 0.71 of the cycles over the twelve, and loses 25% on `havlak`: functions that ask the runtime at every step are slower than their bytecode.
- **Starting from nothing and adding.** A pair of functions that pays only together is never found that way. Starting with everything finds it.
- **Smaller limits for calls in place,** now that a call is cheap. 24 instructions in place of 40 makes 5% less code and 16 makes 8% less. `json` takes 1.16 times the instructions with either, and `permute` 1.36 with 16.
- **Looking at straight code only in functions that are called over and over.** It cut `json`'s parser off: its functions are values, and nothing in the program's shape says how often they're called. Four calls is where the line is now, and a value nobody can pin down is on the far side of it.

## How it's held

- **Bodies that enter each other** are run by the crate's tests on a stand-in for the runtime: results, records, steps, stops at every place, and calls inside calls in place.
- **The settling has tests of its own**, on call graphs written by hand: rings of functions, calls written in place, functions that are gone, shares that add up.
- **Generated programs** whose functions call each other, themselves, and values: both back ends, the plan's build and one with every function in machine code, against the bytecode.
- The speed gate times the 25 programs on every pull request.

## What would undo it

A runtime whose own way into a body costs as little as another body's. Then who calls a function would say nothing about its worth, and each could be planned alone again.
