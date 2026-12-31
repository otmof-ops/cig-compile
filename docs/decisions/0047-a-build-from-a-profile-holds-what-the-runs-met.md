<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0047: A build from a profile holds what the runs met, and the rest is the bytecode's

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0010](0010-guesses-in-the-generator.md) (guesses, and what the marks of a profile take from a build), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (the second versions of blocks), [0042](0042-a-number-is-taken-for-a-float.md) (numbers taken for floats); `otmof-ops/cig-script`'s decisions 0004 (profiles) and 0015 (native code comes while the script runs)

## Context

A first run waits for its machine code. What the compiler makes in that time has to be worth it, and most of it never ran: of the machine code of ten everyday programs, built from their own profiles, a whole run executes 3 to 16%. One step in six of the walk through a function was for the second version of a block, "for whatever comes" ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md), section 5), and the ways out of those come on top.

Second versions are for programs of which nobody has seen a run. A profile says what came.

## The decision

### 1. A body takes a site at its word where every run met one kind of thing

Where such a way would go aside, the body leaves instead, as at any guess that failed, and the bytecode goes on. Such a body is **lean**. A site counts if a recording came to it and:

| the instruction | what the runs met there |
|---|---|
| arithmetic, a comparison, an index | one kind on each side |
| a method | one kind of receiver |
| a field that is read or written | maps of one shape, and it has that field |

A write that adds the field to its map does so in every turn. So does a read of a field that isn't there. Both go on aside as ever.

It leaves such a site for more than another kind. An index that counts from the end of the list, and an int so large that its quotient takes another road, had their ways aside at the same places.

**One sighting is enough.** In the first runs of 359 programs (the benchmarks, the walk's scripts and random programs, these two in loops) lean builds took 36,045 sites at their word:

| a recording had seen it | sites | left 64 times or more | share |
|---|---:|---:|---:|
| once | 627 | 2 | 0.3% |
| twice | 415 | 1 | 0.2% |
| 3 to 8 times | 2,421 | 4 | 0.2% |
| 9 to 64 times | 16,757 | 37 | 0.2% |
| more often | 15,825 | 49 | 0.3% |

So a site that was seen once is as good as one that was seen a hundred times. They lose because something comes that no run had met until then, and not because nobody had looked long enough: what seldom runs seldom loses. In the 34 of them that are benchmarks four sites of 3,437 left, all of them seen 80 times or more.

With no profile, and with the types that a CigarScript program declares, every body has both ways, as before.

### 2. Where it was wrong, the next build takes whatever comes

The marks of a profile say what machine code lost ([0010](0010-guesses-in-the-generator.md), section 5). **A guess that left says where** (`left`: 64 times or more in one run). The next build has a second version for that instruction, and for the one in front of it, which may have left behind itself. The rest of the function stays lean. Some leaves of a run are no guess at all, as at a `throw` that a `try` catches, and say nothing of the other instructions.

**A way in that was closed, or a build that lost, ends it for the function.** Then so much was lost in so few steps that nobody should look for one instruction after the other.

A call in place goes by the records and the marks of the function that it is of.

This makes two more steps on the way from a function with every guess to one with none:

| the function has | its next build |
|---|---|
| no mark | is lean |
| a `left` | is lean, but not there |
| a `closed`, or `lost` is 1 | has second versions everywhere, no guess in a closed point's region, and what the program's text says is in doubt (section 3) |
| `lost` is 2 | has no guess at all, and a closed point's region is the interpreter's |
| `lost` is 3 | isn't made |

So no site is lost at twice, and a profile only gets more marks. A site that goes to and fro between two kinds rests with the second build.

A closed point's region went to the interpreter at once if there was no guess in it to drop. Now it's compiled once more: the body that lost may have been lean there, or have believed the program's text (section 3), and the records say neither. A region that loses for another reason has one losing build more.

### 3. What left at an instruction is no guess there any more

The record of an operation is a guess in every body, lean or not: a product of two floats asks each operand whether it is one, and leaves if not. The next build held no register on a guess across that instruction, and made the same guess at the instruction itself. So a program that multiplies two tables, in which one number of a thousand is an int, left its machine code 60,000 times a run in every build. A `left` takes the record of its own instruction now. That loop takes numbers for floats then, as it does with no profile ([0042](0042-a-number-is-taken-for-a-float.md)). From its second build on the program leaves nowhere, and takes 0.80 of the cycles.

**It takes the records of whoever reads the same value too,** and of what is worked out of it (`guess::in_doubt`). `a * 2 + a * 3` met ints until a float came. The first product left. Without this the next build would leave at the second one, and the one after that at the sum: a run and a build for each. A value is told by its way through the registers. Two reads of a field of one name are taken to be alike, and so are two items of one list. Where a value was fetched, from a list, a field or a call, it may have been that one's kind that left. So the product of two items is in doubt with the first of them, and not a build later with the second.

**It takes away what the program's text says, too** (since 2026-12-31). Not every guess comes from a record. `reach.rs` reads in the text which kinds of value lie where, and where that is one kind a body asks for it and leaves with any other. It can't see everything: a value goes under a name that the script works out (`m[k] = "x"`, and `k` is `n`), and the text still says that `m.n` is an int. The body left there. The mark took away a record that wasn't what the body had gone by, the next build read the same text, and after the second one the function had lost for good. Now the text is read with the marks at hand (`marks::Left`, `Reach::of`). What the instruction at a mark reads and gives gets the kinds that the runs have met there by then, and so does all that comes of either, wherever it goes: to another function, into a field, out of a list. Where no record says what came, it may be anything. A function is given up after two builds that lost. So one mark has to be enough for all that follows from it.

The records are asked since the text may have been right all along. The everyday program that multiplies two tables has a mark where it reads a number out of a row: the runs had met floats, and an int came. That was the record's word. The text had said "a number". And which list is read there stays as the text says, since it wasn't in doubt: with any list of the program in the row's place its items could be of any kind. With either of the two left out each product asks what its factors are, and the settled program takes 1.77 times the instructions.

A map whose field was asked at a mark may be any map of the program from there on, wherever it goes. The body may have left since it came from somewhere else than one literal, and would leave at the next field again. What its fields hold is what anybody puts under their names.

**What these rules are worth shows where a guess of the text's fails now and then,** too seldom to lose the way in. The loop stays machine code, and pays for a way out and one back each time, in every run of the script. With one such turn in forty, a script's fifth run takes so many of its instructions if one rule is left out (quick builds):

| left out | the program | instructions |
|---|---|---:|
| what an instruction gives at a mark gets what the runs met | a field where a text goes under a name that is worked out | 1.56 |
| the same | such a field, read by a function that gives it back | 2.61 |
| the same for what a loop takes from a list | such an item | 1.49 |
| a head where a way has left takes no field that each way knows by itself | a map of another literal, where two ways come together | 1.58 |

`tests/corpus/walk/what-comes-now-and-then.cig` has each of them, in one turn of eight, and once more inside of a function that goes in place of its call. Its row in `tests/runs.tsv` is 1.1 to 2.8% lower without any one of the rules, and a row may lose 1%. Two more that we had beside them changed no instruction in any program that we could write for them, and are gone: what the runs met where a marked block begins, and what the walk takes a marked instruction's operands for.

The script's last function is about a leave that no guess is behind: the length of a map, in one turn of eight, asked by a small function that is in place. A body says there that it has left, so that the next build has code for it, but only where there is a next build. That's true of a build as a whole. A function with others in it had it from their records, and when we left that out no test of ours saw it. The function around left in every run then, and never said so. Now its records begin with it (`Records::none`), and without it this script loses its row.

**In a function that lost a way in, the text says nothing by itself.** Where a loop is entered it asks for the kinds of all its registers at once. Which of them was wrong the mark doesn't say, and no record does if the loop only hands that one on, as a sum that is given back behind it. So the next build believed the text again, and after the second one that lost the function had no machine code any more. Now, from the first loss on, everything in such a function may be of the kinds that the text says and of those that the runs have met where it's read next, and of any kind where no record says (`Reach::doubts`). Both count, since either may have missed one. With the records alone a build was narrower than the one before it wherever the text had said "a number" and the runs had met ints so far.

To see that, the text was made to lie: at one place in four (what an instruction gives, a parameter, a loop's item, what a register has where a block begins) it said another kind, and the same in each build. Of 79 loops that do one thing each, and that an honest text brings to rest in machine code, so many got there in a script's own runs:

| the text lies in | one way | another | a third |
|---|---:|---:|---:|
| before | 12 | 73 | 67 |
| with the text in doubt | 79 | 79 | 79 |

Nearly all are there by the third run. `tests/steps.rs` holds the loops to it with a liar of its own.

An honest text loses little by the rule, five runs of each program in a home of its own:

| | programs | the same code in every run | steps in machine code at rest | builds |
|---|---:|---:|---:|---:|
| the everyday programs | 10 | 10 | 15,668,761, the same | 11, and 11 before |
| the scripts of `tests/corpus/walk` | 117 | 113 | 6,228,598, and 6,228,378 before | 124, and 122 before |
| random programs, called 200 times, that have marks | 93 | 63 | 35,306,037, the same | 172, and 172 before |

The 34 with other code had lost a way in. Together they have 3.2% more of it, one of them 17%, the next 10%. The six that we counted take 0.7% more instructions.

**How often a function is built.** Three builds of it can lose, and then it gets no body (`LOST_MOST`). A build that loses nothing and only brings a new mark or a wider record has another one behind it. Both are as they were. What the rule can cost is one build: a loop in which nothing was recorded went to the interpreter with its first loss, and goes there with the second now. In the table that's two builds more.

**A loop that was left at its head** doesn't want there any more what a turn may fail to find again, which is where the fields of a map lie.

**Some ways out hung on no guess at all.** No record and no text said the thing, so no mark could take it away, and the next build left in the same turn. Each cost a function its machine code from the script's second run on, and what it printed was right:

| the body left for | where it comes in every turn | now |
|---|---|---|
| a field that the function reads and writes, of a map whose place for it nobody knew: it had got a key by `m[k] = v` and has no shape any more | a trie whose nodes count, a cache that knows its size, a dictionary with a total | where the text says that such a map may come (`Reach::may_have_no_place`), and with a mark: aside, where the runtime writes the field |
| `x.len()` of a map, where nobody knew what `x` is | a function that takes whatever has a length | with a mark: aside, where the runtime does it |
| `if m`, of a map whose block doesn't say how many keys it has | a dictionary of more than 32 keys, a map that has lost its last one | with a mark: the runtime counts them |
| a literal's first map that got no shape, since there are too many | a program that has made 65,536 shapes, or one with more than a thousand literals that each begin with a name of their own | with a mark: the runtime makes that literal's maps |
| a field of a map that was read as data and that nobody had asked for its shape | records that are read from JSON one by one | the runtime gives it its shape there and then (`otmof-ops/cig-script`'s decision 0031, section 2) |

Code for these is made where somebody has said that it's needed, and not everywhere. Most places never meet such a thing. The first form went aside behind every read of a field that's written, and Havlak's code was 109 KB larger for it (6.7%), CD's 49 KB (5.0%), for maps that never came. With the second and the third row everywhere Havlak would have had 57 KB more. Now neither has 1 KB more.

A program that's compiled once has no next build, and nobody reads a mark. For the first row its text says enough: `o?.name` says that the key may be missing, and `m[k] = v` that the map gets one which its literal hasn't got. Where such a map may go from there is known, too. A leave for the second and the third doesn't count as a guess that failed there: the loop keeps its machine code for all that isn't a map.

**These ways out are left.** No record is behind their questions either, so a build from the next profile has them again. A loop that came to one in every turn would lose its machine code for good. We tried to write such a loop and found none. If one in `tests/runs.tsv` or `tests/loops.txt` ever stays on the bytecode without a reason, look here first:

| the body leaves since | asked in |
|---|---|
| the last holder went of something that a register was lent | `holders.rs`: `lend_again`, `give_back` |
| a variable is shared after all, or a register that should carry a cell has none | `captured.rs`: `gets_variable`, `ask_cell` |
| a way comes into a loop's head with other kinds than it has, or with another list or map | `joins.rs`: `are_all`, `is_that_one`, `fit` |
| another function comes than the one that is in place, or what is walked isn't a list | `walks.rs`: `asks_for_its_function`, `asks_for_a_walk` |
| a map has a function of its own under a method's name, put there under a name that was worked out | `keyed.rs`: `looks_for` |
| a field that only `?.` had read isn't there, and now somebody asks for it without that (an error follows) | `objects.rs`: `with_a_place`, `with_its_key` |

A trie of 4,000 words, learned six times (`learn` is five lines, and each node says how many words went through it), did 149,180 steps of 807,000 in machine code in each run. Now it does all of them, for 0.80 of the instructions and 0.86 of the cycles, in quick builds of both.

### 4. What seldom comes is cheaper as a leave

A mark costs a build, and the next body asks in every turn what this one takes for granted. So a run makes a mark of a place only where its leaves cost something: 64 of them, and one for each 10,000 steps of the run (`costs_something` in `otmof-ops/cig-script`'s `src/vm/feedback.rs`; its decision 0008, section 7). The two numbers belong together:

| | machine instructions |
|---|---:|
| a leave, and the way back in ([0010](0010-guesses-in-the-generator.md), "How the plan weighs a guess") | 756 |
| a step in machine code | about 10 |
| **one leave in 10,000 steps** | **0.75% of the run** |
| a build: the process, and 4,680 for each byte of its code (`Figures` in `pays.rs`) | 25 million for a small script, 1.4 billion for Json |

So the bound is where a run loses less than a hundredth to its leaves, which nobody notices. If a leave gets cheaper the 10,000 may shrink by as much, and if it gets dearer they have to grow. What a build costs says why there's a bound at all: as much as 33,000 leaves for a small script, and 1.9 million for Json. Json's parser reads a null at the end of each text, 205 times a run. That's 155,000 instructions of more than two billion. It was compiled anew for that, and its machine code grew by half.

A way in that was closed is a mark in any run. Then the leaves came close together, whatever the whole run did.

### 5. The report says it

`cig-cherry --report` has `lean at 7 sites` behind a body's size, and `cig cherry why` says which kinds of values a function is compiled for.

## What it gives

Both sides on one laptop, with quick builds of the compiler and the runtime, and the same runs behind each profile:

| | with lean bodies |
|---|---:|
| machine code of 43 programs, from one profile each | 0.86 |
| of twelve ports of Are We Fast Yet, of ten everyday programs | 0.78, 0.86 |
| the compiler's instructions for that | 0.90 |
| of the ports, of the everyday programs | 0.81, 0.91 |
| all compiles in the first five runs of 47 programs, from a new home | 7.4 seconds, before 11.4 |
| **a whole first run, 27 programs that a home has never seen** | **0.93** |
| CD, Towers, NBody, Havlak, Json, a program that takes texts apart | 0.66, 0.66, 0.75, 0.84, 0.88, 0.89 |
| runs that have settled, cycles of 47 programs against the compiled ones | 1.004, before 1.009 |

No first run got longer by more than 1%, which is less than two measurements of one program differ by. The body of NBody's `advance` has 8,644 bytes where it had 33,924.

Without a profile nothing changes: 270 programs that both compilers made are the same, byte for byte.

## Weighed and not taken

- **To leave out the paths that no run has taken.** A recording sees 256 steps at each doubling of a function's samples. Without the blocks that no recording had come to, the ten everyday programs have 0.75 of the machine code, and two of them took 1.3 times as long until the next build: a loop at the end of each round was in no recording. So the profile would have to say what ran. But of what never ran in a whole run there's next to nothing: without those blocks the ten have 1.00 of the code and eight ports 0.98, Json 0.92 and CD 0.95 among them. What never runs in machine code is second versions and ways out, and hardly ever a path of the script's own.
- **To leave at every way aside,** whatever the runs met there. One of the ten took 1.07 of the time when it had settled: a write that adds a field to a map went out in every turn.
- **Any mark ends it for the whole function.** Json's second build had 487 KB for the first one's 305, because its parser meets a null at the end of each text.
- **To take a site for unknown until it has been seen a few times.** By the count above there's nothing to win.

## How it's held

- **What a body does with something new** (`crates/cig-codegen/tests/runs/lean.rs`): numbers, a place in a list that counts from the end, a field that is written and one that is read, a method's receiver (`methods.rs`). It leaves in front of the instruction with nothing done, or behind it with all of it done, and goes on after a mark.
- **What a site says, and until when** (`guess.rs`): each kind of record, each kind of mark, and what is in doubt with what left.
- **Five kinds of sites that go to and fro between two things** (`tests/steps.rs`): one build loses, the next takes both, and three more runs lose nothing. The marks and the build stay as they are.
- **The differential suite** lies about fields and methods as well as about operations (`DIFF_PROFILE=lies`), so that a lean body is wrong at every site. And the runs whose machine code comes and goes at any step have it, for every other script, from the record of its first 60 steps alone: what comes later is new.
- **What a script's own runs come to** (`tests/steps.rs`, since 2026-12-31): the table of steps has only compiled programs, which are made once, and each of them was as fast as ever while records from JSON lost their loop. So every program of that table runs four times in one home, with the compiler asked behind each run, and `tests/runs.tsv` has what the fourth does in machine code. It may do more, and not less. And each of some 300 loops that do one thing (`tests/loops.txt`) has to come to machine code by itself, but for three that raise in every turn and three that the plan leaves. Seventeen of them didn't, before this.
- **What a mark takes from the text** (`reach.rs`): what is read at the mark and what comes of it, in this function and in the ones it's handed to, and nothing else.
- **No build is less careful than the last** (`tests/marks.rs`), as before.
