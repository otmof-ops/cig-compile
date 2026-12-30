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

**The body leaves at the loop's beginning where that goes wrong:** the index isn't within the list, or the item is of another kind than the program is seen to put there. The bytecode goes on from there and finds out whether anybody wants the item. A `for` loop with no turn to run never comes to its beginning, so nobody asks for it.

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

## What was considered

- **Only the first half.** Counted by itself it gave 1.4% over nine ports and nothing in the everyday programs. It's what the second half needs.
- **To read ahead where the loop writes to lists too,** and to ask at each write whether it's the row. A loop that adds into `c[i][j]` would win by it. It isn't built.

## How it's held

- `runs/items.rs`: the row is read before the first turn, and with no turn nobody asks for it; a row that the loop replaces is read in the turn itself, by either of the list's names; two indexes that are one.
- `tests/corpus/walk/an-item-is-known.cig` and `an-item-read-ahead.cig`: indexes that are equal by chance, lists under two names, lists that get longer and shorter, a function that is called in between, no turns, no such index, things that are no lists.
- A build that audits holds each item it goes by to where it lies and what it holds.
- **Random programs over tables of numbers** (`DIFF_GRIDS_RANDOM`): lists of lists under several names, indexes that are one now and then, rows that change places, get longer, or are put for others in the loop that reads them. On the heap with a fence too, and in a loop (`DIFF_LOOPED_RANDOM`).
- **Planted mistakes:** seven. What is known stays when a list gets shorter; a write leaves every other item as it was; an index from behind is another item than the same one from the front; nobody asks whether the index is within the list; what goes from an item is a number, whatever it is. A script or a test sees each of these. Two only take time: to read ahead where the loop writes to lists, or where a turn writes the index, since every way back reads the item again.

## What would undo it

Lists that say what kind their items are. Then a read asks for nothing but its bounds.
