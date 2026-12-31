<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0041: What was asked of an item is known

**Status:** accepted and built, 2026-12-30 (otmof-ops/cig-script#388: idea I235)

- Related: [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (the picture, and the second versions of blocks), [0033](0033-nobody-borrows-while-machine-code-runs.md) (nobody else writes meanwhile), [0039](0039-the-fields-of-an-object-lie-in-its-block.md) (fields), [0040](0040-a-loop-over-a-list-begins-with-a-mov.md) (a list that a loop walks)

## Context

The picture knew the fields of a map: where one lies, and what it holds until somebody may have written it. Of a list it knew where the items lie and how many there are, and nothing of any item.

- `t = v[i]; v[i] = v[j]; v[j] = t` asked twice whether `j` is within the list, worked out twice where `v[j]` lies, and asked whether what goes from there owns memory, right behind seeing that it's a number.
- `total += a[i][k] * b[k][j]` read `a[i]` in every turn over `k`: its bounds, its place, its kind, and the two words that say where that row's items lie. That was 14 instructions of 73, for a row that no turn changes.

## The decision

### 1. The picture has the items that were looked at

Each by its list and its index: where it lies, and what it holds, as of a field. Whoever looks again asks nothing, and works out no address. The same index is the same value, or the same constant of the program's.

**A write may be to any of them.** Two indexes may be equal by chance, and two registers may have one list. So a write gives the item it goes to its new value, and leaves of every other one what is so either way: its kind, if both have the same. Two different constants, neither from behind, are two items.

**Whatever makes a list longer or shorter takes all of it away,** and so does whoever runs in between and may write to one. Where ways come together, what all of them know stays.

### 2. An item that every turn reads is read in front of the loop

That's so if the list is known all through the loop ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md)), if no turn writes the register with the index, if nothing in the loop writes to a list or runs anybody else, and if the instruction stands on the straight way from the loop's beginning, where every turn passes. Each way into the loop reads the item then. If it's a list itself, where its items lie and how many there are is read with it.

**The body leaves at the loop's beginning where that goes wrong:** the list has no such item, or it's of another kind than the program is seen to put there. The bytecode goes on from there and finds out whether anybody wants the item. A `for` loop with no turn to run never comes to its beginning, so nobody asks for it.

**Amended 2026-12-31: a head never leaves for what the turn would have managed.** `xs[-1]` is the last item, and the turn itself knows that: it goes on in the second version of its block. The loop's beginning has none, so it left, each time that somebody came. After 64 times the way in was closed, and a program that's compiled once has no next build to learn it in. Now an index below zero is worked out in front of the loop, once for all turns. A list without such an item is an error in the turn, whichever way that's read. So the body leaves, and nobody counts it as a guess that failed. If a `try` takes errors in the loop it does count, as everywhere: there's a next turn then, and it would leave as well.

What else a loop's beginning asks for was gone through by the same rule: a map's fields, the kinds of what lies in them and in items, how long the lists are that a counter reads, and what a call in the loop may have taken away. All of that leaves where the turn would have left as well, or the turn has an error there.

### 3. A sum of ints that was asked is known too

**Amended 2026-12-31.** `heap[child + 1]` behind `child + 1 < count` worked the sum out once more and asked once more whether it's an int. And it got another value for the same number, so that the two items were strangers to each other. Now the picture has the sums, differences and products of ints that were asked, by their operation and both numbers. They are forgotten where ways come together.

### 4. Where ways come together, each brings an item of its own

**Amended 2026-12-31.** `if heap[child + 1].n < heap[child].n { child += 1 }` leaves another `child` on each way, and each way has looked at `heap[child]` for its own. What comes next reads that again, for certain: nothing stands before it that goes elsewhere, or that may write to a list. So the item goes on being known, in registers that each way fills with what it knows. So does a field that is read of it, if the ways know the literal that made their maps ([0032](0032-a-map-has-the-shape-of-the-literal-that-made-it.md)), and a field of a map that a register brings from each way.

**One of the ways may know nothing.** It looks at its end, and asks what the code behind it would have asked, no more and no less. That is as much code as before, since nobody asks behind. With two such ways it would be more.

## What it gives

Instructions and cycles against the same compiler without it:

| program | instructions | cycles |
|---|---:|---:|
| two tables of 30 by 30 numbers, multiplied | 0.87 | 0.86 |
| Richards of `bench/compute` | 0.92 | 1.00 |
| Permute | 0.93 | 0.95 |
| `fannkuch` | 0.94 | 1.00 |
| Towers, and a graph with a heap | 0.97 | 0.98 |
| Queens | 0.98 | 0.99 |

The other programs that are measured have none of this in what they run most, and take what they took.

**The two later points** are for a loop that picks one of two items, as a heap does in every turn. That turn takes 101 instructions instead of 118, and a script that finds its ways through a graph takes 0.95 of its instructions and 0.98 of its cycles. The other programs that are measured take what they took.

## What was considered

- **Only the first half.** Counted by itself it gave 1.4% over nine ports and nothing in the everyday programs. It's what the second half needs.
- **To read ahead where the loop writes to lists too,** and to ask at each write whether it's the row. A loop that adds into `c[i][j]` would win by it. It isn't built.

## How it's held

- `runs/items.rs`: the row is read before the first turn, and with no turn nobody asks for it; a row that the loop replaces is read in the turn itself, by either of the list's names; two indexes that are one.
- `tests/corpus/walk/an-item-is-known.cig` and `an-item-read-ahead.cig`: indexes that are equal by chance, lists under two names, lists that get longer and shorter, a function that is called in between, no turns, no such index, things that are no lists.
- `runs/ways.rs`, and `tests/corpus/walk/what-each-way-knows.cig`: items and fields of each kind that two ways bring by another index, out of another list, or in another map; a way that hasn't looked, with an index that names nothing; sums that are asked again when what they are of has changed.
- A build that audits holds each item it goes by to where it lies and what it holds.
- **Random programs over tables of numbers** (`DIFF_GRIDS_RANDOM`): lists of lists under several names, indexes that are one now and then, rows that change places, get longer, or are put for others in the loop that reads them. On the heap with a fence too, and in a loop (`DIFF_LOOPED_RANDOM`).
- **Planted mistakes:** seven. What is known stays when a list gets shorter; a write leaves every other item as it was; an index from behind is another item than the same one from the front; nobody asks whether the index is within the list; what goes from an item is a number, whatever it is. A script or a test sees each of these. Two only take time: to read ahead where the loop writes to lists, or where a turn writes the index, since every way back reads the item again.
- **And of the two later points,** nine. A sum, a difference and a product pass for one another, or by one of their two numbers alone. One way says for all what kind an item is; an item is known by its list alone, a field by its name alone; a way that hasn't looked doesn't ask what kind the item is, or whether the index is within the list. A test or a script sees each of these. Nothing sees that such a way doesn't ask what kind the *field* is: that takes an analysis that is wrong about the program. Nor is it seen that sums stay behind ways that come together, since there none has a register that they would be found by.

## What would undo it

Lists that say what kind their items are. Then a read asks for nothing but its bounds.
