<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0029: The plan follows functions through the program

- Status: accepted and built, 2026-12-27
- Issues: otmof-ops/cig-script#388 (S5, experiment E8)
- Related: [0026](0026-one-plan-for-a-module.md) (one plan for a module), [0028](0028-methods-lengths-and-numbers.md)

## Context

A build without a profile settles which functions begin in machine code by who calls them ([0026](0026-one-plan-for-a-module.md)). A call through a value was a guess: it might reach any function that's a value somewhere and takes as many arguments. Where more than sixteen are, the plan said nothing of any. That's every program written with closures, with objects, or with functions that call each other: the JSON parser's `read_value`, the small closures Havlak's loops call. They stayed on the bytecode, and so did what called them.

A build with machine code for every function showed it. It was faster than the plan's choice on all twelve programs of Are We Fast Yet, JSON by 12% and Havlak by 23%.

## The decision

### 1. Each function is followed to the calls that may find it

From the `closure` that makes a value of a function, the build follows the value through variables, into the functions that capture one, as an argument and as a result, and into maps by name and lists. So each call through a value has the functions it may reach: exactly one for most names that are declared further down a file, and exactly the closures a program hands to `for_each` for the call in there.

A register holds one thing after another, so what a read finds is what was written last on each way to it. All maps are one map in this, and all lists one list. A place that may hold more than sixteen functions says nothing.

**It's an estimate, and only prices rest on it.** Machine code looks at the value it has at every call. What the build missed costs a call by the runtime, and nothing else.

### 2. How often a function is called

The counts used to be pushed through the call graph for a fixed number of rounds, so a function far from the top level looked as if nobody called it. Now whoever calls a function is counted before it. Functions that call each other in a ring have no first. There the calls from outside go around as often as a loop is taken to turn.

### 3. What it costs others that a function stays on the bytecode

`pull point(x, y) { snuff {x: x, y: y} }` is cheaper as bytecode when it's looked at alone: the map is made by the runtime either way. But whoever calls it from machine code pays for the runtime's call each time. That's now a part of its own price, by how many of its calls machine code makes.

### 4. The prices, measured again

What machine code can do has changed since the prices were measured, and so has the way in and out of it. All of them are measured on the build that ships. The VM goes into a body for 25 units more than a call costs it, where that was 310. Going in anywhere else costs 357, and leaving 166.

## What it gives

The numbers are in [0028](0028-methods-lengths-and-numbers.md), for both together: a method's call pays where the plan knows whom it reaches, and nowhere else.

The plan's choice is as fast as a body for every function, and half as big: 6.6 MB of machine code against 13.1 for the largest script here (948 KB, 1,037 functions), built in 4.9 seconds against 12.7. Before this it was 3.7 MB. The script starts as fast with each.

## What was considered

- **A body for every function.** The numbers above.
- **Asking a run.** A profile says which functions a call reached, and a build that has one goes by that. A default build has none.
- **Following maps apart from each other,** by where each is made. Two maps with the same name in them would be told apart. None of the programs here gains by it yet.

## How it's held

- Each road a function can take has its test, and so does each thing that must stay apart: what a register held before a variable lay there, a function with another number of arguments, the names a module gives out.
- Forty functions that call one another in a row are each counted once, in either order.
- A function that stays on the bytecode begins in machine code as soon as enough of its calls come from there.
- The planted mistakes of [0028](0028-methods-lengths-and-numbers.md) are of both.

## What would undo it

Programs so large that their functions meet in too few places: then every place holds more than sixteen, and the plan is back to where it was. A profile is the answer there.
