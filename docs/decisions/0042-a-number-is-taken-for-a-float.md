<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0042: A number is taken for a float, and a loop may lose that bet once

**Status:** accepted and built, 2026-12-30 (otmof-ops/cig-script#388)

- Related: [0010](0010-what-runs-as-native-code.md) (what runs as machine code), [0028](0028-methods-lengths-and-numbers.md) (numbers), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (the picture, and the second versions of blocks), [0041](0041-what-was-asked-of-an-item-is-known.md) (items)

## Context

A quotient is an int where nothing is left and a float otherwise, so a table of quotients has both. The program's text says of its items that they are numbers, and no more. In `total += a[i][k] * b[k][j]` the machine code asked each operand which of the two it is, for the product and again for the sum, and had both ways to go on for each. That took 77 instructions an item, of which 8 did what the line says.

A profile knows better, but nobody has one of a program that was compiled once and shipped.

## The decision

### 1. One of two such numbers is expected to be a float

Then what comes of them is a float, whatever the other one is, and nobody has to ask that again. The first operand is asked: a float is taken as it is, and an int becomes a float if the second one is a float. **Two ints lose the bet.** Their sum is an int, so the code goes on aside, in the second version of the block ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md), section 5), and works with what they are.

The remainder of a division isn't bet on. It's asked of ints nearly always.

**Who says that something is a number.** Nearly always it's the arithmetic. The runtime's methods do so too: `xs.sum()` is a number, and nobody knows of which kind. But in `p.sum()` that may be a function of an object's own. The estimate ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md), section 6) used to take both words together, whatever `p` was. So a loop that made an object, moved it and added its sum up lost its bet over ints, and took 1,507 cycles a turn. With the same function under the name `total` it took 802. Now the runtime's method has a say only where it may be the one that is called: where something else than a map may come, or a map that may have no function under a name that maps have a method under. They have a `len` and a `get`, but no `sum`, no `max` and no `join`. The loop takes 803 cycles under either name.

### 2. An innermost loop with a bet in it has a general version of its own

The code aside is made for what seldom runs: its values lie in the frame, and it's far away. A loop over ints would go there in every turn, and took twice its instructions.

So there are three versions of such a loop. The first takes numbers for floats. Whoever loses that bet goes on aside as anywhere, but only to the end of that turn. There begins the third one, in which each number is asked, and which has registers for its values like any loop. It lies behind the other code that runs, and whoever is there stays until the loop ends. So a loop loses its bet once, however many turns it has.

The first walk through a function finds the loops with a bet, and the second one gives them their general version, as it is for what a turn leaves behind ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md), section 3). A loop with others inside has none: beside those it seldom turns.

**What is lent for good stays so.** An argument is lent to its register for as long as the body runs, and so is a text of the program. A loop's head that took such a value for one in the register's own place had to empty that place behind the general version, and the loop around knew nothing of it. It's lent for good in a loop now if every way into it says so, and the runtime can't come in further down: an error may leave the body and come back at a catch, and then the value lies in its own place alone.

### 3. In the code aside, what everybody says is a number has to be one

The general way to add two values may give a text, which owns memory, and whoever reads the sum has to ask. Where both are said to be numbers the body leaves if one is none. So the sum is a number too.

## What it gives

Instructions and cycles an item, of a loop that adds up products of two lists, and of others beside it:

| numbers | before | after |
|---|---:|---:|
| floats | 78.1 / 15.0 | 46.1 / 11.0 |
| ints | 42.1 / 5.4 | 45.2 / 5.6 |
| both, in turn | 72.6 / 13.8 | 75.1 / 13.4 |
| two tables of 30 by 30 floats, multiplied | 77.2 / 12.6 | 58.2 / 7.8 |

An everyday program that multiplies two such tables takes 0.72 of the instructions and 0.61 of the cycles. Sieve of Are We Fast Yet takes 0.97 of both, and NBody has 0.92 of the code. The other programs that are measured take what they took.

Outside of innermost loops a bet that is lost is lost again in each turn. A loop around another one, which reckons with quotients, takes 1.16 of the cycles where they all are ints, and 0.69 where they are floats.

## What was considered

- **To look at the first item in front of the loop,** and to go into a version for floats or into one for ints. What the first one is says nothing of the others where a table has both, so each turn would have to ask all the same.
- **To stay in the code aside until the loop ends.** That's the general version without registers: 84 instructions an item for ints, and 109 for both in turn.
- **To bet on ints.** Two of them have to be looked at for an overflow, and a quotient that is one by chance stands beside others that aren't.

## How it's held

- `runs/bets.rs`: sums of floats, of ints and of both, each as what it is, with the steps taken in either version of the loop.
- `reach.rs`, `a_function_of_a_maps_says_alone_what_a_call_of_it_gives`: what an object's own function gives, what the runtime's method gives, and both where either may be called.
- `tests/corpus/walk/a-bet-on-floats.cig`: lists of each kind of number against each other, a loop in a loop, ints that no float can say, a sum that is too large for an int, and things that are no numbers.
- Random programs over tables of numbers of both kinds (`DIFF_GRIDS_RANDOM`, [0041](0041-what-was-asked-of-an-item-is-known.md)).
- **Planted mistakes:** five. Two ints that pass for two floats, the bits of an int taken for a float's, a head that says of a value that it's lent for good though one way brings one of its own, and the same though the runtime comes in further down: a test or a script of the corpus sees each. The fifth is a sum in the code aside that isn't said to be a number. It only takes longer, so no output shows it.

## What would undo it

Lists that say what kind their items are, or a profile that every program brings along.

And one thing would be worth a change if a program shows it. In the general version of a loop a call by a name that lists or texts have a method under, like `x.sum()`, is the runtime's in every turn if nobody knows there what `x` is. That version has no second way to turn to. Only a loop that lost a bet for another reason gets there.
