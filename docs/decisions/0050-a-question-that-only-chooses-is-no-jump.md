<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0050: A question that only chooses is no jump

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0011](0011-our-own-back-end.md) (cig Flint, and its passes), [0041](0041-what-was-asked-of-an-item-is-known.md) (each way brings what it knows of its own item), [0048](0048-a-value-is-made-where-it-stays-and-a-turn-asks-at-its-end.md) (where a cycle goes)

## Context

A heap looks for the smaller of two children at each level:

```
if child + 1 < count and heap[child + 1].distance < heap[child].distance { child += 1 }
```

The second half is a coin toss. A processor doesn't wait for the answer: it goes on by a guess, and one that was wrong costs it some twenty cycles. A script that finds its ways through a graph makes 1.76 million wrong guesses in 146 million cycles, and half of them here. What the answer stands for is little: `child + 1` is worked out already, and so is what the walk knows of either item.

**How often that is so** was counted with the processor's own record of wrong guesses, by the address of the jump, over 43 programs: the ports of Are We Fast Yet, the everyday ones and `bench/compute`. In machine code three of them have such a question:

| program | wrong guesses at it, at twenty cycles each, as a share of all cycles |
|---|---:|
| a way through a graph (`heap[a].n < heap[b].n`) | 12.0% |
| the sieve of `bench/compute` (`for b in is { if b { count += 1 } }`) | 4.2% |
| `fannkuch` of `bench/compute` (`if x > 0 { … }`, of a number that the turn has just made) | 1.6% |

What else is guessed wrong there ends a loop, or stands in front of a way that does more than choose. Most of all wrong guesses are in the runtime.

## The decision

**What either way makes is made, and the answer chooses** ([`flint/chosen.rs`](../../crates/cig-codegen/src/flint/chosen.rs)). x86-64 has `cmov` for that and aarch64 `csel`. It's a pass from IR to IR in the back end, for both machines.

### 1. Which questions

A choice makes whoever comes behind it wait for both things that it was chosen from. Where a loop goes by what it chose in the turn before, each turn waits for the last one. In cycles for each of 20,000 numbers, too many for a processor to learn their order by heart, on a Lion Cove core (Core Ultra 7 255H):

| | | a jump | a choice |
|---|---|---:|---:|
| `if ys[i] < xs[i] { z = ys[i] }` | in any order | 13.6 | 3.5 |
| | one in five the other way | 9.0 | 3.3 |
| | one in twenty the other way | 5.3 | 3.8 |
| | always the same answer | 3.4 to 3.6 | 3.4 |
| `if ys[i] < xs[i] { n += 1 }` | in any order | 13.5 | 3.4 |
| | always the same answer | 3.6 to 3.8 | 3.6 |
| `if x > most { most = x }` | in any order, and rising | 1.9 to 2.4 | 5.3 to 5.8 |
| `if xs[i] > xs[at] { at = i }` | in any order, and rising | 2.8 to 3.3 | 9.9 to 10.5 |

So a question about two words of this turn is a choice, whatever the numbers are. What a loop remembers stays a jump: the largest one so far changes less and less often, and a jump that is guessed right costs next to nothing.

No record says how a question was answered: a profile has the kinds of both sides, and a program that is built without a run has no profile. So the rule goes by what is asked:

- **the order of two words that were read from memory in this turn,** items of lists or fields of records, or whether a byte that was is zero, which is what a `true` or `false` is. Whether two numbers are equal is mostly answered with no.
- **Neither of the two lies where the loop remembers.** `xs[at]` is read anew in each turn, but `at` changes only if the answer is yes. So the pass looks at what the place is made of, and what each of those variables gets on either way: if one of the ways leaves the place as it is, the question stays a jump. The heap's `child` is worked out of the last turn's, `2 * i + 1`, so its place is another one in each turn, whichever child was the smaller one.
- **Either way does nothing but write variables,** five at the most that somebody asks for, with what is there or what up to six steps make of it. It may not read memory: what it reads may be there only because of the answer.

### 2. What a way asks by itself

It's asked in front of the choice. `count += 1` takes a step from the budget, which may have none, and the sum may run over. If one of those is so, the old question is asked, which lies in a cold block with both of its ways, and all goes on as it did. So a step is counted where the answer is yes, and the interpreter goes on at the same place as before.

### 3. One comparison for all of them

Each choice has a comparison of its own in the IR, as every question has that is asked where it's answered. The emitters leave the second one out: the flags are still those of the first, since nothing between them does more than move a word.

### 4. The number is chosen, and not the sum

Mostly one way adds a number to a variable, or takes one away, and the other leaves it as it is, or hands the same number on: `if b { count += 1 }`, which also takes a step from the budget. Then the answer chooses what is added, that number or none, and there's one sum for both ways. Where the number is one, the answer itself is the number.

A variable that goes round in a loop makes the next turn wait for this one's sum and for the choice behind it. Every loop has such a variable: the steps that are left. The last loop of the sieve, `for b in is { if b { count += 1 } }`, written by hand, in cycles a turn on the core above:

| | |
|---|---:|
| the sums are chosen | 3.8 |
| the number is chosen for the steps | 3.1 |
| and for the count as well | 2.9 |

Where the number isn't one it takes an instruction more than a choice between two sums.

## What it gives

Beside the same compiler without it, on the fast core, over five layouts of the stack and the heap:

| program | instructions | cycles |
|---|---:|---:|
| a way through a graph | 1.04 | 0.87 |
| the sieve of `bench/compute` | 1.08 | 0.92 |

The other 41 programs have no such question, or run it too seldom to show: 1.00.

## What was considered

- **To write it as a sum,** `child -= (a - b) >> 63`, as one can in the script. The script with that line takes 0.92 of its cycles with 14% more instructions. The walk would have to know that nothing else hangs on the answer.
- **To take the step in front of the question** and give it back where the answer is no, as the walk does for two ways that both do something. That is as long as the choice, and only for steps.
- **Every question that only chooses.** `richards` of `bench/compute` looks for the task that goes first, `if task.priority > best.priority { best = task }`, and took 1.12 of its cycles with that one as a choice.
- **Two lists that are merged,** `if xs[i] < ys[j] { …; i += 1 } else { …; j += 1 }`, are a toss as well. But one of the two words is the same in the next turn, so it stays a jump by the second rule. Nothing at hand has it.
- **Floats.** x86-64 has no choice between two of those in one instruction. A question about two floats may be a choice, but one that chooses a float stays a jump.

## How it's held

- **By hand** (`ir/held.rs`): forty-six loops that ask about two words. A test holds which of them choose, and in fifteen of them how many choices are left where sums need none: those that ask for the order of two words, ints or floats, or for a byte that is zero, whose ways write one variable, several, two that change places, or one that a way of its own has just written; that take a step, or a sum that may run over; and two such questions one behind the other. And which don't: whether two are equal; an order with a constant, with what the turns before left, or of a word that was read before the loop; a place that one of the ways leaves as it is, also where two of them take turns; a way that reads, writes to memory, leaves, or does too much; a float that would be chosen.
- **The random functions** ask such questions, one step in twenty: about two words or a byte, with an index that goes on, and either way writes up to three variables, asks something itself, or does whatever else there is. Now and then one of the two does nothing, whichever answer leads to it. A test holds that at least 15 of them choose in 400 functions. Three tests held 40,000 functions to what the IR's interpreter says, and four hold three million before this ships.
- **Two such questions in one loop** crashed the pass, and only a random function had them: the second one looked for the steps of a value that the first had made.
- **Four mistakes in choosing a number,** none of which a program had shown:
  - A sum of an int and a constant may be one of 32 bits, and what it was made into adds 64. One in some 50,000 random functions had that, and 400 in the test didn't. The case by hand adds to a variable of 32 bits that has all of them set.
  - `a + b`, which both `a` and `b` get, was taken for a sum to each of the two. Changed for `a`, it gave `b` the value of `a` where the answer was no. Nobody ran into it: it was seen in the code. The case gives both of them the sum of both.
  - The pass did nothing for the loop that it was made for, while every test passed. The bytecode's compiler reads a variable where the turn begins, and not behind the question. And where the two ways meet the count has a variable of another name, so the way that leaves it alone writes it as well. The cases read it at any of these places now, and the test counts the choices that are left.
  - Where the question reads an item by its index and the number is read again behind the choice, that took a register more than x86-64 has beside the ones of a loop's variables. Such a function was made the older way, as one that the walk has no form for. Two in 700,000 random functions said so, and the first loop by hand that was written for it. A value that has just been copied gives its register away now where the instruction has all the others. And nobody had heard of it: a function that the back end gives up says so in its line of a report now, and in the test suite it's an error, as it was where the generator itself refuses one.
- **Planted mistakes:** twenty-five, and a test sees each. The two values change places; a variable that one way leaves alone gets what the other one writes, or keeps what it had; what a way has written itself is read as it was before; the seldom answer to a way's own question goes on like the other one; the old question is asked the other way round; a way may read, or write to memory; whether two are equal is a choice as well, or a word of a turn before, or a place that stays; a variable goes round without being worked out and counts for one that moves; the flags are taken to hold after something else has set them, for another question, or in a block that others come to; a circle that is entered in two places is forgotten. And of a number that is chosen: it goes by the wrong answer, or it was chosen for the other one; any constant counts for a one; what has been written since a variable was read is overlooked, or another way that leads there is; the two ways are taken to have read one variable; a sum that both ways get counts for each of the two; a sum of 32 bits adds 64.
- **Random programs over tables** (`tests/differential/grids.rs`) have such questions as well, about items of two rows and about lists of true and false. One in three of them has a choice.
- `tests/corpus/walk/a-question-that-only-chooses.cig`: heaps, sums, counts and pairs by script, with sums that run over on either way, numbers beside fractions, texts and nothing, what a loop remembers, two lists that are merged, and budgets that end in the middle.

## What would undo it

A record of how each question was answered. Then those that are guessed well stay jumps whatever they ask, and others may choose.
