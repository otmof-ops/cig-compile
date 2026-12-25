<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0019: A call through a value is written for the functions it had

- Status: accepted, 2026-12-25
- Issues: otmof-ops/cig-script#339 (step 4b), otmof-ops/cig-script#279 (S5), otmof-ops/cig-script#256
- Related: [0018](0018-a-function-and-what-it-calls-as-one.md) (a function and what it calls, compiled as one); cig-script's decision 0019 (the runtime's half: a function that is called through a value can be in place)
- Research: cig-script's [calls.md](https://github.com/otmof-ops/cig-script/blob/main/docs/research/calls.md) and [closures.md](https://github.com/otmof-ops/cig-script/blob/main/docs/research/closures.md); [study 04](../research/studies/04-spidermonkey-cacheir-and-warp.md), entry 11, whose census has one callee at 28 of 29 call sites

## Context

[0018](0018-a-function-and-what-it-calls-as-one.md) writes a function where a loop calls it, when the bytecode names the function. A call through a value names none: `f(x)` in a function that was given `f`, `ops[name](a, b)`, a closure in a variable. A loop with such a call left its machine code in every turn, so mostly it had none.

A profile says which functions a run saw there. Nearly always that is one, or a few.

## The decision

### 1. One after the other, with a question in front of each

The call is written once for each function its place had in the profile, up to four. In front of each stands a question, whether the register holds that function; behind the last stands the call itself. Nothing is guessed: another function is called as it always was, and the body goes on after it.

The question is asked of the runtime once and the answer kept until the register is written. For a function that a loop was given, a turn pays a load, a compare and a jump.

A place that had more functions than a record holds is left a call, and so is one with a function that takes another number of arguments. **Without a profile no call through a value is written:** nothing says which functions to write.

### 2. Every pass reads it as one function still

The questions are bytecode: a test of the register that falls through to the function or jumps to the next. So types, views and the plan run through all of the ways, as through any `if`. An argument is lent where every one of the functions only reads it, and so is the value itself. On the way that none of them takes, the copies that were left out are made, in front of the call.

### 3. A captured variable is read where the closure has it

A function that captured something reads it from its closure, which lies in the register the call names. The variables of all closures in a function are numbered in one row, each with the register its closure is in, so the ways through lists and maps ([0013](0013-a-value-inside-a-value.md)) start from them as from any variable.

**Two of them may be one variable**: two closures of one maker, or a closure and the function that calls it. Which may be is read from where each was captured, and writing one ends what is known of all that may be the same.

### 4. What it weighs

A place weighs the mean of its functions and a question for each: the profile counts which functions there were, and not how often each was called.

## What it gives

Warmed runs, one performance core of an Intel Core Ultra 7 255H, user cycles, medians of three. The first eight are small programs written to measure this; the last two are of `bench/compute`.

| | with the call |
|---|---:|
| `map`, written in the script and given a lambda | 0.075 |
| `fold`, given a lambda that captured a number | 0.161 |
| two counters, each a closure that adds to its variable | 0.092 |
| a closure that reads a list it captured, and one that adds to another | 0.043 |
| a sort that is given its comparison | 0.222 |
| functions in a table, another one in each turn | 0.406 |
| records that hold their own function, of two kinds | 0.451 |
| six functions by turns, more than a record holds | 0.993 |
| `dispatch`, three functions from a table | 0.424 |
| `closures`, which makes a new closure for each call | 0.924 |

A loop that takes another function in every turn pays for the turn itself: the value is copied out of its table, counted, asked about and freed again, for about 120 of its 530 machine instructions.

The other 47 programs measured run 0.998 to 1.002 of the instructions they ran, but for one: a server's loop now has machine code, which spends its time in the runtime's functions as the bytecode did, and runs 1.011. The largest program there is, cig-orchestrator, is built as before, since nothing is written here without a profile.

## What was considered

- **A guess, left when it fails.** The same function is called with another function the next time: `map(xs, f)` is the rule and not the exception. A body that leaves for it goes to the bytecode for the rest of the loop, and is thrown away after a few of those.
- **A machine call through a table by the function's number.** It needs no question and works for any number of functions, and it keeps the frame, the arguments and the types at the edge: what 0018 did away with.
- **A copy of the caller for each function it is given.** It leaves no question in the loop at all, and it multiplies the code by the callers. A question costs a turn three machine instructions.

## How it is held

- `tests/corpus/through/`: a script for each edge (functions given, from tables, by turns of one, two, four and six; closures on one variable, and on the loop's own; errors in them, wrong numbers of arguments, and values that are no functions; budgets; the depth at its limit), through every build the suite makes.
- `DIFF_THROUGH_RANDOM`: random programs whose loops call families of functions through values, closures that write what they captured among them.
- The audited build asks the runtime again at every question it answers itself, and for the address of every captured variable it kept.
- The crate's tests run the one function in the VM, with the questions answered by hand.

## What would undo it

A row that differs and cannot be put right in the same release. Then `Bares::targets` finds none, and every such call is made as it was.
