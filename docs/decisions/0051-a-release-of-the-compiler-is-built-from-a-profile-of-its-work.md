<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0051: A release of the compiler is built from a profile of its work

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0011](0011-our-own-back-end.md) (what a compile takes), [0034](0034-functions-are-made-side-by-side.md) (functions made side by side), and cig-script's decision 0014, which does this for cig

## Context

A script's first run waits for its machine code, and that is 20 to 80 milliseconds for an everyday script. No part of the compiler stands out in it: its time is spread over all passes, a few percent each, with branches that mostly go one way and functions that lie all over 22 MB. A compiler for the compiler can be told which way they go. cig itself is built so since its decision 0014.

## The decision

`ci/build-release.py TARGET` builds cigcompile and cig-cherry for each release target that its runner can run:

1. **It builds the two with counters,** and a runtime for the programs they make.
2. **It trains them** on every script of `bench/`, `docs/research/data/plan-costs/` and `tests/corpus/`: each for x86-64 and for aarch64, by the plan's rule and with a body for every function. Scripts that don't compile count as well: a refusal is work, too. And it builds whole programs of the scripts in `bench/`.
3. **It builds them again from those counts.**
4. **It holds the result to the counting build:** each of those scripts has to give the same machine code, byte for byte. Otherwise there's no asset.

The cross-built target (ARMv7) is built without a profile, and so is Windows on ARM, where the toolchain's `llvm-profdata` can't read the counts (cig's decision 0014 has the reason).

**What a compile comes to lies together** (added 1 January 2027). A system brings a program into memory by pieces of 64 KB around what it touches. A compile comes to some 1,600 of cig-cherry's 16,000 functions, 3.6 MB of 15, and they lay in 107 of those pieces. So the two Linux targets are linked twice (`ci/compile_first.py`): the first link is run with a breakpoint on every function, and the second has the functions that were met in front, those first that most compiles come to. cig-cherry is watched where it works, in first runs of 93 scripts under a cig that starts it with a profile of what the run did until then. cigcompile is watched making programs of them. It's cig's own script that does it (`scripts/start_first.py`, its decision 0014), from the commit that this repository pins. 

**What no training run came to lies apart** (the same day). LLVM can put the cold blocks of a function into a section of their own (`-enable-split-machine-functions`), and by default it calls cold what lies behind a percentile of all counts. What each compile runs once is nothing beside an inner loop, so that split off code which every compile runs. With `-mfs-psi-cutoff=0` only a block that never ran goes. Some do run later all the same. They are jumped into in the middle, so whoever watches a run has breakpoints over the whole of them, and they lie with the functions that compiles come to. A release stops if a compile lies in more than 85 pieces.

**Both programs begin as cig does** (the same day): `cigscript::begins_at_once!` asks for all pages that a position-independent program has to correct by one call, where each was a page fault of its own.

**Their constants lie by who reads them, and the names of their functions are packed** (the same day), both by cig's own scripts (cig-script's decision 0014). A third link has the constants in front that compiles read. The linker's table of names was a seventh of each file: `cigcompile` is 23.6 MB now and was 27.6, and `cig-cherry` 18.9 and was 22.3. A crash still says which function it was. A release has both programs crash on purpose: `cigcompile`'s report has to begin with the function that it happened in, and neither may say more than its one line.

What a build says doesn't depend on how the compiler was built. `cig cherry` keeps machine code under the hash of the compiler's file, so a trained compiler's is made anew once, as after any update.

## What it gives

Questions that first runs asked, on one fast core of an Intel Core Ultra 7 255H, the same commit built twice (30 December 2026):

| | trained over plain |
|---|---:|
| instructions, eight questions | 0.865 (0.856 to 0.885) |
| cycles, those of the system among them | 0.935 (0.889 to 0.989) |
| the clock, eighteen questions | 0.937 |
| the size of `cig-cherry` | 20.2 MB, before 22.3 |

It's no memory of the training: five of the eight are of scripts that no training run saw, and they take 0.856 to 0.873 of the instructions, those that were in it 0.858 to 0.885.

What the order, the split and the beginning give on top, over the same commit built from the same kind of profile (1 January 2027; `entries` on one thread of a fast core, five runs each by turns, medians; eight scripts that no training has, from a one-line `fib` to Json of Are We Fast Yet):

| | over the profile alone |
|---|---:|
| pieces of 64 KB that a compile runs in: cig-cherry, cigcompile | 56 and 62, before 107 and 131 |
| instructions | 0.992 (0.952 to 0.999) |
| cycles | 0.976 (0.893 to 0.994) |
| cycles, those of the system among them | 0.949 (0.762 to 0.994) |
| peak memory | 0.837 (2.1 MB less of 6.5 to 44) |
| a start, by the clock: `cig-cherry --help`, `cigcompile --version` | 0.76 and 0.69 |
| the size of `cig-cherry` | 22.6 MB, before 22.2 |

By LLVM's default, a percentile, the same split had given 0.986 of the cycles, 0.980 with the system's, and 0.888 of the memory.

## What it costs

A release build of the compiler takes three times as long, and needs a machine that runs what it builds. Builds from source, those of CI among them, are as they were. A plain one is some 7% slower than what a release ships, so nobody should quote its times.

## What would change it

A way to train on questions with a profile, as runs ask them. The training has none today, since a kept profile belongs to one version of cig's format, and the paths that read one are short.
