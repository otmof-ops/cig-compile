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

## What it costs

A release build of the compiler takes three times as long, and needs a machine that runs what it builds. Builds from source, those of CI among them, are as they were. A plain one is some 7% slower than what a release ships, so nobody should quote its times.

## What would change it

A way to train on questions with a profile, as runs ask them. The training has none today, since a kept profile belongs to one version of cig's format, and the paths that read one are short.
