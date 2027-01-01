<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0044: A builtin walks in place

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388: idea I240, its third step)

- Related: [0018](0018-a-function-and-what-it-calls-as-one.md) (calls in place), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (who holds what), [0040](0040-a-loop-over-a-list-begins-with-a-mov.md) (which loops walk the list itself); cig-script's decision 0047 (a builtin makes its calls in one go)

## Context

`xs.map(pack(x) => x + 1)` is a loop that nobody wrote as one. Since cig-script's decision 0047 the runtime makes all the calls in one go, and an item costs some 30 cycles. But one or two of them are the addition. The others go into a body and out again, and ten items cost 500 more for what's around them: a value of the function, a list for the arguments, and a machine that bodies are entered from.

Whoever compiles the call has the function too. Of 73 calls of `map` and `filter` in our own scripts 67 are given one that is written right there, and the others one that has a name, like `row.map(quote)`.

## The decision

**Where `map` or `filter` is given a function that is known, machine code has the walk and the function in place** (`splice.rs`):

```
      is R(A) a list?            no: the bytecode has the call
      made = a list, with room for as many items as that one has
      for each item:
          the function's own instructions, the item in its first register
          its result goes to the end of `made`
      R(A) = made
```

1. **The function is one that could be in place where it's called by name** (0018): a frame of it is its registers and nothing else. It has sixty instructions at most, where a builtin's call counts as ten. It may have a loop, or a `try` that the VM keeps no record of. The list is taken for one of four items, since most that a script maps are short.
2. **One that is written in the call gets no value.** What it captures is read where it lies, in the registers of the function around it. Nobody else writes there while the walk lasts. (Since 2027-01-01 the function itself may: [0058](0058-a-walk-of-the-scripts-own-goes-in-place.md), point 5.)
3. **One that has a name is asked for.** The register that it comes in is followed back to where it's written. If that's one instruction on every way, and a `closure`, it's most likely that function. A question in front of the walk makes it sure: whether the register has it now. So a wrong guess costs the walk in place, and nothing else.
4. **The walk is over the list as it was.** Where the function writes to no list that was there before it, by the rule of 0040, that's the list itself. One that it makes and fills is its own. Else machine code makes a copy in front of the walk, and the copy has its items until the walk ends, as that of a `for` has. The runtime lets go of each after its call. That shows where the function takes items out of the list that it walks: of 2,000 that are set to `null` one by one, all are there until the last call.
5. **Nothing but a list has such a method,** unless some map in the program has a function under that name. So the body leaves where the question says no, and the bytecode raises the error. Where there is such a map the call is made behind the walk, whatever it calls.

### Who goes on where a body stops

A body can stop inside the function, at any instruction: a guess was wrong, somebody raises, a call goes elsewhere, the budget is empty. Then the bytecode goes on, and there the builtin has begun a walk that it knows nothing of.

**The function goes on as itself, and only its `ret` is another one.** The walk's own registers lie behind all those of the function around: the list, how far it is, the item, and what was made. The body's rows say that the call is a builtin's. So the runtime stands up a frame of the function with a mark on it, and the function goes on in the middle, by the bytecode, as after any call in place. When it returns, the mark sends what it gives to the builtin: the runtime makes a walk of the four registers and does the rest of it. Nothing is done twice, and nothing is left out.

So any function may be in there: one that raises, takes its own errors, calls others or prints.

**Between two calls nobody leaves.** The bytecode has no instruction there that it could go on with. Such a pc is `sealed`, and a function whose body would have to leave at one is made without walks. That's a law and not a hope: the generator holds itself to it wherever a body leaves (`Walk::whole`). To keep to it, five things are otherwise there than in a loop of the script's own:

- An item is taken as it comes. What kind it is, the function asks.
- What the head of the loop knows is what the way into it is sure of. It takes nothing on a guess.
- A turn may come to its end less sure, or sure of something else: a guess in front of the walk said that `xs` is a text, and in the function `over(xs)` asked whether it's a list. So the function's last instruction asks for what the head wants, while the body can still leave.
- Whoever lets go of something may have to leave, if a value is lent that hangs on it. That a turn leaves nothing in a place that nobody reads is a guess of the estimate's. If it does leave something, and the turn's end would have to leave for that, the function is walked once more, and the head knows that the place has something.
- What an earlier walk left in these registers goes in front of the first question, since whoever lets go of something may be the last holder of something else, and leaves. So does what lies behind a value that is read there: what its register had before waits for the place to be used. (That was missing at first. A loop in which a text grows, is emptied and `map` is called then had no walk in place, and a round of random programs said so on 1 January 2027.)

Steps need no rule of their own: all of them are the function's, and where a loop begins none are ahead.

Behind the walk a body can leave again. What the function left in its registers goes there, all of it with one question. Before that, each way out of the body that came later had asked.

### A list that grows

`map` makes one item for each, so there's room for all from the start. Of `filter` nobody knows, and `made` begins with the room that a list has in its own block, 32 items. When that's full, the runtime puts the next one there and makes the room, as for any `push`.

## What it gives

Cycles on a fast core, trained builds, the mean of five layouts. A call with ten items, and an item of a list of a thousand, against the runtime's calls in one go:

| the function | ten items | an item of a thousand |
|---|---:|---:|
| `x + 1` | 737 → 100 | 29.0 → 3.7 |
| `x.v` | 750 → 88 | 34.6 → 6.2 |
| `x > 500` (`filter`) | 756 → 72 | 35.2 → 3.6 |
| `twice(x) + 1`, which calls another | 984 → 108 | 38.9 → 4.6 |
| `{v: x, w: 1}` | 1204 → 397 | 72.5 → 40.5 |
| `str(x)` | 1403 → 590 | 85.7 → 52.6 |
| `"k${x}"` | 1540 → 970 | 101.8 → 86.3 |

It gives least where nearly all of the work is the runtime's: a text is made there either way.

Of ten everyday programs `table` takes 0.835 of the cycles (0.829 to 0.840) and `template` 0.811 (0.803 to 0.816): both hand a function that has a name to `map`, for each row and each item. The others hand their functions to `sort_by` or to nobody, and take 0.98 to 1.01 of what they took. All ten: 0.961. The 25 programs of `bench/compute`: 1.005.

**One of them is over 1.03:** `closures` takes 1.110 (1.091 to 1.127). (`richards`, which is over after three million cycles, came to 1.038 at first and to 1.011 with nine rounds.) It has no walk, the same machine code and the same instructions, 582 a turn for 581. The runtime's half does it, with whichever compiler. What differs is where its data lies: 20.9 misses a turn in the first level of the data TLB, where there were 17.4. mimalloc begins the pages of each size of block at a multiple of 64 KB, so a program with few blocks of many sizes has them all in one set of that TLB. With either half a turn goes to eleven such pages, and the set has eight places. Which one is thrown out hangs on the order in which they're asked for, and the runtime's half has another one. That's the whole of it, by quick builds with mimalloc: there `closures` takes 1.08. With a heap that begins each size 4 KB further, built to find out, neither side misses, and the loss is gone (0.99). Stores that are waited for, machine clears, jumps and wrong guesses are the same on both sides. The heap stays as it is: no other program gains 3% by that one, and `maps` has 1.12 times the memory at its peak.

**What it costs** is machine code: 2.8 KB a walk in the largest script there is, most of it the ways out of the function in there. `table` has 79.7 KB where it had 66.8.

| cig-orchestrator | walks | before | with them |
|---|---:|---:|---:|
| `orchestrate.cig` | 138 | 7.59 MB | 7.98 MB, 5.1% more |
| `run.cig` | 7 | 5.48 MB | 5.52 MB, 0.6% more |

The limit of sixty instructions takes nothing off these: both weigh the same with it as with none, since no function that is handed over in either script is longer than 46. It keeps out longer ones, whose time is their own work and not the call. What counts is where the call stands. A hundred of the 138 are in no loop of the function around. With another limit for those `orchestrate.cig` has

| limit where no loop has the call | more code |
|---|---:|
| 60 | 5.1% |
| 30 | 4.7% |
| 20 | 3.9% |
| 12 | 3.2% |
| none in place | 1.4% |

It's sixty for all. `pull line(row) { snuff row.map(quote).join(",") }` is what people write, and there a loop elsewhere calls `line`. How often a function runs is a guess that doesn't help: it says "over and over" for 88 of the hundred.

## What holds it

- **The generator holds itself to the law.** A body that would leave between two calls isn't made (`Walk::whole`), and one that audits itself says so. Of 600 random programs with 2,533 walks in them none was left out for that.
- `splice/tests.rs`: which functions are known, and which aren't. A function with a walk in it, taken as bytecode that goes into the walk, prints what it printed. Between two calls nobody goes on, and inside of one the runtime is told of what it needs.
- `tests/corpus/walk`: six scripts, about functions of all kinds, lists that aren't lists, functions that stop in the middle, ones that have a name, ones with a loop or a `try`, and walks inside of walks down to the last call that may be made. `steps.tsv` says how much of each is machine code.
- cig-script's own tests: bodies that stop at every instruction of a function in a walk (its decision 0047).
- **Random programs made for this,** 1,600 of them with 5,370 walks: functions that raise, capture, write to what they walk, nest, and have loops and `try`s, and maps that have functions under those names. Each says and ends as the bytecode does, every tenth also at the last step that its budget needs and one before that.
- **A heap where each block has pages of its own,** which go when it's freed: 410 scripts in 3,684 runs, also with bodies that audit themselves. Each leaves as many values as the bytecode does.
- **Machine code that comes in the middle of a run, and a second build behind it:** 29,488 runs. 10,071 of them went on in it, and 4,541 got the second build. cig-compile's own suite has the six scripts with code that comes at each of their first 300 steps.
- **An estimate that lies.** What kinds the items most likely have is `reach.rs`'s word, and that may be wrong. With two of three of its answers made wrong (`misled`) the scripts and random walks say and end as before. At first some of these walks weren't made, since the body would have left between two calls: 6 bodies in 480 builds. The turn's end asks and remembers since then (above), and of 200 programs under eight lies each no body is refused. `generate.rs` has a walk in a walk under 26 lies.
- **Thirty-six mistakes were planted,** one after the other: an item without a holder, a list with room for one less, a result that goes to a register. Each is seen. Four needed bytecode or a frame made by hand, since no script brings them about today. The law's guard is seen by a pair: a guess between two calls, under an estimate that lies, goes wrong without the guard. With it three of four such walks aren't made, and nothing differs.

- **What none of these had shown** (1 January 2027): a walk in a function that itself was handed to another and is in place there, `fold(xs, [], pack(a, x) => a + [x].map(pack(y) => some(y)))`. If `some` stops in the middle, the runtime makes a frame for every call around it, and reads the function of each that was called by its value from a register. Whether somebody has to keep it there was asked of that function's own calls alone, and the walk's call isn't one of them. So the frame had whatever function's number lay in there. Of 153 small programs of this shape 77 went wrong, some with a wrong result. The random programs hand functions to others, and they walk, but none did the one inside of the other. Now whoever has a call inside of it, however deep, has its function kept. `walk/a-walk-in-a-function-that-was-handed` holds it.

## What was considered

- **To hand the whole walk over where the body stops, from the item it's at.** That runs the function's beginning twice, so nothing in it might have an effect, and one that calls or raises could not be in there. It was the first plan.
- **A second form of each function, to be entered by the builtin with the item in a machine register.** It saves the way through the frame, some 10 of 26 cycles an item, and nothing of what's around the calls.
- **The other builtins.** `each`, `any`, `all`, `find` and `reduce` are the same loop with another end. All together are given a function a third as often as `map` alone. `sort_by` is worth it: its keys are made as `map` makes its items. The other half is a sort by keys that are there already, and that is the runtime's to offer.
