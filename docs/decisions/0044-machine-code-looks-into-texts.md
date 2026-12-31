<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0044: Machine code looks for one character in a text by itself

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0014](0014-a-seldom-call-keeps-the-registers.md) (the keeper, a function of a body's own), [0027](0027-texts-in-machine-code.md) (texts are compared where they lie), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (the picture), cig-script's 0048 (builtins without a frame)

## Context

An everyday program writes a page of 200 rows and escapes each text in it: `t.replace("&", "&amp;")`, and the same for `<`, `>` and `"`. That's 4,148 searches a page, and 3,503 of them find nothing. They took half of the program's cycles, 66 each where nothing was found: for the way to the runtime and back, for the kinds of three values, and for a search that is made for long texts. The texts have 7 to 17 characters.

Most searches in scripts are like these. In the ten everyday programs 12 of 16 are for one character that stands in the program, and in cig-orchestrator 190 of 606.

## The decision

### 1. One character is looked for by a function of the body's own

For `t.replace(c, with)`, `t.contains(c)` and `t.find(c)`, with a `c` in the program that takes one byte, the code calls the **finder** (`crates/cig-codegen/src/finder.rs`). It lies behind the body as the keeper does ([0014](0014-a-seldom-call-keeps-the-registers.md)), if the body calls it, and says how many bytes are in front of the first such character. In UTF-8 no longer character has a byte below 128 in it, so the byte is the character.

The runtime is asked for three things only: to put a text together where something in it is to be replaced, to count the characters in front of a place where some may take more than a byte, and to look through a long text.

**It's called, not written out.** A place where something is looked for takes some 25 bytes so, and 170 with the search in it. Counted by itself the call costs 2 cycles. The page above runs through more code than the processor's cache for decoded instructions holds, so it gains nothing from more of it.

**It's written for each machine by itself,** 16 bytes at a time (SSE2 and NEON, which every processor of the two has). The IR has nothing of that size. The same loop with 8 bytes, made from the IR, took 8.4 cycles for the page's texts where this one takes 4.6, and twice as long for each 16 bytes more.

**It reads the text's own block and nothing else.** The last 16 bytes end where the text does. In front of a text that is shorter lies its head, which has 16 bytes, and what is found there is moved out of the answer. So nothing depends on what lies behind a text, nor on how long the allocator's blocks are.

### 2. A long text is the runtime's

The runtime's search takes 32 bytes at a time and longer to begin. The finder looks through 384 bytes at the most, and gives any longer text back at once. Cycles of a search that finds nothing, in a loop:

| bytes in the text | `replace`, before | now | `contains`, before | now | `find`, before | now |
|---|---|---|---|---|---|---|
| 8 | 42 | 11 | 39 | 9 | 37 | 9 |
| 16 | 41 | 16 | 38 | 10 | 33 | 13 |
| 32 | 44 | 15 | 35 | 14 | 38 | 15 |
| 64 | 39 | 13 | 38 | 9 | 34 | 13 |
| 128 | 39 | 19 | 49 | 16 | 37 | 18 |
| 256 | 41 | 25 | 63 | 25 | 37 | 26 |
| 384 | 44 | 40 | 81 | 34 | 43 | 37 |
| 385 | 44 | 47 | 83 | 83 | 41 | 42 |
| 512 | 44 | 50 | 97 | 102 | 42 | 46 |
| 1024 | 64 | 63 | 210 | 214 | 61 | 65 |

So the bound lies where both cost the same. A text of one byte more takes 5 to 7 cycles more than one of 384, in `find` and in `replace`: the finder looks at its length and goes back. In `contains` it was 49, and cig-script's own `contains` was the reason: it went by the library's search, which makes a plan first. It looks the way `find` does now (cig-script's decision 0045), and takes 40 cycles for 385 bytes and 68 for 1,024, where it took 210.

### 3. A `replace` that finds nothing gives the text it was given

That's what the runtime does as well, so a script can't tell. The result mostly goes to the register that has the text. That register's place has it before anybody looks, and if nothing is found nothing happens to it: no holder is counted and nothing is written. Of one `replace` behind another each has a register of its own. The one before isn't read again, so its holder moves along.

Whoever was lent the text from that register holds it before the search, whether something is found or not. The two ways meet right behind it, and what is known there has to be true of both.

### 4. How a text begins and ends is compared where it lies

`t.starts_with(s)` with an `s` of up to 32 bytes looks at the length and then at those bytes, as `==` does ([0027](0027-texts-in-machine-code.md)). `t.ends_with(s)` with up to 8 bytes reads the last 8 of the text. Where the text is shorter those reach into its length, whose upper bytes are zero, or have all of it, 0 or 1. So an `s` with neither character in it needs no question about the length.

### 5. Only a text has these methods

A list has a `contains` and a `find`, too, so there the code takes a value for a text if that's what is expected of it. The other three are a text's alone. The body leaves if it's called on anything else, and the bytecode raises the error. Where the program puts a function of its own under one of these names in some map, the runtime looks, as before.

What is put in has to be a text for certain. If it's none, that's an error even where nothing is to be replaced.

### 6. A text in quotes may take the place of a number

`"${a + b}."` looks like `t = "${t}."` where the text goes to the register that the number was in, and the runtime makes such a `t` longer where it lies, for which it has to have the frame. Where that register is known to hold no text, the text is put together without one. Of the 590 texts in cig-orchestrator that is so for up to 23.

## What it gives

Two shipping builds of one commit, with and without it, in cycles:

- **Everyday scripts:** `template` takes 0.87, `words` 0.89 and `table` 0.96, in 0.79, 0.78 and 0.94 of the instructions. The seven others run the same instructions. The page of `template` without the program's start takes 0.84.
- **One operation in a loop** over 64 texts: `x.starts_with("1")` takes 1.6 nanoseconds where it took 10.3, and a `replace` that finds nothing 3.1 where it took 16.9 (the least of four runs, with cig-script's half).
- **A script that checks records** and says what's wrong with each takes 0.76.
- **The ports of Are We Fast Yet and 53 programs of three other sets** look for nothing in texts this way and take what they took.
- **Machine code** is 3.4% more in `template`, 0.9% in `table`, 2.4% in the script that checks records, and the same elsewhere.

**One thing got dearer by the finder alone:** a `replace` that finds something, 148 cycles where it was 127, since the runtime looks for the first place again. On that page it's one of six. With cig-script's half, which writes such a text once, it takes 103.

With that half and with texts that grow without a frame ([0027](0027-texts-in-machine-code.md)), `template` takes 0.83 of the cycles it took, `words` 0.89, `table` 0.93, and the page 0.81. Machine code is 1.2% more in `template` then.

## What was considered

- **To look for all four at once.** Of a chain of `replace` only the first one that finds something has to run, and mostly none does. One look with four comparisons would do for all. It's worth some 5% of the page more, and it needs a way over several instructions of the bytecode at once. Not built yet.
- **Cranelift for this one function.** Its registers are better than Flint's where a function has nothing but short blocks. But then a program's code would come from two back ends.
- **`split` and `count`.** They read the whole text whatever they find, and `split` makes a list. The way to the runtime is a smaller part of that.

## How it's held

- **The finder by itself:** every length from 0 to 70 and those about the longest, with the character nowhere, at each place and again behind that, beside the bytes that are most like it. Each text lies once where a page begins and once where one ends, with pages beside them that nobody may read, and its head has the byte that is looked for. On ARM under an emulator and on GitHub's machines.
- **Its instructions** are held to what GNU `as` makes of them, for both machines, as all of Flint's are.
- **The fenced heap** ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md)) puts a block at the end of its pages now, with a page behind it that is nobody's. A read behind the end of any block is a fault, not only one of a block that was freed.
- **`tests/corpus/walk/what-is-looked-for-in-a-text.cig`,** and random programs that look into texts (`DIFF_SOUGHT_RANDOM`): what comes back is written over the old text, kept beside it, made longer and looked into again.
- **Planted mistakes:** 33, one at a time: in the finder for both machines, in the way around it, in how a text begins and ends, and in who holds what comes back. The generator's tests see 32. Three of those nobody saw at first, and each has a test now: a map may have a function of its own under such a name, whoever was lent the text needs a holder, and a text that is shorter than what it should begin with isn't compared. The last one is in the heap with a fence. It leaves room behind a block, and that shows nothing by itself.
