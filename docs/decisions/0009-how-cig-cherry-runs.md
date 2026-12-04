<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0009: How cig-cherry runs: an executable of its own, started by `cig cherry warm`

- Status: accepted for `cig cherry warm`, 2026-12-04
- Issues: otmof-ops/cig-script#279 (decision (run)), otmof-ops/cig-script#256 (cig-cherry)
- Related: [0007](0007-where-the-pieces-live.md) (the generator is a crate, so that cig-cherry can be an executable on it), [0008](0008-native-code-on-the-vms-frame.md) (bodies, and the plan that picks them)

## Context

[Decision 0007](0007-where-the-pieces-live.md) put the code generator in
`crates/cig-codegen` so that cig-cherry could be an executable of its own
on the same generator. This record says how that executable runs in its
first version.

Measured on 2026-11-25:

- **Most runs are too short for a compile during the run to pay.** The
  median script runs 1.0 ms on the VM, and the median function takes
  1.86 ms to compile. So a cache comes first, and the compiler stays out
  of the run.
- **Without its optimizer Cranelift compiles in about 0.81 of the time,**
  and the code executes 1.0265 times the instructions at the geometric
  mean over the 14 programs whose builds differ: 1.107 on the tightest
  arithmetic loop, 1.001 on a string program.

And from the code: a body compiles from the bytecode module alone and
has no relocation. A typed entry needs the lowering's intermediate form,
and typed entries are linked to one another.

## The decision

1. **`cig-cherry` is a second executable of this package.** It reads one
   bytecode module on standard input and writes one section, bodies
   only, on standard output, or nothing when no function gets a body. It
   opens no file, reads no environment variable and no clock, holds no
   key, and its output is a function of its input and its arguments.
2. **It verifies the module before the generator sees it.** The
   generator's control-flow pass assumes a verified module.
3. **It answers `--versions` with what it was built against.**
   `cig cherry warm` reads that first and refuses a compiler built for
   another cig, naming the field that differs.
4. **`cig cherry warm` starts it. `cig run` never starts it,** never
   waits for it and never links it. Where it is not installed, every run
   is as it was.
5. **This version compiles what the plan of
   [decision 0008](0008-native-code-on-the-vms-frame.md) compiles for a
   compiled program:** loops whose costs say they pay, for the baseline
   CPU, at Cranelift's `speed`, with one level. `warm` is out of the
   run's path, and what it compiles was chosen as worth compiling, so
   the optimizer's fifth of compile time is spent where it buys up to a
   tenth on arithmetic loops. It makes no guess and reads no profile.
6. **`warm` does not run the script.** otmof-ops/cig-script#256 says
   `cig cherry warm` "runs a script once to train its profile". There is
   no profile to train yet: cig-script's sample and kept profile
   (its decision 0004) are not built, and what this version compiles is
   decided from the module alone. Running the script would burn what it
   burns and teach `warm` nothing it uses. The record that brings the
   profile looks at this again, and from then `warm` compiles what the
   profile ranks.
7. **No typed entry in this version.**
8. **What comes back is the section both repositories already share.**
   `cig` cuts it into bodies, signs them and writes its own cache entry;
   this repository never sees that entry's format or a key.

## What stays exact

The bodies are byte for byte the bodies `cigcompile build --stage c`
makes for the same module, and a test holds them to it. So
[decision 0008](0008-native-code-on-the-vms-frame.md)'s exactness is
this one's. The compiler is not in `cig`.

## What it costs

- `warm` costs its compile time and the start of one process.
- A script whose speed as a compiled program comes from typed entries
  gains less warmed.
- A `cig` and a `cig-cherry` built against different versions of cig do
  not work together, and `warm` says which to update.

## Weighed and not taken

- **A hidden command of `cigcompile`.** It would share nothing with the
  build tool but the generator, and `cig` would start the whole tool.
- **The compiler lowering the script itself.** It would have to produce
  `cig`'s module byte for byte, which nothing asserts across machines.
- **The compiler writing cig's cache entry.** It would need the key, and
  the entry's format would become something two repositories must change
  together.
- **A level without the optimizer.** A case only where compiling is in a
  run's path.
- **Running the script in `warm`.** Point 6.

## What would change it

- The profile of cig-script's decision 0004.
- A measurement that warmed runs are slower than cold ones beyond the
  plan's known misjudgments (#117).
- Compiling during a run, which is a later record with the level decided
  there.

## Done when

- [x] `cig-cherry bodies` gives the compiled program's bodies byte for
      byte, and nothing for a module with no planned loop.
- [x] A module that does not verify is refused before the generator.
- [ ] The differential suite passes through `warm` and `cig run`, with a
      floor of runs that loaded and ran native code.
- [ ] The benchmark programs are measured cold, warmed and compiled, and
      every program slower warmed is named.
