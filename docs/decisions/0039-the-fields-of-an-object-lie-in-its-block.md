<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0039: The fields of an object lie in its block

**Status:** accepted and built, 2026-12-30 (cig-script#388, S5: ideas I185 and I186). Section 7 since 2026-12-31.

- Related: cig-script's decision 0036 (a list and a map are one block), [0025](0025-machine-code-looks-for-itself.md) (machine code looks into lists and maps by itself), [0036](0036-machine-code-fills-what-the-runtime-makes.md) (and fills new ones)

## Context

In cig a list or a map is one block since interface 16: a head, and up to 32 values behind it. One that got more than it was made for has its values in memory of their own. The head says where they are in either case.

Machine code read that address out of the head, and then the field. The second load waited for the first. A loop that goes from one object to the next by `x.next` waited for two loads at each, one behind the other. It could do nothing else about it: the next object's address is what the second one brings.

## The decision

### 1. One compare says what the map is and where its values lie

A body has always held a map's shape to the one it knows, from the instruction's site or from the literal that makes the maps there. That word has two bits besides since interface 16. One is set where the map has its values elsewhere than in its block, the other where it has no shape. So where the word is the shape that was expected, the field lies in the block at a distance that's known, and nothing else is asked.

No map's word is zero, and the cell of a site that has met no map is. So the question whether a map has a shape at all, which came before the compare, is gone too.

### 2. Aside, one of the two bits is taken off

Where the two aren't the same, the map may have the shape all the same and its values elsewhere. On a way aside the bit that says so is taken off, the word is compared again, and the field is found by the address in the head. The other bit stays. Without it the word of a map that has no shape would be zero, and that is what a site holds that has met no map. Then come the shapes that the site met before, and then the interpreter, as before.

At a place that only one literal's maps come to, a word that isn't the literal's shape leaves the body, whichever part of it is another. `reach.rs` says that such a place is one, and that's a guess. Nothing rests on it: the compare decides, and the bytecode takes the map by its address. Going on in the block's second version there doubled the code.

### 3. The distance is in the instruction

Our back end made each address by a sum first: where the values begin, and so far on. Then it read there. Now a place that's so many bytes from an address is said like that in the instruction that reads or writes it, and nobody makes the sum (`flint/fold.rs`). That goes for every place, not only for fields.

So `x.next` is a compare, a jump and a load. And what is known of an object's other fields stays known behind a store to one of them: they lie at different distances from the same address, so they are different places.

### 4. Lists are read by their address

A list that a hot loop goes through has mostly got its items by `push`, or has more than 32. Its items lie elsewhere, so a sum would be wrong nearly always. A loop also asks a list once and then goes by its items' address.

### 5. What is made here is known to lie in its block

The runtime gives a new block with room for up to 32 with its items behind the head. So machine code writes the values there and reads nothing back. A list that gets more room than that at once, for a `repeat` behind it, is asked where they lie.

`{}` is asked for with room for four fields, as the interpreter's own has, or for as many as follow it (section 7).

### 6. The offsets

They are cig-native's, and the names of the old ones are gone, so that nobody takes a list's for a map's: the address of the first value lies at 16 in a list and at 32 in a map, and how many there are at 24 and at 40. A map says that in four bytes, and what follows them is the runtime's.

### 7. A field that a map hasn't got goes behind its last one

(Since 31 December 2026.) `o.x = v` where `o` has no `x` was the runtime's to do. It needed a frame for that, and behind it the code went on in its second version, in which the runtime does each write of a field. An object that gets eight fields one after the other took 828 cycles.

**The place in the code says what becomes of the map.** Its cell has the shape that maps have with the field, how far the field lies from the first value, and the shape that they had before (cig-script's decision 0032, section 3; interface 18). A map of that older shape gets the value behind its last one, a length that is one more, and the new shape. That's asked on the way aside: whoever has the field already pays nothing for it. No value has moved, so the code goes on in its main version. The word that says the map's shape is another one now, and so it's a variable from there on. And nobody knows any longer that a key is missing.

The runtime does the write where the block has no room. So it does where the code knows the same map by a second name, since the word of that one would be old. Only this way asks for that.

**Of a map that was made here all keys are known,** from the `{}` or the literal on. So it's certain that a field is new, and where its value goes. It's written there at once, and nobody looks first whether it's there. One question is left: whether the cell knows what a map of this shape becomes. In a row of writes that's the shape which the one before has just given.

**The block has room for what follows.** The code behind a `{}` or a literal says which fields come next: as far as the next jump, those that are written through a register that has the map. So the block is asked for with room for them, for up to 32 values. An object of eight fields was one block and then, as its values moved, two. Now it's one. The first map of a literal is the runtime's to make and has no more room than for itself. That's why a write behind a literal looks whether there is some.

**Several kinds by turns.** A cell holds what its place found last. What it held before is in the table of cig-script's decision 0032, and machine code looks there before it asks the runtime. A place that sees five kinds takes 41 cycles a turn where one with a single kind takes 38. A write into a map that was made here has the same kind in every turn and doesn't look there. But where a function is in place at several calls and gets its maps from them, they share its cell.

**The code aside leaves new fields to the runtime,** with one exception. A loop that lost its bet on a float ([0042](0042-a-number-is-taken-for-a-float.md), section 2) stays in its general version until it ends, so that one gives its objects their fields too, by the place's cell.

| cycles for one object, made, read and let go of in a loop (both sides as they ship, medians of 15 runs) | before | now |
|---|---:|---:|
| `{}` that gets three fields | 322 | 54 |
| `{}` that gets eight | 828 | 80 |
| a row that gets five, and a sixth on some ways | 433 | 91 |
| two kinds of literals by turns, each given a field by one function | 224 | 54 |
| an object of two fields and two functions that share it, both called | 1,609 | 803 |

The machine code of such a program is shorter, too: 0.63 of the bytes for the eight fields. The second version of the code behind each write isn't needed any more. In the last line most of the gain comes from elsewhere: the loop kept its ints once the estimate knew whose `sum` it calls ([0042](0042-a-number-is-taken-for-a-float.md), section 1). What is left there is what this section doesn't reach. The object lies in a variable that its functions share, and the time goes into making them and into finding out that nobody holds the ring they are.

## What it gives

A warm turn of seven ports of Are We Fast Yet, compiled by CigCompile with this and without it, each with its own cig as the runtime. Both are plain builds, on an Intel Core Ultra 7 255H. The numbers are ratios of cycles, and of instructions in the last column.

| | a slow core | a fast core | instructions |
|---|---:|---:|---:|
| Bounce | 0.77 | 0.79 | 0.83 |
| Storage | 0.78 | 0.78 | 0.73 |
| Json | 0.82 | 0.81 | 0.87 |
| List | 0.84 | 0.83 | 0.94 |
| Towers | 0.88 | 0.88 | 0.96 |
| Permute | 0.91 | 0.95 | 0.98 |
| Queens | 0.95 | 0.88 | 0.93 |
| **mean** | **0.85** | **0.84** | **0.89** |

Whole runs of all twelve ports, with their start and warming up, take 0.88 of the cycles on a slow core: Storage 0.80, Havlak 0.80, Bounce 0.83, and at the most Mandelbrot 1.01. The code is as long as it was or a little shorter.

The two large ones hold less, too: at its peak Havlak has 0.85 of the 117 MB of its own that it had, CD 0.89 of 7 MB. The resident peak of all twelve is 0.99 in the mean.

## What was considered

- **Holding the address in the head to the block's own at each map.** That's safe with no help of the runtime's. It takes four instructions for each object, and List of Are We Fast Yet took 0.98 of the cycles it had taken where it takes 0.83 with the bit.
- **Leaving the body where a map's values lie elsewhere.** A program whose objects grow past what they were made for would leave at each of them.
- **The same for lists.** See section 4. A literal like `[left, right]` would gain by it. It takes the feedback of a run to know which is which.

## How it's held

- The audited build looks at both at every map that's looked into, known or not: a word that is a shape and nothing else belongs to a map whose first value lies behind the head, and no word is zero. It holds a new block to its items' address, its length, its holders and its room.
- The crate's tests run with maps that have their values in the block and elsewhere, and send one with a literal's shape and its values elsewhere to a place that the literal's maps come to.
- `tests/corpus/walk/where-the-fields-lie.cig`: the same fields in maps that were made whole, that grew, that shrank, and that came from JSON, by turns through the same functions, and maps that move while a loop has them in hand.
- The random functions that every pass of the back end is held to have places said by a sum, or two of them.
- Section 7: the crate's tests (`runs/gaining.rs`) say that nobody is asked, how much room a map was made with, and who holds what is in it: for maps from elsewhere with their values in the block or not, by a second name, and made from `{}` or a literal with one to nine fields, with each of the places not knowing its shape yet. `tests/corpus/walk/a-map-gains-a-key.cig` has what a script can see of it. Random programs do the same in all orders (`DIFF_GAINING_RANDOM`). The audited build counts the keys of a map that it knows all keys of.

## What would undo it

Programs whose objects mostly grow past what they were made for, in ways that the code behind their `{}` doesn't say.
