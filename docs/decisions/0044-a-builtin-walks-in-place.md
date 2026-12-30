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
2. **One that is written in the call gets no value.** What it captures is read where it lies, in the registers of the function around it. Nobody writes there while the walk lasts.
3. **One that has a name is asked for.** The register that it comes in is followed back to where it's written. If that's one instruction on every way, and a `closure`, it's most likely that function. A question in front of the walk makes it sure: whether the register has it now. So a wrong guess costs the walk in place, and nothing else.
4. **The walk is over the list as it was.** Where the function writes to no list that was there before it, by the rule of 0040, that's the list itself. One that it makes and fills is its own. Else machine code makes a copy in front of the walk.
5. **Nothing but a list has such a method,** unless some map in the program has a function under that name. So the body leaves where the question says no, and the bytecode raises the error. Where there is such a map the call is made behind the walk, whatever it calls.

### Who goes on where a body stops

A body can stop inside the function, at any instruction: a guess was wrong, somebody raises, a call goes elsewhere, the budget is empty. Then the bytecode goes on, and there the builtin has begun a walk that it knows nothing of.

**The function goes on as itself, and only its `ret` is another one.** The walk's own registers lie behind all those of the function around: the list, how far it is, the item, and what was made. The body's rows say that the call is a builtin's. So the runtime stands up a frame of the function with a mark on it, and the function goes on in the middle, by the bytecode, as after any call in place. When it returns, the mark sends what it gives to the builtin: the runtime makes a walk of the four registers and does the rest of it. Nothing is done twice, and nothing is left out.

So any function may be in there: one that raises, takes its own errors, calls others or prints.

**Between two calls nobody leaves.** The bytecode has no instruction there that it could go on with. Such a pc is `sealed`, and a function whose body would have to leave at one is made without walks. That's a law and not a hope: the generator holds itself to it wherever a body leaves (`Walk::whole`). To keep to it, four things are otherwise there than in a loop of the script's own:

- An item is taken as it comes. What kind it is, the function asks.
- What the head of the loop knows is what every way is sure to bring. It takes nothing on a guess.
- What an earlier walk left in these registers goes in front of the first question, since whoever lets go of something may be the last holder of something else, and leaves.
- Steps are taken inside of the function, and none ahead of it.

Behind the walk a body can leave again. What the function left in its registers goes there, all of it with one question. Before that, each way out of the body that came later had asked.

### A list that grows

`map` makes one item for each, so there's room for all from the start. Of `filter` nobody knows, and `made` begins with the room that a list has in its own block, 32 items. When that's full, the runtime puts the next one there and makes the room, as for any `push`.

## What it gives

Cycles on a fast core, shipping builds. A call with ten items, and an item of a list of a thousand, against the runtime's calls in one go:

| the function | ten items | an item of a thousand |
|---|---:|---:|
| @GIVES@ | | |

Of ten everyday programs `table` takes @TABLE@ of the cycles and `template` @TEMPLATE@: both hand a function that has a name to `map`, for each row and each item. The others hand their functions to `sort_by` or to nobody, and take what they took.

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

**Where it gives nothing:** a function that is one instruction of the runtime's, like `str(x)` or `"n${x}"`. Machine code asks the runtime for that by a door that takes some fifty instructions more than the loop of the VM does. So ten texts take @TEXT10@, and an item of a thousand @TEXT1000@.

## What holds it

- **The generator holds itself to the law.** A body that would leave between two calls isn't made (`Walk::whole`), and one that audits itself says so. Of 1,000 random programs with 4,309 walks in them none was left out for that.
- `splice/tests.rs`: which functions are known, and which aren't. A function with a walk in it, taken as bytecode, prints what it printed. Between two calls nobody goes on, and inside of one the runtime is told of what it needs.
- `tests/corpus/walk`: six scripts, about functions of all kinds, lists that aren't lists, functions that stop in the middle, ones that have a name, ones with a loop or a `try`, and walks inside of walks down to the last call that may be made. `steps.tsv` says how much of each is machine code.
- cig-script's own tests: bodies that stop at every instruction of a function in a walk (its decision 0047).
- @RANDOM@
- @PLANTED@

## What was considered

- **To hand the whole walk over where the body stops, from the item it's at.** That runs the function's beginning twice, so nothing in it might have an effect, and one that calls or raises could not be in there. It was the first plan.
- **A second form of each function, to be entered by the builtin with the item in a machine register.** It saves the way through the frame, some 10 of 26 cycles an item, and nothing of what's around the calls.
- **The other builtins.** `each`, `any`, `all`, `find` and `reduce` are the same loop with another end. All together are given a function a third as often as `map` alone. `sort_by` is worth it: its keys are made as `map` makes its items. The other half is a sort by keys that are there already, and that is the runtime's to offer.
