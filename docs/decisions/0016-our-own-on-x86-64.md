<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0016: x86-64's machine code is made by cig's own back end

- Status: accepted, 2026-12-24
- Issues: #144 (O7, its first target), otmof-ops/cig-script#339 (step 4a)
- Related: [0011](0011-our-own-back-end.md) (the back end, its order and what each step has shown), [0001](0001-backend.md) (the choice of Cranelift, superseded), [what a back end emits](../what-a-back-end-emits.md)

## Context

#144 lets cig's own back end become a target's default when it passes four gates there, measured and recorded: it is correct, fast, quick to compile, and complete. A target where one fails keeps Cranelift. x86-64 Linux is the first machine it makes code for.

## The gates

One performance core of an Intel Core Ultra 7 255H, the static release builds, `cig` and the compiler of the same commits. Below, 1.00 is Cranelift.

### Correct

- **The differential suite, with both back ends on every row**: every script of the corpora and generated programs, with a body for every function, checked and audited, from a profile that tells the truth and from ones that lie, about one guess at a time as well, the plan's own builds among them; as built programs and warmed. 12,091 comparisons over every script and 14,723 over 260 generated programs, half and more of them of each back end: none differs.
- **Random functions of the IR, for 24 CPU hours: 209 million units, and none differs.** Each unit is a few functions that call one another, compiled, loaded and run, and held to the interpreter of the IR: what it returns, what it leaves in memory, and every call it makes. Cranelift did the first 10.9 million of the same units, so the judge of the one is the judge of the other; and the passes before it were held to the same interpreter over 37 million.

The number of hours was #144's to set. The last defect these functions found was in unit 5,266,141. To be 95% sure that what is left is rarer than one in ten million, thirty million have to pass, which is some three and a half hours. 24 is what a day has, and 209 million say that what is left is rarer than one in seventy million.

**One more was found after the switch** (2026-12-26): 320 minutes on one of GitHub's machines, 248,600,000 units, and one of them differs. A block that ends in a table put the table's number into the register that moves from memory to memory go through, and then made such a move, where no register was free for what a way out needed. A body has one table, at its entry, where next to nothing is live, so no program is known that meets it. The number stays in a register of its own now until those moves are done, as it always did on aarch64, and a function written by hand fails without that.

### Fast

`cig bench`, 101 samples a side, the two sides interleaved, a Mann–Whitney test, slower or faster at p < 0.01 and 2% of the median. The time is that of the whole run, its start included.

| | programs | faster | same | slower | mean |
|---|---:|---:|---:|---:|---:|
| built, the compute set | 25 | 10 | 15 | 0 | 0.977 |
| built, larger programs | 4 | 4 | 0 | 0 | 0.945 |
| built, single statements | 46 | 24 | 22 | 0 | 0.957 |
| warmed, the compute set | 25 | 7 | 17 | 1 | 0.968 |
| warmed, larger programs | 4 | 4 | 0 | 0 | 0.880 |
| warmed, single statements | 46 | 35 | 11 | 0 | 0.943 |

The best of the compute set are `loop` (0.88), `fib` and `richards` (0.93), `nbody` (0.93) and `fannkuch` (0.95).

**The one that is slower is not**, and it took a while to see why. `words`, warmed, takes 1.03 of the time. It is a string program with 4 KB of machine code beside 40,000 allocations. `cig` reads a kept body through a buffer of the heap. Cranelift's 7,253 bytes fall into a size that is in use already, ours, 4,448, into one that is not, a page is laid out for it, and every later allocation lies 64 KB further on. With our code padded to 8,000 bytes it takes 0.99 of Cranelift's at the same size. Cranelift's own padded to 9,000 takes 1.05 of itself.

So each program of the compute set was timed over 40 layouts of the heap, too, made by giving the script a name of another length. 14 of 29 are faster, 14 are level, `words` is as above, and the mean is 0.975. `strbuild`, for which neither back end makes any code, came out at 1.01: that is what this way of measuring cannot tell from nothing.

### Quick to compile

Cycles of `cig-cherry`, from the script's text to the section:

| | the bodies the plan picks | a body for every function |
|---|---:|---:|
| 131 scripts, from a profile where there is one | 0.58 | 0.44 |
| cigo's 20,664 lines | 0.87 | 0.50 |
| bytes of code, 131 scripts | 0.57 | 0.43 |

### Complete

Every row of [the list](../what-a-back-end-emits.md) that says yes for Cranelift on x86-64 says yes for cig's own, and the test it names passes with it. The rows that say no (landing pads for indirect branches, unwind tables, addresses to places in a script, symbols) say no for both. x86-64 Linux uses none of them today, and each is owed by both.

## The decision

**On x86-64 `auto` is cig's own back end**: for `cigcompile build`, for `cig cherry warm`, and for the scripts that `cig` compiles by itself. One line says so, `BackEnd::auto`.

**Cranelift stays**, on x86-64 by `--backend cranelift`, `CIG_BACKEND=cranelift` or `cig config backend cranelift`, and as aarch64's default until cig's own has passed there. It is what a user can fall back to, and what cig's own is held to:

- CI's differential suite and the nightly random programs run every row on x86-64 with both, and hold them to the interpreter and to each other;
- every night some ten million new random functions go through cig's own back end and its passes, and 1.6 million through Cranelift.

## Consequences

- A kept entry that Cranelift made is used until its script is warmed again. A new `cig-cherry` is another maker, so an update ends that by itself.
- A program that was built says in its record what made it, and `cigcompile verify` compiles again with that one, whatever the default is by then.
- What makes a target's code is decided for its processor. When native code loads on another system on x86-64 (#144's O6), the gates are run for that system.
- The JIT (otmof-ops/cig-script#256) can count on it on x86-64 Linux.

## What would undo it

A row of the suite or a random function that differs, on a build with a fixed pair of tools, and that cannot be put right in the same release: then `auto` is Cranelift again until it is.
