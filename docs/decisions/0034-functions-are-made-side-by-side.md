<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0034: Functions are made side by side

**Status:** accepted and built, 2026-12-28 (cig-script#388, S5: idea I162).

## Context

More of a script gets machine code than a week ago, and a build takes longer for it. The largest script here is cig-orchestrator's (612 kB; 428 of its functions get machine code). Its build as it ships, on one performance core:

| | machine code | build |
|---|---:|---:|
| loops alone (#181) | 0.45 MB | 0.58 s |
| one plan for a module, methods (#182) | 2.35 MB | 1.36 s |
| functions followed through values (#183) | 4.43 MB | 2.14 s |
| a picture of the frame (#185, decision 0030) | 5.13 MB | 2.66 s |
| larger functions in place (#185, decision 0031) | 5.24 MB | 2.74 s |

Smaller scripts take what they took, give or take: nearly all of a build of 10 kB is a copy of the runtime. But a full build of the large one has to take less than ten seconds on every system (#14), and on CI's slowest Mac it went from 4.5 to 7.5 seconds, and to 10.3 on a bad day.

## The decision

**The machine code of a module's functions is made by several threads.** Everything that a function's code is made from is settled before the first one is made: the plan, which functions go in place, whom a call reaches (decisions 0026 and 0029). From there on no function's code hangs on another's. So each thread takes the next function that nobody has, and what came of them is put one behind another in their own order, as before.

- **The bytes are the same** however many threads there were. Nothing about the threads is in the program or in the record.
- **As many threads as pay:** one for each hundred instructions of bytecode, no more than whoever runs the generator allows, and eight at most. A small script starts none. cigcompile allows as many as the machine has processors. The generator itself doesn't ask, since the system answers from files of it, and cig-cherry promises to open none: it makes one function after the other, unless it is told (below).
- **An error is the first function's that has one,** also when a later function met its own sooner.

**`cig` tells cig-cherry** (amended on 30 December 2026). A run that asks for machine code goes on meanwhile, and in a first run it waits for the answer long enough to matter: the code for Json of Are We Fast Yet takes 104 ms, in which the run does by bytecode what takes it a tenth of that afterwards. `cig` knows how many processors there are, takes off the one that the run is on, and says so with `--threads N`, where cig-cherry's `--versions` has the line `threads 1`. The answer and the report are the same bytes with any number.

**What it holds meanwhile** (added on 30 December 2026). Several functions at a time are several in memory, and the script that waits may have a small container to itself. Most of what cig-cherry took was air: behind its first megabytes the heap of a static build asks the kernel for pages of 2 MiB (cig-script's `cig-heap`), and each size of block on each thread had some of those to itself. So cig-cherry has its memory in pages of 4 KiB. That costs 6% of the cycles, in page faults. Its largest resident size for a question that a first run asks, in MB:

| | one function at a time | six | one, small pages | six, small pages |
|---|---:|---:|---:|---:|
| Havlak | 81 | 191 | 57 | 93 |
| CD | 71 | 147 | 43 | 69 |
| Json | 58 | 133 | 34 | 54 |
| Towers | 54 | 72 | 31 | 31 |
| NBody | 48 | 48 | 19 | 19 |
| Bounce | 28 | 36 | 12 | 14 |
| Sieve | 16 | 16 | 9 | 8 |

So six at a time take about what one took. cigcompile, which a person waits for, keeps its large pages.

**What is worked out once** (added on 31 December 2026). In a first run most of the machine code that a script waits for is one function's, its top level with what is written in place there. So more threads don't help, and less work does. A compile asked for the same things again and again:

- **Whom calls through a value reach, and which kinds of value there are where** ([0029](0029-the-plan-follows-functions.md)): three times for a module. `often::Functions` has a module's functions with what is read out of them alone, and works it out when somebody first asks.
- **How often everything runs, by the profile:** in each round of planning.
- **What the records, the marks and the types say of a function that is written in others' place:** once for each depth of calls, and once more for its own body.
- **What holds with no guess taken:** each time it was asked which guesses hold.
- **What the next reader of a register has seen in it.** Wherever ways meet, the code was looked through from there on, for each register. That takes more the longer a function is: a third of the instructions in one everyday script. A table of a function's readers says it now (`walk::Next`).
- **The ways out of a first walk** ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md), "a loop begins with empty places"). Where a turn leaves something in its frame after all, the function is walked again. So the first walk ends before its ways out then, which are a third of the steps.

- **What registers hold in front of loops, and what a call in place has to find in the frame:** once for each walk of a function.
- **What only the other way of making a body needs,** which functions that are walked don't take: its liveness, and what it has no form for.

**What was asked for in many pieces comes in one.** The passes over liveness, types and definitions ask for a row of memory once, and not at each instruction. The back end had a `Vec` for the ways into each block, one for what each block needs of the ones before it, and one for the uses of each value. Most of these hold one thing or two. To ask for them, let them grow and give them back took longer than what was done with them. Now all of a kind lie in one piece of memory (`flint/lists.rs`). Steps that are put in or taken out let the others move in whole stretches. And whose lives meet, which decides who may share a register in a loop, is worked out for the variables that a loop wants registers for, and no more for all of them.

The machine code is the same, byte for byte. Both sides as they ship, but not trained ([0051](0051-a-release-of-the-compiler-is-built-from-a-profile-of-its-work.md)), beside the commit before all of this. The later side also has the pass of [0050](0050-a-question-that-only-chooses-is-no-jump.md), which is work of its own. Instructions and cycles are those of one thread, the cycles with the kernel's; the clock is with the threads that a run asks for:

| | instructions | cycles | clock |
|---|---:|---:|---:|
| what 13 everyday scripts ask for in their first run, the mean | 0.75 | 0.85 | 0.88 |
| the least and the most of them | 0.58, 0.83 | 0.74, 0.93 | 0.79, 1.08 |
| the same of five of Are We Fast Yet: Json, CD, Havlak, Towers, NBody | 0.78 | 0.85 | 0.85 |
| `orchestrate.cig` with six threads, 1.70 to 1.39 s | 0.68 | 0.80 | 0.82 |

The machine had other work, and the clock of one question moves by a tenth there. (An Intel Core Ultra 7 255H, medians of nine runs, five for the ports and the large script.)

## What it gives

The same scripts as they ship, on so many performance cores of an Intel Core Ultra 7 255H, medians of three:

| | functions compiled | before | 1 | 2 | 4 | 6 |
|---|---:|---:|---:|---:|---:|---:|
| `orchestrate.cig` (612 kB) | 428 | 2.81 s | 2.80 s | 1.69 s | 1.19 s | 1.01 s |
| `run.cig` (200 kB) | 244 | 1.02 s | 1.04 s | 0.62 s | 0.42 s | 0.36 s |
| `richards.cig` (bench/compute) | 1 | 0.09 s | 0.09 s | 0.10 s | 0.11 s | 0.10 s |

What is left with six is made by one thread: reading the script, planning, putting the parts together, and writing the program.

## What was considered

- **Less work for each function.** No part of the back end stands out: the largest takes 4% of the time. There's more to gain there, a little at a time, and it adds to this.
- **Less machine code.** That's what the plan weighs already, by what a function gains.
- **Typed entries too.** They're few in the scripts that have any, and made one after another still.
