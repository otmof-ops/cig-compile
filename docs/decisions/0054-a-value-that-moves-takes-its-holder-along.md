<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0054: A value that moves takes its holder along

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (who holds what), [0036](0036-machine-code-fills-what-the-runtime-makes.md) (what nobody reads again gives its own holder), [0038](0038-what-a-call-is-given-is-lent.md) (what a call is given is lent), [0041](0041-what-was-asked-of-an-item-is-known.md) (an item is known), [0052](0052-a-register-goes-where-it-saves-a-read.md) (cycles go to reads)

## Context

A list, a map or a text says how many places hold it, and whoever puts one somewhere counts it. Where a value goes from one place to another it's counted up for the one and down for the other, and it has as many holders as before.

Towers moves disks between three piles, and each pile is a chain of records. The function that moves them was written by hand, and one thing after the other struck out. Cycles for one call with its move:

| | cycles |
|---|---:|
| as it was | 35.3 |
| without all that a call costs, of twelve kinds | 26.6 |
| and without a holder for what only moves | 17.4 |
| and without the questions about kinds and shapes | 14.8 |
| C++ | 7.3 |

One move counted disks up and down eight times, and four of those went to one word, each waiting for the one before it. With nothing else changed the holders alone took 35.3 to 25.6.

So 30 programs were run instruction by instruction, 300,000 of each. Of a thousand instructions, how many count a holder, and how many of those have a partner that counts the same block the other way within the next 400:

| | counts | in pairs |
|---|---:|---:|
| Towers | 57 | 56 |
| a way through a graph, with a heap | 16 | 14 |
| `nbody` of `bench/compute` | 14 | 12 |
| CD | 13 | 7 |
| List | 11 | 6 |
| the other 25, mean | 2 | 1 |

And who the partners are:

- **Towers:** all are moves. `disk.next = top; piles[to] = disk` counts `top` up for its new place and down for the old one.
- **The graph:** `heap[i] = heap[child]; i = child`. The entry goes up in one turn and down in the next, where its old place is written over. Written by hand, a turn of that loop takes 17.4 cycles without the two and 17.9 with them: they go to two words, and nobody waits for them. That's left as it is.
- **CD and List:** a value gets a holder in front of a call and loses it behind it, since the function that is called may take it out of the place where it lies. That's no move. Whoever knows what a function writes to could tell.

## The decision

([`body/walk/passing.rs`](../../crates/cig-codegen/src/body/walk/passing.rs))

When a place gets something else, the body knows by [0041](0041-what-was-asked-of-an-item-is-known.md) what lies there if it was read a moment ago. Three things can take that one's holder along.

### 1. A register that was lent it

`was = l[i]; l[i] = y`, and `was` is read again. Its own place in the frame would get a holder now, and the item would lose one. So the item's is the register's from there on, and the old value isn't even looked at.

The register's own place doesn't get the value at once. The picture says that the register holds it and that nobody has written it home. If it's given away next, nobody ever does.

- **What can lie between the two halves:** nothing, they are one instruction. If something older waits in the register's own place it goes there and then, and that may be the last holder of something, for which the body may have to leave. By then the new value lies in the item, and the register is written home with the holder it has.
- **Who puts it right later:** every way out writes home what isn't yet. So does a way to a place where others come together, unless all of them have it in hand.

### 2. Another place that got it a moment ago

`a.next = b.next; b.next = null`. For the time between the two there is one holder and there are two places. The first store counts nothing, if the instructions behind it lead straight to one that writes over the old place, sixteen at the most, and none of them lets go of anything or asks how many hold something. When the old place gets something else, its holder is the new one's, and again nobody looks at the value.

- **What can lie between the two halves:** a field or an item that isn't what the body took it for, an index that names no item, a sum that runs over, the end of the steps, and each of these may be caught by a `try`.
- **Who puts it right:** every way out counts one holder more before it does anything else. A way aside that comes back counts, and takes it back when it returns; if that was the last one, because its old place went meanwhile, the body leaves and counts again. Anything else that is made in between counts first: a call, a list or a map that is made, a text that gets longer. That one is longer where it lies if one place alone holds it, and here two do.

### 3. The register that it is stored from

[0036](0036-machine-code-fills-what-the-runtime-makes.md) had this for a register whose own place has the value and which nobody reads again. Now it may be the one that lent it: `x = {…}; y = x; l[i] = y`. A function in place gives its result so, and its argument, and what a function returns goes the same way.

- **What can lie between the two halves:** nothing.

### 4. What is stored twice is known twice

`l[i] = l[j]` made the body forget what `l[j]` holds, since `j` may be `i`. If it is, the item holds the value that was just stored, which is the same one. So it's still known, and a swap finds it.

Where ways come together a register got a new name for its value, if one of them had asked what it is, and the item that has the same value kept the old name. Now it has the register's.

## How it is held


- **Holders by hand** (`runs/moved.rs`): two items change places, a list, a map and a text, under two indexes or one, and the body leaves between the halves or doesn't. Each place that has a value then has one holder. In one of these the values say that one holder less has them than is true: nobody notices, since nobody asks. Something older waits in the place that takes a value, or nothing does. What a function makes goes to an item by way of two registers.
- **The body itself** (`body/walk/passing.rs`): of what is made for a swap, for three fields that go round, for the first of a chain, and for a function that calls two others in place, no step on the ways that mostly run writes how many hold something. With a list made between two halves there are such steps.
- `tests/corpus/walk/a-value-that-moves.cig`: chains, swaps, a list that moves up and down, a chain that is turned round, a text that gets longer while two places have it; and between the halves an index that names no item, a sum that runs over, a record that has its fields elsewhere, a question about the value that moves. Two places are one now and then.
- **Random programs** (`DIFF_MOVED_RANDOM`): records that hang on each other, in items and fields, are swapped, taken from the front, put in front, turned round, moved up and down, and sink in a heap. Something stands between two halves in every second move. The runtime that the suite is built with says how many lists and maps are left at the end, and writes over what it frees.
- **An audited build** asks of each value that lies in one place more than it has holders whether it has one at all, and of a register whose value isn't written home whether its place has nothing.
- **Two guards in the walk itself.** Whatever lets go of something, or has the runtime look into a register's place, says so if a value still waits for its holder or isn't written there. Then the function has no such body, and the suite stops ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md)).
- **Planted mistakes:** PLANTED

## What it gives

Cycles and instructions beside the same compiler without it, over five layouts of the memory:

| | cycles | instructions | machine code |
|---|---:|---:|---:|
| Towers | 0.63 | 0.74 | 0.95 |
| a table that is read, added up and written | 0.97 | 0.98 | 0.96 |
| the 31 others | 0.98 to 1.03 | 0.998 to 1.001 | |
| mean of 33 | 0.985 | 0.990 | 0.997 |

WARMED

Towers counts nothing any more in its moves: of a thousand instructions 57 did before, and none does now. That's more than the holders by hand gave, 0.73, since the values that go through the functions in place aren't written to the frame on their way either.

## What was considered

- **The heap's loop,** `heap[i] = heap[child]; i = child`. The item that a turn leaves behind could go into the next turn as one that has no holder of its own, and each way out of the loop would count it. By hand that's 0.5 of 17.9 cycles a turn, and a loop's head would have to know one thing more.
- **Holders for what a call may take away.** CD and List have most of theirs there. Whoever knew which fields a function writes, with all that it calls, could leave them out.
- **To keep in hand what a call gives and what a literal makes.** Each is written home and taken from there again if it's given away next: three stores. Of 1,000 instructions that's 3 of `Storage`, 2 of a script that sorts, and less than one in most programs.

## What would undo it

A count that somebody else reads while machine code runs, on another thread or from a signal.
