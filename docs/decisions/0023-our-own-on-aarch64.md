<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0023: aarch64's machine code is made by cig's own back end

- Status: accepted, 2026-12-26
- Issues: #144 (O4, and O7 for its second target), otmof-ops/cig-script#339 (step 4c)
- Related: [0016](0016-our-own-on-x86-64.md) (the same for x86-64), [0011](0011-our-own-back-end.md) (the back end, and what each step has shown), [what a back end emits](../what-a-back-end-emits.md)

## Context

#144 lets cig's own back end become a target's default when it passes four gates there, measured and recorded: it is correct, fast, quick to compile, and complete. x86-64 Linux passed them ([0016](0016-our-own-on-x86-64.md)). The back end has made aarch64's code since O4, where it was asked for, and CI has run it on an ARM machine beside Cranelift.

## The gates

Everything here ran on an ARM machine: GitHub's `ubuntu-24.04-arm` runner, four cores of a Neoverse N2. Below, 1.00 is Cranelift.

### Correct

- **The differential suite, with both back ends on every row**, in CI on that machine: every script of the corpora and generated programs, as decision 0016 says it for x86-64. None differs. So do the tests of the bodies, the generator, the command line and the compiler's own program.
- **Random functions of the IR, for HOURS CPU hours: UNITS units, and none differs.** Each is compiled, run and held to the interpreter of the IR: what it returns, what it leaves in memory, and every call it makes. One process in four gave every variable of straight code a register, which few functions ask for by themselves.

To be 95% sure that what is left is rarer than one in ten million, thirty million have to pass.

### Fast

`ci/back-ends.py`, 108 samples a side over twelve lengths of the program's path, the two sides interleaved, a Mann–Whitney test, slower or faster at p < 0.01 and 2% of the median. The time is that of the whole run, its start included.

| | programs | faster | same | slower | mean |
|---|---:|---:|---:|---:|---:|
| built, the compute set | 15 | 8 | 7 | 0 | 0.960 |
| built, larger programs | 4 | 3 | 1 | 0 | 0.948 |
| built, single statements | 43 | 26 | 17 | 0 | 0.959 |
| warmed, the compute set | 15 | 8 | 7 | 0 | 0.960 |
| warmed, larger programs | 4 | 3 | 1 | 0 | 0.955 |
| warmed, single statements | 43 | 24 | 19 | 0 | 0.961 |

The best are `sumidx` (0.76), `countto` (0.77), `addany` (0.82), `spectral` (0.87) and `matmul` (0.90).

A second run on another such machine, two hours later, says the same: built 37 faster, 25 the same, none slower, warmed 36, 26 and none, the means 0.957 and 0.956.

**The first time it was asked, three programs were slower**, by 7 to 15%, and all three are one long chain of sums. Straight code had no registers for its variables. It has them now (decision 0011, "What there is"), and the three take 0.97 to 0.98.

### Quick to compile

`cig-cherry`, from the script's text to the section, processor time on the same machine:

| | the bodies the plan picks | a body for every function |
|---|---:|---:|
| time | 0.61 | 0.52 |
| bytes of code | 0.86 | 0.73 |

### Complete

Every row of [the list](../what-a-back-end-emits.md) that says yes for Cranelift on aarch64 says yes for cig's own, and the test it names passes there with it. The rows that say no (landing pads for indirect branches, signed return addresses, unwind tables, addresses to places in a script, symbols) say no for both.

## The decision

**On aarch64 `auto` is cig's own back end**, as it is on x86-64: for `cigcompile build`, for `cig cherry warm`, and for the scripts that `cig` compiles by itself. So cig's own back end makes the machine code everywhere cig loads any.

**Cranelift stays**, by `--backend cranelift`, `CIG_BACKEND=cranelift` or `cig config backend cranelift`. It is what a user can fall back to, and what cig's own is held to on both machines, in CI and every night.

## Consequences

- A kept entry that Cranelift made is used until its script is warmed again. A new `cig-cherry` is another maker, so an update ends that by itself.
- The gates were passed on one processor. `back-end-gate.yml` asks them again on any that GitHub has, by hand, before a change to the back end that is meant for speed.

## What would undo it

What would undo it on x86-64: a row of the suite or a random function that differs, on a build with a fixed pair of tools, and that cannot be put right in the same release.
