<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0053: What stays the same in a loop is read once

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (the picture, and what a loop's head knows), [0032](0032-a-map-has-the-shape-of-the-literal-that-made-it.md) (the literal that made a map), [0049](0049-a-loop-stops-where-its-shortest-list-does.md) (a loop stops where its shortest list does), [0052](0052-a-register-goes-where-it-saves-a-read.md) (a loop over lists waits for its reads)

## Context

A loop over lists waits for its reads ([0052](0052-a-register-goes-where-it-saves-a-read.md)). So 27 programs were run instruction by instruction, 300,000 of each, and for every read it was written down whether it went to the place of the last time and found the same word there. Of a thousand instructions 130 read, and 45 of those found what they had found before, at least four times in five.

| what found the same, of 1,000 instructions | mean | most |
|---|---:|---|
| words of the frame | 12 | `sieve` of `bench/compute` 59, a way through a graph 56 |
| a list's head: where its items lie, and how many there are | 11 | `sieve` 117, Queens 70, Permute 27, NBody 16 |
| a record's field, its kind, and the record's shape | 15 | Queens 101, Permute 74, Towers 72, NBody 19 |

The words of the frame are 0052's. Of the others, 5 are fields and 9 are lists' heads in innermost loops that call nobody in most of their turns, and there a loop's head can know them.

The loop of Queens is the plainest. `free_rows`, `free_maxs` and `free_mins` are three lists in fields of one record, and each turn asked for the record's shape, the field's kind, the list, its length and its items' place. Written by hand, with what no turn changes read once in front:

| the loop | cycles a turn | of the whole program |
|---|---:|---:|
| as it is | 4.58 | 6.15 |
| the first list, the one that every turn reads, in the frame | 4.05 | 5.55 |
| and its length asked with the loop's limit | 3.97 | 5.45 |
| all three lists in the frame | 4.07 | 5.69 |
| all three in registers, and the first length asked with the limit | 3.83 | 5.36 |

**One list gives nearly all of it.** The other two are read only behind the first one's answer, in fewer turns than it costs to read them anew behind each row that is found.

`sieve` has the largest count and gains nothing: its loop pushes, so it changes the length itself.

## The decision

([`body/walk/joins.rs`](../../crates/cig-codegen/src/body/walk/joins.rs))

### 1. A field that every turn reads is read in front of the loop

The loop's head asks for the record's shape and for the field's kind, and has the value, if

- the loop reads it **before it can go two ways**, so that a loop of one turn reads nothing that it wouldn't have,
- the record lies in one register all through the loop, also if a function that is called in place has it as a copy,
- it's known which literal made it,
- and the loop writes no field of that name.

If the field holds a list, the head knows where its items lie and how many there are, and the list has its say in where the loop stops ([0049](0049-a-loop-stops-where-its-shortest-list-does.md)). A field that is null at times counts as a list where a turn looks into it: null is an error in the first turn then. If the field isn't what was expected the body leaves in front of the first turn, before it did anything.

### 2. A call that only some turns make costs those turns

A loop whose every turn runs somebody keeps nothing: each turn would read all of it anew. Where only some do, the head knows what every turn looks into. The ways of a turn come together somewhere, and from there to the end nobody runs. **The way that ran somebody asks anew right there, and the others bring what they have.** So a turn that ran nobody asks for nothing. Behind an error that was caught the variables are whatever lies in their places. If the ways meet there and nobody says any more that one of them has a list, the end of that turn asks for none.

### 3. The least says of which lengths it is

Where a loop stops is the least of its limit and of some lengths. At the end of a turn it holds if the lengths are the very ones that it was made of, and not if the lists merely are the same ones. A turn that made a list shorter works it out anew.

## What it gives

On the fast core, beside the same compiler without it, over five layouts of the stack and the heap for the compiled programs and three for those that `cig run` has made from what earlier runs met:

| program | compiled: cycles | instructions | from a profile: cycles | instructions |
|---|---:|---:|---:|---:|
| NBody | 0.86 | 0.86 | 0.90 | 0.93 |
| Queens | 0.91 | 0.93 | 0.91 | 0.93 |
| a way through a graph | 0.96 | 1.00 | 1.00 | 1.00 |
| Json | 0.99 | 0.98 | 1.00 | 0.98 |
| Sieve | 1.01 | 0.96 | 1.01 | 0.97 |
| `fannkuch` of `bench/compute` | 1.02 | 1.01 | 1.01 | 1.00 |
| mean of 31 compiled ones, and of 25 from a profile | 0.993 | 0.991 | 0.993 | |

The others are within a hundredth of 1.00, or go up and down by more than that from one layout to the next.

NBody has 0.66 of its machine code: its inner loop reads the place and the mass of the outer body, four fields that it doesn't write, and each read had ways of its own for a field that isn't what was expected. Forty-two programs with cig-orchestrator's script have 0.997 together, and a build takes as long as before.

## What was considered

- **To keep what a turn asks anew in the variables that the loop's head has.** Then the end of the turn moves nothing. It was built that way first, and made wrong code: a turn that ran `xs.remove(0)` wrote the new length into the head's variable, the end of the loop found the length "as the head has it", and kept the least that was made of the old one. The turns behind it read past the list's end. What a turn asks anew has variables of its own now, and the ones that never hold two things at a time share a register anyway.
- **Fields that only some turns come to**, like `last.distance` in the way down a heap. By hand that was 0.1 to 0.4 of some 20 cycles a turn. And a loop that never comes there would ask for a field that may not even exist.
- **To keep them over a call that every turn makes.** Of 1,000 instructions of Permute 74 read a field that was what it had been, and 72 of Towers, nearly all of them in functions that call each other. Whoever calls doesn't know what the other one leaves alone. It would have to be told, function by function.

## How it's held

- **By hand** (`runs/stays.rs`): a list in a field that is longer than the loop goes, as long, shorter and empty; a field that holds nothing, a number or a text, and a record of another literal, each found in front of the first turn with no step taken; a loop that writes the field reads it in every turn. In `runs/limits.rs` and there, a list that the runtime makes shorter in the second turn stops the loop where it ends by then, and the turn behind reads nothing.
- `tests/corpus/walk/a-field-that-stays.cig`: numbers, texts, null and lists in fields that every turn reads, and all that may change them: the loop, under this name or another one, a function called now and then, one that is written in its place, one that nobody knows before it's called, and one that calls itself. `a-list-that-gets-shorter.cig`: a list in a register, in a field and in a table, which one turn makes shorter by `remove` or `pop`, by a function that is given it, by an inner loop, or by putting a slice in its place, and what is read or written at the same index behind that. `a-turn-ends-behind-a-catch.cig`: a loop that reads a list in every turn, and catches an error in each. A build that audits says if a body is refused there.
- **Random programs** (`DIFF_GRIDS_RANDOM`): records that hold a row, a table, numbers and a text, one of them under two names now and then. Loops read a field in every turn, and one turn writes one, or makes the row shorter or longer. The same with rows in registers. In 53 of 60 programs this decision changes the machine code.
- **The families that were there found nothing.** 960 programs of ten families ran right on the form with the wrong code. They had loops that read a list by their index, and lists that got shorter by `pop`, which machine code does itself and forgets the list for. None had the runtime make a list shorter in a loop that reads it. With that drawn, 4 of 180 programs differ on that form. It was found by reading the code over, and not by a run.
- **Planted mistakes:** six, and a test or a script sees each. The least in hand is taken for that of any lengths, everywhere or only where a turn ends. Behind the end of a turn its index is still inside of the lists. Nobody asks of what kind the field is that a head knows. Where a turn says a field anew it keeps the place of the old list's items, or how many there were.

## What would undo it

A runtime that keeps a record's fields elsewhere than in its block.
