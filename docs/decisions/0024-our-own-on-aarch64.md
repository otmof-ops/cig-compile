<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0024: aarch64's machine code is made by cig's own back end

- Status: accepted, 2026-12-26
- Issues: #144 (O4, and O7 for its second target), otmof-ops/cig-script#339 (step 4c)
- Related: [0016](0016-our-own-on-x86-64.md) (the same for x86-64), [0011](0011-our-own-back-end.md) (the back end, and what each step has shown), [0023](0023-stage-c-on-windows-and-macos.md) (the same code on macOS), [what a back end emits](../what-a-back-end-emits.md)

## Context

#144 lets cig's own back end become a target's default when it passes four gates there, measured and recorded: it is correct, fast, quick to compile, and complete. x86-64 passed them ([0016](0016-our-own-on-x86-64.md)). The back end has made aarch64's code since O4, where it was asked for, and CI has run it on ARM machines beside Cranelift.

## The gates

Everything here ran on GitHub's ARM machines (`ubuntu-24.04-arm`, four cores). They are of two kinds, a Neoverse N2 one time and a Neoverse V3 the next, so every table names its processor. Below, 1.00 is Cranelift.

### Correct

- **The differential suite, with both back ends on every row**, in CI on that machine: every script of the corpora and the generated programs, as decision 0016 says it for x86-64, and every `.cigar` program of CigarScript's own corpora. None differs. So do the tests of the bodies, the generator, the command line and the compiler's own program.
- **Random functions of the IR, for hours, on ARM machines, and none may differ.** Each is compiled, run and held to the interpreter of the IR: what it returns, what it leaves in memory, and every call it makes. One process in four gives every variable of straight code a register, which few functions ask for by themselves. Before variables shared registers 289,500,000 units ran in 21 CPU hours and none differed. The code that shares them had two first runs of 437,800,000 units on the two machines: none did anything wrong, and seven functions were refused, all for a count that was one too high (decision 0011, what the steps have shown). Each is right with the code as it is now. The code as it is now had its own hours after that, and the switch went in when they had ended with none refused and none different. [Its pull request](https://github.com/otmof-ops/cig-compile/pull/174) has the counts.

To be 95% sure that what is left is rarer than one in ten million, thirty million have to pass.

### Fast

`ci/back-ends.py`, 108 samples a side over twelve lengths of the program's path, the two sides interleaved, a Mann–Whitney test, slower or faster at p < 0.01 and 2% of the median. The time is that of the whole run, its start included.

| | programs | faster | same | slower | mean |
|---|---:|---:|---:|---:|---:|
| Neoverse N2, built | 76 | 49 | 27 | 0 | 0.953 |
| Neoverse N2, warmed | 76 | 52 | 24 | 0 | 0.954 |
| Neoverse N2, `.cigar` programs | 25 | 17 | 8 | 0 | 0.933 |
| Neoverse V3, built | 76 | 41 | 34 | 1 | 0.959 |
| Neoverse V3, warmed | 76 | 42 | 33 | 1 | 0.961 |
| Neoverse V3, `.cigar` programs | 25 | 16 | 9 | 0 | 0.923 |

Three machines of each kind were asked, and each kind says the same every time: nothing is slower on an N2, and the means are within 0.004 of these. The best on the V3 are `countto` (0.67), and with declared types `nbody` (0.70) and `fannkuch` (0.82).

**The two on the V3 are programs of one statement in a loop, and what is slower is where the code lies.** They are the kit's own, to measure one instruction with, and of the compute set none is slower. `push` takes 1.05 of the time built and 0.95 warmed; `call-leaves` takes 1.00 built and 1.03 warmed. Built and warmed is the same machine code at another place in memory, and all three machines agree on these to a percent. A turn of `push` is 41 instructions of ours and 53 of Cranelift's. Our own back end puts a loop's head wherever it falls. Aligning it is worth trying, as a step of its own.

**The first time it was asked, the V3 said no,** while the N2 had said yes twice. `nbody` took 1.21 of the time there. One turn of its loop wrote 81 words to the stack where Cranelift's code writes 8: a register went to one variable for a whole loop, so one that lives for a few instructions had none. The V3 gets through more instructions at once, so what waits for memory is more of its time. Such variables share registers now (decision 0011, section 4): 9 words a turn, and `nbody` takes 0.92 of Cranelift's time on the V3, the one with declared types 0.70. So the gate is asked on both kinds, and a run's log says which it was.

### Quick to compile

`cig-cherry`, from the script's text to the section, processor time, on both processors:

| | the bodies the plan picks | a body for every function |
|---|---:|---:|
| time, N2 and V3 | 0.65 and 0.63 | 0.54 and 0.52 |
| time, `.cigar` programs | 0.68 and 0.68 | 0.45 and 0.43 |
| bytes of code | 0.86 | 0.72 |

### Complete

Every row of [the list](../what-a-back-end-emits.md) that says yes for Cranelift on aarch64 says yes for cig's own, and the test it names passes there with it. The rows that say no (landing pads for indirect branches, signed return addresses, unwind tables, addresses to places in a script, symbols) say no for both.

## The decision

**On aarch64 `auto` is cig's own back end**, as it is on x86-64: for `cigcompile build`, for `cig cherry warm`, and for the scripts that `cig` compiles by itself, on Linux and on Apple silicon. So cig's own back end makes the machine code everywhere cig loads any.

**Cranelift stays**, by `--backend cranelift`, `CIG_BACKEND=cranelift` or `cig config backend cranelift`. It is what a user can fall back to, and what cig's own is held to on both machines, in CI and every night.

## Consequences

- A kept entry that Cranelift made is used until its script is warmed again. A new `cig-cherry` is another maker, so an update ends that by itself.
- `back-end-gate.yml` asks the gates again on any machine GitHub has, by hand, before a change to the back end that is meant for speed. On ARM it has to have met both processors before its answer counts.

## What would undo it

What would undo it on x86-64: a row of the suite or a random function that differs, on a build with a fixed pair of tools, and that cannot be put right in the same release.
