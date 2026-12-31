<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0055: Who knows the answer goes past the question

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0027](0027-texts-in-machine-code.md) (a character of one byte is known by that), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (where ways meet, a body knows what all of them know), [0050](0050-a-question-that-only-chooses-is-no-jump.md) (a question that only chooses), [0052](0052-a-register-goes-where-it-saves-a-read.md) (which variables get a register in a loop)

## Context

Every script that reads a text by its characters has a function like this one, and Json of Are We Fast Yet spends 31% of its cycles in two of them:

```
pull is_blank(o) { snuff " " == o.c or "\t" == o.c or "\n" == o.c or "\r" == o.c }
while is_blank(o) { next(o) }
```

What machine code did there was right and asked nearly everything again.

- **The bytecode puts the answer into a register and asks for it behind the `or`.** Whoever has found the first question to be true comes to the second one's place, where the register is asked whether it's true, then to the place behind the function, and then to the loop's. Each time it has just been told.
- **So ways meet that have nothing in common.** The one that has looked at one character and the one that has looked at four come to the same question, and behind it nobody knows what only one of them had found out. The third question read the field again, and asked again whether it's a text, how long that is, and what byte it has: eleven instructions, where two would do.
- **The character itself was forgotten at once.** The picture had for each text whether it is one of the program's characters. That a text of which nobody knows anything was held against one, and which byte that took, had no place in it.

## The decision

### 1. A way goes on where its answer leads

([`body/walk/told.rs`](../../crates/cig-codegen/src/body/walk/told.rs))

Behind a branch each way has been told the answer, and the picture keeps it as long as a register has the value. When a way comes to a place where others come together, the body looks what stands there. If that's no more than a question, with up to four instructions in front of it that only put something into a register, a `not` among them, and the way knows the answer, then it goes on where the answer leads. What stands in front of the question is made for this way once more.

- **It takes the steps of all that itself,** the question among them. A script that runs out of steps on such a way stops at the same line. How many steps each place wants to be brought is worked out before the first way is written, those too on which the interpreter comes in. (First it was worked out behind them. A way in that went past a question with an answer of the program's own then brought none where one was due, and each turn of the loop counted a step too many. A round of random programs with budgets found it.) All ways to a place have to bring the same number, or the function has no such code.
- **A loop's head is never passed.** That's where a loop is entered from the interpreter, and where its steps are asked for.
- **Nor is what belongs to a call in place,** a question about a value's kind that a guess answers, or an instruction that somebody else has made already.

The others that come to the question lose nothing by it: they don't meet the one who has left.

### 2. Which character a value is, is looked up once

([`body/walk/compare.rs`](../../crates/cig-codegen/src/body/walk/compare.rs), `which_byte`)

When a value of which nobody knows that it's a character is held against one of the program's, the body works out one number: the text's byte if it's a text of one byte, and 256 if it's anything else, a longer text or no text at all. The picture keeps that number beside the value, and the next question compares two numbers.

### 3. A register is worth what each block saves by it

([`flint/loops.rs`](../../crates/cig-codegen/src/flint/loops.rs))

[0052](0052-a-register-goes-where-it-saves-a-read.md) gives registers in a loop to the variables that save most reads, and counted a read where a block reads the variable. But what one block has read the next one uses too, as long as nothing else wants the register it's in. With fewer places where ways meet, more blocks lived on what others had read, and the variables behind that looked as if hardly anybody wanted them. Queens took 0.93 of the instructions and 1.04 of the cycles: the list that each turn reads had gone to the frame. Now a block that uses what another one has read counts like one that reads.

### 4. One variable for what is one value on every way

([`body/walk/joins.rs`](../../crates/cig-codegen/src/body/walk/joins.rs))

A function in place that gives `bounced` leaves the same value in two registers, its own and the caller's. Where ways meet each register got a variable of its own, and every way wrote both. If two registers have the same value on each way, whichever that is, they have one variable from there on. Bounce took 1.08 of the instructions without this, since more ways than before arrive with answers of their own.

## How it is held

- **What is made** (`body/walk/told.rs`): of `and`, `or` and `not (… or …)` of two bools in a function in place, asked by an `if` or a `while`, each bool is asked once, and nothing else. Four questions about one field look up once which byte it is.
- `tests/corpus/walk/a-way-that-knows-the-answer.cig`: values of eighteen kinds held against characters, among them a text of none, of two, of one that takes two bytes, a number that is a character's; a field that is written between two looks; all eight answers of three questions, joined in nine ways; an `or` that gives a value and no bool; a way that raises behind a question it has passed.
- **Random programs** (`DIFF_TOLD_RANDOM`): conditions of up to five parts in one another, small functions that say yes or no, characters asked for several times in a row. An answer is kept in a variable now and then and asked again behind something that changes what it was about, and a part of a condition may raise or write what the next one reads. The suite stops each program after some of its steps, too, and in the middle of a loop.
- **An audited build** asks of each answer that the picture keeps whether it's still that, and of each value whose byte it knows whether that's the byte.
- **Planted mistakes:** eleven. Eight are seen by a script, a test or both: a question the other way round that leads where the plain one does, what one way was told or found out and all are said to know, a number or a longer text that passes for a character, what stands in front of a question and isn't looked at, a call in place that has a part in it, and the way that says no told yes. Of the other three one costs machine code and nothing else: if two registers have one variable though a way brings two values, that way leaves where it comes to the others, and the script counts fewer steps. Two can't be produced. A way that took no steps for what it makes itself would take them where it goes on ([`body/walk/roads.rs`](../../crates/cig-codegen/src/body/walk/roads.rs), `brings_steps`), and the steps of a place where ways meet were taken in front of it already. And the register of a variable that functions share never has a value that is known, since the variable's cell has it. Both checks stay, with that beside them.

## What it gives

Cycles and instructions beside the same compiler without it, over five layouts of the memory:

| | cycles | instructions |
|---|---:|---:|
| Queens | 0.92 | 0.92 |
| Json | 0.95 | 0.91 |
| tokens of a language | 0.99 | 0.99 |
| the 30 others | 0.98 to 1.01 | 0.992 to 1.008 |
| mean of the 33 | 0.994 | 0.994 |

What's below 0.99 of the 30 is `json-deep` and `deltablue` of `bench/compute`, whose 4 and 5 million cycles differ by up to a tenth from one layout to the next, with as many instructions as before. From a profile of earlier runs Json takes 0.95 of its cycles, Queens 0.94, tokens 0.99, Bounce 1.00 and List 1.02.

A build of cig-orchestrator takes 0.05% more instructions with the four parts than without.

One part after the other, over three layouts:

| | goes past the question | which character, once | registers by what blocks save | one variable for one value |
|---|---:|---:|---:|---:|
| Json | 0.99, 0.98 | 0.95, 0.91 | 0.95, 0.91 | 0.95, 0.91 |
| Queens | 1.05, 0.93 | 1.03, 0.93 | 0.92, 0.92 | 0.92, 0.92 |
| Bounce | 1.01, 1.07 | 1.02, 1.07 | 1.01, 1.08 | 1.00, 1.00 |
| tokens of a language | 1.00, 0.99 | 0.99, 0.99 | 0.99, 0.99 | 0.99, 0.99 |
| List | 0.98, 1.01 | 0.98, 1.01 | 1.00, 1.01 | 1.00, 1.01 |

The first two alone would have made Queens slower and Bounce longer. Both came from the places where ways meet, of which there are fewer now, and which had been doing something useful by the way: they wrote each value into its variable, from where a loop's registers were given out.

## What was considered

- **To take out the question in the bytecode.** `if a and b` could jump straight from `a` to where the `if` goes. The interpreter would gain as well. But a function in place, whose answer the caller asks, is only known to the body, and that's where most of it is.
- **To lay the block in front of a question twice whatever stands in it.** Then a way could pass a question behind a call. More than four instructions aren't in front of one in any of the programs measured.
- **An answer about a number,** `x > 3` asked twice. The picture has answers by the value that was asked for, and two comparisons are two values.

## What would undo it

Bytecode in which `and`, `or` and a function's yes or no lead straight on.
