<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0037: A function leaves nothing behind

**Status:** accepted and built, 2026-12-28 (cig-script#388: experiment E20, its first step).

- Related: [0026](0026-one-plan-for-a-module.md) (one body enters another), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (who holds what), [0036](0036-machine-code-fills-what-the-runtime-makes.md); cig-script's decision 0037 (the runtime's half, interface 15)

## Context

The registers of a call lie over those of the call before it. A function that returned left in its registers what they had, and whoever was called there next found it. So each function began by asking all of its registers whether something lay there, and let go of what it found. A call of `permute` took 263 machine instructions, and 38 of them went into that. In Towers it was 73 a call, in Queens 69, and in List's `tak` 90.

The function that returned had known all of it: which of its registers had something, what it was, and that nobody would read it again.

## The decision

### 1. Who returns lets go

A function that returns has let go of all that its registers held, those of its calls in place among them. Before a call nothing lies above its arguments, and behind it nothing lies above its result. So a function that is called asks nothing. It takes its registers as empty.

That holds behind every call, also of a value that turns out to be a builtin. A builtin reads its arguments where they lie and lets go of nothing. The runtime makes such a call, and tidies up behind it.

### 2. A register that nobody reads

In the picture a register that nobody reads had an unknown rest in its place. Now the picture says what became of it, by three rules:

- **What is known goes by itself.** Where the picture knows what lies in the place, neither its tag nor its address is loaded: one holder less, and a null. That's done where ways come together, before a call that lies below it, before a call in place that is lent an argument there, and at the return. What all ways into a block know alike stays, and goes later, once.
- **What nobody knows stays** until a call or a return, where it has to go. It would have to be asked in each turn of a loop otherwise.
- **The picture says whether there is mostly something.** The places that mostly have nothing share one question from three on, and one call of the runtime's in a block that seldom runs. The others are asked one by one.
- **What a loop makes waits for the next one.** A turn that makes a list, a map or a function for a register leaves it there until the next one comes to that place. If all that a turn made went at its end, it would come and go in heaps, and a heap has room at hand for a few of each size only.
- **Only what every turn writes waits for the next one** (1 January 2027). `if len(kept) > 79 { kept = kept.slice(40) }` cuts a list now and then. The loop's head knew that some turn writes `kept`, and left the old list where it was until the next one that does, many turns later: 327 lists and maps at a time where the bytecode has 166, and twice the memory of a program that keeps a long list. Now one pass over the loop says which registers every turn writes. Where a way that wrote one of the others comes together with one that didn't, what it had before goes. A random program found it, which had 18 lists more at a time than the bytecode, where 16 may be. It costs 1.0002 of the instructions over twelve programs. `walk/one-large-list-now-and-then` holds it.

What the function made itself mostly has no other holder. So it goes by an ordinary call of the runtime's (0036, section 5). Everything else that turns out to be the last holder goes through the keeper, which saves every register.

A way aside gives a call in place what it was lent, in the very place that the hot way knows to have something else. So the hot way says from there on that something lies there and nobody knows what, and still remembers what hangs on it.

### 3. The VM's ways in

At a loop's beginning the VM has left what it had in registers that nobody reads again. The body lets go of those once, at that door. Where the function begins, all that the VM left is an argument that nobody reads.

A map's function lies above every register of the function that calls it. Its result moves down to its register at once.

### 4. The older generator

It keeps its frame whole, and makes the functions that catch errors or whose variables others share. It asks its registers with one question where the function returns, which is the question it asked where one begins, and those above the arguments with one before each call.

## What it gives

Seven of the programs of Are We Fast Yet in CigScript, against the compiler before it. Cycles are given with the interval that has 95% of them.

| | cycles | instructions | machine code |
|---|---:|---:|---:|
| Permute | 0.908 (0.896 to 0.920) | 0.89 | 0.80 |
| Towers | 0.935 (0.929 to 0.941) | 0.91 | 0.73 |
| Queens | 0.936 (0.929 to 0.942) | 0.93 | 0.77 |
| List | 0.976 (0.970 to 0.982) | 0.95 | 0.85 |
| Bounce | 0.980 (0.969 to 0.988) | 0.98 | 0.87 |
| Json | 0.958 (0.954 to 0.963) | 0.99 | 0.87 |
| Storage | 0.992 (0.988 to 1.000) | 0.99 | 0.94 |
| mean | 0.955 | 0.95 | 0.83 |

Havlak takes 0.89 of its instructions, and 65 whole programs 0.99 in the mean.

**What costs more.** Where the VM runs the functions that machine code calls, it looks over the registers they had each time, some 90 instructions a call. So programs that spend their time in the VM get a little slower: fourteen families of random ones take 0.99 to 1.02 of their instructions, and the worst single one 1.07.

## What was considered

- **An address up to which registers may own something,** compared once at each call. That was the plan. It's wrong where frames overlap, and cig-script's decision 0037 says why. With the runtime tidying up where it hands over, nobody has to compare anything.
- **Every such register empty where ways come together.** The rule is simpler, and a loop of the JSON port that has 20 registers of calls in place asked each of them in every turn: 1.21 times its instructions.
- **One question for all of them.** Towers took 1.15 of its instructions that way. The place that a call in place is lent an argument in had held something for another register, in every call, and the shared question sends that the slow way.
- **Everything that dies in a turn goes at the turn's end,** also what the turn made. A random program that makes some twenty lists and maps in each turn took 1.12 of its instructions that way, and up to 1.29 of its cycles.
- **The keeper for what the function made itself.** 65 benchmarks count the same either way. Random programs that make lists in loops took up to 1.07 of their instructions.

## How it's held

- **An audited build** looks at every register that the picture says owns nothing, wherever it looks at the frame, at every value that waits in a place for somebody to let go of it, and at all registers of a function once more where it returns. It found the way aside above, in `into-itself.cig`.
- `tests/corpus/walk/what-a-call-leaves.cig`: functions that return early, late, in a loop, by an error and out of a callback; at the limit of calls and one past it; with lists, maps, texts and closures in registers that die before a call, at it and behind it; and three that call each other.
- **Builtins as values.** `a-builtin-is-a-value.cig` and the random programs of `DIFF_BUILTINS_RANDOM` call `len` and its like out of variables, lists and maps, as arguments, captured, and in turn with functions of the script's. In each turn they make something for the registers that the arguments lay in. No other family did, and with a runtime that doesn't tidy up behind a builtin 55 of 60 such programs lose what they were given.
- **What a call in place was given aside.** `a-way-aside-gives-it-back.cig`, from the one of 600 random programs that saw it when the hot way was made to forget that a way aside had put something there.
- **The runtime's half has tests of its own,** and stops with debug assertions where something is left (cig-script's decision 0037).
- **Steps.** Fifty programs count as many of their steps in machine code as before, and so do 280 random ones. The table of `tests/steps.rs` found what neither of them did: a value read from inside of a field that is written over under another name (`under_two_names` in `taken-from-the-front.cig`). All that held it was what went there. The register's place takes it then, and so the picture has to say of such a place that something may lie there.

## What would undo it

A way to call that hands over registers instead of laying them over each other. Then nobody's rest lies under anybody.
