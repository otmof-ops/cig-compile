<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0031: Larger functions are written in place

**Status:** accepted and built, 2026-12-28 (cig-script#388, S5: experiment E17, idea I139).

## Context

A small function can be written where it is called, and then there is no call ([`splice`](../../crates/cig-codegen/src/splice.rs)). Small was 40 instructions of bytecode, and 200 for all that one function takes in. Those were the numbers of the older generator. There a function in place cost nearly as much code as it saved: every value still went through the frame.

Since decision 0030 a function in place has its arguments in machine registers, and what is known of them goes along. We took five programs of Are We Fast Yet apart, instruction by instruction, beside what Node makes of them. Calls were the largest single cause that something could be done about at once. In Bounce the ball's step has 72 instructions of bytecode, too many for one function. In Towers they are all small, 15 to 32, but the one that calls the others had used up its 200. So both kinds were called, thousands of times an iteration. Node puts all of them in place.

## The decision

**80 instructions for one function, and 600 for all in one.** Nothing else changes: calls still nest three deep, and a function with a loop, an error handler or a variable that somebody else shares isn't written in place.

**A builtin's call counts for ten** (amended 2026-12-31). The bound is there for the machine code, and a call of a builtin is 210 to 380 bytes of it, with its way out, where a plain instruction is 28. It counted for one. When machine code began to call builtins with no frame ([0028](0028-methods-lengths-and-numbers.md), section 5), functions that do so had nothing in them any more that kept them a call, and went in place all over: cig-orchestrator's `esc_decode` had 162,048 bytes for 45,920. Counted for ten, all of that script's machine code is 7.4% smaller, 7.77 MB for 8.40, and that of ten everyday scripts 1.5%. With twenty it's smaller still, but a script that reads records with errors in them loses a part of what it gained. What machine code does by itself counts for one, like any other instruction: `math.abs(x)` is four instructions, and `len(x)` a few loads. The function that moves a ball in Bounce has four of the first. Counted for ten each they make it a call, and Bounce takes 2.5 times the cycles.

## What it gives

Static builds as they ship, beside the same compiler with the old limits. Each number is the median ratio of ten pairs of runs, moments apart. For a set that's the geometric mean over its programs, with its 95% interval.

| | programs | cycles | instructions |
|---|---:|---:|---:|
| Are We Fast Yet | 12 | 0.93 (0.93 to 0.94) | 0.91 |
| systems programs | 17 | 0.99 (0.98 to 0.99) | 0.98 |
| the small programs of `bench/` | 25 | 1.01 (1.00 to 1.02) | 1.00 |
| programs that only make things | 20 | 1.00 (0.99 to 1.00) | 1.00 |
| large maps, missing keys, fields of many kinds | 10 | 1.00 (1.00 to 1.01) | 1.00 |
| loops over values nobody expects | 246 | 1.00 (1.00 to 1.00) | 1.00 |

**Bounce takes 0.64, Towers 0.69, the ray tracer 0.83, `hashmap` and Json 0.94, Havlak 0.98.** The others run the same instructions as before. The machine code grows by 15% over the twelve (Towers and Json by 47%) and by 18% over the systems programs, a program's file by 0.3%.

Nothing got slower by it. Four programs of `bench/` that do little but start (`hello`, `startup-0`, `startup-1`, `startup-10`) show 1.04 to 1.05 with the same instructions. Their files had 22% more page faults on that side: that's how the disk's cache had them, and says nothing about the code.

## What was considered

- **More still.** With 120 and 1,000, 200 and 2,000, and 400 and 4,000, no program gained over 80 and 600 but Json, by 2%, and the code grew.
- **One limit alone.** With 600 for all and still 40 for one, Towers gets its gain and Bounce nothing. With 80 for one and still 200 for all it's the other way round, and Json takes 1.11 of its cycles: the larger functions use up the 200, and small ones in the hot loops are called again.
- **60 and 400.** Towers gets most of its gain, and Bounce nothing: its step is longer.
- **Loops in place.** List's hottest function has one. The runtime makes frames for the calls in place when it needs them, and doesn't know how many loops such a frame stands in. It's the next step.
- **Only where a loop calls.** The plan weighs calls in loops first already ([`SUM`] is what it has to give). A rule that knows how often a call runs would save code in the functions that run once. Left for later.
