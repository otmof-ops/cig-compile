<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0009: How cig-cherry runs: an executable of its own, started by `cig cherry warm`

- Status: accepted for `cig cherry warm`, 2026-12-04; amended 2026-12-20 ([a profile after the input](#a-profile-after-the-input), points 1 and 5)
- Issues: otmof-ops/cig-script#279 (decision (run)), otmof-ops/cig-script#256 (cig-cherry)
- Related: [0007](0007-where-the-pieces-live.md) (the generator is a crate, so that cig-cherry can be an executable on it), [0008](0008-native-code-on-the-vms-frame.md) (bodies, and the plan that picks them), [0010](0010-guesses-in-the-generator.md) (the guesses a profile gives, which amends this record)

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
   It has a second command, `entries`, which reads a script's text and
   writes the section a compiled program would carry: typed entries,
   their sites, and the bodies. Either command may be handed a profile
   after what it reads
   ([a profile after the input](#a-profile-after-the-input)). The
   profile is input, and the rest of this point stands with it.
2. **It verifies the module before the generator sees it.** The
   generator's control-flow pass assumes a verified module.
3. **It answers `--versions` with what it was built against.**
   `cig cherry warm` reads that first and refuses a compiler built for
   another cig, naming the field that differs. The answer's last line,
   `image`, is the sha256 of the executable that answers. cig uses a kept
   entry only where the compiler that made it is the one it trusts, which
   it knows by its file's bytes and by this answer
   (otmof-ops/cig-script's decision 0007, point 12): behind a launcher
   whose own file never changes, this line is what says that the compiler
   did. That answer is the only one that reads a file, the executable's
   own.
4. **`cig cherry warm` starts it. `cig run` never starts it,** never
   waits for it and never links it. Where it is not installed, every run
   is as it was.
5. **This version compiles what the plan of
   [decision 0008](0008-native-code-on-the-vms-frame.md) compiles for a
   compiled program:** loops whose costs say they pay, for the baseline
   CPU, at Cranelift's `speed`, with one level. `warm` is out of the
   run's path, and what it compiles was chosen as worth compiling, so
   the optimizer's fifth of compile time is spent where it buys up to a
   tenth on arithmetic loops. It makes no guess and reads no profile,
   unless it is handed one: with a profile it compiles the same
   functions, entered at the same places, with the guesses of
   [decision 0010](0010-guesses-in-the-generator.md) in them.
6. **`warm` does not run the script.** otmof-ops/cig-script#256 says
   `cig cherry warm` "runs a script once to train its profile". There is
   no profile to train yet: cig-script's sample and kept profile
   (its decision 0004) are not built, and what this version compiles is
   decided from the module alone. Running the script would burn what it
   burns and teach `warm` nothing it uses. The record that brings the
   profile looks at this again, and from then `warm` compiles what the
   profile ranks.
7. **Typed entries are compiled from the script's text, and `cig` holds
   the result to its own module.** A typed entry is compiled from the
   lowering's intermediate form, which a kept module does not carry. So
   `cig cherry warm` hands the compiler the text, and the compiler
   lowers it as `cig run` does: the same check, the file name `""`, the
   default level. The section's footer names the module that lowering
   made. `cig` takes the section only when that is the module it keeps
   for the script; otherwise it asks for the bodies of its own module,
   as before, and the script keeps its loops. Nothing asserts that two
   processes lower one text to one module on every machine; this does
   not need it to be so, and the differential suite reports any script
   for which it is not. The first version had no typed entry, and a cig
   that asks only for bodies is answered as before.
8. **What comes back is the section both repositories already share.**
   `cig` cuts it into bodies, signs them and writes its own cache entry;
   this repository never sees that entry's format or a key.

## A profile after the input

Amended 2026-12-20, with the change that built it.
[Decision 0010](0010-guesses-in-the-generator.md) (section 6) decided
that a profile reaches the compiler on standard input, after the
module, and left the framing to this record.

- **Both commands take `--profile <N>`: the last N bytes of standard
  input are the profile,** in the canonical bytes of
  `cig_native::profile`, and the bytes before them are what the
  command reads without it. For `bodies` that is the module. For
  `entries` it is the script's text. N is a count of bytes, in decimal
  digits.
- **A count, because neither input says where it ends.** A module's
  header does not hold its length and a script's text has no end mark.
  The profile's reader refuses any byte after its last record, so a
  profile says where it ends and not where it begins. `cig` has the
  profile's bytes in hand when it starts the compiler, and so their
  count.
- **Without `--profile`, standard input is read as it was:** to its
  end, as one module or one text, and the answer is byte for byte what
  it was. A `cig` that hands over no profile is answered by this
  compiler as by the one before it. A `cig-cherry` from before the
  option answers it with status 2, as one from before `entries` answers
  that command.
- **The profile is read with `cig-native`'s reader,** which takes one
  encoding of a profile and says what it refuses and at which byte.
- **The profile must be of the module.** For `bodies` that is the
  module on standard input. For `entries` it is the module the text
  lowers to, the one whose hash the section's footer names (point 7):
  `cig` hands over the profile of the module it keeps, and a compiler
  whose lowering makes another module refuses the profile, where
  without one it would have written a section `cig` does not take.
- **Three things are refused, each with status 3 and one line:**
  - a count larger than standard input;
  - bytes that do not read as a profile, with the reader's reason.
    `--profile 0` is always that: no profile is said by leaving the
    option out, and in no second way;
  - a profile of another module, with the hash it names and the
    module's hash both in the line.

  The count is checked first, since it says where the module or the
  script ends; then the module's refusals and the script's, which are
  what they were; then the profile's. A profile is a hint, and one of another module would cost speed
  and nothing else ([decision 0010](0010-guesses-in-the-generator.md),
  section 6). It is refused all the same: handing one over is a defect
  in whatever started the compiler, and the section compiled from it
  would be kept with nothing to say why it is slow.
- **The profile is input.** The compiler still opens no file, reads no
  environment variable and no clock, and holds no key. Its answer is a
  function of standard input and the arguments, as point 1 has it: the
  same module, the same profile and the same arguments give the same
  bytes on any machine.
- **What a profile changes is
  [decision 0010](0010-guesses-in-the-generator.md)'s** (sections 1 and
  2). In the version that built this: the code of an arithmetic,
  comparison or index instruction whose record holds one type an
  operand, in a body. It changes no typed entry and no site, not which
  functions get a body and not where a body is entered: the plan of
  point 5 is not told of it.
- **With held guesses compiled (2026-12-20)** a profile also changes
  which registers a body holds in machine registers (decision 0010,
  sections 1 to 4), and a body that holds one on a guess is entered at
  one more place for each of its native loops: the loop's first pc
  (decision 0010, section 3). Under the rule `every` that pc is a
  resume point already. Which functions get a body is still the
  plan's alone.
- **The generator's version moved with it:** `cig-codegen` 0.1.0 to
  0.2.0, which is in the `generator` line of `--versions` (point 3).
- **`cig cherry warm` hands over no profile yet.** That is
  `otmof-ops/cig-script`'s decision 0008. Until it does, the tests and
  the differential suite are what start the compiler with one.

## What stays exact

**With no profile,** the bodies are byte for byte the bodies
`cigcompile build --stage c` makes for the same module, and a test
holds them to it. The typed entries and their sites are the ones it
makes for the same text, from the one function both call, and a test
holds them to it too. So
[decision 0008](0008-native-code-on-the-vms-frame.md)'s exactness is
this one's. The compiler is not in `cig`.

**With a profile,** the typed entries and their sites are the same
bytes, and the bodies are held to the tree-walker by the differential
suite: every script built from the profile its own runs recorded, and
from that profile made to say what no run saw
([decision 0010](0010-guesses-in-the-generator.md), "What stays
exact").

## What it costs

- `warm` costs its compile time and the start of one process. Where
  it asks for typed entries, the script is lowered a second time, in
  the compiler.
- A script whose speed as a compiled program comes from typed entries
  gains less warmed.
- A `cig` and a `cig-cherry` built against different versions of cig do
  not work together, and `warm` says which to update.

## Weighed and not taken

- **A hidden command of `cigcompile`.** It would share nothing with the
  build tool but the generator, and `cig` would start the whole tool.
- **Trusting the compiler's lowering.** It would have to be `cig`'s
  module byte for byte, with nothing to hold it to that. Taken instead
  with the footer's check (point 7), which makes a difference a
  fallback and not a wrong load.
- **The compiler writing cig's cache entry.** It would need the key, and
  the entry's format would become something two repositories must change
  together.
- **A level without the optimizer.** A case only where compiling is in a
  run's path.
- **Running the script in `warm`.** Point 6.
- **A length before the module, or one container around both.** Either
  changes what the compiler reads when there is no profile, and a `cig`
  that hands over none would need the new compiler to say so.
- **The profile first.** Its reader finds where it ends, so no count
  would be needed. But then the first bytes of standard input say
  whether a profile is there, and a module that begins as a profile
  does, or a text that does, is read as one: the command line would no
  longer say what standard input holds.

## What would change it

- The profile of cig-script's decision 0004.
- A measurement that warmed runs are slower than cold ones beyond the
  plan's known misjudgments (#117).
- Compiling during a run, which is a later record with the level decided
  there.

## The first measurements (2026-12-04)

Counted in instructions on x86-64, with musl builds of cig made by the
compiler its tree pins, 15 runs a side beside a control, and every
run's output held to the program's expected output:

- **13 of the 25 compute programs are warmed,** and a warmed run
  executes 0.56 of its cold run's instructions at their geometric mean:
  `mandel` 0.11, `loop` 0.24, `fannkuch` 0.30, `sieve` 0.36, `deltablue`
  0.43, `nbody` 0.57, `strings` 0.89, `lists` 0.94, `regex-ish` 0.95,
  `words` 0.97. Over all 25, with the 12 that have nothing to warm at
  1.00, it is 0.74.
- **Three execute more warmed than cold:** `richards` 1.024, `maps`
  1.015, `spectral` 1.005.
  - `richards` and `maps` are #117's kind: a loop whose work is a map's
    fields or strings, which native code asks the runtime for one call
    at a time. Those calls are 48% of `richards`' warmed run.
  - `spectral` has a body for its top level alone, which counts 500
    steps. Its three hot functions have none, and pay for running on
    the machine that has bodies.
  - `CIG_NATIVE=0` puts each right: a warmed run told not to use its
    entry executes about 4,650 instructions more than a cold one.
- **The 12 with nothing to warm** run as before, within the control, and
  `warm` leaves their homes as it found them. `fib` is one: its gain as
  a compiled program is a typed entry (point 7).
- **Loading an entry** costs a run 82,862 instructions for the smallest
  of the 13 (3.5 KiB on disk) and 1,787,084 for the largest (155 KiB).
  Of the largest's, 61% is the loader holding the mapped code to what
  it read a byte at a time, which is musl's `memcmp`
  (otmof-ops/cig-script#309).

**The compiled programs beside them, on one runtime** (cig-script
`4e42ddc`), and wall time:

- **A warmed script runs what its compiled program runs.** A stage `c`
  program over its stage `b` program is within 0.001 of the warmed run
  over the cold run for 11 of the 13 (`mandel` 0.1078 and 0.1084,
  `nbody` 0.5655 and 0.5658), and equal to four figures for the three
  that are slower (`richards` 1.0243 and 1.0243, `maps` 1.0146 and
  1.0145, `spectral` 1.0051 and 1.0051). So those three are slower
  compiled by the ratio they are slower warmed: it is the planned native
  code, and not the cache or its load. The other two, `deltablue`
  (0.410 and 0.434) and `loop` (0.236 and 0.239), are short runs, where
  a compiled program's lighter start is a larger share. A stage `c`
  program executes 0.99 of the warmed run's instructions at the
  geometric mean, and that 1% is that lighter start, about 410,000
  instructions.
- **`fib` is where a typed entry is the difference.** Its stage `c`
  program executes 0.069 of its warmed run's instructions (2.0 ms
  against 9.5), and `warm` has nothing for it.
- **Wall time,** whole processes, medians of 30: `mandel` 26.5 ms cold
  and 4.4 warmed, `fannkuch` 32.2 and 9.7, `loop` 5.0 and 2.3, `nbody`
  63.2 and 35.5. Over the ten warmed programs whose timing held, a
  warmed run takes 0.65 of its cold run's time. No program reads slower
  warmed by more than the pass resolves, about 4%. It was taken on one
  core of a laptop that was not otherwise idle, with a copy of the same
  binary timed in the same rounds as the control: the copy agreed within
  1.5% for 17 of the 25 programs, and times are given only for those.
- **Loading, once the loader compares by words**
  (otmof-ops/cig-script#310): 63,035 instructions for the smallest
  entry and 818,255 for the largest.

## Done when

- [x] `cig-cherry bodies` gives the compiled program's bodies byte for
      byte, and nothing for a module with no planned loop.
- [x] A module that does not verify is refused before the generator.
- [x] The differential suite passes through `warm` and `cig run`, with a
      floor of runs that loaded and ran native code.
- [x] The benchmark programs are measured cold, warmed and compiled, and
      every program slower warmed is named.
- [x] `cig-cherry entries` gives a compiled program's section for the
      same text: its code, entries, sites and bodies byte for byte, with
      the kept module's hash in the footer.
- [x] The suite's warmed runs call typed entries, with no script
      falling back to its loops (4,381 rows, none different; 143
      scripts ran a typed entry, 38 of the suite's own 46).
- [x] `bodies` and `entries` take a profile after their input
      (`--profile <N>`), refuse one that does not read or is of another
      module, and with none answer byte for byte as before.
