<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0047: A build from a profile holds what the runs met, and the rest is the bytecode's

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0010](0010-guesses-in-the-generator.md) (guesses, and what the marks of a profile take from a build), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (the second versions of blocks), [0042](0042-a-number-is-taken-for-a-float.md) (numbers taken for floats); `otmof-ops/cig-script`'s decisions 0004 (profiles) and 0015 (native code comes while the script runs)

## Context

A first run waits for its machine code. What the compiler makes in that time has to be worth it, and most of it never ran: of the machine code of ten everyday programs, built from their own profiles, a whole run executes 3 to 16%. One step in six of the walk through a function was for the second version of a block, "for whatever comes" ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md), section 5), and the ways out of those come on top.

Second versions are for programs of which nobody has seen a run. A profile says what came.

## The decision

### 1. A body takes a site at its word where every run met one kind of thing

Where such a way would go aside, the body leaves instead, as at any guess that failed, and the bytecode goes on. Such a body is **lean**. A site counts if a recording came to it and:

| the instruction | what the runs met there |
|---|---|
| arithmetic, a comparison, an index | one kind on each side |
| a method | one kind of receiver |
| a field that is read or written | maps of one shape, and it has that field |

A write that adds the field to its map does so in every turn. So does a read of a field that isn't there. Both go on aside as ever.

It leaves such a site for more than another kind. An index that counts from the end of the list, and an int so large that its quotient takes another road, had their ways aside at the same places.

**One sighting is enough.** In the first runs of 359 programs (the benchmarks, the walk's scripts and random programs, these two in loops) lean builds took 36,045 sites at their word:

| a recording had seen it | sites | left 64 times or more | share |
|---|---:|---:|---:|
| once | 627 | 2 | 0.3% |
| twice | 415 | 1 | 0.2% |
| 3 to 8 times | 2,421 | 4 | 0.2% |
| 9 to 64 times | 16,757 | 37 | 0.2% |
| more often | 15,825 | 49 | 0.3% |

So a site that was seen once is as good as one that was seen a hundred times. They lose because something comes that no run had met until then, and not because nobody had looked long enough: what seldom runs seldom loses. In the 34 of them that are benchmarks four sites of 3,437 left, all of them seen 80 times or more.

With no profile, and with the types that a CigarScript program declares, every body has both ways, as before.

### 2. Where it was wrong, the next build takes whatever comes

The marks of a profile say what machine code lost ([0010](0010-guesses-in-the-generator.md), section 5). **A guess that left says where** (`left`: 64 times or more in one run). The next build has a second version for that instruction, and for the one in front of it, which may have left behind itself. The rest of the function stays lean. Some leaves of a run are no guess at all, as at a `throw` that a `try` catches, and say nothing of the other instructions.

**A way in that was closed, or a build that lost, ends it for the function.** Then so much was lost in so few steps that nobody should look for one instruction after the other.

A call in place goes by the records and the marks of the function that it is of.

This makes two more steps on the way from a function with every guess to one with none:

| the function has | its next build |
|---|---|
| no mark | is lean |
| a `left` | is lean, but not there |
| a `closed`, or `lost` is 1 | has second versions everywhere, and no guess in a closed point's region |
| `lost` is 2 | has no guess at all, and a closed point's region is the interpreter's |
| `lost` is 3 | isn't made |

So no site is lost at twice, and a profile only gets more marks. A site that goes to and fro between two kinds rests with the second build.

A closed point's region went to the interpreter at once if there was no guess in it to drop. Now it's compiled once more if the profile has any record of it, since the body that lost may have been lean there. The records don't say whether it was: they are wider by the time that anybody reads them. A region that loses for another reason has one losing build more.

### 3. What left at an instruction is no guess there any more

The record of an operation is a guess in every body, lean or not: a product of two floats asks each operand whether it is one, and leaves if not. The next build held no register on a guess across that instruction, and made the same guess at the instruction itself. So a program that multiplies two tables, in which one number of a thousand is an int, left its machine code 60,000 times a run in every build. A `left` takes the record of its own instruction now. That loop takes numbers for floats then, as it does with no profile ([0042](0042-a-number-is-taken-for-a-float.md)). From its second build on the program leaves nowhere, and takes 0.80 of the cycles.

**It takes the records of whoever reads the same value too,** and of what is worked out of it (`guess::in_doubt`). `a * 2 + a * 3` met ints until a float came. The first product left. Without this the next build would leave at the second one, and the one after that at the sum: a run and a build for each. A value is told by its way through the registers. Two reads of a field of one name are taken to be alike, and so are two items of one list. Where a value was fetched, from a list, a field or a call, it may have been that one's kind that left. So the product of two items is in doubt with the first of them, and not a build later with the second.

### 4. What seldom comes is cheaper as a leave

A mark costs a build, and the next body asks in every turn what this one takes for granted. So a run makes a mark of a place only where its leaves cost something: 64 of them, and one for each 10,000 steps of the run (`costs_something` in `otmof-ops/cig-script`'s `src/vm/feedback.rs`; its decision 0008, section 7). The two numbers belong together:

| | machine instructions |
|---|---:|
| a leave, and the way back in ([0010](0010-guesses-in-the-generator.md), "How the plan weighs a guess") | 756 |
| a step in machine code | about 10 |
| **one leave in 10,000 steps** | **0.75% of the run** |
| a build: the process, and 4,680 for each byte of its code (`Figures` in `pays.rs`) | 25 million for a small script, 1.4 billion for Json |

So the bound is where a run loses less than a hundredth to its leaves, which nobody notices. If a leave gets cheaper the 10,000 may shrink by as much, and if it gets dearer they have to grow. What a build costs says why there's a bound at all: as much as 33,000 leaves for a small script, and 1.9 million for Json. Json's parser reads a null at the end of each text, 205 times a run. That's 155,000 instructions of more than two billion. It was compiled anew for that, and its machine code grew by half.

A way in that was closed is a mark in any run. Then the leaves came close together, whatever the whole run did.

### 5. The report says it

`cig-cherry --report` has `lean at 7 sites` behind a body's size, and `cig cherry why` says which kinds of values a function is compiled for.

## What it gives

Both sides on one laptop, with quick builds of the compiler and the runtime, and the same runs behind each profile:

| | with lean bodies |
|---|---:|
| machine code of 43 programs, from one profile each | 0.86 |
| of twelve ports of Are We Fast Yet, of ten everyday programs | 0.78, 0.86 |
| the compiler's instructions for that | 0.90 |
| of the ports, of the everyday programs | 0.81, 0.91 |
| all compiles in the first five runs of 47 programs, from a new home | 7.4 seconds, before 11.4 |
| **a whole first run, 27 programs that a home has never seen** | **0.93** |
| CD, Towers, NBody, Havlak, Json, a program that takes texts apart | 0.66, 0.66, 0.75, 0.84, 0.88, 0.89 |
| runs that have settled, cycles of 47 programs against the compiled ones | 1.004, before 1.009 |

No first run got longer by more than 1%, which is less than two measurements of one program differ by. The body of NBody's `advance` has 8,644 bytes where it had 33,924.

Without a profile nothing changes: 270 programs that both compilers made are the same, byte for byte.

## Weighed and not taken

- **To leave out the paths that no run has taken.** A recording sees 256 steps at each doubling of a function's samples. Without the blocks that no recording had come to, the ten everyday programs have 0.75 of the machine code, and two of them took 1.3 times as long until the next build: a loop at the end of each round was in no recording. So the profile would have to say what ran. But of what never ran in a whole run there's next to nothing: without those blocks the ten have 1.00 of the code and eight ports 0.98, Json 0.92 and CD 0.95 among them. What never runs in machine code is second versions and ways out, and hardly ever a path of the script's own.
- **To leave at every way aside,** whatever the runs met there. One of the ten took 1.07 of the time when it had settled: a write that adds a field to a map went out in every turn.
- **Any mark ends it for the whole function.** Json's second build had 487 KB for the first one's 305, because its parser meets a null at the end of each text.
- **To take a site for unknown until it has been seen a few times.** By the count above there's nothing to win.

## How it's held

- **What a body does with something new** (`crates/cig-codegen/tests/runs/lean.rs`): numbers, a place in a list that counts from the end, a field that is written and one that is read, a method's receiver (`methods.rs`). It leaves in front of the instruction with nothing done, or behind it with all of it done, and goes on after a mark.
- **What a site says, and until when** (`guess.rs`): each kind of record, each kind of mark, and what is in doubt with what left.
- **Five kinds of sites that go to and fro between two things** (`tests/steps.rs`): one build loses, the next takes both, and three more runs lose nothing. The marks and the build stay as they are.
- **The differential suite** lies about fields and methods as well as about operations (`DIFF_PROFILE=lies`), so that a lean body is wrong at every site. And the runs whose machine code comes and goes at any step have it, for every other script, from the record of its first 60 steps alone: what comes later is new.
- **No build is less careful than the last** (`tests/marks.rs`), as before.
