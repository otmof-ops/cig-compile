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

**One sighting is enough.** In the first runs of 336 programs (the benchmarks, the walk's scripts and random programs, these two in loops) lean builds took 24,982 sites at their word. None of the 512 that a recording had seen once left its machine code, and none of the 556 seen twice. The 29 that left it 64 times or more had been seen twelve times or more, 18 of them more than 64 times. They lose because something comes that no run had met until then, and not because nobody had looked long enough: what seldom runs seldom loses.

With no profile, and with the types that a CigarScript program declares, every body has both ways, as before.

### 2. Where it was wrong, the next build takes whatever comes

The marks of a profile say what machine code lost ([0010](0010-guesses-in-the-generator.md), section 5). **A guess that left says where** (`left`: 64 times or more in one run). The next build has a second version for that instruction, and for the one in front of it, which may have left behind itself. The rest of the function stays lean. That matters where the text ends: a parser meets a null at the end of each text it reads, in five instructions of hundreds, and some leaves of a run are no guess at all, as at a `throw` that a `try` catches.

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

The record of an operation is a guess in every body, lean or not: a product of two floats asks each operand whether it is one, and leaves if not. The next build held no register on a guess across that instruction, and made the same guess at the instruction itself. So a program that multiplies two tables, in which one number of a thousand is an int, left its machine code 60,000 times a run in every build. A `left` takes the record of its own instruction now. That loop takes numbers for floats then, as it does with no profile ([0042](0042-a-number-is-taken-for-a-float.md)), and leaves twice.

### 4. The report says it

`cig-cherry --report` has `lean at 7 sites` behind a body's size, and `cig cherry why` says which kinds of values a function is compiled for.

## What it gives

