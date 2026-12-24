<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0015: A value stays sixteen bytes

- Status: accepted, 2026-12-24
- Issues: #35 (S5), #144 (P1)
- Related: [0011](0011-our-own-back-end.md) (the back end that is built against this layout), [0008](0008-native-code-on-the-vms-frame.md) (the frame it lies in)

## Context

#35 names two candidates for cig's value: a tag beside a payload in 16 bytes, which holds every i64 as it is, and one word of 8 bytes in which everything but a float hides inside a NaN. It takes 16 bytes as the default and asks the other to win by 15% or more on the benchmark set to be chosen. The 16-byte value was built and is what cig runs on. The prototype of the other was owed, and #144 asks for it before a back end of our own is written against the layout.

## What was built

A small VM for cig's own bytecode, 580 lines, whose source is written once over the value and compiled for both. It runs the modules cig's lowering makes, with shapes, a cache for each field site, reference counts and the step budget. 57 programs of the compute set and of `plan-costs` give what cig gives, with either value.

- **16 bytes**: cig's layout. The tag in the first byte, the payload in the second word.
- **8 bytes**: a float is itself. An int of 48 bits lies under the tag `0xffff`, so one `and` and one compare say that two values are both ints, and the machine's own overflow flag says that a result needs more bits. Then it goes to the heap. Lists, maps and strings have a tag each, the rest share one.

With 16-byte values the small VM takes 1.05 of the instructions and 1.07 of the cycles of cig's own VM over the same programs, so what it says of the other value can be believed of cig.

## What was measured

15 programs, 11 rounds each, one core of an Intel Core Ultra 7 255H. 8 bytes against 16:

| | instructions | cycles | with the kernel's | resident |
|---|---:|---:|---:|---:|
| the mean | 1.10 | **1.13** | 1.11 | 0.96 |
| the best | 1.07 (`mandel`) | 1.08 (`deltablue`) | 1.03 (`deltablue`) | 0.79 (`sieve`) |
| the worst | 1.15 (`matmul`) | 1.20 (`closures`) | 1.18 (`trees`) | 1.02 (`life`) |

Every one of the 15 is slower (Mann–Whitney, p at most 0.0001 for each). Over 40 single statements the mean is 1.14. A random number generator whose products need 61 bits takes 1.67, since each of them goes to the heap.

In machine code, loops over a list as a compiler makes them, cycles for each element at 16 and at 8 bytes:

| | 1,000 elements | 30,000 | 1,000,000 |
|---|---:|---:|---:|
| sum of ints | 1.08, 1.31 | 1.71, 1.32 | 1.93, 1.37 |
| sum of floats | 1.90, 2.25 | 2.00, 2.30 | 2.02, 2.30 |
| add to each int | 1.04, 1.44 | 1.76, 1.46 | 2.06, 1.59 |
| scale each float | 0.92, 1.04 | 1.72, 1.39 | 2.00, 1.41 |
| clear every third bool | 1.08, 1.04 | 2.69, 1.32 | 5.44, 2.67 |
| reverse | 1.30, 1.00 | 1.63, 1.14 | 1.74, 1.26 |

## The decision

**A value stays 16 bytes: a tag in the first byte, the payload in the second word.** The other had to win by 15% and loses by 13%.

What 8 bytes do win is memory traffic, in lists too long for the nearest cache, where a loop takes 0.5 to 0.8 of the cycles. That is won twice over by a list that stores its numbers without a tag (#35's storage kinds): 8 bytes for an int or a float, one for a truth value, and no test at each element. So it is no reason for the smaller value, and one more for that work.

## Consequences

- `cig-native`'s constants (`value::TAG`, `PAYLOAD`, `SIZE`) stand, and a back end may count on them.
- An int is a whole i64 everywhere. No operation has a second way for a wide one.
- A value in machine registers is two at most, and one where its type is known, which is what the generator does today.

## Not measured

cigo, which the small VM cannot run. Its lists and maps hold some tens of thousands of values at most, so what 8 bytes could save there is in the hundreds of kilobytes, and every instruction class above costs it more.

The prototype, its rows and its kit are kept with the studies of #144.
