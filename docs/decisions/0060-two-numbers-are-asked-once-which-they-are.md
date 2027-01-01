<!-- SPDX-FileCopyrightText: 2027 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0060: Two numbers are asked once which they are

**Status:** accepted and built, 2027-01-01 (otmof-ops/cig-script#388)

- Related: [0011](0011-cig-flint.md) (what the back end knows of its registers), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (where ways meet, a body knows what all of them know), [0042](0042-a-number-is-taken-for-a-float.md) (a loop over numbers of both kinds), [0055](0055-who-knows-the-answer-goes-past-the-question.md) (a way goes on where its answer leads)

## Context

CD of Are We Fast Yet keeps what it has in trees, and spends a fifth of its instructions in the function that says which of two keys comes first:

```
pull compare_numbers(a, b) {
  if a == b { snuff 0 }
  if a < b { snuff -1 }
  if a > b { snuff 1 }
  …
}
pull compare_to(self, other) {
  stick result = compare_numbers(self.x, other.x)
  if result != 0 { snuff result }
  snuff compare_numbers(self.y, other.y)
}
```

Nothing in the program says what `a` and `b` are. They are floats there, and machine code took 178 instructions a call for two such comparisons.

- **Each comparison began anew.** `a == b` found out that both are floats. Its ways came together behind that, those of two texts, two nulls and an int beside a float among them, and nobody knew any more what only one of them had been told. `a < b` and `a > b` asked for both kinds again. They took two floats for the general case of two numbers, too: a piece of code that makes a float of whatever number it gets.
- **Behind `a == b` no register was known.** One of its seldom ways holds two texts against each other in a loop. Where that one came back, nothing was known of the registers on any way, so each value that somebody needed further down was written home where it was made, and read from there in every block.
- **The result was asked for though each way had just made it.** `result != 0` was a question to a variable that the ways had written 0, 1 or -1 to.

By hand, in cycles a call of `compare_to`: 23.2 as it was, 17.4 without the questions, 15.5 with the values in registers, and 8.7 with both.

## The decision

### 1. Two ints and two floats go ways of their own

([`body/walk/kinds.rs`](../../crates/cig-codegen/src/body/walk/kinds.rs))

A comparison that jumps, of two values of which at least one may be either kind of number, asks whether both are of one kind, and then which. Two ints are compared as ints and two floats as floats, and each goes on from there knowing what both are. Everything else, an int beside a float, two texts or two nulls, goes the way that all went before. Where both are expected to be numbers that one is taken to be seldom.

Where the two are put in order and one of them is a number that's known, as the limit in `if x > 100`, the other one has a way for an int and one for a float, and an int beside a float is compared as a float there. What is neither is an error, and lies aside. Before, a float out of a JSON text went the long way past such an int, in each turn of a loop.

### 2. The next comparison has a version for those who know

Where a way comes to a place that is hardly more than another comparison of two such values, those who know both kinds don't come together with the others. The place is made once for two ints, once for two floats, and once for whoever still has to ask. There may be up to four instructions in front of it that only give a value another name or load a constant. There are three versions at most however many comparisons follow one another, since each way comes to the version of its kinds.

- The bytecode puts a jump between two such comparisons, to go round what the first one leads to. A way that knows what the next one asks makes that jump for itself. Otherwise all would come together there and forget what only one of them knows. (If every way did so, `words` of `bench/compute` would have another 1 KB of code: each then does by itself what has to be done where ways meet.)
- A loop's head has none of this: that's where a loop is entered from the interpreter, and a loop's own version by kind is [0042](0042-a-number-is-taken-for-a-float.md)'s.
- Nor has the code aside, which takes whatever comes.
- A variable that functions share has its value in a cell, and nobody knows anything of it.

### 3. A value stays one value where only some have asked what it is

([`body/walk/joins.rs`](../../crates/cig-codegen/src/body/walk/joins.rs))

Who asks a value for its kind has another name for it from there on. Where he met somebody who hadn't asked, the register got two new variables, and both ways wrote them. Now the picture looks what the value was before anybody asked: if that's the same on every way, it is that value, and nobody writes anything. If all of them were told the same, they still know it.

### 4. Who brings the number goes past the comparison with it

([`body/walk/told.rs`](../../crates/cig-codegen/src/body/walk/told.rs))

[0055](0055-who-knows-the-answer-goes-past-the-question.md) leads a way past a question whether something is true. It does so now past a comparison of two ints too, if the way has the constant for each. A function in place that gives -1, 0 or 1 is asked for that behind its call, and each way out of it knows which it gave.

### 5. What lies at home is taken along in its register as well

([`flint/known.rs`](../../crates/cig-codegen/src/flint/known.rs))

Where a block's registers are known, it took over the values that have no home. One that does have one was read from it again in each block, though it still lay in a register from the block before. Now all of them are taken along, as long as nothing else wants the register. To let go of such a one costs nothing, since it's at home.

### 6. A variable that stays what it was isn't written

([`flint/fold.rs`](../../crates/cig-codegen/src/flint/fold.rs))

`if x > m { m = x }` is how everybody looks for the largest, and on most turns `m` stays. Two floats that lie in words go to float registers to be compared. Behind the loop's question `m` had to lie in words again, so on the way where it stays its bits went back there, and the next turn took them from there once more. That's two moves and no work, but each turn waited for the last one's: with sections 1 to 5 alone such a loop took two thirds of the instructions and up to twice the cycles.

A variable is given the word now that a float was taken from, and not the float's bits. Where it stays that's the word that it has, and nobody writes it. Its kind is a constant there, for which nobody waits.

## How it is held

- **What is made** (`body/walk/kinds.rs`): somebody who brings two ints is asked two questions about kinds from the function's beginning to its end, and who brings two floats three, whichever comparisons follow one another, with a jump between them or under another name. `body/walk/told.rs`: nobody compares the number that a function in place gave.
- `tests/corpus/walk/two-numbers-are-asked-once.cig`: twenty values of all kinds against each other, by six comparisons; numbers of which one is no double; something that is in no order; sides that change between two questions, on one way or on both, change places, or are shared by two functions; a loop that is left in the middle by what a question said; a sort by a function that gives -1, 0 or 1.
- `tests/corpus/walk/what-stays-is-not-written.cig`: loops that keep the largest, the smallest, the last over a limit or the two largest, that leave in the middle, or that hold each number between two others. They go over ints, floats and both mixed, two zeros, something that is in no order, numbers of which one is no double, and texts.
- **Random programs** (`DIFF_ORDERED_RANDOM`): chains of comparisons of the same two, in one another and behind one another, with `and`, `or` and `not`. Between them a side becomes another value or one of another kind. What the small functions give is compared again behind the call. And loops keep one of many, each of which is held against the one so far.
- **What such a loop keeps is held by its bits** (`tests/runs/largest.rs`, on whichever machine the tests run): all rows of up to three numbers, by four loops, from each of them. Of two zeros it keeps the one that it has. Where one of two is no number, machine code leaves at that question, and the variable is what it was, with all its bits. And an int is the same to it as the float beside it.
- **No float goes back into a word in such a loop** (`body/walk/kinds.rs`, for both machines), and `flint/fold.rs` has what is left alone beside what is written: another one's bits, the same with another sign, and another kind.
- **`bench/small`** has a program for each of these loops, so that a change which makes one slower shows.
- **An audited build** holds what the picture says of each register to what is there, a kind among it.
- **Planted mistakes:** eighteen, each built into the compiler and run. The script shows ten: two values that are of one kind by their first alone, what one way has found out and the next one is said to know, a float's bits taken for an int, a comparison of two known numbers that is told the other way round, takes a neighbor for the same or has another number, a jump that a way makes for itself without the step in front of it, one way's kind for all that meet, and a register that a way doesn't bring though a block takes it along. The last one is in ARM's code as well, where a test of the generator's shows it. Five can only cost machine code: whoever passes for somebody who knows brings a picture that says what it knows, and is asked. One is caught where it happens: a way that brings another value than the one that stays is asked for it and leaves. And one can't be made to happen: the register of a variable that functions share never has a number that is known, as in [0055](0055-who-knows-the-answer-goes-past-the-question.md).
- **Random functions of the back end's IR,** for section 5: 2,000,000 on x86-64 and 500,000 for aarch64 under an emulator. Each does what the IR's interpreter does.

## What it gives

Cycles and instructions beside the same compiler without it, quick builds on x86-64. The sorts are medians of 7 runs in each of five layouts of the code, and the others the least of 5 runs:

| | cycles | instructions | machine code |
|---|---:|---:|---:|
| sorting 3,000 ints by a function that gives -1, 0 or 1 | 0.93 | 0.93 | 1.04 |
| 3,000 floats | 0.88 | 0.87 | 1.04 |
| 3,000 of both mixed | 0.96 | 0.94 | 1.04 |
| CD | 0.94 | 0.97 | 1.01 |
| Towers | 0.99 | 0.99 | 1.00 |
| the ten other ports of Are We Fast Yet | 0.99 to 1.00 | 1.00 | 0.96 to 1.00 |

Loops over 1,000 numbers out of a JSON text (`bench/small`), beside the same compiler without any of this. In each pair of columns the first one is without section 6 and without a way for a number beside one that is known, and the second one with both:

| | no runs before: cycles | | instructions | `cig run` after a warm-up: cycles | |
|---|---:|---:|---:|---:|---:|
| the largest of floats | 1.70 | 0.56 | 0.63 | 1.00 | 1.01 |
| the same, from an int 0 on | 1.73 | 0.56 | 0.64 | 1.79 | 0.59 |
| the two largest | 0.91 | 0.48 | 0.43 | 1.00 | 1.00 |
| the smallest | 0.70 | 0.70 | 0.70 | 1.00 | 1.00 |
| the last over a limit | 0.79 | 0.69 | 0.74 | 1.00 | 0.96 |
| each kept between two others | 0.52 | 0.48 | 0.44 | 1.00 | 1.00 |
| how many lie over an int | 1.02 | 0.47 | 0.79 | 1.00 | 1.00 |
| the largest of ints | 0.90 | 0.90 | 1.05 | 1.00 | 1.00 |
| a running mean that begins anew | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 |

`words` of `bench/compute` takes 0.91 of its cycles in all five layouts, with as many instructions, loads, stores and misses as before. So its loops lie better inside of their function, which the layouts don't move, and that's no gain of this. It has two such comparisons in one `if`, and 1.3 times as much machine code.

cig-orchestrator has 0.6% more machine code and takes as long to compile. The ten everyday programs of the field have 0.1% more.

## What was weighed and dropped

- **Each value that is used behind such a place is a variable.** Then it's written home only on the ways where somebody reads it there, and a cold way that comes back from under unknown registers can bring it to where the warm one has it. Built and measured: of 24 programs 506 of the 618 uses it is about are CD's. Beside the questions it gave CD 0.979 of the cycles, where section 5 gives 0.975 by one line, and a build of cig-orchestrator took 29% longer, since the back end looked through each function twice.
- **A version for each kind wherever kinds are asked**, in sums as well. Nearly all programs know after one question what they have, and a sum's result says what it is. `compute/words`, with one comparison in a sort, has a quarter more code by section 2 alone.
