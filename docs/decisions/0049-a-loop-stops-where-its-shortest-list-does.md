<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0049: A loop stops where its shortest list does

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (the picture, and what a loop's head knows), [0041](0041-what-was-asked-of-an-item-is-known.md) (what needn't be asked again), [0043](0043-a-loop-that-counts-has-one-counter.md) (a loop that counts)

## Context

`for k in 0..n { total += a[i][k] * b[k][j] }` asked in each turn whether `k` is an index of `a[i]`, and again of `b`. Neither list changes in the loop, and `k` only grows. So all of these questions are answered in front of the loop, by one about `n`.

But `n` may be larger than a list is long, and then the script has an error in some turn, behind everything that the turns before it did. One answer to that is a second version of the loop, which asks as before. Machine code would be twice as large for each such loop, for a case that hardly ever comes.

## The decision

**The loop stops where the shortest of its lists ends, if that's in front of its limit.** The least of the limit and of the lists' lengths is worked out once in front of the loop, and a turn asks for no other end. Where the loop stops it asks whether its limit was reached. If it wasn't the body leaves, and the interpreter does the turn that has no such item, from that turn's beginning. It finds the error where the bytecode has it, and everything that the turn does before that is done. So there's one version of the loop, one comparison more behind it, and none in it.

**The lists are those that every turn reads or writes at the loop's index** before it can go two ways. One that only some turns read, behind a condition, says nothing about the others: the loop goes on behind that list's end, and those turns ask. The loop's head has to know how long a list is all the way through, so not every turn may call somebody who might change that. A turn that does, or that pushes or pops, says at its end how long the list is by then, and where the loop stops ([0053](0053-what-stays-the-same-in-a-loop-is-read-once.md)).

**The first index has to be known for no less than zero,** since one below zero counts from the end. It's known of a constant, of the index of a loop that begins with such an int, and of the sum or the product of two such ints ([`loaded.rs`](../../crates/cig-codegen/src/loaded.rs)). So `for j in (i + 1)..n` is one, and `for i in a..b` with parameters isn't.

**Whoever comes in at the loop's head works the least out anew.** The interpreter may come in at any turn, also at one that the lists haven't got: then the body leaves before it does anything.

## What it gives

A turn of the loop above takes 25 instructions for 29. Beside the same compiler without it, on a Lion Cove core (Core Ultra 7 255H), over five layouts of the stack and the heap:

| program | instructions | cycles |
|---|---:|---:|
| two tables, multiplied | 0.90 | 0.95 |
| the spectral norm of `bench/compute` | 0.97 | 0.99 |
| the ports of Are We Fast Yet, seven other everyday programs, four others of `bench/compute` | 1.00 | 1.00 to 1.01 |

Of 43 programs counted once, no other has a loop that reads lists by an index alone and takes much of its time.

**A way through a graph and a sort are the same as before.** The heap of the first works out its indexes from each other, `2 * i + 1` and the half of `i - 1`. What it asks most is of what kind an item or a field is, 12.5% and 10.2% of its steps. The second asks for the kinds of fields, 15.2%. No list's length says anything of that.

## What was considered

- **To leave at the instruction in front of the next turn,** with the index of the turn before. The way out of every loop that isn't cold asked for that index then, so it was kept beside the new one, and the loop lost its question at the end of the turn ([0048](0048-a-value-is-made-where-it-stays-and-a-turn-asks-at-its-end.md)): 27 instructions a turn and 1.16 of the cycles.
- **A second version of the loop** with all questions in it, as a loop has that bets on floats ([0042](0042-a-number-is-taken-for-a-float.md)). It costs its size wherever there is such a loop.
- **To ask only for the last index.** `n <= a.len()` is one question for each list where the least is one for all, and the answer "no" would need a version of its own again.

## How it's held

- `runs/limits.rs`: lists that are longer than the loop goes, as long, too short by one, by two, by all, and empty, from the first item on and from a later one. Where the list ends first the body leaves at the beginning of that turn, with its index in both registers and with all steps but those of the turns that were made, and holds nothing any more. The shorter of two lists says where that is, whichever it is. The interpreter comes in at the loop's head: at a turn that the list has, at the first one that it hasn't, and further on. A loop from below zero asks in each turn. So do the turns that read a list behind a condition, also one behind another list that every turn reads.
- `loaded.rs`: which first indexes are known not to be below zero, of numbers, of another loop's index, and of sums, products, differences, quotients and rests of those.
- `tests/corpus/walk/a-list-ends-before-its-loop.cig`: all of this by scripts, with lists that were longer before, behind whose end numbers lie still; loops that make their list longer or shorter, that are left early or go on early, that catch the error themselves, and that lie in each other. With budgets that end in the middle, on the heap with a fence, and in a build that asks after all and stops where the answer isn't what was taken for granted.
- **Random programs** (`DIFF_GRIDS_RANDOM`) have such loops: from the first item, a later one, one from the end, or behind another loop's index; up to the row's length, one further, or a number; over one row, two, or one that the turn writes to, makes longer or shorter.
- **Planted mistakes:** eleven, and a test sees each. Nobody asks whether the first index is below zero, or a way into the loop whether its first turn has an item. The least is the limit, whatever the lists say; only the first list says where the loop stops, or one that only some turns read does. The loop goes on to its limit, the interpreter is given the index of the turn before, or nobody asks behind the loop whether turns are left. An index inside of one list is inside of any. Whatever a loop counts up from is taken for no less than zero, and so is a difference. Nine of them change what the scripts of the corpus print.

## What would undo it

Lists whose length can change while a loop reads them without anybody running in it.
